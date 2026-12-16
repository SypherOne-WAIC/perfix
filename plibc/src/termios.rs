// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Терминальный интерфейс (`termios.h`, `sys/ioctl.h`) для i386.

#![cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]

use core::ffi::{c_int, c_uint, c_ulong};

use crate::errno::{fail, from_syscall, EINVAL, ENOTTY, EOPNOTSUPP, ERANGE};
use crate::syscall::syscall3;

const SYS_IOCTL: u32 = 54;

const TCGETS: c_ulong = 0x5401;
const TCSETS: c_ulong = 0x5402;
const TCSETSW: c_ulong = 0x5403;
const TCSETSF: c_ulong = 0x5404;
const TCFLSH: c_ulong = 0x540B;
const TIOCEXCL: c_ulong = 0x540C;
const TIOCNXCL: c_ulong = 0x540D;
const TIOCGPGRP: c_ulong = 0x540F;
const TIOCSPGRP: c_ulong = 0x5410;

pub const TCSANOW: c_int = 0;
pub const TCSADRAIN: c_int = 1;
pub const TCSAFLUSH: c_int = 2;

pub const TCIFLUSH: c_int = 0;
pub const TCOFLUSH: c_int = 1;
pub const TCIOFLUSH: c_int = 2;

const CBAUD: c_uint = 0o010017;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Termios {
    pub c_iflag: c_uint,
    pub c_oflag: c_uint,
    pub c_cflag: c_uint,
    pub c_lflag: c_uint,
    pub c_line: u8,
    pub c_cc: [u8; 19],
}

unsafe fn raw_ioctl(fd: c_int, request: c_ulong, argument: usize) -> isize {
    unsafe {
        syscall3(
            SYS_IOCTL,
            fd as isize as usize,
            request as usize,
            argument,
        )
    }
}

/// `ioctl(fd, request, ...)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ioctl(
    fd: c_int,
    request: c_ulong,
    mut args: ...
) -> c_int {
    let argument = if request == TIOCEXCL || request == TIOCNXCL {
        0
    } else {
        unsafe { args.next_arg::<usize>() }
    };
    let result = unsafe { raw_ioctl(fd, request, argument) };

    from_syscall(result) as c_int
}

/// `isatty(fd)` проверяет, отвечает ли дескриптор на `TCGETS`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn isatty(fd: c_int) -> c_int {
    let mut termios = Termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 19],
    };

    let result = unsafe {
        raw_ioctl(fd, TCGETS, &mut termios as *mut Termios as usize)
    };

    if result < 0 {
        0
    } else {
        1
    }
}

/// `tcgetattr(fd, termios_p)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tcgetattr(
    fd: c_int,
    termios_p: *mut Termios,
) -> c_int {
    if termios_p.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe { raw_ioctl(fd, TCGETS, termios_p as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

/// `tcsetattr(fd, optional_actions, termios_p)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tcsetattr(
    fd: c_int,
    optional_actions: c_int,
    termios_p: *const Termios,
) -> c_int {
    let request = match optional_actions {
        TCSANOW => TCSETS,
        TCSADRAIN => TCSETSW,
        TCSAFLUSH => TCSETSF,
        _ => return fail(EINVAL),
    };

    if termios_p.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe { raw_ioctl(fd, request, termios_p as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

/// `tcdrain(fd)`: вывод синхронный, достаточно проверить терминал.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tcdrain(fd: c_int) -> c_int {
    let mut termios = Termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 19],
    };

    let result = unsafe {
        raw_ioctl(fd, TCGETS, &mut termios as *mut Termios as usize)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

/// `tcflush(fd, queue_selector)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tcflush(fd: c_int, queue_selector: c_int) -> c_int {
    if !(TCIFLUSH..=TCIOFLUSH).contains(&queue_selector) {
        return fail(EINVAL);
    }

    let result = unsafe {
        raw_ioctl(fd, TCFLSH, queue_selector as isize as usize)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

/// `tcflow(fd, action)`: вывод синхронный, возобновление — no-op,
/// приостановка не поддерживается.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tcflow(fd: c_int, action: c_int) -> c_int {
    let _ = fd;

    match action {
        1 | 3 => 0,
        0 | 2 => fail(EOPNOTSUPP),
        _ => fail(EINVAL),
    }
}

/// `tcgetpgrp(fd)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tcgetpgrp(fd: c_int) -> c_int {
    let mut group: c_uint = 0;
    let result = unsafe {
        raw_ioctl(fd, TIOCGPGRP, &mut group as *mut c_uint as usize)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    group as c_int
}

/// `tcsetpgrp(fd, pgrp)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tcsetpgrp(fd: c_int, pgrp: c_int) -> c_int {
    let value = pgrp as c_uint;
    let result = unsafe {
        raw_ioctl(fd, TIOCSPGRP, &value as *const c_uint as usize)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

/// `cfgetospeed(termios_p)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cfgetospeed(termios_p: *const Termios) -> c_uint {
    if termios_p.is_null() {
        return 0;
    }

    unsafe { (*termios_p).c_cflag & CBAUD }
}

/// `cfgetispeed(termios_p)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cfgetispeed(termios_p: *const Termios) -> c_uint {
    unsafe { cfgetospeed(termios_p) }
}

/// `cfsetospeed(termios_p, speed)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cfsetospeed(
    termios_p: *mut Termios,
    speed: c_uint,
) -> c_int {
    if termios_p.is_null() || speed & !CBAUD != 0 {
        return fail(EINVAL);
    }

    unsafe {
        (*termios_p).c_cflag = ((*termios_p).c_cflag & !CBAUD) | (speed & CBAUD);
    }

    0
}

/// `cfsetispeed(termios_p, speed)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cfsetispeed(
    termios_p: *mut Termios,
    speed: c_uint,
) -> c_int {
    unsafe { cfsetospeed(termios_p, speed) }
}

/// `ttyname(fd)` возвращает имя управляющего терминала.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ttyname(fd: c_int) -> *mut core::ffi::c_char {
    static mut TTY_NAME: [u8; 9] = *b"/dev/tty\0";

    if unsafe { isatty(fd) } == 0 {
        let _ = fail(ENOTTY);
        return core::ptr::null_mut();
    }

    core::ptr::addr_of_mut!(TTY_NAME) as *mut core::ffi::c_char
}

/// `ttyname_r(fd, buf, len)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ttyname_r(
    fd: c_int,
    buffer: *mut core::ffi::c_char,
    length: usize,
) -> c_int {
    if buffer.is_null() {
        return EINVAL;
    }

    if unsafe { isatty(fd) } == 0 {
        return ENOTTY;
    }

    if length < 9 {
        return ERANGE;
    }

    let name = b"/dev/tty\0";
    unsafe {
        core::ptr::copy_nonoverlapping(
            name.as_ptr(),
            buffer as *mut u8,
            name.len(),
        );
    }

    0
}
