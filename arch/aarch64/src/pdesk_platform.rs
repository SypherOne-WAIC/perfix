// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Реализация `pdesk::Platform` для aarch64 (ramfb + UART-ввод + ext4).

use super::*;
use pdesk::{
    App, CommandResult, DirEntry, DiskEntry, InstallError, InstallTarget, Key,
    LoadedText, Mouse, Platform, BUTTON_LEFT,
};

pub struct Aarch64Platform;


static mut MOUSE_X: i32 = 512;
static mut MOUSE_Y: i32 = 384;
static mut MOUSE_BUTTONS: u8 = 0;
static mut CLICK_PENDING: bool = false;

const GUI_ARENA_SIZE: usize = 8 * 1024 * 1024;

#[repr(align(4096))]
struct GuiArena([u8; GUI_ARENA_SIZE]);

static mut GUI_ARENA: GuiArena = GuiArena([0; GUI_ARENA_SIZE]);
static mut GUI_ARENA_NEXT: usize = 0;

pub fn reset_gui_arena() {
    unsafe {
        GUI_ARENA_NEXT = 0;
    }
}

fn russian_upper(code: u8) -> u8 {
    match code {
        0xA0..=0xAF => code - 0x20,
        0xE0..=0xEF => code - 0x50,
        0xF1 => 0xF0,
        _ => code,
    }
}

fn russian_char(code: u16, shift: bool) -> Option<u8> {
    let letter = match code {
        16 => 0xA9, 17 => 0xE6, 18 => 0xE3, 19 => 0xAA, 20 => 0xA5,
        21 => 0xAD, 22 => 0xA3, 23 => 0xE8, 24 => 0xE9, 25 => 0xA7,
        26 => 0xE5, 27 => 0xEA, 30 => 0xE4, 31 => 0xEB, 32 => 0xA2,
        33 => 0xA0, 34 => 0xAF, 35 => 0xE0, 36 => 0xAE, 37 => 0xAB,
        38 => 0xA4, 39 => 0xA6, 40 => 0xED, 41 => 0xF1, 44 => 0xEF,
        45 => 0xE7, 46 => 0xE1, 47 => 0xAC, 48 => 0xA8, 49 => 0xE2,
        50 => 0xEC, 51 => 0xA1, 52 => 0xEE, 53 => b'.',
        2..=11 => {
            let index = (code - 2) as usize;
            let plain = b"1234567890";
            let shifted = b"!\"\xfc;%:?*()";
            return Some(if shift { shifted[index] } else { plain[index] });
        }
        12 => return Some(if shift { b'_' } else { b'-' }),
        13 => return Some(if shift { b'+' } else { b'=' }),
        _ => 0,
    };

    if letter == 0 {
        return None;
    }

    Some(if shift { russian_upper(letter) } else { letter })
}

fn map_linux_key(code: u16) -> Option<Key> {
    const LETTERS: [(u16, u8); 26] = [
        (16, b'q'), (17, b'w'), (18, b'e'), (19, b'r'), (20, b't'), (21, b'y'),
        (22, b'u'), (23, b'i'), (24, b'o'), (25, b'p'), (30, b'a'), (31, b's'),
        (32, b'd'), (33, b'f'), (34, b'g'), (35, b'h'), (36, b'j'), (37, b'k'),
        (38, b'l'), (44, b'z'), (45, b'x'), (46, b'c'), (47, b'v'), (48, b'b'),
        (49, b'n'), (50, b'm'),
    ];
    let shift = crate::input::shift_down();

    if crate::input::layout_russian() {
        if let Some(character) = russian_char(code, shift) {
            return Some(Key::Char(character));
        }
    }

    match code {
        1 => Some(Key::Escape),
        14 => Some(Key::Backspace),
        15 => Some(Key::Tab),
        28 => Some(Key::Enter),
        57 => Some(Key::Char(b' ')),
        103 => Some(Key::ArrowUp),
        108 => Some(Key::ArrowDown),
        105 => Some(Key::ArrowLeft),
        106 => Some(Key::ArrowRight),
        111 => Some(Key::Delete),
        102 => Some(Key::Home),
        107 => Some(Key::End),
        104 => Some(Key::PageUp),
        109 => Some(Key::PageDown),
        2..=11 => {
            const PLAIN: &[u8; 10] = b"1234567890";
            const SHIFTED: &[u8; 10] = b"!@#$%^&*()";
            let index = (code - 2) as usize;
            Some(Key::Char(if shift { SHIFTED[index] } else { PLAIN[index] }))
        }
        12 => Some(Key::Char(if shift { b'_' } else { b'-' })),
        13 => Some(Key::Char(if shift { b'+' } else { b'=' })),
        26 => Some(Key::Char(if shift { b'{' } else { b'[' })),
        27 => Some(Key::Char(if shift { b'}' } else { b']' })),
        39 => Some(Key::Char(if shift { b':' } else { b';' })),
        40 => Some(Key::Char(if shift { b'"' } else { b'\'' })),
        41 => Some(Key::Char(if shift { b'~' } else { b'`' })),
        43 => Some(Key::Char(if shift { b'|' } else { b'\\' })),
        51 => Some(Key::Char(if shift { b'<' } else { b',' })),
        52 => Some(Key::Char(if shift { b'>' } else { b'.' })),
        53 => Some(Key::Char(if shift { b'?' } else { b'/' })),
        _ => LETTERS
            .iter()
            .find(|(key, _)| *key == code)
            .map(|(_, letter)| {
                Key::Char(if shift {
                    letter.to_ascii_uppercase()
                } else {
                    *letter
                })
            }),
    }
}
fn uart_try_read() -> Option<u8> {
    if mmio_read(UART_BASE + 0x18) & (1 << 4) != 0 {
        None
    } else {
        Some(unsafe { core::ptr::read_volatile(UART_BASE as *const u8) })
    }
}

fn uart_wait_byte() -> Option<u8> {
    for _ in 0..20_000_000 {
        if let Some(byte) = uart_try_read() {
            return Some(byte);
        }

        core::hint::spin_loop();
    }

    None
}

fn read_escape() -> Key {
    match uart_wait_byte() {
        None => Key::Escape,
        Some(b'[') => {
            let code = uart_wait_byte().unwrap_or(0);

            match code {
                b'A' => Key::ArrowUp,
                b'B' => Key::ArrowDown,
                b'C' => Key::ArrowRight,
                b'D' => Key::ArrowLeft,
                b'H' => Key::Home,
                b'F' => Key::End,
                b'3' => {
                    let _ = uart_wait_byte();
                    Key::Delete
                }
                _ => Key::Escape,
            }
        }
        Some(b'O') => {
            let code = uart_wait_byte().unwrap_or(0);

            if code == b'P' {
                unsafe {
                    CLICK_PENDING = true;
                }
                Key::Char(b' ')
            } else {
                Key::Escape
            }
        }
        Some(_) => Key::Escape,
    }
}

fn map_path(path: &[u8]) -> &[u8] {
    let path = path.strip_prefix(b"/dsk/a1").unwrap_or(path);
    path.strip_prefix(b"/").unwrap_or(path)
}

fn write_output(out: &mut [u8], text: &[u8]) -> usize {
    let length = text.len().min(out.len());
    out[..length].copy_from_slice(&text[..length]);
    length
}

fn file_inode(name: &[u8]) -> Option<(u32, u64)> {
    if !mount_filesystem() {
        return None;
    }

    let filesystem = unsafe { core::ptr::addr_of!(FILESYSTEM).as_ref()?.as_ref()? };
    let inode = filesystem.find_inode_path(map_path(name)).ok()??;
    let info = filesystem.read_inode(inode).ok()?;
    Some((inode, info.size))
}

const SCREEN_WIDTH: usize = 1024;
const SCREEN_HEIGHT: usize = 768;

#[repr(align(4096))]
struct Shadow([u32; SCREEN_WIDTH * SCREEN_HEIGHT]);

static mut SHADOW: Shadow = Shadow([0; SCREEN_WIDTH * SCREEN_HEIGHT]);

fn shadow_base() -> *mut u32 {
    unsafe { core::ptr::addr_of_mut!(SHADOW.0) as *mut u32 }
}

static mut DIRTY_X0: i32 = SCREEN_WIDTH as i32;
static mut DIRTY_Y0: i32 = SCREEN_HEIGHT as i32;
static mut DIRTY_X1: i32 = -1;
static mut DIRTY_Y1: i32 = -1;

fn shadow_mark_dirty(x: i32, y: i32) {
    unsafe {
        if x < DIRTY_X0 {
            DIRTY_X0 = x;
        }
        if y < DIRTY_Y0 {
            DIRTY_Y0 = y;
        }
        if x > DIRTY_X1 {
            DIRTY_X1 = x;
        }
        if y > DIRTY_Y1 {
            DIRTY_Y1 = y;
        }
    }
}

fn shadow_put(x: i32, y: i32, color: u32) {
    if x < 0 || y < 0 || x as usize >= SCREEN_WIDTH || y as usize >= SCREEN_HEIGHT {
        return;
    }

    shadow_mark_dirty(x, y);

    unsafe {
        shadow_base()
            .add(y as usize * SCREEN_WIDTH + x as usize)
            .write_volatile(color & 0x00ff_ffff);
    }
}

fn shadow_get(x: i32, y: i32) -> u32 {
    if x < 0 || y < 0 || x as usize >= SCREEN_WIDTH || y as usize >= SCREEN_HEIGHT {
        return 0;
    }

    unsafe {
        shadow_base()
            .add(y as usize * SCREEN_WIDTH + x as usize)
            .read_volatile()
            & 0x00ff_ffff
    }
}

fn shadow_fill(x: i32, y: i32, width: i32, height: i32, color: u32) {
    if width <= 0 || height <= 0 {
        return;
    }

    let left = x.max(0) as usize;
    let top = y.max(0) as usize;
    let right = (x.saturating_add(width)).min(SCREEN_WIDTH as i32).max(0) as usize;
    let bottom = (y.saturating_add(height)).min(SCREEN_HEIGHT as i32).max(0) as usize;

    if right <= left || bottom <= top {
        return;
    }

    let color = color & 0x00ff_ffff;
    let base = shadow_base();

    for row in top..bottom {
        unsafe {
            let start = base.add(row * SCREEN_WIDTH + left);
            let line = core::slice::from_raw_parts_mut(start, right - left);
            line.fill(color);
        }
    }

    shadow_mark_dirty(left as i32, top as i32);
    shadow_mark_dirty(right as i32 - 1, bottom as i32 - 1);
}

fn shadow_rect(x: i32, y: i32, width: i32, height: i32, color: u32) {
    for column in x..x.saturating_add(width) {
        shadow_put(column, y, color);
        shadow_put(column, y + height.saturating_sub(1), color);
    }

    for row in y..y.saturating_add(height) {
        shadow_put(x, row, color);
        shadow_put(x + width.saturating_sub(1), row, color);
    }
}

fn shadow_text(x: i32, y: i32, text: &[u8], foreground: u32, background: u32) {
    for (index, &byte) in text.iter().enumerate() {
        let glyph = crate::fbconsole::glyph(byte);
        let origin_x = x + index as i32 * 8;

        for (line, bits) in glyph.iter().enumerate() {
            let row = y + line as i32;
            shadow_fill(origin_x, row, 8, 1, background);

            for pixel in 0..8 {
                if bits & (0x80 >> pixel) != 0 {
                    shadow_put(origin_x + pixel as i32, row, foreground);
                }
            }
        }
    }
}

fn shadow_present() {
    let (framebuffer, _, _) = crate::ramfb::framebuffer();

    if framebuffer == 0 {
        return;
    }

    unsafe {
        let x0 = DIRTY_X0.max(0) as usize;
        let y0 = DIRTY_Y0.max(0) as usize;
        let x1 = DIRTY_X1.min(SCREEN_WIDTH as i32 - 1);
        let y1 = DIRTY_Y1.min(SCREEN_HEIGHT as i32 - 1);

        DIRTY_X0 = SCREEN_WIDTH as i32;
        DIRTY_Y0 = SCREEN_HEIGHT as i32;
        DIRTY_X1 = -1;
        DIRTY_Y1 = -1;

        if x1 < x0 as i32 || y1 < y0 as i32 {
            return;
        }

        let width_bytes = (x1 as usize - x0 + 1) * 4;
        let source = shadow_base() as *const u8;
        let target = framebuffer as *mut u8;

        for row in y0..=y1 as usize {
            let offset = row * SCREEN_WIDTH * 4 + x0 * 4;
            core::ptr::copy_nonoverlapping(
                source.add(offset),
                target.add(offset),
                width_bytes,
            );
        }
    }
}

impl Platform for Aarch64Platform {
    fn screen_size(&mut self) -> (i32, i32) {
        let (_, width, height) = ramfb::framebuffer();
        (width as i32, height as i32)
    }

    fn locale(&mut self) -> &'static [u8] {
        b"ru"
    }

    fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {

        let (screen_width, screen_height) = self.screen_size();
        let left = x.max(0);
        let top = y.max(0);
        let right = x.saturating_add(width.max(0)).min(screen_width);
        let bottom = y.saturating_add(height.max(0)).min(screen_height);

        if right <= left || bottom <= top {
            return;
        }

        shadow_fill(left, top, right - left, bottom - top, color);
    }

    fn draw_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        let (screen_width, screen_height) = self.screen_size();
        let right = x.saturating_add(width.max(0)).min(screen_width);
        let bottom = y.saturating_add(height.max(0)).min(screen_height);

        if x < 0 || y < 0 || right <= x || bottom <= y {
            return;
        }

        shadow_rect(x, y, right - x, bottom - y, color);
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &[u8], foreground: u32, background: u32) {

        if x < 0 || y < 0 {
            return;
        }

        shadow_text(x, y, text, foreground, background);
    }

    fn read_pixel(&mut self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 {
            return 0;
        }

        shadow_get(x, y)
    }

    fn write_pixel(&mut self, x: i32, y: i32, color: u32) {
        if x < 0 || y < 0 {
            return;
        }

        shadow_put(x, y, color);
    }

    fn read_rect(&mut self, x: i32, y: i32, width: i32, height: i32, out: &mut [u32]) {
        for row in 0..height.max(0) as usize {
            for column in 0..width.max(0) as usize {
                let index = row * width.max(0) as usize + column;

                if index < out.len() {
                    out[index] = shadow_get((x.max(0)) + column as i32, (y.max(0)) + row as i32);
                }
            }
        }
    }

    fn write_rect(&mut self, x: i32, y: i32, width: i32, height: i32, data: &[u32]) {
        for row in 0..height.max(0) as usize {
            for column in 0..width.max(0) as usize {
                let index = row * width.max(0) as usize + column;

                if index < data.len() {
                    shadow_put((x.max(0)) + column as i32, (y.max(0)) + row as i32, data[index]);
                }
            }
        }
    }

    fn idle(&mut self) {
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack));
        }
    }

    fn present(&mut self) {
        shadow_present();

    }

    fn read_key(&mut self) -> Option<Key> {
        crate::input::pump();

        if let Some(code) = crate::input::take_key() {
            if let Some(key) = map_linux_key(code) {
                return Some(key);
            }
        }

        let byte = uart_try_read()?;

        let key = match byte {
            0x1b => read_escape(),
            b'\r' | b'\n' => Key::Enter,
            0x7f | 0x08 => Key::Backspace,
            b'\t' => Key::Tab,
            0x11 => Key::Quit,
            0x20..=0x7e => Key::Char(byte),
            _ => return None,
        };

        match key {
            Key::ArrowUp => unsafe {
                MOUSE_Y = (MOUSE_Y - 16).max(0);
            },
            Key::ArrowDown => unsafe {
                MOUSE_Y = (MOUSE_Y + 16).min(767);
            },
            Key::ArrowLeft => unsafe {
                MOUSE_X = (MOUSE_X - 16).max(0);
            },
            Key::ArrowRight => unsafe {
                MOUSE_X = (MOUSE_X + 16).min(1023);
            },
            _ => {}
        }

        Some(key)
    }

    fn mouse(&mut self) -> Mouse {
        crate::input::pump();

        if crate::input::tablet_available() {
            let (x, y, buttons) = crate::input::mouse();
            return Mouse { x, y, buttons };
        }

        let buttons = unsafe {
            let buttons = if CLICK_PENDING { BUTTON_LEFT } else { MOUSE_BUTTONS };
            MOUSE_BUTTONS = buttons;
            CLICK_PENDING = false;
            if buttons != 0 { buttons } else { 0 }
        };

        Mouse {
            x: unsafe { MOUSE_X },
            y: unsafe { MOUSE_Y },
            buttons,
        }
    }

    fn prompt(&mut self, out: &mut [u8]) -> usize {
        let mut buffer = [0u8; 80];
        let length = crate::shell_prompt_text(&mut buffer);
        write_output(out, &buffer[..length])
    }

    fn run_command(
        &mut self,
        command: &[u8],
        output: &mut [u8],
        prompt: &mut [u8],
    ) -> CommandResult {
        let mut start = 0usize;

        while start < command.len() && (command[start] == b' ' || command[start] == b'\t') {
            start += 1;
        }

        let trimmed = &command[start..];
        let first = trimmed
            .iter()
            .position(|&byte| byte == b' ')
            .map(|position| &trimmed[..position])
            .unwrap_or(trimmed);

        for blocked in [
            &b"pdesk"[..],
            &b"guinit"[..],
            &b"tedit"[..],
            &b"mouse"[..],
            &b"wndemo"[..],
            &b"input"[..],
            &b"install"[..],
            &b"setup"[..],
        ] {
            if first == blocked {
                let mut buffer = [0u8; 80];
                let prompt_length = crate::shell_prompt_text(&mut buffer);

                return CommandResult {
                    length: write_output(output, b"run this command from the shell\n"),
                    prompt_length: write_output(prompt, &buffer[..prompt_length]),
                    fullscreen: false,
                };
            }
        }

        crate::capture_begin(output);
        crate::run_command(
            &trimmed,
            unsafe { core::ptr::read_volatile(core::ptr::addr_of!(crate::MEMORY_BASE_GLOBAL)) },
            unsafe { core::ptr::read_volatile(core::ptr::addr_of!(crate::MEMORY_SIZE_GLOBAL)) },
        );
        let length = crate::capture_end();

        let mut buffer = [0u8; 80];
        let prompt_length = crate::shell_prompt_text(&mut buffer);

        CommandResult {
            length,
            prompt_length: write_output(prompt, &buffer[..prompt_length]),
            fullscreen: false,
        }
    }

    fn super_password_required(&mut self) -> bool {
        crate::auth::login_required()
    }

    fn login_required(&mut self) -> bool {
        crate::auth::login_required()
    }

    fn authenticate(&mut self, login: &[u8], password: &[u8]) -> bool {
        crate::auth::authenticate(login, password)
    }

    fn run_elevated_command(
        &mut self,
        command: &[u8],
        password: &[u8],
        output: &mut [u8],
        prompt: &mut [u8],
    ) -> CommandResult {
        if !crate::auth::authorize_password(password) {
            let mut buffer = [0u8; 80];
            let prompt_length = crate::shell_prompt_text(&mut buffer);

            return CommandResult {
                length: write_output(output, b"elev: incorrect password\n"),
                prompt_length: write_output(prompt, &buffer[..prompt_length]),
                fullscreen: false,
            };
        }

        crate::auth::set_elevated(true);
        let result = self.run_command(command, output, prompt);
        crate::auth::set_elevated(false);
        result
    }

    fn list_directory(
        &mut self,
        path: &[u8],
        out: &mut [DirEntry],
    ) -> Result<usize, &'static [u8]> {
        if !mount_filesystem() {
            return Err(&b"no filesystem"[..]);
        }

        let filesystem = unsafe {
            core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref())
        }
        .ok_or(&b"no filesystem"[..])?;

        let relative = map_path(path);
        let inode = if relative.is_empty() {
            2
        } else {
            filesystem.find_inode_path(relative).map_err(|_| &b"lookup failed"[..])?.ok_or(&b"not found"[..])?
        };

        let mut count = 0usize;

        let _ = filesystem.for_each_directory_entry(inode, |child, name, kind| {
            if name == b"." || name == b".." || count >= out.len() {
                return true;
            }

            let info = filesystem.read_inode(child).ok();
            let entry = &mut out[count];
            let length = name.len().min(128);
            entry.name[..length].copy_from_slice(&name[..length]);
            entry.name_len = length;
            entry.is_dir = kind == 2;
            entry.size = info.map(|value| value.size).unwrap_or(0);
            count += 1;
            true
        });

        Ok(count)
    }

    fn disk_list(&mut self, out: &mut [DiskEntry]) -> usize {
        if out.is_empty() {
            return 0;
        }

        out[0].name[..2].copy_from_slice(b"a1");
        out[0].name_len = 2;
        out[0].kind = 2;

        let sectors = if crate::virtio_blk_init() {
            crate::virtio_blk_capacity()
        } else {
            120_000
        };

        out[0].sectors = sectors.min(u32::MAX as u64) as u32;
        1
    }

    fn create_directory(&mut self, path: &[u8]) -> Result<(), &'static [u8]> {
        if !mount_filesystem() {
            return Err(&b"no filesystem"[..]);
        }

        let filesystem = unsafe {
            core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref())
        }
        .ok_or(&b"no filesystem"[..])?;

        filesystem
            .mkdir_path(map_path(path))
            .map(|_| ())
            .map_err(|_| &b"mkdir failed"[..])
    }

    fn remove_path(&mut self, path: &[u8]) -> Result<(), &'static [u8]> {
        if !mount_filesystem() {
            return Err(&b"no filesystem"[..]);
        }

        let filesystem = unsafe {
            core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref())
        }
        .ok_or(&b"no filesystem"[..])?;

        let relative = map_path(path);

        if filesystem.remove_file_path(relative).is_ok() {
            return Ok(());
        }

        filesystem
            .remove_directory_path(relative)
            .map_err(|_| &b"remove failed"[..])
    }

    fn rename_path(&mut self, source: &[u8], destination: &[u8]) -> Result<(), &'static [u8]> {
        self.copy_path(source, destination, true)
    }

    fn copy_path(
        &mut self,
        source: &[u8],
        destination: &[u8],
        moving: bool,
    ) -> Result<(), &'static [u8]> {
        let Some((inode, size)) = file_inode(source) else {
            return Err(&b"file not found"[..]);
        };

        if !mount_filesystem() {
            return Err(&b"no filesystem"[..]);
        }

        let filesystem = unsafe {
            core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref())
        }
        .ok_or(&b"no filesystem"[..])?;

        let Some(buffer_address) = allocate(size.max(1), 16) else {
            return Err(&b"out of memory"[..]);
        };

        let buffer = unsafe {
            core::slice::from_raw_parts_mut(buffer_address as *mut u8, size as usize)
        };

        filesystem.read_file(inode, 0, buffer).map_err(|_| &b"read failed"[..])?;
        filesystem
            .write_file_path(map_path(destination), buffer)
            .map_err(|_| &b"write failed"[..])?;

        if moving {
            filesystem
                .remove_file_path(map_path(source))
                .map_err(|_| &b"remove failed"[..])?;
        }

        Ok(())
    }

    fn reboot(&mut self) -> bool {
        crate::psci_system_reset();
    }

    fn shutdown(&mut self) -> bool {
        super::psci_system_off();
    }

    fn clock(&mut self, out: &mut [u8]) -> usize {
        let Some(seconds) = super::rtc_seconds() else {
            return 0;
        };

        let offset = self.timezone_minutes() as i64 * 60;
        let local = (seconds as i64 + offset).max(0) as u64;
        let (year, month, day, hour, minute, _) = super::timestamp_parts(local);

        let mut text = [0u8; 20];
        let mut length = 0usize;

        let mut push_pair = |value: u64, text: &mut [u8; 20], length: &mut usize| {
            text[*length] = b'0' + ((value / 10) % 10) as u8;
            *length += 1;
            text[*length] = b'0' + (value % 10) as u8;
            *length += 1;
        };

        push_pair(hour, &mut text, &mut length);
        text[length] = b':';
        length += 1;
        push_pair(minute, &mut text, &mut length);
        text[length] = b'\n';
        length += 1;
        push_pair(day, &mut text, &mut length);
        text[length] = b'.';
        length += 1;
        push_pair(month, &mut text, &mut length);
        text[length] = b'.';
        length += 1;

        for shift in [1000u64, 100, 10, 1] {
            text[length] = b'0' + ((year / shift) % 10) as u8;
            length += 1;
        }

        write_output(out, &text[..length])
    }

    fn timezone_minutes(&mut self) -> i32 {
        let Some((inode, size)) = file_inode(b"/etc/timezone") else {
            return 0;
        };

        if size > 16 {
            return 0;
        }

        let filesystem = unsafe {
            core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref())
        };

        let Some(filesystem) = filesystem else {
            return 0;
        };

        let mut buffer = [0u8; 16];
        let Ok(length) = filesystem.read_file(inode, 0, &mut buffer[..size as usize]) else {
            return 0;
        };

        let mut value = 0i32;
        let mut negative = false;
        let mut digits = 0;

        for &byte in &buffer[..length] {
            match byte {
                b'-' => negative = true,
                b'0'..=b'9' => {
                    value = value.saturating_mul(10).saturating_add((byte - b'0') as i32);
                    digits += 1;
                }
                _ => break,
            }
        }

        if digits == 0 {
            return 0;
        }

        if negative { -value } else { value }
    }

    fn timezone_saved(&mut self) -> bool {
        file_inode(b"/etc/timezone").is_some()
    }

    fn set_timezone_minutes(&mut self, minutes: i32) -> bool {
        if !mount_filesystem() {
            return false;
        }

        let filesystem = unsafe {
            core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref())
        };

        let Some(filesystem) = filesystem else {
            return false;
        };

        let mut text = [0u8; 16];
        let mut length = 0usize;
        let mut value = minutes;

        if value < 0 {
            text[length] = b'-';
            length += 1;
            value = -value;
        }

        let mut digits = [0u8; 8];
        let mut count = 0usize;

        if value == 0 {
            digits[0] = b'0';
            count = 1;
        } else {
            while value > 0 {
                digits[count] = b'0' + (value % 10) as u8;
                value /= 10;
                count += 1;
            }
        }

        while count > 0 {
            count -= 1;
            text[length] = digits[count];
            length += 1;
        }

        text[length] = b'\n';
        length += 1;

        filesystem
            .write_file_path(b"etc/timezone", &text[..length])
            .is_ok()
    }

    fn ticks(&mut self) -> u64 {
        unsafe { TICKS }
    }

    fn ticks_per_second(&mut self) -> u64 {
        100
    }

    fn install_targets(&mut self, out: &mut [InstallTarget]) -> usize {
        let Some(sectors) = super::second_disk_sectors() else {
            return 0;
        };

        if out.is_empty() {
            return 0;
        }

        out[0] = InstallTarget {
            number: 1,
            sectors: sectors.min(u32::MAX as u64) as u32,
            ext4: false,
            device: 1,
            // Диск переразмечается самим установщиком (GPT + ESP + ext4).
            needs_mbr: false,
        };
        1
    }

    fn install_perfix(
        &mut self,
        _partition_number: u32,
        format: bool,
        username: &[u8],
        password: &[u8],
        super_password: &[u8],
        timezone_minutes: i32,
        locale: &[u8],
    ) -> Result<(), InstallError> {
        if crate::installer::install_with_options(
            format,
            timezone_minutes,
            locale,
            username,
            password,
            super_password,
        ) {
            Ok(())
        } else {
            Err(InstallError::KernelWriteFailed)
        }
    }

    fn create_mbr(&mut self, _device: u32) -> Result<(), InstallError> {
        // GPT/ESP/ext4 создаются в install_with_options.
        Ok(())
    }

    fn home_dir(&mut self, out: &mut [u8]) -> usize {
        let home = crate::auth::home();

        if home.is_empty() {
            write_output(out, b"/root")
        } else {
            write_output(out, home)
        }
    }

    fn installer_available(&mut self) -> bool {
        super::second_disk_sectors().is_some()
    }

    fn file_size(&mut self, name: &[u8]) -> Result<u64, &'static [u8]> {
        file_inode(name).map(|(_, size)| size).ok_or(&b"file not found"[..])
    }

    fn read_file_range(
        &mut self,
        name: &[u8],
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, &'static [u8]> {
        let Some((inode, _)) = file_inode(name) else {
            return Err(&b"file not found"[..]);
        };

        let filesystem = unsafe {
            core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref())
        }
        .ok_or(&b"no filesystem"[..])?;

        filesystem
            .read_file(inode, offset, out)
            .map_err(|_| &b"read failed"[..])
    }

    fn allocate_buffer(&mut self, size: usize) -> Option<&'static mut [u8]> {

        let aligned = unsafe { (GUI_ARENA_NEXT + 15) & !15 };

        if aligned.checked_add(size)? > GUI_ARENA_SIZE {
            return None;
        }

        unsafe {
            GUI_ARENA_NEXT = aligned + size;
            let base = core::ptr::addr_of_mut!(GUI_ARENA.0) as *mut u8;
            Some(core::slice::from_raw_parts_mut(base.add(aligned), size))
        }

    }

    fn load_text_file(
        &mut self,
        name: &[u8],
        out: &mut [u8],
        path: &mut [u8],
    ) -> Result<LoadedText, &'static [u8]> {
        let Some((inode, size)) = file_inode(name) else {
            let path_text = name;
            let mut path_length = path_text.len().min(path.len());

            if path_text.starts_with(b"/") {
                path[..path_length].copy_from_slice(&path_text[..path_length]);
            } else {
                path[0] = b'/';
                path_length = path_text.len().min(path.len() - 1);
                path[1..1 + path_length].copy_from_slice(&path_text[..path_length]);
                path_length += 1;
            }

            return Ok(LoadedText {
                length: 0,
                existed: false,
                truncated: false,
                path_length,
            });
        };

        let filesystem = unsafe {
            core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref())
        }
        .ok_or(&b"no filesystem"[..])?;

        let length = filesystem.read_file(inode, 0, out).map_err(|_| &b"read failed"[..])?;
        let path_text = name;
        let path_length = path_text.len().min(path.len());
        path[..path_length].copy_from_slice(&path_text[..path_length]);

        Ok(LoadedText {
            length,
            existed: true,
            truncated: (length as u64) < size,
            path_length,
        })
    }

    fn browse(&mut self, url: &[u8], out: &mut [u8]) -> Result<usize, &'static [u8]> {
        let response = crate::http::fetch(url, out, true, 10)?;
        let start = response.body_start;
        let end = response.body_end;
        let length = end.saturating_sub(start);

        if start > 0 {
            out.copy_within(start..end, 0);
        }

        Ok(length)
    }

    fn tcp_connect(&mut self, host: &[u8], port: u16) -> Result<(), &'static [u8]> {
        if !crate::net::ready() {
            return Err(&b"no network device"[..]);
        }

        let address = match crate::net::parse_ipv4(host) {
            Some(address) => address,
            None => crate::net::dns::resolve(host).ok_or(&b"cannot resolve host"[..])?,
        };

        if crate::net::tcp::connect(address, port) {
            Ok(())
        } else {
            Err(&b"cannot connect"[..])
        }
    }

    fn tcp_send(&mut self, data: &[u8]) -> bool {
        crate::net::tcp::send(data)
    }

    fn tcp_receive(&mut self, out: &mut [u8]) -> usize {
        crate::net::tcp::read(out)
    }

    fn tcp_peer_closed(&mut self) -> bool {
        crate::net::tcp::peer_closed()
    }

    fn tcp_close(&mut self) {
        crate::net::tcp::close();
    }

    fn tls_connect(
        &mut self,
        host: &[u8],
        port: u16,
        allow_expired: bool,
    ) -> Result<(), &'static [u8]> {
        self.tcp_connect(host, port)?;

        if let Err(message) = crate::tls::connect_with(host, allow_expired) {
            crate::tls::close();
            return Err(message);
        }

        Ok(())
    }

    fn tls_send(&mut self, data: &[u8]) -> bool {
        crate::tls::send(data)
    }

    fn tls_receive(&mut self, out: &mut [u8]) -> usize {
        crate::tls::read_nonblocking(out)
    }

    fn tls_peer_closed(&mut self) -> bool {
        crate::tls::peer_closed()
    }

    fn tls_close(&mut self) {
        crate::tls::close();
    }

    fn fetch_resource(
        &mut self,
        url: &[u8],
        out: &mut [u8],
        allow_truncate: bool,
    ) -> Result<usize, &'static [u8]> {
        let response = crate::http::fetch(url, out, allow_truncate, 15)?;
        let start = response.body_start;
        let end = response.body_end;
        let length = end.saturating_sub(start);

        if start > 0 {
            out.copy_within(start..end, 0);
        }

        Ok(length)
    }

    fn save_text_file(&mut self, path: &[u8], text: &[u8]) -> Result<usize, &'static [u8]> {
        if !mount_filesystem() {
            return Err(&b"no filesystem"[..]);
        }

        let filesystem = unsafe {
            core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref())
        }
        .ok_or(&b"no filesystem"[..])?;

        filesystem
            .write_file_path(map_path(path), text)
            .map(|_| text.len())
            .map_err(|_| &b"write failed"[..])
    }

    fn save_binary_file(&mut self, path: &[u8], data: &[u8]) -> Result<usize, &'static [u8]> {
        self.save_text_file(path, data)
    }

    fn system_info(&mut self, out: &mut [u8]) -> usize {
        crate::fetch_summary(out)
    }
}

pub fn run() -> bool {
    if !ramfb::active() {
        match ramfb::init(allocate) {
            Ok((framebuffer, _, _)) => {
                ramfb::fill(framebuffer, 0x0014_2030);
                ramfb::set_active(framebuffer);
            }
            Err(_) => return false,
        }
    }

    let _ = mount_filesystem();
    let mut platform = Aarch64Platform;
    let _ = App::Terminal;
    reset_gui_arena();
    pdesk::run(&mut platform);
    true
}
