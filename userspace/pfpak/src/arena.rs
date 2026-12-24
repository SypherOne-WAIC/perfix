// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Линейный распределитель памяти pfpak в статическом BSS.

const ARENA_SIZE: usize = 8 * 1024 * 1024;

static mut STORAGE: [u8; ARENA_SIZE] = [0; ARENA_SIZE];
static mut OFFSET: u32 = 0;

pub fn mark() -> u32 {
    unsafe { OFFSET }
}

pub fn release(mark: u32) {
    unsafe {
        if mark <= OFFSET {
            OFFSET = mark;
        }
    }
}

pub fn allocate(bytes: usize, alignment: usize) -> Option<&'static mut [u8]> {
    unsafe {
        let alignment = alignment.max(1);
        let offset = OFFSET as usize;
        let start = (offset + alignment - 1) & !(alignment - 1);
        let end = start.checked_add(bytes)?;
        if end > ARENA_SIZE {
            return None;
        }
        OFFSET = end as u32;
        let base = core::ptr::addr_of_mut!(STORAGE) as *mut u8;
        Some(core::slice::from_raw_parts_mut(base.add(start), bytes))
    }
}
