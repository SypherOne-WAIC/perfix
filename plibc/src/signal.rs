// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Сигналы POSIX (`signal.h`) поверх старого Linux i386 ABI.

#![cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]

use core::ffi::{c_int, c_uint};

use crate::errno::{fail, from_syscall, EINVAL};
use crate::syscall::{syscall1, syscall2, syscall3};

const SYS_ALARM: u32 = 27;
const SYS_PAUSE: u32 = 29;
const SYS_KILL: u32 = 37;
const SYS_SIGNAL: u32 = 48;
const SYS_SIGACTION: u32 = 67;
const SYS_SIGSUSPEND: u32 = 72;
const SYS_SIGPENDING: u32 = 73;
const SYS_SIGPROCMASK: u32 = 126;
const SYS_NANOSLEEP: u32 = 162;
const SYS_GETPID: u32 = 20;

const SA_RESTORER: u32 = 0x0400_0000;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SigAction {
    pub handler: usize,
    pub mask: u32,
    pub flags: u32,
    pub restorer: usize,
}

unsafe extern "C" {
    fn __plibc_sigreturn();
}

core::arch::global_asm!(
    ".global __plibc_sigreturn",
    "__plibc_sigreturn:",
    "mov eax, 119",
    "int 0x80",
    "ud2",
);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn signal(
    number: c_int,
    handler: usize,
) -> usize {
    let result = unsafe { syscall2(SYS_SIGNAL, number as usize, handler) };

    if result < 0 && result >= -4095 {
        let _ = fail((-result) as c_int);
        return usize::MAX;
    }

    result as usize
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kill(pid: c_int, signal: c_int) -> c_int {
    let result = unsafe {
        syscall2(SYS_KILL, pid as usize, signal as usize)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    result as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn raise(signal: c_int) -> c_int {
    let pid = unsafe { syscall1(SYS_GETPID, 0) };

    if pid < 0 {
        return fail((-pid) as c_int);
    }

    unsafe { kill(pid as c_int, signal) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigaction(
    number: c_int,
    act: *const SigAction,
    oldact: *mut SigAction,
) -> c_int {
    let mut local = SigAction {
        handler: 0,
        mask: 0,
        flags: 0,
        restorer: 0,
    };
    let mut act_pointer = 0usize;

    if !act.is_null() {
        local = unsafe { *act };

        if local.restorer == 0 {
            local.restorer = __plibc_sigreturn as *const () as usize;
            local.flags |= SA_RESTORER;
        }

        act_pointer = &local as *const SigAction as usize;
    }

    let result = unsafe {
        syscall3(
            SYS_SIGACTION,
            number as usize,
            act_pointer,
            oldact as usize,
        )
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigprocmask(
    how: c_int,
    set: *const u32,
    oldset: *mut u32,
) -> c_int {
    let result = unsafe {
        syscall3(
            SYS_SIGPROCMASK,
            how as usize,
            set as usize,
            oldset as usize,
        )
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigpending(set: *mut u32) -> c_int {
    let result = unsafe { syscall1(SYS_SIGPENDING, set as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigemptyset(set: *mut u32) -> c_int {
    if set.is_null() {
        return fail(EINVAL);
    }

    unsafe {
        set.write(0);
    }

    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigfillset(set: *mut u32) -> c_int {
    if set.is_null() {
        return fail(EINVAL);
    }

    unsafe {
        set.write(0x7fff_ffff);
    }

    0
}

fn signal_index(signal: c_int) -> Option<u32> {
    if (1..=31).contains(&signal) {
        Some(1u32 << (signal as u32 - 1))
    } else {
        None
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigaddset(set: *mut u32, signal: c_int) -> c_int {
    if set.is_null() {
        return fail(EINVAL);
    }

    let Some(bit) = signal_index(signal) else {
        return fail(EINVAL);
    };

    unsafe {
        set.write(set.read() | bit);
    }

    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigdelset(set: *mut u32, signal: c_int) -> c_int {
    if set.is_null() {
        return fail(EINVAL);
    }

    let Some(bit) = signal_index(signal) else {
        return fail(EINVAL);
    };

    unsafe {
        set.write(set.read() & !bit);
    }

    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigismember(set: *const u32, signal: c_int) -> c_int {
    if set.is_null() {
        return fail(EINVAL);
    }

    let Some(bit) = signal_index(signal) else {
        return fail(EINVAL);
    };

    if unsafe { set.read() } & bit != 0 {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigsuspend(set: *const u32) -> c_int {
    let mask = if set.is_null() {
        return fail(EINVAL);
    } else {
        unsafe { set.read() as usize }
    };

    let result = unsafe { syscall3(SYS_SIGSUSPEND, 0, 0, mask) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    result as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn alarm(seconds: c_uint) -> c_uint {
    let result = unsafe { syscall1(SYS_ALARM, seconds as usize) };

    if result < 0 {
        let _ = from_syscall(result);
        return 0;
    }

    result as c_uint
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pause() -> c_int {
    let result = unsafe { syscall1(SYS_PAUSE, 0) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    result as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nanosleep(
    request: *const core::ffi::c_void,
    remaining: *mut core::ffi::c_void,
) -> c_int {
    let result = unsafe {
        syscall3(
            SYS_NANOSLEEP,
            request as usize,
            remaining as usize,
            0,
        )
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}
