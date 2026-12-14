// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Миллисекундный таймер на TSC.
//!
//! Частота TSC измеряется по каналу 2 PIT (1,193182 МГц): это быстро и
//! не зависит от RTC. Прерывания не используются — таймер только читает
//! счётчик тактов.

use core::arch::asm;

use crate::port::{inb, outb};

const PIT_HZ: u64 = 1_193_182;
/// Делитель канала 2 PIT: примерно 10 мс.
const PIT_DIVISOR: u16 = 11_932;

static mut TSC_PER_SECOND: u64 = 0;
static mut BOOT_TSC: u64 = 0;

/// Читает счётчик тактов процессора.
pub fn rdtsc() -> u64 {
    let low: u32;
    let high: u32;

    unsafe {
        asm!(
            "rdtsc",
            out("eax") low,
            out("edx") high,
            options(nomem, nostack, preserves_flags)
        );
    }

    ((high as u64) << 32) | low as u64
}

/// Калибрует TSC по каналу 2 PIT. Возвращает 0 при неудаче.
fn calibrate_pit() -> u64 {
    unsafe {
        let gate = inb(0x61);
        // Спикер выключен, гейт канала 2 включён.
        outb(0x61, (gate & !0x02) | 0x01);

        outb(0x43, 0xb0); // канал 2, режим 0, двоичный счёт
        outb(0x42, (PIT_DIVISOR & 0xff) as u8);
        outb(0x42, (PIT_DIVISOR >> 8) as u8);

        let start = rdtsc();

        // Выход канала 2 становится высоким по достижении нуля.
        while inb(0x61) & 0x20 == 0 {
            if rdtsc().wrapping_sub(start) > 10_000_000_000 {
                outb(0x61, gate);
                return 0;
            }
        }

        let end = rdtsc();
        outb(0x61, gate);

        let ticks = end.wrapping_sub(start);
        ticks.saturating_mul(PIT_HZ) / PIT_DIVISOR as u64
    }
}

/// Инициализирует таймер и возвращает измеренную частоту TSC.
pub fn init() -> u64 {
    unsafe {
        BOOT_TSC = rdtsc();
    }

    let mut best = 0;

    // Несколько замеров: первый может быть завышен из-за кеша и PIT.
    for _ in 0..3 {
        let measured = calibrate_pit();

        if measured > best && measured < 20_000_000_000 {
            best = measured;
        }
    }

    if best < 100_000_000 {
        // Запасное значение: таймер останется работоспособным, но
        // uptime будет приблизительным.
        best = 1_000_000_000;
    }

    unsafe {
        TSC_PER_SECOND = best;
    }

    best
}

pub fn frequency() -> u64 {
    unsafe { TSC_PER_SECOND }
}

/// Миллисекунды с момента инициализации таймера.
pub fn uptime_ms() -> u64 {
    let frequency = unsafe { TSC_PER_SECOND };

    if frequency == 0 {
        return 0;
    }

    let ticks = rdtsc().wrapping_sub(unsafe { BOOT_TSC });

    ticks / frequency * 1000 + (ticks % frequency) * 1000 / frequency
}

/// Текущее значение счётчика тактов.
pub fn ticks() -> u64 {
    rdtsc()
}

/// Десятые доли миллисекунды с момента `start`.
pub fn tenth_millis_since(start: u64) -> u64 {
    let frequency = unsafe { TSC_PER_SECOND };

    if frequency == 0 {
        return 0;
    }

    rdtsc().wrapping_sub(start).saturating_mul(10_000) / frequency
}

/// Абсолютный срок в тактах TSC через `seconds` секунд.
pub fn deadline(seconds: u32) -> u64 {
    let frequency = unsafe { TSC_PER_SECOND }.max(1);

    rdtsc().wrapping_add(frequency.saturating_mul(seconds as u64))
}

/// Абсолютный срок в тактах TSC через `millis` миллисекунд.
pub fn deadline_millis(millis: u32) -> u64 {
    let frequency = unsafe { TSC_PER_SECOND }.max(1);

    rdtsc().wrapping_add(frequency.saturating_mul(millis as u64) / 1000)
}

/// Наступил ли срок, полученный из [`deadline`].
pub fn expired(deadline: u64) -> bool {
    (rdtsc().wrapping_sub(deadline) as i64) >= 0
}

/// Секунды с момента инициализации таймера.
pub fn uptime_seconds() -> u64 {
    uptime_ms() / 1000
}

/// Занятое ожидание. Прерываний нет, поэтому `hlt` использовать нельзя.
pub fn sleep_ms(milliseconds: u64) {
    let deadline = uptime_ms().saturating_add(milliseconds);

    while uptime_ms() < deadline {
        core::hint::spin_loop();
    }
}
