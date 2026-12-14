// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Мышь PS/2 для pdesk.
//!
//! Как и клавиатура, мышь опрашивается из главного цикла: прерывания не
//! используются. Поддерживается стандартный трёхбайтовый пакет.

use crate::port::{inb, outb};

static mut X: i32 = 0;
static mut Y: i32 = 0;
static mut BUTTONS: u8 = 0;
static mut PACKET: [u8; 3] = [0; 3];
static mut INDEX: usize = 0;
static mut WIDTH: i32 = 1024;
static mut HEIGHT: i32 = 768;
static mut PS2_PRESENT: bool = false;

/// Сколько пакетов PS/2 забирать за один опрос.
const PACKETS_PER_POLL: usize = 32;

/// Есть ли рабочий i8042: на MacBook статус 0x64 читается как 0xFF.
fn ps2_available() -> bool {
    unsafe { PS2_PRESENT }
}

fn wait_input() {
    for _ in 0..100_000 {
        if unsafe { inb(0x64) } & 0x02 == 0 {
            return;
        }

        core::hint::spin_loop();
    }
}

fn wait_output() {
    for _ in 0..100_000 {
        if unsafe { inb(0x64) } & 0x01 != 0 {
            return;
        }

        core::hint::spin_loop();
    }
}

fn mouse_write(command: u8) {
    wait_input();
    unsafe { outb(0x64, 0xd4) };
    wait_input();
    unsafe { outb(0x60, command) };
    wait_output();
    unsafe { inb(0x60) };
}

/// Инициализирует мышь и ставит курсор в центр экрана.
pub fn init(width: usize, height: usize) {
    // Определяем i8042 до записи команд: на Apple-железе его нет.
    let status = unsafe { inb(0x64) };
    unsafe {
        PS2_PRESENT = status != 0xff;
    }

    if !ps2_available() {
        unsafe {
            WIDTH = width as i32;
            HEIGHT = height as i32;
            X = WIDTH / 2;
            Y = HEIGHT / 2;
        }

        return;
    }

    unsafe {
        WIDTH = width as i32;
        HEIGHT = height as i32;
        X = WIDTH / 2;
        Y = HEIGHT / 2;
    }

    // Разрешаем вспомогательный порт (Auxiliary Device).
    wait_input();
    unsafe { outb(0x64, 0xa8) };

    mouse_write(0xf6); // значения по умолчанию
    mouse_write(0xf4); // включить передачу данных
}

fn clamp(value: i32, low: i32, high: i32) -> i32 {
    if value < low {
        low
    } else if value > high {
        high
    } else {
        value
    }
}

/// Читает доступные байты и обновляет состояние мыши.
pub fn poll() {
    // USB-мышь: hid.rs отдаёт относительные смещения и кнопки.
    crate::drivers::usb::poll();

    while let Some((dx, dy, buttons)) = crate::drivers::usb::pop_mouse() {
        unsafe {
            X = clamp(X + dx, 0, WIDTH - 1);
            Y = clamp(Y - dy, 0, HEIGHT - 1);
            BUTTONS = buttons;
        }
    }

    if !ps2_available() {
        return;
    }

    for _ in 0..PACKETS_PER_POLL {
        let status = unsafe { inb(0x64) };

        // Нет данных, байт не от AUX или контроллера вообще нет (0xFF).
        if status & 0x01 == 0 || status & 0x20 == 0 || status == 0xff {
            break;
        }

        let byte = unsafe { inb(0x60) };
        feed(byte);
    }
}

/// Принимает байт пакета PS/2-мыши.
///
/// Так же поступает 32-битное ядро: клавиатурный драйвер вычитывает
/// AUX-байты из 0x60 и передаёт их сюда.
pub fn handle_byte(byte: u8) {
    // На Apple-железе i8042 нет, но клавиатурный драйвер видит статус
    // 0xFF (bit5=AUX) и передаёт сюда байты 0xFF. Без этой проверки
    // каждые три байта уводили курсор в левый нижний угол.
    if !ps2_available() {
        return;
    }

    feed(byte);
}

fn feed(byte: u8) {
    unsafe {
        if INDEX == 0 && byte & 0x08 == 0 {
            return;
        }

        PACKET[INDEX] = byte;
        INDEX += 1;

        if INDEX < 3 {
            return;
        }

        INDEX = 0;

        let flags = PACKET[0];
        let mut dx = PACKET[1] as i32;
        let mut dy = PACKET[2] as i32;

        if flags & 0x10 != 0 {
            dx -= 256;
        }

        if flags & 0x20 != 0 {
            dy -= 256;
        }

        BUTTONS = flags & 0x07;
        X = clamp(X + dx, 0, WIDTH - 1);
        Y = clamp(Y - dy, 0, HEIGHT - 1);
    }
}

/// Демонстрация мыши для команды `mouse`.
///
/// В amd64-порте полноценный демонстрационный экран ещё не портирован:
/// сообщаем об этом и возвращаем одну строку.
pub fn demo(row: usize) -> usize {
    crate::vga::print_at(
        row,
        0,
        b"mouse: PS/2 and USB mice work in pdesk; text demo is not ported",
    );
    1
}

pub fn state() -> (i32, i32, u8) {
    unsafe { (X, Y, BUTTONS) }
}
