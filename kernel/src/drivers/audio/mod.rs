// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Аудиодрайверы.
//!
//! Сейчас поддерживается Intel AC'97 — самая простая звуковая карта,
//! которую умеет эмулировать QEMU (`-device AC97`). Общий API драйвера
//! позволяет проигрывать готовый PCM и генерировать тональные сигналы;
//! им пользуется команда `sound` и, в перспективе, игры.

pub mod ac97;

#[allow(unused_imports)]
pub use ac97::{
    bus_base, device_id, init, mixer_base, play_mono, play_stereo, play_tone,
    ready, sample_rate, set_volume, stop, stream_stop, volume,
};

/// Принимает PCM из программы: `pointer` — чередующиеся i16 (L, R, ...),
/// `bytes` — размер в байтах. Нулевой указатель останавливает поток.
///
/// Возвращает число принятых байт. Функция не ждёт проигрывания.
pub fn write(pointer: u32, bytes: u32) -> i32 {
    if pointer == 0 {
        stream_stop();
        return 0;
    }

    if !ready() || bytes < 4 {
        return 0;
    }

    let bytes = (bytes as usize) & !3;

    if !crate::usercopy::access(pointer, bytes, false) {
        return -crate::errno::EFAULT;
    }

    let samples = unsafe {
        core::slice::from_raw_parts(pointer as *const i16, bytes / 2)
    };

    ac97::stream_write(samples) as i32
}
