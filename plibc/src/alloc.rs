// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Динамическое выделение памяти поверх системного вызова `brk`.
//!
//! Куча — непрерывный диапазон, который начинается с текущей границы
//! `brk` и растёт вверх. Каждый блок предваряется заголовком из двух
//! 32-битных слов: размер и признак занятости. Освобождение помечает блок
//! свободным и склеивает соседние свободные блоки.

use crate::errno::{self, ENOMEM};
use crate::string::{memcpy, memset};
use crate::syscall::brk;

const HEADER_SIZE: usize = 8;
const ALIGN: usize = 8;
const MIN_BLOCK: usize = HEADER_SIZE + ALIGN;

#[repr(C)]
struct Header {
    size: u32,
    used: u32,
}

static mut HEAP_START: usize = 0;
static mut HEAP_END: usize = 0;

fn align_up(value: usize, align: usize) -> usize {
    (value + align - 1) & !(align - 1)
}

unsafe fn header_at(address: usize) -> *mut Header {
    address as *mut Header
}

/// Инициализирует границы кучи по текущему значению `brk`.
unsafe fn ensure_heap() -> bool {
    if unsafe { HEAP_START } != 0 {
        return true;
    }

    let current = unsafe { brk(0) };

    if current == 0 || current == usize::MAX {
        return false;
    }

    let start = align_up(current, ALIGN);

    if start != current && unsafe { brk(start) } != start {
        return false;
    }

    unsafe {
        HEAP_START = start;
        HEAP_END = start;
    }

    true
}

/// Расширяет кучу на `size` байт и возвращает новый блок.
unsafe fn grow(size: usize) -> *mut u8 {
    let end = unsafe { HEAP_END };
    let new_end = match end.checked_add(size) {
        Some(value) => value,
        None => return core::ptr::null_mut(),
    };

    if unsafe { brk(new_end) } != new_end {
        return core::ptr::null_mut();
    }

    let header = unsafe { header_at(end) };
    unsafe {
        (*header).size = size as u32;
        (*header).used = 1;
        HEAP_END = new_end;
    }

    (end + HEADER_SIZE) as *mut u8
}

/// Выделяет блок памяти.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn malloc(size: usize) -> *mut u8 {
    if !unsafe { ensure_heap() } {
        unsafe { errno::errno = ENOMEM };
        return core::ptr::null_mut();
    }

    let payload = align_up(size.max(1), ALIGN);
    let need = HEADER_SIZE + payload;

    let mut cursor = unsafe { HEAP_START };
    let end = unsafe { HEAP_END };

    while cursor < end {
        let header = unsafe { header_at(cursor) };
        let block_size = unsafe { (*header).size } as usize;

        if block_size < HEADER_SIZE || cursor + block_size > end {
            break;
        }

        if unsafe { (*header).used } == 0 && block_size >= need {
            let remainder = block_size - need;

            if remainder >= MIN_BLOCK {
                let next = unsafe { header_at(cursor + need) };
                unsafe {
                    (*next).size = remainder as u32;
                    (*next).used = 0;
                    (*header).size = need as u32;
                }
            }

            unsafe { (*header).used = 1 };
            return (cursor + HEADER_SIZE) as *mut u8;
        }

        cursor += block_size;
    }

    let pointer = unsafe { grow(need) };

    if pointer.is_null() {
        unsafe { errno::errno = ENOMEM };
    }

    pointer
}

/// Освобождает блок памяти.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(pointer: *mut u8) {
    if pointer.is_null() {
        return;
    }

    let header = (pointer as usize - HEADER_SIZE) as *mut Header;
    unsafe { (*header).used = 0 };

    // Склеиваем соседние свободные блоки.
    let mut cursor = unsafe { HEAP_START };
    let end = unsafe { HEAP_END };

    while cursor < end {
        let current = unsafe { header_at(cursor) };
        let size = unsafe { (*current).size } as usize;

        if size < HEADER_SIZE || cursor + size > end {
            break;
        }

        if unsafe { (*current).used } == 0 && cursor + size < end {
            let next = unsafe { header_at(cursor + size) };

            if unsafe { (*next).used } == 0 {
                let next_size = unsafe { (*next).size } as usize;
                unsafe { (*current).size = (size + next_size) as u32 };
                continue;
            }
        }

        cursor += size;
    }
}

/// Выделяет обнулённый массив.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn calloc(count: usize, size: usize) -> *mut u8 {
    if count != 0 && size > usize::MAX / count {
        unsafe { errno::errno = ENOMEM };
        return core::ptr::null_mut();
    }

    let total = count * size;
    let pointer = unsafe { malloc(total) };

    if !pointer.is_null() {
        unsafe { memset(pointer as *mut _, 0, total) };
    }

    pointer
}

/// Изменяет размер блока.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn realloc(pointer: *mut u8, size: usize) -> *mut u8 {
    if pointer.is_null() {
        return unsafe { malloc(size) };
    }

    if size == 0 {
        unsafe { free(pointer) };
        return core::ptr::null_mut();
    }

    let header = (pointer as usize - HEADER_SIZE) as *mut Header;
    let old_size = unsafe { (*header).size } as usize;

    if old_size < HEADER_SIZE {
        return core::ptr::null_mut();
    }

    let old_payload = old_size - HEADER_SIZE;
    let new_payload = align_up(size, ALIGN);

    if new_payload <= old_payload {
        return pointer;
    }

    let replacement = unsafe { malloc(size) };

    if replacement.is_null() {
        return core::ptr::null_mut();
    }

    unsafe {
        memcpy(replacement as *mut _, pointer as *const _, old_payload);
        free(pointer);
    }

    replacement
}
