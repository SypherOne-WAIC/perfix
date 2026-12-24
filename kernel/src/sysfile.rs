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
use crate::procfs;
use crate::shell;
use crate::usercopy;

/// Максимальное число дескрипторов у одного процесса.
pub const MAX_FDS: usize = 16;

/// Максимальное число открытых описаний файлов во всей системе.
///
/// Описание общее для всех дескрипторов, полученных через `fork`/`dup`,
/// поэтому оно хранит счётчик ссылок и единый offset.
const MAX_OPEN_FILES: usize = 64;

/// Максимальное число одновременно существующих каналов `pipe`.
const MAX_PIPES: usize = 8;

/// Размер буфера одного канала.
const PIPE_SIZE: usize = 1024;

/// Число записей в таблице процессов (совпадает с `process::MAX_PROCESSES`).
const PROCESS_SLOTS: usize = 16;

const FD_EMPTY: i16 = -1;
const CONSOLE_IN: i16 = -2;
const CONSOLE_OUT: i16 = -3;
const CONSOLE_TTY_RDONLY: i16 = -4;
const CONSOLE_TTY_WRONLY: i16 = -5;
const CONSOLE_TTY_RDWR: i16 = -6;

/// Флаг дескриптора, закрываемого при успешном `execve`.
const FD_CLOEXEC: u8 = 1;

const F_DUPFD: u32 = 0;
const F_GETFD: u32 = 1;
const F_SETFD: u32 = 2;
const F_GETFL: u32 = 3;
const F_SETFL: u32 = 4;
const F_DUPFD_CLOEXEC: u32 = 1030;

/// Максимальный размер файла, открытого на запись.
pub const FILE_BUFFER_SIZE: usize = 2 * 1024 * 1024;

/// Максимальная длина пути, принимаемого от программы.
const PATH_MAX: usize = 512;

const O_RDONLY: u32 = 0;
const O_WRONLY: u32 = 0o1;
const O_RDWR: u32 = 0o2;
const O_CREAT: u32 = 0o100;
const O_EXCL: u32 = 0o200;
const O_NOCTTY: u32 = 0o400;
const O_TRUNC: u32 = 0o1000;
const O_APPEND: u32 = 0o2000;
const O_NONBLOCK: u32 = 0o4000;
const O_DSYNC: u32 = 0o10000;
const O_SYNC: u32 = 0o4010000;
const O_CLOEXEC: u32 = 0o2000000;

const AT_FDCWD: i32 = -100;
const AT_SYMLINK_NOFOLLOW: u32 = 0x100;
const AT_EACCESS: u32 = 0x200;
const AT_REMOVEDIR: u32 = 0x200;
const AT_SYMLINK_FOLLOW: u32 = 0x400;
const AT_NO_AUTOMOUNT: u32 = 0x800;
const AT_EMPTY_PATH: u32 = 0x1000;
const AT_STATX_FORCE_SYNC: u32 = 0x2000;
const AT_STATX_DONT_SYNC: u32 = 0x4000;

/// Биты `stx_mask`/`mask` для `statx`.
const STATX_BASIC_STATS: u32 = 0x7ff;
const STATX__RESERVED: u32 = 0x8000_0000;

/// Размер Linux `struct statx`.
const STATX_SIZE: usize = 256;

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
        TransferError::PermissionDenied => errno::EACCES,
        TransferError::DirectoryNotEmpty => errno::ENOTEMPTY,
        TransferError::InvalidName => errno::EINVAL,
        TransferError::CrossDevice => errno::EXDEV,
        TransferError::Loop => errno::ELOOP,
        TransferError::NameTooLong => errno::ENAMETOOLONG,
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
    nonblock: bool,
    /// Биты `O_SYNC`/`O_DSYNC`: сбрасывать файл после каждой записи.
    sync: u32,
    console: bool,
    dirty: bool,
    /// Виртуальный файл `/proc`, содержимое синтезируется procfs.
    proc: bool,
    /// Открыт ли каталог (тогда `read` не используется, работает `getdents64`).
    directory: bool,
    /// Индекс канала или -1 для обычного файла.
    pipe: i16,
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
    nonblock: false,
    sync: 0,
    console: false,
    dirty: false,
    proc: false,
    directory: false,
    pipe: -1,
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

fn is_console_description(description: i16) -> bool {
    if description >= 0 {
        let file = slot(description as usize);
        return file.used && file.console;
    }

    matches!(
        description,
        CONSOLE_IN
            | CONSOLE_OUT
            | CONSOLE_TTY_RDONLY
            | CONSOLE_TTY_WRONLY
            | CONSOLE_TTY_RDWR
    )
}

fn console_readable(description: i16) -> bool {
    if description >= 0 {
        let file = slot(description as usize);
        return file.used && file.console && file.readable;
    }

    matches!(description, CONSOLE_IN | CONSOLE_TTY_RDONLY | CONSOLE_TTY_RDWR)
}

fn console_writable(description: i16) -> bool {
    if description >= 0 {
        let file = slot(description as usize);
        return file.used && file.console && file.writable;
    }

    matches!(description, CONSOLE_OUT | CONSOLE_TTY_WRONLY | CONSOLE_TTY_RDWR)
}

fn console_nonblock(description: i16) -> bool {
    description >= 0 && slot(description as usize).nonblock
}

/// Специальные пути терминала (`/dev/tty`, `/dev/console`). На amd64
/// отдельного tty-слоя пока нет, поэтому используются только обычные файлы.
fn console_open_path(path: &[u8], flags: u32) -> Option<i32> {
    #[cfg(target_arch = "x86")]
    {
        crate::tty::open_path(path, flags)
    }

    #[cfg(not(target_arch = "x86"))]
    {
        let _ = (path, flags);
        None
    }
}

fn console_tty_ioctl(request: u32, argument: u32) -> i32 {
    #[cfg(target_arch = "x86")]
    {
        crate::tty::ioctl(request, argument)
    }

    #[cfg(not(target_arch = "x86"))]
    {
        let _ = (request, argument);
        -errno::ENOTTY
    }
}

fn console_read(pointer: u32, count: u32, nonblock: bool) -> i32 {
    #[cfg(target_arch = "x86")]
    {
        crate::tty::read(pointer, count, nonblock)
    }

    #[cfg(not(target_arch = "x86"))]
    {
        let _ = nonblock;
        read_console(pointer, count)
    }
}

fn console_write(pointer: u32, count: u32) -> i32 {
    #[cfg(target_arch = "x86")]
    {
        crate::tty::write(pointer, count)
    }

    #[cfg(not(target_arch = "x86"))]
    {
        if count == 0 {
            return 0;
        }

        if pointer == 0 {
            return -errno::EFAULT;
        }

        crate::exec::write_output(pointer, count) as i32
    }
}

const INITIAL_FDS: [i16; MAX_FDS] = {
    let mut fds = [FD_EMPTY; MAX_FDS];
    fds[0] = CONSOLE_IN;
    fds[1] = CONSOLE_OUT;
    fds[2] = CONSOLE_OUT;
    fds
};

/// Таблица дескрипторов каждого процесса: индекс описания, -1 или
/// специальные значения консоли.
static mut FD_TABLES: [[i16; MAX_FDS]; PROCESS_SLOTS] =
    [INITIAL_FDS; PROCESS_SLOTS];

/// Флаги дескрипторов (`FD_CLOEXEC`) для каждого процесса.
static mut FD_FLAGS: [[u8; MAX_FDS]; PROCESS_SLOTS] =
    [[0; MAX_FDS]; PROCESS_SLOTS];

static mut PIPE_BUFFERS: [[u8; PIPE_SIZE]; MAX_PIPES] =
    [[0; PIPE_SIZE]; MAX_PIPES];
static mut PIPE_HEAD: [usize; MAX_PIPES] = [0; MAX_PIPES];
static mut PIPE_TAIL: [usize; MAX_PIPES] = [0; MAX_PIPES];
static mut PIPE_LEN: [usize; MAX_PIPES] = [0; MAX_PIPES];

/// Сколько открытых описаний читающего/пишущего конца есть у канала.
static mut PIPE_READERS: [u8; MAX_PIPES] = [0; MAX_PIPES];
static mut PIPE_WRITERS: [u8; MAX_PIPES] = [0; MAX_PIPES];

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
            FD_TABLES[table] = INITIAL_FDS;
            FD_FLAGS[table] = [0; MAX_FDS];
        }

        for pipe in 0..MAX_PIPES {
            PIPE_HEAD[pipe] = 0;
            PIPE_TAIL[pipe] = 0;
            PIPE_LEN[pipe] = 0;
            PIPE_READERS[pipe] = 0;
            PIPE_WRITERS[pipe] = 0;
        }
    }
}

/// Идентификаторы текущего процесса для проверки прав.
#[cfg(target_arch = "x86")]
const CALLER_MAX_GROUPS: usize = crate::process::MAX_GROUPS;
#[cfg(not(target_arch = "x86"))]
const CALLER_MAX_GROUPS: usize = 32;

#[derive(Clone, Copy)]
struct Caller {
    uid: u32,
    euid: u32,
    gid: u32,
    egid: u32,
    fsuid: u32,
    fsgid: u32,
    groups: [u32; CALLER_MAX_GROUPS],
    group_count: usize,
}

impl Caller {
    fn group_list(&self) -> &[u32] {
        &self.groups[..self.group_count]
    }
}

#[cfg(target_arch = "x86")]
fn current_credentials() -> Caller {
    let credentials = crate::process::current_credentials();

    // Временное повышение прав из `elev`: одна команда в консоли/pterm
    // выполняется с эффективными правами суперпользователя, включая
    // запущенные из неё ring-3 программы (например, pfpak).
    if crate::auth::is_elevated() {
        return Caller {
            uid: credentials.uid,
            euid: 0,
            gid: credentials.gid,
            egid: 0,
            fsuid: 0,
            fsgid: 0,
            groups: credentials.groups,
            group_count: credentials.group_count,
        };
    }

    Caller {
        uid: credentials.uid,
        euid: credentials.euid,
        gid: credentials.gid,
        egid: credentials.egid,
        fsuid: credentials.fsuid,
        fsgid: credentials.fsgid,
        groups: credentials.groups,
        group_count: credentials.group_count,
    }
}

#[cfg(not(target_arch = "x86"))]
fn current_credentials() -> Caller {
    Caller {
        uid: 0,
        euid: 0,
        gid: 0,
        egid: 0,
        fsuid: 0,
        fsgid: 0,
        groups: [0; CALLER_MAX_GROUPS],
        group_count: 0,
    }
}

#[cfg(target_arch = "x86")]
fn current_umask() -> u32 {
    crate::process::current_umask()
}

#[cfg(not(target_arch = "x86"))]
fn current_umask() -> u32 {
    0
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

/// Уступает процессор другому процессу при ожидании канала.
fn yield_current() {
    #[cfg(target_arch = "x86")]
    {
        crate::process::yield_now();
    }

    #[cfg(not(target_arch = "x86"))]
    {
        unsafe {
            core::arch::asm!("pause", options(nomem, nostack, preserves_flags));
        }
    }
}

/// Создаёт описание консольного дескриптора.
fn allocate_console_file(readable: bool, writable: bool, nonblock: bool) -> Option<i16> {
    let index = allocate_file()?;
    let file = slot(index);
    *file = EMPTY_FILE;
    file.used = true;
    file.refs = 1;
    file.readable = readable;
    file.writable = writable;
    file.nonblock = nonblock;
    file.console = true;
    Some(index as i16)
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
        FD_TABLES[slot_index] = INITIAL_FDS;
        FD_FLAGS[slot_index] = [0; MAX_FDS];

        if let Some(parent_pid) = parent {
            if let Some(parent_index) = crate::process::index_of(parent_pid) {
                if parent_index != slot_index {
                    FD_TABLES[slot_index] = FD_TABLES[parent_index];
                    FD_FLAGS[slot_index] = FD_FLAGS[parent_index];

                    for fd in 0..MAX_FDS {
                        let description = FD_TABLES[slot_index][fd];

                        if description >= 0 {
                            let file = &mut FILES[description as usize];

                            if file.used {
                                file.refs = file.refs.saturating_add(1);
                            } else {
                                FD_TABLES[slot_index][fd] = FD_EMPTY;
                                FD_FLAGS[slot_index][fd] = 0;
                            }
                        }
                    }
                }
            }
        } else {
            // Свежий процесс получает собственные описания консоли, чтобы
            // `O_NONBLOCK` и другие статус-флаги не делились с чужими
            // процессами. `fork` ниже копирует их как общие описания.
            if let (Some(input), Some(output)) = (
                allocate_console_file(true, false, false),
                allocate_console_file(false, true, false),
            ) {
                let output_file = slot(output as usize);
                output_file.refs = 2;
                FD_TABLES[slot_index] = [FD_EMPTY; MAX_FDS];
                FD_TABLES[slot_index][0] = input;
                FD_TABLES[slot_index][1] = output;
                FD_TABLES[slot_index][2] = output;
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

fn fd_description(fd: u32) -> Option<i16> {
    let index = fd as usize;

    if index >= MAX_FDS {
        return None;
    }

    unsafe {
        let description = FD_TABLES[current_slot()][index];

        if description == FD_EMPTY {
            None
        } else {
            Some(description)
        }
    }
}

fn set_fd(fd: usize, description: i16) {
    unsafe {
        FD_TABLES[current_slot()][fd] = description;
    }
}

fn fd_flags(fd: usize) -> u8 {
    unsafe { FD_FLAGS[current_slot()][fd] }
}

fn set_fd_flags(fd: usize, flags: u8) {
    unsafe {
        FD_FLAGS[current_slot()][fd] = flags;
    }
}

fn allocate_fd_from(minimum: usize) -> Option<usize> {
    let slot_index = current_slot();

    unsafe {
        for fd in minimum..MAX_FDS {
            if FD_TABLES[slot_index][fd] == FD_EMPTY {
                return Some(fd);
            }
        }
    }

    None
}

fn allocate_two_fds() -> Option<(usize, usize)> {
    let slot_index = current_slot();
    let mut first = None;

    unsafe {
        for fd in 0..MAX_FDS {
            if FD_TABLES[slot_index][fd] != FD_EMPTY {
                continue;
            }

            match first {
                None => first = Some(fd),
                Some(first_fd) => return Some((first_fd, fd)),
            }
        }
    }

    None
}

fn allocate_fd() -> Option<usize> {
    allocate_fd_from(0)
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

fn allocate_two_files() -> Option<(usize, usize)> {
    let first = allocate_file()?;
    let first_file = slot(first);
    first_file.used = true;
    first_file.refs = 1;

    let second = allocate_file();

    if second.is_none() {
        *first_file = EMPTY_FILE;
    }

    second.map(|second| (first, second))
}

fn retain_description(description: i16) {
    if description < 0 {
        return;
    }

    let file = slot(description as usize);

    if file.used {
        file.refs = file.refs.saturating_add(1);
    }
}

fn slot(index: usize) -> &'static mut File {
    unsafe { &mut FILES[index] }
}

fn release_pipe_endpoint(pipe: i16, reader: bool) {
    if pipe < 0 {
        return;
    }

    let index = pipe as usize;

    unsafe {
        if reader {
            PIPE_READERS[index] = PIPE_READERS[index].saturating_sub(1);
        } else {
            PIPE_WRITERS[index] = PIPE_WRITERS[index].saturating_sub(1);
        }

        if PIPE_READERS[index] == 0 && PIPE_WRITERS[index] == 0 {
            PIPE_HEAD[index] = 0;
            PIPE_TAIL[index] = 0;
            PIPE_LEN[index] = 0;
        }
    }
}

/// Закрывает дескриптор в указанном слоте таблицы.
fn close_slot_fd(slot_index: usize, fd: usize) {
    unsafe {
        let description = FD_TABLES[slot_index][fd];
        FD_TABLES[slot_index][fd] = FD_EMPTY;
        FD_FLAGS[slot_index][fd] = 0;

        if description >= 0 {
            release_description(description as usize);
        }
    }
}

/// Закрывает все дескрипторы одного слота таблицы.
fn close_slot(slot_index: usize) {
    for fd in 0..MAX_FDS {
        close_slot_fd(slot_index, fd);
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

/// Закрывает дескрипторы с `FD_CLOEXEC` при успешном `execve`.
#[cfg(target_arch = "x86")]
pub fn close_on_exec(pid: u32) {
    let Some(slot_index) = crate::process::index_of(pid) else {
        return;
    };

    for fd in 0..MAX_FDS {
        unsafe {
            if FD_FLAGS[slot_index][fd] & FD_CLOEXEC != 0 {
                close_slot_fd(slot_index, fd);
            }
        }
    }
}

#[cfg(not(target_arch = "x86"))]
pub fn close_on_exec(_pid: u32) {}

/// Сбрасывает изменённый файл на диск.
fn flush_file(file: &mut File) -> i32 {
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

    let buffer = file.buffer;

    if buffer.is_null() {
        return -errno::EIO;
    }

    let data = unsafe {
        core::slice::from_raw_parts(buffer, length)
    };

    match fs::write_file(&location, data) {
        Ok(()) => {
            file.dirty = false;
            0
        }
        Err(error) => transfer_errno(error),
    }
}

/// Общий путь `fsync`/`fdatasync`: сбрасывает буфер регулярного файла.
fn sync_file(fd: u32) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    if description < 0 {
        return -errno::EINVAL;
    }

    let file = slot(description as usize);

    if !file.used {
        return -errno::EBADF;
    }

    if file.pipe >= 0 || file.console || file.directory {
        return -errno::EINVAL;
    }

    if !file.writable {
        return -errno::EBADF;
    }

    flush_file(file)
}

/// `fsync(fd)` (номер Linux i386 118).
pub fn fsync(fd: u32) -> i32 {
    sync_file(fd)
}

/// `fdatasync(fd)` (номер Linux i386 148).
///
/// Модель файла хранит данные и метаданные в одном буфере, поэтому
/// вызов совпадает с `fsync`.
pub fn fdatasync(fd: u32) -> i32 {
    sync_file(fd)
}

/// `sync()` (номер Linux i386 36).
///
/// Сбрасывает все изменённые открытые файлы; ошибки отдельных описаний
/// не прерывают проход, как и в POSIX `sync`.
pub fn sync() -> i32 {
    for index in 0..MAX_OPEN_FILES {
        let file = slot(index);

        if file.used && file.writable && file.dirty {
            let _ = flush_file(file);
        }
    }

    // Запись секторов больше не делает FLUSH CACHE после каждого блока,
    // поэтому `sync` должен явно сбросить кэши всех устройств, включая
    // метаданные файловых систем.
    for device in 0..crate::block::MAX_DEVICES {
        let _ = crate::block::flush(device);
    }

    0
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

    if file.pipe >= 0 {
        let pipe = file.pipe;
        let reader = file.readable;
        *file = EMPTY_FILE;
        release_pipe_endpoint(pipe, reader);
        return 0;
    }

    let result = flush_file(file);
    let buffer = file.buffer as u32;
    let capacity = file.capacity;

    if !file.buffer.is_null() {
        arena::release_if_top(buffer, capacity as u32);
    }

    *file = EMPTY_FILE;
    result
}

/// `open(path, flags, mode)`.
pub fn open(path_pointer: u32, flags: u32, mode: u32) -> i32 {
    if flags & 0o3 == 0o3 {
        return -errno::EINVAL;
    }

    let (path, length) = match read_path_string(path_pointer) {
        Ok(path) => path,
        Err(error) => return -error,
    };

    let is_console = matches!(&path[..length], b"/dev/tty" | b"/dev/console");

    if is_console
        && flags & O_CREAT != 0
        && flags & O_EXCL != 0
    {
        return -errno::EEXIST;
    }

    if let Some(result) = console_open_path(&path[..length], flags) {
        if result < 0 {
            return result;
        }
        return open_tty_fd(flags);
    }

    let location = match resolve_at_path(AT_FDCWD, &path[..length]) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    open_from_location(location, flags, mode)
}

fn open_tty_fd(flags: u32) -> i32 {
    let Some(fd) = allocate_fd() else {
        return -errno::EMFILE;
    };

    let access = flags & 0o3;
    let readable = access != O_WRONLY;
    let writable = access == O_WRONLY || access == O_RDWR;
    let nonblock = flags & O_NONBLOCK != 0;

    let Some(description) = allocate_console_file(readable, writable, nonblock) else {
        return -errno::EMFILE;
    };

    set_fd(fd, description);
    set_fd_flags(
        fd,
        if flags & O_CLOEXEC != 0 { FD_CLOEXEC } else { 0 },
    );
    fd as i32
}

/// `creat(path, mode)` (номер Linux i386 8).
pub fn creat(path_pointer: u32, mode: u32) -> i32 {
    open(path_pointer, O_CREAT | O_WRONLY | O_TRUNC, mode)
}

/// `openat(dirfd, path, flags, mode)` (номер Linux i386 295).
pub fn openat(dirfd: u32, path_pointer: u32, flags: u32, mode: u32) -> i32 {
    if flags & 0o3 == 0o3 {
        return -errno::EINVAL;
    }

    let (path, length) = match read_path_string(path_pointer) {
        Ok(path) => path,
        Err(error) => return -error,
    };

    if path[..length].first() == Some(&b'/') {
        let is_console = matches!(&path[..length], b"/dev/tty" | b"/dev/console");

        if is_console
            && flags & O_CREAT != 0
            && flags & O_EXCL != 0
        {
            return -errno::EEXIST;
        }

        if let Some(result) = console_open_path(&path[..length], flags) {
            if result < 0 {
                return result;
            }
            return open_tty_fd(flags);
        }
    }

    let location = match resolve_at_path(dirfd as i32, &path[..length]) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    open_from_location(location, flags, mode)
}

fn open_proc(path: &[u8], flags: u32) -> i32 {
    let metadata = match procfs::metadata(path, true) {
        Ok(metadata) => metadata,
        Err(error) => return error,
    };
    let access = flags & 0o3;
    let directory = metadata.is_directory();
    let write_request = flags
        & (O_CREAT | O_TRUNC | O_APPEND | O_WRONLY | O_RDWR)
        != 0;

    if write_request {
        return if directory { -errno::EISDIR } else { -errno::EACCES };
    }
    if access != O_RDONLY {
        return if directory { -errno::EISDIR } else { -errno::EACCES };
    }

    let Some(fd) = allocate_fd() else {
        return -errno::EMFILE;
    };
    let Some(index) = allocate_file() else {
        return -errno::EMFILE;
    };
    let file = slot(index);
    *file = EMPTY_FILE;
    file.used = true;
    file.refs = 1;
    file.readable = true;
    file.writable = false;
    file.directory = directory;
    file.proc = true;
    file.kind = FsKind::Other;
    let path_len = path.len().min(PATH_MAX);
    file.path[..path_len].copy_from_slice(&path[..path_len]);
    file.path_len = path_len;
    file.length = metadata.size;

    set_fd(fd, index as i16);
    set_fd_flags(
        fd,
        if flags & O_CLOEXEC != 0 { FD_CLOEXEC } else { 0 },
    );
    fd as i32
}

fn open_from_location(mut location: FileLocation, flags: u32, mode: u32) -> i32 {
    if procfs::is_proc_path(location.path()) {
        return open_proc(location.path(), flags);
    }

    let credentials = current_credentials();
    let create = flags & O_CREAT != 0;
    let exclusive = flags & O_EXCL != 0;

    // O_CREAT|O_EXCL не должен следовать по последней символической
    // ссылке: любая существующая запись, включая висячую ссылку, даёт
    // EEXIST, а целевой файл ссылки не создаётся.
    if create && exclusive {
        let candidate = match resolve_location(
                location,
                false,
                credentials.fsuid,
                credentials.fsgid,
                credentials.group_list(),
            ) {
            Ok(candidate) => candidate,
            Err(error) => return error,
        };

        match fs::metadata(&candidate) {
            Ok(_) => return -errno::EEXIST,
            Err(fs::TransferError::NotFound) => location = candidate,
            Err(error) => return transfer_errno(error),
        }
    }

    let location = match resolve_location(
            location,
            true,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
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
    let truncate = flags & O_TRUNC != 0;

    let mut directory = false;
    let mut size = match fs::metadata(&location) {
        Ok(metadata) => {
            if metadata.is_directory() {
                if access != O_RDONLY || truncate || create {
                    return -errno::EISDIR;
                }

                directory = true;
            }

            if let Err(error) = fs::check_traverse(
                    &location,
                    credentials.fsuid,
                    credentials.fsgid,
                    credentials.group_list(),
                ) {
                return transfer_errno(error);
            }

            let mut mask = 0;

            if readable {
                mask |= fs::MAY_READ;
            }
            if writable {
                mask |= fs::MAY_WRITE;
            }

            if !fs::mode_allows(
                 &metadata,
                 credentials.fsuid,
                 credentials.fsgid,
                 credentials.group_list(),
                 mask,
             ) {
                return -errno::EACCES;
            }

            if directory { 0 } else { metadata.size }
        }
        Err(fs::TransferError::NotFound) if create => {
            if let Err(error) = fs::check_parent(
                    &location,
                    credentials.fsuid,
                    credentials.fsgid,
                    credentials.group_list(),
                    true,
                ) {
                return transfer_errno(error);
            }

            if let Err(error) = fs::write_file(&location, &[]) {
                return transfer_errno(error);
            }

            if location.kind == FsKind::Ext4 {
                let (owner, group, permissions) = creation_context(
                    &location,
                    &credentials,
                    (mode & 0o7777) & !current_umask(),
                    false,
                );

                if let Err(error) = fs::set_mode(&location, permissions) {
                    return transfer_errno(error);
                }
                if let Err(error) =
                    fs::set_owner(&location, owner, group)
                {
                    return transfer_errno(error);
                }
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
    file.append = !directory && flags & O_APPEND != 0;
    file.nonblock = flags & O_NONBLOCK != 0;
    file.sync = if directory { 0 } else { flags & (O_SYNC | O_DSYNC) };
    file.console = false;
    file.dirty = false;
    file.proc = false;
    file.directory = directory;
    file.pipe = -1;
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

    if writable && !directory && size > 0 {
        let capacity = size as usize;
        let buffer = match arena::allocate(capacity, 16) {
            Some(buffer) => buffer,
            None => {
                file.used = false;
                return -errno::ENOMEM;
            }
        };

        if let Err(error) = fs::read_file(&location, &mut buffer[..capacity]) {
            file.used = false;
            return transfer_errno(error);
        }

        file.buffer = buffer.as_mut_ptr();
        file.capacity = capacity;
    }

    if file.append {
        file.offset = size;
    }

    set_fd(fd, index as i16);
    set_fd_flags(
        fd,
        if flags & O_CLOEXEC != 0 { FD_CLOEXEC } else { 0 },
    );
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

    set_fd(index, FD_EMPTY);
    set_fd_flags(index, 0);

    if description >= 0 {
        release_description(description as usize)
    } else {
        0
    }
}

/// `dup(oldfd)`: минимальный свободный дескриптор на то же описание.
pub fn dup(fd: u32) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    let Some(new_fd) = allocate_fd_from(0) else {
        return -errno::EMFILE;
    };

    retain_description(description);
    set_fd(new_fd, description);
    set_fd_flags(new_fd, 0);
    new_fd as i32
}

/// `dup2(oldfd, newfd)`.
pub fn dup2(fd: u32, new_fd: u32) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    let new_index = new_fd as usize;

    if new_index >= MAX_FDS {
        return -errno::EBADF;
    }

    if fd == new_fd {
        return new_fd as i32;
    }

    let slot_index = current_slot();

    unsafe {
        let old_description = FD_TABLES[slot_index][new_index];
        FD_TABLES[slot_index][new_index] = FD_EMPTY;
        FD_FLAGS[slot_index][new_index] = 0;

        if old_description >= 0 {
            release_description(old_description as usize);
        }
    }

    retain_description(description);
    set_fd(new_index, description);
    set_fd_flags(new_index, 0);
    new_fd as i32
}


/// `dup3(oldfd, newfd, flags)` (номер Linux i386 330).
pub fn dup3(fd: u32, new_fd: u32, flags: u32) -> i32 {
    if flags & !(O_CLOEXEC) != 0 {
        return -errno::EINVAL;
    }

    if fd == new_fd {
        return -errno::EINVAL;
    }

    let result = dup2(fd, new_fd);

    if result >= 0 && flags & O_CLOEXEC != 0 {
        let _ = fcntl(new_fd, F_SETFD, FD_CLOEXEC as u32);
    }

    result
}

/// `pipe2(fds, flags)` (номер Linux i386 331).
pub fn pipe2(fds_pointer: u32, flags: u32) -> i32 {
    if flags & !(O_CLOEXEC | O_NONBLOCK) != 0 {
        return -errno::EINVAL;
    }

    let result = pipe(fds_pointer);

    if result < 0 || flags == 0 {
        return result;
    }

    let mut fds = [0u8; 8];

    if !usercopy::copy_from_user(&mut fds, fds_pointer) {
        return -errno::EFAULT;
    }

    let read_fd = u32::from_le_bytes([fds[0], fds[1], fds[2], fds[3]]);
    let write_fd = u32::from_le_bytes([fds[4], fds[5], fds[6], fds[7]]);

    for fd in [read_fd, write_fd] {
        if flags & O_CLOEXEC != 0 {
            let _ = fcntl(fd, F_SETFD, FD_CLOEXEC as u32);
        }
        if flags & O_NONBLOCK != 0 {
            let _ = fcntl(fd, F_SETFL, O_NONBLOCK);
        }
    }

    0
}

/// `fcntl(fd, cmd, arg)` для команд, нужных POSIX.1-1988 и shell.
pub fn fcntl(fd: u32, command: u32, argument: u32) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    let index = fd as usize;

    match command {
        F_DUPFD | F_DUPFD_CLOEXEC => {
            let minimum = argument as usize;

            if minimum >= MAX_FDS {
                return -errno::EINVAL;
            }

            let Some(new_fd) = allocate_fd_from(minimum) else {
                return -errno::EMFILE;
            };

            retain_description(description);
            set_fd(new_fd, description);

            if command == F_DUPFD_CLOEXEC {
                set_fd_flags(new_fd, FD_CLOEXEC);
            } else {
                set_fd_flags(new_fd, 0);
            }

            new_fd as i32
        }
        F_GETFD => fd_flags(index) as i32,
        F_SETFD => {
            set_fd_flags(index, argument as u8 & FD_CLOEXEC);
            0
        }
        F_GETFL => {
            if description >= 0 {
                let file = slot(description as usize);

                if !file.used {
                    return -errno::EBADF;
                }

                let access = if file.readable && file.writable {
                    O_RDWR
                } else if file.readable {
                    O_RDONLY
                } else {
                    O_WRONLY
                };
                let mut status = 0;

                if file.append && !file.console && file.pipe < 0 && !file.directory {
                    status |= O_APPEND;
                }
                if file.nonblock {
                    status |= O_NONBLOCK;
                }
                if file.sync != 0 {
                    status |= file.sync;
                }

                return (access | status) as i32;
            }

            if description == CONSOLE_IN || description == CONSOLE_TTY_RDONLY {
                O_RDONLY as i32
            } else if description == CONSOLE_OUT
                || description == CONSOLE_TTY_WRONLY
            {
                O_WRONLY as i32
            } else {
                O_RDWR as i32
            }
        }
        F_SETFL => {
            if description >= 0 {
                let file = slot(description as usize);

                if !file.used {
                    return -errno::EBADF;
                }

                if !file.console && file.pipe < 0 && !file.directory {
                    file.append = argument & O_APPEND != 0;
                } else {
                    file.append = false;
                }
                file.nonblock = argument & O_NONBLOCK != 0;
            }

            0
        }
        _ => -errno::EINVAL,
    }
}

/// `pipe(int fds[2])`.
pub fn pipe(fds_pointer: u32) -> i32 {
    if !usercopy::access(fds_pointer, 8, true) {
        return -errno::EFAULT;
    }

    let Some((read_fd, write_fd)) = allocate_two_fds() else {
        return -errno::EMFILE;
    };

    let Some(pipe_index) = (unsafe {
        (0..MAX_PIPES).find(|&index| {
            PIPE_READERS[index] == 0 && PIPE_WRITERS[index] == 0
        })
    }) else {
        return -errno::ENFILE;
    };

    let Some((read_description, write_description)) = allocate_two_files() else {
        return -errno::ENFILE;
    };

    let reader = slot(read_description);
    *reader = EMPTY_FILE;
    reader.used = true;
    reader.refs = 1;
    reader.readable = true;
    reader.nonblock = false;
    reader.console = false;
    reader.pipe = pipe_index as i16;

    let writer = slot(write_description);
    *writer = EMPTY_FILE;
    writer.used = true;
    writer.refs = 1;
    writer.writable = true;
    writer.nonblock = false;
    writer.console = false;
    writer.pipe = pipe_index as i16;

    unsafe {
        PIPE_HEAD[pipe_index] = 0;
        PIPE_TAIL[pipe_index] = 0;
        PIPE_LEN[pipe_index] = 0;
        PIPE_READERS[pipe_index] = 1;
        PIPE_WRITERS[pipe_index] = 1;
    }

    set_fd(read_fd, read_description as i16);
    set_fd_flags(read_fd, 0);
    set_fd(write_fd, write_description as i16);
    set_fd_flags(write_fd, 0);

    let mut output = [0u8; 8];
    output[..4].copy_from_slice(&(read_fd as u32).to_le_bytes());
    output[4..].copy_from_slice(&(write_fd as u32).to_le_bytes());

    if !usercopy::copy_to_user(fds_pointer, &output) {
        if read_fd < write_fd {
            let _ = close(write_fd as u32);
            let _ = close(read_fd as u32);
        } else {
            let _ = close(read_fd as u32);
            let _ = close(write_fd as u32);
        }

        return -errno::EFAULT;
    }

    0
}

fn pipe_read(description: usize, pointer: u32, count: u32) -> i32 {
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

    loop {
        let pipe = slot(description).pipe;

        if pipe < 0 {
            return -errno::EBADF;
        }

        let index = pipe as usize;

        unsafe {
            let available = PIPE_LEN[index];

            if available > 0 {
                let take = count.min(available);
                let head = PIPE_HEAD[index];
                let first = (PIPE_SIZE - head).min(take);

                core::ptr::copy_nonoverlapping(
                    PIPE_BUFFERS[index].as_ptr().add(head),
                    output.as_mut_ptr(),
                    first,
                );

                if first < take {
                    core::ptr::copy_nonoverlapping(
                        PIPE_BUFFERS[index].as_ptr(),
                        output.as_mut_ptr().add(first),
                        take - first,
                    );
                }

                PIPE_HEAD[index] = (head + take) % PIPE_SIZE;
                PIPE_LEN[index] = available - take;
                return take as i32;
            }

            if PIPE_WRITERS[index] == 0 {
                return 0;
            }

            if slot(description).nonblock {
                return -errno::EAGAIN;
            }
        }

        yield_current();
    }
}

/// Запись в канал. При заполненном буфере процесс уступает процессор.
fn pipe_write(description: usize, pointer: u32, count: u32) -> i32 {
    if count == 0 {
        return 0;
    }

    if pointer == 0 {
        return -errno::EFAULT;
    }

    let count = count as usize;

    if !usercopy::access(pointer, count, false) {
        return -errno::EFAULT;
    }

    let source = unsafe {
        core::slice::from_raw_parts(pointer as *const u8, count)
    };

    let mut written = 0usize;

    loop {
        let pipe = slot(description).pipe;

        if pipe < 0 {
            return -errno::EBADF;
        }

        let index = pipe as usize;

        unsafe {
            if PIPE_READERS[index] == 0 {
                if written > 0 {
                    return written as i32;
                }

                #[cfg(target_arch = "x86")]
                crate::signals::raise_current_signal(crate::signals::SIGPIPE);
                return -errno::EPIPE;
            }

            let used = PIPE_LEN[index];
            let free = PIPE_SIZE - used;
            let remaining = count - written;
            let nonblock = slot(description).nonblock;
            // Запись не больше PIPE_SIZE атомарна: нельзя занять только
            // часть буфера, если целиком запись пока не помещается.
            let atomic = count <= PIPE_SIZE;

            if atomic && free < remaining {
                if nonblock {
                    return if written > 0 {
                        written as i32
                    } else {
                        -errno::EAGAIN
                    };
                }
            } else if free > 0 {
                let take = if atomic {
                    remaining
                } else {
                    remaining.min(free)
                };
                let tail = PIPE_TAIL[index];
                let first = (PIPE_SIZE - tail).min(take);

                core::ptr::copy_nonoverlapping(
                    source.as_ptr().add(written),
                    PIPE_BUFFERS[index].as_mut_ptr().add(tail),
                    first,
                );

                if first < take {
                    core::ptr::copy_nonoverlapping(
                        source.as_ptr().add(written + first),
                        PIPE_BUFFERS[index].as_mut_ptr(),
                        take - first,
                    );
                }

                PIPE_TAIL[index] = (tail + take) % PIPE_SIZE;
                PIPE_LEN[index] = used + take;
                written += take;

                if written == count {
                    return written as i32;
                }

                continue;
            }

            if nonblock {
                return if written > 0 {
                    written as i32
                } else {
                    -errno::EAGAIN
                };
            }
        }

        yield_current();
    }
}


#[cfg(not(target_arch = "x86"))]
fn read_console(pointer: u32, count: u32) -> i32 {
    if count == 0 {
        return 0;
    }

    if pointer == 0 {
        return -errno::EFAULT;
    }

    static mut QUEUE: [u8; 8] = [0; 8];
    static mut QUEUE_LEN: usize = 0;
    static mut QUEUE_POS: usize = 0;

    let count = count as usize;

    if !usercopy::access(pointer, count, true) {
        return -errno::EFAULT;
    }

    let output = unsafe {
        core::slice::from_raw_parts_mut(pointer as *mut u8, count)
    };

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

#[cfg(not(target_arch = "x86"))]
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

/// `ioctl(fd, request, arg)` для консольных дескрипторов.
pub fn ioctl(fd: u32, request: u32, argument: u32) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    if !is_console_description(description) {
        return -errno::ENOTTY;
    }

    console_tty_ioctl(request, argument)
}

/// `isatty(fd)`.
pub fn isatty(fd: u32) -> i32 {
    match fd_description(fd) {
        Some(description) if is_console_description(description) => 1,
        Some(_) => 0,
        None => 0,
    }
}

/// `read(fd, buffer, count)`.
pub fn read(fd: u32, pointer: u32, count: u32) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    if is_console_description(description) {
        if console_readable(description) {
            return console_read(pointer, count, console_nonblock(description));
        }

        return -errno::EBADF;
    }

    let file = slot(description as usize);

    if !file.used || !file.readable {
        return -errno::EBADF;
    }

    if file.directory {
        return -errno::EISDIR;
    }

    if file.pipe >= 0 {
        return pipe_read(description as usize, pointer, count);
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

    if file.proc {
        return match procfs::read(&file.path[..file.path_len], file.offset, output) {
            Ok(read) => {
                file.offset += read as u64;
                read as i32
            }
            Err(error) => error,
        };
    }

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

/// Обеспечивает буфер файла ёмкостью не меньше `needed` байт.
fn ensure_file_capacity(file: &mut File, needed: usize) -> Result<(), i32> {
    if needed > FILE_BUFFER_SIZE {
        return Err(-errno::EFBIG);
    }

    if needed <= file.capacity && !file.buffer.is_null() {
        return Ok(());
    }

    let mut capacity = needed.max(4096);

    if file.capacity > 0 {
        capacity = capacity.max(file.capacity.saturating_mul(2));
    }

    capacity = capacity.min(FILE_BUFFER_SIZE);

    let Some(buffer) = arena::allocate(capacity, 16) else {
        return Err(-errno::ENOMEM);
    };

    let old = file.buffer;
    let old_capacity = file.capacity;

    if !old.is_null() {
        let copy = (file.length as usize).min(old_capacity).min(capacity);
        if copy > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(old, buffer.as_mut_ptr(), copy);
            }
        }
    }

    file.buffer = buffer.as_mut_ptr();
    file.capacity = capacity;
    Ok(())
}

/// `write(fd, buffer, count)`.
pub fn write(fd: u32, pointer: u32, count: u32) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    if is_console_description(description) {
        if console_writable(description) {
            return console_write(pointer, count);
        }

        return -errno::EBADF;
    }

    let file = slot(description as usize);

    if !file.used || !file.writable {
        return -errno::EBADF;
    }

    if file.pipe >= 0 {
        return pipe_write(description as usize, pointer, count);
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

    if file.append {
        file.offset = file.length;
    }

    let start = file.offset as usize;
    let end = match start.checked_add(count) {
        Some(end) => end,
        None => return -errno::EFBIG,
    };

    if let Err(error) = ensure_file_capacity(file, end) {
        return error;
    }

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

    if file.sync != 0 {
        let result = flush_file(file);

        if result != 0 {
            return result;
        }
    }

    count as i32
}


/// `readv(fd, iovec *, iovcnt)` (номер Linux i386 145).
pub fn readv(fd: u32, vector: u32, count: u32) -> i32 {
    if count == 0 {
        return 0;
    }

    if vector == 0 {
        return -errno::EFAULT;
    }

    let count = count.min(64);

    if !usercopy::access(vector, count as usize * 8, false) {
        return -errno::EFAULT;
    }

    let mut total = 0i32;

    for index in 0..count {
        let entry = vector.wrapping_add(index * 8);
        let Some(base) = usercopy::read_u32(entry) else {
            return -errno::EFAULT;
        };
        let Some(length) = usercopy::read_u32(entry.wrapping_add(4)) else {
            return -errno::EFAULT;
        };

        if base == 0 || length == 0 {
            continue;
        }

        let result = read(fd, base, length);

        if result < 0 {
            return if total > 0 { total } else { result };
        }

        total = total.saturating_add(result);

        if result as u32 != length {
            break;
        }
    }

    total
}

/// `writev(fd, iovec *, iovcnt)` (номер Linux i386 146).
pub fn writev(fd: u32, vector: u32, count: u32) -> i32 {
    if count == 0 {
        return 0;
    }

    if vector == 0 {
        return -errno::EFAULT;
    }

    let count = count.min(64);

    if !usercopy::access(vector, count as usize * 8, false) {
        return -errno::EFAULT;
    }

    let mut total = 0i32;

    for index in 0..count {
        let entry = vector.wrapping_add(index * 8);
        let Some(base) = usercopy::read_u32(entry) else {
            return -errno::EFAULT;
        };
        let Some(length) = usercopy::read_u32(entry.wrapping_add(4)) else {
            return -errno::EFAULT;
        };

        if base == 0 || length == 0 {
            continue;
        }

        let result = write(fd, base, length);

        if result < 0 {
            return if total > 0 { total } else { result };
        }

        total = total.saturating_add(result);

        if result as u32 != length {
            break;
        }
    }

    total
}

/// Опрос готовности дескриптора для `poll`/`select`.
///
/// Возвращает `revents`; `0` означает «пока не готов». Для консоли
/// готовность ввода проверяется по буферу line discipline, для каналов —
/// по количеству байт и открытым концам.
pub fn poll_status(fd: i32, events: i16) -> i16 {
    const POLLIN: i16 = 0x001;
    const POLLOUT: i16 = 0x004;
    const POLLERR: i16 = 0x008;
    const POLLHUP: i16 = 0x010;
    const POLLNVAL: i16 = 0x020;
    const POLLRDNORM: i16 = 0x040;
    const POLLWRNORM: i16 = 0x100;

    if fd < 0 {
        return 0;
    }

    let Some(description) = fd_description(fd as u32) else {
        return POLLNVAL;
    };

    if is_console_description(description) {
        #[cfg(target_arch = "x86")]
        {
            crate::tty::poll_input();
        }

        let mut revents = 0;

        if console_readable(description) {
            let ready = {
                #[cfg(target_arch = "x86")]
                {
                    crate::tty::input_ready()
                }
                #[cfg(not(target_arch = "x86"))]
                {
                    true
                }
            };

            if ready {
                revents |= POLLIN | POLLRDNORM;
            }
        }

        if console_writable(description) {
            revents |= POLLOUT | POLLWRNORM;
        }

        return revents & (events | POLLERR | POLLHUP | POLLNVAL);
    }

    let file = slot(description as usize);

    if !file.used {
        return POLLNVAL;
    }

    if file.pipe >= 0 {
        let index = file.pipe as usize;
        let mut revents = 0;

        unsafe {
            if file.readable {
                if PIPE_LEN[index] > 0 || PIPE_WRITERS[index] == 0 {
                    revents |= POLLIN | POLLRDNORM;
                }
            }

            if file.writable {
                if PIPE_LEN[index] < PIPE_SIZE || PIPE_READERS[index] == 0 {
                    revents |= POLLOUT | POLLWRNORM;
                }
                if PIPE_READERS[index] == 0 {
                    revents |= POLLERR;
                }
            }

            if PIPE_READERS[index] == 0 && PIPE_WRITERS[index] == 0 {
                revents |= POLLHUP;
            }
        }

        return revents & (events | POLLERR | POLLHUP | POLLNVAL);
    }

    let mut revents = 0;

    if file.readable {
        revents |= POLLIN | POLLRDNORM;
    }
    if file.writable {
        revents |= POLLOUT | POLLWRNORM;
    }

    revents & (events | POLLERR | POLLHUP | POLLNVAL)
}

/// `lseek(fd, offset, whence)`.
pub fn lseek(fd: u32, offset: i32, whence: u32) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    if description < 0 {
        return -errno::ESPIPE;
    }

    let file = slot(description as usize);

    if !file.used || file.pipe >= 0 || file.directory || file.console {
        return -errno::ESPIPE;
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

/// Размер Linux i386 `struct stat64`.
const STAT64_SIZE: usize = 96;

fn put_u32(buffer: &mut [u8], offset: usize, value: u32) {
    buffer[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(buffer: &mut [u8], offset: usize, value: u64) {
    buffer[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn put_u16(buffer: &mut [u8], offset: usize, value: u16) {
    buffer[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

/// Размер Linux i386 `struct stat` (новый 32-битный stat, syscall 106).
const STAT32_SIZE: usize = 64;

fn stat64_buffer(meta: &fs::Metadata) -> [u8; STAT64_SIZE] {
    let mut output = [0u8; STAT64_SIZE];

    put_u64(&mut output, 0, meta.dev);
    put_u32(&mut output, 12, meta.ino as u32);
    put_u32(&mut output, 16, meta.mode);
    put_u32(&mut output, 20, meta.nlink);
    put_u32(&mut output, 24, meta.uid);
    put_u32(&mut output, 28, meta.gid);
    put_u64(&mut output, 32, 0);
    put_u64(&mut output, 44, meta.size);
    put_u32(&mut output, 52, 4096);
    put_u64(&mut output, 56, meta.blocks);
    put_u32(&mut output, 64, meta.atime);
    put_u32(&mut output, 68, meta.atime_nsec);
    put_u32(&mut output, 72, meta.mtime);
    put_u32(&mut output, 76, meta.mtime_nsec);
    put_u32(&mut output, 80, meta.ctime);
    put_u32(&mut output, 84, meta.ctime_nsec);
    put_u64(&mut output, 88, meta.ino);
    output
}

/// Linux i386 `struct stat` для syscall 106/107/108.
///
/// В отличие от `stat64` здесь 32-битные `st_dev`/`st_ino`/`st_size`/
/// `st_blocks`, 16-битные `st_mode`/`st_nlink`/`st_uid`/`st_gid` и
/// `st_blksize = 4096`; времена хранятся в секундах и наносекундах.
fn stat32_buffer(meta: &fs::Metadata) -> [u8; STAT32_SIZE] {
    let mut output = [0u8; STAT32_SIZE];

    put_u32(&mut output, 0, meta.dev as u32);
    put_u32(&mut output, 4, meta.ino as u32);
    put_u16(&mut output, 8, meta.mode as u16);
    put_u16(&mut output, 10, meta.nlink as u16);
    put_u16(&mut output, 12, meta.uid as u16);
    put_u16(&mut output, 14, meta.gid as u16);
    put_u32(&mut output, 16, 0);
    put_u32(&mut output, 20, meta.size as u32);
    put_u32(&mut output, 24, 4096);
    put_u32(&mut output, 28, meta.blocks as u32);
    put_u32(&mut output, 32, meta.atime);
    put_u32(&mut output, 36, meta.atime_nsec);
    put_u32(&mut output, 40, meta.mtime);
    put_u32(&mut output, 44, meta.mtime_nsec);
    put_u32(&mut output, 48, meta.ctime);
    put_u32(&mut output, 52, meta.ctime_nsec);
    output
}

fn copy_stat(pointer: u32, meta: &fs::Metadata, legacy: bool) -> i32 {
    let size = if legacy { STAT32_SIZE } else { STAT64_SIZE };

    if pointer == 0 || !usercopy::access(pointer, size, true) {
        return -errno::EFAULT;
    }

    let copied = if legacy {
        let output = stat32_buffer(meta);
        usercopy::copy_to_user(pointer, &output)
    } else {
        let output = stat64_buffer(meta);
        usercopy::copy_to_user(pointer, &output)
    };

    if copied {
        0
    } else {
        -errno::EFAULT
    }
}

fn resolve_location(
    location: FileLocation,
    follow_final: bool,
    uid: u32,
    gid: u32,
    groups: &[u32],
) -> Result<FileLocation, i32> {
    fs::resolve_path(&location, follow_final, uid, gid, groups)
        .map_err(transfer_errno)
}

const MODE_STICKY: u32 = 0o1000;
const MODE_SETGID: u32 = 0o2000;

/// Вычисляет владельца, группу и режим нового объекта с учётом
/// наследования set-group-ID от родительского каталога.
fn creation_context(
    location: &FileLocation,
    credentials: &Caller,
    requested_mode: u32,
    directory: bool,
) -> (u32, u32, u32) {
    let mut gid = credentials.fsgid;
    let mut mode = requested_mode;

    if location.kind == FsKind::Ext4 {
        if let Some(parent) = location.parent() {
            if let Ok(parent_metadata) = fs::metadata(&parent) {
                if parent_metadata.mode & MODE_SETGID != 0 {
                    gid = parent_metadata.gid;
                    if directory {
                        mode |= MODE_SETGID;
                    }
                }
            }
        }
    }

    (credentials.fsuid, gid, mode)
}

/// Проверка sticky bit родительского каталога при удалении/замене имени.
fn sticky_denies_delete(
    location: &FileLocation,
    victim: &fs::Metadata,
    credentials: &Caller,
) -> bool {
    if credentials.euid == 0 {
        return false;
    }

    let Some(parent) = location.parent() else {
        return false;
    };
    let Ok(parent_metadata) = fs::metadata(&parent) else {
        return false;
    };

    if parent_metadata.mode & MODE_STICKY == 0 {
        return false;
    }

    credentials.fsuid != victim.uid && credentials.fsuid != parent_metadata.uid
}

/// Снимает S_ISGID при `chmod` непривилегированного процесса, если
/// процесс не входит в группу файла.
fn sanitize_chmod_mode(
    credentials: &Caller,
    metadata: &fs::Metadata,
    mode: u32,
) -> u32 {
    if credentials.euid != 0
        && mode & MODE_SETGID != 0
        && credentials.fsgid != metadata.gid
        && !credentials.group_list().contains(&metadata.gid)
    {
        mode & !MODE_SETGID
    } else {
        mode
    }
}

fn read_path_string(path_pointer: u32) -> Result<([u8; PATH_MAX], usize), i32> {
    let mut path = [0u8; PATH_MAX];
    let length = match usercopy::copy_c_string(&mut path, path_pointer) {
        Some(length) => length,
        None => return Err(errno::EFAULT),
    };
    Ok((path, length))
}

fn path_parse_error(message: &[u8]) -> i32 {
    if message == b"Path is too long" {
        errno::ENAMETOOLONG
    } else {
        errno::ENOENT
    }
}

/// Возвращает расположение открытого каталога для `*at`-вызовов.
fn fd_directory_location(fd: u32) -> Result<FileLocation, i32> {
    let Some(description) = fd_description(fd) else {
        return Err(errno::EBADF);
    };

    if description < 0 {
        return Err(errno::ENOTDIR);
    }

    let file = slot(description as usize);
    if !file.used {
        return Err(errno::EBADF);
    }
    if file.pipe >= 0 || !file.directory {
        return Err(errno::ENOTDIR);
    }

    file.location().ok_or(errno::EIO)
}

fn resolve_at_path(dirfd: i32, path: &[u8]) -> Result<FileLocation, i32> {
    if path.is_empty() {
        return Err(errno::ENOENT);
    }

    if path[0] == b'/' || dirfd == AT_FDCWD {
        let mut resolved_path = [0u8; PATH_MAX];
        let location = shell::parse_file_location(path, &mut resolved_path)
            .map_err(path_parse_error)?;
        if procfs::is_proc_path(location.path()) {
            return FileLocation::new(
                FsKind::Other,
                0,
                0,
                0,
                location.path(),
            )
            .ok_or(errno::ENAMETOOLONG);
        }
        return Ok(location);
    }

    let base = fd_directory_location(dirfd as u32)?;
    let base_path = base.path();

    let mut combined = [0u8; PATH_MAX];
    let mut combined_len = 0usize;

    if base_path == b"/" {
        combined[0] = b'/';
        combined_len = 1;
    } else {
        if base_path.len() + 1 + path.len() > combined.len() {
            return Err(errno::ENAMETOOLONG);
        }
        combined[..base_path.len()].copy_from_slice(base_path);
        combined[base_path.len()] = b'/';
        combined_len = base_path.len() + 1;
    }

    if combined_len + path.len() > combined.len() {
        return Err(errno::ENAMETOOLONG);
    }
    combined[combined_len..combined_len + path.len()].copy_from_slice(path);
    combined_len += path.len();

    let mut normalized = [0u8; PATH_MAX];
    let normalized_len =
        shell::normalize_absolute(&combined[..combined_len], &mut normalized)
            .ok_or(errno::ENAMETOOLONG)?;

    if procfs::is_proc_path(&normalized[..normalized_len]) {
        return FileLocation::new(
            FsKind::Other,
            0,
            0,
            0,
            &normalized[..normalized_len],
        )
        .ok_or(errno::ENAMETOOLONG);
    }

    base.with_path(&normalized[..normalized_len])
        .ok_or(errno::ENAMETOOLONG)
}

/// Расположение текущего каталога процесса для `AT_EMPTY_PATH` с
/// `AT_FDCWD`.
fn cwd_location() -> Result<FileLocation, i32> {
    #[cfg(target_arch = "x86")]
    let cwd = crate::process::current_cwd();
    #[cfg(not(target_arch = "x86"))]
    let cwd: &[u8] = b"/";

    let mut resolved = [0u8; PATH_MAX];
    shell::parse_file_location(cwd, &mut resolved).map_err(path_parse_error)
}

fn resolve_at_user_path(
    dirfd: i32,
    path_pointer: u32,
) -> Result<FileLocation, i32> {
    let (path, length) = read_path_string(path_pointer)?;
    resolve_at_path(dirfd, &path[..length])
}

fn resolve_user_path(path_pointer: u32) -> Result<FileLocation, i32> {
    resolve_at_user_path(AT_FDCWD, path_pointer)
}

fn stat_from_location(
    location: FileLocation,
    buffer_pointer: u32,
    follow_final: bool,
    legacy: bool,
) -> i32 {
    if procfs::is_proc_path(location.path()) {
        return match procfs::metadata(location.path(), follow_final) {
            Ok(metadata) => copy_stat(buffer_pointer, &metadata, legacy),
            Err(error) => error,
        };
    }

    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            follow_final,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if let Err(error) =
        fs::check_traverse(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        )
    {
        return transfer_errno(error);
    }

    match fs::metadata(&location) {
        Ok(metadata) => copy_stat(buffer_pointer, &metadata, legacy),
        Err(error) => transfer_errno(error),
    }
}

fn stat_path_common(
    path_pointer: u32,
    buffer_pointer: u32,
    follow_final: bool,
    legacy: bool,
) -> i32 {
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    stat_from_location(location, buffer_pointer, follow_final, legacy)
}

/// `stat(path, struct stat *)` (номер Linux i386 106).
pub fn stat(path_pointer: u32, buffer_pointer: u32) -> i32 {
    stat_path_common(path_pointer, buffer_pointer, true, true)
}

/// `lstat(path, struct stat *)` (номер Linux i386 107).
pub fn lstat(path_pointer: u32, buffer_pointer: u32) -> i32 {
    stat_path_common(path_pointer, buffer_pointer, false, true)
}

/// `stat64(path, struct stat64 *)` (номер Linux i386 195).
pub fn stat64(path_pointer: u32, buffer_pointer: u32) -> i32 {
    stat_path_common(path_pointer, buffer_pointer, true, false)
}

/// `lstat64(path, struct stat64 *)` (номер Linux i386 196).
pub fn lstat64(path_pointer: u32, buffer_pointer: u32) -> i32 {
    stat_path_common(path_pointer, buffer_pointer, false, false)
}

/// `fstatat64(dirfd, path, struct stat64 *, flags)` (номер Linux i386 300).
pub fn fstatat64(
    dirfd: u32,
    path_pointer: u32,
    buffer_pointer: u32,
    flags: u32,
) -> i32 {
    if flags & !(AT_SYMLINK_NOFOLLOW | AT_EMPTY_PATH) != 0 {
        return -errno::EINVAL;
    }

    let (path, length) = match read_path_string(path_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };

    if length == 0 {
        if flags & AT_EMPTY_PATH == 0 {
            return -errno::ENOENT;
        }
        if dirfd as i32 == AT_FDCWD {
            return -errno::ENOENT;
        }
        return fstat64(dirfd, buffer_pointer);
    }

    let location = match resolve_at_path(dirfd as i32, &path[..length]) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    stat_from_location(
        location,
        buffer_pointer,
        flags & AT_SYMLINK_NOFOLLOW == 0,
        false,
    )
}

/// Декодирует `dev_t` по правилам Linux `new_decode_dev`.
fn linux_dev_decode(dev: u64) -> (u32, u32) {
    let major = ((dev & 0x000f_ff00) >> 8) | ((dev >> 32) & 0xffff_f000);
    let minor = (dev & 0xff) | ((dev >> 12) & 0xffff_ff00);
    (major as u32, minor as u32)
}

fn statx_buffer(meta: &fs::Metadata) -> [u8; STATX_SIZE] {
    let mut output = [0u8; STATX_SIZE];

    put_u32(&mut output, 0x00, STATX_BASIC_STATS);
    put_u32(&mut output, 0x04, 4096);
    put_u32(&mut output, 0x10, meta.nlink);
    put_u32(&mut output, 0x14, meta.uid);
    put_u32(&mut output, 0x18, meta.gid);
    put_u16(&mut output, 0x1c, meta.mode as u16);
    put_u64(&mut output, 0x20, meta.ino);
    put_u64(&mut output, 0x28, meta.size);
    put_u64(&mut output, 0x30, meta.blocks);

    put_u64(&mut output, 0x40, meta.atime as u64);
    put_u32(&mut output, 0x48, meta.atime_nsec);
    put_u64(&mut output, 0x60, meta.ctime as u64);
    put_u32(&mut output, 0x68, meta.ctime_nsec);
    put_u64(&mut output, 0x70, meta.mtime as u64);
    put_u32(&mut output, 0x78, meta.mtime_nsec);

    let (dev_major, dev_minor) = linux_dev_decode(meta.dev);
    put_u32(&mut output, 0x88, dev_major);
    put_u32(&mut output, 0x8c, dev_minor);

    output
}

fn resolved_metadata(
    location: FileLocation,
    follow_final: bool,
) -> Result<fs::Metadata, i32> {
    if procfs::is_proc_path(location.path()) {
        return procfs::metadata(location.path(), follow_final);
    }

    let credentials = current_credentials();
    let location = resolve_location(
           location,
           follow_final,
           credentials.fsuid,
           credentials.fsgid,
           credentials.group_list(),
       )?;

    if let Err(error) =
        fs::check_traverse(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        )
    {
        return Err(transfer_errno(error));
    }

    fs::metadata(&location).map_err(transfer_errno)
}

/// `statx(dirfd, path, flags, mask, struct statx *)` (номер Linux i386 383).
pub fn statx(
    dirfd: u32,
    path_pointer: u32,
    flags: u32,
    mask: u32,
    buffer_pointer: u32,
) -> i32 {
    if flags
        & !(AT_SYMLINK_NOFOLLOW
            | AT_NO_AUTOMOUNT
            | AT_EMPTY_PATH
            | AT_STATX_FORCE_SYNC
            | AT_STATX_DONT_SYNC)
        != 0
    {
        return -errno::EINVAL;
    }

    if flags & AT_STATX_FORCE_SYNC != 0 && flags & AT_STATX_DONT_SYNC != 0 {
        return -errno::EINVAL;
    }

    if mask & STATX__RESERVED != 0 {
        return -errno::EINVAL;
    }

    if path_pointer == 0 && flags & AT_EMPTY_PATH == 0 {
        return -errno::EFAULT;
    }

    let mut path = [0u8; PATH_MAX];
    let length = if path_pointer == 0 {
        0
    } else {
        match usercopy::copy_c_string(&mut path, path_pointer) {
            Some(length) => length,
            None => return -errno::EFAULT,
        }
    };

    let metadata = if length == 0 {
        if flags & AT_EMPTY_PATH == 0 {
            return -errno::ENOENT;
        }

        if dirfd as i32 == AT_FDCWD {
            let location = match cwd_location() {
                Ok(location) => location,
                Err(error) => return -error,
            };
            match resolved_metadata(
                location,
                flags & AT_SYMLINK_NOFOLLOW == 0,
            ) {
                Ok(metadata) => metadata,
                Err(error) => return error,
            }
        } else {
            match fd_metadata(dirfd) {
                Ok(metadata) => metadata,
                Err(error) => return error,
            }
        }
    } else {
        let location = match resolve_at_path(dirfd as i32, &path[..length]) {
            Ok(location) => location,
            Err(error) => return -error,
        };

        match resolved_metadata(location, flags & AT_SYMLINK_NOFOLLOW == 0) {
            Ok(metadata) => metadata,
            Err(error) => return error,
        }
    };

    if buffer_pointer == 0
        || !usercopy::access(buffer_pointer, STATX_SIZE, true)
    {
        return -errno::EFAULT;
    }

    let output = statx_buffer(&metadata);
    if usercopy::copy_to_user(buffer_pointer, &output) {
        0
    } else {
        -errno::EFAULT
    }
}

fn fd_metadata(fd: u32) -> Result<fs::Metadata, i32> {
    let Some(description) = fd_description(fd) else {
        return Err(-errno::EBADF);
    };

    if is_console_description(description) {
        return Ok(fs::Metadata {
            ino: 0,
            dev: 0,
            mode: 0o020666,
            nlink: 1,
            uid: 0,
            gid: 0,
            size: 0,
            blocks: 0,
            atime: 0,
            atime_nsec: 0,
            mtime: 0,
            mtime_nsec: 0,
            ctime: 0,
            ctime_nsec: 0,
        });
    }

    let file = slot(description as usize);

    if !file.used {
        return Err(-errno::EBADF);
    }

    if file.proc {
        return procfs::metadata(&file.path[..file.path_len], true);
    }

    if file.pipe >= 0 {
        return Ok(fs::Metadata {
            ino: 0x1000_0000 + file.pipe as u64,
            dev: 0,
            mode: 0o010600,
            nlink: 1,
            uid: 0,
            gid: 0,
            size: unsafe { PIPE_LEN[file.pipe as usize] as u64 },
            blocks: 0,
            atime: 0,
            atime_nsec: 0,
            mtime: 0,
            mtime_nsec: 0,
            ctime: 0,
            ctime_nsec: 0,
        });
    }

    let Some(location) = file.location() else {
        return Err(-errno::EIO);
    };

    let mut metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(error) => return Err(transfer_errno(error)),
    };

    if !metadata.is_directory() {
        metadata.size = file.length;
        metadata.blocks = (file.length + 511) / 512;
    }

    Ok(metadata)
}

fn fstat_common(fd: u32, buffer_pointer: u32, legacy: bool) -> i32 {
    match fd_metadata(fd) {
        Ok(metadata) => copy_stat(buffer_pointer, &metadata, legacy),
        Err(error) => error,
    }
}

/// `fstat(fd, struct stat *)` (номер Linux i386 108).
pub fn fstat(fd: u32, buffer_pointer: u32) -> i32 {
    fstat_common(fd, buffer_pointer, true)
}

/// `fstat64(fd, struct stat64 *)` (номер Linux i386 197).
pub fn fstat64(fd: u32, buffer_pointer: u32) -> i32 {
    fstat_common(fd, buffer_pointer, false)
}

fn getdents_common(fd: u32, pointer: u32, count: u32, legacy: bool) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    if description < 0 {
        return -errno::ENOTDIR;
    }

    let file = slot(description as usize);

    if !file.used || !file.readable {
        return -errno::EBADF;
    }

    if !file.directory {
        return -errno::ENOTDIR;
    }

    if pointer == 0 {
        return -errno::EFAULT;
    }

    let count = count as usize;

    if count == 0 || !usercopy::access(pointer, count, true) {
        return if count == 0 { -errno::EINVAL } else { -errno::EFAULT };
    }

    let location = if file.proc {
        None
    } else {
        match file.location() {
            Some(location) => Some(location),
            None => return -errno::EIO,
        }
    };

    let output = unsafe {
        core::slice::from_raw_parts_mut(pointer as *mut u8, count)
    };
    let mut written = 0usize;

    loop {
        let entry = if file.proc {
            match procfs::dirent(&file.path[..file.path_len], file.offset as usize) {
                Some(entry) => entry,
                None => break,
            }
        } else {
            match fs::read_directory_entry(
                location.as_ref().unwrap(),
                file.offset as usize,
            ) {
                Ok(Some(entry)) => entry,
                Ok(None) => break,
                Err(error) => {
                    if written > 0 {
                        break;
                    }
                    return transfer_errno(error);
                }
            }
        };

        let name_len = entry.name_len;
        let header_len = if legacy { 10 } else { 19 };
        let record_len = (header_len + name_len + 1 + 3) & !3;

        if record_len > count - written {
            if written == 0 {
                return -errno::EINVAL;
            }
            break;
        }

        let base = written;
        output[base..base + record_len].fill(0);

        if legacy {
            put_u32(output, base, entry.ino as u32);
            put_u32(output, base + 4, (file.offset + 1) as u32);
            output[base + 8..base + 10]
                .copy_from_slice(&(record_len as u16).to_le_bytes());
            output[base + 10..base + 10 + name_len]
                .copy_from_slice(&entry.name[..name_len]);
            output[base + 10 + name_len] = 0;
        } else {
            put_u64(output, base, entry.ino);
            put_u64(output, base + 8, file.offset + 1);
            output[base + 16..base + 18]
                .copy_from_slice(&(record_len as u16).to_le_bytes());
            output[base + 18] = entry.file_type;
            output[base + 19..base + 19 + name_len]
                .copy_from_slice(&entry.name[..name_len]);
            output[base + 19 + name_len] = 0;
        }

        written += record_len;
        file.offset += 1;
    }

    written as i32
}

/// `getdents(fd, dirp, count)` (номер Linux i386 141).
///
/// Старый формат `struct linux_dirent`: 32-битные `d_ino`/`d_off`,
/// 16-битный `d_reclen`, имя с NUL на смещении 10; без `d_type`.
pub fn getdents(fd: u32, pointer: u32, count: u32) -> i32 {
    getdents_common(fd, pointer, count, true)
}

/// `getdents64(fd, dirp, count)` (номер Linux i386 220).
pub fn getdents64(fd: u32, pointer: u32, count: u32) -> i32 {
    getdents_common(fd, pointer, count, false)
}

/// `mkdir(path, mode)` (номер Linux i386 39).
pub fn mkdir(path_pointer: u32, mode: u32) -> i32 {
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    mkdir_from_location(location, mode)
}

/// `mkdirat(dirfd, path, mode)` (номер Linux i386 296).
pub fn mkdirat(dirfd: u32, path_pointer: u32, mode: u32) -> i32 {
    let location = match resolve_at_user_path(dirfd as i32, path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    mkdir_from_location(location, mode)
}

fn mkdir_from_location(location: FileLocation, mode: u32) -> i32 {
    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            false,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if let Err(error) =
        fs::check_parent(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
            true,
        )
    {
        return transfer_errno(error);
    }

    let (owner, group, permissions) = creation_context(
        &location,
        &credentials,
        (mode & 0o7777) & !current_umask(),
        true,
    );

    if let Err(error) = fs::make_directory(&location, permissions) {
        return transfer_errno(error);
    }

    if location.kind == FsKind::Ext4 {
        if let Err(error) = fs::set_owner(&location, owner, group) {
            return transfer_errno(error);
        }
        // set_owner сбрасывает set-ID биты, поэтому итоговый режим с
        // унаследованным S_ISGID применяется после смены владельца.
        if let Err(error) = fs::set_mode(&location, permissions) {
            return transfer_errno(error);
        }
    }

    0
}

/// `rmdir(path)` (номер Linux i386 40).
pub fn rmdir(path_pointer: u32) -> i32 {
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    remove_directory_from_location(location)
}

fn remove_directory_from_location(location: FileLocation) -> i32 {
    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            false,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if let Err(error) =
        fs::check_parent(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
            true,
        )
    {
        return transfer_errno(error);
    }

    let metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };
    if sticky_denies_delete(&location, &metadata, &credentials) {
        return -errno::EPERM;
    }

    match fs::remove_directory(&location) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

/// `unlink(path)` (номер Linux i386 10).
pub fn unlink(path_pointer: u32) -> i32 {
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    unlink_from_location(location)
}

/// `unlinkat(dirfd, path, flags)` (номер Linux i386 301).
pub fn unlinkat(dirfd: u32, path_pointer: u32, flags: u32) -> i32 {
    if flags & !AT_REMOVEDIR != 0 {
        return -errno::EINVAL;
    }

    let location = match resolve_at_user_path(dirfd as i32, path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };

    if flags & AT_REMOVEDIR != 0 {
        remove_directory_from_location(location)
    } else {
        unlink_from_location(location)
    }
}

fn unlink_from_location(location: FileLocation) -> i32 {
    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            false,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if let Err(error) =
        fs::check_parent(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
            true,
        )
    {
        return transfer_errno(error);
    }

    let metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };
    if sticky_denies_delete(&location, &metadata, &credentials) {
        return -errno::EPERM;
    }

    match fs::unlink(&location) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

/// `chmod(path, mode)` (номер Linux i386 15).
pub fn chmod(path_pointer: u32, mode: u32) -> i32 {
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    chmod_from_location(location, mode, true, false)
}

/// `fchmodat(dirfd, path, mode)` (номер Linux i386 306).
pub fn fchmodat(dirfd: u32, path_pointer: u32, mode: u32) -> i32 {
    let location = match resolve_at_user_path(dirfd as i32, path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    chmod_from_location(location, mode, true, false)
}

/// `fchmodat2(dirfd, path, mode, flags)` (номер Linux i386 452).
///
/// Поддерживает `AT_SYMLINK_NOFOLLOW` (для самой символической ссылки
/// Linux возвращает `-EOPNOTSUPP`) и `AT_EMPTY_PATH` (в том числе для
/// `AT_FDCWD`, то есть текущий каталог).
pub fn fchmodat2(
    dirfd: u32,
    path_pointer: u32,
    mode: u32,
    flags: u32,
) -> i32 {
    if flags & !(AT_SYMLINK_NOFOLLOW | AT_EMPTY_PATH) != 0 {
        return -errno::EINVAL;
    }

    let (path, length) = match read_path_string(path_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };

    let location = if length == 0 {
        if flags & AT_EMPTY_PATH == 0 {
            return -errno::ENOENT;
        }

        if dirfd as i32 == AT_FDCWD {
            match cwd_location() {
                Ok(location) => location,
                Err(error) => return -error,
            }
        } else {
            match fd_location(dirfd) {
                Ok(location) => location,
                Err(error) => return -error,
            }
        }
    } else {
        match resolve_at_path(dirfd as i32, &path[..length]) {
            Ok(location) => location,
            Err(error) => return -error,
        }
    };

    let follow_final = flags & AT_SYMLINK_NOFOLLOW == 0;
    chmod_from_location(
        location,
        mode,
        follow_final,
        flags & AT_SYMLINK_NOFOLLOW != 0,
    )
}

fn chmod_from_location(
    location: FileLocation,
    mode: u32,
    follow_final: bool,
    reject_symlink: bool,
) -> i32 {
    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            follow_final,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if let Err(error) =
        fs::check_traverse(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        )
    {
        return transfer_errno(error);
    }

    let metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };

    if reject_symlink && metadata.is_symlink() {
        return -errno::EOPNOTSUPP;
    }

    if credentials.euid != 0 && credentials.fsuid != metadata.uid {
        return -errno::EPERM;
    }

    let mode = sanitize_chmod_mode(&credentials, &metadata, mode);

    match fs::set_mode(&location, mode) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

/// Описание открытого файла и его расположение для `fchmod`/`fchown`.
fn fd_location(fd: u32) -> Result<FileLocation, i32> {
    let Some(description) = fd_description(fd) else {
        return Err(errno::EBADF);
    };

    if description < 0 {
        return Err(errno::EINVAL);
    }

    let file = slot(description as usize);

    if !file.used {
        return Err(errno::EBADF);
    }

    if file.pipe >= 0 || file.console {
        return Err(errno::EINVAL);
    }

    file.location().ok_or(errno::EIO)
}

/// `fchmod(fd, mode)` (номер Linux i386 94).
pub fn fchmod(fd: u32, mode: u32) -> i32 {
    let location = match fd_location(fd) {
        Ok(location) => location,
        Err(error) => return -error,
    };

    let credentials = current_credentials();

    if let Err(error) =
        fs::check_traverse(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        )
    {
        return transfer_errno(error);
    }

    let metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };

    if credentials.euid != 0 && credentials.fsuid != metadata.uid {
        return -errno::EPERM;
    }

    let mode = sanitize_chmod_mode(&credentials, &metadata, mode);

    match fs::set_mode(&location, mode) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

fn owner_change(
    location: &FileLocation,
    owner: u32,
    group: u32,
) -> i32 {
    let credentials = current_credentials();

    if let Err(error) =
        fs::check_traverse(
            location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        )
    {
        return transfer_errno(error);
    }

    let metadata = match fs::metadata(location) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };

    let new_uid = if owner == u32::MAX { metadata.uid } else { owner };
    let new_gid = if group == u32::MAX { metadata.gid } else { group };

    if credentials.euid != 0 {
        if credentials.fsuid != metadata.uid {
            return -errno::EPERM;
        }

        if owner != u32::MAX && new_uid != metadata.uid {
            return -errno::EPERM;
        }

        if group != u32::MAX
            && new_gid != credentials.gid
            && new_gid != credentials.fsgid
            && !credentials.group_list().contains(&new_gid)
        {
            return -errno::EPERM;
        }
    }

    match fs::set_owner(location, new_uid, new_gid) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

/// `chown(path, owner, group)` (номера Linux i386 182/212).
pub fn chown(path_pointer: u32, owner: u32, group: u32) -> i32 {
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    chown_from_location(location, owner, group, true)
}

/// `lchown(path, owner, group)` (номера Linux i386 16/198).
///
/// В отличие от `chown`, не следует по конечной символической ссылке.
pub fn lchown(path_pointer: u32, owner: u32, group: u32) -> i32 {
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    chown_from_location(location, owner, group, false)
}

/// `fchownat(dirfd, path, owner, group, flags)` (номер Linux i386 298).
pub fn fchownat(
    dirfd: u32,
    path_pointer: u32,
    owner: u32,
    group: u32,
    flags: u32,
) -> i32 {
    if flags & !(AT_SYMLINK_NOFOLLOW | AT_EMPTY_PATH) != 0 {
        return -errno::EINVAL;
    }

    let (path, length) = match read_path_string(path_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };

    if length == 0 {
        if flags & AT_EMPTY_PATH == 0 {
            return -errno::ENOENT;
        }
        if dirfd as i32 == AT_FDCWD {
            return -errno::ENOENT;
        }
        let location = match fd_location(dirfd) {
            Ok(location) => location,
            Err(error) => return error,
        };
        return owner_change(&location, owner, group);
    }

    let location = match resolve_at_path(dirfd as i32, &path[..length]) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    chown_from_location(
        location,
        owner,
        group,
        flags & AT_SYMLINK_NOFOLLOW == 0,
    )
}

fn chown_from_location(
    location: FileLocation,
    owner: u32,
    group: u32,
    follow_final: bool,
) -> i32 {
    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            follow_final,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    owner_change(&location, owner, group)
}

/// `fchown(fd, owner, group)` (номера Linux i386 95/207).
pub fn fchown(fd: u32, owner: u32, group: u32) -> i32 {
    let location = match fd_location(fd) {
        Ok(location) => location,
        Err(error) => return -error,
    };

    owner_change(&location, owner, group)
}

/// `fchdir(fd)` (номер Linux i386 133).
///
/// Меняет текущий каталог на открытый каталог, проверяя право поиска
/// (`x`) на самом каталоге и его предках.
pub fn fchdir(fd: u32) -> i32 {
    let location = match fd_directory_location(fd) {
        Ok(location) => location,
        Err(error) => return -error,
    };

    if procfs::is_proc_path(location.path()) {
        return match procfs::metadata(location.path(), true) {
            Ok(metadata) if metadata.is_directory() => {
                #[cfg(target_arch = "x86")]
                {
                    if crate::process::set_current_cwd(location.path()) {
                        0
                    } else {
                        -errno::ENAMETOOLONG
                    }
                }
                #[cfg(not(target_arch = "x86"))]
                {
                    -errno::ENOSYS
                }
            }
            Ok(_) => -errno::ENOTDIR,
            Err(error) => error,
        };
    }

    let credentials = current_credentials();

    match fs::check_directory_access(
         &location,
         credentials.fsuid,
         credentials.fsgid,
         credentials.group_list(),
         fs::MAY_EXEC,
     ) {
        Ok(()) => {
            #[cfg(target_arch = "x86")]
            {
                if crate::process::set_current_cwd(location.path()) {
                    0
                } else {
                    -errno::ENAMETOOLONG
                }
            }

            #[cfg(not(target_arch = "x86"))]
            {
                let _ = location;
                -errno::ENOSYS
            }
        }
        Err(error) => transfer_errno(error),
    }
}

const UTIME_NOW: u32 = 1_073_741_823;
const UTIME_OMIT: u32 = 1_073_741_822;

#[derive(Clone, Copy, PartialEq)]
enum TimeValue {
    Omit,
    Now,
    Set(fs::FileTime),
}

fn read_u32_le(buffer: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        buffer[offset],
        buffer[offset + 1],
        buffer[offset + 2],
        buffer[offset + 3],
    ])
}

fn parse_one_timespec(raw: &[u8]) -> Result<TimeValue, i32> {
    let seconds = read_u32_le(raw, 0) as i32;
    let nanoseconds = read_u32_le(raw, 4);

    if nanoseconds == UTIME_NOW {
        return Ok(TimeValue::Now);
    }
    if nanoseconds == UTIME_OMIT {
        return Ok(TimeValue::Omit);
    }
    if nanoseconds >= 1_000_000_000 || seconds < 0 {
        return Err(errno::EINVAL);
    }

    Ok(TimeValue::Set(fs::FileTime::new(
        seconds as u32,
        nanoseconds,
    )))
}

fn parse_timespec_pair(pointer: u32) -> Result<(TimeValue, TimeValue), i32> {
    if pointer == 0 {
        return Ok((TimeValue::Now, TimeValue::Now));
    }

    let mut raw = [0u8; 16];
    if !usercopy::copy_from_user(&mut raw, pointer) {
        return Err(errno::EFAULT);
    }

    Ok((parse_one_timespec(&raw[0..8])?, parse_one_timespec(&raw[8..16])?))
}

fn parse_timeval_pair(pointer: u32) -> Result<(TimeValue, TimeValue), i32> {
    if pointer == 0 {
        return Ok((TimeValue::Now, TimeValue::Now));
    }

    let mut raw = [0u8; 16];
    if !usercopy::copy_from_user(&mut raw, pointer) {
        return Err(errno::EFAULT);
    }

    let parse = |offset: usize| -> Result<TimeValue, i32> {
        let seconds = read_u32_le(&raw, offset) as i32;
        let microseconds = read_u32_le(&raw, offset + 4);
        if seconds < 0 || microseconds >= 1_000_000 {
            return Err(errno::EINVAL);
        }
        Ok(TimeValue::Set(fs::FileTime::new(
            seconds as u32,
            microseconds * 1000,
        )))
    };

    Ok((parse(0)?, parse(8)?))
}

fn parse_utimbuf(pointer: u32) -> Result<(TimeValue, TimeValue), i32> {
    if pointer == 0 {
        return Ok((TimeValue::Now, TimeValue::Now));
    }

    let mut raw = [0u8; 8];
    if !usercopy::copy_from_user(&mut raw, pointer) {
        return Err(errno::EFAULT);
    }

    let parse = |offset: usize| -> Result<TimeValue, i32> {
        let seconds = read_u32_le(&raw, offset) as i32;
        if seconds < 0 {
            return Err(errno::EINVAL);
        }
        Ok(TimeValue::Set(fs::FileTime::new(seconds as u32, 0)))
    };

    Ok((parse(0)?, parse(4)?))
}

fn apply_times(
    location: FileLocation,
    follow_final: bool,
    atime: TimeValue,
    mtime: TimeValue,
) -> i32 {
    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            follow_final,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if let Err(error) =
        fs::check_traverse(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        )
    {
        return transfer_errno(error);
    }

    let metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };

    if atime == TimeValue::Omit && mtime == TimeValue::Omit {
        return 0;
    }

    if atime == TimeValue::Now && mtime == TimeValue::Now {
        if credentials.euid != 0
            && credentials.fsuid != metadata.uid
            && !fs::mode_allows(
                &metadata,
                credentials.fsuid,
                credentials.fsgid,
                credentials.group_list(),
                fs::MAY_WRITE,
            )
        {
            return -errno::EACCES;
        }
    } else if credentials.euid != 0 && credentials.fsuid != metadata.uid {
        return -errno::EPERM;
    }

    let now = fs::FileTime::new(crate::rtc::unix_now(), 0);
    let resolved_atime = match atime {
        TimeValue::Omit => None,
        TimeValue::Now => Some(now),
        TimeValue::Set(value) => Some(value),
    };
    let resolved_mtime = match mtime {
        TimeValue::Omit => None,
        TimeValue::Now => Some(now),
        TimeValue::Set(value) => Some(value),
    };

    match fs::set_times(&location, resolved_atime, resolved_mtime, now) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

/// `utime(path, const struct utimbuf *)` (номер Linux i386 30).
pub fn utime(path_pointer: u32, times_pointer: u32) -> i32 {
    let (atime, mtime) = match parse_utimbuf(times_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    apply_times(location, true, atime, mtime)
}

/// `utimes(path, const struct timeval[2])` (номер Linux i386 271).
pub fn utimes(path_pointer: u32, times_pointer: u32) -> i32 {
    let (atime, mtime) = match parse_timeval_pair(times_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    apply_times(location, true, atime, mtime)
}

/// `futimesat(dirfd, path, const struct timeval[2])` (номер 299).
pub fn futimesat(dirfd: u32, path_pointer: u32, times_pointer: u32) -> i32 {
    let (atime, mtime) = match parse_timeval_pair(times_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };

    if path_pointer == 0 {
        if dirfd as i32 == AT_FDCWD {
            return -errno::EFAULT;
        }
        let location = match fd_location(dirfd) {
            Ok(location) => location,
            Err(error) => return -error,
        };
        return apply_times(location, false, atime, mtime);
    }

    let (path, length) = match read_path_string(path_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };
    let location = match resolve_at_path(dirfd as i32, &path[..length]) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    apply_times(location, true, atime, mtime)
}

/// `utimensat(dirfd, path, const struct timespec[2], flags)` (номер 320).
pub fn utimensat(
    dirfd: u32,
    path_pointer: u32,
    times_pointer: u32,
    flags: u32,
) -> i32 {
    if flags & !(AT_SYMLINK_NOFOLLOW | AT_EMPTY_PATH) != 0 {
        return -errno::EINVAL;
    }

    let (atime, mtime) = match parse_timespec_pair(times_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };

    if path_pointer == 0 {
        if dirfd as i32 == AT_FDCWD {
            return -errno::EFAULT;
        }
        if flags & AT_SYMLINK_NOFOLLOW != 0 {
            return -errno::EINVAL;
        }
        let location = match fd_location(dirfd) {
            Ok(location) => location,
            Err(error) => return -error,
        };
        return apply_times(location, false, atime, mtime);
    }

    let (path, length) = match read_path_string(path_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };

    if length == 0 {
        if flags & AT_EMPTY_PATH == 0 || dirfd as i32 == AT_FDCWD {
            return -errno::ENOENT;
        }
        let location = match fd_location(dirfd) {
            Ok(location) => location,
            Err(error) => return -error,
        };
        return apply_times(location, false, atime, mtime);
    }

    let location = match resolve_at_path(dirfd as i32, &path[..length]) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    apply_times(
        location,
        flags & AT_SYMLINK_NOFOLLOW == 0,
        atime,
        mtime,
    )
}

fn truncate_length_32(raw: u32) -> Result<u64, i32> {
    let signed = raw as i32;
    if signed < 0 {
        return Err(errno::EINVAL);
    }
    let length = signed as u64;
    if length > FILE_BUFFER_SIZE as u64 {
        return Err(errno::EFBIG);
    }
    Ok(length)
}

fn truncate_length_64(low: u32, high: u32) -> Result<u64, i32> {
    let length = ((high as u64) << 32) | low as u64;
    if (length as i64) < 0 {
        return Err(errno::EINVAL);
    }
    if length > FILE_BUFFER_SIZE as u64 {
        return Err(errno::EFBIG);
    }
    Ok(length)
}

fn truncate_path_common(path_pointer: u32, length: u64) -> i32 {
    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };

    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            true,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if let Err(error) =
        fs::check_traverse(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        )
    {
        return transfer_errno(error);
    }

    let metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };

    if metadata.is_directory() {
        return -errno::EISDIR;
    }

    if metadata.mode & 0o170000 != 0o100000 {
        return -errno::EINVAL;
    }

    if !fs::mode_allows(
         &metadata,
         credentials.fsuid,
         credentials.fsgid,
         credentials.group_list(),
         fs::MAY_WRITE,
     ) {
        return -errno::EACCES;
    }

    match fs::truncate_file(&location, length) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

fn ftruncate_common(fd: u32, length: u64) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };

    if description < 0 {
        return -errno::EINVAL;
    }

    let file = slot(description as usize);

    if !file.used {
        return -errno::EBADF;
    }

    if file.directory || file.pipe >= 0 || file.console {
        return -errno::EINVAL;
    }

    if !file.writable {
        return -errno::EBADF;
    }

    let length = length as usize;

    if length > file.capacity || file.buffer.is_null() {
        if let Err(error) = ensure_file_capacity(file, length) {
            return error;
        }
    }

    if length as u64 != file.length {
        if length as u64 > file.length {
            let start = file.length as usize;
            unsafe {
                core::ptr::write_bytes(
                    file.buffer.add(start),
                    0,
                    length - start,
                );
            }
        }

        file.length = length as u64;
        file.dirty = true;
    }

    0
}

/// `truncate(path, length)` (номер Linux i386 92).
pub fn truncate(path_pointer: u32, length: u32) -> i32 {
    let length = match truncate_length_32(length) {
        Ok(length) => length,
        Err(error) => return -error,
    };
    truncate_path_common(path_pointer, length)
}

/// `truncate64(path, length_low, length_high)` (номер Linux i386 193).
pub fn truncate64(path_pointer: u32, low: u32, high: u32) -> i32 {
    let length = match truncate_length_64(low, high) {
        Ok(length) => length,
        Err(error) => return -error,
    };
    truncate_path_common(path_pointer, length)
}

/// `ftruncate(fd, length)` (номер Linux i386 93).
pub fn ftruncate(fd: u32, length: u32) -> i32 {
    let length = match truncate_length_32(length) {
        Ok(length) => length,
        Err(error) => return -error,
    };
    ftruncate_common(fd, length)
}

/// `ftruncate64(fd, length_low, length_high)` (номер Linux i386 194).
pub fn ftruncate64(fd: u32, low: u32, high: u32) -> i32 {
    let length = match truncate_length_64(low, high) {
        Ok(length) => length,
        Err(error) => return -error,
    };
    ftruncate_common(fd, length)
}

/// `access(path, mode)` (номер Linux i386 33).
pub fn access(path_pointer: u32, mode: u32) -> i32 {
    if mode & !7 != 0 {
        return -errno::EINVAL;
    }

    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    access_from_location(location, mode, false, true)
}

/// `faccessat(dirfd, path, mode)` (номер Linux i386 307).
pub fn faccessat(dirfd: u32, path_pointer: u32, mode: u32) -> i32 {
    if mode & !7 != 0 {
        return -errno::EINVAL;
    }

    let location = match resolve_at_user_path(dirfd as i32, path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    access_from_location(location, mode, false, true)
}

fn access_from_metadata(
    metadata: &fs::Metadata,
    uid: u32,
    gid: u32,
    groups: &[u32],
    mode: u32,
) -> i32 {
    if mode == 0 {
        0
    } else if fs::mode_allows(metadata, uid, gid, groups, mode) {
        0
    } else {
        -errno::EACCES
    }
}

/// `faccessat2(dirfd, path, mode, flags)` (номер Linux i386 439).
///
/// Поддерживает `AT_EACCESS` (проверка по эффективным uid/gid),
/// `AT_SYMLINK_NOFOLLOW` и `AT_EMPTY_PATH` (включая `AT_FDCWD`).
pub fn faccessat2(
    dirfd: u32,
    path_pointer: u32,
    mode: u32,
    flags: u32,
) -> i32 {
    if mode & !7 != 0 {
        return -errno::EINVAL;
    }

    if flags & !(AT_EACCESS | AT_SYMLINK_NOFOLLOW | AT_EMPTY_PATH) != 0 {
        return -errno::EINVAL;
    }

    let (path, length) = match read_path_string(path_pointer) {
        Ok(value) => value,
        Err(error) => return -error,
    };

    let credentials = current_credentials();
    let (uid, gid) = if flags & AT_EACCESS != 0 {
        (credentials.euid, credentials.egid)
    } else {
        (credentials.uid, credentials.gid)
    };

    if length == 0 {
        if flags & AT_EMPTY_PATH == 0 {
            return -errno::ENOENT;
        }

        if dirfd as i32 == AT_FDCWD {
            let location = match cwd_location() {
                Ok(location) => location,
                Err(error) => return -error,
            };
            return access_from_location(
                location,
                mode,
                flags & AT_EACCESS != 0,
                flags & AT_SYMLINK_NOFOLLOW == 0,
            );
        }

        let metadata = match fd_metadata(dirfd) {
            Ok(metadata) => metadata,
            Err(error) => return error,
        };
        return access_from_metadata(
            &metadata,
            uid,
            gid,
            credentials.group_list(),
            mode,
        );
    }

    let location = match resolve_at_path(dirfd as i32, &path[..length]) {
        Ok(location) => location,
        Err(error) => return -error,
    };

    access_from_location(
        location,
        mode,
        flags & AT_EACCESS != 0,
        flags & AT_SYMLINK_NOFOLLOW == 0,
    )
}

fn access_from_location(
    location: FileLocation,
    mode: u32,
    use_effective: bool,
    follow_final: bool,
) -> i32 {
    // POSIX `access` проверяет права по реальным uid/gid; AT_EACCESS
    // переключает проверку на эффективные.
    let credentials = current_credentials();
    let (uid, gid) = if use_effective {
        (credentials.euid, credentials.egid)
    } else {
        (credentials.uid, credentials.gid)
    };
    if procfs::is_proc_path(location.path()) {
        return match procfs::metadata(location.path(), follow_final) {
            Ok(metadata) => access_from_metadata(
                &metadata,
                uid,
                gid,
                credentials.group_list(),
                mode,
            ),
            Err(error) => error,
        };
    }
    let location = match resolve_location(
            location,
            follow_final,
            uid,
            gid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if let Err(error) = fs::check_traverse(
            &location,
            uid,
            gid,
            credentials.group_list(),
        ) {
        return transfer_errno(error);
    }

    let metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };

    access_from_metadata(&metadata, uid, gid, credentials.group_list(), mode)
}


fn path_is_within(path: &[u8], directory: &[u8]) -> bool {
    path.len() > directory.len()
        && &path[..directory.len()] == directory
        && path[directory.len()] == b'/'
}

/// `link(oldpath, newpath)` (номер Linux i386 9).
pub fn link(old_path_pointer: u32, new_path_pointer: u32) -> i32 {
    let old = match resolve_user_path(old_path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    let new = match resolve_user_path(new_path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    link_from_locations(old, new, false)
}

/// `linkat(olddirfd, oldpath, newdirfd, newpath, flags)` (номер 303).
pub fn linkat(
    old_dirfd: u32,
    old_path_pointer: u32,
    new_dirfd: u32,
    new_path_pointer: u32,
    flags: u32,
) -> i32 {
    if flags & !AT_SYMLINK_FOLLOW != 0 {
        return -errno::EINVAL;
    }

    let old = match resolve_at_user_path(old_dirfd as i32, old_path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    let new = match resolve_at_user_path(new_dirfd as i32, new_path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    link_from_locations(old, new, flags & AT_SYMLINK_FOLLOW != 0)
}

fn link_from_locations(
    old_location: FileLocation,
    new_location: FileLocation,
    follow_old: bool,
) -> i32 {
    let credentials = current_credentials();
    let old = match resolve_location(
            old_location,
            follow_old,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };
    let new = match resolve_location(
            new_location,
            false,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    let old_metadata = match fs::metadata(&old) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };
    if old_metadata.is_directory() {
        return -errno::EPERM;
    }

    if let Err(error) =
        fs::check_parent(
            &new,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
            true,
        )
    {
        return transfer_errno(error);
    }

    match fs::metadata(&new) {
        Ok(_) => return -errno::EEXIST,
        Err(fs::TransferError::NotFound) => {}
        Err(error) => return transfer_errno(error),
    }

    match fs::hard_link(&old, &new) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

/// `rename(oldpath, newpath)` (номер Linux i386 38).
pub fn rename(old_path_pointer: u32, new_path_pointer: u32) -> i32 {
    let old = match resolve_user_path(old_path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    let new = match resolve_user_path(new_path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    rename_from_locations(old, new)
}

/// `renameat(olddirfd, oldpath, newdirfd, newpath)` (номер 302).
pub fn renameat(
    old_dirfd: u32,
    old_path_pointer: u32,
    new_dirfd: u32,
    new_path_pointer: u32,
) -> i32 {
    let old = match resolve_at_user_path(old_dirfd as i32, old_path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    let new = match resolve_at_user_path(new_dirfd as i32, new_path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    rename_from_locations(old, new)
}

fn rename_from_locations(
    old_location: FileLocation,
    new_location: FileLocation,
) -> i32 {
    let credentials = current_credentials();
    let old = match resolve_location(
            old_location,
            false,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };
    let new = match resolve_location(
            new_location,
            false,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if old.path() == b"/" || new.path() == b"/" {
        return -errno::EBUSY;
    }

    let old_metadata = match fs::metadata(&old) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };
    let new_metadata = match fs::metadata(&new) {
        Ok(metadata) => Some(metadata),
        Err(fs::TransferError::NotFound) => None,
        Err(error) => return transfer_errno(error),
    };

    if old_metadata.is_directory() {
        if path_is_within(new.path(), old.path()) {
            return -errno::EINVAL;
        }
        if let Some(destination) = new_metadata {
            if !destination.is_directory() {
                return -errno::ENOTDIR;
            }
        }
    } else if let Some(destination) = new_metadata {
        if destination.is_directory() {
            return -errno::EISDIR;
        }
    }

    if let Err(error) =
        fs::check_parent(
            &old,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
            true,
        )
    {
        return transfer_errno(error);
    }
    if let Err(error) =
        fs::check_parent(
            &new,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
            true,
        )
    {
        return transfer_errno(error);
    }

    if sticky_denies_delete(&old, &old_metadata, &credentials) {
        return -errno::EPERM;
    }
    if let Some(destination) = new_metadata {
        if sticky_denies_delete(&new, &destination, &credentials) {
            return -errno::EPERM;
        }
    }

    match fs::rename(&old, &new) {
        Ok(()) => 0,
        Err(error) => transfer_errno(error),
    }
}

/// `symlink(target, linkpath)` (номер Linux i386 83).
pub fn symlink(target_pointer: u32, path_pointer: u32) -> i32 {
    let mut target = [0u8; PATH_MAX];
    let target_len = match usercopy::copy_c_string(&mut target, target_pointer) {
        Some(length) => length,
        None => return -errno::EFAULT,
    };
    if target_len == 0 {
        return -errno::ENOENT;
    }

    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    symlink_from_location(&target[..target_len], location)
}

/// `symlinkat(target, newdirfd, linkpath)` (номер Linux i386 304).
pub fn symlinkat(target_pointer: u32, dirfd: u32, path_pointer: u32) -> i32 {
    let mut target = [0u8; PATH_MAX];
    let target_len = match usercopy::copy_c_string(&mut target, target_pointer) {
        Some(length) => length,
        None => return -errno::EFAULT,
    };
    if target_len == 0 {
        return -errno::ENOENT;
    }

    let location = match resolve_at_user_path(dirfd as i32, path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    symlink_from_location(&target[..target_len], location)
}

fn symlink_from_location(target: &[u8], location: FileLocation) -> i32 {
    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            false,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    if let Err(error) = fs::check_parent(
            &location,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
            true,
        ) {
        return transfer_errno(error);
    }

    match fs::metadata(&location) {
        Ok(_) => return -errno::EEXIST,
        Err(fs::TransferError::NotFound) => {}
        Err(error) => return transfer_errno(error),
    }

    if let Err(error) = fs::make_symlink(target, &location) {
        return transfer_errno(error);
    }

    if location.kind == FsKind::Ext4 {
        let (owner, group, _) =
            creation_context(&location, &credentials, 0, false);
        if let Err(error) = fs::set_owner(&location, owner, group) {
            return transfer_errno(error);
        }
    }

    0
}

/// `readlink(path, buf, bufsiz)` (номер Linux i386 85).
pub fn readlink(path_pointer: u32, buffer_pointer: u32, size: u32) -> i32 {
    if size == 0 {
        return -errno::EINVAL;
    }
    if buffer_pointer == 0 {
        return -errno::EFAULT;
    }

    let location = match resolve_user_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    readlink_from_location(location, buffer_pointer, size)
}

/// `readlinkat(dirfd, path, buf, bufsiz)` (номер Linux i386 305).
pub fn readlinkat(
    dirfd: u32,
    path_pointer: u32,
    buffer_pointer: u32,
    size: u32,
) -> i32 {
    if size == 0 {
        return -errno::EINVAL;
    }
    if buffer_pointer == 0 {
        return -errno::EFAULT;
    }

    let location = match resolve_at_user_path(dirfd as i32, path_pointer) {
        Ok(location) => location,
        Err(error) => return -error,
    };
    readlink_from_location(location, buffer_pointer, size)
}

fn readlink_from_location(
    location: FileLocation,
    buffer_pointer: u32,
    size: u32,
) -> i32 {
    if procfs::is_proc_path(location.path()) {
        let mut target = [0u8; PATH_MAX];
        let length = match procfs::readlink(location.path(), &mut target) {
            Ok(length) => length,
            Err(error) => return error,
        };
        let count = core::cmp::min(length, size as usize);
        if count > 0 && !usercopy::copy_to_user(buffer_pointer, &target[..count]) {
            return -errno::EFAULT;
        }
        return count as i32;
    }

    let credentials = current_credentials();
    let location = match resolve_location(
            location,
            false,
            credentials.fsuid,
            credentials.fsgid,
            credentials.group_list(),
        ) {
        Ok(location) => location,
        Err(error) => return error,
    };

    let metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(error) => return transfer_errno(error),
    };
    if !metadata.is_symlink() {
        return -errno::EINVAL;
    }

    let mut target = [0u8; PATH_MAX];
    let length = match fs::read_link(&location, &mut target) {
        Ok(length) => length,
        Err(error) => return transfer_errno(error),
    };
    let count = core::cmp::min(length, size as usize);
    if count > 0 && !usercopy::copy_to_user(buffer_pointer, &target[..count]) {
        return -errno::EFAULT;
    }

    count as i32
}


/// Статистика файловой системы для `statfs`/`fstatfs` и 64-битных вариантов.
struct FsStats {
    f_type: u32,
    f_bsize: u32,
    f_blocks: u64,
    f_bfree: u64,
    f_bavail: u64,
    f_files: u64,
    f_ffree: u64,
    f_fsid: [u32; 2],
    f_namelen: u32,
    f_frsize: u32,
    f_flags: u32,
}

fn proc_stats() -> FsStats {
    FsStats {
        f_type: 0x9fa0,
        f_bsize: 4096,
        f_blocks: 0,
        f_bfree: 0,
        f_bavail: 0,
        f_files: 0,
        f_ffree: 0,
        f_fsid: [0, 0],
        f_namelen: 255,
        f_frsize: 4096,
        f_flags: 0,
    }
}

fn ext4_stats(location: &FileLocation) -> Result<FsStats, i32> {
    let device = crate::fs::ext4::AtaDevice::new(location.device);
    let filesystem = crate::fs::ext4::Ext4::mount(
        &device,
        location.start_lba,
        location.sectors,
    )
    .map_err(|_| -errno::EIO)?;
    let block_size = filesystem.block_size();
    let uuid = filesystem.uuid();
    Ok(FsStats {
        f_type: 0xef53,
        f_bsize: block_size,
        f_blocks: filesystem.blocks_count(),
        f_bfree: filesystem.free_blocks_count(),
        f_bavail: filesystem.free_blocks_count(),
        f_files: filesystem.inodes_count() as u64,
        f_ffree: filesystem.free_inodes_count() as u64,
        f_fsid: [
            u32::from_le_bytes([uuid[0], uuid[1], uuid[2], uuid[3]]),
            u32::from_le_bytes([uuid[4], uuid[5], uuid[6], uuid[7]]),
        ],
        f_namelen: 255,
        f_frsize: block_size,
        f_flags: 0,
    })
}

fn stats_for_location(location: &FileLocation) -> Result<FsStats, i32> {
    if procfs::is_proc_path(location.path()) {
        return Ok(proc_stats());
    }
    match location.kind {
        FsKind::Ext4 => ext4_stats(location),
        FsKind::Exfat => Ok(FsStats {
            f_type: 0x2011_bab0,
            f_bsize: 512,
            f_blocks: 0,
            f_bfree: 0,
            f_bavail: 0,
            f_files: 0,
            f_ffree: 0,
            f_fsid: [0, 0],
            f_namelen: 255,
            f_frsize: 512,
            f_flags: 0,
        }),
        FsKind::Other => Err(-errno::ENOENT),
    }
}

fn resolve_statfs_path(path_pointer: u32) -> Result<FileLocation, i32> {
    let location = resolve_user_path(path_pointer)?;
    if procfs::is_proc_path(location.path()) {
        procfs::metadata(location.path(), true)?;
        return Ok(location);
    }
    let credentials = current_credentials();
    resolve_location(
        location,
        true,
        credentials.fsuid,
        credentials.fsgid,
        credentials.group_list(),
    )
}

fn write_statfs(buffer_pointer: u32, stats: &FsStats, wide: bool) -> i32 {
    if buffer_pointer == 0 {
        return -errno::EFAULT;
    }
    if wide {
        let mut output = [0u8; 84];
        put_u32(&mut output, 0, stats.f_type);
        put_u32(&mut output, 4, stats.f_bsize);
        put_u64(&mut output, 8, stats.f_blocks);
        put_u64(&mut output, 16, stats.f_bfree);
        put_u64(&mut output, 24, stats.f_bavail);
        put_u64(&mut output, 32, stats.f_files);
        put_u64(&mut output, 40, stats.f_ffree);
        put_u32(&mut output, 48, stats.f_fsid[0]);
        put_u32(&mut output, 52, stats.f_fsid[1]);
        put_u32(&mut output, 56, stats.f_namelen);
        put_u32(&mut output, 60, stats.f_frsize);
        put_u32(&mut output, 64, stats.f_flags);
        if usercopy::copy_to_user(buffer_pointer, &output) {
            0
        } else {
            -errno::EFAULT
        }
    } else {
        let mut output = [0u8; 64];
        let clamp = |value: u64| value.min(u32::MAX as u64) as u32;
        put_u32(&mut output, 0, stats.f_type);
        put_u32(&mut output, 4, stats.f_bsize);
        put_u32(&mut output, 8, clamp(stats.f_blocks));
        put_u32(&mut output, 12, clamp(stats.f_bfree));
        put_u32(&mut output, 16, clamp(stats.f_bavail));
        put_u32(&mut output, 20, clamp(stats.f_files));
        put_u32(&mut output, 24, clamp(stats.f_ffree));
        put_u32(&mut output, 28, stats.f_fsid[0]);
        put_u32(&mut output, 32, stats.f_fsid[1]);
        put_u32(&mut output, 36, stats.f_namelen);
        put_u32(&mut output, 40, stats.f_frsize);
        put_u32(&mut output, 44, stats.f_flags);
        if usercopy::copy_to_user(buffer_pointer, &output) {
            0
        } else {
            -errno::EFAULT
        }
    }
}

/// `statfs(path, buf)` (номер Linux i386 99).
pub fn statfs(path_pointer: u32, buffer_pointer: u32) -> i32 {
    let location = match resolve_statfs_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return error,
    };
    match stats_for_location(&location) {
        Ok(stats) => write_statfs(buffer_pointer, &stats, false),
        Err(error) => error,
    }
}

/// `fstatfs(fd, buf)` (номер Linux i386 100).
pub fn fstatfs(fd: u32, buffer_pointer: u32) -> i32 {
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };
    if is_console_description(description) || description < 0 {
        return write_statfs(buffer_pointer, &proc_stats(), false);
    }
    let file = slot(description as usize);
    if !file.used {
        return -errno::EBADF;
    }
    if file.proc {
        return write_statfs(buffer_pointer, &proc_stats(), false);
    }
    if file.pipe >= 0 {
        return write_statfs(buffer_pointer, &proc_stats(), false);
    }
    let Some(location) = file.location() else {
        return -errno::EIO;
    };
    match stats_for_location(&location) {
        Ok(stats) => write_statfs(buffer_pointer, &stats, false),
        Err(error) => error,
    }
}

/// `statfs64(path, size, buf)` (номер Linux i386 268).
pub fn statfs64(path_pointer: u32, size: u32, buffer_pointer: u32) -> i32 {
    if size != 84 {
        return -errno::EINVAL;
    }
    let location = match resolve_statfs_path(path_pointer) {
        Ok(location) => location,
        Err(error) => return error,
    };
    match stats_for_location(&location) {
        Ok(stats) => write_statfs(buffer_pointer, &stats, true),
        Err(error) => error,
    }
}

/// `fstatfs64(fd, size, buf)` (номер Linux i386 269).
pub fn fstatfs64(fd: u32, size: u32, buffer_pointer: u32) -> i32 {
    if size != 84 {
        return -errno::EINVAL;
    }
    let Some(description) = fd_description(fd) else {
        return -errno::EBADF;
    };
    if is_console_description(description) || description < 0 {
        return write_statfs(buffer_pointer, &proc_stats(), true);
    }
    let file = slot(description as usize);
    if !file.used {
        return -errno::EBADF;
    }
    if file.proc {
        return write_statfs(buffer_pointer, &proc_stats(), true);
    }
    if file.pipe >= 0 {
        return write_statfs(buffer_pointer, &proc_stats(), true);
    }
    let Some(location) = file.location() else {
        return -errno::EIO;
    };
    match stats_for_location(&location) {
        Ok(stats) => write_statfs(buffer_pointer, &stats, true),
        Err(error) => error,
    }
}

/// `sysinfo(struct sysinfo *)` (номер Linux i386 116).
pub fn sysinfo(pointer: u32) -> i32 {
    if pointer == 0 {
        return -errno::EFAULT;
    }
    let mut output = [0u8; 312];
    let total_bytes = crate::sysinfo::ram_kb().saturating_mul(1024);
    let used_bytes = crate::sysinfo::used_kb().saturating_mul(1024);
    let free_bytes = total_bytes.saturating_sub(used_bytes);
    put_u32(&mut output, 0, crate::timer::uptime_seconds().min(u32::MAX as u64) as u32);
    put_u32(&mut output, 16, total_bytes.min(u32::MAX as u64) as u32);
    put_u32(&mut output, 20, free_bytes.min(u32::MAX as u64) as u32);
    let procs = crate::process::active_count().min(u16::MAX as u32) as u16;
    output[40..42].copy_from_slice(&procs.to_le_bytes());
    put_u32(&mut output, 52, 1);
    if usercopy::copy_to_user(pointer, &output) {
        0
    } else {
        -errno::EFAULT
    }
}
