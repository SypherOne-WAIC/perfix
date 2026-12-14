// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! PMusic — проигрыватель MP3 на PC Speaker.
//!
//! MP3 декодируется компактным minimp3, а из PCM выбирается основной
//! тон кадра. PC Speaker воспроизводит только одну частоту, поэтому
//! стерео/аккорды сводятся к мелодической линии. Файлы читаются
//! потоково, чтобы не занимать всю память арены.

use crate::locale::{backend_message, tr, Text};
use crate::mp3::{self, Decoder};
use crate::window::Rect;
use crate::{push_decimal, push_text, Key, Platform, TEXT_COLOR, WINDOW_COLOR};
use core::ptr;

/// Ширина клиентской области окна.
pub const CONTENT_WIDTH: i32 = 640;
/// Высота клиентской области окна.
pub const CONTENT_HEIGHT: i32 = 440;

const PATH_CAPACITY: usize = 512;
const MAX_FILES: usize = 24;
const LIST_TOP: i32 = 92;
const ROW_HEIGHT: i32 = 24;
const MAX_ROWS: usize = 9;
const MAX_STATUS: usize = 200;
/// Буфер чтения MP3. Файл читается кусками, а не целиком.
const STREAM_SIZE: usize = 64 * 1024;
/// Сколько кадров максимум догоняем за один тик, чтобы интерфейс
/// не замирал после паузы.
const MAX_CATCH_UP_FRAMES: usize = 4;

const BACKGROUND: u32 = 0x000c0c0c;
const HEADER_COLOR: u32 = 0x00ffffff;
const HINT_COLOR: u32 = 0x0090a0b0;
const SELECTED_COLOR: u32 = 0x002c5a7c;
const ROW_BORDER: u32 = 0x00304050;
const SUCCESS_COLOR: u32 = 0x0060e080;
const ERROR_COLOR: u32 = 0x00f07070;

pub struct Music {
    files: [[u8; PATH_CAPACITY]; MAX_FILES],
    lengths: [usize; MAX_FILES],
    count: usize,
    selected: usize,
    scroll: usize,

    status: [u8; MAX_STATUS],
    status_len: usize,
    status_error: bool,

    path: [u8; PATH_CAPACITY],
    path_len: usize,
    file_size: u64,
    file_offset: u64,
    stream: Option<&'static mut [u8]>,
    stream_len: usize,
    eof: bool,
    decoder: *mut Decoder,
    pcm: [i16; mp3::MAX_SAMPLES],

    loaded: bool,
    playing: bool,
    paused: bool,
    ended: bool,
    next_tick: u64,
    frequency: u32,
    sample_rate: u32,
    channels: usize,
    bitrate: u32,
    layer: u32,
    frame_ms: u32,
}

impl Music {
    pub fn new() -> Self {
        Self {
            files: [[0; PATH_CAPACITY]; MAX_FILES],
            lengths: [0; MAX_FILES],
            count: 0,
            selected: 0,
            scroll: 0,
            status: [0; MAX_STATUS],
            status_len: 0,
            status_error: false,
            path: [0; PATH_CAPACITY],
            path_len: 0,
            file_size: 0,
            file_offset: 0,
            stream: None,
            stream_len: 0,
            eof: false,
            decoder: ptr::null_mut(),
            pcm: [0; mp3::MAX_SAMPLES],
            loaded: false,
            playing: false,
            paused: false,
            ended: false,
            next_tick: 0,
            frequency: 0,
            sample_rate: 0,
            channels: 0,
            bitrate: 0,
            layer: 0,
            frame_ms: 0,
        }
    }

    fn set_status(&mut self, text: &[u8], error: bool) {
        self.status_len = text.len().min(MAX_STATUS);
        self.status[..self.status_len].copy_from_slice(&text[..self.status_len]);
        self.status_error = error;
    }

    fn set_error(&mut self, message: &'static [u8]) {
        self.set_status(&backend_message(message), true);
    }

    /// Загружает список MP3 из домашнего каталога при первом показе.
    pub fn ensure_loaded(&mut self, platform: &mut dyn Platform) {
        if !self.loaded {
            self.refresh(platform);
        }
    }

    fn refresh(&mut self, platform: &mut dyn Platform) {
        self.loaded = true;
        self.count = 0;
        self.selected = 0;
        self.scroll = 0;

        let mut home = [0u8; PATH_CAPACITY];
        let home_len = platform.home_dir(&mut home).min(home.len());

        if home_len == 0 {
            self.set_status(tr(Text::MusicNoHome), true);
            return;
        }

        let home = &home[..home_len];
        let mut entries = [crate::DirEntry::EMPTY; 128];

        match platform.list_directory(home, &mut entries) {
            Ok(count) => {
                for entry in &entries[..count.min(entries.len())] {
                    if entry.is_dir
                        || !is_mp3(entry.name())
                        || self.count >= MAX_FILES
                    {
                        continue;
                    }

                    let mut path = [0u8; PATH_CAPACITY];
                    let mut length = home_len.min(path.len());
                    path[..length].copy_from_slice(&home[..length]);

                    if length > 0 && path[length - 1] != b'/' {
                        if length >= path.len() {
                            continue;
                        }

                        path[length] = b'/';
                        length += 1;
                    }

                    let name_len = entry.name().len().min(path.len() - length);
                    path[length..length + name_len]
                        .copy_from_slice(&entry.name()[..name_len]);
                    length += name_len;
                    self.files[self.count] = path;
                    self.lengths[self.count] = length;
                    self.count += 1;
                }

                if self.count == 0 {
                    self.set_status(tr(Text::MusicNoFiles), false);
                } else {
                    let mut text = [0u8; MAX_STATUS];
                    let mut length = push_text(&mut text, 0, tr(Text::MusicFilesPrefix));
                    length = push_decimal(&mut text, length, self.count as u32);
                    self.set_status(&text[..length], false);
                }
            }
            Err(message) => self.set_error(message),
        }
    }

    fn selected_path(&self, out: &mut [u8]) -> usize {
        if self.count == 0 || self.selected >= self.count {
            return 0;
        }

        let length = self.lengths[self.selected].min(out.len());
        out[..length].copy_from_slice(&self.files[self.selected][..length]);
        length
    }

    /// Начинает воспроизведение файла по указанному пути.
    pub fn open(&mut self, platform: &mut dyn Platform, path: &[u8]) {
        self.stop(platform);

        if !self.loaded {
            self.refresh(platform);
        }

        if path.is_empty() {
            self.refresh(platform);
            return;
        }

        self.file_size = match platform.file_size(path) {
            Ok(size) if size > 0 => size,
            Ok(_) => {
                self.set_status(tr(Text::MusicEmptyFile), true);
                return;
            }
            Err(message) => {
                self.set_error(message);
                return;
            }
        };

        if self.decoder.is_null() {
            let Some(memory) = platform.allocate_buffer(core::mem::size_of::<Decoder>())
            else {
                self.set_status(tr(Text::MusicNoMemory), true);
                return;
            };

            self.decoder = memory.as_mut_ptr() as *mut Decoder;
        }

        if self.stream.is_none() {
            match platform.allocate_buffer(STREAM_SIZE) {
                Some(buffer) => self.stream = Some(buffer),
                None => {
                    self.set_status(tr(Text::MusicNoMemory), true);
                    return;
                }
            }
        }

        unsafe {
            ptr::write(self.decoder, Decoder::new());
        }

        self.path_len = path.len().min(self.path.len());
        self.path[..self.path_len].copy_from_slice(&path[..self.path_len]);
        self.file_offset = 0;
        self.stream_len = 0;
        self.eof = false;
        self.ended = false;
        self.paused = false;
        self.playing = true;
        self.frequency = 0;
        self.frame_ms = 0;
        self.next_tick = platform.ticks();

        let mut text = [0u8; MAX_STATUS];
        let mut length = push_text(&mut text, 0, tr(Text::MusicPlayingPrefix));
        let name = file_name(path);
        length = push_text(&mut text, length, name);
        self.set_status(&text[..length], false);
    }

    /// Переключает паузу.
    pub fn toggle_pause(&mut self, platform: &mut dyn Platform) {
        if !self.playing {
            return;
        }

        self.paused = !self.paused;

        if self.paused {
            platform.speaker_tone(0);
            self.set_status(tr(Text::MusicPaused), false);
        } else {
            self.next_tick = platform.ticks();
            self.set_status(tr(Text::MusicResumed), false);
        }
    }

    /// Останавливает воспроизведение и выключает динамик.
    pub fn stop(&mut self, platform: &mut dyn Platform) {
        platform.speaker_tone(0);
        self.playing = false;
        self.paused = false;
        self.frequency = 0;
    }

    /// Догружает данные из файла в потоковый буфер.
    fn fill(&mut self, platform: &mut dyn Platform) -> bool {
        if self.eof || self.file_offset >= self.file_size {
            self.eof = true;
            return false;
        }

        let Some(buffer) = self.stream.as_mut() else {
            return false;
        };

        if self.stream_len >= buffer.len() {
            return false;
        }

        match platform.read_file_range(
            &self.path[..self.path_len],
            self.file_offset,
            &mut buffer[self.stream_len..],
        ) {
            Ok(0) => {
                self.eof = true;
                false
            }
            Ok(read) => {
                self.file_offset += read as u64;
                self.stream_len += read;

                if self.file_offset >= self.file_size {
                    self.eof = true;
                }

                true
            }
            Err(message) => {
                self.set_error(message);
                self.eof = true;
                false
            }
        }
    }

    fn consume(&mut self, bytes: usize) {
        let bytes = bytes.min(self.stream_len);
        let Some(buffer) = self.stream.as_mut() else {
            self.stream_len = 0;
            return;
        };

        buffer.copy_within(bytes..self.stream_len, 0);
        self.stream_len -= bytes;
    }

    /// Декодирует следующий кадр и обновляет частоту динамика.
    fn decode_frame(&mut self, platform: &mut dyn Platform) -> bool {
        if self.decoder.is_null() {
            return false;
        }

        loop {
            if self.stream_len == 0 {
                if !self.fill(platform) {
                    return false;
                }
            }

            let Some(buffer) = self.stream.as_mut() else {
                return false;
            };

            let data = &buffer[..self.stream_len];
            let decoded = unsafe { (*self.decoder).decode(data, &mut self.pcm) };

            if decoded.samples > 0 {
                let used = decoded.frame_offset + decoded.frame_bytes;

                if used == 0 {
                    return false;
                }

                self.consume(used);
                self.channels = decoded.channels.max(1);
                self.sample_rate = decoded.sample_rate.max(1);
                self.bitrate = decoded.bitrate;
                self.layer = decoded.layer;
                let samples = decoded.samples * self.channels;
                self.frequency = mp3::dominant_frequency(
                    &self.pcm[..samples.min(self.pcm.len())],
                    self.channels,
                    self.sample_rate,
                );
                self.frame_ms = ((decoded.samples as u64 * 1000
                    / self.sample_rate as u64)
                    .max(1)) as u32;

                platform.speaker_tone(self.frequency);
                return true;
            }

            if decoded.frame_bytes > 0 {
                self.consume(decoded.frame_bytes);
                continue;
            }

            if !self.fill(platform) {
                return false;
            }
        }
    }

    /// Продвигает воспроизведение. Возвращает `true`, если нужна
    /// перерисовка окна.
    pub fn tick(&mut self, platform: &mut dyn Platform, window_open: bool) -> bool {
        if !window_open {
            if self.playing || self.frequency != 0 {
                self.stop(platform);
                return true;
            }

            return false;
        }

        if !self.playing || self.paused {
            return false;
        }

        let now = platform.ticks();

        if now < self.next_tick {
            return false;
        }

        let per_second = platform.ticks_per_second().max(1);
        let mut decoded = 0usize;
        let mut redraw = false;

        while decoded < MAX_CATCH_UP_FRAMES && now >= self.next_tick {
            if !self.decode_frame(platform) {
                self.playing = false;
                self.ended = true;
                self.frequency = 0;
                platform.speaker_tone(0);
                self.set_status(tr(Text::MusicFinished), false);
                redraw = true;
                break;
            }

            let duration = per_second.saturating_mul(self.frame_ms as u64) / 1000;
            self.next_tick = self.next_tick.saturating_add(duration.max(1));
            decoded += 1;
            redraw = true;
        }

        redraw
    }

    pub fn handle_key(&mut self, platform: &mut dyn Platform, key: Key) -> bool {
        self.ensure_loaded(platform);

        match key {
            Key::ArrowUp if self.count > 0 => {
                self.selected = if self.selected == 0 {
                    self.count - 1
                } else {
                    self.selected - 1
                };
                self.clamp_scroll();
                true
            }
            Key::ArrowDown if self.count > 0 => {
                self.selected = (self.selected + 1) % self.count;
                self.clamp_scroll();
                true
            }
            Key::Home if self.count > 0 => {
                self.selected = 0;
                self.clamp_scroll();
                true
            }
            Key::End if self.count > 0 => {
                self.selected = self.count - 1;
                self.clamp_scroll();
                true
            }
            Key::Enter => {
                let mut path = [0u8; PATH_CAPACITY];
                let length = self.selected_path(&mut path);

                if length > 0 {
                    let path = path;
                    self.open(platform, &path[..length]);
                }

                true
            }
            Key::Char(b' ') => {
                if self.playing {
                    self.toggle_pause(platform);
                } else {
                    let mut path = [0u8; PATH_CAPACITY];
                    let length = self.selected_path(&mut path);

                    if length > 0 {
                        self.open(platform, &path[..length]);
                    }
                }

                true
            }
            Key::Char(b's') | Key::Char(b'S') | Key::Escape => {
                self.stop(platform);
                self.set_status(tr(Text::MusicStopped), false);
                true
            }
            Key::Char(b'r') | Key::Char(b'R') => {
                self.refresh(platform);
                true
            }
            _ => false,
        }
    }

    fn clamp_scroll(&mut self) {
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + MAX_ROWS {
            self.scroll = self.selected + 1 - MAX_ROWS;
        }
    }

    pub fn paint(&mut self, platform: &mut dyn Platform, area: Rect) {
        self.ensure_loaded(platform);

        platform.fill_rect(area.x, area.y, area.width, area.height, BACKGROUND);
        platform.draw_text(
            area.x + 16,
            area.y + 12,
            tr(Text::MusicTitle),
            HEADER_COLOR,
            BACKGROUND,
        );
        platform.draw_text(
            area.x + 16,
            area.y + 38,
            tr(Text::MusicSubtitle),
            HINT_COLOR,
            BACKGROUND,
        );

        let list_top = area.y + LIST_TOP;

        if self.count == 0 {
            if !self.playing && !self.ended {
                platform.draw_text(
                    area.x + 16,
                    list_top + 8,
                    tr(Text::MusicNoFiles),
                    ERROR_COLOR,
                    BACKGROUND,
                );
            }
        }

        for row in 0..MAX_ROWS {
            let index = self.scroll + row;

            if index >= self.count {
                break;
            }

            let rect = Rect {
                x: area.x + 16,
                y: list_top + row as i32 * ROW_HEIGHT,
                width: area.width - 32,
                height: ROW_HEIGHT - 2,
            };
            let playing = index == self.selected
                && self.playing
                && !self.ended;
            let background = if index == self.selected {
                SELECTED_COLOR
            } else {
                BACKGROUND
            };

            platform.fill_rect(rect.x, rect.y, rect.width, rect.height, background);
            platform.draw_rect(rect.x, rect.y, rect.width, rect.height, ROW_BORDER);

            let mut line = [b' '; 80];
            let mut length = 0usize;

            if playing {
                let marker: &[u8] = if self.paused { b"|| " } else { b"> " };
                length = push_text(&mut line, length, marker);
            } else {
                length = push_text(&mut line, length, b"  ");
            }

            length = push_text(
                &mut line,
                length,
                file_name(&self.files[index][..self.lengths[index]]),
            );

            platform.draw_text(
                rect.x + 10,
                rect.y + (ROW_HEIGHT - 16) / 2 - 1,
                &line[..length],
                TEXT_COLOR,
                background,
            );
        }

        let details_y = area.y + area.height - 78;
        let mut details = [0u8; 120];
        let mut length = 0usize;

        if self.playing || self.ended {
            length = push_text(&mut details, length, tr(Text::MusicFrequencyPrefix));
            length = push_decimal(&mut details, length, self.frequency);
            length = push_text(&mut details, length, b" Hz  ");
            length = push_decimal(&mut details, length, self.sample_rate);
            length = push_text(&mut details, length, b" Hz  ");
            length = push_decimal(&mut details, length, self.bitrate);
            length = push_text(&mut details, length, b" kbps  MP");
            length = push_decimal(&mut details, length, self.layer);
        }

        platform.draw_text(
            area.x + 16,
            details_y,
            &details[..length],
            HINT_COLOR,
            BACKGROUND,
        );
        platform.draw_text(
            area.x + 16,
            details_y + 22,
            tr(Text::MusicHint),
            HINT_COLOR,
            BACKGROUND,
        );

        let status_y = area.y + area.height - 24;
        let status_color = if self.status_error {
            ERROR_COLOR
        } else if self.playing {
            SUCCESS_COLOR
        } else {
            HINT_COLOR
        };
        let max_chars = ((area.width - 32) / 8).max(0) as usize;
        let length = self.status_len.min(max_chars);

        if length > 0 {
            platform.draw_text(
                area.x + 16,
                status_y,
                &self.status[..length],
                status_color,
                WINDOW_COLOR,
            );
        }
    }
}

fn is_mp3(name: &[u8]) -> bool {
    name.len() > 4
        && name[name.len() - 4] == b'.'
        && name[name.len() - 3..].eq_ignore_ascii_case(b"mp3")
}

fn file_name(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|byte| *byte == b'/') {
        Some(index) => &path[index + 1..],
        None => path,
    }
}
