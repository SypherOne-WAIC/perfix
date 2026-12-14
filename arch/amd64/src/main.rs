// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Perfix amd64 — 64-битное ядро.
//!
//! Отдельный порт: 32-битное ядро в `kernel/` продолжает собираться как
//! раньше, а этот крейт целится в `x86_64-unknown-none` и грузится через
//! Multiboot 2. Управление сюда передаёт трамплин из `boot/boot64.asm`,
//! который уже включил long mode и тождественно отобразил первые 4 ГиБ.
//!
//! Этап 1: IDT и обработчик исключений, таймер TSC, клавиатура PS/2,
//! диагностическая оболочка.

#![no_std]
#![no_main]

#[macro_use]
mod console;
mod fsbridge;
mod gdt;
mod gfx;
mod gui;
#[path = "../../../kernel/src/man.rs"]
mod man;
mod idt;
#[path = "../../../kernel/src/keyboard.rs"]
mod keyboard;
mod memory;
mod mouse;
mod multiboot2;
mod paging;
mod port;
mod serial;
#[path = "../../../kernel/src/speaker.rs"]
mod speaker;
mod timer;
mod vga;

// Переиспользуемые модули 32-битного ядра: ATA зависит только от port
// I/O, PCI — только от `vga::print_at` (шим в `src/vga.rs`).
#[path = "../../../kernel/src/ata.rs"]
mod ata;
#[path = "../../../kernel/src/pci.rs"]
mod pci;

// Дисковый стек и файловые системы целиком переиспользуются из
// 32-битного ядра: AHCI и ext4/exFAT не зависят от разрядности.
mod drivers;
mod exec32;
mod exec64;

#[path = "../../../kernel/src/block.rs"]
mod block;
#[path = "../../../kernel/src/disk.rs"]
mod disk;
#[path = "../../../kernel/src/fs/mod.rs"]
mod fs;
pub use fs::exfat;
pub use fs::ext4;

// Полноценная оболочка из 32-битного ядра и её зависимости.
#[path = "../../../kernel/src/shell.rs"]
mod shell;
#[path = "../../../kernel/src/fetch.rs"]
mod fetch;
#[path = "../../../kernel/src/fileops.rs"]
mod fileops;
#[path = "../../../kernel/src/tedit.rs"]
mod tedit;
#[path = "../../../kernel/src/mtrr.rs"]
mod mtrr;
#[path = "../../../kernel/src/power.rs"]
mod power;
mod cpu;
mod exec;
mod sysinfo;
mod version;

// Вспомогательные модули, от которых зависят disk/exFAT и sysfile.
#[path = "../../../kernel/src/utf8.rs"]
mod utf8;
#[path = "../../../kernel/src/rtc.rs"]
mod rtc;
#[path = "../../../kernel/src/errno.rs"]
mod errno;
#[path = "../../../kernel/src/usercopy.rs"]
mod usercopy;
#[path = "../../../kernel/src/sysfile.rs"]
mod sysfile;

// Сетевой стек целиком: ARP/IPv4/ICMP/UDP/TCP, DHCP, DNS, SNTP.
mod net;

// Криптопримитивы, TLS 1.3 и HTTP-клиент. crypto/ и tls/ — это mod.rs,
// поэтому их подмодули находятся рядом с исходниками в kernel/src.
#[path = "../../../kernel/src/crypto/mod.rs"]
mod crypto;
#[path = "../../../kernel/src/tls/mod.rs"]
mod tls;
#[path = "../../../kernel/src/http.rs"]
mod http;
#[path = "../../../kernel/src/browser.rs"]
mod browser;

// Пакетный менеджер и учётные записи. installer пока заглушка: нужен
// только признак установочного носителя.
#[path = "../../../kernel/src/pfpak/mod.rs"]
mod pfpak;
#[path = "../../../kernel/src/auth.rs"]
mod auth;
#[path = "../../../kernel/src/installer.rs"]
mod installer;
#[path = "../../../kernel/src/locale.rs"]
mod locale;
mod arena;
mod mb1;

use core::arch::asm;
use core::panic::PanicInfo;

unsafe extern "C" {
    /// Символ из `linker.ld`: первый байт после `.bss` ядра.
    static kernel_end: u8;
}

const HEAP_BASE: u64 = 0x0400_0000;

static mut HEAP_CURRENT: u64 = 0;

/// Сбрасывает кучу программы перед запуском ELF64.
pub fn reset_heap() {
    unsafe {
        HEAP_CURRENT = 0;
    }
}

/// brk(addr): граница кучи программы. Память уже тождественно отображена,
/// поэтому достаточно проверить, что запрошенный диапазон свободен.
pub fn syscall_brk(address: u64) -> u64 {
    unsafe {
        if HEAP_CURRENT == 0 {
            HEAP_CURRENT = HEAP_BASE;
        }

        if address == 0 {
            return HEAP_CURRENT;
        }

        if address >= HEAP_BASE
            && address <= 0x1_0000_0000
            && memory::is_usable(HEAP_BASE, address - HEAP_BASE)
        {
            HEAP_CURRENT = address;
        }

        HEAP_CURRENT
    }
}

/// gettimeofday(seconds, micros): монотонное время с момента загрузки.
pub fn syscall_gettimeofday(seconds: u64, micros: u64) -> u64 {
    // Doom и другие программы измеряют кадры через gettimeofday.
    // Раньше микросекунды были нулевыми, и время шло секундными
    // шагами — игра выглядела «медленной».
    let frequency = timer::frequency().max(1);
    let ticks = timer::ticks();
    let secs = ticks / frequency;
    let micro = (ticks % frequency) * 1_000_000 / frequency;

    if seconds != 0 {
        unsafe {
            (seconds as *mut u32).write(secs as u32);
        }
    }

    if micros != 0 {
        unsafe {
            (micros as *mut u32).write(micro as u32);
        }
    }

    0
}

/// write(fd, buffer, count) для ELF64-программ.
pub fn syscall_write(_fd: u64, buffer: u64, count: u64) -> u64 {
    if count == 0 || buffer == 0 {
        return 0;
    }

    let bytes = unsafe {
        core::slice::from_raw_parts(buffer as *const u8, count as usize)
    };

    console::write_bytes(bytes);
    count
}

/// read(fd, buffer, count): одна клавиша за вызов.
pub fn syscall_read(_fd: u64, buffer: u64, count: u64) -> u64 {
    if count == 0 || buffer == 0 {
        return 0;
    }

    match keyboard::read_key() {
        keyboard::Key::Character(byte) => {
            unsafe {
                (buffer as *mut u8).write(byte);
            }
            1
        }
        keyboard::Key::Enter => {
            unsafe {
                (buffer as *mut u8).write(b'\n');
            }
            1
        }
        keyboard::Key::Backspace => {
            unsafe {
                (buffer as *mut u8).write(0x08);
            }
            1
        }
        _ => 0,
    }
}

fn prompt() {
    let mut buffer = [0u8; 80];
    let length = shell::prompt_text(&mut buffer);

    if let Ok(text) = core::str::from_utf8(&buffer[..length]) {
        console::print(format_args!("{}", text));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn kernel_main(multiboot_info: u64) -> ! {
    serial::init();

    let info = multiboot2::parse(multiboot_info);

    if let Some((root, entry)) = info.as_ref().and_then(|info| info.acpi_root) {
        power::set_acpi_root(root, entry);
        kprintln!("acpi: root {:#x} (entry {})", root, entry);
    }

    if let Some(table) = info.as_ref().and_then(|info| info.efi_system_table) {
        power::set_efi_system_table(table);
        kprintln!("efi: system table {:#x}", table);
    }

    // Консоль поднимается после разбора Multiboot 2: если загрузчик дал
    // линейный framebuffer, сразу рисуем текст в него, иначе остаёмся в
    // текстовом режиме VGA.
    gfx::init(info.as_ref().and_then(|info| info.framebuffer));
    console::init(info.as_ref().and_then(|info| info.framebuffer));

    // Apple/NVIDIA BIOS помечает видеопамять как UC: без write-combining
    // перетаскивание окон идёт крайне медленно.
    if gfx::available() {
        let mtrr_ok = mtrr::init(gfx::framebuffer_address(), gfx::framebuffer_size());
        kprintln!(
            "mtrr: {}",
            if mtrr_ok {
                "framebuffer WC enabled"
            } else {
                "not configured"
            }
        );
    }

    kprintln!();
    kprintln!("Perfix {} (x86_64, {}-bit)", env!("CARGO_PKG_VERSION"), usize::BITS);
    kprintln!("long mode: enabled, identity map: 0..4 GiB");

    let end = unsafe { &kernel_end as *const u8 as u64 };
    kprintln!("multiboot2 info: {:#x}, kernel end: {:#x}", multiboot_info, end);

    memory::init(multiboot_info);
    memory::init_arena(end);
    arena::init(memory::arena_next());

    kprintln!(
        "memory: {} MiB usable ({} MiB installed), {} regions, arena at {:#x}",
        memory::usable_bytes() / (1024 * 1024),
        memory::installed_bytes() / (1024 * 1024),
        memory::region_count(),
        memory::arena_next()
    );

    match &info {
        Some(info) => {
            kprintln!("bootloader: {}", info.bootloader.unwrap_or("unknown"));
            kprintln!("RAM: {} KiB, modules: {}", info.total_ram_kb, info.modules);

            match info.framebuffer {
                Some(fb) => kprintln!(
                    "framebuffer: {}x{}x{} @ {:#x}, pitch {}",
                    fb.width,
                    fb.height,
                    fb.bpp,
                    fb.address,
                    fb.pitch
                ),
                None => kprintln!("framebuffer: none (VGA text mode)"),
            }
        }

        None => kprintln!("multiboot2: invalid information structure"),
    }

    unsafe {
        gdt::init();
        idt::init();
    }

    let frequency = timer::init();
    kprintln!("idt: ready, tsc: {} Hz", frequency);

    pci::init();
    kprintln!("pci: {} devices", pci::count());

    // AC'97 опрашивается без прерываний; если карты нет — звук недоступен.
    let audio = drivers::audio::init();
    kprintln!(
        "audio: {} ({} Hz)",
        if audio { drivers::audio::device_id() } else { 0 },
        drivers::audio::sample_rate()
    );

    // USB-контроллер опрашивается из основного цикла, как PS/2.
    let usb = drivers::usb::init();

    {
        let (storage_count, storage_sectors) = drivers::usb::storage_info();

        if storage_count > 0 {
            kprintln!(
                "usb-storage: {} device(s), {} sectors",
                storage_count,
                storage_sectors
            );
        }
    }
    kprintln!(
        "usb: {} controllers, {} devices, {} keys, {} mice",
        if usb { 1 } else { 0 },
        drivers::usb::device_count(),
        drivers::usb::key_total(),
        drivers::usb::mouse_total()
    );

    let ps2_status = port::inb(0x64);
    kprintln!("ps2: status 0x{:02x} (bit0=data, bit5=aux)", ps2_status);

    for index in 0..drivers::usb::device_count() {
        if let Some(info) = drivers::usb::device(index) {
            kprintln!(
                "usb dev {}: {:04x}:{:04x} addr {} kind {} low_speed {}",
                index,
                info.vendor,
                info.product,
                info.address,
                info.kind_code(),
                info.low_speed
            );
        }
    }

    // Сеть поднимается после PCI: драйвер берёт BAR и IRQ из перечисления.
    // DHCP не блокирует загрузку — обмен продвигается в net::poll().
    let network = net::init();
    kprintln!("net: {} ({})", drivers::net::name(), if network { "link" } else { "no link" });

    block::init();
    block::scan_usb();
    kprintln!("block: {} devices", block::count());

    // Модули установочного ISO: ядро, boot.img и core.img.
    mb1::init(multiboot_info);

    // Автовыбор установленного раздела: ext4 или exFAT.
    disk::auto_select();

    // Установлен ли Perfix на диск (маркер /etc/InstallSuccess).
    installer::detect_installed();

    // На установочном носителе учётных записей нет — сеанс root.
    auth::init();
    locale::init();


    if disk::selected_sectors() > 0 {
        kprintln!(
            "disk: selected device {}, LBA {}, {} sectors",
            disk::selected_device(),
            disk::selected_lba(),
            disk::selected_sectors()
        );
    }

    // Как в 32-битном Perfix: при наличии графики pdesk запускается
    // автоматически, включая установочный носитель (live-сессия).
    if gfx::available() {
        let _ = gui::run();
    }

    // Экран оболочки: логотип, версия и приглашение — как в i386.
    vga::clear_screen();
    shell::show_screen(None);

    const INPUT_CAPACITY: usize = shell::INPUT_CAPACITY;

    let mut input = [0u8; INPUT_CAPACITY];
    let mut draft = [0u8; INPUT_CAPACITY];
    let mut draft_len = 0usize;
    let mut history_pos: Option<usize> = None;
    let mut len = 0usize;
    // Позиция каретки в строке ввода (0..=len), как в tedit.
    let mut cursor = 0usize;
    let mut row = 6usize;
    // Строка, с которой начинается текущий ввод.
    let mut prompt_row = row;
    let mut column = shell::prompt_width();
    vga::set_cursor(prompt_row, column);

    loop {
        match keyboard::read_key() {
            keyboard::Key::Enter => {
                vga::hide_cursor();
                shell::execute(&input[..len], &mut row);

                if len > 0 {
                    shell::history_add(&input[..len]);
                }

                history_pos = None;
                draft_len = 0;
                input = [0u8; INPUT_CAPACITY];
                len = 0;
                cursor = 0;
                prompt_row = row;
                column = shell::prompt_width();
                vga::set_cursor(prompt_row, column);
            }

            keyboard::Key::LayoutChanged => {
                redraw_input(
                    &input[..len],
                    cursor,
                    &mut prompt_row,
                    &mut row,
                    &mut column,
                );
            }

            keyboard::Key::ArrowUp => {
                let count = shell::history_len();

                if count > 0 {
                    let target = match history_pos {
                        Some(position) => position.saturating_sub(1),
                        None => {
                            draft[..len].copy_from_slice(&input[..len]);
                            draft_len = len;
                            count - 1
                        }
                    };

                    if let Some(entry) = shell::history_get(target) {
                        let entry_len = entry.len().min(INPUT_CAPACITY);
                        input = [0u8; INPUT_CAPACITY];
                        input[..entry_len].copy_from_slice(&entry[..entry_len]);
                        len = entry_len;
                        cursor = len;
                        history_pos = Some(target);
                        redraw_input(
                            &input[..len],
                            cursor,
                            &mut prompt_row,
                            &mut row,
                            &mut column,
                        );
                    }
                }
            }

            keyboard::Key::ArrowDown => {
                if let Some(position) = history_pos {
                    let count = shell::history_len();

                    if position + 1 < count {
                        let target = position + 1;

                        if let Some(entry) = shell::history_get(target) {
                            let entry_len = entry.len().min(INPUT_CAPACITY);
                            input = [0u8; INPUT_CAPACITY];
                            input[..entry_len].copy_from_slice(&entry[..entry_len]);
                            len = entry_len;
                            cursor = len;
                            history_pos = Some(target);
                            redraw_input(
                                &input[..len],
                                cursor,
                                &mut prompt_row,
                                &mut row,
                                &mut column,
                            );
                        }
                    } else {
                        history_pos = None;
                        let draft_length = draft_len.min(INPUT_CAPACITY);
                        input = [0u8; INPUT_CAPACITY];
                        input[..draft_length].copy_from_slice(&draft[..draft_length]);
                        len = draft_length;
                        cursor = len;
                        redraw_input(
                            &input[..len],
                            cursor,
                            &mut prompt_row,
                            &mut row,
                            &mut column,
                        );
                    }
                }
            }

            keyboard::Key::ArrowLeft => {
                if cursor > 0 {
                    cursor -= 1;
                    let (cursor_row, cursor_col) = input_cursor_position(prompt_row, cursor);
                    vga::set_cursor(cursor_row, cursor_col);
                }
            }

            keyboard::Key::ArrowRight => {
                if cursor < len {
                    cursor += 1;
                    let (cursor_row, cursor_col) = input_cursor_position(prompt_row, cursor);
                    vga::set_cursor(cursor_row, cursor_col);
                }
            }

            keyboard::Key::Home => {
                cursor = 0;
                let (cursor_row, cursor_col) = input_cursor_position(prompt_row, cursor);
                vga::set_cursor(cursor_row, cursor_col);
            }

            keyboard::Key::End => {
                cursor = len;
                let (cursor_row, cursor_col) = input_cursor_position(prompt_row, cursor);
                vga::set_cursor(cursor_row, cursor_col);
            }

            keyboard::Key::Backspace => {
                if cursor > 0 {
                    input.copy_within(cursor..len, cursor - 1);
                    len -= 1;
                    cursor -= 1;
                    redraw_input(
                        &input[..len],
                        cursor,
                        &mut prompt_row,
                        &mut row,
                        &mut column,
                    );
                }
            }

            keyboard::Key::Delete => {
                if cursor < len {
                    input.copy_within(cursor + 1..len, cursor);
                    len -= 1;
                    redraw_input(
                        &input[..len],
                        cursor,
                        &mut prompt_row,
                        &mut row,
                        &mut column,
                    );
                }
            }

            keyboard::Key::Character(byte) => {
                if len < input.len() {
                    input.copy_within(cursor..len, cursor + 1);
                    input[cursor] = byte;
                    len += 1;
                    cursor += 1;
                    redraw_input(
                        &input[..len],
                        cursor,
                        &mut prompt_row,
                        &mut row,
                        &mut column,
                    );
                }
            }

            keyboard::Key::Control(b'c') => {
                input = [0u8; INPUT_CAPACITY];
                len = 0;
                cursor = 0;
                draft_len = 0;
                history_pos = None;
                redraw_input(&[], 0, &mut prompt_row, &mut row, &mut column);
            }

            keyboard::Key::Control(b'l') => {
                vga::clear_screen();
                shell::show_screen(None);
                row = 6;
                prompt_row = 6;
                column = shell::prompt_width();
                len = 0;
                cursor = 0;
                input = [0u8; INPUT_CAPACITY];
                history_pos = None;
                vga::set_cursor(prompt_row, column);
            }

            keyboard::Key::None => {
                net::poll();
                core::hint::spin_loop();
            }

            _ => {}
        }
    }
}

/// Перерисовывает приглашение и строку ввода, ставя каретку на место.
fn redraw_input(
    input: &[u8],
    cursor: usize,
    prompt_row: &mut usize,
    row: &mut usize,
    column: &mut usize,
) {
    if *row >= *prompt_row {
        for line in *prompt_row..=*row {
            vga::fill_row(line);
        }
    }

    shell::prompt(*prompt_row);
    *row = *prompt_row;
    *column = shell::prompt_width();

    for &byte in input {
        if *column >= vga::width() {
            *row += 1;

            if *row >= vga::height() {
                vga::scroll_screen();
                *row = vga::height() - 1;
                *prompt_row = prompt_row.saturating_sub(1);
            }

            *column = 0;
        }

        vga::print_at(*row, *column, &[byte]);
        *column += 1;
    }

    let (cursor_row, cursor_col) = input_cursor_position(*prompt_row, cursor);
    vga::set_cursor(cursor_row, cursor_col);
}

/// Экранная позиция каретки после `cursor` символов ввода.
fn input_cursor_position(prompt_row: usize, cursor: usize) -> (usize, usize) {
    let mut row = prompt_row;
    let mut column = shell::prompt_width();

    for _ in 0..cursor {
        if column >= vga::width() {
            row += 1;
            column = 0;
        }

        column += 1;
    }

    if column >= vga::width() {
        row += 1;
        column = 0;
    }

    (row, column)
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!();
    kprintln!("PANIC: {}", info);
    kprintln!("System halted.");

    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
