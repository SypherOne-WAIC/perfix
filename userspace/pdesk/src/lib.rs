// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Пользовательская графическая оболочка pdesk (ring 3).
//!
//! Оболочка собрана из crate `pdesk` и работает через хост-вызов ядра
//! `0x510`: каждая операция [`pdesk::Platform`] упаковывается в
//! [`HostCall`], ядро проверяет буферы и возвращает результат.

#![no_std]

use core::ffi::{c_char, c_int};

use pdesk::hostabi::*;
use pdesk::{
    CommandResult, DirEntry, DiskEntry, InstallError, InstallTarget, Key, LoadedText,
    Mouse, Platform,
};
use pdesk::terminal::Terminal;
use pdesk::window::Rect;

static mut ERROR_BUFFER: [u8; HOST_MESSAGE] = [0; HOST_MESSAGE];
static mut LOCALE_BUFFER: [u8; 32] = [0; 32];

unsafe extern "C" {
    fn malloc(size: usize) -> *mut u8;
    fn free(pointer: *mut u8);
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    unsafe {
        let result: i32;
        core::arch::asm!(
            "int 0x80",
            inlateout("eax") 1i32 => result,
            in("ebx") 134u32,
            options(nostack),
        );
        let _ = result;
    }
    loop {
        unsafe { core::arch::asm!("hlt", options(nomem, nostack, preserves_flags)) }
    }
}

unsafe fn kernel_call(call: &mut HostCall) -> i32 {
    let result: i32;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("eax") HOST_SYSCALL as i32 => result,
            in("ebx") (call as *mut HostCall) as u32,
            options(nostack),
        );
    }
    result
}

fn error_of(call: &HostCall) -> &'static [u8] {
    let length = (call.msg_len as usize).min(HOST_MESSAGE);

    if length == 0 {
        return b"operation failed";
    }

    unsafe {
        let pointer = core::ptr::addr_of_mut!(ERROR_BUFFER) as *mut u8;
        core::ptr::copy_nonoverlapping(call.msg.as_ptr(), pointer, length);
        core::slice::from_raw_parts(pointer, length)
    }
}

fn encode_key(key: Key) -> (u32, u32) {
    match key {
        Key::Char(byte) => (KEY_CHAR, byte as u32),
        Key::Enter => (KEY_ENTER, 0),
        Key::Backspace => (KEY_BACKSPACE, 0),
        Key::Tab => (KEY_TAB, 0),
        Key::Escape => (KEY_ESCAPE, 0),
        Key::Delete => (KEY_DELETE, 0),
        Key::Home => (KEY_HOME, 0),
        Key::End => (KEY_END, 0),
        Key::ArrowUp => (KEY_ARROW_UP, 0),
        Key::ArrowDown => (KEY_ARROW_DOWN, 0),
        Key::ArrowLeft => (KEY_ARROW_LEFT, 0),
        Key::ArrowRight => (KEY_ARROW_RIGHT, 0),
        Key::PageUp => (KEY_PAGE_UP, 0),
        Key::PageDown => (KEY_PAGE_DOWN, 0),
        Key::Control(letter) => (KEY_CONTROL, letter as u32),
        Key::LayoutChanged => (KEY_LAYOUT_CHANGED, 0),
        Key::Quit => (KEY_QUIT, 0),
        Key::Screenshot => (KEY_SCREENSHOT, 0),
    }
}

fn decode_key(code: u32, value: u32) -> Option<Key> {
    match code {
        0 => None,
        KEY_CHAR => Some(Key::Char(value as u8)),
        KEY_ENTER => Some(Key::Enter),
        KEY_BACKSPACE => Some(Key::Backspace),
        KEY_TAB => Some(Key::Tab),
        KEY_ESCAPE => Some(Key::Escape),
        KEY_DELETE => Some(Key::Delete),
        KEY_HOME => Some(Key::Home),
        KEY_END => Some(Key::End),
        KEY_ARROW_UP => Some(Key::ArrowUp),
        KEY_ARROW_DOWN => Some(Key::ArrowDown),
        KEY_ARROW_LEFT => Some(Key::ArrowLeft),
        KEY_ARROW_RIGHT => Some(Key::ArrowRight),
        KEY_PAGE_UP => Some(Key::PageUp),
        KEY_PAGE_DOWN => Some(Key::PageDown),
        KEY_CONTROL => Some(Key::Control(value as u8)),
        KEY_LAYOUT_CHANGED => Some(Key::LayoutChanged),
        KEY_QUIT => Some(Key::Quit),
        KEY_SCREENSHOT => Some(Key::Screenshot),
        _ => None,
    }
}

fn install_error_from_code(code: u32) -> InstallError {
    match code {
        0 => InstallError::NoPayload,
        1 => InstallError::PartitionNotFound,
        2 => InstallError::NotExt4,
        3 => InstallError::NotMbr,
        4 => InstallError::NoGap,
        5 => InstallError::MountFailed,
        6 => InstallError::KernelWriteFailed,
        7 => InstallError::BootWriteFailed,
        8 => InstallError::CoreWriteFailed,
        9 => InstallError::GrubConfigWriteFailed,
        10 => InstallError::MarkerWriteFailed,
        11 => InstallError::AccountsWriteFailed,
        12 => InstallError::SystemFilesWriteFailed,
        13 => InstallError::InvalidCredentials,
        14 => InstallError::FormatFailed,
        15 => InstallError::MbrExists,
        16 => InstallError::DiskTooSmall,
        _ => InstallError::CreateMbrFailed,
    }
}

pub struct HostPlatform;

impl HostPlatform {
    fn output_text(&mut self, op: u32, out: &mut [u8]) -> usize {
        let mut call = HostCall::empty();
        call.op = op;
        call.ptr[0] = out.as_mut_ptr() as u32;
        call.len[0] = out.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return 0;
        }

        (call.out[0] as usize).min(out.len())
    }

    fn send_key(&mut self, key: Key) {
        let (code, value) = encode_key(key);
        let mut call = HostCall::empty();
        call.op = OP_SESSION_KEY;
        call.a[0] = code as i32;
        call.a[1] = value as i32;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn drain_session(&mut self, terminal: &mut Terminal) {
        let mut buffer = [0u8; 4096];

        loop {
            let mut call = HostCall::empty();
            call.op = OP_SESSION_READ;
            call.ptr[0] = buffer.as_mut_ptr() as u32;
            call.len[0] = buffer.len() as u32;
            let result = unsafe { kernel_call(&mut call) };
            let length = (call.out[0] as usize).min(buffer.len());

            if result <= 0 || length == 0 {
                break;
            }

            terminal.session_feed(&buffer[..length]);
            pdesk::repaint_interactive(self);
        }
    }

    fn run_local_cat(&mut self, terminal: &mut Terminal) {
        let mut line = [0u8; 256];
        let mut length = 0usize;

        loop {
            let mut changed = false;
            let mut finished = false;

            if pdesk::interactive_terminal_focused() {
                while let Some(key) = self.read_key() {
                    match key {
                        Key::Enter => {
                            terminal.session_feed(b"\r\n");

                            if length > 0 {
                                terminal.session_feed(&line[..length]);
                            }

                            terminal.session_feed(b"\r\n");
                            length = 0;
                            changed = true;
                        }
                        Key::Backspace => {
                            if length > 0 {
                                length -= 1;
                                terminal.session_feed(b"\x08 \x08");
                                changed = true;
                            }
                        }
                        Key::Char(byte) => {
                            if length < line.len() {
                                line[length] = byte;
                                length += 1;
                                terminal.session_feed(&[byte]);
                                changed = true;
                            }
                        }
                        Key::Control(b'c') => {
                            terminal.session_feed(b"^C\r\n");
                            changed = true;
                            finished = true;
                            break;
                        }
                        Key::Control(b'd') => {
                            if length > 0 {
                                terminal.session_feed(&line[..length]);
                                length = 0;
                                changed = true;
                            } else {
                                finished = true;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }

            if changed {
                pdesk::repaint_interactive(self);
            }

            if finished {
                break;
            }

            pdesk::pump_interactive(self);
            self.idle();
        }
    }

    fn run_child_session(&mut self, terminal: &mut Terminal) {
        loop {
            self.drain_session(terminal);

            if pdesk::interactive_terminal_focused() {
                while let Some(key) = self.read_key() {
                    self.send_key(key);
                }
            }

            pdesk::pump_interactive(self);

            let mut call = HostCall::empty();
            call.op = OP_SESSION_POLL;
            let result = unsafe { kernel_call(&mut call) };

            if result >= 0 && call.out[0] != 0 {
                break;
            }

            self.idle();
        }

        self.drain_session(terminal);
    }
}

impl Platform for HostPlatform {
    fn screen_size(&mut self) -> (i32, i32) {
        let mut call = HostCall::empty();
        call.op = OP_SCREEN_SIZE;
        unsafe {
            kernel_call(&mut call);
        }
        (call.out[0] as i32, call.out[1] as i32)
    }

    fn locale(&mut self) -> &'static [u8] {
        let mut call = HostCall::empty();
        call.op = OP_LOCALE;
        unsafe {
            let pointer = core::ptr::addr_of_mut!(LOCALE_BUFFER) as *mut u8;
            call.ptr[0] = pointer as u32;
            call.len[0] = 32;
            let result = kernel_call(&mut call);

            if result < 0 {
                return b"en";
            }

            let length = (call.out[0] as usize).min(32);
            core::slice::from_raw_parts(pointer, length)
        }
    }

    fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        let mut call = HostCall::empty();
        call.op = OP_FILL_RECT;
        call.a[0] = x;
        call.a[1] = y;
        call.a[2] = width;
        call.a[3] = height;
        call.a[4] = color as i32;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn draw_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        let mut call = HostCall::empty();
        call.op = OP_DRAW_RECT;
        call.a[0] = x;
        call.a[1] = y;
        call.a[2] = width;
        call.a[3] = height;
        call.a[4] = color as i32;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &[u8], foreground: u32, background: u32) {
        let mut call = HostCall::empty();
        call.op = OP_DRAW_TEXT;
        call.a[0] = x;
        call.a[1] = y;
        call.a[2] = foreground as i32;
        call.a[3] = background as i32;
        call.ptr[0] = text.as_ptr() as u32;
        call.len[0] = text.len() as u32;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn read_pixel(&mut self, x: i32, y: i32) -> u32 {
        let mut call = HostCall::empty();
        call.op = OP_READ_PIXEL;
        call.a[0] = x;
        call.a[1] = y;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0]
    }

    fn write_pixel(&mut self, x: i32, y: i32, color: u32) {
        let mut call = HostCall::empty();
        call.op = OP_WRITE_PIXEL;
        call.a[0] = x;
        call.a[1] = y;
        call.a[2] = color as i32;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn read_rect(&mut self, x: i32, y: i32, width: i32, height: i32, out: &mut [u32]) {
        let mut call = HostCall::empty();
        call.op = OP_READ_RECT;
        call.a[0] = x;
        call.a[1] = y;
        call.a[2] = width;
        call.a[3] = height;
        call.ptr[0] = out.as_mut_ptr() as u32;
        call.len[0] = out.len() as u32 * 4;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn write_rect(&mut self, x: i32, y: i32, width: i32, height: i32, data: &[u32]) {
        let mut call = HostCall::empty();
        call.op = OP_WRITE_RECT;
        call.a[0] = x;
        call.a[1] = y;
        call.a[2] = width;
        call.a[3] = height;
        call.ptr[0] = data.as_ptr() as u32;
        call.len[0] = data.len() as u32 * 4;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn present(&mut self) {
        let mut call = HostCall::empty();
        call.op = OP_PRESENT;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn read_key(&mut self) -> Option<Key> {
        let mut call = HostCall::empty();
        call.op = OP_READ_KEY;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return None;
        }

        decode_key(call.out[0], call.out[1])
    }

    fn mouse(&mut self) -> Mouse {
        let mut call = HostCall::empty();
        call.op = OP_MOUSE;
        unsafe {
            kernel_call(&mut call);
        }
        Mouse {
            x: call.out[0] as i32,
            y: call.out[1] as i32,
            buttons: call.out[2] as u8,
        }
    }

    fn timezone_minutes(&mut self) -> i32 {
        let mut call = HostCall::empty();
        call.op = OP_TIMEZONE_MINUTES;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0] as i32
    }

    fn timezone_saved(&mut self) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_TIMEZONE_SAVED;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0] != 0
    }

    fn set_timezone_minutes(&mut self, minutes: i32) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_SET_TIMEZONE_MINUTES;
        call.a[0] = minutes;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0] != 0
    }

    fn system_info(&mut self, out: &mut [u8]) -> usize {
        self.output_text(OP_SYSTEM_INFO, out)
    }

    fn prompt(&mut self, out: &mut [u8]) -> usize {
        self.output_text(OP_PROMPT, out)
    }

    fn run_command(
        &mut self,
        command: &[u8],
        output: &mut [u8],
        prompt: &mut [u8],
    ) -> CommandResult {
        let mut call = HostCall::empty();
        call.op = OP_RUN_COMMAND;
        call.ptr[0] = command.as_ptr() as u32;
        call.len[0] = command.len() as u32;
        call.ptr[1] = output.as_mut_ptr() as u32;
        call.len[1] = output.len() as u32;
        call.ptr[2] = prompt.as_mut_ptr() as u32;
        call.len[2] = prompt.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return CommandResult::default();
        }

        CommandResult {
            length: (call.out[0] as usize).min(output.len()),
            prompt_length: (call.out[1] as usize).min(prompt.len()),
            fullscreen: call.out[2] != 0,
        }
    }

    fn is_interactive_command(&mut self, command: &[u8]) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_IS_INTERACTIVE_COMMAND;
        call.ptr[0] = command.as_ptr() as u32;
        call.len[0] = command.len() as u32;
        let result = unsafe { kernel_call(&mut call) };
        result >= 0 && call.out[0] != 0
    }

    fn run_interactive(
        &mut self,
        command: &[u8],
        terminal: &mut Terminal,
        _area: Rect,
    ) -> CommandResult {
        terminal.begin_session();

        let mut call = HostCall::empty();
        call.op = OP_SESSION_START;
        call.ptr[0] = command.as_ptr() as u32;
        call.len[0] = command.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            terminal.session_feed(b"exec: program not found\n");
            pdesk::repaint_interactive(self);
            terminal.end_session();
            return CommandResult::default();
        }

        pdesk::repaint_interactive(self);

        if result == 0 {
            self.run_local_cat(terminal);
        } else {
            self.run_child_session(terminal);
        }

        terminal.end_session();

        // Закрываем сеанс и в ядре: иначе следующий вывод (например,
        // команда после `elev`) продолжил бы уходить в кольцо сеанса
        // вместо буфера захвата терминала.
        let mut call = HostCall::empty();
        call.op = OP_SESSION_END;
        unsafe {
            kernel_call(&mut call);
        }

        CommandResult::default()
    }

    fn super_password_required(&mut self) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_SUPER_PASSWORD_REQUIRED;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0] != 0
    }

    fn login_required(&mut self) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_LOGIN_REQUIRED;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0] != 0
    }

    fn authenticate(&mut self, login: &[u8], password: &[u8]) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_AUTHENTICATE;
        call.ptr[0] = login.as_ptr() as u32;
        call.len[0] = login.len() as u32;
        call.ptr[1] = password.as_ptr() as u32;
        call.len[1] = password.len() as u32;
        let result = unsafe { kernel_call(&mut call) };
        result >= 0 && call.out[0] != 0
    }

    fn run_elevated_command(
        &mut self,
        command: &[u8],
        password: &[u8],
        output: &mut [u8],
        prompt: &mut [u8],
    ) -> CommandResult {
        let mut call = HostCall::empty();
        call.op = OP_RUN_ELEVATED_COMMAND;
        call.ptr[0] = command.as_ptr() as u32;
        call.len[0] = command.len() as u32;
        call.ptr[1] = password.as_ptr() as u32;
        call.len[1] = password.len() as u32;
        call.ptr[2] = output.as_mut_ptr() as u32;
        call.len[2] = output.len() as u32;
        call.ptr[3] = prompt.as_mut_ptr() as u32;
        call.len[3] = prompt.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return CommandResult::default();
        }

        CommandResult {
            length: (call.out[0] as usize).min(output.len()),
            prompt_length: (call.out[1] as usize).min(prompt.len()),
            fullscreen: call.out[2] != 0,
        }
    }

    fn list_directory(
        &mut self,
        path: &[u8],
        out: &mut [DirEntry],
    ) -> Result<usize, &'static [u8]> {
        if out.is_empty() {
            return Ok(0);
        }

        let bytes = out.len() * core::mem::size_of::<WireDirEntry>();
        let wire = unsafe { malloc(bytes) };

        if wire.is_null() {
            return Err(b"not enough memory");
        }

        let mut call = HostCall::empty();
        call.op = OP_LIST_DIRECTORY;
        call.ptr[0] = path.as_ptr() as u32;
        call.len[0] = path.len() as u32;
        call.ptr[1] = wire as u32;
        call.len[1] = bytes as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            let message = error_of(&call);
            unsafe { free(wire) };
            return Err(message);
        }

        let count = (call.out[0] as usize).min(out.len());

        for index in 0..count {
            let entry = unsafe {
                core::ptr::read_unaligned(
                    wire.add(index * core::mem::size_of::<WireDirEntry>())
                        as *const WireDirEntry,
                )
            };
            out[index] = DirEntry::EMPTY;
            let name_len = (entry.name_len as usize).min(out[index].name.len());
            out[index].name[..name_len].copy_from_slice(&entry.name[..name_len]);
            out[index].name_len = name_len;
            out[index].is_dir = entry.is_dir != 0;
            out[index].size =
                (entry.size_lo as u64) | ((entry.size_hi as u64) << 32);
        }

        unsafe { free(wire) };
        Ok(count)
    }

    fn disk_list(&mut self, out: &mut [DiskEntry]) -> usize {
        if out.is_empty() {
            return 0;
        }

        let bytes = out.len() * core::mem::size_of::<WireDiskEntry>();
        let wire = unsafe { malloc(bytes) };

        if wire.is_null() {
            return 0;
        }

        let mut call = HostCall::empty();
        call.op = OP_DISK_LIST;
        call.ptr[0] = wire as u32;
        call.len[0] = bytes as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            unsafe { free(wire) };
            return 0;
        }

        let count = (call.out[0] as usize).min(out.len());

        for index in 0..count {
            let entry = unsafe {
                core::ptr::read_unaligned(
                    wire.add(index * core::mem::size_of::<WireDiskEntry>())
                        as *const WireDiskEntry,
                )
            };
            out[index] = DiskEntry::EMPTY;
            let name_len = (entry.name_len as usize).min(out[index].name.len());
            out[index].name[..name_len].copy_from_slice(&entry.name[..name_len]);
            out[index].name_len = name_len;
            out[index].kind = entry.kind as u8;
            out[index].sectors = entry.sectors;
        }

        unsafe { free(wire) };
        count
    }

    fn create_directory(&mut self, path: &[u8]) -> Result<(), &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_CREATE_DIRECTORY;
        call.ptr[0] = path.as_ptr() as u32;
        call.len[0] = path.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            Err(error_of(&call))
        } else {
            Ok(())
        }
    }

    fn remove_path(&mut self, path: &[u8]) -> Result<(), &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_REMOVE_PATH;
        call.ptr[0] = path.as_ptr() as u32;
        call.len[0] = path.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            Err(error_of(&call))
        } else {
            Ok(())
        }
    }

    fn rename_path(
        &mut self,
        source: &[u8],
        destination: &[u8],
    ) -> Result<(), &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_RENAME_PATH;
        call.ptr[0] = source.as_ptr() as u32;
        call.len[0] = source.len() as u32;
        call.ptr[1] = destination.as_ptr() as u32;
        call.len[1] = destination.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            Err(error_of(&call))
        } else {
            Ok(())
        }
    }

    fn copy_path(
        &mut self,
        source: &[u8],
        destination: &[u8],
        moving: bool,
    ) -> Result<(), &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_COPY_PATH;
        call.a[0] = moving as i32;
        call.ptr[0] = source.as_ptr() as u32;
        call.len[0] = source.len() as u32;
        call.ptr[1] = destination.as_ptr() as u32;
        call.len[1] = destination.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            Err(error_of(&call))
        } else {
            Ok(())
        }
    }

    fn shutdown(&mut self) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_SHUTDOWN;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0] != 0
    }

    fn reboot(&mut self) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_REBOOT;
        let result = unsafe { kernel_call(&mut call) };
        result >= 0 && call.out[0] != 0
    }

    fn clock(&mut self, out: &mut [u8]) -> usize {
        self.output_text(OP_CLOCK, out)
    }

    fn ticks(&mut self) -> u64 {
        let mut call = HostCall::empty();
        call.op = OP_TICKS;
        unsafe {
            kernel_call(&mut call);
        }
        (call.out[0] as u64) | ((call.out[1] as u64) << 32)
    }

    fn ticks_per_second(&mut self) -> u64 {
        let mut call = HostCall::empty();
        call.op = OP_TICKS_PER_SECOND;
        unsafe {
            kernel_call(&mut call);
        }
        (call.out[0] as u64) | ((call.out[1] as u64) << 32)
    }

    fn install_targets(&mut self, out: &mut [InstallTarget]) -> usize {
        if out.is_empty() {
            return 0;
        }

        let bytes = out.len() * core::mem::size_of::<WireInstallTarget>();
        let wire = unsafe { malloc(bytes) };

        if wire.is_null() {
            return 0;
        }

        let mut call = HostCall::empty();
        call.op = OP_INSTALL_TARGETS;
        call.ptr[0] = wire as u32;
        call.len[0] = bytes as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            unsafe { free(wire) };
            return 0;
        }

        let count = (call.out[0] as usize).min(out.len());

        for index in 0..count {
            let entry = unsafe {
                core::ptr::read_unaligned(
                    wire.add(index * core::mem::size_of::<WireInstallTarget>())
                        as *const WireInstallTarget,
                )
            };
            out[index] = InstallTarget {
                number: entry.number,
                sectors: entry.sectors,
                ext4: entry.ext4 != 0,
                device: entry.device,
                needs_mbr: entry.needs_mbr != 0,
            };
        }

        unsafe { free(wire) };
        count
    }

    fn create_mbr(&mut self, device: u32) -> Result<(), InstallError> {
        let mut call = HostCall::empty();
        call.op = OP_CREATE_MBR;
        call.a[0] = device as i32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            Err(install_error_from_code(call.out[0]))
        } else {
            Ok(())
        }
    }

    fn install_perfix(
        &mut self,
        partition_number: u32,
        format: bool,
        username: &[u8],
        password: &[u8],
        super_password: &[u8],
        timezone_minutes: i32,
        locale: &[u8],
    ) -> Result<(), InstallError> {
        let mut call = HostCall::empty();
        call.op = OP_INSTALL_PERFIX;
        call.a[0] = partition_number as i32;
        call.a[1] = format as i32;
        call.a[2] = timezone_minutes;
        call.ptr[0] = username.as_ptr() as u32;
        call.len[0] = username.len() as u32;
        call.ptr[1] = password.as_ptr() as u32;
        call.len[1] = password.len() as u32;
        call.ptr[2] = super_password.as_ptr() as u32;
        call.len[2] = super_password.len() as u32;
        call.ptr[3] = locale.as_ptr() as u32;
        call.len[3] = locale.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            Err(install_error_from_code(call.out[0]))
        } else {
            Ok(())
        }
    }

    fn speaker_tone(&mut self, hz: u32) {
        let mut call = HostCall::empty();
        call.op = OP_SPEAKER_TONE;
        call.a[0] = hz as i32;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn home_dir(&mut self, out: &mut [u8]) -> usize {
        self.output_text(OP_HOME_DIR, out)
    }

    fn installer_available(&mut self) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_INSTALLER_AVAILABLE;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0] != 0
    }

    fn file_size(&mut self, name: &[u8]) -> Result<u64, &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_FILE_SIZE;
        call.ptr[0] = name.as_ptr() as u32;
        call.len[0] = name.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return Err(error_of(&call));
        }

        Ok((call.out[0] as u64) | ((call.out[1] as u64) << 32))
    }

    fn read_file_range(
        &mut self,
        name: &[u8],
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_READ_FILE_RANGE;
        call.a[0] = offset as u32 as i32;
        call.a[1] = (offset >> 32) as u32 as i32;
        call.ptr[0] = name.as_ptr() as u32;
        call.len[0] = name.len() as u32;
        call.ptr[1] = out.as_mut_ptr() as u32;
        call.len[1] = out.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return Err(error_of(&call));
        }

        Ok((call.out[0] as usize).min(out.len()))
    }

    fn allocate_buffer(&mut self, size: usize) -> Option<&'static mut [u8]> {
        if size == 0 {
            return None;
        }

        let pointer = unsafe { malloc(size) };

        if pointer.is_null() {
            return None;
        }

        Some(unsafe { core::slice::from_raw_parts_mut(pointer, size) })
    }

    fn load_text_file(
        &mut self,
        name: &[u8],
        out: &mut [u8],
        path: &mut [u8],
    ) -> Result<LoadedText, &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_LOAD_TEXT_FILE;
        call.ptr[0] = name.as_ptr() as u32;
        call.len[0] = name.len() as u32;
        call.ptr[1] = out.as_mut_ptr() as u32;
        call.len[1] = out.len() as u32;
        call.ptr[2] = path.as_mut_ptr() as u32;
        call.len[2] = path.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return Err(error_of(&call));
        }

        let mut loaded = LoadedText::default();
        loaded.length = (call.out[0] as usize).min(out.len());
        loaded.existed = call.out[1] != 0;
        loaded.truncated = call.out[2] != 0;
        loaded.path_length = (call.out[3] as usize).min(path.len());
        Ok(loaded)
    }

    fn save_text_file(
        &mut self,
        path: &[u8],
        text: &[u8],
    ) -> Result<usize, &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_SAVE_TEXT_FILE;
        call.ptr[0] = path.as_ptr() as u32;
        call.len[0] = path.len() as u32;
        call.ptr[1] = text.as_ptr() as u32;
        call.len[1] = text.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return Err(error_of(&call));
        }

        Ok(call.out[0] as usize)
    }

    fn save_binary_file(
        &mut self,
        path: &[u8],
        data: &[u8],
    ) -> Result<usize, &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_SAVE_BINARY_FILE;
        call.ptr[0] = path.as_ptr() as u32;
        call.len[0] = path.len() as u32;
        call.ptr[1] = data.as_ptr() as u32;
        call.len[1] = data.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return Err(error_of(&call));
        }

        Ok(call.out[0] as usize)
    }

    fn browse(&mut self, url: &[u8], out: &mut [u8]) -> Result<usize, &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_BROWSE;
        call.ptr[0] = url.as_ptr() as u32;
        call.len[0] = url.len() as u32;
        call.ptr[1] = out.as_mut_ptr() as u32;
        call.len[1] = out.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return Err(error_of(&call));
        }

        Ok((call.out[0] as usize).min(out.len()))
    }

    fn fetch_resource(
        &mut self,
        url: &[u8],
        out: &mut [u8],
        allow_truncate: bool,
    ) -> Result<usize, &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_FETCH_RESOURCE;
        call.a[0] = allow_truncate as i32;
        call.ptr[0] = url.as_ptr() as u32;
        call.len[0] = url.len() as u32;
        call.ptr[1] = out.as_mut_ptr() as u32;
        call.len[1] = out.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return Err(error_of(&call));
        }

        Ok((call.out[0] as usize).min(out.len()))
    }

    fn submit_resource(
        &mut self,
        url: &[u8],
        body: &[u8],
        out: &mut [u8],
        allow_truncate: bool,
    ) -> Result<usize, &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_SUBMIT_RESOURCE;
        call.a[0] = allow_truncate as i32;
        call.ptr[0] = url.as_ptr() as u32;
        call.len[0] = url.len() as u32;
        call.ptr[1] = body.as_ptr() as u32;
        call.len[1] = body.len() as u32;
        call.ptr[2] = out.as_mut_ptr() as u32;
        call.len[2] = out.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return Err(error_of(&call));
        }

        Ok((call.out[0] as usize).min(out.len()))
    }

    fn tcp_connect(&mut self, host: &[u8], port: u16) -> Result<(), &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_TCP_CONNECT;
        call.a[0] = port as i32;
        call.ptr[0] = host.as_ptr() as u32;
        call.len[0] = host.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            Err(error_of(&call))
        } else {
            Ok(())
        }
    }

    fn tcp_send(&mut self, data: &[u8]) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_TCP_SEND;
        call.ptr[0] = data.as_ptr() as u32;
        call.len[0] = data.len() as u32;
        let result = unsafe { kernel_call(&mut call) };
        result >= 0 && call.out[0] != 0
    }

    fn tcp_receive(&mut self, out: &mut [u8]) -> usize {
        let mut call = HostCall::empty();
        call.op = OP_TCP_RECEIVE;
        call.ptr[0] = out.as_mut_ptr() as u32;
        call.len[0] = out.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return 0;
        }

        (call.out[0] as usize).min(out.len())
    }

    fn tcp_peer_closed(&mut self) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_TCP_PEER_CLOSED;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0] != 0
    }

    fn tcp_close(&mut self) {
        let mut call = HostCall::empty();
        call.op = OP_TCP_CLOSE;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn tls_connect(
        &mut self,
        host: &[u8],
        port: u16,
        allow_expired: bool,
    ) -> Result<(), &'static [u8]> {
        let mut call = HostCall::empty();
        call.op = OP_TLS_CONNECT;
        call.a[0] = port as i32;
        call.a[1] = allow_expired as i32;
        call.ptr[0] = host.as_ptr() as u32;
        call.len[0] = host.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            Err(error_of(&call))
        } else {
            Ok(())
        }
    }

    fn tls_send(&mut self, data: &[u8]) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_TLS_SEND;
        call.ptr[0] = data.as_ptr() as u32;
        call.len[0] = data.len() as u32;
        let result = unsafe { kernel_call(&mut call) };
        result >= 0 && call.out[0] != 0
    }

    fn tls_receive(&mut self, out: &mut [u8]) -> usize {
        let mut call = HostCall::empty();
        call.op = OP_TLS_RECEIVE;
        call.ptr[0] = out.as_mut_ptr() as u32;
        call.len[0] = out.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            return 0;
        }

        (call.out[0] as usize).min(out.len())
    }

    fn tls_peer_closed(&mut self) -> bool {
        let mut call = HostCall::empty();
        call.op = OP_TLS_PEER_CLOSED;
        unsafe {
            kernel_call(&mut call);
        }
        call.out[0] != 0
    }

    fn tls_close(&mut self) {
        let mut call = HostCall::empty();
        call.op = OP_TLS_CLOSE;
        unsafe {
            kernel_call(&mut call);
        }
    }

    fn launch_program(&mut self, path: &[u8]) -> i32 {
        let mut call = HostCall::empty();
        call.op = OP_LAUNCH_PROGRAM;
        call.ptr[0] = path.as_ptr() as u32;
        call.len[0] = path.len() as u32;
        let result = unsafe { kernel_call(&mut call) };

        if result < 0 {
            -1
        } else {
            call.out[0] as i32
        }
    }

    fn idle(&mut self) {
        let mut call = HostCall::empty();
        call.op = OP_IDLE;
        unsafe {
            kernel_call(&mut call);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn main(_argc: c_int, _argv: *const *const c_char) -> c_int {
    let mut platform = HostPlatform;
    let _ = pdesk::run(&mut platform);
    0
}
