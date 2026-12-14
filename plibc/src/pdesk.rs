// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! C-интерфейс SDK сторонних приложений PDesk (`pdesk.h`).
//!
//! Каждая функция упаковывает аргументы в [`Call`] и выполняет
//! `int 0x80` с номером `SYS_PDESK`. Ядро передаёт вызов модулю
//! `pdesk::sdk`, который рисует окно программы и доставляет события.

use core::ffi::{c_char, c_int};

use crate::string::strlen;
use crate::syscall::{syscall1, SYS_PDESK};

/// Аргументы графического вызова (совпадает с `pdesk::sdk::Call`).
#[repr(C)]
pub struct Call {
    pub op: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub color: u32,
    pub color2: u32,
    pub flags: u32,
    pub ptr: u32,
    pub len: u32,
}

/// Событие приложения (совпадает с `pdesk::sdk::Event`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Event {
    pub kind: i32,
    pub x: i32,
    pub y: i32,
    pub button: i32,
    pub key: i32,
    pub width: i32,
    pub height: i32,
    pub reserved: i32,
}

const OP_WINDOW_CREATE: u32 = 1;
const OP_WINDOW_SET_TITLE: u32 = 2;
const OP_WINDOW_SHOW: u32 = 3;
const OP_WINDOW_CLOSE: u32 = 4;
const OP_WINDOW_RESIZE: u32 = 5;
const OP_WINDOW_MINIMIZE: u32 = 6;
const OP_WINDOW_MAXIMIZE: u32 = 7;
const OP_DRAW_TEXT: u32 = 8;
const OP_DRAW_RECT_FILLED: u32 = 9;
const OP_DRAW_RECT: u32 = 10;
const OP_DRAW_IMAGE: u32 = 11;
const OP_EVENT_POLL: u32 = 12;
const OP_REGISTER_APP: u32 = 13;
const OP_DOCK_ADD_ICON: u32 = 14;
const OP_MENU_ADD_ITEM: u32 = 15;
const OP_QUERY_SCREEN: u32 = 16;
const OP_BEGIN_FRAME: u32 = 17;
const OP_UNREGISTER_APP: u32 = 18;
const OP_DRAW_PIXELS: u32 = 19;

/// Формат пикселей для [`pdesk_draw_pixels`]: 16-битный RGB565.
pub const PDESK_PIXELS_RGB565: u32 = 1;
/// Формат пикселей: упакованный 24-битный RGB.
pub const PDESK_PIXELS_RGB888: u32 = 2;
/// Формат пикселей: 32-битный XRGB (старший байт игнорируется).
pub const PDESK_PIXELS_XRGB8888: u32 = 3;

/// Запускает дочернюю программу и ждёт её завершения.
///
/// `path` — NUL-строка; `argv`/`envp` могут быть NULL; `flags` = 0.
/// Возвращает 0 при успехе (код возврата в `exit_code`) или
/// отрицательный errno (-2 ENOENT, -8 ENOEXEC, -12 ENOMEM,
/// -16 EBUSY, -22 EINVAL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_spawn(
    path: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
    flags: c_int,
    exit_code: *mut c_int,
) -> c_int {
    unsafe {
        crate::syscall::syscall5(
            0x501,
            path as usize,
            argv as usize,
            envp as usize,
            flags as usize,
            exit_code as usize,
        ) as c_int
    }
}

fn call(mut value: Call) -> c_int {
    unsafe { syscall1(SYS_PDESK, &mut value as *mut Call as usize) as c_int }
}

fn empty(op: u32) -> Call {
    Call {
        op,
        x: 0,
        y: 0,
        w: 0,
        h: 0,
        color: 0,
        color2: 0,
        flags: 0,
        ptr: 0,
        len: 0,
    }
}

unsafe fn text(pointer: *const c_char) -> (u32, u32) {
    if pointer.is_null() {
        return (0, 0);
    }

    let length = unsafe { strlen(pointer) };
    (pointer as u32, length as u32)
}

/// Создаёт окно. `x`/`y` — положение, `w`/`h` — размер (0 — по умолчанию).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_window_create(
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    title: *const c_char,
) -> c_int {
    let mut value = empty(OP_WINDOW_CREATE);
    value.x = x;
    value.y = y;
    value.w = width;
    value.h = height;
    let (ptr, len) = unsafe { text(title) };
    value.ptr = ptr;
    value.len = len;
    call(value)
}

/// Показывает окно.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_window_show() -> c_int {
    call(empty(OP_WINDOW_SHOW))
}

/// Закрывает окно.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_window_close() -> c_int {
    call(empty(OP_WINDOW_CLOSE))
}

/// Меняет размер окна.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_window_resize(width: c_int, height: c_int) -> c_int {
    let mut value = empty(OP_WINDOW_RESIZE);
    value.w = width;
    value.h = height;
    call(value)
}

/// Сворачивает окно.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_window_minimize() -> c_int {
    call(empty(OP_WINDOW_MINIMIZE))
}

/// Разворачивает окно на весь экран или восстанавливает размер.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_window_maximize() -> c_int {
    call(empty(OP_WINDOW_MAXIMIZE))
}

/// Задаёт заголовок окна.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_window_set_title(title: *const c_char) -> c_int {
    let mut value = empty(OP_WINDOW_SET_TITLE);
    let (ptr, len) = unsafe { text(title) };
    value.ptr = ptr;
    value.len = len;
    call(value)
}

/// Рисует строку в клиентской области окна.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_draw_text(
    x: c_int,
    y: c_int,
    foreground: u32,
    background: u32,
    text_pointer: *const c_char,
) -> c_int {
    let mut value = empty(OP_DRAW_TEXT);
    value.x = x;
    value.y = y;
    value.color = foreground;
    value.color2 = background;
    let (ptr, len) = unsafe { text(text_pointer) };
    value.ptr = ptr;
    value.len = len;
    call(value)
}

/// Заливает прямоугольник.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_draw_rect(
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    color: u32,
) -> c_int {
    let mut value = empty(OP_DRAW_RECT_FILLED);
    value.x = x;
    value.y = y;
    value.w = width;
    value.h = height;
    value.color = color;
    call(value)
}

/// Рисует рамку толщиной в один пиксель.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_draw_rect_outline(
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    color: u32,
) -> c_int {
    let mut value = empty(OP_DRAW_RECT);
    value.x = x;
    value.y = y;
    value.w = width;
    value.h = height;
    value.color = color;
    call(value)
}

/// Рисует BMP/PNG-изображение по пути.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_draw_image(
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    path: *const c_char,
) -> c_int {
    let mut value = empty(OP_DRAW_IMAGE);
    value.x = x;
    value.y = y;
    value.w = width;
    value.h = height;
    let (ptr, len) = unsafe { text(path) };
    value.ptr = ptr;
    value.len = len;
    call(value)
}

/// Копирует пиксельный буфер в клиентскую область окна.
///
/// `format` — одно из `PDESK_PIXELS_*`; `stride` — число байт между
/// строками буфера (0 — плотная упаковка).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_draw_pixels_ex(
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    pixels: *const core::ffi::c_void,
    stride: c_int,
    format: u32,
) -> c_int {
    let mut value = empty(OP_DRAW_PIXELS);
    value.x = x;
    value.y = y;
    value.w = width;
    value.h = height;
    value.ptr = pixels as u32;
    value.len = if stride > 0 { stride as u32 } else { 0 };
    value.flags = format;
    call(value)
}

/// Копирует пиксельный буфер в клиентскую область окна.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_draw_pixels(
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    pixels: *const core::ffi::c_void,
    format: u32,
) -> c_int {
    unsafe { pdesk_draw_pixels_ex(x, y, width, height, pixels, 0, format) }
}

/// Ожидает событие. `timeout_ms == 0` — ждать до первого события.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_event_poll(event: *mut Event, timeout_ms: u32) -> c_int {
    let mut value = empty(OP_EVENT_POLL);
    value.ptr = event as u32;
    value.len = timeout_ms;
    call(value)
}

/// Регистрирует приложение по манифесту (идемпотентно).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_register_app(manifest: *const c_char) -> c_int {
    let mut value = empty(OP_REGISTER_APP);
    let (ptr, len) = unsafe { text(manifest) };
    value.ptr = ptr;
    value.len = len;
    call(value)
}

/// Проверяет, что манифест разрешает иконку в Dock.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_dock_add_icon(manifest: *const c_char) -> c_int {
    let mut value = empty(OP_DOCK_ADD_ICON);
    let (ptr, len) = unsafe { text(manifest) };
    value.ptr = ptr;
    value.len = len;
    call(value)
}

/// Проверяет, что манифест разрешает пункт меню перфоратора.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_menu_add_item(manifest: *const c_char) -> c_int {
    let mut value = empty(OP_MENU_ADD_ITEM);
    let (ptr, len) = unsafe { text(manifest) };
    value.ptr = ptr;
    value.len = len;
    call(value)
}

/// Удаляет регистрацию приложения (стирает манифест).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pdesk_unregister_app(manifest: *const c_char) -> c_int {
    let mut value = empty(OP_UNREGISTER_APP);
    let (ptr, len) = unsafe { text(manifest) };
    value.ptr = ptr;
    value.len = len;
    call(value)
}

/// Начинает новый кадр: очищает список команд рисования.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_begin_frame() -> c_int {
    call(empty(OP_BEGIN_FRAME))
}

/// Возвращает ширину экрана в пикселях.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_screen_width() -> c_int {
    call(empty(OP_QUERY_SCREEN)) & 0xFFFF
}

/// Возвращает высоту экрана в пикселях.
#[unsafe(no_mangle)]
pub extern "C" fn pdesk_screen_height() -> c_int {
    (call(empty(OP_QUERY_SCREEN)) >> 16) & 0xFFFF
}

