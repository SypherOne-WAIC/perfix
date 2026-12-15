// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Загрузка и запуск статических ELF64-программ.
//!
//! Программа работает в ring 0, но со своим стеком. Ядро тождественно
//! отображает первые 4 ГиБ, поэтому сегменты PT_LOAD копируются прямо
//! по их виртуальным адресам (они же физические). Это требует, чтобы
//! программа была слинкована выше ядра — не ниже 16 МиБ.
//!
//! Syscall-ABI повторяет Linux x86-64: номер в RAX, аргументы в
//! RDI/RSI/RDX, вызов через `int 0x80`.

use core::arch::asm;

use crate::fsbridge;

const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ET_EXEC: u16 = 2;
const EM_X86_64: u16 = 62;
const PT_LOAD: u32 = 1;
/// Программа не должна пересекаться с ядром и загрузочными структурами.
const MIN_VADDR: u64 = 0x00c0_0000;
const MAX_VADDR: u64 = 0x1_0000_0000;
const STACK_SIZE: usize = 256 * 1024;

static mut EXIT_CODE: i32 = 0;
static mut ACTIVE: bool = false;

unsafe extern "C" {
    fn elf64_enter(entry: u64, stack_top: u64);
    fn elf64_exit();
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(data: &[u8], offset: usize) -> Option<u64> {
    let bytes = data.get(offset..offset + 8)?;
    let mut value = [0u8; 8];
    value.copy_from_slice(bytes);
    Some(u64::from_le_bytes(value))
}

/// Загружает программу по пути и выполняет её. Возвращает код выхода.
pub fn run_path(path: &[u8]) -> Result<i32, &'static [u8]> {
    let size = fsbridge::file_size(path)? as usize;

    if size < 64 || size > 8 * 1024 * 1024 {
        return Err(b"bad ELF size");
    }

    let address = crate::memory::arena_alloc(size, 16)
        .ok_or(b"out of memory for ELF" as &'static [u8])?;

    let image = unsafe {
        core::slice::from_raw_parts_mut(address as *mut u8, size)
    };

    let read = fsbridge::read_file_range(path, 0, image)?;

    if read < 64 {
        return Err(b"short ELF");
    }

    let image = &image[..read];

    if image.get(0..4) != Some(&ELF_MAGIC[..]) || image[4] != 2 {
        return Err(b"not an ELF64 file");
    }

    if read_u16(image, 16) != Some(ET_EXEC) || read_u16(image, 18) != Some(EM_X86_64) {
        return Err(b"unsupported ELF");
    }

    let entry = read_u64(image, 24).ok_or(b"bad ELF header" as &'static [u8])?;
    let phoff = read_u64(image, 32).ok_or(b"bad ELF header" as &'static [u8])? as usize;
    let phentsize = read_u16(image, 54).ok_or(b"bad ELF header" as &'static [u8])? as usize;
    let phnum = read_u16(image, 56).ok_or(b"bad ELF header" as &'static [u8])? as usize;

    if phentsize < 56 || phnum == 0 || phnum > 32 {
        return Err(b"bad program headers");
    }

    for index in 0..phnum {
        let header = phoff + index * phentsize;
        let kind = read_u32(image, header).ok_or(b"bad program header" as &'static [u8])?;

        if kind != PT_LOAD {
            continue;
        }

        let offset = read_u64(image, header + 8).ok_or(b"bad program header" as &'static [u8])? as usize;
        let vaddr = read_u64(image, header + 16).ok_or(b"bad program header" as &'static [u8])?;
        let filesz = read_u64(image, header + 32).ok_or(b"bad program header" as &'static [u8])? as usize;
        let memsz = read_u64(image, header + 40).ok_or(b"bad program header" as &'static [u8])? as usize;

        if vaddr < MIN_VADDR
            || vaddr.saturating_add(memsz as u64) > MAX_VADDR
            || offset.saturating_add(filesz) > image.len()
        {
            return Err(b"program segment out of range");
        }

        if !crate::memory::is_usable(vaddr, memsz as u64) {
            return Err(b"program segment is not free memory");
        }

        let destination = vaddr as *mut u8;

        unsafe {
            core::ptr::copy_nonoverlapping(image.as_ptr().add(offset), destination, filesz);

            for byte in 0..memsz.saturating_sub(filesz) {
                destination.add(filesz + byte).write(0);
            }
        }
    }

    let stack = crate::memory::arena_alloc(STACK_SIZE, 16)
        .ok_or(b"out of memory for stack" as &'static [u8])?;

    // Начальный стек SysV: argc, argv[0], NULL, envp NULL. Строка
    // argv[0] лежит в самом верху стека.
    let top = (stack + STACK_SIZE as u64) & !15;
    let name = path;
    let name_address = top - name.len() as u64;

    unsafe {
        core::ptr::copy_nonoverlapping(
            name.as_ptr(),
            name_address as *mut u8,
            name.len(),
        );
    }

    let mut pointer = name_address & !7;

    unsafe {
        pointer -= 8;
        (pointer as *mut u64).write(0); // envp[0] = NULL
        pointer -= 8;
        (pointer as *mut u64).write(0); // argv[1] = NULL
        pointer -= 8;
        (pointer as *mut u64).write(name_address); // argv[0]
        pointer -= 8;
        (pointer as *mut u64).write(1); // argc
    }

    let stack_top = pointer & !15;

    unsafe {
        EXIT_CODE = 0;
        ACTIVE = true;
        crate::reset_heap();
        elf64_enter(entry, stack_top);
        ACTIVE = false;
        Ok(EXIT_CODE)
    }
}

/// Обработчик `int 0x80` для ELF64-программ.
#[unsafe(no_mangle)]
pub extern "C" fn syscall_handler64(frame: *mut u64) {
    if frame.is_null() {
        return;
    }

    let registers = unsafe { &mut *(frame as *mut [u64; 22]) };

    // CS=0x18 — вызов из 32-битного режима совместимости. Там другой
    // ABI: номер в EAX, аргументы в EBX/ECX/EDX (Linux i386).
    if registers[18] & 0xffff == 0x18 {
        syscall_handler32(registers);
        return;
    }

    let number = registers[14];
    let first = registers[9];
    let second = registers[10];
    let third = registers[11];

    match number {
        // read(fd, buffer, count) — одна клавиша за вызов.
        0 => {
            registers[14] = crate::syscall_read(first, second, third);
        }

        // write(fd, buffer, count)
        1 => {
            registers[14] = crate::syscall_write(first, second, third);
        }

        // brk(addr)
        12 => {
            registers[14] = crate::syscall_brk(first);
        }

        // Графический вызов SDK PDesk: rdi указывает на pdesk::sdk::Call.
        0x500 => {
            registers[14] = unsafe {
                pdesk::sdk::dispatch(first as *mut pdesk::sdk::Call) as u64
            };
        }

        // pdesk_spawn(path, argv, envp, flags, &exit_code) для ELF64.
        // Сейчас поддерживается запуск ELF32 (exec32); для ELF64
        // вернётся -ENOEXEC.
        0x501 => {
            let mut path = [0u8; 512];
            let pointer = first as *const u8;
            let mut length = 0usize;

            if !pointer.is_null() {
                while length < path.len() {
                    let byte = unsafe { core::ptr::read_volatile(pointer.add(length)) };
                    if byte == 0 {
                        break;
                    }
                    path[length] = byte;
                    length += 1;
                }
            }

            let flags = registers[5] as u32;
            let exit_pointer = registers[7] as *mut i32;
            registers[14] = if flags != 0 {
                (-22i64) as u64
            } else {
                crate::exec32::spawn(&path[..length], exit_pointer) as u64
            };
        }

        // PCM-вывод: rdi — буфер i16, rsi — размер в байтах.
        0x502 => {
            registers[14] =
                crate::drivers::audio::write(first as u32, second as u32) as u64;
        }

        // getpid
        39 => {
            registers[14] = 1;
        }

        // gettimeofday(seconds, micros)
        96 => {
            registers[14] = crate::syscall_gettimeofday(first, second);
        }

        // exit / exit_group
        60 | 231 => {
            unsafe {
                EXIT_CODE = first as i32;
                elf64_exit();
            }
        }

        _ => {
            registers[14] = u64::MAX;
        }
    }
}

/// Проверяет аргументы графического вызова старой i386-программы и
/// передаёт их SDK. Битые указатели/размеры не должны портить экран.
fn dispatch_sdk32(pointer: u64) -> u64 {
    if pointer == 0 || pointer >= 0x1_0000_0000 {
        return u32::MAX as u64;
    }

    let call = unsafe { core::ptr::read_unaligned(pointer as *const pdesk::sdk::Call) };

    if call.op > 64
        || call.w < 0
        || call.h < 0
        || call.w > 8192
        || call.h > 8192
        || call.x < -8192
        || call.y < -8192
        || call.x > 8192
        || call.y > 8192
    {
        return u32::MAX as u64;
    }

    let mut call = call;
    unsafe { pdesk::sdk::dispatch(&mut call) as u32 as u64 }
}

/// Обработчик `int 0x80` для программ в режиме совместимости (i386 ABI).
fn syscall_handler32(registers: &mut [u64; 22]) {
    let number = (registers[14] & 0xffff_ffff) as u32;
    let ebx = registers[13] & 0xffff_ffff;
    let ecx = registers[12] & 0xffff_ffff;
    let edx = registers[11] & 0xffff_ffff;

    let result: u64 = match number {
        // exit / exit_group
        1 | 252 => {
            crate::exec32::force_exit(ebx as i32);
        }

        // read(fd, buf, count)
        3 => crate::sysfile::read(ebx as u32, ecx as u32, edx as u32) as u32 as u64,

        // write(fd, buf, count)
        4 => crate::sysfile::write(ebx as u32, ecx as u32, edx as u32) as u32 as u64,

        // open(path, flags, mode)
        5 => crate::sysfile::open(ebx as u32, ecx as u32, edx as u32) as u32 as u64,

        // close(fd)
        6 => crate::sysfile::close(ebx as u32) as u32 as u64,

        // lseek(fd, offset, whence)
        19 => crate::sysfile::lseek(ebx as u32, ecx as i32, edx as u32) as u32 as u64,

        // brk(addr)
        45 => crate::syscall_brk(ebx) as u32 as u64,

        // gettimeofday(seconds, micros)
        78 => crate::syscall_gettimeofday(ebx, ecx),

        // mprotect: страницы уже доступны на запись.
        125 => 0,

        // set_thread_area: статическим программам не нужен.
        243 => 0,

        // Графический вызов SDK PDesk (i386 ABI).
        0x500 => dispatch_sdk32(ebx),

        // pdesk_spawn: EBX — путь, ECX — argv, EDX — envp,
        // ESI — flags, EDI — &exit_code.
        0x501 => {
            let mut path = [0u8; 512];
            let pointer = ebx as *const u8;
            let mut length = 0usize;

            if !pointer.is_null() {
                while length < path.len() {
                    let byte = unsafe { core::ptr::read_volatile(pointer.add(length)) };
                    if byte == 0 {
                        break;
                    }
                    path[length] = byte;
                    length += 1;
                }
            }

            let flags = (registers[10] & 0xffff_ffff) as u32;
            let exit_pointer = (registers[9] & 0xffff_ffff) as *mut i32;
            let result = if flags != 0 {
                -22i32
            } else {
                crate::exec32::spawn(&path[..length], exit_pointer)
            };
            result as u32 as u64
        }

        // PCM-вывод.
        0x502 => crate::drivers::audio::write(ebx as u32, ecx as u32) as u32 as u64,

        _ => 0xffff_ffff,
    };

    registers[14] = result;
}

/// Возвращает управление из программы в ядро после `exit`.
pub fn active() -> bool {
    unsafe { ACTIVE }
}

pub fn force_exit(code: i32) -> ! {
    unsafe {
        EXIT_CODE = code;
        elf64_exit();
    }

    unreachable!()
}
