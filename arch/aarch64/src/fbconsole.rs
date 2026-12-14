// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Текстовая консоль в ramfb (шрифт 8x16).

#[path = "../../../kernel/src/font_8x16.rs"]
mod font;

use crate::ramfb;

const GLYPH_WIDTH: usize = 8;
const GLYPH_HEIGHT: usize = 16;
const FOREGROUND: u32 = 0x00e0_e0e0;
const BACKGROUND: u32 = 0x0020_5080;

static mut ROW: usize = 0;
static mut COLUMN: usize = 0;
static mut ACTIVE: bool = false;

pub fn init() {
    let (_, width, height) = ramfb::framebuffer();

    if width < GLYPH_WIDTH || height < GLYPH_HEIGHT {
        return;
    }

    unsafe {
        ACTIVE = true;
        ROW = 0;
        COLUMN = 0;
    }

    ramfb::clear_screen(BACKGROUND);
}

pub fn glyph(byte: u8) -> [u8; 16] {
    font::GLYPHS[byte as usize]
}

pub fn active() -> bool {
    unsafe { ACTIVE }
}

fn columns() -> usize {
    ramfb::framebuffer().1 / GLYPH_WIDTH
}

fn rows() -> usize {
    ramfb::framebuffer().2 / GLYPH_HEIGHT
}

fn draw_glyph(byte: u8, column: usize, row: usize) {
    let glyph = font::GLYPHS[byte as usize];
    let origin_x = column * GLYPH_WIDTH;
    let origin_y = row * GLYPH_HEIGHT;

    for (line, bits) in glyph.iter().enumerate() {
        for pixel in 0..GLYPH_WIDTH {
            let color = if bits & (0x80 >> pixel) != 0 {
                FOREGROUND
            } else {
                BACKGROUND
            };

            ramfb::put_pixel(origin_x + pixel, origin_y + line, color);
        }
    }
}

fn scroll() {
    let (framebuffer, width, height) = ramfb::framebuffer();
    let stride = width * ramfb::BYTES_PER_PIXEL;
    let size = stride * (height - GLYPH_HEIGHT);

    unsafe {
        core::ptr::copy(
            (framebuffer as usize + stride * GLYPH_HEIGHT) as *const u8,
            framebuffer as *mut u8,
            size,
        );
    }

    for row in rows() - 1..rows() {
        for column in 0..columns() {
            draw_glyph(b' ', column, row);
        }
    }
}

/// Рисует строку в пиксельных координатах (для GUI-демо).
pub fn draw_text_at(x: usize, y: usize, text: &[u8], foreground: u32, background: u32) {
    let glyphs = &font::GLYPHS;

    for (index, &byte) in text.iter().enumerate() {
        let glyph = glyphs[byte as usize];
        let origin_x = x + index * GLYPH_WIDTH;

        for (line, bits) in glyph.iter().enumerate() {
            for pixel in 0..GLYPH_WIDTH {
                let color = if bits & (0x80 >> pixel) != 0 {
                    foreground
                } else {
                    background
                };

                ramfb::put_pixel(origin_x + pixel, y + line, color);
            }
        }
    }
}

pub fn write(bytes: &[u8]) {
    if !active() {
        return;
    }

    for &byte in bytes {
        match byte {
            b'\n' => {
                unsafe {
                    COLUMN = 0;
                    ROW += 1;
                }
            }
            b'\r' => unsafe {
                COLUMN = 0;
            },
            0x08 => {
                if unsafe { COLUMN } > 0 {
                    unsafe {
                        COLUMN -= 1;
                    }
                    draw_glyph(b' ', unsafe { COLUMN }, unsafe { ROW });
                }
            }
            b'\t' => {
                let next = (unsafe { COLUMN } / 4 + 1) * 4;

                while unsafe { COLUMN } < next {
                    write(b" ");
                }
            }
            _ => {
                if unsafe { COLUMN } >= columns() {
                    unsafe {
                        COLUMN = 0;
                        ROW += 1;
                    }
                }

                let column = unsafe { COLUMN };
                let row = unsafe { ROW };
                draw_glyph(byte, column, row);

                unsafe {
                    COLUMN += 1;
                }
            }
        }

        if unsafe { ROW } >= rows() {
            scroll();
            unsafe {
                ROW = rows() - 1;
            }
        }
    }
}
