// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! `open` и флаги `fcntl.h`.

use core::ffi::{c_char, c_int};

use crate::errno::{fail, from_syscall, ENOSYS};
use crate::syscall::open_call;

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
use crate::syscall::syscall5;

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_OPENAT: u32 = 295;

pub const O_RDONLY: c_int = 0o0;
pub const O_WRONLY: c_int = 0o1;
pub const O_RDWR: c_int = 0o2;
pub const O_CREAT: c_int = 0o100;
pub const O_EXCL: c_int = 0o200;
pub const O_TRUNC: c_int = 0o1000;
pub const O_APPEND: c_int = 0o2000;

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
