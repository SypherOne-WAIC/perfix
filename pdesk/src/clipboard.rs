// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Общий буфер обмена оболочки.
//!
//! Буфер принадлежит pdesk, а не отдельному приложению: скопированный в
//! редакторе текст можно вставить в терминале или другом приложении.
//! Хранилище статическое, чтобы не занимать стек и не зависеть от арены.

/// Максимальный объём буфера обмена (совпадает с буфером редактора).
pub const CAPACITY: usize = 65536;

static mut DATA: [u8; CAPACITY] = [0; CAPACITY];
static mut LEN: usize = 0;

fn data() -> &'static mut [u8; CAPACITY] {
    unsafe { &mut *core::ptr::addr_of_mut!(DATA) }
}

/// Заменяет содержимое буфера обмена.
pub fn set(bytes: &[u8]) {
    let length = bytes.len().min(CAPACITY);
    let data = data();
    data[..length].copy_from_slice(&bytes[..length]);
    unsafe {
        LEN = length;
    }
}

/// Возвращает текущее содержимое буфера обмена.
pub fn get() -> &'static [u8] {
    let data = unsafe { &*core::ptr::addr_of!(DATA) };
    let length = unsafe { LEN };
    &data[..length]
}

/// Длина содержимого буфера обмена в байтах.
pub fn len() -> usize {
    unsafe { LEN }
}

/// Пуст ли буфер обмена.
pub fn is_empty() -> bool {
    len() == 0
}

/// Очищает буфер обмена.
pub fn clear() {
    unsafe {
        LEN = 0;
    }
}
