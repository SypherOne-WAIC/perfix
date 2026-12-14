// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Команда `fetch`: краткая сводка о системе.
//!
//! [`summary`] собирает те же данные в виде строк `label: value`, которые
//! использует не только консольная команда, но и вкладка About приложения
//! preferences в pdesk. [`show`] оформляет сводку как fastfetch: логотип
//! слева и поля справа. В pterm вместо ASCII-арта печатается маркер, по
//! которому терминал рисует настоящий растровый логотип Perfix.

use crate::cpu;
use crate::fs;
use crate::sysinfo;
use crate::version;
use crate::vga;

/// Колонка, с которой начинается ASCII-логотип.
const LOGO_COLUMN: usize = 2;
/// Колонка полей рядом с растровым логотипом в pterm (30 знакомест логотипа).
const RASTER_INFO_COLUMN: usize = 32;
/// Колонка полей рядом с компактным ASCII-логотипом в консоли.
const ASCII_INFO_COLUMN: usize = 22;
/// Ширина колонки подписи вместе с двоеточием и отступом до значения.
const LABEL_WIDTH: usize = 21;

/// Логотип Perfix: крупная буква P и название с версией.
const LOGO: [&[u8]; 6] = [
    b" ____   Perfix",
    b"|  _ \\  0.4.2",
    b"| |_) |",
    b"|  __/",
    b"|_|",
    b"",
];

fn push<const N: usize>(out: &mut [u8; N], len: &mut usize, bytes: &[u8]) {
    for &byte in bytes {
        if *len >= out.len() {
            return;
        }

        out[*len] = byte;
        *len += 1;
    }
}

fn push_dec<const N: usize>(out: &mut [u8; N], len: &mut usize, mut value: u64) {
    let mut digits = [0u8; 20];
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
        push(out, len, &[digits[count]]);
    }
}

fn push_size<const N: usize>(out: &mut [u8; N], len: &mut usize, bytes: u64) {
    let (unit, suffix): (u64, &[u8]) = if bytes >= 1 << 30 {
        (1 << 30, b" GiB")
    } else if bytes >= 1 << 20 {
        (1 << 20, b" MiB")
    } else if bytes >= 1 << 10 {
        (1 << 10, b" KiB")
    } else {
        (1, b" B")
    };

    push_dec(out, len, bytes / unit);

    if unit >= 1 << 20 {
        let tenths = (bytes % unit) * 10 / unit;
        push(out, len, b".");
        push(out, len, &[b'0' + tenths as u8]);
    }

    push(out, len, suffix);
}

/// Записывает размер в мегабайтах без дробной части.
fn push_mb<const N: usize>(out: &mut [u8; N], len: &mut usize, bytes: u64) {
    push_dec(out, len, bytes / (1024 * 1024));
    push(out, len, b" MB");
}

/// Записывает время работы в коротком виде: `2d 3h 4m`, `1h 49m`, `5m 3s`.
fn push_uptime<const N: usize>(out: &mut [u8; N], len: &mut usize, seconds: u64) {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let secs = seconds % 60;

    if days > 0 {
        push_dec(out, len, days);
        push(out, len, b"d ");
        push_dec(out, len, hours);
        push(out, len, b"h ");
        push_dec(out, len, minutes);
        push(out, len, b"m");
    } else if hours > 0 {
        push_dec(out, len, hours);
        push(out, len, b"h ");
        push_dec(out, len, minutes);
        push(out, len, b"m");
    } else if minutes > 0 {
        push_dec(out, len, minutes);
        push(out, len, b"m ");
        push_dec(out, len, secs);
        push(out, len, b"s");
    } else {
        push_dec(out, len, secs);
        push(out, len, b"s");
    }
}

fn push_line(out: &mut [u8], len: &mut usize, label: &[u8], value: &[u8]) {
    if *len >= out.len() {
        return;
    }

    for &byte in label {
        if *len >= out.len() {
            return;
        }

        out[*len] = byte;
        *len += 1;
    }

    for &byte in b": " {
        if *len >= out.len() {
            return;
        }

        out[*len] = byte;
        *len += 1;
    }

    for &byte in value {
        if *len >= out.len() {
            return;
        }

        out[*len] = byte;
        *len += 1;
    }

    if *len < out.len() {
        out[*len] = b'\n';
        *len += 1;
    }
}

/// Свободное и полное место выбранного раздела.
fn disk_space() -> Option<(u64, u64)> {
    match crate::disk::selected_kind() {
        crate::disk::FsKind::Ext4 => fs::ext4::space_info().ok(),
        crate::disk::FsKind::Exfat => fs::filesystems()[0].space_info().ok(),
        crate::disk::FsKind::Other => None,
    }
}

/// Собирает сводку о системе: по строке `label: value` на каждый пункт.
///
/// Возвращает длину текста в `out`.
pub fn summary(out: &mut [u8]) -> usize {
    let mut len = 0usize;

    let mut os = [0u8; 48];
    let mut os_len = 0usize;
    push(&mut os, &mut os_len, version::KERNEL_NAME);
    push(&mut os, &mut os_len, b" ");
    push(&mut os, &mut os_len, version::KERNEL_VERSION);
    push_line(out, &mut len, b"OS", &os[..os_len]);

    let mut cpu_name = [0u8; 64];
    let cpu_len = cpu::brand(&mut cpu_name);
    push_line(out, &mut len, b"CPU", &cpu_name[..cpu_len]);

    let mut ram = [b' '; 40];
    let mut ram_len = 0usize;
    let ram_kb = sysinfo::ram_kb();

    if ram_kb == 0 {
        push(&mut ram, &mut ram_len, b"unknown");
    } else {
        push_dec(&mut ram, &mut ram_len, (ram_kb + 512) / 1024);
        push(&mut ram, &mut ram_len, b" MiB");
    }

    push_line(out, &mut len, b"RAM", &ram[..ram_len]);

    let mut space = [b' '; 80];
    let mut space_len = 0usize;

    match disk_space() {
        Some((total, free)) => {
            push_size(&mut space, &mut space_len, free);
            push(&mut space, &mut space_len, b" free / ");
            push_size(&mut space, &mut space_len, total);
            push(&mut space, &mut space_len, b" total");
        }
        None => {
            push(&mut space, &mut space_len, b"unavailable");
        }
    }

    push_line(out, &mut len, b"Space", &space[..space_len]);

    let mut display = [0u8; 32];
    let mut display_len = 0usize;

    if vga::is_graphics() {
        push_dec(&mut display, &mut display_len, vga::pixel_width() as u64);
        push(&mut display, &mut display_len, b"x");
        push_dec(&mut display, &mut display_len, vga::pixel_height() as u64);
        push(&mut display, &mut display_len, b"x");
        push_dec(&mut display, &mut display_len, vga::bits_per_pixel() as u64);
    } else {
        push(&mut display, &mut display_len, b"VGA text 80x25");
    }

    push_line(out, &mut len, b"Display", &display[..display_len]);

    len
}

/// Печатает поле `label: value` в колонке справа от логотипа.
fn print_field(row: usize, column: usize, label: &[u8], value: &[u8]) {
    let mut line = [b' '; 96];
    let mut len = 0usize;

    push(&mut line, &mut len, label);
    push(&mut line, &mut len, b":");

    while len < LABEL_WIDTH {
        push(&mut line, &mut len, b" ");
    }

    push(&mut line, &mut len, value);
    vga::print_at(row, column, &line[..len]);
}

fn print_os(row: usize, column: usize) {
    let mut value = [0u8; 48];
    let mut len = 0usize;

    push(&mut value, &mut len, version::KERNEL_NAME);
    push(&mut value, &mut len, b" ");
    push(&mut value, &mut len, version::KERNEL_VERSION);
    print_field(row, column, b"OS", &value[..len]);
}

fn print_kernel(row: usize, column: usize) {
    let mut value = [0u8; 48];
    let mut len = 0usize;

    push(&mut value, &mut len, b"Perfix Kernel ");
    push(&mut value, &mut len, version::KERNEL_VERSION);
    print_field(row, column, b"Kernel", &value[..len]);
}

fn print_uptime(row: usize, column: usize) {
    let mut value = [0u8; 32];
    let mut len = 0usize;

    push_uptime(
        &mut value,
        &mut len,
        crate::timer::uptime_seconds(),
    );
    print_field(row, column, b"Uptime", &value[..len]);
}

fn print_packages(row: usize, column: usize) {
    let mut value = [0u8; 32];
    let mut len = 0usize;

    push_dec(
        &mut value,
        &mut len,
        crate::pfpak::installed_count() as u64,
    );
    push(&mut value, &mut len, b" Paks");
    print_field(row, column, b"Packages", &value[..len]);
}

fn print_shell(row: usize, column: usize) {
    print_field(row, column, b"Shell", b"Perfix Shell/PTerm");
}

fn print_framebuffer(row: usize, column: usize) {
    let mut value = [0u8; 32];
    let mut len = 0usize;

    if vga::is_graphics() {
        push_dec(&mut value, &mut len, vga::pixel_width() as u64);
        push(&mut value, &mut len, b"x");
        push_dec(&mut value, &mut len, vga::pixel_height() as u64);
        push(&mut value, &mut len, b"x");
        push_dec(
            &mut value,
            &mut len,
            vga::bits_per_pixel() as u64,
        );
    } else {
        push(&mut value, &mut len, b"VGA text 80x25");
    }

    print_field(row, column, b"Frame Buffer", &value[..len]);
}

fn print_desktop(row: usize, column: usize) {
    let mut value = [0u8; 32];
    let mut len = 0usize;

    push(&mut value, &mut len, b"PDesk ");
    push(&mut value, &mut len, pdesk::VERSION.as_bytes());
    print_field(row, column, b"Desktop Environment", &value[..len]);
}

fn print_cpu(row: usize, column: usize) {
    let mut value = [0u8; 64];
    let len = cpu::vendor(&mut value);

    print_field(row, column, b"CPU", &value[..len]);
}

fn print_memory(row: usize, column: usize) {
    let mut value = [0u8; 64];
    let mut len = 0usize;
    let total_kb = sysinfo::ram_kb();

    if total_kb == 0 {
        push(&mut value, &mut len, b"unknown");
    } else {
        push_dec(
            &mut value,
            &mut len,
            (sysinfo::used_kb() + 512) / 1024,
        );
        push(&mut value, &mut len, b" MB / ");
        push_dec(&mut value, &mut len, (total_kb + 512) / 1024);
        push(&mut value, &mut len, b" MB");
    }

    print_field(row, column, b"Memory", &value[..len]);
}

fn print_disk(row: usize, column: usize) {
    let mut value = [0u8; 80];
    let mut len = 0usize;

    push(&mut value, &mut len, b"/dsk/");
    push(
        &mut value,
        &mut len,
        &[crate::disk::disk_letter(crate::disk::selected_device())],
    );
    push_dec(
        &mut value,
        &mut len,
        crate::disk::selected_partition_index().max(1) as u64,
    );

    match disk_space() {
        Some((total, free)) => {
            let used = total.saturating_sub(free);

            push(&mut value, &mut len, b" (");
            push_mb(&mut value, &mut len, used);
            push(&mut value, &mut len, b" / ");
            push_mb(&mut value, &mut len, total);
            push(&mut value, &mut len, b")");
        }
        None => {
            push(&mut value, &mut len, b" (unavailable)");
        }
    }

    print_field(row, column, b"Disk", &value[..len]);
}

fn print_nic(row: usize, column: usize) {
    print_field(
        row,
        column,
        b"NIC",
        crate::drivers::net::name().as_bytes(),
    );
}

fn print_locale(row: usize, column: usize) {
    print_field(row, column, b"Locale", crate::locale::code());
}

/// Выводит логотип и сводку и возвращает количество занятых строк.
pub fn show(row: usize) -> usize {
    // В pterm вывод идёт в текстовую консоль, поэтому вместо ASCII-арта
    // печатаем маркер: терминал сам нарисует растровый логотип Perfix.
    // Маркер занимает отдельную строку, поля начинаются под ним.
    let mut first = row;
    let mut used = 0usize;

    let column = if vga::is_capturing() {
        vga::print_at(row, 0, pdesk::terminal::LOGO_MARKER);
        first = row + 1;
        used = 1;
        RASTER_INFO_COLUMN
    } else {
        for (index, line) in LOGO.iter().enumerate() {
            if !line.is_empty() {
                vga::print_at(row + index, LOGO_COLUMN, line);
            }
        }

        ASCII_INFO_COLUMN
    };

    let mut current = 0usize;

    print_field(first + current, column, b"User", crate::auth::username());
    current += 1;
    print_os(first + current, column);
    current += 1;
    print_kernel(first + current, column);
    current += 1;
    print_uptime(first + current, column);
    current += 1;
    print_packages(first + current, column);
    current += 1;
    print_shell(first + current, column);
    current += 1;
    print_framebuffer(first + current, column);
    current += 1;
    print_desktop(first + current, column);
    current += 1;
    print_cpu(first + current, column);
    current += 1;
    print_memory(first + current, column);
    current += 1;
    print_disk(first + current, column);
    current += 1;
    print_nic(first + current, column);
    current += 1;
    print_locale(first + current, column);
    current += 1;

    current + used
}
