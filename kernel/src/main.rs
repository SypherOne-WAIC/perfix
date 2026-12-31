// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#![no_std]
#![no_main]

use core::arch::asm;
use core::ffi::c_void;
use core::panic::PanicInfo;

mod version;
mod vga;
mod keyboard;
mod shell;
mod power;
mod gdt;
mod idt;
mod paging;
mod ata;
mod block;
mod fs;
mod disk;
mod fileops;
mod installer;
pub use fs::exfat;
pub use fs::ext4;
mod tedit;
mod locale;
mod fetch;
mod cpu;
mod mtrr;
mod sysinfo;
mod font_cp866;
mod font_8x16;
mod rtc;
mod utf8;
mod mouse;
mod gui;
mod man;
mod pterm;
mod auth;
mod arena;
mod errno;
mod process;
mod signals;
mod tty;
mod exec;
mod sysfile;
mod procfs;
mod poll;
mod futex;
mod usercopy;
mod pci;
mod port;
mod speaker;
mod drivers;
mod net;
mod crypto;
mod tls;
mod timer;
mod browser;
mod http;
mod pfpak;
mod host;
mod pdesk_host;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(
dest: *mut c_void,
value: i32,
count: usize,
) -> *mut c_void {
    unsafe {
        core::arch::asm!(
            "cld",
            "rep stosb",
            inout("edi") dest as usize => _,
            inout("ecx") count => _,
            in("al") value as u8,
            options(nostack, preserves_flags)
        );
    }

    dest
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(
    dest: *mut c_void,
    src: *const c_void,
    count: usize,
) -> *mut c_void {
    if count != 0 {
        unsafe {
            core::arch::asm!(
                "push esi",
                "push edi",
                "mov esi, eax",
                "mov edi, edx",
                "cld",
                "rep movsb",
                "pop edi",
                "pop esi",
                in("eax") src as u32,
                in("edx") dest as u32,
                inout("ecx") count as u32 => _
            );
        }
    }

    dest
}

/// Копирование с возможным перекрытием диапазонов.
///
/// Нужно оптимизированному коду (`copy_within`, срезы и т.п.): без этой
/// функции ядро и pdesk не линкуются с `opt-level > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(
    dest: *mut c_void,
    src: *const c_void,
    count: usize,
) -> *mut c_void {
    if count == 0 || dest as usize == src as usize {
        return dest;
    }

    unsafe {
        if (dest as usize) < (src as usize) {
            core::arch::asm!(
                "push esi",
                "push edi",
                "mov esi, eax",
                "mov edi, edx",
                "cld",
                "rep movsb",
                "pop edi",
                "pop esi",
                in("eax") src as u32,
                in("edx") dest as u32,
                inout("ecx") count as u32 => _
            );
        } else {
            // Копируем с конца, чтобы не затереть ещё не прочитанные байты.
            core::arch::asm!(
                "push esi",
                "push edi",
                "mov esi, eax",
                "mov edi, edx",
                "add esi, ecx",
                "add edi, ecx",
                "dec esi",
                "dec edi",
                "std",
                "rep movsb",
                "cld",
                "pop edi",
                "pop esi",
                in("eax") src as u32,
                in("edx") dest as u32,
                inout("ecx") count as u32 => _
            );
        }
    }

    dest
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(
a: *const c_void,
b: *const c_void,
count: usize,
) -> i32 {
let a = a as *const u8;
let b = b as *const u8;

for i in 0..count {
    let av = unsafe { a.add(i).read() };
    let bv = unsafe { b.add(i).read() };

    if av != bv {
        return av as i32 - bv as i32;
    }
}

0

}

fn mbi_u32(multiboot_info: u32, offset: usize) -> u32 {
    unsafe {
        (multiboot_info as *const u8)
            .add(offset)
            .cast::<u32>()
            .read_unaligned()
    }
}

fn mbi_u8(multiboot_info: u32, offset: usize) -> u8 {
    unsafe { (multiboot_info as *const u8).add(offset).read_volatile() }
}

fn mbi_u64(multiboot_info: u32, offset: usize) -> u64 {
    unsafe {
        (multiboot_info as *const u8)
            .add(offset)
            .cast::<u64>()
            .read_unaligned()
    }
}

fn framebuffer_info(multiboot_info: u32) -> Option<vga::FramebufferInfo> {
    const FLAG_FRAMEBUFFER: u32 = 1 << 12;

    if multiboot_info == 0 {
        return None;
    }

    let flags = mbi_u32(multiboot_info, 0);

    if flags & FLAG_FRAMEBUFFER == 0 {
        return None;
    }

    Some(vga::FramebufferInfo {
        address: mbi_u64(multiboot_info, 88),
        pitch: mbi_u32(multiboot_info, 96),
        width: mbi_u32(multiboot_info, 100),
        height: mbi_u32(multiboot_info, 104),
        bpp: mbi_u8(multiboot_info, 108),
        kind: mbi_u8(multiboot_info, 109),
        red_position: mbi_u8(multiboot_info, 110),
        red_size: mbi_u8(multiboot_info, 111),
        green_position: mbi_u8(multiboot_info, 112),
        green_size: mbi_u8(multiboot_info, 113),
        blue_position: mbi_u8(multiboot_info, 114),
        blue_size: mbi_u8(multiboot_info, 115),
    })
}

/// Перерисовывает область ввода после выбора команды из истории.
fn redraw_input(
    input: &[u8],
    cursor: usize,
    prompt_row: &mut usize,
    row: &mut usize,
    col: &mut usize,
) {
    if *row >= *prompt_row {
        for line in *prompt_row..=*row {
            vga::fill_row(line, vga::COLOR_NORMAL);
        }
    }

    shell::prompt(*prompt_row);
    *row = *prompt_row;
    *col = shell::prompt_width();

    for &byte in input {
        if *col >= vga::width() {
            *row += 1;

            if *row >= vga::height() {
                vga::scroll_screen();
                *row = vga::height() - 1;
                *prompt_row = prompt_row.saturating_sub(1);
            }

            *col = 0;
        }

        vga::print_at(*row, *col, &[byte]);
        *col += 1;
    }

    let (cursor_row, cursor_col) = input_cursor_position(*prompt_row, cursor);
    vga::set_cursor(cursor_row, cursor_col);
}

/// Экранная позиция каретки после `cursor` символов ввода.
fn input_cursor_position(prompt_row: usize, cursor: usize) -> (usize, usize) {
    let mut row = prompt_row;
    let mut col = shell::prompt_width();

    for _ in 0..cursor {
        if col >= vga::width() {
            row += 1;
            col = 0;
        }

        col += 1;
    }

    if col >= vga::width() {
        row += 1;
        col = 0;
    }

    (row, col)
}

#[unsafe(no_mangle)]
pub extern "C" fn perfix_main(multiboot_info: u32) -> ! {
sysinfo::init(multiboot_info);

let framebuffer = framebuffer_info(multiboot_info);

let (framebuffer_address, framebuffer_size) = match &framebuffer {
    Some(info) => (
        info.address,
        info.pitch as u64 * info.height as u64,
    ),
    None => (0, 0),
};

unsafe {
gdt::init();
idt::init();
cpu::init_features();
paging::init(framebuffer_address, framebuffer_size);
process::init();
tty::init();
arena::init();
}

installer::init(multiboot_info);
pci::init();
// Звуковая карта опрашивается без прерываний; если AC'97 нет,
// инициализация просто возвращает false и звук остаётся недоступен.
drivers::audio::init();
// Блочные устройства перечисляются до первого обращения к разделам:
// установщик и автоподключение уже работают через таблицу дисков.
block::init();
installer::detect_installed();
// Системный ext4-раздел подключается автоматически, как и том exFAT.
disk::auto_select();
// Часовой пояс хранится в /etc/timezone и применяется до запуска pdesk,
// чтобы часы в доке и команда time сразу показывали местное время.
rtc::load_timezone();
// Язык интерфейса выбирается при установке; pdesk читает его через
// Platform::locale(). До чтения файла действует английский.
locale::init();
net::init();

// Видеопамять на реальном железе обычно некэшируемая. Write-combining
// заметно ускоряет перерисовку pdesk (особенно перетаскивание окон).
mtrr::init(framebuffer_address, framebuffer_size);

vga::init(framebuffer);

// В текстовом режиме стандартный шрифт VGA не содержит кириллицы,
// поэтому догружаем глифы CP866. В framebuffer-режиме используется
// полная таблица font_8x16.
vga::load_glyphs(&font_cp866::GLYPHS);

// Калибруем TSC заранее, чтобы первый ping не ждал измерения частоты.
timer::init();

// USB-контроллер опрашивается из основного цикла, как и PS/2.
// Отсутствие USB не мешает работе: встроенные клавиатура и мышь
// продолжают обслуживаться драйверами i8042.
drivers::usb::init();

block::scan_usb();

// PS/2-мышь опрашивается из основного цикла, прерывания не используются.
let (mouse_area_width, mouse_area_height) = if vga::is_graphics() {
    (vga::pixel_width(), vga::pixel_height())
} else {
    (vga::width() * 8, vga::height() * 16)
};

mouse::init(mouse_area_width, mouse_area_height);

// Учётные записи читаются с уже выбранного системного раздела. На
// установочном носителе их нет — тогда вход не запрашивается и система
// работает от имени root, как раньше.
auth::init();

// Начиная с 0.3.0 графическая оболочка запускается автоматически. На
// установленной системе pdesk сам показывает экран входа; если графика
// недоступна или пользователь нажал Esc, ниже остаётся текстовый login.
if vga::is_graphics() {
    // Графическая оболочка живёт в ring 3 (/bin/pdesk). Если её нет на
    // диске (установочный носитель) или ELF не загрузился, остаётся
    // встроенная копия gui::run().
    vga::hide_cursor();
    mouse::set_bounds(vga::pixel_width(), vga::pixel_height());
    let mark = arena::mark();
    let width = vga::pixel_width();
    let height = vga::pixel_height();
    let shadow_size = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4));
    let mut shadow_active = false;
    if let Some(size) = shadow_size {
        if let Some(buffer) = arena::allocate(size, 4) {
            shadow_active = vga::gui_shadow_begin(width, height, buffer);
        }
    }
    let started = exec::run_path(b"/bin/pdesk");
    if shadow_active {
        vga::gui_shadow_end();
    }
    arena::release(mark);
    vga::clear_screen();
    if started != 0 {
        let _ = gui::run();
    }
}

if auth::login_required() && !auth::logged_in() {
    auth::login();
}

let home = auth::home();

if !home.is_empty() {
    shell::set_initial_directory(home);
}

shell::show_screen(None);


const INPUT_CAPACITY: usize = shell::INPUT_CAPACITY;

let mut input = [0u8; INPUT_CAPACITY];
let mut draft = [0u8; INPUT_CAPACITY];
let mut draft_len = 0usize;
let mut history_pos: Option<usize> = None;
let mut len = 0usize;
// Позиция каретки в строке ввода (0..=len), как в tedit.
let mut cursor = 0usize;
let mut row = 6usize;
// Строка, с которой начинается текущий ввод: Backspace не должен
// стирать приглашение и предыдущий вывод.
let mut prompt_row = row;
let mut col = shell::prompt_width();
vga::set_cursor(prompt_row, col);

loop {
    match keyboard::read_key() {
        keyboard::Key::Enter => {
            vga::hide_cursor();
            shell::execute(&input[..len], &mut row);

            if len > 0 {
                shell::history_add(&input[..len]);
            }

            history_pos = None;
            draft_len = 0;

            input = [0u8; INPUT_CAPACITY];
            len = 0;
            cursor = 0;
            prompt_row = row;
            col = shell::prompt_width();
            vga::set_cursor(prompt_row, col);
        }

        keyboard::Key::LayoutChanged => {
            // Приглашение показывает раскладку, поэтому перерисовываем
            // его вместе со строкой ввода.
            redraw_input(&input[..len], cursor, &mut prompt_row, &mut row, &mut col);
        }

        keyboard::Key::ArrowUp => {
            let count = shell::history_len();

            if count > 0 {
                let target = match history_pos {
                    Some(position) => position.saturating_sub(1),
                    None => {
                        draft[..len].copy_from_slice(&input[..len]);
                        draft_len = len;
                        count - 1
                    }
                };

                if let Some(entry) = shell::history_get(target) {
                    let entry_len = entry.len().min(INPUT_CAPACITY);

                    input = [0u8; INPUT_CAPACITY];
                    input[..entry_len].copy_from_slice(&entry[..entry_len]);
                    len = entry_len;
                    cursor = len;
                    history_pos = Some(target);

                    redraw_input(
                        &input[..len],
                        cursor,
                        &mut prompt_row,
                        &mut row,
                        &mut col,
                    );
                }
            }
        }

        keyboard::Key::ArrowDown => {
            if let Some(position) = history_pos {
                let count = shell::history_len();

                if position + 1 < count {
                    let target = position + 1;

                    if let Some(entry) = shell::history_get(target) {
                        let entry_len = entry.len().min(INPUT_CAPACITY);

                        input = [0u8; INPUT_CAPACITY];
                        input[..entry_len].copy_from_slice(&entry[..entry_len]);
                        len = entry_len;
                        cursor = len;
                        history_pos = Some(target);

                        redraw_input(
                            &input[..len],
                            cursor,
                            &mut prompt_row,
                            &mut row,
                            &mut col,
                        );
                    }
                } else {
                    // Возвращаемся к строке, которую набирали до истории.
                    history_pos = None;
                    let draft_length = draft_len.min(INPUT_CAPACITY);

                    input = [0u8; INPUT_CAPACITY];
                    input[..draft_length]
                        .copy_from_slice(&draft[..draft_length]);
                    len = draft_length;
                    cursor = len;

                    redraw_input(
                        &input[..len],
                        cursor,
                        &mut prompt_row,
                        &mut row,
                        &mut col,
                    );
                }
            }
        }

        keyboard::Key::ArrowLeft => {
            if cursor > 0 {
                cursor -= 1;
                let (cursor_row, cursor_col) =
                    input_cursor_position(prompt_row, cursor);
                vga::set_cursor(cursor_row, cursor_col);
            }
        }

        keyboard::Key::ArrowRight => {
            if cursor < len {
                cursor += 1;
                let (cursor_row, cursor_col) =
                    input_cursor_position(prompt_row, cursor);
                vga::set_cursor(cursor_row, cursor_col);
            }
        }

        keyboard::Key::Home => {
            cursor = 0;
            let (cursor_row, cursor_col) =
                input_cursor_position(prompt_row, cursor);
            vga::set_cursor(cursor_row, cursor_col);
        }

        keyboard::Key::End => {
            cursor = len;
            let (cursor_row, cursor_col) =
                input_cursor_position(prompt_row, cursor);
            vga::set_cursor(cursor_row, cursor_col);
        }

        keyboard::Key::Backspace => {
            if cursor > 0 {
                input.copy_within(cursor..len, cursor - 1);
                len -= 1;
                cursor -= 1;
                redraw_input(&input[..len], cursor, &mut prompt_row, &mut row, &mut col);
            }
        }

        keyboard::Key::Delete => {
            if cursor < len {
                input.copy_within(cursor + 1..len, cursor);
                len -= 1;
                redraw_input(&input[..len], cursor, &mut prompt_row, &mut row, &mut col);
            }
        }

        keyboard::Key::Character(ch) => {
            if len < input.len() {
                input.copy_within(cursor..len, cursor + 1);
                input[cursor] = ch;
                len += 1;
                cursor += 1;
                redraw_input(&input[..len], cursor, &mut prompt_row, &mut row, &mut col);
            }
        }

        keyboard::Key::None => {
            // Обслуживаем сеть в простое, чтобы DHCP завершился и без GUI.
            net::poll();

            unsafe {
                asm!("pause", options(nomem, nostack, preserves_flags));
            }
        }

        // Специальные клавиши игнорируются в командной строке.
        _ => {}
    }
}

fn test_ext4() {
    use crate::fs::ext4::{AtaDevice, Ext4};

    let device = AtaDevice::selected();
     let partition_start = crate::disk::selected_lba();
     let partition_sectors = crate::disk::selected_sectors();

    match Ext4::mount(
    &device,
    partition_start,
    partition_sectors,
) {
        Ok(ext4) => {
            // Файловая система распознана.
            let _block_size = ext4.block_size();
            let _blocks = ext4.blocks_count();
        }
        Err(_) => {
            // Не удалось подключить ext4.
        }
    }
}

}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
loop {
unsafe {
asm!("cli", "hlt", options(nomem, nostack));
}
}
}