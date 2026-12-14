// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Совместимость с `kernel/src/exec.rs` для оболочки.
//!
//! Полноценный `shell.rs` вызывает `exec::run_with_args`; на amd64
//! программа запускается через `exec64`, а вывод идёт в консоль.

use crate::fs::FileLocation;
use crate::vga;

/// Вывод программы в консоль (для sysfile).
pub fn write_output(pointer: u32, length: u32) -> u32 {
    if pointer == 0 || length == 0 {
        return 0;
    }

    let bytes = unsafe {
        core::slice::from_raw_parts(pointer as *const u8, length as usize)
    };

    crate::console::write_bytes(bytes);
    length
}

/// Определяет класс ELF и запускает нужный загрузчик.
pub fn run_path(path: &[u8]) -> Result<i32, &'static [u8]> {
    let mut header = [0u8; 16];
    let size = crate::fsbridge::file_size(path)?;

    if size < 16 {
        return Err(b"file is too small");
    }

    let read = crate::fsbridge::read_file_range(path, 0, &mut header)?;

    if read < 16 || header[0..4] != [0x7f, b'E', b'L', b'F'] {
        return Err(b"not an ELF file");
    }

    match header[4] {
        1 => crate::exec32::run_path(path),
        2 => crate::exec64::run_path(path),
        _ => Err(b"unsupported ELF class"),
    }
}

pub fn run_with_args(
    location: &FileLocation,
    start_row: usize,
    _arguments: &[u8],
) -> usize {
    // Программа печатает через консоль (write/1), поэтому ставим её
    // курсор на строку вывода оболочки: иначе текст уходит в начало
    // экрана, а приглашение остаётся на старой строке.
    crate::console::set_position(start_row, 0);

    let result = run_path(location.path());

    match result {
        Ok(code) => {
            crate::console::print(format_args!(
                "\nProgram finished, exit code: {}\n",
                code
            ));

            crate::console::position().0
        }
        Err(message) => {
            crate::console::print(format_args!("\nexec: "));
            crate::console::write_bytes(message);
            crate::console::print(format_args!("\n"));
            crate::console::position().0
        }
    }
}
