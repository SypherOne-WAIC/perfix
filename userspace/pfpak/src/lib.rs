// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Пользовательский пакетный менеджер pfpak (ring 3).

#![no_std]

mod arena;
mod auth;
mod http;
mod inflate;
mod manifest;
mod paths;
mod repo;
mod store;
mod tar;
mod sys;
mod pfpak;

use core::ffi::{c_char, c_int};

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    unsafe { sys::exit(134) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn main(argc: c_int, argv: *const *const c_char) -> c_int {
    if argc <= 0 || argv.is_null() {
        pfpak::run(&[], 0);
        return 0;
    }

    let mut command = [0u8; 1024];
    let mut length = 0usize;

    let mut index = 1;
    while index < argc {
        let pointer = unsafe { *argv.offset(index as isize) };
        if pointer.is_null() {
            break;
        }

        if index > 1 && length < command.len() {
            command[length] = b' ';
            length += 1;
        }

        let mut cursor = pointer as *const u8;
        loop {
            let byte = unsafe { *cursor };
            if byte == 0 {
                break;
            }
            if length < command.len() {
                command[length] = byte;
                length += 1;
            }
            cursor = unsafe { cursor.add(1) };
        }

        index += 1;
    }

    pfpak::run(&command[..length], 0);
    0
}
