// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Коды ошибок и глобальная переменная `errno`.

use core::ffi::c_int;

pub const EPERM: c_int = 1;
pub const ENOENT: c_int = 2;
pub const ESRCH: c_int = 3;
pub const EINTR: c_int = 4;
pub const EIO: c_int = 5;
pub const ENXIO: c_int = 6;
pub const ENOTTY: c_int = 25;
pub const EOPNOTSUPP: c_int = 95;
pub const EBADF: c_int = 9;
pub const ECHILD: c_int = 10;
pub const EAGAIN: c_int = 11;
pub const ENOMEM: c_int = 12;
pub const EACCES: c_int = 13;
pub const EFAULT: c_int = 14;
pub const ENOTDIR: c_int = 20;
pub const EINVAL: c_int = 22;
pub const EMFILE: c_int = 24;
pub const ENOSPC: c_int = 28;
pub const EPIPE: c_int = 32;
pub const ENOSYS: c_int = 38;
pub const ERANGE: c_int = 34;
pub const ENAMETOOLONG: c_int = 36;
pub const ELOOP: c_int = 40;
pub const EOVERFLOW: c_int = 75;
pub const E2BIG: c_int = 7;
pub const ENOEXEC: c_int = 8;

/// Глобальная переменная `errno` (в C объявляется как `extern int errno;`).
#[unsafe(no_mangle)]
pub static mut errno: c_int = 0;

/// Устанавливает `errno` и возвращает `-1`.
pub fn fail(code: c_int) -> c_int {
    unsafe {
        errno = code;
    }

    -1
}

/// Преобразует результат системного вызова `-errno` в соглашение libc:
/// сохраняет код в `errno` и возвращает `-1`.
pub fn from_syscall(result: isize) -> isize {
    if result < 0 && result >= -4095 {
        unsafe {
            errno = (-result) as c_int;
        }

        -1
    } else {
        result
    }
}
