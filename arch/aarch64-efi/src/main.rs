// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! EFI-загрузчик Perfix aarch64.
//!
//! Находит загрузочный раздел, читает `\PERFIX.IMG` (Linux Image) через
//! Simple File System, копирует на 0x40080000, выходит из Boot Services и
//! передаёт управление. DTB встроен (генерируется при сборке).

#![no_std]
#![no_main]

use core::panic::PanicInfo;

const UART_BASE: usize = 0x0900_0000;
const KERNEL_ENTRY: u64 = 0x4008_0000;
const KERNEL_PATH: &[u16] = &[
    b'\\' as u16, b'P' as u16, b'E' as u16, b'R' as u16, b'F' as u16, b'I' as u16,
    b'X' as u16, b'.' as u16, b'I' as u16, b'M' as u16, b'G' as u16, 0,
];

const LOADED_IMAGE_GUID: [u8; 16] = [
    0xa1, 0x31, 0x1b, 0x5b, 0x62, 0x95, 0xd2, 0x11,
    0x8e, 0x3f, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b,
];
const SFS_GUID: [u8; 16] = [
    0x22, 0x5b, 0x4e, 0x96, 0x59, 0x64, 0xd2, 0x11,
    0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b,
];
const FILE_INFO_GUID: [u8; 16] = [
    0x92, 0x6e, 0x57, 0x09, 0x3f, 0x6d, 0xd2, 0x11,
    0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b,
];

static DTB: &[u8] = include_bytes!("../../../build/virt-a64.dtb");

fn put(byte: u8) {
    unsafe {
        core::ptr::write_volatile(UART_BASE as *mut u8, byte);
    }
}

fn write(bytes: &[u8]) {
    for &byte in bytes {
        if byte == b'\n' {
            put(b'\r');
        }
        put(byte);
    }
}

fn number(mut value: u64) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;

    if value == 0 {
        put(b'0');
        return;
    }

    while value > 0 {
        digits[count] = b'0' + (value % 10) as u8;
        value /= 10;
        count += 1;
    }

    while count > 0 {
        count -= 1;
        put(digits[count]);
    }
}

unsafe fn field<T>(base: usize, offset: usize) -> T {
    core::ptr::read_unaligned((base + offset) as *const T)
}

type Status = usize;
type HandleProtocol = unsafe extern "efiapi" fn(usize, *const u8, *mut usize) -> Status;
type AllocatePages = unsafe extern "efiapi" fn(usize, usize, usize, *mut u64) -> Status;
type GetMemoryMap = unsafe extern "efiapi" fn(
    *mut usize,
    *mut u8,
    *mut usize,
    *mut usize,
    *mut u32,
) -> Status;
type ExitBootServices = unsafe extern "efiapi" fn(usize, usize) -> Status;

type OpenVolume = unsafe extern "efiapi" fn(usize, *mut usize) -> Status;
type FileOpen = unsafe extern "efiapi" fn(usize, *mut usize, *const u16, u64, u64) -> Status;
type FileRead = unsafe extern "efiapi" fn(usize, *mut usize, *mut u8) -> Status;
type FileGetInfo = unsafe extern "efiapi" fn(usize, *const u8, *mut usize, *mut u8) -> Status;

static mut MEMORY_MAP: [u8; 65536] = [0; 65536];
static mut FILE_INFO: [u8; 1024] = [0; 1024];

unsafe fn boot_function<T: Copy>(boot_services: usize, offset: usize) -> T {
    let value: usize = core::ptr::read_unaligned((boot_services + offset) as *const usize);
    core::mem::transmute_copy(&value)
}

#[unsafe(no_mangle)]
pub extern "efiapi" fn efi_main(image_handle: usize, system_table: usize) -> usize {
    write(b"\nPerfix EFI loader (aarch64)\n");

    let boot_services: usize = unsafe { field(system_table, 96) };
    let handle_protocol: HandleProtocol = unsafe { boot_function(boot_services, 152) };
    let allocate_pages: AllocatePages = unsafe { boot_function(boot_services, 40) };
    let get_memory_map: GetMemoryMap = unsafe { boot_function(boot_services, 56) };
    let exit_boot_services: ExitBootServices = unsafe { boot_function(boot_services, 232) };

    let mut loaded_image = 0usize;
    let status = unsafe {
        handle_protocol(image_handle, LOADED_IMAGE_GUID.as_ptr(), &mut loaded_image)
    };

    if status != 0 {
        write(b"efi: no loaded image\n");
        return 1;
    }

    let device_handle: usize = unsafe { field(loaded_image, 24) };
    let mut filesystem = 0usize;
    let status = unsafe {
        handle_protocol(device_handle, SFS_GUID.as_ptr(), &mut filesystem)
    };

    if status != 0 {
        write(b"efi: no filesystem\n");
        return 1;
    }

    let open_volume: OpenVolume = unsafe { boot_function(filesystem, 8) };
    let mut root = 0usize;
    let status = unsafe { open_volume(filesystem, &mut root) };

    if status != 0 {
        write(b"efi: open volume failed\n");
        return 1;
    }

    let file_open: FileOpen = unsafe { boot_function(root, 8) };
    let mut kernel_file = 0usize;
    let status = unsafe { file_open(root, &mut kernel_file, KERNEL_PATH.as_ptr(), 1, 0) };

    if status != 0 {
        write(b"efi: perfix kernel not found, status=0x");
        let mut value = status;
        let mut digits = [0u8; 16];
        let mut count = 0usize;
        while value > 0 {
            let digit = (value & 0xf) as u8;
            digits[count] = if digit < 10 { b'0' + digit } else { b'a' + digit - 10 };
            value >>= 4;
            count += 1;
        }
        while count > 0 { count -= 1; put(digits[count]); }
        write(b"\n");
        return 1;
    }

    let file_get_info: FileGetInfo = unsafe { boot_function(kernel_file, 64) };
    let file_read: FileRead = unsafe { boot_function(kernel_file, 32) };
    let mut info_size = 1024usize;
    let status = unsafe {
        file_get_info(kernel_file, FILE_INFO_GUID.as_ptr(), &mut info_size, core::ptr::addr_of_mut!(FILE_INFO) as *mut u8)
    };

    if status != 0 {
        write(b"efi: file info failed\n");
        return 1;
    }

    let file_size = unsafe {
        core::ptr::read_unaligned((core::ptr::addr_of!(FILE_INFO) as *const u8).add(8) as *const u64) as usize
    };
    write(b"kernel size: ");
    number(file_size as u64);
    write(b"\n");

    let pages = (file_size + 4095) / 4096;
    let mut target = KERNEL_ENTRY;
    let status = unsafe { allocate_pages(2, 2, pages, &mut target) };

    if status != 0 {
        write(b"efi: allocate failed\n");
        return 1;
    }

    let mut read_size = file_size;
    let status = unsafe { file_read(kernel_file, &mut read_size, KERNEL_ENTRY as *mut u8) };

    if status != 0 {
        write(b"efi: read failed\n");
        return 1;
    }

    let mut key = 0usize;

    loop {
        let mut map_size = 65536usize;
        let mut descriptor_size = 0usize;
        let mut descriptor_version = 0u32;
        let status = unsafe {
            get_memory_map(
                &mut map_size,
                core::ptr::addr_of_mut!(MEMORY_MAP) as *mut u8,
                &mut key,
                &mut descriptor_size,
                &mut descriptor_version,
            )
        };

        if status != 0 {
            write(b"efi: get_memory_map failed\n");
            return 1;
        }

        let status = unsafe { exit_boot_services(image_handle, key) };

        if status == 0 {
            break;
        }
    }

    write(b"efi: exiting to kernel\n");

    unsafe {
        core::arch::asm!(
            "mrs x0, sctlr_el1",
            "bic x0, x0, #1",
            "bic x0, x0, #4",
            "msr sctlr_el1, x0",
            "isb",
        );
    }

    let dtb = DTB.as_ptr() as usize;

    unsafe {
        core::arch::asm!(
            "mov x0, {dtb}",
            "br {entry}",
            dtb = in(reg) dtb as u64,
            entry = in(reg) KERNEL_ENTRY,
            options(noreturn)
        );
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    write(b"PANIC in EFI loader\n");
    loop {
        unsafe {
            core::arch::asm!("wfe", options(nomem, nostack));
        }
    }
}
