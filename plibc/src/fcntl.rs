// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! `open` и флаги `fcntl.h`.

use core::ffi::{c_char, c_int};

use crate::errno::{fail, from_syscall, ENOSYS};
use crate::syscall::open_call;

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
use crate::syscall::{syscall3, syscall5};

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_OPENAT: u32 = 295;

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FCNTL: u32 = 55;

pub const O_RDONLY: c_int = 0o0;
pub const O_WRONLY: c_int = 0o1;
pub const O_RDWR: c_int = 0o2;
pub const O_CREAT: c_int = 0o100;
pub const O_EXCL: c_int = 0o200;
pub const O_NOCTTY: c_int = 0o400;
pub const O_TRUNC: c_int = 0o1000;
pub const O_APPEND: c_int = 0o2000;
pub const O_NONBLOCK: c_int = 0o4000;
pub const O_DSYNC: c_int = 0o10000;
pub const O_SYNC: c_int = 0o4010000;
pub const O_CLOEXEC: c_int = 0o2000000;

pub const F_DUPFD: c_int = 0;
pub const F_GETFD: c_int = 1;
pub const F_SETFD: c_int = 2;
pub const F_GETFL: c_int = 3;
pub const F_SETFL: c_int = 4;
pub const F_DUPFD_CLOEXEC: c_int = 1030;

pub const FD_CLOEXEC: c_int = 1;

/// Открывает файл по пути.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn open(
    path: *const c_char,
    flags: c_int,
    mut args: ...
) -> c_int {
    let mode = if flags & O_CREAT != 0 {
        unsafe { args.next_arg::<c_int>() }
    } else {
        0
    };

    let result = unsafe {
        open_call(path as usize, flags as usize, mode as usize)
    };

    from_syscall(result) as c_int
}

/// Создаёт или усекает файл (`open` с `O_CREAT|O_WRONLY|O_TRUNC`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creat(path: *const c_char, mode: c_int) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result = unsafe {
            syscall3(8, path as usize, mode as usize, 0)
        };
        from_syscall(result) as c_int
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (path, mode);
        fail(ENOSYS)
    }
}

/// Открывает файл относительно каталога `dirfd`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn openat(
    dirfd: c_int,
    path: *const c_char,
    flags: c_int,
    mut args: ...
) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let mode = if flags & O_CREAT != 0 {
            unsafe { args.next_arg::<c_int>() }
        } else {
            0
        };

        let result = unsafe {
            syscall5(
                SYS_OPENAT,
                dirfd as isize as usize,
                path as usize,
                flags as usize,
                mode as usize,
                0,
            )
        };

        from_syscall(result) as c_int
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (&mut args, dirfd, path, flags);
        fail(ENOSYS)
    }
}

/// Управляет дескриптором: `F_GETFD`/`F_SETFD`, `F_GETFL`/`F_SETFL`,
/// `F_DUPFD`/`F_DUPFD_CLOEXEC`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcntl(
    fd: c_int,
    command: c_int,
    mut args: ...
) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let argument = match command {
            F_DUPFD | F_DUPFD_CLOEXEC | F_SETFD | F_SETFL => {
                unsafe { args.next_arg::<c_int>() }
            }
            _ => 0,
        };
        let result = unsafe {
            syscall3(
                SYS_FCNTL,
                fd as usize,
                command as usize,
                argument as usize,
            )
        };
        from_syscall(result) as c_int
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (&mut args, fd, command);
        fail(ENOSYS)
    }
}
