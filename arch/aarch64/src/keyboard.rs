// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Ввод с UART в формате клавиш, ожидаемом `tedit`.

pub enum Key {
    None,
    Character(u8),
    Enter,
    Backspace,
    Tab,
    Escape,
    Delete,
    Home,
    End,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    PageUp,
    PageDown,
    Control(u8),
    LayoutChanged,
    PrintScreen,
}

fn wait_byte() -> Option<u8> {
    for _ in 0..50_000_000 {
        if let Some(byte) = super::uart_try_read_byte() {
            return Some(byte);
        }
        core::hint::spin_loop();
    }

    None
}

pub fn read_key() -> Key {
    let Some(byte) = super::uart_try_read_byte() else {
        return Key::None;
    };

    match byte {
        0x1b => match wait_byte() {
            Some(b'[') => match wait_byte() {
                Some(b'A') => Key::ArrowUp,
                Some(b'B') => Key::ArrowDown,
                Some(b'C') => Key::ArrowRight,
                Some(b'D') => Key::ArrowLeft,
                Some(b'H') => Key::Home,
                Some(b'F') => Key::End,
                Some(b'3') => {
                    let _ = wait_byte();
                    Key::Delete
                }
                Some(b'5') => {
                    let _ = wait_byte();
                    Key::PageUp
                }
                Some(b'6') => {
                    let _ = wait_byte();
                    Key::PageDown
                }
                _ => Key::Escape,
            },
            Some(b'O') => match wait_byte() {
                Some(b'P') => Key::PrintScreen,
                _ => Key::Escape,
            },
            _ => Key::Escape,
        },
        b'\r' | b'\n' => Key::Enter,
        0x7f | 0x08 => Key::Backspace,
        b'\t' => Key::Tab,
        0x01..=0x1a => Key::Control(b'a' + byte - 1),
        0x20..=0xff => Key::Character(byte),
        _ => Key::None,
    }
}
