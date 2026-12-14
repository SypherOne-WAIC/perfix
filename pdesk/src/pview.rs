// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! pview — просмотрщик изображений PNG и BMP.
//!
//! Без аргумента окно показывает список картинок в домашнем каталоге.
//! Кнопка Wallpaper (или клавиша W) ставит текущую картинку фоном
//! рабочего стола.

use crate::image::{self, Scale, Surface};
use crate::locale::{backend_message, tr, Text};
use crate::window::Rect;
use crate::{push_decimal, push_text, Key, Platform, TEXT_COLOR};

/// Ширина клиентской области окна.
pub const CONTENT_WIDTH: i32 = 700;
/// Высота клиентской области окна.
pub const CONTENT_HEIGHT: i32 = 520;

const PATH_CAPACITY: usize = 512;
const MAX_FILES: usize = 24;
const TOOLBAR_HEIGHT: i32 = 34;
const STATUS_HEIGHT: i32 = 22;
const ROW_HEIGHT: i32 = 20;
const MAX_STATUS: usize = 160;

const BACKGROUND: u32 = 0x000c0c0c;
const TOOLBAR_COLOR: u32 = 0x001a222b;
const TOOLBAR_BORDER: u32 = 0x005a6a7a;
const BUTTON_COLOR: u32 = 0x002c5a7c;
const BUTTON_DISABLED: u32 = 0x00202830;
const BUTTON_BORDER: u32 = 0x0060e080;
const MUTED_COLOR: u32 = 0x008098a8;
const SELECTED_COLOR: u32 = 0x002c5a7c;
const ROW_COLOR: u32 = 0x00101820;
const STATUS_COLOR: u32 = 0x001a2430;
const ERROR_COLOR: u32 = 0x00e06060;
const IMAGE_BACKGROUND: u32 = 0x00000000;

/// Результат действия пользователя.
pub enum Outcome {
    Ignored,
    Redraw,
    /// Поставить текущее изображение фоном рабочего стола.
    Wallpaper,
}

pub struct Pview {
    files: [[u8; PATH_CAPACITY]; MAX_FILES],
    lengths: [usize; MAX_FILES],
    count: usize,
    selected: usize,
    scroll: usize,
    show_list: bool,
    image: Option<Surface>,
    image_path: [u8; PATH_CAPACITY],
    image_path_len: usize,
    status: [u8; MAX_STATUS],
    status_len: usize,
    status_error: bool,
}

impl Pview {
    pub fn new() -> Self {
        Self {
            files: [[0; PATH_CAPACITY]; MAX_FILES],
            lengths: [0; MAX_FILES],
            count: 0,
            selected: 0,
            scroll: 0,
            show_list: true,
            image: None,
            image_path: [0; PATH_CAPACITY],
            image_path_len: 0,
            status: [0; MAX_STATUS],
            status_len: 0,
            status_error: false,
        }
    }

    /// Открывает файл или список картинок домашнего каталога.
    pub fn open(&mut self, platform: &mut dyn Platform, path: &[u8]) {
        if path.is_empty() {
            self.refresh(platform);
        } else {
            self.load(platform, path);
        }
    }

    /// Путь к показанному изображению.
    pub fn current_path(&self, out: &mut [u8]) -> usize {
        let length = self.image_path_len.min(out.len());
        out[..length].copy_from_slice(&self.image_path[..length]);
        length
    }

    pub fn set_status(&mut self, text: &[u8]) {
        self.status_len = text.len().min(MAX_STATUS);
        self.status[..self.status_len].copy_from_slice(&text[..self.status_len]);
        self.status_error = false;
    }

    pub fn set_error(&mut self, text: &[u8]) {
        self.status_len = text.len().min(MAX_STATUS);
        self.status[..self.status_len].copy_from_slice(&text[..self.status_len]);
        self.status_error = true;
    }

    fn refresh(&mut self, platform: &mut dyn Platform) {
        self.show_list = true;
        self.count = 0;
        self.selected = 0;
        self.scroll = 0;

        let mut home = [0u8; PATH_CAPACITY];
        let home_len = platform.home_dir(&mut home).min(home.len());

        if home_len == 0 {
            self.set_error(tr(Text::PvNoHome));
            return;
        }

        let home = &home[..home_len];
        let mut entries = [crate::DirEntry::EMPTY; 128];

        match platform.list_directory(home, &mut entries) {
            Ok(count) => {
                for entry in &entries[..count.min(entries.len())] {
                    if entry.is_dir || !is_image(entry.name()) || self.count >= MAX_FILES {
                        continue;
                    }

                    let mut path = [0u8; PATH_CAPACITY];
                    let mut length = home_len;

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
                    self.set_status(tr(Text::PvNoImagesStatus));
                } else {
                    let mut text = [0u8; MAX_STATUS];
                    let mut length = push_text(&mut text, 0, tr(Text::PvImagesPrefix));
                    length = push_decimal(&mut text, length, self.count as u32);
                    self.set_status(&text[..length]);
                }
            }
            Err(message) => self.set_error(backend_message(message)),
        }
    }

    fn load(&mut self, platform: &mut dyn Platform, path: &[u8]) {
        let (source_width, source_height) = match image::dimensions(platform, path) {
            Ok(size) => size,
            Err(message) => {
                self.show_list = true;
                self.set_error(message);
                return;
            }
        };

        let (screen_width, screen_height) = platform.screen_size();
        let max_width = screen_width.max(1) as u32;
        let max_height = screen_height.max(1) as u32;
        let (width, height) = fit_dimensions(
            source_width,
            source_height,
            max_width,
            max_height,
        );

        let mut surface = match self.image.take() {
            Some(surface) => surface,
            None => {
                // Сначала пробуем буфер на весь экран: его хватит для любой
                // следующей картинки, и арена не будет течь при переключении.
                match Surface::allocate(platform, max_width, max_height)
                    .or_else(|| Surface::allocate(platform, width, height))
                {
                    Some(mut surface) => {
                        surface.resize(width, height);
                        surface
                    }
                    None => {
                        self.show_list = true;
                        self.set_error(tr(Text::PvNoMemory));
                        return;
                    }
                }
            }
        };

        if !surface.resize(width, height) {
            match Surface::allocate(platform, max_width, max_height)
                .or_else(|| Surface::allocate(platform, width, height))
            {
                Some(mut replacement) => {
                    replacement.resize(width, height);
                    surface = replacement;
                }
                None => {
                    self.image = Some(surface);
                    self.show_list = true;
                    self.set_error(tr(Text::PvNoMemory));
                    return;
                }
            }
        }

        let result = image::decode(platform, path, &mut surface, Scale::Fit);
        self.image = Some(surface);

        match result {
            Ok(()) => {
                self.show_list = false;
                self.image_path_len = path.len().min(self.image_path.len());
                self.image_path[..self.image_path_len]
                    .copy_from_slice(&path[..self.image_path_len]);

                let mut text = [0u8; MAX_STATUS];
                let mut length = push_decimal(&mut text, 0, source_width);
                length = push_text(&mut text, length, b"x");
                length = push_decimal(&mut text, length, source_height);

                if width != source_width || height != source_height {
                    length = push_text(&mut text, length, tr(Text::PvShownAs));
                    length = push_decimal(&mut text, length, width);
                    length = push_text(&mut text, length, b"x");
                    length = push_decimal(&mut text, length, height);
                }

                length = push_text(&mut text, length, tr(Text::PvWallpaperHint));
                self.set_status(&text[..length]);
            }
            Err(message) => {
                self.show_list = true;
                self.set_error(message);
            }
        }
    }

    pub fn paint(&mut self, platform: &mut dyn Platform, area: Rect) {
        platform.fill_rect(area.x, area.y, area.width, area.height, BACKGROUND);

        let toolbar = Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: TOOLBAR_HEIGHT,
        };
        platform.fill_rect(
            toolbar.x,
            toolbar.y,
            toolbar.width,
            toolbar.height,
            TOOLBAR_COLOR,
        );
        platform.fill_rect(
            toolbar.x,
            toolbar.y + toolbar.height - 1,
            toolbar.width,
            1,
            TOOLBAR_BORDER,
        );

        paint_button(platform, area, list_button(area), tr(Text::PvImages), true);
        paint_button(
            platform,
            area,
            wallpaper_button(area),
            tr(Text::PvWallpaper),
            self.image.is_some(),
        );

        let title = if self.show_list || self.image_path_len == 0 {
            tr(Text::PvChooseImage)
        } else {
            file_name(&self.image_path[..self.image_path_len])
        };
        let wallpaper = wallpaper_button(area);
        platform.draw_text(
            wallpaper.x + wallpaper.width + 12,
            area.y + 9,
            title,
            TEXT_COLOR,
            TOOLBAR_COLOR,
        );

        let content = content_rect(area);

        if self.show_list {
            self.paint_list(platform, content);
        } else if let Some(image) = &self.image {
            platform.fill_rect(
                content.x,
                content.y,
                content.width,
                content.height,
                IMAGE_BACKGROUND,
            );
            image::blit_fit(
                platform,
                image,
                content.x,
                content.y,
                content.width,
                content.height,
            );
        }

        let status = Rect {
            x: area.x,
            y: area.y + area.height - STATUS_HEIGHT,
            width: area.width,
            height: STATUS_HEIGHT,
        };
        platform.fill_rect(
            status.x,
            status.y,
            status.width,
            status.height,
            STATUS_COLOR,
        );
        platform.draw_text(
            status.x + 8,
            status.y + 3,
            &self.status[..self.status_len],
            if self.status_error {
                ERROR_COLOR
            } else {
                MUTED_COLOR
            },
            STATUS_COLOR,
        );
    }

    fn paint_list(&self, platform: &mut dyn Platform, content: Rect) {
        if self.count == 0 {
            platform.draw_text(
                content.x + 12,
                content.y + 12,
                tr(Text::PvNoImages),
                MUTED_COLOR,
                BACKGROUND,
            );
            return;
        }

        for row in 0..visible_rows(content) {
            let index = self.scroll + row;

            if index >= self.count {
                break;
            }

            let y = content.y + row as i32 * ROW_HEIGHT;
            let selected = index == self.selected;
            platform.fill_rect(
                content.x,
                y,
                content.width,
                ROW_HEIGHT,
                if selected { SELECTED_COLOR } else { ROW_COLOR },
            );

            let name = file_name(&self.files[index][..self.lengths[index]]);
            platform.draw_text(
                content.x + 12,
                y + 2,
                name,
                TEXT_COLOR,
                if selected { SELECTED_COLOR } else { ROW_COLOR },
            );
        }
    }

    pub fn handle_key(&mut self, platform: &mut dyn Platform, key: Key) -> Outcome {
        if self.show_list {
            match key {
                Key::ArrowUp => {
                    if self.selected > 0 {
                        self.selected -= 1;
                        self.ensure_visible();
                        return Outcome::Redraw;
                    }
                }
                Key::ArrowDown => {
                    if self.selected + 1 < self.count {
                        self.selected += 1;
                        self.ensure_visible();
                        return Outcome::Redraw;
                    }
                }
                Key::Home => {
                    self.selected = 0;
                    self.scroll = 0;
                    return Outcome::Redraw;
                }
                Key::End => {
                    self.selected = self.count.saturating_sub(1);
                    self.ensure_visible();
                    return Outcome::Redraw;
                }
                Key::Enter => {
                    if self.count > 0 {
                        let mut path = [0u8; PATH_CAPACITY];
                        let length = self.lengths[self.selected];
                        path[..length].copy_from_slice(&self.files[self.selected][..length]);
                        self.load(platform, &path[..length]);
                        return Outcome::Redraw;
                    }
                }
                _ => {}
            }

            return Outcome::Ignored;
        }

        match key {
            Key::Char(b'w') | Key::Char(b'W') => Outcome::Wallpaper,
            Key::Escape | Key::Backspace => {
                self.show_list = true;
                Outcome::Redraw
            }
            _ => Outcome::Ignored,
        }
    }

    pub fn handle_click(
        &mut self,
        platform: &mut dyn Platform,
        area: Rect,
        x: i32,
        y: i32,
    ) -> Outcome {
        if list_button(area).contains(x, y) {
            self.refresh(platform);
            return Outcome::Redraw;
        }

        if self.image.is_some() && wallpaper_button(area).contains(x, y) {
            return Outcome::Wallpaper;
        }

        let content = content_rect(area);

        if self.show_list && content.contains(x, y) {
            let row = ((y - content.y) / ROW_HEIGHT) as usize;
            let index = self.scroll + row;

            if index < self.count {
                self.selected = index;

                let mut path = [0u8; PATH_CAPACITY];
                let length = self.lengths[index];
                path[..length].copy_from_slice(&self.files[index][..length]);
                self.load(platform, &path[..length]);
                return Outcome::Redraw;
            }
        }

        Outcome::Ignored
    }

    fn ensure_visible(&mut self) {
        // Список занимает всю клиентскую область фиксированной высоты.
        let rows =
            ((CONTENT_HEIGHT - TOOLBAR_HEIGHT - STATUS_HEIGHT) / ROW_HEIGHT) as usize;

        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + rows {
            self.scroll = self.selected + 1 - rows;
        }
    }
}

impl Default for Pview {
    fn default() -> Self {
        Self::new()
    }
}

fn fit_dimensions(
    source_width: u32,
    source_height: u32,
    max_width: u32,
    max_height: u32,
) -> (u32, u32) {
    if source_width <= max_width && source_height <= max_height {
        return (source_width.max(1), source_height.max(1));
    }

    let width_scale = max_width as u64 * source_height as u64;
    let height_scale = max_height as u64 * source_width as u64;

    if width_scale <= height_scale {
        let height = (source_height as u64 * max_width as u64 / source_width as u64)
            .max(1) as u32;
        (max_width.max(1), height)
    } else {
        let width = (source_width as u64 * max_height as u64 / source_height as u64)
            .max(1) as u32;
        (width, max_height.max(1))
    }
}

fn file_name(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&byte| byte == b'/') {
        Some(index) => &path[index + 1..],
        None => path,
    }
}

fn has_extension(name: &[u8], extension: &[u8]) -> bool {
    if name.len() < extension.len() + 1 {
        return false;
    }

    let start = name.len() - extension.len();

    name[start - 1] == b'.'
        && name[start..].eq_ignore_ascii_case(extension)
}

fn is_image(name: &[u8]) -> bool {
    has_extension(name, b"png") || has_extension(name, b"bmp")
}

const LIST_BUTTON_X: i32 = 8;
const LIST_BUTTON_WIDTH: i32 = 64;
const WALLPAPER_BUTTON_X: i32 = 80;
const WALLPAPER_BUTTON_WIDTH: i32 = 96;
const BUTTON_TOP: i32 = 5;
const BUTTON_HEIGHT: i32 = 24;
/// Промежуток между кнопками панели.
const BUTTON_GAP: i32 = 8;

/// Ширина кнопки: не меньше исходной, но достаточно для перевода.
fn button_label_width(label: &[u8], base: i32) -> i32 {
    (label.len() as i32 * 8 + 16).max(base)
}

fn list_button(area: Rect) -> Rect {
    Rect {
        x: area.x + LIST_BUTTON_X,
        y: area.y + BUTTON_TOP,
        width: button_label_width(tr(Text::PvImages), LIST_BUTTON_WIDTH),
        height: BUTTON_HEIGHT,
    }
}

fn wallpaper_button(area: Rect) -> Rect {
    let list = list_button(area);

    Rect {
        x: area.x + WALLPAPER_BUTTON_X.max(list.width + LIST_BUTTON_X + BUTTON_GAP),
        y: area.y + BUTTON_TOP,
        width: button_label_width(tr(Text::PvWallpaper), WALLPAPER_BUTTON_WIDTH),
        height: BUTTON_HEIGHT,
    }
}

fn content_rect(area: Rect) -> Rect {
    Rect {
        x: area.x,
        y: area.y + TOOLBAR_HEIGHT,
        width: area.width,
        height: (area.height - TOOLBAR_HEIGHT - STATUS_HEIGHT).max(1),
    }
}

fn visible_rows(content: Rect) -> usize {
    (content.height / ROW_HEIGHT).max(0) as usize
}

fn paint_button(
    platform: &mut dyn Platform,
    area: Rect,
    rect: Rect,
    label: &[u8],
    enabled: bool,
) {
    let _ = area;
    platform.fill_rect(
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        if enabled {
            BUTTON_COLOR
        } else {
            BUTTON_DISABLED
        },
    );
    platform.draw_rect(
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        if enabled { BUTTON_BORDER } else { TOOLBAR_BORDER },
    );
    platform.draw_text(
        rect.x + (rect.width - label.len() as i32 * 8) / 2,
        rect.y + 4,
        label,
        if enabled { TEXT_COLOR } else { MUTED_COLOR },
        if enabled {
            BUTTON_COLOR
        } else {
            BUTTON_DISABLED
        },
    );
}
