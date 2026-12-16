// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Каталоги POSIX (`dirent.h`): `opendir`, `readdir`, `closedir`,
//! `rewinddir`, `telldir` и `seekdir`.
//!
//! Содержимое каталога читается через `getdents64` при `opendir` и
//! кэшируется, поэтому `seekdir`/`rewinddir` работают без `lseek` по
//! каталогу (который ядро пока не поддерживает).

#![cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]

use core::ffi::{c_char, c_int, c_long, c_void};
use core::mem::size_of;
use core::ptr;

use crate::alloc::{free, malloc, realloc};
use crate::errno::{errno, from_syscall, EINVAL, EIO, ENOMEM, ENOTDIR};
use crate::syscall::{syscall3, syscall5};

const SYS_CLOSE: u32 = 6;
const SYS_FSTAT64: u32 = 197;
const SYS_GETDENTS64: u32 = 220;
const SYS_OPENAT: u32 = 295;
const AT_FDCWD: i32 = -100;
const O_RDONLY: usize = 0;
const S_IFMT: u32 = 0o170000;
const S_IFDIR: u32 = 0o040000;

#[repr(C)]
pub struct Dirent {
    pub d_ino: u32,
    pub d_off: i32,
    pub d_reclen: u16,
    pub d_type: u8,
    pub d_name: [u8; 256],
}

struct DirState {
    entries: *mut Dirent,
    count: usize,
    capacity: usize,
    position: usize,
}

fn read_u32(buffer: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        buffer[offset],
        buffer[offset + 1],
        buffer[offset + 2],
        buffer[offset + 3],
    ])
}

fn read_u64(buffer: &[u8], offset: usize) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&buffer[offset..offset + 8]);
    u64::from_le_bytes(bytes)
}

unsafe fn close_fd(fd: c_int) {
    let _ = unsafe { syscall3(SYS_CLOSE, fd as usize, 0, 0) };
}

unsafe fn destroy_dir(pointer: *mut DirState) {
    if pointer.is_null() {
        return;
    }

    let entries = unsafe { (*pointer).entries };

    if !entries.is_null() {
        unsafe { free(entries as *mut u8) };
    }

    unsafe { free(pointer as *mut u8) };
}

/// Открывает каталог и читает его содержимое в кэш.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opendir(path: *const c_char) -> *mut c_void {
    if path.is_null() {
        unsafe { errno = EINVAL };
        return ptr::null_mut();
    }

    let opened = unsafe {
        syscall5(
            SYS_OPENAT,
            AT_FDCWD as isize as usize,
            path as usize,
            O_RDONLY,
            0,
            0,
        )
    };

    if from_syscall(opened) < 0 {
        return ptr::null_mut();
    }
    let fd = opened as c_int;

    let mut stat_buffer = [0u8; 96];
    let fstat_result = unsafe {
        syscall3(
            SYS_FSTAT64,
            fd as usize,
            stat_buffer.as_mut_ptr() as usize,
            0,
        )
    };

    if from_syscall(fstat_result) < 0 {
        unsafe { close_fd(fd) };
        return ptr::null_mut();
    }

    if read_u32(&stat_buffer, 16) & S_IFMT != S_IFDIR {
        unsafe {
            close_fd(fd);
            errno = ENOTDIR;
        }
        return ptr::null_mut();
    }

    let state = unsafe { malloc(size_of::<DirState>()) as *mut DirState };

    if state.is_null() {
        unsafe {
            close_fd(fd);
            errno = ENOMEM;
        }
        return ptr::null_mut();
    }

    unsafe {
        (*state).entries = ptr::null_mut();
        (*state).count = 0;
        (*state).capacity = 0;
        (*state).position = 0;
    }

    let mut buffer = [0u8; 1024];

    loop {
        let result = unsafe {
            syscall3(
                SYS_GETDENTS64,
                fd as usize,
                buffer.as_mut_ptr() as usize,
                buffer.len(),
            )
        };

        if from_syscall(result) < 0 {
            unsafe {
                close_fd(fd);
                destroy_dir(state);
            }
            return ptr::null_mut();
        }

        let length = result as usize;
        if length == 0 {
            break;
        }

        let mut offset = 0usize;
        while offset < length {
            if offset + 19 > length {
                unsafe {
                    close_fd(fd);
                    destroy_dir(state);
                    errno = EIO;
                }
                return ptr::null_mut();
            }

            let record_length =
                u16::from_le_bytes([buffer[offset + 16], buffer[offset + 17]])
                    as usize;

            if record_length < 20 || offset + record_length > length {
                unsafe {
                    close_fd(fd);
                    destroy_dir(state);
                    errno = EIO;
                }
                return ptr::null_mut();
            }

            let name_start = offset + 19;
            let mut name_end = name_start;
            while name_end < offset + record_length
                && buffer[name_end] != 0
            {
                name_end += 1;
            }
            let mut name_length = name_end - name_start;
            if name_length > 255 {
                name_length = 255;
            }

            let state_ref = unsafe { &mut *state };
            if state_ref.count == state_ref.capacity {
                let new_capacity = if state_ref.capacity == 0 {
                    16
                } else {
                    state_ref.capacity * 2
                };
                let new_pointer = unsafe {
                    realloc(
                        state_ref.entries as *mut u8,
                        new_capacity * size_of::<Dirent>(),
                    )
                };

                if new_pointer.is_null() {
                    unsafe {
                        close_fd(fd);
                        destroy_dir(state);
                        errno = ENOMEM;
                    }
                    return ptr::null_mut();
                }

                state_ref.entries = new_pointer as *mut Dirent;
                state_ref.capacity = new_capacity;
            }

            let mut entry = Dirent {
                d_ino: read_u64(&buffer, offset) as u32,
                d_off: read_u64(&buffer, offset + 8) as i32,
                d_reclen: record_length as u16,
                d_type: buffer[offset + 18],
                d_name: [0u8; 256],
            };
            entry.d_name[..name_length]
                .copy_from_slice(&buffer[name_start..name_start + name_length]);

            unsafe {
                ptr::write(state_ref.entries.add(state_ref.count), entry);
            }
            state_ref.count += 1;
            offset += record_length;
        }
    }

    unsafe { close_fd(fd) };
    state as *mut c_void
}

/// Возвращает следующую запись каталога или `NULL` в конце.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn readdir(dir: *mut c_void) -> *mut Dirent {
    if dir.is_null() {
        unsafe { errno = EINVAL };
        return ptr::null_mut();
    }

    let state = dir as *mut DirState;
    let state_ref = unsafe { &mut *state };

    if state_ref.position >= state_ref.count {
        return ptr::null_mut();
    }

    let entry = unsafe { state_ref.entries.add(state_ref.position) };
    state_ref.position += 1;
    entry
}

/// Закрывает каталог и освобождает кэш.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn closedir(dir: *mut c_void) -> c_int {
    if dir.is_null() {
        unsafe { errno = EINVAL };
        return -1;
    }

    unsafe { destroy_dir(dir as *mut DirState) };
    0
}

/// Перематывает каталог в начало.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rewinddir(dir: *mut c_void) {
    if dir.is_null() {
        return;
    }

    unsafe {
        (*(dir as *mut DirState)).position = 0;
    }
}

/// Устанавливает позицию, полученную от `telldir`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn seekdir(dir: *mut c_void, location: c_long) {
    if dir.is_null() {
        return;
    }

    let state = unsafe { &mut *(dir as *mut DirState) };
    if location < 0 {
        state.position = state.count;
    } else {
        let position = location as usize;
        state.position = if position > state.count {
            state.count
        } else {
            position
        };
    }
}

/// Возвращает текущую позицию для `seekdir`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn telldir(dir: *mut c_void) -> c_long {
    if dir.is_null() {
        unsafe { errno = EINVAL };
        return -1;
    }

    unsafe { (*(dir as *mut DirState)).position as c_long }
}
