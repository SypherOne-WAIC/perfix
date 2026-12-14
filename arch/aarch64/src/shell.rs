// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Малая часть shell-API, нужная `tedit`: пути и расположение файла.

use crate::fs::FileLocation;
use crate::disk::FsKind;

pub fn resolve_path(input: &[u8], out: &mut [u8; 512]) -> Option<usize> {
    let mut buffer = [0u8; 256];
    let length = super::resolve_path(input, &mut buffer);

    if length > out.len() {
        return None;
    }

    out[..length].copy_from_slice(&buffer[..length]);
    Some(length)
}

pub fn reserved_path(path: &[u8]) -> bool {
    path == b"/dsk" || path.starts_with(b"/dsk/")
}

pub fn parse_file_location(
    argument: &[u8],
    out: &mut [u8; 512],
) -> Result<FileLocation, &'static [u8]> {
    let rest = argument
        .strip_prefix(b"/dsk/")
        .ok_or(&b"/dsk path expected"[..])?;

    if rest.is_empty() || !rest[0].is_ascii_alphabetic() {
        return Err(&b"partition not found"[..]);
    }

    let device = (rest[0].to_ascii_lowercase() - b'a') as usize;
    let mut position = 1usize;
    let mut number = 0u32;

    while position < rest.len() && rest[position].is_ascii_digit() {
        number = number
            .saturating_mul(10)
            .saturating_add((rest[position] - b'0') as u32);
        position += 1;
    }

    if position == 1 || number == 0 {
        return Err(&b"partition not found"[..]);
    }

    if position < rest.len() && rest[position] != b'/' {
        return Err(&b"partition not found"[..]);
    }

    super::scan_partitions();
    let count = unsafe { super::PARTITION_COUNT };
    let mut found = None;

    for index in 0..count {
        let partition = unsafe { super::PARTITIONS[index] };

        if partition.device as usize == device && partition.index as u32 == number {
            found = Some(partition);
            break;
        }
    }

    let partition = found.ok_or(&b"partition not found"[..])?;

    let mut path = [0u8; 512];
    let tail = if position < rest.len() {
        &rest[position + 1..]
    } else {
        &rest[rest.len()..]
    };

    path[0] = b'/';
    let length = tail.len().min(path.len() - 1);
    path[1..1 + length].copy_from_slice(&tail[..length]);

    let mut normalized = [0u8; 256];
    let normalized_len = super::resolve_path(&path[..1 + length], &mut normalized);
    let copy_len = normalized_len.min(out.len());
    out[..copy_len].copy_from_slice(&normalized[..copy_len]);

    FileLocation::new(
        FsKind::Ext4,
        partition.device as usize,
        partition.start,
        partition.sectors,
        &out[..copy_len],
    )
    .ok_or(&b"invalid path"[..])
}
