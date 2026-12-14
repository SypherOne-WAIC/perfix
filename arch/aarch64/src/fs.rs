// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Файловый фасад для `tedit`: ext4-операции над выбранным разделом.

use crate::disk::FsKind;

pub const FS_PATH_MAX: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TransferError {
    NotFound,
    IsDirectory,
    NotFile,
    TooLarge,
    NoSpace,
    ReadOnly,
    Unsupported,
    ReadFailed,
    WriteFailed,
    Io,
    NotExfat,
}

impl TransferError {
    pub fn message(self) -> &'static [u8] {
        match self {
            TransferError::NotFound => b"path not found",
            TransferError::IsDirectory => b"is a directory",
            TransferError::NotFile => b"not a regular file",
            TransferError::TooLarge => b"file is too large",
            TransferError::NoSpace => b"no free space",
            TransferError::ReadOnly => b"filesystem is read-only",
            TransferError::Unsupported => b"operation not supported",
            TransferError::ReadFailed => b"read failed",
            TransferError::WriteFailed => b"write failed",
            TransferError::Io => b"I/O error",
            TransferError::NotExfat => b"not an exFAT volume",
        }
    }
}

#[derive(Clone, Copy)]
pub struct FileLocation {
    pub kind: FsKind,
    pub device: usize,
    pub start_lba: u32,
    pub sectors: u32,
    path: [u8; FS_PATH_MAX],
    path_len: usize,
}

impl FileLocation {
    pub fn new(
        kind: FsKind,
        device: usize,
        start_lba: u32,
        sectors: u32,
        path: &[u8],
    ) -> Option<Self> {
        if path.is_empty() || path.len() > FS_PATH_MAX {
            return None;
        }

        let mut stored = [0u8; FS_PATH_MAX];
        stored[..path.len()].copy_from_slice(path);

        Some(Self {
            kind,
            device,
            start_lba,
            sectors,
            path: stored,
            path_len: path.len(),
        })
    }

    pub fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }
}

pub mod ext4 {
    pub use crate::ext4_aarch64::{BlockDevice, Ext4, Ext4Error, InodeInfo};

    #[derive(Clone, Copy)]
    pub struct AtaDevice;

    impl AtaDevice {
        pub fn selected() -> Self {
            AtaDevice
        }

        pub const fn new(_device: usize) -> Self {
            AtaDevice
        }
    }

    impl BlockDevice for AtaDevice {
        fn read_sector(
            &self,
            lba: u32,
            buffer: &mut [u8; crate::ext4_aarch64::SECTOR_SIZE],
        ) -> Result<(), Ext4Error> {
            if crate::virtio_blk_read(lba as u64, buffer) {
                Ok(())
            } else {
                Err(Ext4Error::Io)
            }
        }

        fn write_sector(
            &self,
            lba: u32,
            buffer: &[u8; crate::ext4_aarch64::SECTOR_SIZE],
        ) -> Result<(), Ext4Error> {
            let mut copy = *buffer;

            if crate::virtio_blk_write(lba as u64, &mut copy) {
                Ok(())
            } else {
                Err(Ext4Error::Io)
            }
        }
    }
}

pub mod exfat {
    use crate::exfat::FsError;

    pub mod fs {
        pub fn utf16_to_cp866(code: u16) -> Option<u8> {
            crate::exfat::utf16_to_cp866(code)
        }
    }

    pub fn file_size(_path: &[u8]) -> Result<u64, FsError> {
        Err(FsError::NotExfat)
    }

    pub fn read_file_at(
        _path: &[u8],
        _offset: u64,
        _output: &mut [u8],
    ) -> Result<usize, FsError> {
        Err(FsError::NotExfat)
    }

    pub fn load_text_file(_path: &[u8], _output: &mut [u8]) -> Result<(usize, bool), FsError> {
        Err(FsError::NotExfat)
    }
}

pub fn file_size(location: &FileLocation) -> Result<u64, TransferError> {
    let device = ext4::AtaDevice::selected();
    let filesystem = ext4::Ext4::mount(&device, location.start_lba, location.sectors)
        .map_err(|_| TransferError::Io)?;

    let inode = filesystem
        .find_inode_path(location.path())
        .map_err(|_| TransferError::Io)?
        .ok_or(TransferError::NotFound)?;
    let info = filesystem
        .read_inode(inode)
        .map_err(|_| TransferError::Io)?;

    Ok(info.size)
}

pub fn read_file(location: &FileLocation, output: &mut [u8]) -> Result<usize, TransferError> {
    let device = ext4::AtaDevice::selected();
    let filesystem = ext4::Ext4::mount(&device, location.start_lba, location.sectors)
        .map_err(|_| TransferError::Io)?;

    let inode = filesystem
        .find_inode_path(location.path())
        .map_err(|_| TransferError::Io)?
        .ok_or(TransferError::NotFound)?;

    filesystem
        .read_file(inode, 0, output)
        .map_err(|_| TransferError::ReadFailed)
}

pub fn read_file_at(
    location: &FileLocation,
    offset: u64,
    output: &mut [u8],
) -> Result<usize, TransferError> {
    let device = ext4::AtaDevice::selected();
    let filesystem = ext4::Ext4::mount(&device, location.start_lba, location.sectors)
        .map_err(|_| TransferError::Io)?;

    let inode = filesystem
        .find_inode_path(location.path())
        .map_err(|_| TransferError::Io)?
        .ok_or(TransferError::NotFound)?;

    filesystem
        .read_file(inode, offset, output)
        .map_err(|_| TransferError::ReadFailed)
}

pub fn write_file(location: &FileLocation, data: &[u8]) -> Result<(), TransferError> {
    let device = ext4::AtaDevice::selected();
    let filesystem = ext4::Ext4::mount_read_write(&device, location.start_lba, location.sectors)
        .map_err(|_| TransferError::Io)?;

    filesystem
        .write_file_path(location.path(), data)
        .map(|_| ())
        .map_err(|_| TransferError::WriteFailed)
}
