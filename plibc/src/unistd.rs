//! Файловый ввод-вывод (`unistd.h`).

use core::ffi::{c_int, c_long, c_void};

use crate::errno::{fail, EBADF, EIO};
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
        syscall3(SYS_READ, fd as u32, buffer as u32, count as u32)
    };

    if result < 0 {
        fail(EBADF);
        return -1;
    }

    result as isize
}

/// Записывает до `count` байт в дескриптор.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn write(
    fd: c_int,
    buffer: *const c_void,
    count: usize,
) -> isize {
    let result = unsafe {
        syscall3(SYS_WRITE, fd as u32, buffer as u32, count as u32)
    };

    if result < 0 {
        fail(EIO);
        return -1;
    }

    result as isize
}

/// Закрывает дескриптор.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn close(fd: c_int) -> c_int {
    let result = unsafe { syscall3(SYS_CLOSE, fd as u32, 0, 0) };

    if result < 0 {
        return fail(EBADF);
    }

    0
}

/// Перемещает позицию чтения/записи.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lseek(
    fd: c_int,
    offset: c_long,
    whence: c_int,
) -> c_long {
    let result = unsafe {
        syscall3(SYS_LSEEK, fd as u32, offset as u32, whence as u32)
    };

    if result < 0 {
        return fail(EBADF) as c_long;
    }

    result as c_long
}

/// Заполняет секунды и микросекунды монотонного времени с загрузки.
///
/// Вызывается из C-части plibc: так `struct timeval` остаётся
/// определённой в `time.h`, а с ядром общается только эта функция.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __plibc_gettimeofday(
    seconds: *mut u32,
    micros: *mut u32,
) -> c_int {
    if seconds.is_null() || micros.is_null() {
        return fail(crate::errno::EINVAL);
    }

    let result = unsafe {
        syscall2(SYS_GETTIMEOFDAY, seconds as u32, micros as u32)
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
