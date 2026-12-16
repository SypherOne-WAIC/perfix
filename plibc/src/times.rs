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

/// `time(time_t *)`: секунды Unix по системным часам (вызов 13).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn time(result: *mut c_long) -> c_long {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let value = unsafe { syscall3(13, result as usize, 0, 0) };
        if value < 0 && value >= -4095 {
            return from_syscall(value) as c_long;
        }
        value as c_long
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = result;
        fail(ENOSYS) as c_long
    }
}

/// `clock()`: процессорное время самой программы в `CLOCKS_PER_SEC`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clock() -> c_long {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let mut buffer = Tms {
            tms_utime: 0,
            tms_stime: 0,
            tms_cutime: 0,
            tms_cstime: 0,
        };
        let value = unsafe {
            syscall3(43, &mut buffer as *mut Tms as usize, 0, 0)
        };
        if value < 0 && value >= -4095 {
            return from_syscall(value) as c_long;
        }
        // CLK_TCK = 100, CLOCKS_PER_SEC = 1_000_000.
        let ticks = (buffer.tms_utime as i64)
            .saturating_add(buffer.tms_stime as i64);
        ticks.saturating_mul(10_000) as c_long
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        fail(ENOSYS) as c_long
    }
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
