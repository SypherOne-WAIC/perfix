// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Доступ ring-3 программ к встроенным командам консольной оболочки.
//!
//! Команда выполняется в виртуальной консоли ядра; её текстовый вывод
//! копируется в буфер вызывающей программы. Это позволяет `/bin/sh`
//! запускать `elev`, `ping`, `man` и другие команды ядра как обычные
//! команды с перенаправлениями и конвейерами.

use core::ffi::{c_char, c_int};

/// Выполняет встроенную команду оболочки Perfix (syscall 0x504).
///
/// `password` может быть NULL; для `elev` без пароля или с неверным
/// паролем возвращается `-EACCES`. Возвращает длину вывода или
/// отрицательный errno; код возврата команды записывается в `*status`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perfix_kernel_command(
    command: *const c_char,
    password: *const c_char,
    output: *mut c_char,
    capacity: c_int,
    status: *mut c_int,
) -> c_int {
    let capacity = if capacity > 0 { capacity as usize } else { 0 };
    let result = unsafe {
        crate::syscall::syscall5(
            0x504,
            command as usize,
            password as usize,
            output as usize,
            capacity,
            status as usize,
        )
    };

    result as c_int
}
