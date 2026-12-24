// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Проверка временного повышения прав через хост-вызов ядра.

use crate::sys::syscall3;

const SYS_HOST: u32 = 0x505;
const OP_ELEVATED: usize = 0;

pub fn is_elevated() -> bool {
    unsafe { syscall3(SYS_HOST, OP_ELEVATED, 0, 0) > 0 }
}
