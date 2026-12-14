// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Bump-аллокатор для pfpak (mark/release поверх кучи ядра).

static mut BASE: u64 = 0;
static mut CAPACITY: usize = 0;
static mut OFFSET: usize = 0;

const CAPACITY_BYTES: usize = 8 * 1024 * 1024;

fn ensure() -> bool {
    if unsafe { BASE } != 0 {
        return true;
    }

    match crate::allocate(CAPACITY_BYTES as u64, 16) {
        Some(base) => {
            unsafe {
                BASE = base;
                CAPACITY = CAPACITY_BYTES;
                OFFSET = 0;
            }
            true
        }
        None => false,
    }
}

pub fn init() {}

pub fn base() -> u32 {
    unsafe { BASE as u32 }
}

pub fn next() -> u32 {
    unsafe { OFFSET as u32 }
}

pub fn mark() -> u32 {
    unsafe { OFFSET as u32 }
}

pub fn release(mark: u32) {
    let mark = mark as usize;
    if mark <= unsafe { CAPACITY } {
        unsafe {
            OFFSET = mark;
        }
    }
}

pub fn allocate(size: usize, align: usize) -> Option<&'static mut [u8]> {
    if !ensure() || size == 0 {
        return None;
    }

    let align = align.max(1);
    let mut offset = unsafe { OFFSET };
    let remainder = offset % align;

    if remainder != 0 {
        offset += align - remainder;
    }

    if offset + size > unsafe { CAPACITY } {
        return None;
    }

    unsafe {
        OFFSET = offset + size;

        Some(core::slice::from_raw_parts_mut(
            (BASE as usize + offset) as *mut u8,
            size,
        ))
    }
}
