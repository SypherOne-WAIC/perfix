// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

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
use crate::errno;
use crate::fs::{self, FileLocation};
use crate::shell;
use crate::usercopy;

/// Максимальное число дескрипторов у одного процесса.
///
/// Дескрипторы 0/1/2 зарезервированы за консолью, поэтому файлы
/// начинаются с индекса 3.
pub const MAX_FDS: usize = 16;

/// Максимальное число открытых описаний файлов во всей системе.
///
/// Описание общее для всех дескрипторов, полученных через `fork`, поэтому
/// оно хранит счётчик ссылок и единый offset.
const MAX_OPEN_FILES: usize = 64;

const FIRST_FILE_FD: usize = 3;

/// Число записей в таблице процессов (совпадает с `process::MAX_PROCESSES`).
const PROCESS_SLOTS: usize = 16;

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

/// Переводит ошибку файловой системы в отрицательный `errno`.
fn transfer_errno(error: fs::TransferError) -> i32 {
    use crate::fs::TransferError;

    -match error {
        TransferError::NotFound => errno::ENOENT,
        TransferError::IsDirectory => errno::EISDIR,
        TransferError::NotFile => errno::ENOTDIR,
        TransferError::TooLarge => errno::EFBIG,
        TransferError::NoSpace => errno::ENOSPC,
        TransferError::ReadOnly | TransferError::UnsafeWrite => errno::EROFS,
        TransferError::Unsupported => errno::EOPNOTSUPP,
        TransferError::AlreadyExists => errno::EEXIST,
        TransferError::DirectoryNotEmpty => errno::ENOTEMPTY,
        TransferError::InvalidName => errno::EINVAL,
        TransferError::PartitionNotFound | TransferError::NotExfat => errno::ENODEV,
        _ => errno::EIO,
    }
}

/// Описание открытого файла.
#[derive(Clone, Copy)]
struct File {
    used: bool,
    refs: u16,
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
    refs: 0,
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

static mut FILES: [File; MAX_OPEN_FILES] = [EMPTY_FILE; MAX_OPEN_FILES];

/// Таблица дескрипторов каждого процесса: индекс описания или -1.
static mut FD_TABLES: [[i16; MAX_FDS]; PROCESS_SLOTS] =
    [[-1; MAX_FDS]; PROCESS_SLOTS];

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

/// Сбрасывает все описания и таблицы дескрипторов.
///
/// Используется legacy-ветками, где процессы ещё не разделены. В i386
/// POSIX-ветке таблица принадлежит процессу и очищается через
/// [`initialize_process`]/[`close_process`].
#[allow(dead_code)]
pub fn reset() {
    unsafe {
        for index in 0..MAX_OPEN_FILES {
            FILES[index] = EMPTY_FILE;
        }

        for table in 0..PROCESS_SLOTS {
            for fd in 0..MAX_FDS {
                FD_TABLES[table][fd] = -1;
            }
        }
    }
}

/// Слот таблицы дескрипторов текущего процесса.
#[cfg(target_arch = "x86")]
fn current_slot() -> usize {
    crate::process::current_index().unwrap_or(0)
}

#[cfg(not(target_arch = "x86"))]
fn current_slot() -> usize {
    0
}

/// Готовит таблицу дескрипторов нового процесса.
///
/// Если передан родитель, дескрипторы копируются, а общие описания
/// получают ещё одну ссылку: `fork` не должен закрывать файлы родителя.
#[cfg(target_arch = "x86")]
pub fn initialize_process(pid: u32, parent: Option<u32>) {
    let Some(slot_index) = crate::process::index_of(pid) else {
        return;
    };

    unsafe {
        FD_TABLES[slot_index] = [-1; MAX_FDS];

        if let Some(parent_pid) = parent {
            if let Some(parent_index) = crate::process::index_of(parent_pid) {
                if parent_index != slot_index {
                    FD_TABLES[slot_index] = FD_TABLES[parent_index];

                    for fd in FIRST_FILE_FD..MAX_FDS {
                        let description = FD_TABLES[slot_index][fd];

                        if description >= 0 {
                            let file = &mut FILES[description as usize];

                            if file.used {
                                file.refs = file.refs.saturating_add(1);
                            } else {
                                FD_TABLES[slot_index][fd] = -1;
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(not(target_arch = "x86"))]
pub fn initialize_process(_pid: u32, _parent: Option<u32>) {}

/// Наследует дескрипторы родителя при `fork`.
#[cfg(target_arch = "x86")]
pub fn inherit_process(parent_pid: u32, child_pid: u32) {
    initialize_process(child_pid, Some(parent_pid));
}

#[cfg(not(target_arch = "x86"))]
pub fn inherit_process(_parent_pid: u32, _child_pid: u32) {}

fn fd_description(fd: u32) -> Option<usize> {
    let index = fd as usize;

    if index >= MAX_FDS {
        return None;
    }

    unsafe {
        let description = FD_TABLES[current_slot()][index];

        if description >= 0 {
            Some(description as usize)
        } else {
            None
        }
    }
}

fn set_fd(fd: usize, description: i16) {
    unsafe {
        FD_TABLES[current_slot()][fd] = description;
    }
}

fn allocate_fd() -> Option<usize> {
    let slot_index = current_slot();

    unsafe {
        for fd in FIRST_FILE_FD..MAX_FDS {
            if FD_TABLES[slot_index][fd] < 0 {
                return Some(fd);
            }
        }
    }

    None
}

fn allocate_file() -> Option<usize> {
    unsafe {
        for index in 0..MAX_OPEN_FILES {
            if !FILES[index].used {
                return Some(index);
            }
        }
    }

    None
}

fn slot(index: usize) -> &'static mut File {
    unsafe { &mut FILES[index] }
}

/// Закрывает все дескрипторы одного слота таблицы.
fn close_slot(slot_index: usize) {
    unsafe {
        for fd in 0..MAX_FDS {
            let description = FD_TABLES[slot_index][fd];

            if description >= 0 {
                FD_TABLES[slot_index][fd] = -1;
                release_description(description as usize);
            }
        }
    }
}

/// Закрывает все дескрипторы процесса.
#[cfg(target_arch = "x86")]
pub fn close_process(pid: u32) {
    if let Some(slot_index) = crate::process::index_of(pid) {
        close_slot(slot_index);
    }
}

#[cfg(not(target_arch = "x86"))]
pub fn close_process(_pid: u32) {
    close_slot(0);
}

/// Сбрасывает изменённый файл на диск.
fn flush_file(file: &File) -> i32 {
    if !file.writable || !file.dirty {
        return 0;
    }

    let Some(location) = file.location() else {
        return -errno::EIO;
    };

    let length = file.length as usize;

    if length > file.capacity {
        return -errno::EFBIG;
    }

    let data = unsafe {
        core::slice::from_raw_parts(file.buffer, length)
    };

    match fs::write_file(&location, data) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

/// Убирает одну ссылку на описание; последняя ссылка сбрасывает файл.
fn release_description(index: usize) -> i32 {
    let file = slot(index);

    if !file.used {
        return -errno::EBADF;
    }

    if file.refs > 1 {
        file.refs -= 1;
        return 0;
    }

    let result = flush_file(file);
    *file = EMPTY_FILE;
    result
}

/// `open(path, flags, mode)`.
pub fn open(path_pointer: u32, flags: u32) -> i32 {
    let mut path = [0u8; PATH_MAX];
    let length = match usercopy::copy_c_string(&mut path, path_pointer) {
        Some(length) if length > 0 => length,
        Some(_) => return -errno::EINVAL,
        None => return -errno::EFAULT,
    };

    let mut resolved_path = [0u8; PATH_MAX];
    let location = match shell::parse_file_location(&path[..length], &mut resolved_path) {
        Ok(location) => location,
        Err(message) => {
            let code = if message == b"Path is too long" {
                errno::ENAMETOOLONG
            } else {
                errno::ENOENT
            };
            return -code;
        }
    };

    // Дескриптор проверяем до создания/усечения файла: при EMFILE
    // побочных изменений на диске быть не должно.
    let fd = match allocate_fd() {
        Some(fd) => fd,
        None => return -errno::EMFILE,
    };

    let access = flags & 0o3;
    let readable = access != O_WRONLY;
    let writable = access == O_WRONLY || access == O_RDWR;
    let create = flags & O_CREAT != 0;
    let truncate = flags & O_TRUNC != 0;

    let mut size = match fs::file_size(&location) {
        Ok(size) => size,
        Err(fs::TransferError::NotFound) if create => {
            if let Err(error) = fs::write_file(&location, &[]) {
                return transfer_errno(error);
            }
            0
        }
        Err(error) => return transfer_errno(error),
    };

    if truncate && writable {
        if let Err(error) = fs::write_file(&location, &[]) {
            return transfer_errno(error);
        }
        size = 0;
    }

    if size as usize > FILE_BUFFER_SIZE && writable {
        return -errno::EFBIG;
    }

    let index = match allocate_file() {
        Some(index) => index,
        None => return -errno::EMFILE,
    };

    let file = slot(index);
    file.used = true;
    file.refs = 1;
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
                return -errno::ENOMEM;
            }
        };

        if size > 0 {
            if let Err(error) = fs::read_file(&location, &mut buffer[..size as usize]) {
                file.used = false;
                return transfer_errno(error);
            }
        }

        file.buffer = buffer.as_mut_ptr();
        file.capacity = FILE_BUFFER_SIZE;
    }

    if file.append {
        file.offset = size;
    }

    set_fd(fd, index as i16);
    fd as i32
}

/// `close(fd)`.
pub fn close(fd: u32) -> i32 {
    let index = fd as usize;

    if index >= MAX_FDS {
        return -errno::EBADF;
    }

    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    set_fd(index, -1);
    release_description(description)
}

/// Читает один байт с клавиатуры консоли.
///
/// Используется стандартным вводом программ (например, интерактивным REPL):
/// `read(0, &c, 1)` блокируется до нажатия клавиши. Специальные клавиши
/// превращаются в те же escape-последовательности, что присылает обычный
/// терминал VT100, чтобы readline MicroPython понимал стрелки, Home/End
/// и Delete.
fn read_console(pointer: u32, count: u32) -> i32 {
    if count == 0 {
        return 0;
    }

    if pointer == 0 {
        return -errno::EFAULT;
    }

    // Хвост escape-последовательности, не поместившийся в текущий read().
    static mut QUEUE: [u8; 8] = [0; 8];
    static mut QUEUE_LEN: usize = 0;
    static mut QUEUE_POS: usize = 0;

    let count = count as usize;

    if !usercopy::access(pointer, count, true) {
        return -errno::EFAULT;
    }

    let output = unsafe { core::slice::from_raw_parts_mut(pointer as *mut u8, count) };

    // Сначала отдаём то, что осталось от предыдущей специальной клавиши.
    let mut written = 0usize;

    unsafe {
        while written < count && QUEUE_POS < QUEUE_LEN {
            output[written] = QUEUE[QUEUE_POS];
            written += 1;
            QUEUE_POS += 1;
        }
    }

    if written > 0 {
        return written as i32;
    }

    let (bytes, length) = loop {
        match crate::keyboard::read_key() {
            crate::keyboard::Key::None => {
                unsafe {
                    core::arch::asm!("pause", options(nomem, nostack, preserves_flags));
                }
                continue;
            }
            crate::keyboard::Key::LayoutChanged => continue,
            key => break key_bytes(key),
        }
    };

    let take = length.min(count);

    unsafe {
        output[..take].copy_from_slice(&bytes[..take]);

        QUEUE = [0; 8];
        QUEUE[..length - take].copy_from_slice(&bytes[take..length]);
        QUEUE_LEN = length - take;
        QUEUE_POS = 0;
    }

    take as i32
}

/// Представление клавиши в байтах терминала.
fn key_bytes(key: crate::keyboard::Key) -> ([u8; 8], usize) {
    use crate::keyboard::Key;

    let mut bytes = [0u8; 8];

    match key {
        Key::Character(byte) => {
            bytes[0] = byte;
            (bytes, 1)
        }
        Key::Enter => {
            bytes[0] = b'\n';
            (bytes, 1)
        }
        Key::Backspace => {
            bytes[0] = 8;
            (bytes, 1)
        }
        Key::Tab => {
            bytes[0] = b'\t';
            (bytes, 1)
        }
        Key::Escape => {
            bytes[0] = 27;
            (bytes, 1)
        }
        Key::Delete => {
            bytes[..4].copy_from_slice(b"\x1b[3~");
            (bytes, 4)
        }
        Key::ArrowUp => {
            bytes[..3].copy_from_slice(b"\x1b[A");
            (bytes, 3)
        }
        Key::ArrowDown => {
            bytes[..3].copy_from_slice(b"\x1b[B");
            (bytes, 3)
        }
        Key::ArrowRight => {
            bytes[..3].copy_from_slice(b"\x1b[C");
            (bytes, 3)
        }
        Key::ArrowLeft => {
            bytes[..3].copy_from_slice(b"\x1b[D");
            (bytes, 3)
        }
        Key::Home => {
            bytes[..3].copy_from_slice(b"\x1b[H");
            (bytes, 3)
        }
        Key::End => {
            bytes[..3].copy_from_slice(b"\x1b[F");
            (bytes, 3)
        }
        Key::PageUp => {
            bytes[..4].copy_from_slice(b"\x1b[5~");
            (bytes, 4)
        }
        Key::PageDown => {
            bytes[..4].copy_from_slice(b"\x1b[6~");
            (bytes, 4)
        }
        Key::Control(letter) => {
            bytes[0] = letter.wrapping_sub(b'a').wrapping_add(1);
            (bytes, 1)
        }
        Key::LayoutChanged | Key::None | Key::PrintScreen => (bytes, 0),
    }
}

/// `read(fd, buffer, count)`.
pub fn read(fd: u32, pointer: u32, count: u32) -> i32 {
    // Стандартный ввод подключён к клавиатуре.
    if fd == 0 {
        return read_console(pointer, count);
    }

    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    let file = slot(description);

    if !file.used || !file.readable {
        return -errno::EBADF;
    }

    if count == 0 {
        return 0;
    }

    if pointer == 0 {
        return -errno::EFAULT;
    }

    let count = count as usize;

    if !usercopy::access(pointer, count, true) {
        return -errno::EFAULT;
    }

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
            return -errno::EIO;
        };

        match fs::read_file_at(&location, file.offset, &mut output[..wanted]) {
            Ok(read) => read,
            Err(error) => return transfer_errno(error),
        }
    };

    file.offset += read as u64;
    read as i32
}

/// `write(fd, buffer, count)`.
pub fn write(fd: u32, pointer: u32, count: u32) -> i32 {
    if fd == 1 || fd == 2 {
        if count == 0 {
            return 0;
        }

        if pointer == 0 {
            return -errno::EFAULT;
        }

        return crate::exec::write_output(pointer, count) as i32;
    }

    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    let file = slot(description);

    if !file.used || !file.writable || file.buffer.is_null() {
        return -errno::EBADF;
    }

    if count == 0 {
        return 0;
    }

    if pointer == 0 {
        return -errno::EFAULT;
    }

    if !usercopy::access(pointer, count as usize, false) {
        return -errno::EFAULT;
    }

    let count = count as usize;

    if file.offset > file.capacity as u64
        || count > file.capacity
        || file.offset as usize + count > file.capacity
    {
        return -errno::EFBIG;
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
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    let file = slot(description);

    if !file.used {
        return -errno::EBADF;
    }

    let base = match whence {
        SEEK_SET => 0i64,
        SEEK_CUR => file.offset as i64,
        SEEK_END => file.length as i64,
        _ => return -errno::EINVAL,
    };

    let position = base + offset as i64;
    // Записываемые файлы держим в буфере ограниченного размера, а
    // read-only файлы читаются с диска и могут быть больше буфера.
    let limit = if file.buffer.is_null() {
        file.length as i64
    } else {
        FILE_BUFFER_SIZE as i64
    };

    if position < 0 || position > limit {
        return -errno::EINVAL;
    }

    file.offset = position as u64;
    position as i32
}
