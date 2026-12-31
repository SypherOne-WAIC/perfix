// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! POSIX VFS-хранилище pfpak (замена ext4-доступа ядра).

use crate::sys;

pub type Error = &'static [u8];

pub struct Filesystem;

const O_RDONLY: u32 = 0;
const O_WRONLY: u32 = 1;
const O_CREAT: u32 = 0o100;
const O_TRUNC: u32 = 0o1000;
const EISDIR: isize = -21;

pub fn mount_readonly() -> Result<Filesystem, Error> {
    Ok(Filesystem)
}

pub fn mount_readwrite() -> Result<Filesystem, Error> {
    Ok(Filesystem)
}

fn mode_of(path: &[u8]) -> Result<u32, Error> {
    let mut stat = [0u8; 96];
    if sys::stat64(path, &mut stat) < 0 {
        return Err(b"file not found");
    }
    Ok(u32::from_le_bytes([stat[16], stat[17], stat[18], stat[19]]))
}

pub fn read_file(
    _filesystem: &Filesystem,
    path: &[u8],
    output: &mut [u8],
) -> Result<usize, Error> {
    let mode = mode_of(path).map_err(|_| b"file not found" as Error)?;
    if mode & 0o170000 == 0o040000 {
        return Err(b"path is a directory");
    }

    let fd = sys::open(path, O_RDONLY, 0);
    if fd < 0 {
        return Err(match -fd {
            2 => b"file not found",
            13 => b"permission denied",
            21 => b"path is a directory",
            _ => b"I/O error",
        });
    }

    let mut total = 0usize;
    let result = loop {
        if total == output.len() {
            // Проверяем, не осталось ли данных: файл больше буфера.
            let mut extra = [0u8; 1];
            let count = sys::read(fd as i32, &mut extra);
            if count > 0 {
                break Err::<usize, Error>(b"file is too large");
            }
            if count < 0 {
                break Err::<usize, Error>(b"I/O error");
            }
            break Ok(total);
        }

        let count = sys::read(fd as i32, &mut output[total..]);
        if count < 0 {
            if count == EISDIR {
                break Err::<usize, Error>(b"path is a directory");
            }
            break Err::<usize, Error>(b"I/O error");
        }
        if count == 0 {
            break Ok(total);
        }
        total += count as usize;
    };

    sys::close(fd as i32);
    result
}

pub fn write_file(
    filesystem: &Filesystem,
    path: &[u8],
    data: &[u8],
) -> Result<(), Error> {
    let parent = parent_path(path);
    if parent != b"/" {
        ensure_directory(filesystem, parent)?;
    }

    let fd = sys::open(path, O_WRONLY | O_CREAT | O_TRUNC, 0o644);
    if fd < 0 {
        return Err(match -fd {
            2 => b"parent directory not found",
            13 => b"permission denied",
            28 => b"no free space",
            30 => b"read-only file system",
            _ => b"cannot write file",
        });
    }

    let mut written = 0usize;
    while written < data.len() {
        let count = sys::write(fd as i32, &data[written..]);
        if count <= 0 {
            sys::close(fd as i32);
            return Err(b"cannot write file");
        }
        written += count as usize;
    }

    if sys::close(fd as i32) < 0 {
        return Err(b"cannot write file");
    }
    Ok(())
}

pub fn ensure_directory(
    _filesystem: &Filesystem,
    path: &[u8],
) -> Result<(), Error> {
    if is_directory(_filesystem, path) {
        return Ok(());
    }

    if path.len() > 1 {
        let parent = parent_path(path);
        if parent != b"/" {
            ensure_directory(_filesystem, parent)?;
        }
    }

    let result = sys::mkdir(path, 0o755);
    if result == 0 || result == -17 {
        return Ok(());
    }
    Err(match -result {
        13 => b"permission denied",
        28 => b"no free space",
        30 => b"read-only file system",
        _ => b"cannot create directory",
    })
}

pub fn remove_file(
    _filesystem: &Filesystem,
    path: &[u8],
) -> Result<(), Error> {
    let result = sys::unlink(path);
    if result == 0 {
        Ok(())
    } else {
        Err(match -result {
            2 => b"file not found",
            13 => b"permission denied",
            21 => b"is a directory",
            _ => b"cannot remove file",
        })
    }
}

pub fn remove_directory(
    _filesystem: &Filesystem,
    path: &[u8],
) -> Result<(), Error> {
    let result = sys::rmdir(path);
    if result == 0 {
        Ok(())
    } else {
        Err(match -result {
            2 => b"directory not found",
            13 => b"permission denied",
            39 => b"directory is not empty",
            _ => b"cannot remove directory",
        })
    }
}

pub fn exists(_filesystem: &Filesystem, path: &[u8]) -> bool {
    let mut stat = [0u8; 96];
    sys::stat64(path, &mut stat) == 0
}

pub fn set_mode(
    _filesystem: &Filesystem,
    path: &[u8],
    mode: u16,
) -> Result<(), Error> {
    if sys::chmod(path, mode as u32) == 0 {
        Ok(())
    } else {
        Err(b"cannot change permissions")
    }
}

pub fn is_directory(_filesystem: &Filesystem, path: &[u8]) -> bool {
    match mode_of(path) {
        Ok(mode) => mode & 0o170000 == 0o040000,
        Err(_) => false,
    }
}

pub fn for_each_entry<F>(
    _filesystem: &Filesystem,
    path: &[u8],
    mut f: F,
) -> Result<(), Error>
where
    F: FnMut(&[u8], bool) -> bool,
{
    if !is_directory(_filesystem, path) {
        return Err(b"not a directory");
    }

    let fd = sys::open(path, O_RDONLY, 0);
    if fd < 0 {
        return Err(match -fd {
            2 => b"directory not found",
            13 => b"permission denied",
            _ => b"I/O error",
        });
    }

    let mut buffer = [0u8; 4096];
    let mut stop = false;
    let mut result = Ok(());

    loop {
        let count = sys::getdents64(fd as i32, &mut buffer);
        if count < 0 {
            result = Err::<(), Error>(b"I/O error");
            break;
        }
        if count == 0 {
            break;
        }

        let mut offset = 0usize;
        while offset + 19 <= count as usize {
            let record = u16::from_le_bytes([buffer[offset + 16], buffer[offset + 17]]) as usize;
            if record < 20 || offset + record > count as usize {
                break;
            }

            let name_start = offset + 19;
            let mut name_end = name_start;
            while name_end < offset + record && buffer[name_end] != 0 {
                name_end += 1;
            }
            let name = &buffer[name_start..name_end];
            let is_dir = buffer[offset + 18] == 4;

            if name != b"." && name != b".." && !f(name, is_dir) {
                stop = true;
                break;
            }

            offset += record;
        }

        if stop {
            break;
        }
    }

    sys::close(fd as i32);
    let _ = stop;
    result
}

pub fn parent_path(path: &[u8]) -> &[u8] {
    let mut index = path.len();

    while index > 1 && path[index - 1] != b'/' {
        index -= 1;
    }

    if index <= 1 {
        b"/"
    } else {
        &path[..index - 1]
    }
}
