// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Таймер для TLS/HTTP: дедлайны в тиках CNTPCT.

pub fn now() -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) value);
    }
    value
}

pub fn frequency() -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) value);
    }
    value.max(1)
}

pub fn deadline(seconds: u32) -> u64 {
    now().wrapping_add(frequency() * seconds as u64)
}

pub fn expired(deadline: u64) -> bool {
    now().wrapping_sub(deadline) < u64::MAX / 2 && now() >= deadline
}

pub fn ticks() -> u64 {
    now()
}
