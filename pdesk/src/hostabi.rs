// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! ABI хост-вызовов пользовательского pdesk (syscall `0x510`).
//!
//! Ядро и ring-3 оболочка используют общую раскладку [`HostCall`].
//! Буферы передаются указателями на память вызывающего процесса; ядро
//! проверяет и копирует их через `usercopy`.

/// Номер системного вызова платформы pdesk (`EAX`).
pub const HOST_SYSCALL: u32 = 0x510;

/// Буфер строки ошибки/сообщения.
pub const HOST_MESSAGE: usize = 256;

/// Запрос платформы pdesk.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostCall {
    pub op: u32,
    /// Скалярные аргументы/результаты.
    pub a: [i32; 6],
    /// Указатели на пользовательские буферы.
    pub ptr: [u32; 4],
    /// Длины пользовательских буферов в байтах.
    pub len: [u32; 4],
    /// Скалярные результаты операции.
    pub out: [u32; 4],
    /// Текст ошибки или сообщения.
    pub msg: [u8; HOST_MESSAGE],
    pub msg_len: u32,
    pub reserved: u32,
}

impl HostCall {
    pub const fn empty() -> Self {
        Self {
            op: 0,
            a: [0; 6],
            ptr: [0; 4],
            len: [0; 4],
            out: [0; 4],
            msg: [0; HOST_MESSAGE],
            msg_len: 0,
            reserved: 0,
        }
    }
}

// Операции платформы.
pub const OP_SCREEN_SIZE: u32 = 1;
pub const OP_FILL_RECT: u32 = 2;
pub const OP_DRAW_RECT: u32 = 3;
pub const OP_DRAW_TEXT: u32 = 4;
pub const OP_READ_PIXEL: u32 = 5;
pub const OP_WRITE_PIXEL: u32 = 6;
pub const OP_READ_RECT: u32 = 7;
pub const OP_WRITE_RECT: u32 = 8;
pub const OP_PRESENT: u32 = 9;
pub const OP_READ_KEY: u32 = 10;
pub const OP_MOUSE: u32 = 11;
pub const OP_LOCALE: u32 = 12;
pub const OP_TIMEZONE_MINUTES: u32 = 13;
pub const OP_TIMEZONE_SAVED: u32 = 14;
pub const OP_SET_TIMEZONE_MINUTES: u32 = 15;
pub const OP_SYSTEM_INFO: u32 = 16;
pub const OP_PROMPT: u32 = 17;
pub const OP_RUN_COMMAND: u32 = 18;
pub const OP_IS_INTERACTIVE_COMMAND: u32 = 19;
pub const OP_SUPER_PASSWORD_REQUIRED: u32 = 20;
pub const OP_LOGIN_REQUIRED: u32 = 21;
pub const OP_AUTHENTICATE: u32 = 22;
pub const OP_RUN_ELEVATED_COMMAND: u32 = 23;
pub const OP_LIST_DIRECTORY: u32 = 24;
pub const OP_DISK_LIST: u32 = 25;
pub const OP_CREATE_DIRECTORY: u32 = 26;
pub const OP_REMOVE_PATH: u32 = 27;
pub const OP_RENAME_PATH: u32 = 28;
pub const OP_COPY_PATH: u32 = 29;
pub const OP_SHUTDOWN: u32 = 30;
pub const OP_REBOOT: u32 = 31;
pub const OP_TICKS: u32 = 32;
pub const OP_TICKS_PER_SECOND: u32 = 33;
pub const OP_INSTALL_TARGETS: u32 = 34;
pub const OP_CREATE_MBR: u32 = 35;
pub const OP_INSTALL_PERFIX: u32 = 36;
pub const OP_INSTALLER_AVAILABLE: u32 = 37;
pub const OP_SPEAKER_TONE: u32 = 38;
pub const OP_HOME_DIR: u32 = 39;
pub const OP_FILE_SIZE: u32 = 40;
pub const OP_READ_FILE_RANGE: u32 = 41;
pub const OP_LOAD_TEXT_FILE: u32 = 42;
pub const OP_SAVE_TEXT_FILE: u32 = 43;
pub const OP_SAVE_BINARY_FILE: u32 = 44;
pub const OP_BROWSE: u32 = 45;
pub const OP_FETCH_RESOURCE: u32 = 46;
pub const OP_SUBMIT_RESOURCE: u32 = 47;
pub const OP_TCP_CONNECT: u32 = 48;
pub const OP_TCP_SEND: u32 = 49;
pub const OP_TCP_RECEIVE: u32 = 50;
pub const OP_TCP_PEER_CLOSED: u32 = 51;
pub const OP_TCP_CLOSE: u32 = 52;
pub const OP_TLS_CONNECT: u32 = 53;
pub const OP_TLS_SEND: u32 = 54;
pub const OP_TLS_RECEIVE: u32 = 55;
pub const OP_TLS_PEER_CLOSED: u32 = 56;
pub const OP_TLS_CLOSE: u32 = 57;
pub const OP_LAUNCH_PROGRAM: u32 = 58;
pub const OP_IDLE: u32 = 59;
pub const OP_YIELD: u32 = 60;
pub const OP_CLOCK: u32 = 61;

// Сеанс интерактивной программы в окне pterm.
pub const OP_SESSION_START: u32 = 62;
pub const OP_SESSION_READ: u32 = 63;
pub const OP_SESSION_POLL: u32 = 64;
pub const OP_SESSION_END: u32 = 65;
pub const OP_SESSION_KEY: u32 = 66;

// Кодировка клавиш pdesk для сеанса pterm.
pub const KEY_CHAR: u32 = 1;
pub const KEY_ENTER: u32 = 2;
pub const KEY_BACKSPACE: u32 = 3;
pub const KEY_TAB: u32 = 4;
pub const KEY_ESCAPE: u32 = 5;
pub const KEY_DELETE: u32 = 6;
pub const KEY_HOME: u32 = 7;
pub const KEY_END: u32 = 8;
pub const KEY_ARROW_UP: u32 = 9;
pub const KEY_ARROW_DOWN: u32 = 10;
pub const KEY_ARROW_LEFT: u32 = 11;
pub const KEY_ARROW_RIGHT: u32 = 12;
pub const KEY_PAGE_UP: u32 = 13;
pub const KEY_PAGE_DOWN: u32 = 14;
pub const KEY_CONTROL: u32 = 15;
pub const KEY_LAYOUT_CHANGED: u32 = 16;
pub const KEY_SCREENSHOT: u32 = 17;
pub const KEY_QUIT: u32 = 18;

/// Запись каталога в формате хост-вызова.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WireDirEntry {
    pub name: [u8; 128],
    pub name_len: u32,
    pub is_dir: u32,
    pub size_lo: u32,
    pub size_hi: u32,
}

impl WireDirEntry {
    pub const EMPTY: Self = Self {
        name: [0; 128],
        name_len: 0,
        is_dir: 0,
        size_lo: 0,
        size_hi: 0,
    };
}

/// Раздел диска в формате хост-вызова.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WireDiskEntry {
    pub name: [u8; 8],
    pub name_len: u32,
    pub kind: u32,
    pub sectors: u32,
}

impl WireDiskEntry {
    pub const EMPTY: Self = Self {
        name: [0; 8],
        name_len: 0,
        kind: 0,
        sectors: 0,
    };
}

/// Цель установки в формате хост-вызова.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WireInstallTarget {
    pub number: u32,
    pub sectors: u32,
    pub ext4: u32,
    pub device: u32,
    pub needs_mbr: u32,
}

impl WireInstallTarget {
    pub const EMPTY: Self = Self {
        number: 0,
        sectors: 0,
        ext4: 0,
        device: 0,
        needs_mbr: 0,
    };
}
