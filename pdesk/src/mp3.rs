// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Декодирование MP3 через компактный minimp3.
//!
//! minimp3 собирается из `pdesk/c/mp3.c` в freestanding-режиме и не
//! требует libc или malloc. Состояние декодера хранится вызывающей
//! стороной, поэтому утечек и скрытых выделений памяти нет.
//!
//! Дополнительно модуль умеет оценивать основной тон кадра: PC Speaker
//! воспроизводит только одну частоту, поэтому из PCM берётся наиболее
//! выраженная периодическая составляющая.

/// Максимум PCM-сэмплов на кадр (1152 на канал, стерео).
pub const MAX_SAMPLES: usize = 1152 * 2;

#[repr(C)]
struct Mp3Dec {
    mdct_overlap: [[f32; 9 * 32]; 2],
    qmf_state: [f32; 15 * 2 * 32],
    reserv: i32,
    free_format_bytes: i32,
    header: [u8; 4],
    reserv_buf: [u8; 511],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Mp3FrameInfo {
    frame_bytes: i32,
    frame_offset: i32,
    channels: i32,
    hz: i32,
    layer: i32,
    bitrate_kbps: i32,
}

unsafe extern "C" {
    fn mp3dec_init(decoder: *mut Mp3Dec);
    fn mp3dec_decode_frame(
        decoder: *mut Mp3Dec,
        mp3: *const u8,
        mp3_bytes: i32,
        pcm: *mut i16,
        info: *mut Mp3FrameInfo,
    ) -> i32;
}

/// Результат разбора одного кадра.
#[derive(Clone, Copy)]
pub struct Decoded {
    /// Сэмплов на канал; 0 — кадр пропущен или данных мало.
    pub samples: usize,
    pub channels: usize,
    pub sample_rate: u32,
    /// Сколько байт входных данных относится к кадру (включая мусор).
    pub frame_bytes: usize,
    /// Смещение начала кадра внутри входного буфера.
    pub frame_offset: usize,
    pub layer: u32,
    pub bitrate: u32,
}

/// Состояние MP3-декодера.
pub struct Decoder {
    state: Mp3Dec,
}

impl Decoder {
    pub fn new() -> Self {
        let mut state = Mp3Dec {
            mdct_overlap: [[0.0; 9 * 32]; 2],
            qmf_state: [0.0; 15 * 2 * 32],
            reserv: 0,
            free_format_bytes: 0,
            header: [0; 4],
            reserv_buf: [0; 511],
        };

        unsafe {
            mp3dec_init(&mut state);
        }

        Self { state }
    }

    /// Декодирует один кадр из начала `data`.
    ///
    /// `pcm` должен вмещать [`MAX_SAMPLES`] сэмплов. Если кадр ещё не
    /// помещается целиком, `samples == 0`, а `frame_bytes` показывает,
    /// сколько байт можно безопасно пропустить.
    pub fn decode(&mut self, data: &[u8], pcm: &mut [i16; MAX_SAMPLES]) -> Decoded {
        let mut info = Mp3FrameInfo::default();
        let bytes = data.len().min(i32::MAX as usize) as i32;

        let samples = unsafe {
            mp3dec_decode_frame(
                &mut self.state,
                data.as_ptr(),
                bytes,
                pcm.as_mut_ptr(),
                &mut info,
            )
        };

        Decoded {
            samples: samples.max(0) as usize,
            channels: info.channels.max(1) as usize,
            sample_rate: info.hz.max(1) as u32,
            frame_bytes: info.frame_bytes.max(0) as usize,
            frame_offset: info.frame_offset.max(0) as usize,
            layer: info.layer.max(0) as u32,
            bitrate: info.bitrate_kbps.max(0) as u32,
        }
    }
}

/// Частота дискретизации для оценки тона. Понижение до ~11 кГц
/// уменьшает объём автокорреляции и не мешает мелодии.
const PITCH_RATE: u32 = 11_025;
/// Длина окна анализа в пониженных сэмплах.
const ANALYSIS_LEN: usize = 256;
/// Минимальная и максимальная оцениваемые частоты.
const PITCH_MIN_HZ: u32 = 70;
const PITCH_MAX_HZ: u32 = 2_000;
/// Порог тишины (средняя абсолютная амплитуда).
const SILENCE_LEVEL: i32 = 120;

/// Оценивает основной тон PCM-кадра.
///
/// Возвращает 0 для тишины или слишком шумного сигнала. Это не
/// спектральный анализ: цель — выбрать одну ноту для PC Speaker.
pub fn dominant_frequency(pcm: &[i16], channels: usize, sample_rate: u32) -> u32 {
    if channels == 0 || sample_rate == 0 {
        return 0;
    }

    let frames = pcm.len() / channels;

    if frames < 32 {
        return 0;
    }

    let factor = (sample_rate / PITCH_RATE).max(1) as usize;
    let count = (frames / factor).min(ANALYSIS_LEN);

    if count < 16 {
        return 0;
    }

    let mut samples = [0i32; ANALYSIS_LEN];
    let mut sum = 0i64;

    for (index, slot) in samples[..count].iter_mut().enumerate() {
        let start = index * factor;
        let mut value = 0i32;

        for frame in start..start + factor {
            for channel in 0..channels {
                value += pcm[frame * channels + channel] as i32;
            }
        }

        value /= (factor * channels) as i32;
        *slot = value;
        sum += value as i64;
    }

    let mean = (sum / count as i64) as i32;
    let mut magnitude = 0i64;

    for sample in &mut samples[..count] {
        *sample -= mean;
        magnitude += (*sample as i64).abs();
    }

    if magnitude / (count as i64) < SILENCE_LEVEL as i64 {
        return 0;
    }

    let rate = sample_rate / factor as u32;
    let min_lag = (rate / PITCH_MAX_HZ).max(1) as usize;
    let max_lag = (rate / PITCH_MIN_HZ) as usize;

    if max_lag >= count {
        return 0;
    }

    let mut best_lag = 0usize;
    let mut best_score = 0f64;

    for lag in min_lag..=max_lag {
        let mut cross = 0i64;
        let mut left = 0i64;
        let mut right = 0i64;

        for index in 0..count - lag {
            let a = samples[index] as i64;
            let b = samples[index + lag] as i64;
            cross += a * b;
            left += a * a;
            right += b * b;
        }

        if left == 0 || right == 0 {
            continue;
        }

        // Нормированная автокорреляция без sqrt: сравниваем квадраты.
        let score = (cross as f64) * (cross as f64) / ((left as f64) * (right as f64));

        if score > best_score {
            best_score = score;
            best_lag = lag;
        }
    }

    if best_lag == 0 || best_score < 0.45 {
        return 0;
    }

    // Автокорреляция иногда выбирает октаву ниже. Если более короткий
    // лаг почти так же хорош, берём его: мелодия звучит выше и яснее.
    let mut chosen = best_lag;
    let threshold = best_score * 0.85;

    for lag in min_lag..best_lag {
        let mut cross = 0i64;
        let mut left = 0i64;
        let mut right = 0i64;

        for index in 0..count - lag {
            let a = samples[index] as i64;
            let b = samples[index + lag] as i64;
            cross += a * b;
            left += a * a;
            right += b * b;
        }

        if left == 0 || right == 0 {
            continue;
        }

        let score = (cross as f64) * (cross as f64) / ((left as f64) * (right as f64));

        if score >= threshold {
            chosen = lag;
            break;
        }
    }

    let frequency = rate / chosen as u32;
    frequency.clamp(PITCH_MIN_HZ, PITCH_MAX_HZ)
}
