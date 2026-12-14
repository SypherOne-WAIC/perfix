// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Язык интерфейса Perfix.
//!
//! Выбранный при установке язык хранится одной строкой в `/etc/locale`:
//! `en`, `ru`, `be` или `pf`. При загрузке ядро читает файл и передаёт
//! код оболочке; отсутствие файла, мусор или неизвестный код означают
//! английский язык.

/// Путь к файлу с кодом языка.
pub const PATH: &[u8] = b"/etc/locale";

static mut CODE: [u8; 2] = *b"en";
static mut CODE_LEN: usize = 2;

/// Поддерживается ли код языка.
pub fn valid(code: &[u8]) -> bool {
    matches!(code, b"en" | b"ru" | b"be" | b"pf")
}

/// Текущий код языка.
pub fn code() -> &'static [u8] {
    unsafe {
        let pointer = core::ptr::addr_of!(CODE) as *const u8;
        core::slice::from_raw_parts(pointer, CODE_LEN)
    }
}

/// Устанавливает текущий язык. Неизвестный код игнорируется.
pub fn set_code(code: &[u8]) -> bool {
    if !valid(code) {
        return false;
    }

    unsafe {
        CODE = [code[0], code[1]];
        CODE_LEN = 2;
    }

    true
}

/// Читает `/etc/locale` при загрузке.
///
/// Ошибка чтения или неподдерживаемый код оставляют английский язык.
pub fn init() {
    let mut text = [0u8; 32];

    let Ok((length, _)) = crate::tedit::load_text(PATH, &mut text) else {
        return;
    };

    if let Some(code) = parse(&text[..length]) {
        set_code(code);
    }
}

/// Выделяет код языка из содержимого файла.
fn parse(text: &[u8]) -> Option<&[u8]> {
    let line = text.split(|&byte| byte == b'\n').next()?;
    let mut start = 0usize;
    let mut end = line.len();

    while start < end && matches!(line[start], b' ' | b'\t' | b'\r') {
        start += 1;
    }

    while end > start && matches!(line[end - 1], b' ' | b'\t' | b'\r') {
        end -= 1;
    }

    let code = &line[start..end];

    if valid(code) {
        Some(code)
    } else {
        None
    }
}
