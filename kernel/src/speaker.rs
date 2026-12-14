// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Управление PC Speaker через канал 2 таймера PIT.
//!
//! Динамик не занимает отдельного таймера: звук формирует канал 2 PIT в
//! режиме 3 (меандр), а порт 0x61 включает гейт и выход на динамик.
//! Канал 0 (системный таймер) и канал 1 (обновление памяти) не
//! затрагиваются, поэтому прерывания и калибровка TSC работают как раньше.
//!
//! Модуль не зависит от MP3-проигрывателя: им может пользоваться любая
//! подсистема — например, для звуковых сигналов оболочки.

use crate::port::{inb, outb};
use core::sync::atomic::{AtomicU32, Ordering};

/// Частота PIT, Гц.
const PIT_FREQUENCY: u32 = 1_193_182;
/// Порт управления PIT.
const PIT_COMMAND: u16 = 0x43;
/// Канал 2 PIT: подключён к PC Speaker.
const PIT_CHANNEL2: u16 = 0x42;
/// Порт состояния/управления динамиком.
const SPEAKER_PORT: u16 = 0x61;
/// Минимальная частота: делитель не должен превышать 16 бит.
pub const MIN_FREQUENCY: u32 = 19;
/// Верхняя граница, чтобы резкий писк не раздражал и не уходил за
/// пределы слышимого диапазона.
pub const MAX_FREQUENCY: u32 = 20_000;

/// Текущая частота; 0 — динамик выключен.
static FREQUENCY: AtomicU32 = AtomicU32::new(0);

/// Включает динамик на указанной частоте.
///
/// `hz == 0` выключает звук. Частота ограничивается диапазоном
/// [`MIN_FREQUENCY`]..=[`MAX_FREQUENCY`].
pub fn set_frequency(hz: u32) {
    if hz == 0 {
        stop();
        return;
    }

    let hz = hz.clamp(MIN_FREQUENCY, MAX_FREQUENCY);
    let divisor = ((PIT_FREQUENCY + hz / 2) / hz).clamp(1, 0xFFFF) as u16;

    // Канал 2, доступ lo/hi, режим 3 (меандр).
    outb(PIT_COMMAND, 0xB6);
    outb(PIT_CHANNEL2, (divisor & 0xFF) as u8);
    outb(PIT_CHANNEL2, (divisor >> 8) as u8);

    // Бит 0 — гейт канала 2, бит 1 — выход на динамик.
    let state = inb(SPEAKER_PORT);
    outb(SPEAKER_PORT, (state & 0xFC) | 0x03);

    FREQUENCY.store(hz, Ordering::Relaxed);
}

/// Выключает динамик.
pub fn stop() {
    let state = inb(SPEAKER_PORT);
    outb(SPEAKER_PORT, state & 0xFC);

    FREQUENCY.store(0, Ordering::Relaxed);
}

/// Текущая частота динамика; 0 — выключен.
pub fn frequency() -> u32 {
    FREQUENCY.load(Ordering::Relaxed)
}

/// Включён ли динамик.
pub fn enabled() -> bool {
    frequency() != 0
}
