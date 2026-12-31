// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Хост-вызовы пользовательского pdesk (syscall `0x510`).
//!
//! Ring-3 оболочка не имеет доступа к железу и файловой системе, поэтому
//! все операции [`pdesk::Platform`] выполняет ядро. Аргументы передаются
//! в общей структуре [`pdesk::hostabi::HostCall`]; буферы проверяются и
//! копируются через `usercopy`, временные копии живут в арене.

use crate::arena;
use crate::errno;
use crate::usercopy;
use pdesk::hostabi::*;
use pdesk::Platform as _;

const HOST_CALL_SIZE: usize = core::mem::size_of::<HostCall>();
const MAX_INPUT: usize = 16 * 1024 * 1024;
const MAX_TEXT: usize = 8192;

static mut EMPTY_INPUT: [u8; 0] = [];

fn fail(call: &mut HostCall, message: &[u8]) -> i32 {
    let length = message.len().min(call.msg.len());
    call.msg[..length].copy_from_slice(&message[..length]);
    call.msg_len = length as u32;
    -1
}

fn fail_str(call: &mut HostCall, message: &'static [u8]) -> i32 {
    fail(call, message)
}

fn input_slice(call: &HostCall, index: usize, max: usize) -> Result<&'static [u8], ()> {
    let length = call.len[index] as usize;

    if length > max {
        return Err(());
    }

    if length == 0 {
        return Ok(unsafe { &EMPTY_INPUT[..] });
    }

    let pointer = call.ptr[index];

    if pointer == 0 || !usercopy::access(pointer, length, false) {
        return Err(());
    }

    let Some(buffer) = arena::allocate(length, 4) else {
        return Err(());
    };

    if !usercopy::copy_from_user(buffer, pointer) {
        return Err(());
    }

    Ok(buffer)
}

fn output_slice(call: &HostCall, index: usize, max: usize) -> Result<&'static mut [u8], ()> {
    let length = call.len[index] as usize;

    if length > max {
        return Err(());
    }

    if length == 0 {
        return Ok(&mut []);
    }

    let pointer = call.ptr[index];

    if pointer == 0 || !usercopy::access(pointer, length, true) {
        return Err(());
    }

    let Some(buffer) = arena::allocate(length, 4) else {
        return Err(());
    };

    Ok(buffer)
}

fn write_back(call: &HostCall, index: usize, buffer: &[u8], length: usize) -> bool {
    let length = length.min(buffer.len()).min(call.len[index] as usize);

    if length == 0 {
        return true;
    }

    usercopy::copy_to_user(call.ptr[index], &buffer[..length])
}

fn scalar_pair(value: u64, call: &mut HostCall) {
    call.out[0] = value as u32;
    call.out[1] = (value >> 32) as u32;
}

fn fail_errno(call: &mut HostCall, code: i32) -> i32 {
    let _ = code;
    fail(call, b"operation failed")
}

/// Обрабатывает syscall `0x510`. `pointer` — указатель на [`HostCall`].
pub fn syscall(pointer: u32) -> i32 {
    if pointer == 0 || !usercopy::access(pointer, HOST_CALL_SIZE, true) {
        return -errno::EFAULT;
    }

    let mut raw = [0u8; HOST_CALL_SIZE];

    if !usercopy::copy_from_user(&mut raw, pointer) {
        return -errno::EFAULT;
    }

    let mut call = unsafe {
        core::ptr::read_unaligned(raw.as_ptr() as *const HostCall)
    };

    let result = dispatch(&mut call);

    let bytes = unsafe {
        core::slice::from_raw_parts(
            &call as *const HostCall as *const u8,
            HOST_CALL_SIZE,
        )
    };

    if !usercopy::copy_to_user(pointer, bytes) {
        return -errno::EFAULT;
    }

    result
}

fn dispatch(call: &mut HostCall) -> i32 {
    let mark = arena::mark();
    let previous_nested = crate::exec::set_nested_frames(true);
    let result = dispatch_inner(call);
    crate::exec::set_nested_frames(previous_nested);
    arena::release(mark);
    result
}

fn dispatch_inner(call: &mut HostCall) -> i32 {
    let mut platform = crate::gui::KernelPlatform;
    call.msg_len = 0;

    match call.op {
        OP_SCREEN_SIZE => {
            let (width, height) = platform.screen_size();
            call.out[0] = width as u32;
            call.out[1] = height as u32;
            0
        }
        OP_FILL_RECT => {
            platform.fill_rect(
                call.a[0],
                call.a[1],
                call.a[2],
                call.a[3],
                call.a[4] as u32,
            );
            0
        }
        OP_DRAW_RECT => {
            platform.draw_rect(
                call.a[0],
                call.a[1],
                call.a[2],
                call.a[3],
                call.a[4] as u32,
            );
            0
        }
        OP_DRAW_TEXT => {
            let text = match input_slice(call, 0, MAX_TEXT) {
                Ok(text) => text,
                Err(()) => return fail(call, b"invalid text buffer"),
            };
            platform.draw_text(
                call.a[0],
                call.a[1],
                text,
                call.a[2] as u32,
                call.a[3] as u32,
            );
            0
        }
        OP_READ_PIXEL => {
            call.out[0] = platform.read_pixel(call.a[0], call.a[1]);
            0
        }
        OP_WRITE_PIXEL => {
            platform.write_pixel(call.a[0], call.a[1], call.a[2] as u32);
            0
        }
        OP_READ_RECT => {
            let width = call.a[2].max(0) as usize;
            let height = call.a[3].max(0) as usize;
            let Some(pixels) = width.checked_mul(height) else {
                return fail(call, b"invalid rectangle");
            };
            let Some(bytes) = pixels.checked_mul(4) else {
                return fail(call, b"invalid rectangle");
            };
            if (call.len[0] as usize) < bytes {
                return fail(call, b"buffer is too small");
            }
            let buffer = match output_slice(call, 0, MAX_INPUT) {
                Ok(buffer) => buffer,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let data = unsafe {
                core::slice::from_raw_parts_mut(
                    buffer.as_mut_ptr() as *mut u32,
                    pixels,
                )
            };
            platform.read_rect(
                call.a[0],
                call.a[1],
                call.a[2],
                call.a[3],
                data,
            );
            if !write_back(call, 0, buffer, bytes) {
                return fail(call, b"invalid buffer");
            }
            0
        }
        OP_WRITE_RECT => {
            let width = call.a[2].max(0) as usize;
            let height = call.a[3].max(0) as usize;
            let Some(pixels) = width.checked_mul(height) else {
                return fail(call, b"invalid rectangle");
            };
            let Some(bytes) = pixels.checked_mul(4) else {
                return fail(call, b"invalid rectangle");
            };
            if (call.len[0] as usize) < bytes {
                return fail(call, b"buffer is too small");
            }
            let buffer = match input_slice(call, 0, MAX_INPUT) {
                Ok(buffer) => buffer,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let data = unsafe {
                core::slice::from_raw_parts(
                    buffer.as_ptr() as *const u32,
                    pixels,
                )
            };
            platform.write_rect(
                call.a[0],
                call.a[1],
                call.a[2],
                call.a[3],
                data,
            );
            0
        }
        OP_PRESENT => {
            platform.present();
            0
        }
        OP_READ_KEY => {
            match platform.read_key() {
                None => {
                    call.out[0] = 0;
                    call.out[1] = 0;
                }
                Some(key) => {
                    let (code, value) = encode_key(key);
                    call.out[0] = code;
                    call.out[1] = value;
                }
            }
            0
        }
        OP_MOUSE => {
            let mouse = platform.mouse();
            call.out[0] = mouse.x as u32;
            call.out[1] = mouse.y as u32;
            call.out[2] = mouse.buttons as u32;
            0
        }
        OP_LOCALE => {
            let code = platform.locale();
            let capacity = call.len[0] as usize;
            let length = code.len().min(capacity);
            if length > 0
                && !usercopy::copy_to_user(call.ptr[0], &code[..length])
            {
                return fail(call, b"invalid locale buffer");
            }
            call.out[0] = length as u32;
            0
        }
        OP_TIMEZONE_MINUTES => {
            call.out[0] = platform.timezone_minutes() as u32;
            0
        }
        OP_TIMEZONE_SAVED => {
            call.out[0] = platform.timezone_saved() as u32;
            0
        }
        OP_SET_TIMEZONE_MINUTES => {
            call.out[0] = platform.set_timezone_minutes(call.a[0]) as u32;
            0
        }
        OP_SYSTEM_INFO => {
            let buffer = match output_slice(call, 0, MAX_TEXT) {
                Ok(buffer) => buffer,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let length = platform.system_info(buffer);
            let length = length.min(buffer.len());
            if !write_back(call, 0, buffer, length) {
                return fail(call, b"invalid buffer");
            }
            call.out[0] = length as u32;
            0
        }
        OP_PROMPT => {
            let buffer = match output_slice(call, 0, 256) {
                Ok(buffer) => buffer,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let length = platform.prompt(buffer);
            let length = length.min(buffer.len());
            if !write_back(call, 0, buffer, length) {
                return fail(call, b"invalid buffer");
            }
            call.out[0] = length as u32;
            0
        }
        OP_RUN_COMMAND => {
            let command = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid command"),
            };
            let output = match output_slice(call, 1, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid output buffer"),
            };
            let prompt = match output_slice(call, 2, 256) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid prompt buffer"),
            };
            let result = platform.run_command(command, output, prompt);
            let length = result.length.min(output.len());
            let prompt_length = result.prompt_length.min(prompt.len());
            if !write_back(call, 1, output, length)
                || !write_back(call, 2, prompt, prompt_length)
            {
                return fail(call, b"invalid output buffer");
            }
            call.out[0] = length as u32;
            call.out[1] = prompt_length as u32;
            call.out[2] = result.fullscreen as u32;
            0
        }
        OP_IS_INTERACTIVE_COMMAND => {
            let command = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid command"),
            };
            call.out[0] = platform.is_interactive_command(command) as u32;
            0
        }
        OP_SUPER_PASSWORD_REQUIRED => {
            call.out[0] = platform.super_password_required() as u32;
            0
        }
        OP_LOGIN_REQUIRED => {
            call.out[0] = platform.login_required() as u32;
            0
        }
        OP_AUTHENTICATE => {
            let login = match input_slice(call, 0, 128) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid login"),
            };
            let password = match input_slice(call, 1, 128) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid password"),
            };
            call.out[0] = platform.authenticate(login, password) as u32;
            0
        }
        OP_RUN_ELEVATED_COMMAND => {
            let command = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid command"),
            };
            let password = match input_slice(call, 1, 128) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid password"),
            };
            let output = match output_slice(call, 2, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid output buffer"),
            };
            let prompt = match output_slice(call, 3, 256) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid prompt buffer"),
            };
            let result = platform.run_elevated_command(
                command, password, output, prompt,
            );
            let length = result.length.min(output.len());
            let prompt_length = result.prompt_length.min(prompt.len());
            if !write_back(call, 2, output, length)
                || !write_back(call, 3, prompt, prompt_length)
            {
                return fail(call, b"invalid output buffer");
            }
            call.out[0] = length as u32;
            call.out[1] = prompt_length as u32;
            call.out[2] = result.fullscreen as u32;
            0
        }
        OP_SHUTDOWN => {
            call.out[0] = platform.shutdown() as u32;
            0
        }
        OP_REBOOT => {
            call.out[0] = platform.reboot() as u32;
            0
        }
        OP_TICKS => {
            scalar_pair(platform.ticks(), call);
            0
        }
        OP_TICKS_PER_SECOND => {
            scalar_pair(platform.ticks_per_second(), call);
            0
        }
        OP_SPEAKER_TONE => {
            platform.speaker_tone(call.a[0] as u32);
            0
        }
        OP_HOME_DIR => {
            let buffer = match output_slice(call, 0, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let length = platform.home_dir(buffer);
            let length = length.min(buffer.len());
            if !write_back(call, 0, buffer, length) {
                return fail(call, b"invalid buffer");
            }
            call.out[0] = length as u32;
            0
        }
        OP_FILE_SIZE => {
            let name = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            match platform.file_size(name) {
                Ok(size) => {
                    scalar_pair(size, call);
                    0
                }
                Err(message) => fail_str(call, message),
            }
        }
        OP_READ_FILE_RANGE => {
            let name = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            let offset = (call.a[0] as u32 as u64)
                | ((call.a[1] as u32 as u64) << 32);
            let buffer = match output_slice(call, 1, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            match platform.read_file_range(name, offset, buffer) {
                Ok(length) => {
                    let length = length.min(buffer.len());
                    if !write_back(call, 1, buffer, length) {
                        return fail(call, b"invalid buffer");
                    }
                    call.out[0] = length as u32;
                    0
                }
                Err(message) => fail_str(call, message),
            }
        }
        OP_LOAD_TEXT_FILE => {
            let name = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            let output = match output_slice(call, 1, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid text buffer"),
            };
            let path = match output_slice(call, 2, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path buffer"),
            };
            match platform.load_text_file(name, output, path) {
                Ok(loaded) => {
                    let length = loaded.length.min(output.len());
                    let path_length = loaded.path_length.min(path.len());
                    if !write_back(call, 1, output, length)
                        || !write_back(call, 2, path, path_length)
                    {
                        return fail(call, b"invalid buffer");
                    }
                    call.out[0] = length as u32;
                    call.out[1] = loaded.existed as u32;
                    call.out[2] = loaded.truncated as u32;
                    call.out[3] = path_length as u32;
                    0
                }
                Err(message) => fail_str(call, message),
            }
        }
        OP_SAVE_TEXT_FILE => {
            let path = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            let text = match input_slice(call, 1, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid text buffer"),
            };
            match platform.save_text_file(path, text) {
                Ok(length) => {
                    call.out[0] = length as u32;
                    0
                }
                Err(message) => fail_str(call, message),
            }
        }
        OP_SAVE_BINARY_FILE => {
            let path = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            let data = match input_slice(call, 1, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid data buffer"),
            };
            match platform.save_binary_file(path, data) {
                Ok(length) => {
                    call.out[0] = length as u32;
                    0
                }
                Err(message) => fail_str(call, message),
            }
        }
        OP_BROWSE => {
            let url = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid url"),
            };
            let output = match output_slice(call, 1, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            match platform.browse(url, output) {
                Ok(length) => {
                    let length = length.min(output.len());
                    if !write_back(call, 1, output, length) {
                        return fail(call, b"invalid buffer");
                    }
                    call.out[0] = length as u32;
                    0
                }
                Err(message) => fail_str(call, message),
            }
        }
        OP_FETCH_RESOURCE => {
            let url = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid url"),
            };
            let output = match output_slice(call, 1, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            match platform.fetch_resource(url, output, call.a[0] != 0) {
                Ok(length) => {
                    let length = length.min(output.len());
                    if !write_back(call, 1, output, length) {
                        return fail(call, b"invalid buffer");
                    }
                    call.out[0] = length as u32;
                    0
                }
                Err(message) => fail_str(call, message),
            }
        }
        OP_SUBMIT_RESOURCE => {
            let url = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid url"),
            };
            let body = match input_slice(call, 1, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid body"),
            };
            let output = match output_slice(call, 2, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            match platform.submit_resource(url, body, output, call.a[0] != 0) {
                Ok(length) => {
                    let length = length.min(output.len());
                    if !write_back(call, 2, output, length) {
                        return fail(call, b"invalid buffer");
                    }
                    call.out[0] = length as u32;
                    0
                }
                Err(message) => fail_str(call, message),
            }
        }
        OP_TCP_CONNECT | OP_TLS_CONNECT => {
            let host = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid host"),
            };
            let port = call.a[0] as u16;
            let result = if call.op == OP_TCP_CONNECT {
                platform.tcp_connect(host, port)
            } else {
                platform.tls_connect(host, port, call.a[1] != 0)
            };
            match result {
                Ok(()) => 0,
                Err(message) => fail_str(call, message),
            }
        }
        OP_TCP_SEND => {
            let data = match input_slice(call, 0, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid data"),
            };
            call.out[0] = platform.tcp_send(data) as u32;
            0
        }
        OP_TCP_RECEIVE => {
            let buffer = match output_slice(call, 0, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let length = platform.tcp_receive(buffer).min(buffer.len());
            if !write_back(call, 0, buffer, length) {
                return fail(call, b"invalid buffer");
            }
            call.out[0] = length as u32;
            0
        }
        OP_TCP_PEER_CLOSED => {
            call.out[0] = platform.tcp_peer_closed() as u32;
            0
        }
        OP_TCP_CLOSE => {
            platform.tcp_close();
            0
        }
        OP_TLS_SEND => {
            let data = match input_slice(call, 0, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid data"),
            };
            call.out[0] = platform.tls_send(data) as u32;
            0
        }
        OP_TLS_RECEIVE => {
            let buffer = match output_slice(call, 0, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let length = platform.tls_receive(buffer).min(buffer.len());
            if !write_back(call, 0, buffer, length) {
                return fail(call, b"invalid buffer");
            }
            call.out[0] = length as u32;
            0
        }
        OP_TLS_PEER_CLOSED => {
            call.out[0] = platform.tls_peer_closed() as u32;
            0
        }
        OP_TLS_CLOSE => {
            platform.tls_close();
            0
        }
        OP_LIST_DIRECTORY => {
            let path = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            let wire = match output_slice(call, 1, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let capacity = wire.len() / core::mem::size_of::<WireDirEntry>();
            let capacity = capacity.min(160);
            let Some(entry_bytes) = arena::allocate(
                capacity * core::mem::size_of::<pdesk::DirEntry>(),
                4,
            ) else {
                return fail(call, b"not enough memory");
            };
            let entries = unsafe {
                core::slice::from_raw_parts_mut(
                    entry_bytes.as_mut_ptr() as *mut pdesk::DirEntry,
                    capacity,
                )
            };
            for entry in entries.iter_mut() {
                *entry = pdesk::DirEntry::EMPTY;
            }
            match platform.list_directory(path, entries) {
                Ok(count) => {
                    let count = count.min(capacity);
                    for index in 0..count {
                        let mut wire_entry = WireDirEntry::EMPTY;
                        let entry = &entries[index];
                        wire_entry.name_len =
                            entry.name_len.min(entry.name.len()) as u32;
                        wire_entry.name[..wire_entry.name_len as usize]
                            .copy_from_slice(
                                &entry.name[..wire_entry.name_len as usize],
                            );
                        wire_entry.is_dir = entry.is_dir as u32;
                        wire_entry.size_lo = entry.size as u32;
                        wire_entry.size_hi = (entry.size >> 32) as u32;
                        unsafe {
                            core::ptr::write_unaligned(
                                wire.as_mut_ptr()
                                    .add(index * core::mem::size_of::<WireDirEntry>())
                                    as *mut WireDirEntry,
                                wire_entry,
                            );
                        }
                    }
                    let bytes = count * core::mem::size_of::<WireDirEntry>();
                    if !write_back(call, 1, wire, bytes) {
                        return fail(call, b"invalid buffer");
                    }
                    call.out[0] = count as u32;
                    0
                }
                Err(message) => fail_str(call, message),
            }
        }
        OP_DISK_LIST => {
            let wire = match output_slice(call, 0, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let capacity = wire.len() / core::mem::size_of::<WireDiskEntry>();
            let capacity = capacity.min(32);
            let mut disks = [pdesk::DiskEntry::EMPTY; 32];
            let count = platform.disk_list(&mut disks[..capacity]);
            let count = count.min(capacity);
            for index in 0..count {
                let mut wire_entry = WireDiskEntry::EMPTY;
                let disk = disks[index];
                wire_entry.name_len = disk.name_len.min(8) as u32;
                wire_entry.name[..wire_entry.name_len as usize]
                    .copy_from_slice(&disk.name[..wire_entry.name_len as usize]);
                wire_entry.kind = disk.kind as u32;
                wire_entry.sectors = disk.sectors;
                unsafe {
                    core::ptr::write_unaligned(
                        wire.as_mut_ptr()
                            .add(index * core::mem::size_of::<WireDiskEntry>())
                            as *mut WireDiskEntry,
                        wire_entry,
                    );
                }
            }
            let bytes = count * core::mem::size_of::<WireDiskEntry>();
            if !write_back(call, 0, wire, bytes) {
                return fail(call, b"invalid buffer");
            }
            call.out[0] = count as u32;
            0
        }
        OP_CREATE_DIRECTORY | OP_REMOVE_PATH => {
            let path = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            let result = if call.op == OP_CREATE_DIRECTORY {
                platform.create_directory(path)
            } else {
                platform.remove_path(path)
            };
            match result {
                Ok(()) => 0,
                Err(message) => fail_str(call, message),
            }
        }
        OP_RENAME_PATH => {
            let source = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            let destination = match input_slice(call, 1, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            match platform.rename_path(source, destination) {
                Ok(()) => 0,
                Err(message) => fail_str(call, message),
            }
        }
        OP_COPY_PATH => {
            let source = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            let destination = match input_slice(call, 1, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            match platform.copy_path(source, destination, call.a[0] != 0) {
                Ok(()) => 0,
                Err(message) => fail_str(call, message),
            }
        }
        OP_INSTALL_TARGETS => {
            let wire = match output_slice(call, 0, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let capacity = wire.len() / core::mem::size_of::<WireInstallTarget>();
            let capacity = capacity.min(8);
            let mut targets = [pdesk::InstallTarget::default(); 8];
            let count = platform.install_targets(&mut targets[..capacity]);
            let count = count.min(capacity);
            for index in 0..count {
                let target = targets[index];
                let wire_entry = WireInstallTarget {
                    number: target.number,
                    sectors: target.sectors,
                    ext4: target.ext4 as u32,
                    device: target.device,
                    needs_mbr: target.needs_mbr as u32,
                };
                unsafe {
                    core::ptr::write_unaligned(
                        wire.as_mut_ptr()
                            .add(index * core::mem::size_of::<WireInstallTarget>())
                            as *mut WireInstallTarget,
                        wire_entry,
                    );
                }
            }
            let bytes = count * core::mem::size_of::<WireInstallTarget>();
            if !write_back(call, 0, wire, bytes) {
                return fail(call, b"invalid buffer");
            }
            call.out[0] = count as u32;
            0
        }
        OP_CREATE_MBR => {
            match platform.create_mbr(call.a[0] as u32) {
                Ok(()) => {
                    call.out[0] = 0;
                    0
                }
                Err(error) => {
                    call.out[0] = error as u32;
                    -1
                }
            }
        }
        OP_INSTALL_PERFIX => {
            let username = match input_slice(call, 0, 128) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid username"),
            };
            let password = match input_slice(call, 1, 128) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid password"),
            };
            let super_password = match input_slice(call, 2, 128) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid password"),
            };
            let locale = match input_slice(call, 3, 32) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid locale"),
            };
            match platform.install_perfix(
                call.a[0] as u32,
                call.a[1] != 0,
                username,
                password,
                super_password,
                call.a[2],
                locale,
            ) {
                Ok(()) => {
                    call.out[0] = 0;
                    0
                }
                Err(error) => {
                    call.out[0] = error as u32;
                    -1
                }
            }
        }
        OP_INSTALLER_AVAILABLE => {
            call.out[0] = platform.installer_available() as u32;
            0
        }
        OP_CLOCK => {
            let buffer = match output_slice(call, 0, 64) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let length = platform.clock(buffer).min(buffer.len());
            if !write_back(call, 0, buffer, length) {
                return fail(call, b"invalid buffer");
            }
            call.out[0] = length as u32;
            0
        }
        OP_LAUNCH_PROGRAM => {
            let path = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid path"),
            };
            let (width, height) = platform.screen_size();
            let result = pdesk::sdk::run_executable(
                &mut platform,
                path,
                width,
                height,
            );
            call.out[0] = result as u32;
            0
        }
        OP_IDLE => {
            crate::net::poll();
            crate::process::yield_now();
            unsafe {
                core::arch::asm!("pause", options(nomem, nostack, preserves_flags));
            }
            0
        }
        OP_YIELD => {
            crate::process::yield_now();
            0
        }
        OP_SESSION_START => {
            let command = match input_slice(call, 0, MAX_TEXT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid command"),
            };
            let result = crate::exec::spawn_async_command(command);
            if result > 0 {
                let pid = result as u32;
                crate::process::create_process_group(pid);
                crate::pterm::userspace_session_begin(pid);
                crate::pterm::userspace_session_set_foreground(pid);
                call.out[0] = result as u32;
                result
            } else if crate::shell::is_interactive_cat(command) {
                crate::pterm::userspace_session_begin(0);
                call.out[0] = 0;
                0
            } else {
                call.out[0] = 0;
                fail(call, b"program not found")
            }
        }
        OP_SESSION_READ => {
            let buffer = match output_slice(call, 0, MAX_INPUT) {
                Ok(value) => value,
                Err(()) => return fail(call, b"invalid buffer"),
            };
            let length = crate::pterm::userspace_session_read(buffer);
            if !write_back(call, 0, buffer, length) {
                return fail(call, b"invalid buffer");
            }
            call.out[0] = length as u32;
            length as i32
        }
        OP_SESSION_POLL => {
            let pid = crate::pterm::userspace_session_pid();
            if pid == 0 {
                call.out[0] = 0;
                call.out[1] = 0;
                return 0;
            }
            match crate::process::reap_child(crate::process::current_pid(), pid as i32) {
                Some((_pid, code, term_signal)) => {
                    crate::pterm::userspace_session_done();
                    let status = if term_signal != 0 {
                        term_signal
                    } else {
                        (code as u32) << 8
                    };
                    call.out[0] = 1;
                    call.out[1] = status;
                }
                None => {
                    call.out[0] = 0;
                    call.out[1] = 0;
                }
            }
            0
        }
        OP_SESSION_END => {
            crate::pterm::userspace_session_end();
            0
        }
        OP_SESSION_KEY => {
            let key = match call.a[0] as u32 {
                KEY_CHAR => crate::keyboard::Key::Character(call.a[1] as u8),
                KEY_ENTER => crate::keyboard::Key::Enter,
                KEY_BACKSPACE => crate::keyboard::Key::Backspace,
                KEY_TAB => crate::keyboard::Key::Tab,
                KEY_ESCAPE => crate::keyboard::Key::Escape,
                KEY_DELETE => crate::keyboard::Key::Delete,
                KEY_HOME => crate::keyboard::Key::Home,
                KEY_END => crate::keyboard::Key::End,
                KEY_ARROW_UP => crate::keyboard::Key::ArrowUp,
                KEY_ARROW_DOWN => crate::keyboard::Key::ArrowDown,
                KEY_ARROW_LEFT => crate::keyboard::Key::ArrowLeft,
                KEY_ARROW_RIGHT => crate::keyboard::Key::ArrowRight,
                KEY_PAGE_UP => crate::keyboard::Key::PageUp,
                KEY_PAGE_DOWN => crate::keyboard::Key::PageDown,
                KEY_CONTROL => crate::keyboard::Key::Control(call.a[1] as u8),
                KEY_LAYOUT_CHANGED => crate::keyboard::Key::LayoutChanged,
                KEY_SCREENSHOT => crate::keyboard::Key::PrintScreen,
                KEY_QUIT => crate::keyboard::Key::Control(b'q'),
                _ => return 0,
            };
            let (bytes, length) = crate::tty::key_to_bytes(key);
            for &byte in &bytes[..length] {
                crate::tty::feed_byte(byte);
            }
            0
        }
        _ => fail(call, b"unsupported platform operation"),
    }
}

/// Переводит клавишу pdesk в код хост-ABI.
fn encode_key(key: pdesk::Key) -> (u32, u32) {
    match key {
        pdesk::Key::Char(byte) => (KEY_CHAR, byte as u32),
        pdesk::Key::Enter => (KEY_ENTER, 0),
        pdesk::Key::Backspace => (KEY_BACKSPACE, 0),
        pdesk::Key::Tab => (KEY_TAB, 0),
        pdesk::Key::Escape => (KEY_ESCAPE, 0),
        pdesk::Key::Delete => (KEY_DELETE, 0),
        pdesk::Key::Home => (KEY_HOME, 0),
        pdesk::Key::End => (KEY_END, 0),
        pdesk::Key::ArrowUp => (KEY_ARROW_UP, 0),
        pdesk::Key::ArrowDown => (KEY_ARROW_DOWN, 0),
        pdesk::Key::ArrowLeft => (KEY_ARROW_LEFT, 0),
        pdesk::Key::ArrowRight => (KEY_ARROW_RIGHT, 0),
        pdesk::Key::PageUp => (KEY_PAGE_UP, 0),
        pdesk::Key::PageDown => (KEY_PAGE_DOWN, 0),
        pdesk::Key::Control(letter) => (KEY_CONTROL, letter as u32),
        pdesk::Key::LayoutChanged => (KEY_LAYOUT_CHANGED, 0),
        pdesk::Key::Quit => (KEY_QUIT, 0),
        pdesk::Key::Screenshot => (KEY_SCREENSHOT, 0),
    }
}
