// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Мост между pdesk и файловыми системами.
//!
//! pdesk адресует разделы путями `/dsk/<буква><номер>/...`. Пока в порте
//! поддержан только выбранный ext4-раздел: префикс `/dsk/a1` отбрасывается,
//! а остаток пути ищется в смонтированной ФС. Этого достаточно для fmgr,
//! tedit и pview на установленном разделе.

use crate::disk::{self, FsKind};
use crate::{block, fs};

fn strip_dsk(path: &[u8]) -> &[u8] {
    if !path.starts_with(b"/dsk/") {
        return path;
    }

    let rest = &path[5..];

    match rest.iter().position(|&byte| byte == b'/') {
        Some(index) => &rest[index..],
        None => b"/",
    }
}

fn mount_selected() -> Result<
    (fs::ext4::AtaDevice, u32, u32),
    &'static [u8],
> {
    if disk::selected_sectors() == 0 || disk::selected_kind() != FsKind::Ext4 {
        return Err(b"no ext4 filesystem selected");
    }

    Ok((
        fs::ext4::AtaDevice::selected(),
        disk::selected_lba(),
        disk::selected_sectors(),
    ))
}

pub fn list_directory(
    path: &[u8],
    out: &mut [pdesk::DirEntry],
) -> Result<usize, &'static [u8]> {
    let (device, start, sectors) = mount_selected()?;
    let path = strip_dsk(path);

    let ext4 = fs::ext4::Ext4::mount(&device, start, sectors)
        .map_err(|_| b"ext4 mount failed" as &'static [u8])?;

    let inode = ext4
        .find_inode_path(path)
        .map_err(|_| b"ext4 lookup failed" as &'static [u8])?
        .ok_or(b"path not found" as &'static [u8])?;

    let info = ext4
        .read_inode(inode)
        .map_err(|_| b"ext4 inode read failed" as &'static [u8])?;

    if !info.is_directory {
        return Err(b"not a directory");
    }

    let mut count = 0usize;

    ext4.for_each_directory_entry(inode, |child, name, file_type| {
        if name == b"." || name == b".." {
            return true;
        }

        if count >= out.len() {
            return false;
        }

        let mut entry = pdesk::DirEntry::EMPTY;
        let length = name.len().min(entry.name.len());
        entry.name[..length].copy_from_slice(&name[..length]);
        entry.name_len = length;
        entry.is_dir = file_type == 2;

        if !entry.is_dir {
            if let Ok(child_info) = ext4.read_inode(child) {
                entry.size = child_info.size;
            }
        }

        out[count] = entry;
        count += 1;
        true
    })
    .map_err(|_| b"ext4 directory read failed" as &'static [u8])?;

    Ok(count)
}

pub fn file_size(name: &[u8]) -> Result<u64, &'static [u8]> {
    let (device, start, sectors) = mount_selected()?;
    let path = strip_dsk(name);

    let ext4 = fs::ext4::Ext4::mount(&device, start, sectors)
        .map_err(|_| b"ext4 mount failed" as &'static [u8])?;

    let inode = ext4
        .find_inode_path(path)
        .map_err(|_| b"ext4 lookup failed" as &'static [u8])?
        .ok_or(b"file not found" as &'static [u8])?;

    let info = ext4
        .read_inode(inode)
        .map_err(|_| b"ext4 inode read failed" as &'static [u8])?;

    if info.is_directory {
        return Err(b"is a directory");
    }

    Ok(info.size)
}

pub fn read_file_range(
    name: &[u8],
    offset: u64,
    out: &mut [u8],
) -> Result<usize, &'static [u8]> {
    let (device, start, sectors) = mount_selected()?;
    let path = strip_dsk(name);

    let ext4 = fs::ext4::Ext4::mount(&device, start, sectors)
        .map_err(|_| b"ext4 mount failed" as &'static [u8])?;

    let inode = ext4
        .find_inode_path(path)
        .map_err(|_| b"ext4 lookup failed" as &'static [u8])?
        .ok_or(b"file not found" as &'static [u8])?;

    ext4.read_file(inode, offset, out)
        .map_err(|_| b"ext4 read failed" as &'static [u8])
}

pub fn load_text_file(
    name: &[u8],
    out: &mut [u8],
    path_out: &mut [u8],
) -> Result<pdesk::LoadedText, &'static [u8]> {
    let length = name.len().min(path_out.len());
    path_out[..length].copy_from_slice(&name[..length]);

    let (device, start, sectors) = match mount_selected() {
        Ok(parts) => parts,
        Err(_) => {
            return Ok(pdesk::LoadedText {
                length: 0,
                existed: false,
                truncated: false,
                path_length: length,
            });
        }
    };

    let path = strip_dsk(name);
    let ext4 = fs::ext4::Ext4::mount(&device, start, sectors)
        .map_err(|_| b"ext4 mount failed" as &'static [u8])?;

    let inode = match ext4.find_inode_path(path) {
        Ok(Some(inode)) => inode,
        Ok(None) => {
            return Ok(pdesk::LoadedText {
                length: 0,
                existed: false,
                truncated: false,
                path_length: length,
            });
        }
        Err(_) => return Err(b"ext4 lookup failed"),
    };

    let info = ext4
        .read_inode(inode)
        .map_err(|_| b"ext4 inode read failed" as &'static [u8])?;

    let copied = ext4
        .read_file(inode, 0, out)
        .map_err(|_| b"ext4 read failed" as &'static [u8])?;

    Ok(pdesk::LoadedText {
        length: copied,
        existed: true,
        truncated: info.size > out.len() as u64,
        path_length: length,
    })
}

pub fn disk_list(out: &mut [pdesk::DiskEntry]) -> usize {
    let count = block::count().min(out.len());

    for index in 0..count {
        let Some(device) = block::device(index) else {
            continue;
        };

        let mut entry = pdesk::DiskEntry::EMPTY;
        entry.name[0] = disk::disk_letter(index);
        entry.name[1] = b'1';
        entry.name_len = 2;
        entry.sectors = device.sectors;
        entry.kind = if index == disk::selected_device() {
            match disk::selected_kind() {
                FsKind::Ext4 => 2,
                FsKind::Exfat => 1,
                FsKind::Other => 0,
            }
        } else {
            0
        };

        out[index] = entry;
    }

    count
}

fn map_write_error(error: fs::ext4::Ext4Error) -> &'static [u8] {
    match error {
        fs::ext4::Ext4Error::UnsafeWrite => b"ext4 write disabled (unsafe features)",
        fs::ext4::Ext4Error::NoSpace => b"no space left",
        fs::ext4::Ext4Error::OutOfBounds => b"path not found",
        fs::ext4::Ext4Error::NotEmpty => b"directory not empty",
        fs::ext4::Ext4Error::InvalidGeometry => b"invalid path or already exists",
        _ => b"ext4 write failed",
    }
}

fn mount_selected_rw() -> Result<
    (fs::ext4::AtaDevice, u32, u32),
    &'static [u8],
> {
    mount_selected()
}

/// Записывает файл по пути (создаёт или перезаписывает).
pub fn save_file(path: &[u8], data: &[u8]) -> Result<usize, &'static [u8]> {
    let (device, start, sectors) = mount_selected_rw()?;
    let path = strip_dsk(path);

    let ext4 = fs::ext4::Ext4::mount_read_write(&device, start, sectors)
        .map_err(map_write_error)?;

    ext4.write_file_path(path, data).map_err(map_write_error)?;

    Ok(data.len())
}

pub fn create_directory(path: &[u8]) -> Result<(), &'static [u8]> {
    let (device, start, sectors) = mount_selected_rw()?;
    let path = strip_dsk(path);

    let ext4 = fs::ext4::Ext4::mount_read_write(&device, start, sectors)
        .map_err(map_write_error)?;

    ext4.mkdir_path(path).map_err(map_write_error)?;

    Ok(())
}

pub fn remove_path(path: &[u8]) -> Result<(), &'static [u8]> {
    let (device, start, sectors) = mount_selected_rw()?;
    let path = strip_dsk(path);

    let ext4 = fs::ext4::Ext4::mount_read_write(&device, start, sectors)
        .map_err(map_write_error)?;

    let inode = ext4
        .find_inode_path(path)
        .map_err(|_| b"ext4 lookup failed" as &'static [u8])?
        .ok_or(b"path not found" as &'static [u8])?;

    let info = ext4
        .read_inode(inode)
        .map_err(|_| b"ext4 inode read failed" as &'static [u8])?;

    if info.is_directory {
        ext4.remove_directory_path(path).map_err(map_write_error)
    } else {
        ext4.remove_file_path(path).map_err(map_write_error)
    }
}

/// Копирует или перемещает файл в пределах выбранного ext4-раздела.
pub fn copy_path(
    source: &[u8],
    destination: &[u8],
    moving: bool,
) -> Result<(), &'static [u8]> {
    const MAX_COPY: u64 = 1024 * 1024;

    let size = file_size(source)?;

    if size > MAX_COPY {
        return Err(b"file too large to copy");
    }

    let buffer = crate::memory::arena_alloc(size.max(1) as usize, 16)
        .ok_or(b"out of memory" as &'static [u8])?;

    let data = unsafe {
        core::slice::from_raw_parts_mut(buffer as *mut u8, size as usize)
    };

    let copied = read_file_range(source, 0, data)?;

    save_file(destination, &data[..copied])?;

    if moving {
        remove_path(source)?;
    }

    Ok(())
}

pub fn rename_path(source: &[u8], destination: &[u8]) -> Result<(), &'static [u8]> {
    copy_path(source, destination, true)
}
