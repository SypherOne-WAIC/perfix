// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Совместимость с i386 `block` для pfpak.

pub const MAX_DEVICES: usize = 4;

pub fn count() -> usize {
    if crate::virtio_blk_init() { 1 } else { 0 }
}
