// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Совместимость с API `kernel/src/vga.rs`.
//!
//! Оболочка, `tedit` и другие модули 32-битного ядра рисуют по абсолютным
//! строкам и колонкам. Чтобы их вывод не накладывался на консольный
//! курсор, здесь поддерживается виртуальная текстовая сетка: `print_at`
//! пишет в неё и сразу отрисовывает знакоместо, а прокрутка сдвигает
//! сетку и перерисовывает экран.

use crate::console;

pub const MAX_WIDTH: usize = 240;
const MAX_ROWS: usize = 67;
pub const COLOR_NORMAL: u8 = 0x0f;
pub const COLOR_INVERSE: u8 = 0x70;

static mut GRID: [u8; MAX_WIDTH * MAX_ROWS] = [b' '; MAX_WIDTH * MAX_ROWS];
static mut GRID_READY: bool = false;

fn ensure_grid() {
    if unsafe { GRID_READY } {
        return;
    }

    let grid = core::ptr::addr_of_mut!(GRID).cast::<u8>();

    for index in 0..MAX_WIDTH * MAX_ROWS {
        unsafe {
            grid.add(index).write(b' ');
        }
    }

    unsafe {
        GRID_READY = true;
    }
}

fn grid_clear() {
    ensure_grid();

    let grid = core::ptr::addr_of_mut!(GRID).cast::<u8>();

    for index in 0..MAX_WIDTH * MAX_ROWS {
        unsafe {
            grid.add(index).write(b' ');
        }
    }
}

fn grid_redraw() {
    let rows = console::rows();
    let columns = console::columns();

    for row in 0..rows.min(MAX_ROWS) {
        for column in 0..columns.min(MAX_WIDTH) {
            let byte = unsafe { GRID[row * MAX_WIDTH + column] };
            console::draw_cell(row, column, byte);
        }
    }
}

pub fn width() -> usize {
    console::columns()
}

pub fn height() -> usize {
    console::rows()
}

pub fn print_at(row: usize, column: usize, text: &[u8]) {
    if console::is_capturing() {
        console::print_at(row, column, text);
        return;
    }

    ensure_grid();

    for (index, &byte) in text.iter().enumerate() {
        let column = column + index;

        if row >= MAX_ROWS || column >= MAX_WIDTH {
            break;
        }

        unsafe {
            GRID[row * MAX_WIDTH + column] = byte;
        }

        console::draw_cell(row, column, byte);
    }

    console::mirror_at(row, text);
}

pub fn print_at_color(row: usize, column: usize, text: &[u8], _color: u8) {
    print_at(row, column, text);
}

pub fn fill_row(row: usize) {
    if console::is_capturing() {
        return;
    }

    ensure_grid();

    if row >= MAX_ROWS {
        return;
    }

    for column in 0..console::columns().min(MAX_WIDTH) {
        unsafe {
            GRID[row * MAX_WIDTH + column] = b' ';
        }
        console::draw_cell(row, column, b' ');
    }
}

pub fn write_row(row: usize, text: &[u8], color: u8) {
    fill_row(row);
    print_at(row, 0, text);
    let _ = color;
}

pub fn clear_screen() {
    if console::is_capturing() {
        return;
    }

    grid_clear();
    console::clear();
}

pub fn hide_cursor() {}

pub fn set_cursor(row: usize, column: usize) {
    console::set_position(row, column);
}

/// Обновляет ячейку сетки без перерисовки (консоль уже нарисовала).
pub(crate) fn sync_cell(row: usize, column: usize, byte: u8) {
    ensure_grid();

    if row < MAX_ROWS && column < MAX_WIDTH {
        unsafe {
            GRID[row * MAX_WIDTH + column] = byte;
        }
    }
}

/// Сдвигает сетку вверх вместе с прокруткой консоли.
pub(crate) fn sync_shift(lines: usize) {
    ensure_grid();

    if lines == 0 || lines >= MAX_ROWS {
        grid_clear();
        return;
    }

    for row in 0..MAX_ROWS - lines {
        for column in 0..MAX_WIDTH {
            unsafe {
                GRID[row * MAX_WIDTH + column] =
                    GRID[(row + lines) * MAX_WIDTH + column];
            }
        }
    }

    for row in MAX_ROWS - lines..MAX_ROWS {
        for column in 0..MAX_WIDTH {
            unsafe {
                GRID[row * MAX_WIDTH + column] = b' ';
            }
        }
    }
}

pub(crate) fn sync_clear() {
    grid_clear();
}

pub fn is_capturing() -> bool {
    console::is_capturing()
}

pub fn scroll_screen() {
    scroll_screen_lines(1);
}

pub fn scroll_screen_lines(lines: usize) {
    if console::is_capturing() || lines == 0 {
        return;
    }


    ensure_grid();

    let rows = console::rows().min(MAX_ROWS);

    if lines >= rows {
        grid_clear();
    } else {
        for row in 0..rows - lines {
            for column in 0..MAX_WIDTH {
                unsafe {
                    GRID[row * MAX_WIDTH + column] =
                        GRID[(row + lines) * MAX_WIDTH + column];
                }
            }
        }

        for row in rows - lines..rows {
            for column in 0..MAX_WIDTH {
                unsafe {
                    GRID[row * MAX_WIDTH + column] = b' ';
                }
            }
        }
    }

    console::clear();
    grid_redraw();
}

pub fn is_graphics() -> bool {
    console::is_graphics()
}

pub fn pixel_width() -> usize {
    console::columns() * 8
}

pub fn pixel_height() -> usize {
    console::rows() * 16
}

pub fn bits_per_pixel() -> usize {
    console::bits_per_pixel()
}

pub fn print_charset(row: usize) -> usize {
    print_at(row, 0, b"charset: CP866 glyphs are used by the framebuffer console");
    1
}

pub fn scroll_screen_lines_reset() {}
