// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Совместимость с i386 `disk` для `tedit`.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FsKind {
    Exfat,
    Ext4,
    Other,
}

pub fn selected_kind() -> FsKind {
    FsKind::Ext4
}

pub fn selected_lba() -> u32 {
    crate::selected_disk_lba()
}

pub fn selected_sectors() -> u32 {
    crate::selected_disk_sectors()
}

pub fn selected_device() -> usize {
    0
}
