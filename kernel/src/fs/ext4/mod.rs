// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

pub mod fs;
pub mod ata;
pub mod mkfs;

pub use fs::{
    AccessMode,
    BlockDevice,
    Ext4,
    Ext4Error,
    InodeInfo,
    Superblock,
};

pub use mkfs::{format as format_ext4, FormatInfo};

pub use ata::AtaDevice;
/// Возвращает (всего байт, свободно байт) для выбранного ext4-раздела.
pub fn space_info() -> Result<(u64, u64), Ext4Error> {
    let device = AtaDevice::selected();
    let filesystem = Ext4::mount(
        &device,
        crate::disk::selected_lba(),
        crate::disk::selected_sectors(),
    )?;
    let block_size = filesystem.block_size() as u64;

    Ok((
        filesystem.blocks_count() * block_size,
        filesystem.superblock.free_blocks_count * block_size,
    ))
}
