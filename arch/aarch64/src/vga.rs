// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Мини-совместимость с VGA-консолью для переиспользуемого `tedit`.
//!
//! Экран эмулируется ANSI-последовательностями в UART; в framebuffer-режиме
//! pdesk редактор не используется.

pub const MAX_WIDTH: usize = 80;
pub const COLOR_NORMAL: u32 = 0x07;
pub const COLOR_INVERSE: u32 = 0x70;

pub fn width() -> usize {
    MAX_WIDTH
}

pub fn height() -> usize {
    25
}

fn escape(row: usize, column: usize) {
    let mut text = [0u8; 24];
    let mut length = 0usize;
    text[length] = 0x1b;
    length += 1;
    text[length] = b'[';
    length += 1;

    let mut digits = [0u8; 6];
    let mut count = 0usize;
    let mut value = row + 1;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
    }

    while count > 0 {
        count -= 1;
        text[length] = digits[count];
        length += 1;
    }

    text[length] = b';';
    length += 1;

    value = column + 1;
    count = 0;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
    }

    while count > 0 {
        count -= 1;
        text[length] = digits[count];
        length += 1;
    }

    text[length] = b'H';
    length += 1;

    for &byte in &text[..length] {
        super::raw_uart_byte(byte);
    }
}

pub fn write_row(row: usize, bytes: &[u8], _color: u32) {
    escape(row, 0);

    for column in 0..width() {
        super::raw_uart_byte(bytes.get(column).copied().unwrap_or(b' '));
    }
}

pub fn set_cursor(row: usize, column: usize) {
    escape(row, column);
}

pub fn print_at(row: usize, column: usize, text: &[u8]) {
    escape(row, column);

    for column in 0..width() {
        let byte = if column < text.len() {
            text[column]
        } else if text.is_empty() {
            b' '
        } else {
            b' '
        };
        super::raw_uart_byte(byte);
    }
}

pub fn print_at_color(row: usize, column: usize, text: &[u8], _color: u32) {
    print_at(row, column, text);
}

pub fn fill_row(row: usize) {
    print_at(row, 0, b"");
}

pub fn clear_screen() {
    for &byte in b"\x1b[2J\x1b[H" {
        super::raw_uart_byte(byte);
    }
}

pub fn hide_cursor() {
    for &byte in b"\x1b[?25l" {
        super::raw_uart_byte(byte);
    }
}

pub fn is_capturing() -> bool {
    false
}

pub fn scroll_screen() {
    super::raw_uart_byte(b'\n');
}

pub fn scroll_screen_lines(lines: usize) {
    for _ in 0..lines {
        super::raw_uart_byte(b'\n');
    }
}

pub fn scroll_screen_lines_reset(_lines: usize) {}

pub fn is_graphics() -> bool {
    false
}

pub fn pixel_width() -> usize {
    0
}

pub fn pixel_height() -> usize {
    0
}

pub fn bits_per_pixel() -> usize {
    0
}

pub fn print_charset(row: usize) {
    for line in 0..16 {
        let mut text = [0u8; 80];
        let mut length = 0usize;

        for column in 0..16 {
            let code = line * 16 + column;

            if code < 0x20 {
                text[length] = b'.';
                length += 1;
            } else {
                text[length] = code as u8;
                length += 1;
            }
        }

        print_at(row + line, 0, &text[..length]);
    }
}
