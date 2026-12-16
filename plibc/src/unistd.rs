// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Файловый ввод-вывод (`unistd.h`).

use core::ffi::{c_char, c_int, c_long, c_void};

use crate::errno::{fail, from_syscall, EINVAL, EIO, ENOSYS};
use crate::syscall::{
    syscall2, syscall3, SYS_CLOSE, SYS_GETTIMEOFDAY, SYS_LSEEK, SYS_READ,
    SYS_WRITE,
};

pub const SEEK_SET: c_int = 0;
pub const SEEK_CUR: c_int = 1;
pub const SEEK_END: c_int = 2;

/// Читает до `count` байт из дескриптора.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn read(
    fd: c_int,
    buffer: *mut c_void,
    count: usize,
) -> isize {
    let result = unsafe {
        syscall3(SYS_READ, fd as usize, buffer as usize, count as usize)
    };

    from_syscall(result)
}

/// Записывает до `count` байт в дескриптор.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn write(
    fd: c_int,
    buffer: *const c_void,
    count: usize,
) -> isize {
    let result = unsafe {
        syscall3(SYS_WRITE, fd as usize, buffer as usize, count as usize)
    };

    from_syscall(result)
}

/// Закрывает дескриптор.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn close(fd: c_int) -> c_int {
    let result = unsafe { syscall3(SYS_CLOSE, fd as usize, 0, 0) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

/// Создаёт пару связанных дескрипторов канала.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pipe(fds: *mut c_int) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result = unsafe { syscall3(42, fds as usize, 0, 0) };
        from_syscall(result) as c_int
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = fds;
        fail(ENOSYS)
    }
}

/// Сбрасывает данные и метаданные открытого файла на диск.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsync(fd: c_int) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result = unsafe { syscall3(118, fd as usize, 0, 0) };
        from_syscall(result) as c_int
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = fd;
        fail(ENOSYS)
    }
}

/// Сбрасывает данные открытого файла на диск.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fdatasync(fd: c_int) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result = unsafe { syscall3(148, fd as usize, 0, 0) };
        from_syscall(result) as c_int
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = fd;
        fail(ENOSYS)
    }
}

/// Сбрасывает все изменённые файлы на диск.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sync() {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let _ = unsafe { syscall3(36, 0, 0, 0) };
    }
}

/// Дублирует дескриптор в минимальный свободный номер.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dup(fd: c_int) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result = unsafe { syscall3(41, fd as usize, 0, 0) };
        from_syscall(result) as c_int
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = fd;
        fail(ENOSYS)
    }
}

/// Дублирует `oldfd` в указанный номер `newfd`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dup2(oldfd: c_int, newfd: c_int) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result = unsafe { syscall3(63, oldfd as usize, newfd as usize, 0) };
        from_syscall(result) as c_int
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (oldfd, newfd);
        fail(ENOSYS)
    }
}

/// Перемещает позицию чтения/записи.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lseek(
    fd: c_int,
    offset: c_long,
    whence: c_int,
) -> c_long {
    let result = unsafe {
        syscall3(SYS_LSEEK, fd as usize, offset as usize, whence as usize)
    };

    if result < 0 {
        return from_syscall(result) as c_long;
    }

    result as c_long
}

/// Заполняет секунды и микросекунды монотонного времени с загрузки.
///
/// Вызывается из C-части plibc: так `struct timeval` остаётся
/// определённой в `time.h`, а с ядром общается только эта функция.
#[cfg(target_arch = "aarch64")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __plibc_gettimeofday(
    seconds: *mut u64,
    micros: *mut u64,
) -> c_int {
    if seconds.is_null() || micros.is_null() {
        return fail(crate::errno::EINVAL);
    }

    let mut sec = 0u64;
    let mut usec = 0u64;
    let result = unsafe {
        syscall2(SYS_GETTIMEOFDAY, &mut sec as *mut u64 as usize, &mut usec as *mut u64 as usize)
    };

    if result < 0 {
        return fail(EIO);
    }

    unsafe {
        seconds.write(sec);
        micros.write(usec);
    }

    0
}

#[cfg(not(target_arch = "aarch64"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __plibc_gettimeofday(
    seconds: *mut u32,
    micros: *mut u32,
) -> c_int {
    if seconds.is_null() || micros.is_null() {
        return fail(crate::errno::EINVAL);
    }

    let result = unsafe {
        syscall2(SYS_GETTIMEOFDAY, seconds as usize, micros as usize)
    };

    if result < 0 {
        return fail(EIO);
    }

    0
}

/// `sbrk` в стиле POSIX: сдвигает границу кучи на `increment` байт.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sbrk(increment: c_long) -> *mut c_void {
    let current = unsafe { crate::syscall::brk(0) };

    if current == usize::MAX {
        return usize::MAX as *mut c_void;
    }

    let target = if increment >= 0 {
        current + increment as usize
    } else {
        current.saturating_sub((-increment) as usize)
    };

    let result = unsafe { crate::syscall::brk(target) };

    if result != target {
        return usize::MAX as *mut c_void;
    }

    current as *mut c_void
}

// ---------------------------------------------------------------------------
// sysconf, pathconf, fpathconf, confstr, ctermid
// ---------------------------------------------------------------------------

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_ARG_MAX: c_int = 0;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_CHILD_MAX: c_int = 1;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_CLK_TCK: c_int = 2;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_NGROUPS_MAX: c_int = 3;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_OPEN_MAX: c_int = 4;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_STREAM_MAX: c_int = 5;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_TZNAME_MAX: c_int = 6;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_JOB_CONTROL: c_int = 7;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_SAVED_IDS: c_int = 8;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_SYNCHRONIZED_IO: c_int = 14;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_FSYNC: c_int = 15;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_VERSION: c_int = 29;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_PAGESIZE: c_int = 30;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SC_LINE_MAX: c_int = 43;

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_LINK_MAX: c_int = 0;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_MAX_CANON: c_int = 1;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_MAX_INPUT: c_int = 2;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_NAME_MAX: c_int = 3;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_PATH_MAX: c_int = 4;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_PIPE_BUF: c_int = 5;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_CHOWN_RESTRICTED: c_int = 6;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_NO_TRUNC: c_int = 7;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_VDISABLE: c_int = 8;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_SYNC_IO: c_int = 9;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_ASYNC_IO: c_int = 10;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_PRIO_IO: c_int = 11;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_FILESIZEBITS: c_int = 13;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_SYMLINK_MAX: c_int = 19;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const PC_2_SYMLINKS: c_int = 20;

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const CS_PATH: c_int = 0;

/// Известные, но необязательные имена `sysconf` с неопределённым значением.
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
fn sysconf_indeterminate(name: c_int) -> bool {
    matches!(
        name,
        9..=13 | 16..=28 | 31..=35
    )
}

/// Возвращает параметры реализации по имени `_SC_*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sysconf(name: c_int) -> c_long {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        match name {
            SC_ARG_MAX => 4096,
            SC_CHILD_MAX => 15,
            SC_CLK_TCK => 100,
            SC_NGROUPS_MAX => 32,
            SC_OPEN_MAX => 16,
            SC_STREAM_MAX => 16,
            SC_TZNAME_MAX => 6,
            SC_JOB_CONTROL => 1,
            SC_SAVED_IDS => 1,
            SC_SYNCHRONIZED_IO => 1,
            SC_FSYNC => 1,
            SC_VERSION => 198808,
            SC_PAGESIZE => 4096,
            SC_LINE_MAX => 1024,
            _ if sysconf_indeterminate(name) => -1,
            _ => {
                unsafe {
                    crate::errno::errno = EINVAL;
                }
                -1
            }
        }
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = name;
        fail(ENOSYS) as c_long
    }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
fn pathconf_value(name: c_int) -> Result<c_long, c_int> {
    match name {
        PC_LINK_MAX => Ok(65000),
        PC_MAX_CANON => Ok(1024),
        PC_MAX_INPUT => Ok(1024),
        PC_NAME_MAX => Ok(255),
        PC_PATH_MAX => Ok(512),
        PC_PIPE_BUF => Ok(1024),
        PC_CHOWN_RESTRICTED => Ok(1),
        PC_NO_TRUNC => Ok(1),
        PC_VDISABLE => Ok(0),
        PC_SYNC_IO => Ok(1),
        PC_ASYNC_IO => Ok(-1),
        PC_PRIO_IO => Ok(-1),
        PC_FILESIZEBITS => Ok(32),
        PC_SYMLINK_MAX => Ok(40),
        PC_2_SYMLINKS => Ok(1),
        _ => Err(EINVAL),
    }
}

/// Возвращает ограничение для файла по пути.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pathconf(path: *const c_char, name: c_int) -> c_long {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        if path.is_null() {
            return fail(EINVAL) as c_long;
        }

        if unsafe { crate::fs::access(path, 0) } != 0 {
            return -1;
        }

        match pathconf_value(name) {
            Ok(value) => value,
            Err(code) => {
                unsafe {
                    crate::errno::errno = code;
                }
                -1
            }
        }
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (path, name);
        fail(ENOSYS) as c_long
    }
}

/// Возвращает ограничение для открытого дескриптора.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fpathconf(fd: c_int, name: c_int) -> c_long {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        // Проверяем дескриптор через fcntl(F_GETFD): неверный fd даёт EBADF.
        let valid = unsafe { syscall3(55, fd as usize, 1, 0) };
        if valid < 0 {
            from_syscall(valid);
            return -1;
        }

        match pathconf_value(name) {
            Ok(value) => value,
            Err(code) => {
                unsafe {
                    crate::errno::errno = code;
                }
                -1
            }
        }
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (fd, name);
        fail(ENOSYS) as c_long
    }
}

/// Копирует строку параметра конфигурации `_CS_*` и возвращает её длину
/// вместе с завершающим NUL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn confstr(
    name: c_int,
    buffer: *mut c_char,
    length: usize,
) -> usize {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        if name != CS_PATH {
            unsafe {
                crate::errno::errno = EINVAL;
            }
            return 0;
        }

        const VALUE: &[u8] = b"/bin:/usr/bin\0";

        if !buffer.is_null() && length >= VALUE.len() {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    VALUE.as_ptr(),
                    buffer as *mut u8,
                    VALUE.len(),
                );
            }
        } else if !buffer.is_null() && length > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    VALUE.as_ptr(),
                    buffer as *mut u8,
                    length - 1,
                );
                *buffer.add(length - 1) = 0;
            }
        }

        VALUE.len()
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (name, buffer, length);
        fail(ENOSYS);
        0
    }
}

/// Возвращает имя управляющего терминала (`/dev/tty`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ctermid(buffer: *mut c_char) -> *mut c_char {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        const NAME: &[u8] = b"/dev/tty\0";
        static mut DEFAULT: [c_char; 9] = [0; 9];

        if buffer.is_null() {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    NAME.as_ptr(),
                    core::ptr::addr_of_mut!(DEFAULT) as *mut u8,
                    NAME.len(),
                );
                return core::ptr::addr_of_mut!(DEFAULT) as *mut c_char;
            }
        }

        unsafe {
            core::ptr::copy_nonoverlapping(
                NAME.as_ptr(),
                buffer as *mut u8,
                NAME.len(),
            );
        }
        buffer
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = buffer;
        fail(ENOSYS);
        core::ptr::null_mut()
    }
}
