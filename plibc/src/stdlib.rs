// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Базовые функции `stdlib.h`.
//!
//! `malloc`/`calloc`/`realloc`/`free` живут в модуле [`crate::alloc`], а
//! здесь собраны завершение программы и простые преобразования.

use core::ffi::{c_char, c_int};

use crate::syscall::{syscall1, SYS_EXIT};

/// Немедленно завершает программу.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exit(code: c_int) -> ! {
    unsafe {
        syscall1(SYS_EXIT, code as usize);
    }

    loop {
        core::hint::spin_loop();
    }
}

/// `_exit` — синоним `exit` без обработчиков завершения.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _exit(code: c_int) -> ! {
    unsafe { exit(code) }
}

/// Аварийное завершение программы.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn abort() -> ! {
    unsafe { exit(134) }
}

/// Преобразует строку в целое число.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atoi(string: *const c_char) -> c_int {
    if string.is_null() {
        return 0;
    }

    let mut index = 0usize;

    unsafe {
        while matches!(string.add(index).read() as u8, b' ' | b'\t' | b'\n' | b'\r') {
            index += 1;
        }
    }

    let mut negative = false;

    unsafe {
        match string.add(index).read() as u8 {
            b'-' => {
                negative = true;
                index += 1;
            }
            b'+' => index += 1,
            _ => {}
        }
    }

    let mut value: i64 = 0;

    loop {
        let byte = unsafe { string.add(index).read() as u8 };

        if !byte.is_ascii_digit() {
            break;
        }

        value = value * 10 + (byte - b'0') as i64;
        index += 1;
    }

    if negative {
        value = -value;
    }

    value as c_int
}

/// Модуль целого числа.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn abs(value: c_int) -> c_int {
    if value < 0 { -value } else { value }
}
