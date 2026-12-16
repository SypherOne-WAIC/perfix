// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Учёт процессорного времени (`sys/times.h`, `sys/resource.h`).

use core::ffi::{c_int, c_long, c_void};

use crate::errno::{fail, from_syscall, ENOSYS};
use crate::syscall::syscall3;

/// `struct tms` для i386 (`clock_t` — 32-битный `long`).
#[repr(C)]
pub struct Tms {
    pub tms_utime: c_long,
    pub tms_stime: c_long,
    pub tms_cutime: c_long,
    pub tms_cstime: c_long,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn times(buffer: *mut Tms) -> c_long {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result = unsafe { syscall3(43, buffer as usize, 0, 0) };
        from_syscall(result) as c_long
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = buffer;
        fail(ENOSYS) as c_long
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn getrusage(who: c_int, usage: *mut c_void) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result = unsafe {
            syscall3(77, who as isize as usize, usage as usize, 0)
        };
        from_syscall(result) as c_int
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (who, usage);
        fail(ENOSYS)
    }
}
