// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Ожидание дочерних процессов (`sys/wait.h`).

#![cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]

use core::ffi::{c_int, c_void};

use crate::errno::from_syscall;
use crate::syscall::syscall5;

const SYS_WAIT4: u32 = 114;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wait4(
    pid: c_int,
    status: *mut c_int,
    options: c_int,
    rusage: *mut c_void,
) -> c_int {
    let result = unsafe {
        syscall5(
            SYS_WAIT4,
            pid as isize as usize,
            status as usize,
            options as isize as usize,
            rusage as usize,
            0,
        )
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    result as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn waitpid(
    pid: c_int,
    status: *mut c_int,
    options: c_int,
) -> c_int {
    unsafe { wait4(pid, status, options, core::ptr::null_mut()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wait(status: *mut c_int) -> c_int {
    unsafe { wait4(-1, status, 0, core::ptr::null_mut()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wait3(
    status: *mut c_int,
    options: c_int,
    rusage: *mut c_void,
) -> c_int {
    unsafe { wait4(-1, status, options, rusage) }
}
