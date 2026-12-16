// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Чтение даты и времени из CMOS RTC.
//!
//! Используется для таймстампов в наборах записей exFAT. Время берётся
//! локальное, как его хранит RTC; UTC-смещение в записях не заполняется.

use core::arch::asm;

const CMOS_INDEX: u16 = 0x70;
const CMOS_DATA: u16 = 0x71;

/// Запасное значение: 1 января 2024 года, 00:00:00.
const DEFAULT_TIMESTAMP: u32 = pack(2024, 1, 1, 0, 0, 0);

fn outb(port: u16, value: u8) {
    unsafe {
        asm!(
            "out dx, al",
            in("dx") port,
            in("al") value,
            options(nomem, nostack, preserves_flags)
        );
    }
}

fn inb(port: u16) -> u8 {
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

fn cmos(index: u8) -> u8 {
    outb(CMOS_INDEX, index);
    inb(CMOS_DATA)
}

fn bcd_to_binary(value: u8) -> u8 {
    (value >> 4) * 10 + (value & 0x0f)
}

fn binary_to_bcd(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 31,
    }
}

/// Прибавляет минуты к дате и времени с переносом через сутки, месяц и год.
fn add_minutes(
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    delta: i32,
) -> (u32, u32, u32, u32, u32) {
    let mut year = year as i32;
    let mut month = month as i32;
    let mut day = day as i32;
    let mut total = hour as i32 * 60 + minute as i32 + delta;

    while total < 0 {
        total += 24 * 60;
        day -= 1;

        if day < 1 {
            month -= 1;

            if month < 1 {
                month = 12;
                year -= 1;
            }

            day = days_in_month(year, month);
        }
    }

    while total >= 24 * 60 {
        total -= 24 * 60;
        day += 1;

        if day > days_in_month(year, month) {
            day = 1;
            month += 1;

            if month > 12 {
                month = 1;
                year += 1;
            }
        }
    }

    (
        year.max(0) as u32,
        month as u32,
        day as u32,
        (total / 60) as u32,
        (total % 60) as u32,
    )
}

/// Смещение локального времени относительно RTC в минутах.
static mut TIMEZONE_MINUTES: i32 = 0;
/// Удалось ли прочитать часовой пояс из `/etc/timezone`.
static mut TIMEZONE_LOADED: bool = false;

/// Текущий часовой пояс в минутах (например, 180 для GMT+3).
pub fn timezone_minutes() -> i32 {
    unsafe { TIMEZONE_MINUTES }
}

/// Был ли часовой пояс загружен из файла или успешно сохранён.
pub fn timezone_loaded() -> bool {
    unsafe { TIMEZONE_LOADED }
}

/// Устанавливает смещение часового пояса в минутах.
pub fn set_timezone_minutes(minutes: i32) {
    unsafe {
        TIMEZONE_MINUTES = minutes.clamp(-12 * 60, 14 * 60);
    }
}

/// Файл с сохранённым часовым поясом.
pub const TIMEZONE_PATH: &[u8] = b"/etc/timezone";

fn push_timezone(out: &mut [u8], len: &mut usize, byte: u8) -> bool {
    if *len >= out.len() {
        return false;
    }

    out[*len] = byte;
    *len += 1;
    true
}

fn push_timezone_dec(out: &mut [u8], len: &mut usize, mut value: i32) -> bool {
    let mut digits = [0u8; 10];
    let mut count = 0usize;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 && count < digits.len() {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
    }

    while count > 0 {
        count -= 1;

        if !push_timezone(out, len, digits[count]) {
            return false;
        }
    }

    true
}

/// Записывает часовой пояс в виде `GMT+3:00`.
pub fn format_timezone(minutes: i32, out: &mut [u8]) -> usize {
    let minutes = minutes.clamp(-12 * 60, 14 * 60);
    let mut len = 0usize;

    for &byte in b"GMT" {
        if !push_timezone(out, &mut len, byte) {
            return len;
        }
    }

    if !push_timezone(out, &mut len, if minutes < 0 { b'-' } else { b'+' }) {
        return len;
    }

    let total = minutes.abs();
    if !push_timezone_dec(out, &mut len, total / 60)
        || !push_timezone(out, &mut len, b':')
        || !push_timezone_dec(out, &mut len, (total % 60) / 10)
        || !push_timezone_dec(out, &mut len, total % 10)
    {
        return len;
    }

    len
}

/// Разбирает часовой пояс: GMT+3, GMT-5, GMT+3:30, +2.
pub fn parse_timezone(input: &[u8]) -> Option<i32> {
    let mut start = 0usize;
    let mut end = input.len();

    while start < end && input[start].is_ascii_whitespace() {
        start += 1;
    }

    while end > start && input[end - 1].is_ascii_whitespace() {
        end -= 1;
    }

    let mut rest = &input[start..end];

    if rest.len() >= 3 && rest[..3].eq_ignore_ascii_case(b"GMT") {
        rest = &rest[3..];
    }

    if rest.is_empty() {
        return None;
    }

    let sign = if rest[0] == b'-' { -1 } else { 1 };

    if rest[0] == b'+' || rest[0] == b'-' {
        rest = &rest[1..];
    }

    let mut hours = 0i32;
    let mut minutes = 0i32;
    let mut part = 0usize;
    let mut digits = 0usize;

    for &byte in rest {
        if byte.is_ascii_digit() {
            if part == 0 {
                hours = hours
                    .saturating_mul(10)
                    .saturating_add((byte - b'0') as i32);
            } else {
                minutes = minutes
                    .saturating_mul(10)
                    .saturating_add((byte - b'0') as i32);
            }

            digits += 1;
        } else if byte == b':' && part == 0 && digits > 0 {
            part = 1;
            digits = 0;
        } else {
            return None;
        }
    }

    if digits == 0 || hours > 14 || minutes > 59 {
        return None;
    }

    Some(sign * (hours * 60 + minutes))
}

/// Загружает `/etc/timezone`, если файл есть на выбранном томе.
pub fn load_timezone() {
    let mut text = [0u8; 64];

    if let Ok((length, _)) = crate::tedit::load_text(TIMEZONE_PATH, &mut text) {
        if let Some(minutes) = parse_timezone(&text[..length]) {
            set_timezone_minutes(minutes);
            unsafe {
                TIMEZONE_LOADED = true;
            }
        }
    }
}

/// Сохраняет часовой пояс в `/etc/timezone` на выбранном томе.
///
/// Возвращает `false`, если том только для чтения или недоступен:
/// смещение всё равно остаётся применённым до перезагрузки.
pub fn persist_timezone(minutes: i32) -> bool {
    let mut text = [0u8; 32];
    let mut length = format_timezone(minutes, &mut text);

    if length < text.len() {
        text[length] = b'\n';
        length += 1;
    }

    let saved = match crate::disk::selected_kind() {
        crate::disk::FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::selected();
            let Ok(filesystem) = crate::fs::ext4::Ext4::mount_read_write(
                &device,
                crate::disk::selected_lba(),
                crate::disk::selected_sectors(),
            ) else {
                return false;
            };

            filesystem
                .write_file_path(TIMEZONE_PATH, &text[..length])
                .is_ok()
        }
        crate::disk::FsKind::Exfat => {
            crate::fs::exfat::save_file(TIMEZONE_PATH, &text[..length]).is_ok()
        }
        crate::disk::FsKind::Other => false,
    };

    if saved {
        unsafe {
            TIMEZONE_LOADED = true;
        }
    }

    saved
}

/// Переводит локальное время в UTC для записи в RTC.
pub fn local_to_utc(
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
) -> (u32, u32, u32, u32, u32) {
    add_minutes(year, month, day, hour, minute, -timezone_minutes())
}

/// Секунды RTC (0..59) в двоичном виде.
///
/// Используются для грубой калибровки счётчика TSC в pdesk.
pub fn second() -> u32 {
    let status_b = cmos(0x0b);
    let value = cmos(0x00);
    let value = if status_b & 0x04 != 0 {
        value
    } else {
        bcd_to_binary(value)
    };

    (value % 60) as u32
}

fn write_cmos(index: u8, value: u8) {
    outb(CMOS_INDEX, index);
    outb(CMOS_DATA, value);
}

/// Упаковывает дату и время в формат timestamp exFAT.
pub const fn pack(
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> u32 {
    ((year.saturating_sub(1980)) << 25)
        | (month << 21)
        | (day << 16)
        | (hour << 11)
        | (minute << 5)
        | (second / 2)
}

fn read_rtc() -> Option<(u32, u32, u32, u32, u32, u32)> {
    // Ждём, пока RTC не начнёт обновление регистров.
    let mut ready = false;

    for _ in 0..100_000 {
        if cmos(0x0a) & 0x80 == 0 {
            ready = true;
            break;
        }
    }

    if !ready {
        return None;
    }

    let seconds = cmos(0x00);
    let minutes = cmos(0x02);
    let hours = cmos(0x04);
    let day = cmos(0x07);
    let month = cmos(0x08);
    let year = cmos(0x09);
    let status_b = cmos(0x0b);

    let binary = status_b & 0x04 != 0;
    let hour_24 = status_b & 0x02 != 0;

    let convert = |value: u8| if binary { value } else { bcd_to_binary(value) };

    let mut seconds = convert(seconds) as u32;
    let minutes = convert(minutes) as u32;
    let mut hours = hours;

    if !hour_24 {
        let pm = hours & 0x80 != 0;
        hours &= 0x7f;
        hours = convert(hours);

        if pm {
            hours = hours % 12 + 12;
        }
    } else {
        hours = convert(hours);
    }

    let day = convert(day) as u32;
    let month = convert(month) as u32;
    let short_year = convert(year) as u32;

    let year = if short_year < 80 {
        2000 + short_year
    } else {
        1900 + short_year
    };

    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hours >= 24
        || minutes >= 60
        || seconds >= 60
        || year < 1980
    {
        return None;
    }

    seconds &= !1; // exFAT хранит секунды с шагом 2
    let hours = hours as u32;

    Some((year, month, day, hours, minutes, seconds))
}

/// Текущие дата и время в UTC (без смещения часового пояса).
///
/// Нужно для проверки сроков действия сертификатов TLS: они заданы в UTC.
pub fn utc_now() -> Option<(u32, u32, u32, u32, u32)> {
    read_rtc().map(|(year, month, day, hour, minute, _second)| (year, month, day, hour, minute))
}

/// Текущие дата и время: (год, месяц, день, часы, минуты).
///
/// Учитывает установленный часовой пояс (см. [`set_timezone_minutes`]).
/// Используется часами в доке pdesk; секунды не нужны.
pub fn now() -> Option<(u32, u32, u32, u32, u32)> {
    read_rtc().map(|(year, month, day, hour, minute, _second)| {
        add_minutes(year, month, day, hour, minute, timezone_minutes())
    })
}

/// Записывает дату и время в RTC (значения уже в UTC).
///
/// Возвращает `false`, если значения некорректны.
pub fn set_datetime(
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> bool {
    let valid = (1980..=2099).contains(&year)
        && (1..=12).contains(&month)
        && day >= 1
        && day <= days_in_month(year as i32, month as i32) as u32
        && hour < 24
        && minute < 60
        && second < 60;

    if !valid {
        return false;
    }

    // Дожидаемся, пока RTC не начнёт обновление регистров.
    for _ in 0..100_000 {
        if cmos(0x0a) & 0x80 == 0 {
            break;
        }
    }

    let status_b = cmos(0x0b);
    let binary = status_b & 0x04 != 0;
    let hour_24 = status_b & 0x02 != 0;

    // Бит SET запрещает обновление регистров на время записи.
    write_cmos(0x0b, status_b | 0x80);

    let convert = |value: u32| {
        let value = value as u8;

        if binary {
            value
        } else {
            binary_to_bcd(value)
        }
    };

    write_cmos(0x00, convert(second));
    write_cmos(0x02, convert(minute));

    if hour_24 {
        write_cmos(0x04, convert(hour));
    } else {
        let pm = hour >= 12;
        let mut hours = hour % 12;

        if hours == 0 {
            hours = 12;
        }

        let mut value = convert(hours);

        if pm {
            value |= 0x80;
        }

        write_cmos(0x04, value);
    }

    write_cmos(0x07, convert(day));
    write_cmos(0x08, convert(month));
    write_cmos(0x09, convert(year % 100));

    // Снимаем SET — часы продолжают идти с новыми значениями.
    write_cmos(0x0b, status_b);
    true
}

/// Записывает в RTC время из секунд Unix (UTC).
pub fn set_unix_time(unix: u64) -> bool {
    let mut days = (unix / 86_400) as u32;
    let mut rest = unix % 86_400;

    let hour = (rest / 3_600) as u32;
    rest %= 3_600;
    let minute = (rest / 60) as u32;
    let second = (rest % 60) as u32;

    let mut year = 1970u32;

    loop {
        let year_days = days_in_month(year as i32, 2) as u32 + 337; // 365 или 366
        if days < year_days {
            break;
        }
        days -= year_days;
        year += 1;
        if year > 2099 {
            return false;
        }
    }

    let mut month = 1u32;
    loop {
        let month_days = days_in_month(year as i32, month as i32) as u32;
        if days < month_days {
            break;
        }
        days -= month_days;
        month += 1;
    }

    set_datetime(year, month, days + 1, hour, minute, second)
}

/// Запасное значение Unix-времени: 1 января 2024 года, 00:00:00 UTC.
pub const DEFAULT_UNIX_TIME: u32 = 1_704_067_200;

/// Текущее время в секундах Unix (UTC), если RTC доступен.
pub fn unix_now() -> u32 {
    let Some((year, month, day, hour, minute, second)) = read_rtc() else {
        return DEFAULT_UNIX_TIME;
    };

    let mut days = 0u32;

    for y in 1970..year {
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        days = days.saturating_add(if leap { 366 } else { 365 });
    }

    for m in 1..month {
        days = days.saturating_add(days_in_month(year as i32, m as i32) as u32);
    }

    days = days.saturating_add(day.saturating_sub(1));
    days.saturating_mul(86_400)
        .saturating_add(hour.saturating_mul(3_600))
        .saturating_add(minute.saturating_mul(60))
        .saturating_add(second)
}

/// Текущее время в формате timestamp exFAT.
pub fn timestamp() -> u32 {
    match read_rtc() {
        Some((year, month, day, hour, minute, second)) => {
            pack(year, month, day, hour, minute, second)
        }
        None => DEFAULT_TIMESTAMP,
    }
}
