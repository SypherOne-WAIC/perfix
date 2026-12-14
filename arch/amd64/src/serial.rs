// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Серийный порт COM1 (16550 UART).
//!
//! Используется как отладочный канал на этапе загрузки: вывод виден в
//! QEMU через `-serial stdio` даже без графики. Прерывания не нужны —
//! передача опрашивает регистр состояния.

use core::arch::asm;

const COM1: u16 = 0x3f8;

unsafe fn outb(port: u16, value: u8) {
    unsafe {
        asm!(
            "out dx, al",
            in("dx") port,
            in("al") value,
            options(nomem, nostack, preserves_flags)
        );
    }
}

unsafe fn inb(port: u16) -> u8 {
    let value: u8;

    unsafe {
        asm!(
            "in al, dx",
            in("dx") port,
            out("al") value,
            options(nomem, nostack, preserves_flags)
        );
    }

    value
}

/// Инициализирует COM1: 115200 бод, 8 бит, без чётности, 1 стоп-бит.
pub fn init() {
    unsafe {
        outb(COM1 + 1, 0x00); // без прерываний
        outb(COM1 + 3, 0x80); // DLAB
        outb(COM1 + 0, 0x01); // делитель 1 = 115200 бод
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x03); // 8N1
        outb(COM1 + 2, 0xc7); // FIFO, очистка
        outb(COM1 + 4, 0x03); // DTR + RTS
    }
}

/// Отправляет один байт, дожидаясь готовности передатчика.
pub fn write_byte(byte: u8) {
    unsafe {
        // LSR bit 5 — THR пуст.
        while inb(COM1 + 5) & 0x20 == 0 {
            core::hint::spin_loop();
        }

        outb(COM1, byte);
    }
}

pub fn write_str(text: &str) {
    for byte in text.bytes() {
        write_byte(byte);
    }
}
