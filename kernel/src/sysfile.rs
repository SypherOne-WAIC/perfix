//! Файловые системные вызовы для сторонних программ.
//!
//! Программы, собранные с plibc, работают с обычными POSIX-дескрипторами:
//! `open`, `read`, `write`, `lseek`, `close`. Дескрипторы 0/1/2 отданы
//! консоли, остальные ссылаются на файлы выбранного раздела.
//!
//! Запись буферизуется в памяти: файл читается целиком при открытии на
//! запись и записывается обратно при `close` или завершении программы.
//! Такой подход не требует переписывать файловую систему на каждый
//! небольшой `write` и хорошо подходит для тестовых программ.

use crate::arena;
use crate::disk::FsKind;
use crate::fs::{self, FileLocation};
use crate::shell;

/// Максимальное число одновременно открытых файлов.
///
/// Дескрипторы 0/1/2 зарезервированы за консолью, поэтому таблица
/// начинается с индекса 3.
pub const MAX_FILES: usize = 11;
const FIRST_FILE_FD: usize = 3;

/// Максимальный размер файла, открытого на запись.
pub const FILE_BUFFER_SIZE: usize = 512 * 1024;

/// Максимальная длина пути, принимаемого от программы.
const PATH_MAX: usize = 512;

const O_WRONLY: u32 = 0o1;
const O_RDWR: u32 = 0o2;
const O_CREAT: u32 = 0o100;
const O_TRUNC: u32 = 0o1000;
const O_APPEND: u32 = 0o2000;

const SEEK_SET: u32 = 0;
const SEEK_CUR: u32 = 1;
const SEEK_END: u32 = 2;

/// Описание открытого файла.
#[derive(Clone, Copy)]
struct File {
    used: bool,
    readable: bool,
    writable: bool,
    append: bool,
    dirty: bool,
    kind: FsKind,
    device: usize,
    start_lba: u32,
    sectors: u32,
    path: [u8; PATH_MAX],
    path_len: usize,
    offset: u64,
    length: u64,
    buffer: *mut u8,
    capacity: usize,
}

const EMPTY_FILE: File = File {
    used: false,
    readable: false,
    writable: false,
    append: false,
    dirty: false,
    kind: FsKind::Other,
    device: 0,
    start_lba: 0,
    sectors: 0,
    path: [0; PATH_MAX],
    path_len: 0,
    offset: 0,
    length: 0,
    buffer: core::ptr::null_mut(),
    capacity: 0,
};

static mut FILES: [File; MAX_FILES] = [EMPTY_FILE; MAX_FILES];

impl File {
    fn location(&self) -> Option<FileLocation> {
        FileLocation::new(
            self.kind,
            self.device,
            self.start_lba,
            self.sectors,
            &self.path[..self.path_len],
        )
    }
}

/// Сбрасывает таблицу дескрипторов. Вызывается перед запуском программы.
pub fn reset() {
    unsafe {
        for index in 0..MAX_FILES {
            FILES[index] = EMPTY_FILE;
        }
    }
}

/// Сбрасывает изменённые файлы и закрывает все дескрипторы.
pub fn close_all() {
    for index in 0..MAX_FILES {
        close(index as u32);
    }

    reset();
}

fn slot(index: usize) -> &'static mut File {
    unsafe { &mut FILES[index] }
}

fn allocate_file() -> Option<usize> {
    for index in FIRST_FILE_FD..MAX_FILES {
        if !slot(index).used {
            return Some(index);
        }
    }

    None
}

/// Копирует строку из памяти программы, ограничивая длину.
unsafe fn read_c_string(pointer: u32, output: &mut [u8]) -> Option<usize> {
    if pointer == 0 {
        return None;
    }

    let bytes = unsafe {
        core::slice::from_raw_parts(pointer as *const u8, output.len())
    };

    for (index, &byte) in bytes.iter().enumerate() {
        if byte == 0 {
            output[..index].copy_from_slice(&bytes[..index]);
            return Some(index);
        }
    }

    None
}

/// `open(path, flags, mode)`.
pub fn open(path_pointer: u32, flags: u32) -> i32 {
    let mut path = [0u8; PATH_MAX];
    let length = match unsafe { read_c_string(path_pointer, &mut path) } {
        Some(length) if length > 0 => length,
        _ => return -1,
    };

    let mut resolved_path = [0u8; PATH_MAX];
    let location = match shell::parse_file_location(&path[..length], &mut resolved_path) {
        Ok(location) => location,
        Err(_) => return -1,
    };

    let access = flags & 0o3;
    let readable = access != O_WRONLY;
    let writable = access == O_WRONLY || access == O_RDWR;
    let create = flags & O_CREAT != 0;
    let truncate = flags & O_TRUNC != 0;

    let mut size = match fs::file_size(&location) {
        Ok(size) => size,
        Err(fs::TransferError::NotFound) if create => {
            if fs::write_file(&location, &[]).is_err() {
                return -1;
            }
            0
        }
        Err(_) => return -1,
    };

    if truncate && writable {
        if fs::write_file(&location, &[]).is_err() {
            return -1;
        }
        size = 0;
    }

    if size as usize > FILE_BUFFER_SIZE && writable {
        return -1;
    }

    let index = match allocate_file() {
        Some(index) => index,
        None => return -1,
    };

    let file = slot(index);
    file.used = true;
    file.readable = readable;
    file.writable = writable;
    file.append = flags & O_APPEND != 0;
    file.dirty = false;
    file.kind = location.kind;
    file.device = location.device;
    file.start_lba = location.start_lba;
    file.sectors = location.sectors;

    let path = location.path();
    file.path_len = path.len().min(PATH_MAX);
    file.path[..file.path_len].copy_from_slice(&path[..file.path_len]);
    file.offset = 0;
    file.length = size;
    file.buffer = core::ptr::null_mut();
    file.capacity = 0;

    if writable {
        let buffer = match arena::allocate(FILE_BUFFER_SIZE, 16) {
            Some(buffer) => buffer,
            None => {
                file.used = false;
                return -1;
            }
        };

        if size > 0 {
            if fs::read_file(&location, &mut buffer[..size as usize]).is_err() {
                file.used = false;
                return -1;
            }
        }

        file.buffer = buffer.as_mut_ptr();
        file.capacity = FILE_BUFFER_SIZE;
    }

    if file.append {
        file.offset = size;
    }

    index as i32
}

/// `close(fd)`.
pub fn close(fd: u32) -> i32 {
    let index = fd as usize;

    if index >= MAX_FILES {
        return -1;
    }

    let file = slot(index);

    if !file.used {
        return -1;
    }

    let mut result = 0;

    if file.writable && file.dirty {
        if let Some(location) = file.location() {
            let length = file.length as usize;

            if length > file.capacity {
                result = -1;
            } else {
                let data = unsafe {
                    core::slice::from_raw_parts(file.buffer, length)
                };

                if fs::write_file(&location, data).is_err() {
                    result = -1;
                }
            }
        } else {
            result = -1;
        }
    }

    *file = EMPTY_FILE;
    result
}

/// Читает один байт с клавиатуры консоли.
///
/// Используется стандартным вводом программ (например, интерактивным REPL):
/// `read(0, &c, 1)` блокируется до нажатия клавиши.
fn read_console(pointer: u32, count: u32) -> i32 {
    if pointer == 0 || count == 0 {
        return 0;
    }

    loop {
        let byte = match crate::keyboard::read_key() {
            crate::keyboard::Key::None => {
                unsafe {
                    core::arch::asm!("pause", options(nomem, nostack, preserves_flags));
                }
                continue;
            }
            crate::keyboard::Key::Character(byte) => byte,
            crate::keyboard::Key::Enter => b'\n',
            crate::keyboard::Key::Backspace => 8,
            crate::keyboard::Key::Tab => b'\t',
            crate::keyboard::Key::Escape => 27,
            crate::keyboard::Key::Delete => 127,
            crate::keyboard::Key::Control(letter) => {
                letter.wrapping_sub(b'a').wrapping_add(1)
            }
            crate::keyboard::Key::LayoutChanged => continue,
            _ => continue,
        };

        unsafe {
            core::ptr::write_volatile(pointer as *mut u8, byte);
        }

        return 1;
    }
}

/// `read(fd, buffer, count)`.
pub fn read(fd: u32, pointer: u32, count: u32) -> i32 {
    if pointer == 0 {
        return -1;
    }

    // Стандартный ввод подключён к клавиатуре.
    if fd == 0 {
        return read_console(pointer, count);
    }

    let index = fd as usize;

    if index >= MAX_FILES {
        return -1;
    }

    let file = slot(index);

    if !file.used || !file.readable {
        return -1;
    }

    let count = count as usize;
    let output = unsafe {
        core::slice::from_raw_parts_mut(pointer as *mut u8, count)
    };

    let available = file.length.saturating_sub(file.offset);

    if available == 0 {
        return 0;
    }

    let wanted = count.min(available as usize);

    let read = if !file.buffer.is_null() {
        unsafe {
            core::ptr::copy_nonoverlapping(
                file.buffer.add(file.offset as usize),
                output.as_mut_ptr(),
                wanted,
            );
        }
        wanted
    } else {
        let Some(location) = file.location() else {
            return -1;
        };

        match fs::read_file_at(&location, file.offset, &mut output[..wanted]) {
            Ok(read) => read,
            Err(_) => return -1,
        }
    };

    file.offset += read as u64;
    read as i32
}

/// `write(fd, buffer, count)`.
pub fn write(fd: u32, pointer: u32, count: u32) -> i32 {
    if pointer == 0 && count != 0 {
        return -1;
    }

    if fd == 1 || fd == 2 {
        crate::exec::write_output(pointer, count);
        return count as i32;
    }

    let index = fd as usize;

    if index >= MAX_FILES {
        return -1;
    }

    let file = slot(index);

    if !file.used || !file.writable || file.buffer.is_null() {
        return -1;
    }

    let count = count as usize;

    if file.offset > file.capacity as u64
        || count > file.capacity
        || file.offset as usize + count > file.capacity
    {
        return -1;
    }

    if file.append {
        file.offset = file.length;
    }

    let start = file.offset as usize;
    let end = start + count;

    let source = unsafe {
        core::slice::from_raw_parts(pointer as *const u8, count)
    };

    unsafe {
        core::ptr::copy_nonoverlapping(source.as_ptr(), file.buffer.add(start), count);
    }

    // Заполняем нулями «дыру», если запись началась за концом файла.
    if start as u64 > file.length {
        let gap_start = file.length as usize;

        unsafe {
            core::ptr::write_bytes(file.buffer.add(gap_start), 0, start - gap_start);
        }
    }

    if end as u64 > file.length {
        file.length = end as u64;
    }

    file.offset = end as u64;
    file.dirty = true;
    count as i32
}

/// `lseek(fd, offset, whence)`.
pub fn lseek(fd: u32, offset: i32, whence: u32) -> i32 {
    let index = fd as usize;

    if index >= MAX_FILES {
        return -1;
    }

    let file = slot(index);

    if !file.used {
        return -1;
    }

    let base = match whence {
        SEEK_SET => 0i64,
        SEEK_CUR => file.offset as i64,
        SEEK_END => file.length as i64,
        _ => return -1,
    };

    let position = base + offset as i64;

    if position < 0 || position > FILE_BUFFER_SIZE as i64 {
        return -1;
    }

    file.offset = position as u64;
    position as i32
}
