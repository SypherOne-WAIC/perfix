// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Часовой пояс в графических приложениях pdesk.
//!
//! Ядро поддерживает смещение относительно UTC, поэтому выбор идёт
//! шагами по 30 минут. Строка сохраняется в `/etc/timezone` в виде
//! `GMT+3:00`.

/// Шаг изменения пояса.
pub const STEP: i32 = 30;
/// Минимальное смещение (GMT-12:00).
pub const MIN_MINUTES: i32 = -12 * 60;
/// Максимальное смещение (GMT+14:00).
pub const MAX_MINUTES: i32 = 14 * 60;

/// Записывает пояс в виде `GMT+3:00` и возвращает длину.
pub fn format(minutes: i32, out: &mut [u8]) -> usize {
    let minutes = minutes.clamp(MIN_MINUTES, MAX_MINUTES);
    let mut len = 0usize;

    for &byte in b"GMT" {
        if len >= out.len() {
            return len;
        }

        out[len] = byte;
        len += 1;
    }

    if len >= out.len() {
        return len;
    }

    out[len] = if minutes < 0 { b'-' } else { b'+' };
    len += 1;

    let total = minutes.abs();
    len = push_number(out, len, total / 60);

    if len < out.len() {
        out[len] = b':';
        len += 1;
    }

    len = push_number(out, len, (total % 60) / 10);
    push_number(out, len, total % 10)
}

fn push_number(out: &mut [u8], mut len: usize, mut value: i32) -> usize {
    let mut digits = [0u8; 10];
    let mut count = 0usize;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 && count < digits.len() {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
    }

    while count > 0 {
        count -= 1;

        if len >= out.len() {
            return len;
        }

        out[len] = digits[count];
        len += 1;
    }

    len
}

/// Сдвигает пояс на `steps` шагов по 30 минут.
pub fn adjust(minutes: i32, steps: i32) -> i32 {
    (minutes + steps * STEP).clamp(MIN_MINUTES, MAX_MINUTES)
}
