// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Миллисекундный таймер на основе счётчика тактов процессора (TSC).
//!
//! TSC не имеет фиксированной частоты по стандарту, поэтому её надо
//! измерить. Основной способ — калибровка по каналу 2 таймера PIT
//! (частота 1,193182 МГц): это быстро и не зависит от RTC. Если PIT
//! недоступен, частота измеряется по секундам RTC.

use crate::port::{inb, outb};
use crate::rtc;
use core::arch::asm;

const PIT_FREQ: u64 = 1_193_182;
/// Делитель канала 2 PIT: примерно 10 мс.
const CALIBRATION_DIVISOR: u16 = 11_932;

static mut TICKS_PER_SECOND: u64 = 0;
/// Значение TSC при инициализации таймера, то есть вскоре после загрузки.
static mut BOOT_TICKS: u64 = 0;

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
    // Порт 0x61: бит 0 — гейт канала 2, бит 1 — динамик.
    let saved = inb(0x61);
    outb(0x61, (saved & 0xFC) | 0x01);

    // Канал 2, режим 0 (interrupt on terminal count), доступ lo/hi.
    outb(0x43, 0xB0);
    outb(0x42, (CALIBRATION_DIVISOR & 0xFF) as u8);
    outb(0x42, (CALIBRATION_DIVISOR >> 8) as u8);

    let start = rdtsc();
    let mut timeout = 50_000_000u32;

    // Ждём, пока выход канала 2 перейдёт в высокий уровень.
    while inb(0x61) & 0x20 == 0 {
        if timeout == 0 {
            break;
        }

        timeout -= 1;
        core::hint::spin_loop();
    }

    let end = rdtsc();

    let current = inb(0x61);
    outb(0x61, current & 0xFC);

    if timeout == 0 {
        return 0;
    }

    let delta = end.wrapping_sub(start);

    if delta == 0 {
        return 0;
    }

    delta.saturating_mul(PIT_FREQ) / CALIBRATION_DIVISOR as u64
}

/// Запасная калибровка по двум переходам секунды RTC.
fn calibrate_rtc() -> u64 {
    let second = rtc::second();

    while rtc::second() == second {
        core::hint::spin_loop();
    }

    let start = rdtsc();
    let second = rtc::second();

    while rtc::second() == second {
        core::hint::spin_loop();
    }

    rdtsc().wrapping_sub(start)
}

fn ensure_calibrated() {
    if unsafe { TICKS_PER_SECOND } != 0 {
        return;
    }

    let measured = calibrate_pit();

    let frequency = if measured > 1_000_000 {
        measured
    } else {
        calibrate_rtc().max(1_000_000)
    };

    unsafe {
        TICKS_PER_SECOND = frequency;
    }
}

/// Текущая калиброванная частота TSC.
pub fn frequency() -> u64 {
    ensure_calibrated();

    unsafe { TICKS_PER_SECOND }.max(1)
}

/// Выполняет калибровку заранее, чтобы первый вызов не тормозил.
pub fn init() {
    ensure_calibrated();

    // Запоминаем начало отсчёта только один раз: повторная инициализация
    // не должна обнулять время работы системы.
    unsafe {
        if BOOT_TICKS == 0 {
            BOOT_TICKS = rdtsc();
        }
    }
}

/// Время работы системы в секундах.
pub fn uptime_seconds() -> u64 {
    let boot = unsafe { BOOT_TICKS };

    if boot == 0 {
        return 0;
    }

    // `tenth_millis_since` возвращает десятые доли миллисекунды.
    tenth_millis_since(boot) / 10_000
}

/// Текущее значение счётчика тактов.
pub fn ticks() -> u64 {
    rdtsc()
}

/// Десятые доли миллисекунды с момента `start` (то есть 0.1 мс).
pub fn tenth_millis_since(start: u64) -> u64 {
    ensure_calibrated();

    let frequency = unsafe { TICKS_PER_SECOND };

    if frequency == 0 {
        return 0;
    }

    rdtsc().wrapping_sub(start).saturating_mul(10_000) / frequency
}

/// Сколько тактов длительностью `hz` прошло с момента инициализации.
///
/// Число умножается на `hz` без переполнения: сначала выделяются
/// целые секунды, затем дробная часть.
pub fn elapsed_ticks(hz: u64) -> u64 {
    let boot = unsafe { BOOT_TICKS };

    if boot == 0 {
        return 0;
    }

    let frequency = frequency();
    let delta = rdtsc().wrapping_sub(boot);
    let whole = delta / frequency;
    let remainder = delta % frequency;

    whole
        .saturating_mul(hz)
        .saturating_add(remainder.saturating_mul(hz) / frequency)
}

/// Абсолютный срок в тактах TSC через `seconds` секунд.
///
/// В отличие от [`rtc::second`], счётчик тактов монотонен и не
/// перескакивает через ноль в конце минуты, поэтому подходит для
/// таймаутов сетевых операций.
pub fn deadline(seconds: u32) -> u64 {
    ensure_calibrated();

    let frequency = unsafe { TICKS_PER_SECOND }.max(1);

    rdtsc().wrapping_add(frequency.saturating_mul(seconds as u64))
}

/// Абсолютный срок в тактах TSC через `millis` миллисекунд.
pub fn deadline_millis(millis: u32) -> u64 {
    ensure_calibrated();

    let frequency = unsafe { TICKS_PER_SECOND }.max(1);

    rdtsc().wrapping_add(
        frequency.saturating_mul(millis as u64) / 1000,
    )
}

/// Абсолютный срок через `seconds` и `nanoseconds` (монотонный TSC).
pub fn deadline_nanos(seconds: u64, nanoseconds: u32) -> u64 {
    ensure_calibrated();

    let frequency = unsafe { TICKS_PER_SECOND }.max(1);
    let ticks = frequency
        .saturating_mul(seconds)
        .saturating_add(
            frequency.saturating_mul(nanoseconds as u64) / 1_000_000_000,
        );

    rdtsc().wrapping_add(ticks)
}

/// Сколько десятых долей миллисекунды осталось до срока.
pub fn remaining_tenth_millis(deadline: u64) -> u64 {
    ensure_calibrated();

    let frequency = unsafe { TICKS_PER_SECOND }.max(1);
    let now = rdtsc();
    let delta = deadline.wrapping_sub(now);

    if (delta as i64) <= 0 {
        return 0;
    }

    delta.saturating_mul(10_000) / frequency
}

/// Наступил ли срок, полученный из [`deadline`].
pub fn expired(deadline: u64) -> bool {
    // TSC монотонно растёт; разница меньше 2^63 тактов, поэтому знак
    // корректно показывает, прошёл ли срок, даже при переполнении.
    (rdtsc().wrapping_sub(deadline) as i64) >= 0
}
