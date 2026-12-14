// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Снимок экрана по Print Screen.
//!
//! Кадр читается из уже собранного буфера оболочки, поэтому на снимок
//! попадают все окна, док, меню и курсор. Результат сохраняется в BMP
//! (24 бита) в `~/Pictures`.

use crate::{push_decimal, push_text, Platform};

/// Максимальная ширина строки, которую умеет снять модуль.
const MAX_ROW: usize = 2048;
const BMP_HEADER: usize = 54;

static mut OUTPUT: *mut u8 = core::ptr::null_mut();
static mut OUTPUT_LEN: usize = 0;

static mut ROW: [u32; MAX_ROW] = [0; MAX_ROW];

fn row() -> &'static mut [u32; MAX_ROW] {
    unsafe { &mut *core::ptr::addr_of_mut!(ROW) }
}

fn output(platform: &mut dyn Platform, size: usize) -> Option<&'static mut [u8]> {
    unsafe {
        if OUTPUT_LEN < size {
            let buffer = platform.allocate_buffer(size)?;
            OUTPUT = buffer.as_mut_ptr();
            OUTPUT_LEN = buffer.len();
        }

        if OUTPUT.is_null() || OUTPUT_LEN < size {
            return None;
        }

        Some(core::slice::from_raw_parts_mut(OUTPUT, size))
    }
}

fn put_u16(out: &mut [u8], at: usize, value: u16) {
    out[at] = value as u8;
    out[at + 1] = (value >> 8) as u8;
}

fn put_u32(out: &mut [u8], at: usize, value: u32) {
    out[at] = value as u8;
    out[at + 1] = (value >> 8) as u8;
    out[at + 2] = (value >> 16) as u8;
    out[at + 3] = (value >> 24) as u8;
}

/// Делает снимок экрана и сохраняет его. Возвращает путь или ошибку.
pub fn capture(platform: &mut dyn Platform) -> Result<(), &'static [u8]> {
    let (width, height) = platform.screen_size();

    if width <= 0 || height <= 0 || width as usize > MAX_ROW {
        return Err(b"screenshot: unsupported screen size");
    }

    let width = width as usize;
    let height = height as usize;
    let stride = (width * 3 + 3) & !3;
    let image_size = stride * height;
    let size = BMP_HEADER + image_size;

    let file = output(platform, size).ok_or(&b"screenshot: no memory"[..])?;

    // Заголовок BMP.
    file[0] = b'B';
    file[1] = b'M';
    put_u32(file, 2, size as u32);
    put_u32(file, 6, 0);
    put_u32(file, 10, BMP_HEADER as u32);
    put_u32(file, 14, 40);
    put_u32(file, 18, width as u32);
    put_u32(file, 22, height as u32);
    put_u16(file, 26, 1);
    put_u16(file, 28, 24);
    put_u32(file, 30, 0);
    put_u32(file, 34, image_size as u32);
    put_u32(file, 38, 2835);
    put_u32(file, 42, 2835);
    put_u32(file, 46, 0);
    put_u32(file, 50, 0);

    let row = row();

    for y in 0..height {
        let source_y = height - 1 - y;
        platform.read_rect(0, source_y as i32, width as i32, 1, &mut row[..width]);

        let offset = BMP_HEADER + y * stride;
        for x in 0..width {
            let pixel = row[x];
            let at = offset + x * 3;
            file[at] = (pixel & 0xff) as u8;
            file[at + 1] = ((pixel >> 8) & 0xff) as u8;
            file[at + 2] = ((pixel >> 16) & 0xff) as u8;
        }
    }

    let (path, path_len) = build_path(platform)?;
    platform.save_binary_file(&path[..path_len], &file[..size])?;
    Ok(())
}

fn build_path(platform: &mut dyn Platform) -> Result<([u8; 512], usize), &'static [u8]> {
    let mut path = [0u8; 512];
    let mut length = platform.home_dir(&mut path);
    if length == 0 {
        path[0] = b'/';
        length = 1;
    }

    while length > 1 && path[length - 1] == b'/' {
        length -= 1;
    }

    length = push_text(&mut path, length, b"/Pictures");
    let _ = platform.create_directory(&path[..length]);

    // Ищем свободное имя screenshot_N.bmp.
    for number in 1u32..10000 {
        let mut candidate = [0u8; 512];
        let mut len = push_text(&mut candidate, 0, &path[..length]);
        len = push_text(&mut candidate, len, b"/screenshot_");
        len = push_decimal(&mut candidate, len, number);
        len = push_text(&mut candidate, len, b".bmp");

        if platform.file_size(&candidate[..len]).is_err() {
            return Ok((candidate, len));
        }
    }

    Err(b"screenshot: too many files")
}
