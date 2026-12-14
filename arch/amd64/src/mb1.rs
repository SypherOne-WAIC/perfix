// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Мост Multiboot 2 → Multiboot 1 для установщика.
//!
//! `kernel/src/installer.rs` писался под Multiboot 1: он читает список
//! модулей по фиксированным смещениям. Здесь из тегов Multiboot 2
//! собирается синтетическая структура MB1, чтобы установщик работал без
//! изменений.

use crate::installer;

/// Смещение `mods_count` в Multiboot 1 information structure.
const MODS_COUNT_OFFSET: usize = 20;
const MODS_ADDR_OFFSET: usize = 24;
const FLAG_MODULES: u32 = 1 << 3;

static mut INFO: [u32; 8] = [0; 8];
static mut MODULES: [[u32; 4]; 8] = [[0; 4]; 8];

fn read_u32(base: *const u8, offset: usize) -> u32 {
    unsafe { (base.add(offset) as *const u32).read_unaligned() }
}

/// Разбирает модули Multiboot 2 и передаёт их установщику.
pub fn init(multiboot_info: u64) {
    if multiboot_info == 0 {
        return;
    }

    let base = multiboot_info as *const u8;
    let total_size = read_u32(base, 0) as usize;

    if total_size < 16 {
        return;
    }

    let mut offset = 8usize;
    let mut count = 0usize;

    while offset + 8 <= total_size && count < 8 {
        let kind = read_u32(base, offset);
        let size = read_u32(base, offset + 4) as usize;

        if size < 8 || offset + size > total_size {
            break;
        }

        if kind == 3 && size >= 16 {
            let tag = unsafe { base.add(offset) };
            let start = read_u32(tag, 8);
            let end = read_u32(tag, 12);

            unsafe {
                MODULES[count] = [start, end, 0, 0];
            }

            count += 1;
        }

        offset = (offset + size + 7) & !7;
    }

    if count == 0 {
        return;
    }

    unsafe {
        INFO[MODS_COUNT_OFFSET / 4] = count as u32;
        INFO[MODS_ADDR_OFFSET / 4] = core::ptr::addr_of!(MODULES) as u32;
        INFO[0] = FLAG_MODULES;
    }

    installer::init(core::ptr::addr_of!(INFO) as u32);
}
