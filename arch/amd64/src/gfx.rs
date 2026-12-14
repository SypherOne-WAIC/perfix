// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Графические примитивы для pdesk.
//!
//! Консоль рисует текст напрямую в framebuffer, а pdesk нужны обычные
//! операции с цветом `0x00RRGGBB`: пиксели, прямоугольники, текст и
//! сохранение областей экрана под курсором. Состояние framebuffer здесь
//! своё, но указывает на ту же память, что и у консоли.

use crate::multiboot2::Framebuffer;

static mut FRAMEBUFFER: *mut u8 = core::ptr::null_mut();
/// Теневой буфер pdesk: рисуем сюда, на экран переносим по `present`.
static mut SHADOW: *mut u8 = core::ptr::null_mut();

/// Границы изменённой области теневого кадра (включительно).
static mut DIRTY_X0: usize = usize::MAX;
static mut DIRTY_Y0: usize = usize::MAX;
static mut DIRTY_X1: usize = 0;
static mut DIRTY_Y1: usize = 0;

fn mark_dirty(x: usize, y: usize) {
    unsafe {
        if x < DIRTY_X0 {
            DIRTY_X0 = x;
        }

        if y < DIRTY_Y0 {
            DIRTY_Y0 = y;
        }

        if x > DIRTY_X1 {
            DIRTY_X1 = x;
        }

        if y > DIRTY_Y1 {
            DIRTY_Y1 = y;
        }
    }
}

fn reset_dirty() {
    unsafe {
        DIRTY_X0 = usize::MAX;
        DIRTY_Y0 = usize::MAX;
        DIRTY_X1 = 0;
        DIRTY_Y1 = 0;
    }
}
static mut WIDTH: usize = 0;
static mut HEIGHT: usize = 0;
static mut PITCH: usize = 0;
static mut PIXEL_BYTES: usize = 4;

static mut RED_POSITION: u8 = 16;
static mut RED_SIZE: u8 = 8;
static mut GREEN_POSITION: u8 = 8;
static mut GREEN_SIZE: u8 = 8;
static mut BLUE_POSITION: u8 = 0;
static mut BLUE_SIZE: u8 = 8;

/// Инициализирует графику тем же framebuffer, что и консоль.
pub fn init(framebuffer: Option<Framebuffer>) {
    let Some(info) = framebuffer else {
        return;
    };

    let size = info.pitch as u64 * info.height as u64;

    if info.address == 0
        || info.address + size > 0x1_0000_0000
        || !matches!(info.bpp, 15 | 16 | 24 | 32)
        || info.kind != 1
    {
        return;
    }

    unsafe {
        FRAMEBUFFER = info.address as *mut u8;
        WIDTH = info.width as usize;
        HEIGHT = info.height as usize;
        PITCH = info.pitch as usize;
        PIXEL_BYTES = (info.bpp as usize + 7) / 8;
        RED_POSITION = info.red_position;
        RED_SIZE = info.red_size;
        GREEN_POSITION = info.green_position;
        GREEN_SIZE = info.green_size;
        BLUE_POSITION = info.blue_position;
        BLUE_SIZE = info.blue_size;
    }
}

pub fn available() -> bool {
    !unsafe { FRAMEBUFFER }.is_null()
}

pub fn framebuffer_address() -> u64 {
    unsafe { FRAMEBUFFER as u64 }
}

pub fn framebuffer_size() -> u64 {
    unsafe { PITCH as u64 * HEIGHT as u64 }
}

/// Начинает рисовать в теневой буфер (для pdesk).
pub fn begin_shadow(buffer: &'static mut [u8]) {
    unsafe {
        for byte in buffer.iter_mut() {
            *byte = 0;
        }

        SHADOW = buffer.as_mut_ptr();
        reset_dirty();
    }
}

pub fn end_shadow() {
    unsafe {
        SHADOW = core::ptr::null_mut();
    }
}

fn target() -> *mut u8 {
    unsafe {
        if SHADOW.is_null() {
            FRAMEBUFFER
        } else {
            SHADOW
        }
    }
}

pub fn framebuffer_bytes() -> usize {
    unsafe { PITCH * HEIGHT }
}

/// Переносит на экран только изменённую часть теневого кадра.
pub fn present() {
    unsafe {
        if SHADOW.is_null() || FRAMEBUFFER.is_null() || DIRTY_X0 == usize::MAX {
            return;
        }

        let x0 = DIRTY_X0;
        let y0 = DIRTY_Y0;
        let x1 = DIRTY_X1.min(WIDTH.saturating_sub(1));
        let y1 = DIRTY_Y1.min(HEIGHT.saturating_sub(1));
        let start = x0 * PIXEL_BYTES;
        let length = (x1 - x0 + 1) * PIXEL_BYTES;

        for y in y0..=y1 {
            let offset = y * PITCH;
            core::ptr::copy_nonoverlapping(
                SHADOW.add(offset + start),
                FRAMEBUFFER.add(offset + start),
                length,
            );
        }

        reset_dirty();
    }
}

pub fn width() -> usize {
    unsafe { WIDTH }
}

pub fn height() -> usize {
    unsafe { HEIGHT }
}

fn channel(value: u32, size: u8) -> u32 {
    if size == 0 {
        return 0;
    }

    value >> (8 - size).min(8)
}

/// Преобразует `0x00RRGGBB` в аппаратный формат framebuffer.
fn pack(color: u32) -> u32 {
    unsafe {
        let red = channel((color >> 16) & 0xff, RED_SIZE) << RED_POSITION;
        let green = channel((color >> 8) & 0xff, GREEN_SIZE) << GREEN_POSITION;
        let blue = channel(color & 0xff, BLUE_SIZE) << BLUE_POSITION;

        red | green | blue
    }
}

fn unpack(value: u32) -> u32 {
    unsafe {
        let red = (value >> RED_POSITION) & ((1u32 << RED_SIZE) - 1);
        let green = (value >> GREEN_POSITION) & ((1u32 << GREEN_SIZE) - 1);
        let blue = (value >> BLUE_POSITION) & ((1u32 << BLUE_SIZE) - 1);

        let red = if RED_SIZE == 0 {
            0
        } else {
            red * 255 / ((1u32 << RED_SIZE) - 1)
        };
        let green = if GREEN_SIZE == 0 {
            0
        } else {
            green * 255 / ((1u32 << GREEN_SIZE) - 1)
        };
        let blue = if BLUE_SIZE == 0 {
            0
        } else {
            blue * 255 / ((1u32 << BLUE_SIZE) - 1)
        };

        (red << 16) | (green << 8) | blue
    }
}

pub fn put_pixel(x: i32, y: i32, color: u32) {
    if x < 0 || y < 0 {
        return;
    }

    let (x, y) = (x as usize, y as usize);

    unsafe {
        if x >= WIDTH || y >= HEIGHT || FRAMEBUFFER.is_null() {
            return;
        }

        mark_dirty(x, y);

        let offset = y * PITCH + x * PIXEL_BYTES;
        let pointer = target().add(offset);
        let value = pack(color);

        match PIXEL_BYTES {
            2 => (pointer as *mut u16).write_volatile(value as u16),
            3 => {
                pointer.write_volatile(value as u8);
                pointer.add(1).write_volatile((value >> 8) as u8);
                pointer.add(2).write_volatile((value >> 16) as u8);
            }
            _ => (pointer as *mut u32).write_volatile(value),
        }
    }
}

pub fn get_pixel(x: i32, y: i32) -> u32 {
    if x < 0 || y < 0 {
        return 0;
    }

    let (x, y) = (x as usize, y as usize);

    unsafe {
        if x >= WIDTH || y >= HEIGHT || FRAMEBUFFER.is_null() {
            return 0;
        }

        let offset = y * PITCH + x * PIXEL_BYTES;
        let pointer = target().add(offset);

        let value = match PIXEL_BYTES {
            2 => (pointer as *const u16).read_volatile() as u32,
            3 => {
                pointer.read_volatile() as u32
                    | ((pointer.add(1).read_volatile() as u32) << 8)
                    | ((pointer.add(2).read_volatile() as u32) << 16)
            }
            _ => (pointer as *const u32).read_volatile(),
        };

        unpack(value)
    }
}

fn mark_rect(x: i32, y: i32, width: i32, height: i32) {
    if x < 0 || y < 0 || width <= 0 || height <= 0 {
        return;
    }

    let x1 = (x as usize + width as usize - 1).min(unsafe { WIDTH.saturating_sub(1) });
    let y1 = (y as usize + height as usize - 1).min(unsafe { HEIGHT.saturating_sub(1) });

    mark_dirty(x as usize, y as usize);
    mark_dirty(x1, y1);
}

fn clip_rect(x: i32, y: i32, width: i32, height: i32) -> Option<(usize, usize, usize, usize)> {
    if width <= 0 || height <= 0 {
        return None;
    }

    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x as i64 + width as i64).min(unsafe { WIDTH as i64 }) as usize;
    let y1 = (y as i64 + height as i64).min(unsafe { HEIGHT as i64 }) as usize;

    if x0 >= x1 || y0 >= y1 {
        return None;
    }

    Some((x0, y0, x1, y1))
}

pub fn fill_rect(x: i32, y: i32, width: i32, height: i32, color: u32) {
    let Some((x0, y0, x1, y1)) = clip_rect(x, y, width, height) else {
        return;
    };

    mark_rect(x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32);

    unsafe {
        if PIXEL_BYTES == 4 && !target().is_null() {
            let value = pack(color);
            let span = x1 - x0;

            for row in y0..y1 {
                let pointer = target().add(row * PITCH + x0 * 4) as *mut u32;
                let slice = core::slice::from_raw_parts_mut(pointer, span);
                slice.fill(value);
            }

            return;
        }
    }

    for row in y0..y1 {
        for column in x0..x1 {
            put_pixel(column as i32, row as i32, color);
        }
    }
}

pub fn draw_rect(x: i32, y: i32, width: i32, height: i32, color: u32) {
    if width <= 0 || height <= 0 {
        return;
    }

    for column in 0..width {
        put_pixel(x + column, y, color);
        put_pixel(x + column, y + height - 1, color);
    }

    for row in 0..height {
        put_pixel(x, y + row, color);
        put_pixel(x + width - 1, y + row, color);
    }
}

#[path = "../../../kernel/src/font_8x16.rs"]
mod font_8x16;

pub fn draw_text(x: i32, y: i32, text: &[u8], foreground: u32, background: u32) {
    for (index, &byte) in text.iter().enumerate() {
        let glyph = font_8x16::GLYPHS[byte as usize];
        let origin_x = x + index as i32 * 8;

        for (line, bits) in glyph.iter().enumerate() {
            for pixel in 0..8 {
                let color = if bits & (0x80 >> pixel) != 0 {
                    foreground
                } else {
                    background
                };

                put_pixel(origin_x + pixel as i32, y + line as i32, color);
            }
        }
    }
}

/// Совпадает ли порядок каналов с 0x00RRGGBB (тогда pack/unpack — no-op).
fn native_format() -> bool {
    unsafe {
        RED_SIZE == 8
            && GREEN_SIZE == 8
            && BLUE_SIZE == 8
            && RED_POSITION == 16
            && GREEN_POSITION == 8
            && BLUE_POSITION == 0
    }
}

pub fn read_rect(x: i32, y: i32, width: i32, height: i32, out: &mut [u32]) {
    let Some((x0, y0, x1, y1)) = clip_rect(x, y, width, height) else {
        return;
    };

    let span = x1 - x0;

    unsafe {
        if PIXEL_BYTES == 4 && !target().is_null() && native_format() {
            for (row, y) in (y0..y1).enumerate() {
                let pointer = target().add(y * PITCH + x0 * 4) as *const u32;
                let slice = core::slice::from_raw_parts(pointer, span);
                let start = row * width as usize;
                let count = span.min(out.len().saturating_sub(start));

                if count > 0 {
                    out[start..start + count].copy_from_slice(&slice[..count]);
                }
            }

            return;
        }

        if PIXEL_BYTES == 4 && !target().is_null() {
            for (row, y) in (y0..y1).enumerate() {
                let pointer = target().add(y * PITCH + x0 * 4) as *const u32;
                let slice = core::slice::from_raw_parts(pointer, span);

                for (column, &value) in slice.iter().enumerate() {
                    let index = row * width as usize + column;

                    if index < out.len() {
                        out[index] = unpack(value);
                    }
                }
            }

            return;
        }
    }

    for row in 0..height {
        for column in 0..width {
            let index = (row * width + column) as usize;

            if index < out.len() {
                out[index] = get_pixel(x + column, y + row);
            }
        }
    }
}

pub fn write_rect(x: i32, y: i32, width: i32, height: i32, data: &[u32]) {
    let Some((x0, y0, x1, y1)) = clip_rect(x, y, width, height) else {
        return;
    };

    let span = x1 - x0;
    mark_rect(x0 as i32, y0 as i32, span as i32, (y1 - y0) as i32);

    unsafe {
        if PIXEL_BYTES == 4 && !target().is_null() && native_format() {
            for (row, y) in (y0..y1).enumerate() {
                let pointer = target().add(y * PITCH + x0 * 4) as *mut u32;
                let slice = core::slice::from_raw_parts_mut(pointer, span);
                let start = row * width as usize;
                let count = span.min(data.len().saturating_sub(start));

                if count > 0 {
                    slice[..count].copy_from_slice(&data[start..start + count]);
                }
            }

            return;
        }

        if PIXEL_BYTES == 4 && !target().is_null() {
            for (row, y) in (y0..y1).enumerate() {
                let pointer = target().add(y * PITCH + x0 * 4) as *mut u32;
                let slice = core::slice::from_raw_parts_mut(pointer, span);

                for (column, value) in slice.iter_mut().enumerate() {
                    let index = row * width as usize + column;

                    if index < data.len() {
                        *value = pack(data[index]);
                    }
                }
            }

            return;
        }
    }

    for row in 0..height {
        for column in 0..width {
            let index = (row * width + column) as usize;

            if index < data.len() {
                put_pixel(x + column, y + row, data[index]);
            }
        }
    }
}
