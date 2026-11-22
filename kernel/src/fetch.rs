//! Команда `fetch`: краткая сводка о системе.
//!
//! [`summary`] собирает те же данные в виде строк `label: value`, которые
//! использует не только консольная команда, но и вкладка About приложения
//! preferences в pdesk.

use crate::cpu;
use crate::fs;
use crate::sysinfo;
use crate::version;
use crate::vga;

const LABEL_COLUMN: usize = 2;
const VALUE_COLUMN: usize = 16;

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

    let space_info = match crate::disk::selected_kind() {
        crate::disk::FsKind::Ext4 => fs::ext4::space_info(),
        crate::disk::FsKind::Exfat => fs::filesystems()[0]
            .space_info()
            .map_err(|_| fs::ext4::Ext4Error::Io),
        crate::disk::FsKind::Other => Err(fs::ext4::Ext4Error::Io),
    };

    match space_info {
        Ok((total, free)) => {
            push_size(&mut space, &mut space_len, free);
            push(&mut space, &mut space_len, b" free / ");
            push_size(&mut space, &mut space_len, total);
            push(&mut space, &mut space_len, b" total");
        }
        Err(_) => {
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

/// Выводит сводку и возвращает количество строк.
pub fn show(row: usize) -> usize {
    let mut text = [0u8; 320];
    let length = summary(&mut text);
    let mut line_number = 0usize;

    for line in text[..length].split(|&byte| byte == b'\n') {
        if line.is_empty() {
            continue;
        }

        match line.iter().position(|&byte| byte == b':') {
            Some(colon) => {
                vga::print_at(row + line_number, LABEL_COLUMN, &line[..colon + 1]);
                vga::print_at(
                    row + line_number,
                    VALUE_COLUMN,
                    &line[(colon + 2).min(line.len())..],
                );
            }
            None => {
                vga::print_at(row + line_number, LABEL_COLUMN, line);
            }
        }

        line_number += 1;
    }

    line_number
}
