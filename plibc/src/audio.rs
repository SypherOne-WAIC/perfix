// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! C-интерфейс аудиовыхода Perfix (`audio.h`).
//!
//! Звук передаётся в ядро неблокирующим системным вызовом: программа
//! складывает PCM в очередь драйвера и сразу продолжает работу.
//! Формат — 48 кГц, 16 бит, стерео (чередующиеся L, R).

use core::ffi::c_int;

use crate::syscall::{syscall2, SYS_AUDIO};

/// Добавляет PCM в очередь звуковой карты.
///
/// `samples` — указатель на чередующиеся 16-битные отсчёты, `bytes` —
/// размер буфера в байтах. Возвращает число принятых байт (может быть
/// меньше `bytes`, если очередь заполнена).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perfix_audio_write(
    samples: *const u8,
    bytes: u32,
) -> c_int {
    if samples.is_null() || bytes < 4 {
        return 0;
    }

    unsafe { syscall2(SYS_AUDIO, samples as usize, bytes as usize) as c_int }
}

/// Останавливает воспроизведение и очищает очередь.
#[unsafe(no_mangle)]
pub extern "C" fn perfix_audio_stop() {
    unsafe {
        syscall2(SYS_AUDIO, 0, 0) as c_int;
    }
}
