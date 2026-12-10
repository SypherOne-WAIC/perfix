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

    crate::sysfile::reset();

    unsafe {
        EXIT_CODE = 0;
        ACTIVE = true;
        compat32_enter(entry, stack_top);
        ACTIVE = false;
        Ok(EXIT_CODE)
    }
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
