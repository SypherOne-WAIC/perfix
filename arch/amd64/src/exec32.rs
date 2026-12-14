// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Загрузка и запуск статических 32-битных ELF (Linux i386 ABI).
//!
//! Программа выполняется в режиме совместимости IA-32e: 32-битный код
//! и 32-битные адреса, но страничная адресация и обработчики прерываний
//! остаются 64-битными. Все адреса программы обязаны быть ниже 4 ГиБ —
//! это выполнено, потому что ядро тождественно отображает первые 4 ГиБ.

use crate::fsbridge;

const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ET_EXEC: u16 = 2;
const EM_386: u16 = 3;
const PT_LOAD: u32 = 1;
const MIN_VADDR: u64 = 0x0400_0000;
const MAX_VADDR: u64 = 0x1_0000_0000;
const STACK_SIZE: usize = 256 * 1024;

static mut EXIT_CODE: i32 = 0;
static mut ACTIVE: bool = false;

/// Максимум вложенных запусков ELF32 через pdesk_spawn.
const MAX_NEST: usize = 8;
const MAX_SEGMENTS: usize = 16;

#[derive(Clone, Copy)]
struct Segment {
    vaddr: u64,
    len: u64,
}

const SEGMENT_EMPTY: Segment = Segment { vaddr: 0, len: 0 };

static mut SEGMENTS: [[Segment; MAX_SEGMENTS]; MAX_NEST] =
    [[SEGMENT_EMPTY; MAX_SEGMENTS]; MAX_NEST];
static mut SEGMENT_COUNTS: [usize; MAX_NEST] = [0; MAX_NEST];
static mut SPAWN_DEPTH: usize = 0;
static mut CHILD_ENTERED: bool = false;
static mut CHILD_EXIT: i32 = 0;

unsafe extern "C" {
    fn compat32_enter(entry: u32, stack_top: u32);
    fn compat32_exit();
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Загружает ELF32-программу и выполняет её. Возвращает код выхода.
pub fn run_path(path: &[u8]) -> Result<i32, &'static [u8]> {
    run_path_at(path, 0)
}

/// Запускает ELF32 на указанном уровне вложенности.
fn run_path_at(path: &[u8], level: usize) -> Result<i32, &'static [u8]> {
    if level >= MAX_NEST {
        return Err(b"spawn depth limit");
    }

    unsafe {
        SEGMENT_COUNTS[level] = 0;
    }

    let size = fsbridge::file_size(path)? as usize;

    if size < 52 || size > 8 * 1024 * 1024 {
        return Err(b"bad ELF32 size");
    }

    let address = crate::memory::arena_alloc(size, 16)
        .ok_or(b"out of memory for ELF32" as &'static [u8])?;

    let image = unsafe {
        core::slice::from_raw_parts_mut(address as *mut u8, size)
    };

    let read = fsbridge::read_file_range(path, 0, image)?;

    if read < 52 {
        return Err(b"short ELF32");
    }

    let image = &image[..read];

    if image.get(0..4) != Some(&ELF_MAGIC[..]) || image[4] != 1 {
        return Err(b"not an ELF32 file");
    }

    if read_u16(image, 16) != Some(ET_EXEC) || read_u16(image, 18) != Some(EM_386) {
        return Err(b"unsupported ELF32");
    }

    let entry = read_u32(image, 24).ok_or(b"bad ELF32 header" as &'static [u8])?;
    let phoff = read_u32(image, 28).ok_or(b"bad ELF32 header" as &'static [u8])? as usize;
    let phentsize = read_u16(image, 42).ok_or(b"bad ELF32 header" as &'static [u8])? as usize;
    let phnum = read_u16(image, 44).ok_or(b"bad ELF32 header" as &'static [u8])? as usize;

    if phentsize < 32 || phnum == 0 || phnum > 32 {
        return Err(b"bad ELF32 program headers");
    }

    for index in 0..phnum {
        let header = phoff + index * phentsize;
        let kind = read_u32(image, header).ok_or(b"bad program header" as &'static [u8])?;

        if kind != PT_LOAD {
            continue;
        }

        let offset = read_u32(image, header + 4).ok_or(b"bad program header" as &'static [u8])? as usize;
        let vaddr = read_u32(image, header + 8).ok_or(b"bad program header" as &'static [u8])? as u64;
        let filesz = read_u32(image, header + 16).ok_or(b"bad program header" as &'static [u8])? as usize;
        let memsz = read_u32(image, header + 20).ok_or(b"bad program header" as &'static [u8])? as usize;

        if vaddr < MIN_VADDR
            || vaddr + memsz as u64 > MAX_VADDR
            || offset + filesz > image.len()
        {
            return Err(b"ELF32 segment out of range");
        }

        if !crate::memory::is_usable(vaddr, memsz as u64) {
            return Err(b"ELF32 segment is not free memory");
        }

        unsafe {
            let count = SEGMENT_COUNTS[level];

            if count < MAX_SEGMENTS {
                SEGMENTS[level][count] = Segment {
                    vaddr,
                    len: memsz as u64,
                };
                SEGMENT_COUNTS[level] = count + 1;
            }
        }

        let destination = vaddr as *mut u8;

        unsafe {
            core::ptr::copy_nonoverlapping(image.as_ptr().add(offset), destination, filesz);

            for byte in 0..memsz.saturating_sub(filesz) {
                destination.add(filesz + byte).write(0);
            }
        }
    }

    // 32-битный стек: argc, argv[0], NULL, envp NULL.
    let stack = crate::memory::arena_alloc(STACK_SIZE, 16)
        .ok_or(b"out of memory for stack" as &'static [u8])?;

    let top = (stack + STACK_SIZE as u64) & !15;
    // argv[0] — строка с завершающим NUL, иначе libc читает мусор.
    let name_address = top - (path.len() + 1) as u64;

    unsafe {
        core::ptr::copy_nonoverlapping(path.as_ptr(), name_address as *mut u8, path.len());
        (name_address as *mut u8).add(path.len()).write(0);
    }

    // argc обязан лежать ровно по ESP: _start читает его оттуда.
    // Выравниваем вниз и резервируем 16 байт под argc/argv/envp.
    let stack_top = ((name_address & !15) - 16) as u32;

    unsafe {
        let pointer = stack_top as *mut u32;
        pointer.write(1); // argc
        pointer.add(1).write(name_address as u32); // argv[0]
        pointer.add(2).write(0); // argv[1]
        pointer.add(3).write(0); // envp[0]
    }

    if level == 0 {
        crate::sysfile::reset();
    }

    unsafe {
        EXIT_CODE = 0;
        ACTIVE = true;
        CHILD_ENTERED = true;
        compat32_enter(entry, stack_top);
        ACTIVE = false;
        CHILD_EXIT = EXIT_CODE;
        Ok(EXIT_CODE)
    }
}

/// Синхронно запускает дочернюю ELF32-программу.
///
/// Возвращает 0 при успехе (код в `exit_out`) или отрицательный errno.
pub fn spawn(path: &[u8], exit_out: *mut i32) -> i32 {
    let depth = unsafe { SPAWN_DEPTH };

    if depth >= MAX_NEST {
        return -16;
    }

    let mut resolved = [0u8; 512];

    let Some(length) = crate::shell::resolve_program(path, &mut resolved) else {
        return -2;
    };

    let child_path = &resolved[..length];

    if fsbridge::file_size(child_path).is_err() {
        return -2;
    }

    // Сохраняем содержимое сегментов родителя: загрузчик ELF32 копирует
    // дочерние сегменты по тем же виртуальным адресам (identity map).
    let segment_count = unsafe { SEGMENT_COUNTS[depth] };
    let mut saved = [core::ptr::null_mut::<u8>(); MAX_SEGMENTS];
    let mut saved_len = [0usize; MAX_SEGMENTS];

    for index in 0..segment_count {
        let segment = unsafe { SEGMENTS[depth][index] };
        let len = segment.len as usize;

        if len == 0 {
            continue;
        }

        let Some(buffer) = crate::memory::arena_alloc(len, 16) else {
            return -12;
        };

        unsafe {
            core::ptr::copy_nonoverlapping(
                segment.vaddr as *const u8,
                buffer as *mut u8,
                len,
            );
        }

        saved[index] = buffer as *mut u8;
        saved_len[index] = len;
    }

    let saved_exit = unsafe { EXIT_CODE };

    unsafe {
        SPAWN_DEPTH = depth + 1;
        CHILD_ENTERED = false;
        CHILD_EXIT = 0;
    }

    let result = run_path_at(child_path, depth + 1);

    unsafe {
        SPAWN_DEPTH = depth;
    }

    // Возвращаем сегменты родителя на место.
    for index in 0..segment_count {
        if saved[index].is_null() || saved_len[index] == 0 {
            continue;
        }

        let segment = unsafe { SEGMENTS[depth][index] };

        unsafe {
            core::ptr::copy_nonoverlapping(
                saved[index] as *const u8,
                segment.vaddr as *mut u8,
                saved_len[index],
            );
        }
    }

    unsafe {
        EXIT_CODE = saved_exit;
    }

    if result.is_err() {
        return -8;
    }

    if !unsafe { CHILD_ENTERED } {
        return -8;
    }

    if !exit_out.is_null() {
        unsafe {
            core::ptr::write_volatile(exit_out, CHILD_EXIT);
        }
    }

    0
}

/// Возвращает управление из 32-битной программы после `exit`.
pub fn active() -> bool {
    unsafe { ACTIVE }
}

pub fn force_exit(code: i32) -> ! {
    unsafe {
        EXIT_CODE = code;
        compat32_exit();
    }

    unreachable!()
}
