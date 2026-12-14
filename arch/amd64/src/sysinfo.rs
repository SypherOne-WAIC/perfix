// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Сведения о памяти для `fetch`.

pub fn ram_kb() -> u64 {
    crate::memory::installed_bytes() / 1024
}

pub fn used_kb() -> u64 {
    let image = crate::arena::base() as u64;
    (image + 1023) / 1024
}
