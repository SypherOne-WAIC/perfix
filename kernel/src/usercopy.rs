// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Проверенное копирование между ядром и памятью user mode.
//!
//! Сейчас адресные пространства ещё не разделены полностью, но страницы
//! ядра уже supervisor-only. Перед доступом к указателю программы ядро
//! обязано проверить его по таблицам страниц: иначе программа может
//! заставить ядро прочитать или записать свой же код, GDT или состояние
//! драйверов.

use crate::paging;

/// Копирует `length` байт из памяти программы в буфер ядра.
pub fn copy_from_user(destination: &mut [u8], source: u32) -> bool {
    let length = destination.len();

    if length == 0 {
        return true;
    }

    if !paging::user_access_ok(source, length, false) {
        return false;
    }

    unsafe {
        core::ptr::copy_nonoverlapping(
            source as *const u8,
            destination.as_mut_ptr(),
            length,
        );
    }

    true
}

/// Копирует `length` байт из буфера ядра в память программы.
pub fn copy_to_user(destination: u32, source: &[u8]) -> bool {
    if source.is_empty() {
        return true;
    }

    if !paging::user_access_ok(destination, source.len(), true) {
        return false;
    }

    unsafe {
        core::ptr::copy_nonoverlapping(
            source.as_ptr(),
            destination as *mut u8,
            source.len(),
        );
    }

    true
}

/// Читает NUL-строку программы, не выходя за размер `output`.
///
/// Возвращает длину без завершающего нуля. Если строка не помещается или
/// адрес недоступен, возвращает `None`.
pub fn copy_c_string(output: &mut [u8], source: u32) -> Option<usize> {
    if source == 0 {
        return None;
    }

    for index in 0..output.len() {
        let address = source.checked_add(index as u32)?;

        if !paging::user_access_ok(address, 1, false) {
            return None;
        }

        let byte = unsafe { (address as *const u8).read_volatile() };

        if byte == 0 {
            return Some(index);
        }

        output[index] = byte;
    }

    None
}

/// Читает `u32` из памяти программы.
pub fn read_u32(source: u32) -> Option<u32> {
    let mut bytes = [0u8; 4];

    if !copy_from_user(&mut bytes, source) {
        return None;
    }

    Some(u32::from_le_bytes(bytes))
}

/// Записывает `u32` в память программы.
pub fn write_u32(destination: u32, value: u32) -> bool {
    copy_to_user(destination, &value.to_le_bytes())
}

/// Проверяет диапазон без копирования.
pub fn access(address: u32, length: usize, write: bool) -> bool {
    paging::user_access_ok(address, length, write)
}
