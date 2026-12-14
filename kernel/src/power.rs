// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Выключение и перезагрузка: ACPI (FADT) и аппаратные фолбэки.

use core::arch::asm;

fn outb(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
    }
}

fn outw(port: u16, value: u16) {
    unsafe {
        asm!("out dx, ax", in("dx") port, in("ax") value, options(nomem, nostack, preserves_flags));
    }
}

fn outl(port: u16, value: u32) {
    unsafe {
        asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack, preserves_flags));
    }
}

fn spin() {
    for _ in 0..200_000 {
        unsafe {
            asm!("pause", options(nomem, nostack, preserves_flags));
        }
    }
}

unsafe fn read_u8(address: u64) -> u8 {
    unsafe { (address as *const u8).read_unaligned() }
}

unsafe fn read_u16(address: u64) -> u16 {
    unsafe { (address as *const u16).read_unaligned() }
}

unsafe fn read_u32(address: u64) -> u32 {
    unsafe { (address as *const u32).read_unaligned() }
}

unsafe fn read_u64(address: u64) -> u64 {
    unsafe { (address as *const u64).read_unaligned() }
}

unsafe fn write_mem(address: u64, value: u64, width: u8) {
    unsafe {
        match width {
            1 => (address as *mut u8).write_unaligned(value as u8),
            2 => (address as *mut u16).write_unaligned(value as u16),
            4 => (address as *mut u32).write_unaligned(value as u32),
            _ => (address as *mut u64).write_unaligned(value),
        }
    }
}

fn checksum_ok(address: u64, length: usize) -> bool {
    let mut sum = 0u8;

    for offset in 0..length {
        sum = sum.wrapping_add(unsafe { read_u8(address + offset as u64) });
    }

    sum == 0
}

static mut ACPI_ROOT: u64 = 0;
static mut ACPI_ENTRY_SIZE: usize = 0;

/// Задаёт ACPI-корень из Multiboot2 (UEFI-загрузка: RSDP только в теге).
pub fn set_acpi_root(root: u64, entry_size: usize) {
    unsafe {
        if root != 0 && (entry_size == 4 || entry_size == 8) {
            ACPI_ROOT = root;
            ACPI_ENTRY_SIZE = entry_size;
        }
    }
}

fn scan_root(root: u64, entry_size: usize) -> Option<(u64, usize)> {
    if root == 0 {
        return None;
    }

    let header_length = unsafe { read_u32(root + 4) } as usize;

    if !(36..=4096).contains(&header_length) {
        return None;
    }

    let entries = (header_length - 36) / entry_size;

    for index in 0..entries {
        let entry = root + 36 + (index * entry_size) as u64;
        let table = if entry_size == 8 {
            unsafe { read_u64(entry) }
        } else {
            (unsafe { read_u32(entry) }) as u64
        };

        if table == 0 {
            continue;
        }

        if unsafe { read_u32(table) } == u32::from_le_bytes(*b"FACP") {
            let length = unsafe { read_u32(table + 4) } as usize;

            if (36..=4096).contains(&length) {
                return Some((table, length));
            }
        }
    }

    None
}

/// Ищет RSDP в EBDA и области BIOS.
fn find_rsdp() -> Option<u64> {
    let mut regions = [(0x9_f000u64, 0xa_0000u64), (0xe_0000u64, 0x10_0000u64)];

    for (start, end) in regions.iter_mut() {
        let mut address = *start;

        while address + 20 <= *end {
            if unsafe { read_u32(address) } == u32::from_le_bytes(*b"RSD ") {
                let signature = [
                    unsafe { read_u8(address) },
                    unsafe { read_u8(address + 1) },
                    unsafe { read_u8(address + 2) },
                    unsafe { read_u8(address + 3) },
                    unsafe { read_u8(address + 4) },
                    unsafe { read_u8(address + 5) },
                    unsafe { read_u8(address + 6) },
                    unsafe { read_u8(address + 7) },
                ];

                if &signature == b"RSD PTR " && checksum_ok(address, 20) {
                    return Some(address);
                }
            }

            address += 16;
        }
    }

    None
}

/// Находит FADT: возвращает (адрес таблицы, длина).
fn find_fadt() -> Option<(u64, usize)> {
    let (stored_root, stored_entry) = unsafe { (ACPI_ROOT, ACPI_ENTRY_SIZE) };

    if stored_root != 0 {
        if let Some(fadt) = scan_root(stored_root, stored_entry) {
            return Some(fadt);
        }
    }

    let rsdp = find_rsdp()?;
    let revision = unsafe { read_u8(rsdp + 15) };

    if revision >= 2 {
        let xsdt = unsafe { read_u64(rsdp + 24) };

        if xsdt != 0 {
            if let Some(fadt) = scan_root(xsdt, 8) {
                return Some(fadt);
            }
        }
    }

    let rsdt = unsafe { read_u32(rsdp + 16) } as u64;
    scan_root(rsdt, 4)
}

fn write_gas(address_space: u8, address: u64, width: u8, value: u64) {
    match address_space {
        0 => unsafe { write_mem(address, value, width.max(1)) },
        1 => {
            let port = address as u16;

            match width {
                1 => outb(port, value as u8),
                2 => outw(port, value as u16),
                _ => outl(port, value as u32),
            }
        }
        _ => {}
    }
}

/// Пытается выключить питание через ACPI S5 (FADT PM1a/PM1b).
///
/// SLP_TYP S5 обычно равен 5; значения из `\_S5` требуют AML-интерпретатора,
/// поэтому используется стандартное значение. Функция не сообщает об успехе
/// (проверить выключение нельзя), а лишь выполняет запись — дальше всегда
/// пробуются legacy-порты QEMU/VirtualBox/Bochs.
fn acpi_shutdown() {
    let Some((fadt, length)) = find_fadt() else {
        return;
    };

    if length < 70 {
        return;
    }

    // PM1a_CNT_BLK = 64, PM1b_CNT_BLK = 68 (по 4 байта каждый).
    let pm1a = unsafe { read_u16(fadt + 64) };
    let pm1b = unsafe { read_u16(fadt + 68) };
    // SLP_TYP для S5. Перебирать значения нельзя: часть из них уводит
    // машину в S3/S4 и она «зависает» вместо выключения.
    let control = (5u16 << 10) | (1 << 13);

    if pm1a != 0 {
        outw(pm1a, control);
        spin();
    } else if length >= 184 {
        // Новый GAS X_PM1a_CNT_BLK: на UEFI-машинах старый I/O-порт
        // может быть нулевым, а управление — в MMIO.
        let address_space = unsafe { read_u8(fadt + 172) };
        let bit_width = unsafe { read_u8(fadt + 173) };
        let address = unsafe { read_u64(fadt + 176) };

        if address != 0 && bit_width != 0 {
            write_gas(address_space, address, bit_width, control as u64);
            spin();
        }
    }

    if pm1b != 0 {
        outw(pm1b, control);
        spin();
    }
}

static mut EFI_SYSTEM_TABLE: u64 = 0;

/// Запоминает EFI System Table из Multiboot2 (UEFI-загрузка).
pub fn set_efi_system_table(table: u64) {
    unsafe {
        EFI_SYSTEM_TABLE = table;
    }
}

/// Вызывает EFI RuntimeServices.ResetSystem, если таблица доступна.
///
/// reset_type: 0 — cold, 1 — warm (reboot), 2 — shutdown.
fn efi_reset(reset_type: u64) -> bool {
    let system_table = unsafe { EFI_SYSTEM_TABLE };

    if system_table == 0 || system_table >= 0x1_0000_0000 {
        return false;
    }

    let runtime = unsafe { read_u64(system_table + 0x58) };

    if runtime == 0 || runtime >= 0x1_0000_0000 {
        return false;
    }

    let function = unsafe { read_u64(runtime + 0x68) };

    if function == 0 || function >= 0x1_0000_0000 {
        return false;
    }

    // EFIAPI на x86_64 = win64 (rcx, rdx, r8, r9).
    let reset: extern "efiapi" fn(u64, u64, usize, *const u8) =
        unsafe { core::mem::transmute(function as usize) };

    reset(reset_type, 0, 0, core::ptr::null());

    true
}

/// Перезагрузка через ACPI reset register.
fn acpi_reset() -> bool {
    let Some((fadt, length)) = find_fadt() else {
        return false;
    };

    if length < 129 {
        return false;
    }

    let address_space = unsafe { read_u8(fadt + 116) };
    let bit_width = unsafe { read_u8(fadt + 117) };
    let address = unsafe { read_u64(fadt + 120) };
    let value = unsafe { read_u8(fadt + 128) };

    if address == 0 || bit_width == 0 {
        return false;
    }

    write_gas(address_space, address, bit_width, value as u64);
    spin();
    true
}

/// Пытается выключить питание.
///
/// Сначала ACPI FADT, затем типовые порты (QEMU/VirtualBox/Bochs/APM).
pub fn shutdown() -> bool {
    acpi_shutdown();

    // Legacy-порты QEMU, VirtualBox, Bochs и APM.
    // SLP_TYP = 5 (S5) | SLP_EN.
    const S5: u16 = (5 << 10) | (1 << 13);
    const S5_ALT: u16 = 0x2000;

    for &port in &[0x0604u16, 0x4004, 0xB004] {
        outw(port, S5);
        spin();
    }

    for &port in &[0x0604u16, 0x4004, 0xB004] {
        outw(port, S5_ALT);
        spin();
    }

    if efi_reset(2) {
        spin();
    }

    false
}

/// Перезагружает машину and не возвращается.
///
/// ACPI reset register, затем 0xCF9, контроллер клавиатуры (0xFE) и
/// тройная ошибка как последний фолбэк.
pub fn reboot() -> ! {
    if acpi_reset() {
        spin();
    }

    outb(0xCF9, 0x06);
    spin();
    outb(0xCF9, 0x0E);
    spin();

    // Сброс через i8042, если он есть.
    for _ in 0..1000 {
        unsafe {
            asm!("in al, dx", in("dx") 0x64u16, out("al") _, options(nomem, nostack, preserves_flags));
        }
    }

    outb(0x64, 0xFE);
    spin();

    if efi_reset(1) {
        spin();
    }

    // Тройная ошибка: пустая таблица IDT и int3.
    unsafe {
        let idt: [u8; 10] = [0; 10];
        asm!("lidt [{}]", in(reg) idt.as_ptr(), options(nostack));
        asm!("int3", options(noreturn));
    }
}

/// Останавливает процессор, если poweroff недоступен.
pub fn halt() -> ! {
    unsafe {
        asm!("cli", options(nomem, nostack));
    }

    loop {
        unsafe {
            asm!("hlt", options(nomem, nostack));
        }
    }
}
