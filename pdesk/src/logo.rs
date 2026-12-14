// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Встроенный логотип Perfix для экрана входа.
//!
//! Данные — RGB565 без заголовка, по строкам сверху вниз. Файл
//! `logo.bin` собирается скриптом `tools/make-logo.py` из исходного PNG.
//! Логотип обрезан по содержимому, поэтому белый фон исходника
//! совпадает с белой карточкой на экране входа.

/// Ширина логотипа в пикселях.
pub const WIDTH: i32 = 240;
/// Высота логотипа в пикселях.
pub const HEIGHT: i32 = 125;

static DATA: &[u8] = include_bytes!("logo.bin");

/// Цвет пикселя в формате `0x00RRGGBB`.
pub fn pixel(x: i32, y: i32) -> u32 {
    let index = (y as usize * WIDTH as usize + x as usize) * 2;
    let value = u16::from_le_bytes([DATA[index], DATA[index + 1]]) as u32;

    let r = (value >> 11) & 0x1f;
    let g = (value >> 5) & 0x3f;
    let b = value & 0x1f;

    ((r * 255 / 31) << 16) | ((g * 255 / 63) << 8) | (b * 255 / 31)
}

/// Рисует логотип в точке `(x, y)`.
pub fn paint(platform: &mut dyn crate::Platform, x: i32, y: i32) {
    let mut row = [0u32; WIDTH as usize];

    for line in 0..HEIGHT {
        for (column, pixel) in row.iter_mut().enumerate() {
            *pixel = self::pixel(column as i32, line);
        }

        platform.write_rect(x, y + line, WIDTH, 1, &row);
    }
}
