// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Мини-совместимость с exFAT для `tedit`.
//!
//! exFAT-томов на aarch64 нет; нужны только конверсии CP866 и типы ошибок,
//! чтобы переиспользовать исходник редактора. Файловые операции возвращают
//! `NotExfat`.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FsError {
    NotExfat,
    BadGeometry,
    PathNotFound,
    NotAFile,
    InvalidName,
    NoSpace,
    AlreadyExists,
    DirectoryNotEmpty,
}

impl FsError {
    pub fn message(self) -> &'static [u8] {
        match self {
            FsError::NotExfat => b"not an exFAT volume",
            FsError::BadGeometry => b"corrupted filesystem geometry",
            FsError::PathNotFound => b"path not found",
            FsError::NotAFile => b"not a file",
            FsError::InvalidName => b"invalid file name",
            FsError::NoSpace => b"no free space",
            FsError::AlreadyExists => b"already exists",
            FsError::DirectoryNotEmpty => b"directory not empty",
        }
    }
}

pub fn utf16_to_cp866(code: u16) -> Option<u8> {
    match code {
        0x0020..=0x007E => Some(code as u8),
        0x0410..=0x041F => Some(0x80 + (code - 0x0410) as u8),
        0x0420..=0x042F => Some(0x90 + (code - 0x0420) as u8),
        0x0430..=0x043F => Some(0xA0 + (code - 0x0430) as u8),
        0x0440..=0x044F => Some(0xE0 + (code - 0x0440) as u8),
        0x0401 => Some(0xF0),
        0x0451 => Some(0xF1),
        0x2116 => Some(0xFC),
        _ => None,
    }
}

pub fn cp866_to_utf16(code: u8) -> Option<u16> {
    match code {
        0x00..=0x7E => Some(code as u16),
        0x80..=0x8F => Some(0x0410 + (code - 0x80) as u16),
        0x90..=0x9F => Some(0x0420 + (code - 0x90) as u16),
        0xA0..=0xAF => Some(0x0430 + (code - 0xA0) as u16),
        0xE0..=0xEF => Some(0x0440 + (code - 0xE0) as u16),
        0xF0 => Some(0x0401),
        0xF1 => Some(0x0451),
        0xFC => Some(0x2116),
        _ => None,
    }
}

pub fn cp866_to_utf8(input: &[u8], out: &mut [u8]) -> usize {
    let mut written = 0usize;

    for &byte in input {
        let Some(code) = cp866_to_utf16(byte) else {
            continue;
        };

        let mut buffer = [0u8; 3];
        let length = if code < 0x80 {
            buffer[0] = code as u8;
            1
        } else if code < 0x800 {
            buffer[0] = 0xc0 | (code >> 6) as u8;
            buffer[1] = 0x80 | (code & 0x3f) as u8;
            2
        } else {
            buffer[0] = 0xe0 | (code >> 12) as u8;
            buffer[1] = 0x80 | ((code >> 6) & 0x3f) as u8;
            buffer[2] = 0x80 | (code & 0x3f) as u8;
            3
        };

        if written + length > out.len() {
            break;
        }

        out[written..written + length].copy_from_slice(&buffer[..length]);
        written += length;
    }

    written
}

pub fn save_file(_path: &[u8], _data: &[u8]) -> Result<usize, FsError> {
    Err(FsError::NotExfat)
}

pub fn load_text_file(_path: &[u8], _output: &mut [u8]) -> Result<(usize, bool), FsError> {
    Err(FsError::NotExfat)
}
