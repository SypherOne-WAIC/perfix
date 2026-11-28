//! Форматированный вывод (`stdio.h`).
//!
//! Ядро Perfix не предоставляет `FILE` и буферизованных потоков, поэтому
//! `printf` пишет напрямую в дескриптор 1. Для `snprintf` используется
//! обычный буфер вызывающей стороны.

use core::ffi::{c_char, c_int, c_void};

use crate::string::strlen;
use crate::syscall::{syscall3, SYS_WRITE};

/// Записывает буфер в файловый дескриптор.
pub unsafe fn write_fd(fd: i32, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }

    unsafe {
        syscall3(
            SYS_WRITE,
            fd as u32,
            bytes.as_ptr() as u32,
            bytes.len() as u32,
        );
    }
}

/// Сообщение об ошибке для обработчика паники.
pub fn write_stderr(bytes: &[u8]) {
    unsafe { write_fd(2, bytes) };
}

/// Приёмник отформатированных байт.
pub struct Writer {
    buffer: *mut u8,
    capacity: usize,
    stored: usize,
    total: usize,
    console: bool,
    fd: i32,
    pending: [u8; 128],
    pending_len: usize,
}

impl Writer {
    fn console(fd: i32) -> Self {
        Self {
            buffer: core::ptr::null_mut(),
            capacity: 0,
            stored: 0,
            total: 0,
            console: true,
            fd,
            pending: [0; 128],
            pending_len: 0,
        }
    }

    fn buffer(buffer: *mut u8, capacity: usize) -> Self {
        Self {
            buffer,
            capacity,
            stored: 0,
            total: 0,
            console: false,
            fd: 1,
            pending: [0; 128],
            pending_len: 0,
        }
    }

    fn flush(&mut self) {
        if self.pending_len > 0 {
            unsafe {
                write_fd(self.fd, &self.pending[..self.pending_len]);
            }
            self.pending_len = 0;
        }
    }

    fn put(&mut self, byte: u8) {
        self.total += 1;

        if self.console {
            self.pending[self.pending_len] = byte;
            self.pending_len += 1;

            if self.pending_len == self.pending.len() {
                self.flush();
            }
        } else if self.stored + 1 < self.capacity {
            unsafe { self.buffer.add(self.stored).write(byte) };
            self.stored += 1;
        }
    }

    fn put_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.put(byte);
        }
    }

    fn finish(mut self) -> usize {
        if self.console {
            self.flush();
        } else if self.capacity > 0 {
            let position = self.stored.min(self.capacity - 1);
            unsafe { self.buffer.add(position).write(0) };
        }

        self.total
    }
}

fn emit_padding(writer: &mut Writer, count: usize, byte: u8) {
    let mut index = 0;

    while index < count {
        writer.put(byte);
        index += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_number(
    writer: &mut Writer,
    value: u64,
    negative: bool,
    base: u64,
    upper: bool,
    width: usize,
    left: bool,
    zero: bool,
    plus: bool,
    space: bool,
    alternate: bool,
    precision: Option<usize>,
) {
    const DIGITS_LOWER: &[u8; 16] = b"0123456789abcdef";
    const DIGITS_UPPER: &[u8; 16] = b"0123456789ABCDEF";

    let mut digits = [0u8; 32];
    let mut count = 0usize;
    let mut value = value;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 {
            let digit = (value % base) as usize;
            digits[count] = if upper {
                DIGITS_UPPER[digit]
            } else {
                DIGITS_LOWER[digit]
            };
            count += 1;
            value /= base;
        }
    }

    let precision_zeros = precision
        .map(|precision| precision.saturating_sub(count))
        .unwrap_or(0);

    let sign = if negative {
        b'-'
    } else if plus {
        b'+'
    } else if space {
        b' '
    } else {
        0
    };

    let octal_leading_zero =
        alternate && base == 8 && digits[count - 1] != b'0';
    let prefix_length = if alternate && base == 16 {
        2
    } else if octal_leading_zero {
        1
    } else {
        0
    };

    let length = (if sign != 0 { 1 } else { 0 })
        + prefix_length
        + precision_zeros
        + count;

    let pad = width.saturating_sub(length);

    if !left && !(zero && precision.is_none()) {
        emit_padding(writer, pad, b' ');
    }

    if sign != 0 {
        writer.put(sign);
    }

    if alternate && base == 16 {
        writer.put(b'0');
        writer.put(if upper { b'X' } else { b'x' });
    } else if octal_leading_zero {
        writer.put(b'0');
    }

    if !left && zero && precision.is_none() {
        emit_padding(writer, pad, b'0');
    }

    emit_padding(writer, precision_zeros, b'0');

    let mut index = count;
    while index > 0 {
        index -= 1;
        writer.put(digits[index]);
    }

    if left {
        emit_padding(writer, pad, b' ');
    }
}

fn emit_string(writer: &mut Writer, bytes: &[u8], width: usize, left: bool) {
    let pad = width.saturating_sub(bytes.len());

    if !left {
        emit_padding(writer, pad, b' ');
    }

    writer.put_bytes(bytes);

    if left {
        emit_padding(writer, pad, b' ');
    }
}

unsafe fn c_bytes<'a>(pointer: *const c_char) -> &'a [u8] {
    if pointer.is_null() {
        return b"(null)";
    }

    let length = unsafe { strlen(pointer) };

    unsafe { core::slice::from_raw_parts(pointer as *const u8, length) }
}

/// Общий разбор формата. Макрос раскрывается в теле вариативной функции,
/// поэтому `$args.next_arg` работает напрямую: передавать `VaList` между
/// функциями на i386 нельзя.
macro_rules! format_impl {
    ($writer:expr, $format:expr, $args:ident) => {{
        let mut writer = $writer;
        let format: &[u8] = $format;
        let mut index = 0usize;

        while index < format.len() {
            let byte = format[index];

            if byte != b'%' {
                writer.put(byte);
                index += 1;
                continue;
            }

            index += 1;

            let mut left = false;
            let mut zero = false;
            let mut plus = false;
            let mut space = false;
            let mut alternate = false;

            loop {
                if index >= format.len() {
                    break;
                }

                match format[index] {
                    b'-' => {
                        left = true;
                        index += 1;
                    }
                    b'0' => {
                        zero = true;
                        index += 1;
                    }
                    b'+' => {
                        plus = true;
                        index += 1;
                    }
                    b' ' => {
                        space = true;
                        index += 1;
                    }
                    b'#' => {
                        alternate = true;
                        index += 1;
                    }
                    _ => break,
                }
            }

            let mut width = 0usize;

            while index < format.len() && format[index].is_ascii_digit() {
                width = width * 10 + (format[index] - b'0') as usize;
                index += 1;
            }

            let mut precision = None;

            if index < format.len() && format[index] == b'.' {
                index += 1;
                let mut value = 0usize;

                while index < format.len() && format[index].is_ascii_digit() {
                    value = value * 10 + (format[index] - b'0') as usize;
                    index += 1;
                }

                precision = Some(value);
            }

            let mut length = 0u8;

            while index < format.len() {
                match format[index] {
                    b'l' => {
                        if length < 2 {
                            length += 1;
                        }
                        index += 1;
                    }
                    b'h' => {
                        index += 1;
                    }
                    b'z' => {
                        length = 3;
                        index += 1;
                    }
                    _ => break,
                }
            }

            if index >= format.len() {
                break;
            }

            let specifier = format[index];
            index += 1;

            match specifier {
                b'%' => writer.put(b'%'),
                b'c' => {
                    let value = unsafe { $args.next_arg::<c_int>() };
                    let character = value as u8;
                    let pad = width.saturating_sub(1);

                    if !left {
                        emit_padding(&mut writer, pad, b' ');
                    }

                    writer.put(character);

                    if left {
                        emit_padding(&mut writer, pad, b' ');
                    }
                }
                b's' => {
                    let pointer = unsafe { $args.next_arg::<*const c_char>() };
                    let mut bytes = unsafe { c_bytes(pointer) };

                    if let Some(limit) = precision {
                        if bytes.len() > limit {
                            bytes = &bytes[..limit];
                        }
                    }

                    emit_string(&mut writer, bytes, width, left);
                }
                b'd' | b'i' => {
                    let value: i64 = match length {
                        0 => (unsafe { $args.next_arg::<c_int>() }) as i64,
                        1 => (unsafe { $args.next_arg::<core::ffi::c_long>() }) as i64,
                        2 => unsafe { $args.next_arg::<core::ffi::c_longlong>() },
                        _ => (unsafe { $args.next_arg::<isize>() }) as i64,
                    };

                    let negative = value < 0;
                    let magnitude = value.unsigned_abs();

                    emit_number(
                        &mut writer, magnitude, negative, 10, false, width, left, zero,
                        plus, space, alternate, precision,
                    );
                }
                b'u' => {
                    let value: u64 = match length {
                        0 => (unsafe { $args.next_arg::<core::ffi::c_uint>() }) as u64,
                        1 => (unsafe { $args.next_arg::<core::ffi::c_ulong>() }) as u64,
                        2 => unsafe { $args.next_arg::<core::ffi::c_ulonglong>() },
                        _ => (unsafe { $args.next_arg::<usize>() }) as u64,
                    };

                    emit_number(
                        &mut writer, value, false, 10, false, width, left, zero, false,
                        false, alternate, precision,
                    );
                }
                b'x' | b'X' => {
                    let value: u64 = match length {
                        0 => (unsafe { $args.next_arg::<core::ffi::c_uint>() }) as u64,
                        1 => (unsafe { $args.next_arg::<core::ffi::c_ulong>() }) as u64,
                        2 => unsafe { $args.next_arg::<core::ffi::c_ulonglong>() },
                        _ => (unsafe { $args.next_arg::<usize>() }) as u64,
                    };

                    emit_number(
                        &mut writer,
                        value,
                        false,
                        16,
                        specifier == b'X',
                        width,
                        left,
                        zero,
                        false,
                        false,
                        alternate,
                        precision,
                    );
                }
                b'o' => {
                    let value: u64 = match length {
                        0 => (unsafe { $args.next_arg::<core::ffi::c_uint>() }) as u64,
                        1 => (unsafe { $args.next_arg::<core::ffi::c_ulong>() }) as u64,
                        2 => unsafe { $args.next_arg::<core::ffi::c_ulonglong>() },
                        _ => (unsafe { $args.next_arg::<usize>() }) as u64,
                    };

                    emit_number(
                        &mut writer, value, false, 8, false, width, left, zero, false,
                        false, alternate, precision,
                    );
                }
                b'p' => {
                    let pointer = (unsafe { $args.next_arg::<*const c_void>() }) as usize;

                    emit_number(
                        &mut writer,
                        pointer as u64,
                        false,
                        16,
                        false,
                        width,
                        left,
                        zero,
                        false,
                        false,
                        true,
                        precision,
                    );
                }
                other => {
                    writer.put(b'%');
                    writer.put(other);
                }
            }
        }

        writer.finish()
    }};
}

/// `printf(format, ...)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn printf(format: *const c_char, mut args: ...) -> c_int {
    if format.is_null() {
        return 0;
    }

    format_impl!(Writer::console(1), unsafe { c_bytes(format) }, args) as c_int
}

/// `sprintf(buffer, format, ...)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprintf(
    buffer: *mut c_char,
    format: *const c_char,
    mut args: ...,
) -> c_int {
    if format.is_null() || buffer.is_null() {
        return 0;
    }

    format_impl!(
        Writer::buffer(buffer as *mut u8, usize::MAX),
        unsafe { c_bytes(format) },
        args
    ) as c_int
}

/// `snprintf(buffer, size, format, ...)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn snprintf(
    buffer: *mut c_char,
    size: usize,
    format: *const c_char,
    mut args: ...,
) -> c_int {
    if format.is_null() {
        return 0;
    }

    format_impl!(
        Writer::buffer(buffer as *mut u8, size),
        unsafe { c_bytes(format) },
        args
    ) as c_int
}

/// `putchar(character)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn putchar(character: c_int) -> c_int {
    let byte = character as u8;
    unsafe { write_fd(1, &[byte]) };
    character
}

/// `puts(string)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn puts(string: *const c_char) -> c_int {
    if string.is_null() {
        return -1;
    }

    let bytes = unsafe { c_bytes(string) };
    unsafe {
        write_fd(1, bytes);
        write_fd(1, b"\n");
    }

    0
}
