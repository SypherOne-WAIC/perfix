// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Консоль amd64-порта: VGA-текст или линейный framebuffer.
//!
//! В текстовом режиме используется память 0xB8000, в графическом —
//! framebuffer из Multiboot 2 и шрифт `font_8x16` (тот же, что в
//! 32-битном ядре). Вывод всегда дублируется в COM1.

use core::fmt::{self, Write};

use crate::multiboot2::Framebuffer;
use crate::serial;

#[path = "../../../kernel/src/font_8x16.rs"]
mod font_8x16;

const VGA_BUFFER: *mut u8 = 0xb8000 as *mut u8;
const TEXT_WIDTH: usize = 80;
const TEXT_HEIGHT: usize = 25;
const TEXT_ATTRIBUTE: u8 = 0x0f;

const GLYPH_WIDTH: usize = 8;
const GLYPH_HEIGHT: usize = 16;

static mut GRAPHICS: bool = false;
static mut ROW: usize = 0;
static mut COLUMN: usize = 0;
static mut CURSOR: Option<(usize, usize)> = None;

/// Буфер захвата вывода для pterm. Пока он не пуст, консоль не рисует,
/// а складывает текст сюда.
static mut CAPTURE: *mut u8 = core::ptr::null_mut();
static mut CAPTURE_LENGTH: usize = 0;
static mut CAPTURE_CAPACITY: usize = 0;
static mut CAPTURE_SAVED: Option<(usize, usize)> = None;
static mut SERIAL_ROW: usize = usize::MAX;
/// Пока pdesk активен, вывод SDK-программ не должен попадать на экран.
static mut SUPPRESSED: bool = false;
/// Приёмник вывода интерактивной программы для pterm.
static mut STREAM: Option<fn(&[u8])> = None;
static mut CAPTURE_AT_LINE_START: bool = true;
static mut CAPTURE_ROW: usize = usize::MAX;
static mut CAPTURE_COLUMN: usize = 0;

static mut FRAMEBUFFER: *mut u8 = core::ptr::null_mut();
static mut WIDTH: usize = TEXT_WIDTH;
static mut HEIGHT: usize = TEXT_HEIGHT;
static mut PITCH: usize = 0;
static mut PIXEL_BYTES: usize = 4;
static mut FOREGROUND: u32 = 0xffff_ffff;
static mut BACKGROUND: u32 = 0;

/// Инициализирует консоль. `framebuffer` — данные Multiboot 2.
pub fn init(framebuffer: Option<Framebuffer>) {
    let mut graphics = false;

    if let Some(info) = framebuffer {
        // Тождественно отображены только первые 4 ГиБ: framebuffer выше
        // этого адреса сейчас недоступен.
        let size = info.pitch as u64 * info.height as u64;
        let mapped = info.address != 0
            && info.address + size <= 0x1_0000_0000
            && matches!(info.bpp, 15 | 16 | 24 | 32)
            && info.kind == 1
            && info.width >= GLYPH_WIDTH as u32
            && info.height >= GLYPH_HEIGHT as u32;

        if mapped {
            unsafe {
                FRAMEBUFFER = info.address as *mut u8;
                WIDTH = info.width as usize;
                HEIGHT = info.height as usize;
                PITCH = info.pitch as usize;
                PIXEL_BYTES = (info.bpp as usize + 7) / 8;

                let red_mask = ((1u64 << info.red_size) - 1) as u32;
                let green_mask = ((1u64 << info.green_size) - 1) as u32;
                let blue_mask = ((1u64 << info.blue_size) - 1) as u32;

                FOREGROUND = (red_mask << info.red_position)
                    | (green_mask << info.green_position)
                    | (blue_mask << info.blue_position);
                BACKGROUND = 0;
            }

            graphics = true;
        }
    }

    unsafe {
        GRAPHICS = graphics;
        ROW = 0;
        COLUMN = 0;
        CURSOR = None;
    }

    clear();
}

pub fn bits_per_pixel() -> usize {
    unsafe { PIXEL_BYTES * 8 }
}

pub fn is_graphics() -> bool {
    unsafe { GRAPHICS }
}

pub fn is_capturing() -> bool {
    capturing()
}

/// Устанавливает приёмник вывода интерактивной программы.
pub fn set_stream(stream: Option<fn(&[u8])>) {
    unsafe {
        STREAM = stream;
    }
}

/// Подавляет рисование консоли на время работы pdesk (serial остаётся).
pub fn set_suppressed(value: bool) {
    unsafe {
        SUPPRESSED = value;
    }
}

fn suppressed() -> bool {
    unsafe { SUPPRESSED && !capturing() }
}

fn capturing() -> bool {
    !unsafe { CAPTURE }.is_null()
}

fn capture_push(byte: u8) {
    unsafe {
        if CAPTURE_LENGTH < CAPTURE_CAPACITY {
            CAPTURE.add(CAPTURE_LENGTH).write(byte);
            CAPTURE_LENGTH += 1;
        }
    }
}

/// Начинает захват вывода консоли в `buffer`.
pub fn begin_capture(buffer: &mut [u8]) {
    unsafe {
        CAPTURE = buffer.as_mut_ptr();
        CAPTURE_CAPACITY = buffer.len();
        CAPTURE_LENGTH = 0;
        CAPTURE_AT_LINE_START = true;
        CAPTURE_ROW = usize::MAX;
        CAPTURE_COLUMN = 0;
        CAPTURE_SAVED = Some((ROW, COLUMN));
        ROW = 0;
        COLUMN = 0;
    }
}

/// Завершает захват и возвращает длину вывода.
pub fn end_capture() -> usize {
    let length = unsafe { CAPTURE_LENGTH };

    unsafe {
        CAPTURE = core::ptr::null_mut();
        CAPTURE_CAPACITY = 0;
        CAPTURE_AT_LINE_START = true;

        if let Some((row, column)) = CAPTURE_SAVED {
            ROW = row;
            COLUMN = column;
            CAPTURE_SAVED = None;
        }
    }

    length
}

/// Текущая позиция курсора в знакоместах.
pub fn position() -> (usize, usize) {
    if capturing() {
        return (0, 0);
    }

    unsafe { (ROW, COLUMN) }
}

/// Перемещает курсор в заданную позицию.
pub fn set_position(row: usize, column: usize) {
    if capturing() {
        return;
    }

    let row = row.min(rows().saturating_sub(1));
    let column = column.min(columns().saturating_sub(1));

    if unsafe { GRAPHICS } {
        erase_cursor();

        unsafe {
            ROW = row;
            COLUMN = column;
        }

        draw_cursor();
    } else {
        unsafe {
            ROW = row;
            COLUMN = column;
        }

        update_text_cursor();
    }
}

/// Рисует текст в заданной позиции, не меняя положение курсора.
///
/// Нужно переиспользуемым модулям ядра, которые печатают через
/// `crate::vga::print_at`.
pub fn print_at(row: usize, column: usize, text: &[u8]) {
    if suppressed() {
        mirror_at(row, text);
        return;
    }

    if capturing() {
        // Абсолютная позиция превращается в строки текста: смена row
        // всегда начинает новую строку, а в пределах одной строки
        // сегменты (имя файла после метки и т. п.) склеиваются.
        if unsafe { CAPTURE_ROW } != row {
            if unsafe { CAPTURE_ROW } != usize::MAX {
                capture_push(b'\n');
            }

            unsafe {
                CAPTURE_ROW = row;
                CAPTURE_COLUMN = 0;
                CAPTURE_AT_LINE_START = true;
            }
        }

        if column == 0 && !unsafe { CAPTURE_AT_LINE_START } {
            capture_push(b'\n');
            unsafe {
                CAPTURE_COLUMN = 0;
            }
        }

        // Сохраняем отступы: иначе колонки склеиваются и текст в pterm
        // наезжает на логотип или на метки строк.
        let current = unsafe { CAPTURE_COLUMN };

        if column > current {
            for _ in current..column {
                capture_push(b' ');
            }
        }

        for &byte in text {
            capture_push(byte);
        }

        unsafe {
            CAPTURE_COLUMN = column + text.len();
            CAPTURE_AT_LINE_START = false;
        }

        return;
    }

    if row >= rows() {
        return;
    }

    // В serial выводим построчно: абсолютные строки иначе склеиваются.
    if unsafe { SERIAL_ROW } != row {
        serial::write_byte(b'\n');
        unsafe {
            SERIAL_ROW = row;
        }
    }

    let mut column = column;

    for &byte in text {
        if column >= columns() {
            break;
        }

        if byte >= 0x20 {
            if unsafe { GRAPHICS } {
                draw_glyph(byte, column, row);
            } else {
                let offset = (row * TEXT_WIDTH + column) * 2;

                unsafe {
                    VGA_BUFFER.add(offset).write_volatile(byte);
                    VGA_BUFFER.add(offset + 1).write_volatile(TEXT_ATTRIBUTE);
                }
            }
        }

        serial::write_byte(byte);
        column += 1;
    }
}

/// Дублирует абсолютную строку в serial (для логов и тестов).
pub fn mirror_at(row: usize, text: &[u8]) {
    if unsafe { SERIAL_ROW } != row {
        serial::write_byte(b'\n');
        unsafe {
            SERIAL_ROW = row;
        }
    }

    for &byte in text {
        serial::write_byte(byte);
    }
}

/// Рисует один символ в абсолютной позиции, не меняя курсор.
pub fn draw_cell(row: usize, column: usize, byte: u8) {
    if row >= rows() || column >= columns() {
        return;
    }

    put_cell(column, row, byte);

    if unsafe { GRAPHICS } {
        draw_glyph(byte, column, row);
    } else {
        let offset = (row * TEXT_WIDTH + column) * 2;

        unsafe {
            VGA_BUFFER.add(offset).write_volatile(byte);
            VGA_BUFFER.add(offset + 1).write_volatile(TEXT_ATTRIBUTE);
        }
    }
}

/// Заполняет строку пробелами фона.
pub fn fill_row(row: usize) {
    if capturing() || row >= rows() {
        return;
    }

    if unsafe { GRAPHICS } {
        fill_rect(
            0,
            row * GLYPH_HEIGHT,
            unsafe { WIDTH },
            GLYPH_HEIGHT,
            unsafe { BACKGROUND },
        );
    } else {
        for column in 0..TEXT_WIDTH {
            let offset = (row * TEXT_WIDTH + column) * 2;

            unsafe {
                VGA_BUFFER.add(offset).write_volatile(b' ');
                VGA_BUFFER.add(offset + 1).write_volatile(TEXT_ATTRIBUTE);
            }
        }
    }
}

fn text_width() -> usize {
    TEXT_WIDTH
}

fn text_height() -> usize {
    TEXT_HEIGHT
}

pub fn columns() -> usize {
    if unsafe { GRAPHICS } {
        unsafe { WIDTH / GLYPH_WIDTH }
    } else {
        text_width()
    }
}

pub fn rows() -> usize {
    if unsafe { GRAPHICS } {
        unsafe { HEIGHT / GLYPH_HEIGHT }
    } else {
        text_height()
    }
}

pub fn clear() {
    if capturing() {
        return;
    }

    unsafe {
        ROW = 0;
        COLUMN = 0;
        CURSOR = None;
    }

    if unsafe { GRAPHICS } {
        fill_rect(0, 0, unsafe { WIDTH }, unsafe { HEIGHT }, unsafe { BACKGROUND });
    } else {
        for cell in 0..TEXT_WIDTH * TEXT_HEIGHT {
            unsafe {
                VGA_BUFFER.add(cell * 2).write_volatile(b' ');
                VGA_BUFFER.add(cell * 2 + 1).write_volatile(TEXT_ATTRIBUTE);
            }
        }
    }

    update_text_cursor();
}

fn put_pixel(x: usize, y: usize, color: u32) {
    unsafe {
        if x >= WIDTH || y >= HEIGHT {
            return;
        }

        let offset = y * PITCH + x * PIXEL_BYTES;
        let pointer = FRAMEBUFFER.add(offset);

        match PIXEL_BYTES {
            2 => (pointer as *mut u16).write_volatile(color as u16),
            3 => {
                pointer.write_volatile(color as u8);
                pointer.add(1).write_volatile((color >> 8) as u8);
                pointer.add(2).write_volatile((color >> 16) as u8);
            }
            _ => (pointer as *mut u32).write_volatile(color),
        }
    }
}

fn fill_rect(x: usize, y: usize, width: usize, height: usize, color: u32) {
    for row in 0..height {
        for column in 0..width {
            put_pixel(x + column, y + row, color);
        }
    }
}

const CELL_MAX_WIDTH: usize = 240;
const CELL_MAX_ROWS: usize = 67;

static mut CELLS: [u8; CELL_MAX_WIDTH * CELL_MAX_ROWS] =
    [b' '; CELL_MAX_WIDTH * CELL_MAX_ROWS];

fn cell_slot(column: usize, row: usize) -> usize {
    row * CELL_MAX_WIDTH + column
}

fn put_cell(column: usize, row: usize, byte: u8) {
    if column < CELL_MAX_WIDTH && row < CELL_MAX_ROWS {
        unsafe {
            CELLS[cell_slot(column, row)] = byte;
        }
    }
}

fn get_cell(column: usize, row: usize) -> u8 {
    if column < CELL_MAX_WIDTH && row < CELL_MAX_ROWS {
        unsafe { CELLS[cell_slot(column, row)] }
    } else {
        b' '
    }
}

fn draw_glyph(byte: u8, column: usize, row: usize) {
    put_cell(column, row, byte);
    let glyph = font_8x16::GLYPHS[byte as usize];
    let origin_x = column * GLYPH_WIDTH;
    let origin_y = row * GLYPH_HEIGHT;

    for (line, bits) in glyph.iter().enumerate() {
        for pixel in 0..GLYPH_WIDTH {
            let color = if bits & (0x80 >> pixel) != 0 {
                unsafe { FOREGROUND }
            } else {
                unsafe { BACKGROUND }
            };

            put_pixel(origin_x + pixel, origin_y + line, color);
        }
    }
}

fn erase_cell(column: usize, row: usize) {
    put_cell(column, row, b' ');
    fill_rect(
        column * GLYPH_WIDTH,
        row * GLYPH_HEIGHT,
        GLYPH_WIDTH,
        GLYPH_HEIGHT,
        unsafe { BACKGROUND },
    );
}

fn erase_cursor() {
    if let Some((row, column)) = unsafe { CURSOR } {
        let byte = get_cell(column, row);

        if byte == b' ' || byte == 0 {
            erase_cell(column, row);
        } else {
            // В ячейке под курсором есть символ: возвращаем его,
            // иначе стирание курсора съедало первую букву строки.
            draw_glyph(byte, column, row);
        }
    }

    unsafe {
        CURSOR = None;
    }
}

fn draw_cursor() {
    let column = unsafe { COLUMN };
    let row = unsafe { ROW };

    fill_rect(
        column * GLYPH_WIDTH,
        row * GLYPH_HEIGHT + GLYPH_HEIGHT - 2,
        GLYPH_WIDTH,
        2,
        unsafe { FOREGROUND },
    );

    unsafe {
        CURSOR = Some((row, column));
    }
}

fn scroll_graphics() {
    unsafe {
        for row in 1..rows() {
            for column in 0..columns() {
                let byte = CELLS[cell_slot(column, row)];
                CELLS[cell_slot(column, row - 1)] = byte;
            }
        }

        for column in 0..columns() {
            CELLS[cell_slot(column, rows() - 1)] = b' ';
        }

        crate::vga::sync_shift(1);

        let line_bytes = PITCH;
        let region = line_bytes * (HEIGHT - GLYPH_HEIGHT);

        // Сдвиг вверх: копируем построчно вперёд, перекрытия нет.
        core::ptr::copy_nonoverlapping(
            FRAMEBUFFER.add(line_bytes * GLYPH_HEIGHT),
            FRAMEBUFFER,
            region,
        );

        fill_rect(
            0,
            HEIGHT - GLYPH_HEIGHT,
            WIDTH,
            GLYPH_HEIGHT,
            BACKGROUND,
        );
    }
}

static mut ESC_STATE: u8 = 0;
static mut ESC_PARAM: [u8; 16] = [0; 16];
static mut ESC_LENGTH: usize = 0;

fn clear_row_from(column: usize, row: usize) {
    for cell in column..columns() {
        erase_cell(cell, row);
    }
}

fn clear_row_to(column: usize, row: usize) {
    for cell in 0..=column.min(columns()-1) {
        erase_cell(cell, row);
    }
}

fn clear_screen_from(column: usize, row: usize) {
    clear_row_from(column, row);

    for line in row + 1..rows() {
        for cell in 0..columns() {
            erase_cell(cell, line);
        }
    }
}

fn clear_all() {
    for line in 0..rows() {
        for cell in 0..columns() {
            erase_cell(cell, line);
        }
    }
}

fn escape_numbers(count: &mut [usize; 4]) -> usize {
    let mut used = 0usize;
    let mut value = 0usize;
    let mut has_value = false;

    for index in 0..unsafe { ESC_LENGTH } {
        let byte = unsafe { ESC_PARAM[index] };

        if byte.is_ascii_digit() {
            value = value * 10 + (byte - b'0') as usize;
            has_value = true;
        } else if byte == b';' {
            if used < count.len() {
                count[used] = if has_value { value } else { 0 };
                used += 1;
            }

            value = 0;
            has_value = false;
        }
    }

    if used < count.len() && has_value {
        count[used] = value;
        used += 1;
    }

    used
}

/// Возвращает true, если байт относится к ESC-последовательности.
fn handle_escape(byte: u8) -> bool {
    unsafe {
        match ESC_STATE {
            0 => {
                if byte == 0x1b {
                    ESC_STATE = 1;
                    true
                } else {
                    false
                }
            }
            1 => {
                if byte == b'[' {
                    ESC_STATE = 2;
                    ESC_LENGTH = 0;
                } else {
                    ESC_STATE = 0;
                }

                true
            }
            _ => {
                if (0x30..=0x3f).contains(&byte) || byte == b';' {
                    if ESC_LENGTH < 16 {
                        ESC_PARAM[ESC_LENGTH] = byte;
                        ESC_LENGTH += 1;
                    }
                } else if (0x40..=0x7e).contains(&byte) {
                    ESC_STATE = 0;

                    let mut numbers = [0usize; 4];
                    let used = escape_numbers(&mut numbers);
                    let first = if used > 0 { numbers[0] } else { 0 };

                    match byte {
                        b'K' => match first {
                            1 => clear_row_to(COLUMN, ROW),
                            2 => {
                                for cell in 0..columns() {
                                    erase_cell(cell, ROW);
                                }
                            }
                            _ => clear_row_from(COLUMN, ROW),
                        },
                        b'J' => match first {
                            2 => {
                                clear_all();
                                ROW = 0;
                                COLUMN = 0;
                            }
                            _ => clear_screen_from(COLUMN, ROW),
                        },
                        b'H' | b'f' => {
                            let row = if used > 0 { numbers[0] } else { 1 };
                            let column = if used > 1 { numbers[1] } else { 1 };

                            ROW = row.saturating_sub(1).min(rows() - 1);
                            COLUMN = column.saturating_sub(1).min(columns() - 1);
                        }
                        b'A' => ROW = ROW.saturating_sub(first.max(1)),
                        b'B' => ROW = (ROW + first.max(1)).min(rows() - 1),
                        b'C' => COLUMN = (COLUMN + first.max(1)).min(columns() - 1),
                        b'D' => COLUMN = COLUMN.saturating_sub(first.max(1)),
                        _ => {}
                    }
                }

                true
            }
        }
    }
}

fn graphics_newline() {
    erase_cursor();
    unsafe {
        COLUMN = 0;
        ROW += 1;
    }

    if unsafe { ROW } >= rows() {
        scroll_graphics();
        unsafe {
            ROW = rows() - 1;
        }
    }
}

fn graphics_put_byte(byte: u8) {
    erase_cursor();

    if handle_escape(byte) {
        return;
    }

    match byte {
        b'\n' => graphics_newline(),
        b'\r' => unsafe {
            COLUMN = 0;
        },
        b'\t' => {
            let next = (unsafe { COLUMN } / 4 + 1) * 4;

            while unsafe { COLUMN } < next && unsafe { COLUMN } < columns() {
                graphics_put_byte(b' ');
            }
        }
        0x08 => {
            if unsafe { COLUMN } > 0 {
                unsafe {
                    COLUMN -= 1;
                }

                erase_cell(unsafe { COLUMN }, unsafe { ROW });
            }
        }
        _ => {
            if unsafe { COLUMN } >= columns() {
                graphics_newline();
            }

            let column = unsafe { COLUMN };
            let row = unsafe { ROW };

            draw_glyph(byte, column, row);
            crate::vga::sync_cell(row, column, byte);

            unsafe {
                COLUMN += 1;
            }
        }
    }
}

fn text_newline() {
    unsafe {
        COLUMN = 0;
        ROW += 1;
    }

    if unsafe { ROW } >= text_height() {
        text_scroll();
        unsafe {
            ROW = text_height() - 1;
        }
    }
}

fn text_scroll() {
    for row in 1..TEXT_HEIGHT {
        for column in 0..TEXT_WIDTH * 2 {
            let source = row * TEXT_WIDTH * 2 + column;
            let value = unsafe { VGA_BUFFER.add(source).read_volatile() };

            unsafe {
                VGA_BUFFER
                    .add((row - 1) * TEXT_WIDTH * 2 + column)
                    .write_volatile(value);
            }
        }
    }

    let last = (TEXT_HEIGHT - 1) * TEXT_WIDTH * 2;

    for cell in 0..TEXT_WIDTH {
        unsafe {
            VGA_BUFFER.add(last + cell * 2).write_volatile(b' ');
            VGA_BUFFER.add(last + cell * 2 + 1).write_volatile(TEXT_ATTRIBUTE);
        }
    }
}

fn text_put_byte(byte: u8) {
    match byte {
        b'\n' => text_newline(),
        b'\r' => unsafe {
            COLUMN = 0;
        },
        b'\t' => {
            let next = (unsafe { COLUMN } / 4 + 1) * 4;

            while unsafe { COLUMN } < next && unsafe { COLUMN } < text_width() {
                text_put_byte(b' ');
            }
        }
        0x08 => {
            if unsafe { COLUMN } > 0 {
                unsafe {
                    COLUMN -= 1;
                }
            }
        }
        _ => {
            if unsafe { COLUMN } >= text_width() {
                text_newline();
            }

            let offset = (unsafe { ROW } * TEXT_WIDTH + unsafe { COLUMN }) * 2;

            unsafe {
                VGA_BUFFER.add(offset).write_volatile(byte);
                VGA_BUFFER.add(offset + 1).write_volatile(TEXT_ATTRIBUTE);
                COLUMN += 1;
            }
        }
    }

    update_text_cursor();
}

/// Курсор VGA через порты CRTC (только текстовый режим).
fn update_text_cursor() {
    if unsafe { GRAPHICS } {
        return;
    }

    let position = unsafe { ROW * TEXT_WIDTH + COLUMN } as u16;

    unsafe {
        crate::port::outb(0x3d4, 0x0f);
        crate::port::outb(0x3d5, position as u8);
        crate::port::outb(0x3d4, 0x0e);
        crate::port::outb(0x3d5, (position >> 8) as u8);
    }
}

fn put_byte(byte: u8) {
    if let Some(stream) = unsafe { STREAM } {
        serial::write_byte(byte);
        stream(&[byte]);
        return;
    }

    if suppressed() {
        serial::write_byte(byte);
        return;
    }

    if capturing() {
        capture_push(byte);
        return;
    }

    if unsafe { GRAPHICS } {
        graphics_put_byte(byte);
    } else {
        text_put_byte(byte);
    }

    serial::write_byte(byte);
}

struct Writer;

impl Write for Writer {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            put_byte(byte);
        }

        Ok(())
    }
}

/// Выводит байты как есть (используется write-сисколлом программ).
pub fn write_bytes(bytes: &[u8]) {
    for &byte in bytes {
        put_byte(byte);
    }
}

/// Печатает строку одновременно на экран и в COM1.
pub fn print(arguments: fmt::Arguments) {
    let _ = Writer.write_fmt(arguments);
}

/// Макрос для печати в консоль ядра.
#[macro_export]
macro_rules! kprint {
    ($($argument:tt)*) => {
        $crate::console::print(format_args!($($argument)*))
    };
}

/// Печать с переводом строки.
#[macro_export]
macro_rules! kprintln {
    () => {
        $crate::console::print(format_args!("\n"))
    };
    ($($argument:tt)*) => {
        $crate::console::print(format_args!("{}\n", format_args!($($argument)*)))
    };
}
