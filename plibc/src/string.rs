// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Функции `string.h`.
//!
//! Байтовые циклы намеренно используют `read_volatile`/`write_volatile`:
//! иначе LLVM может превратить их обратно в вызов `memcpy`/`memset` и
//! получить бесконечную рекурсию.

use core::ffi::c_char;
use core::ffi::c_int;
use core::ffi::c_void;

/// Копирует `count` байт из `source` в `destination`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(
    destination: *mut c_void,
    source: *const c_void,
    count: usize,
) -> *mut c_void {
    let destination = destination as *mut u8;
    let source = source as *const u8;
    let mut index = 0;

    while index < count {
        let byte = unsafe { source.add(index).read_volatile() };
        unsafe { destination.add(index).write_volatile(byte) };
        index += 1;
    }

    destination as *mut c_void
}

/// Копирует `count` байт, корректно обрабатывая перекрытие областей.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(
    destination: *mut c_void,
    source: *const c_void,
    count: usize,
) -> *mut c_void {
    let destination = destination as *mut u8;
    let source = source as *const u8;

    if destination as usize == source as usize || count == 0 {
        return destination as *mut c_void;
    }

    if (destination as usize) < (source as usize)
        || destination as usize >= source as usize + count
    {
        let mut index = 0;

        while index < count {
            let byte = unsafe { source.add(index).read_volatile() };
            unsafe { destination.add(index).write_volatile(byte) };
            index += 1;
        }
    } else {
        let mut index = count;

        while index > 0 {
            index -= 1;
            let byte = unsafe { source.add(index).read_volatile() };
            unsafe { destination.add(index).write_volatile(byte) };
        }
    }

    destination as *mut c_void
}

/// Заполняет `count` байт значением `value`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(
    destination: *mut c_void,
    value: c_int,
    count: usize,
) -> *mut c_void {
    let destination = destination as *mut u8;
    let byte = value as u8;
    let mut index = 0;

    while index < count {
        unsafe { destination.add(index).write_volatile(byte) };
        index += 1;
    }

    destination as *mut c_void
}

/// Сравнивает `count` байт двух областей.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(
    left: *const c_void,
    right: *const c_void,
    count: usize,
) -> c_int {
    let left = left as *const u8;
    let right = right as *const u8;
    let mut index = 0;

    while index < count {
        let a = unsafe { left.add(index).read_volatile() };
        let b = unsafe { right.add(index).read_volatile() };

        if a != b {
            return a as c_int - b as c_int;
        }

        index += 1;
    }

    0
}

/// Длина строки без завершающего нуля.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strlen(string: *const c_char) -> usize {
    let mut length = 0;

    unsafe {
        while string.add(length).read() != 0 {
            length += 1;
        }
    }

    length
}

/// Сравнивает две строки.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strcmp(left: *const c_char, right: *const c_char) -> c_int {
    let mut index = 0;

    loop {
        let a = unsafe { left.add(index).read() as u8 };
        let b = unsafe { right.add(index).read() as u8 };

        if a != b || a == 0 {
            return a as c_int - b as c_int;
        }

        index += 1;
    }
}

/// Сравнивает не более `count` байт двух строк.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strncmp(
    left: *const c_char,
    right: *const c_char,
    count: usize,
) -> c_int {
    let mut index = 0;

    while index < count {
        let a = unsafe { left.add(index).read() as u8 };
        let b = unsafe { right.add(index).read() as u8 };

        if a != b || a == 0 {
            return a as c_int - b as c_int;
        }

        index += 1;
    }

    0
}

fn ascii_lower(byte: u8) -> u8 {
    if byte >= b'A' && byte <= b'Z' {
        byte + (b'a' - b'A')
    } else {
        byte
    }
}

/// Сравнивает строки без учёта регистра букв ASCII.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strcasecmp(left: *const c_char, right: *const c_char) -> c_int {
    let mut index = 0;

    loop {
        let a = ascii_lower(unsafe { left.add(index).read() as u8 });
        let b = ascii_lower(unsafe { right.add(index).read() as u8 });

        if a != b || a == 0 {
            return a as c_int - b as c_int;
        }

        index += 1;
    }
}

/// Сравнивает не более `count` байт строк без учёта регистра ASCII.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strncasecmp(
    left: *const c_char,
    right: *const c_char,
    count: usize,
) -> c_int {
    let mut index = 0;

    while index < count {
        let a = ascii_lower(unsafe { left.add(index).read() as u8 });
        let b = ascii_lower(unsafe { right.add(index).read() as u8 });

        if a != b || a == 0 {
            return a as c_int - b as c_int;
        }

        index += 1;
    }

    0
}

/// Копирует строку вместе с завершающим нулём.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strcpy(
    destination: *mut c_char,
    source: *const c_char,
) -> *mut c_char {
    let mut index = 0;

    loop {
        let byte = unsafe { source.add(index).read() };
        unsafe { destination.add(index).write(byte) };

        if byte == 0 {
            break;
        }

        index += 1;
    }

    destination
}

/// Копирует не более `count` байт, дополняя результат нулями.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strncpy(
    destination: *mut c_char,
    source: *const c_char,
    count: usize,
) -> *mut c_char {
    let mut index = 0;

    while index < count {
        let byte = unsafe { source.add(index).read() };
        unsafe { destination.add(index).write(byte) };

        if byte == 0 {
            index += 1;

            while index < count {
                unsafe { destination.add(index).write(0) };
                index += 1;
            }

            break;
        }

        index += 1;
    }

    destination
}

/// Дописывает строку в конец другой.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strcat(
    destination: *mut c_char,
    source: *const c_char,
) -> *mut c_char {
    let length = unsafe { strlen(destination) };
    unsafe { strcpy(destination.add(length), source) };

    destination
}

/// Дописывает не более `count` байт строки.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strncat(
    destination: *mut c_char,
    source: *const c_char,
    count: usize,
) -> *mut c_char {
    let length = unsafe { strlen(destination) };
    let mut index = 0;

    while index < count {
        let byte = unsafe { source.add(index).read() };

        if byte == 0 {
            break;
        }

        unsafe { destination.add(length + index).write(byte) };
        index += 1;
    }

    unsafe { destination.add(length + index).write(0) };

    destination
}

/// Ищет символ в строке.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strchr(
    string: *const c_char,
    character: c_int,
) -> *mut c_char {
    let wanted = character as u8;
    let mut index = 0;

    loop {
        let byte = unsafe { string.add(index).read() as u8 };

        if byte == wanted {
            return unsafe { string.add(index) as *mut c_char };
        }

        if byte == 0 {
            return core::ptr::null_mut();
        }

        index += 1;
    }
}

/// Ищет последнее вхождение символа в строке.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strrchr(
    string: *const c_char,
    character: c_int,
) -> *mut c_char {
    let wanted = character as u8;
    let mut index = 0;
    let mut result = core::ptr::null_mut();

    loop {
        let byte = unsafe { string.add(index).read() as u8 };

        if byte == wanted {
            result = unsafe { string.add(index) as *mut c_char };
        }

        if byte == 0 {
            return result;
        }

        index += 1;
    }
}
