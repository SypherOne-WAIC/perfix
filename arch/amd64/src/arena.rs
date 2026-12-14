// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Арена для временных буферов.
//!
//! Обёртка над линейным аллокатором `memory`: поддерживает `mark` и
//! `release`, которых ждут pfpak и распаковщик.

static mut BASE: u64 = 0;
static mut NEXT: u64 = 0;

pub fn init(base: u64) {
    let base = (base + 15) & !15;

    unsafe {
        BASE = base;
        NEXT = base;
    }

    crate::memory::arena_reset(base);
}

pub fn base() -> u32 {
    unsafe { BASE as u32 }
}

pub fn next() -> u32 {
    unsafe { NEXT as u32 }
}

pub fn mark() -> u32 {
    unsafe { NEXT as u32 }
}

/// Освобождает всё, что выделено после `mark`.
pub fn release(mark: u32) {
    let mark = mark as u64;

    unsafe {
        if mark >= BASE && mark <= NEXT {
            NEXT = mark;
            crate::memory::arena_reset(mark);
        }
    }
}

pub fn allocate(size: usize, align: usize) -> Option<&'static mut [u8]> {
    if size == 0 {
        return Some(&mut []);
    }

    let address = crate::memory::arena_alloc(size, align.max(1))?;

    unsafe {
        NEXT = address + size as u64;
    }

    Some(unsafe {
        core::slice::from_raw_parts_mut(address as *mut u8, size)
    })
}
