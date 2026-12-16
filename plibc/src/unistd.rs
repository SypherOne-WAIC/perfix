// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Файловый ввод-вывод (`unistd.h`).

use core::ffi::{c_int, c_long, c_void};

use crate::errno::{fail, from_syscall, EIO, ENOSYS};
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
