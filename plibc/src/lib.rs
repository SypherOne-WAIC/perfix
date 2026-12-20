// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! plibc — стандартная C-библиотека Perfix.
//!
//! Крейт собирается в статическую библиотеку и предоставляет C-программам
//! привычный интерфейс: строки и память, `printf`, `malloc` и файловый
//! ввод-вывод. Общение с ядром идёт через `int 0x80` с номерами вызовов
//! Linux i386.

#![no_std]
#![allow(clippy::missing_safety_doc)]

use core::ffi::{c_char, c_int};

pub mod accounts;
pub mod alloc;
pub mod audio;
pub mod dirent;
pub mod errno;
pub mod fcntl;
pub mod fs;
pub mod kernel;
pub mod pdesk;
pub mod process;
pub mod signal;
pub mod stdio;
pub mod stdlib;
pub mod string;
pub mod syscall;
pub mod termios;
pub mod times;
pub mod unistd;
pub mod wait;

// Точка входа статической C-программы. Ядро передаёт управление на
// `_start`, а начальный стек содержит `argc`, `argv` и вспомогательный
// вектор. Для `main` достаточно первых двух значений.

#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(
    ".global _start",
    "_start:",
    "xor ebp, ebp",
    "mov rdi, rsp",
    "and rsp, -16",
    "call __plibc_start",
    "hlt",
);

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(
    ".global _start",
    "_start:",
    "mov x0, sp",
    "bl __plibc_start",
    "brk #0",
);

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
core::arch::global_asm!(
    ".global _start",
    "_start:",
    "xor ebp, ebp",
    "mov eax, esp",
    "and esp, -16",
    "sub esp, 8",
    "push eax",
    "call __plibc_start",
    "hlt",
);

unsafe extern "C" {
    fn main(argc: c_int, argv: *const *const c_char) -> c_int;
    static mut environ: *mut *mut c_char;
}

/// Готовит аргументы и вызывает `main`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __plibc_start(stack: usize) -> ! {
    #[cfg(target_arch = "aarch64")]
    let argc: c_int = unsafe { (stack as *const i64).read() as c_int };
    #[cfg(not(target_arch = "aarch64"))]
    let argc = unsafe { (stack as *const c_int).read() };

    let argv = unsafe { (stack as *const *const c_char).add(1) };

    // argv[argc] == NULL, сразу за ним начинается envp.
    unsafe { environ = argv.add(argc as usize + 1) as *mut *mut c_char };

    let code = unsafe { main(argc, argv) };

    unsafe { stdlib::exit(code) }
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    // У программы нет обработчика паники: сообщаем об ошибке и выходим.
    stdio::write_stderr(b"plibc: panic\n");
    unsafe { stdlib::abort() }
}
