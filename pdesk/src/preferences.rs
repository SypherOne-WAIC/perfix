// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Приложение preferences: настройки внешнего вида рабочего стола.
//!
//! Вкладка Look and Feel позволяет выбрать цвет фона рабочего стола:
//! готовые образцы или точная подстройка каналов R/G/B. Выбор сразу
//! применяется и сохраняется в `~/.pdesk.conf`, поэтому переживает
//! перезагрузку. На установочном носителе без домашнего каталога
//! настройка действует только до выключения.

use crate::dock::APP_COUNT;
use crate::locale::{tr, Text};
use crate::{Platform, TEXT_COLOR, TITLE_COLOR, WINDOW_COLOR, window};

/// Ширина клиентской области окна.
pub const CONTENT_WIDTH: i32 = 520;
/// Высота клиентской области окна.
pub const CONTENT_HEIGHT: i32 = 570;

const TAB_HEIGHT: i32 = 32;
const TAB_BACKGROUND: u32 = 0x001a222b;
const TAB_ACTIVE: u32 = 0x002c5a7c;
const SECTION_COLOR: u32 = 0x00a8b6c4;
const HINT_COLOR: u32 = 0x00708090;
const ERROR_COLOR: u32 = 0x00e06060;
const BUTTON_COLOR: u32 = 0x00161c22;
const BUTTON_BORDER: u32 = 0x005a6a7a;
const BUTTON_HOVER: u32 = 0x002c5a7c;
const CARD_COLOR: u32 = 0x00ffffff;
const CARD_BORDER: u32 = 0x00c8d0d8;

/// Размер белой карточки под логотип на вкладке About.
const ABOUT_CARD_WIDTH: i32 = 252;
const ABOUT_CARD_HEIGHT: i32 = 137;
const ABOUT_LOGO_TOP: i32 = 40;
const ABOUT_INFO_TOP: i32 = 190;
const ABOUT_INFO_STEP: i32 = 22;
const ABOUT_LABEL_X: i32 = 16;
const ABOUT_VALUE_X: i32 = 96;
/// Кнопка спонсоров в правом нижнем углу вкладки About.
const SPONSOR_BUTTON_MARGIN: i32 = 12;
const SPONSOR_BUTTON_WIDTH: i32 = 96;

const SPONSOR_POPUP_WIDTH: i32 = 480;
const SPONSOR_POPUP_HEIGHT: i32 = 150;
const SPONSOR_POPUP_HEADER: i32 = 26;
const SPONSOR_CLOSE_SIZE: i32 = 18;

const TIMEZONE_LABEL_TOP: i32 = 52;
const TIMEZONE_VALUE_TOP: i32 = 78;
const TIMEZONE_BUTTON_TOP: i32 = 116;
const TIMEZONE_BUTTON_WIDTH: i32 = 24;
const TIMEZONE_BUTTON_HEIGHT: i32 = 24;

const PALETTE_COLUMNS: usize = 6;
const PALETTE_ROWS: usize = 3;
const SWATCH_WIDTH: i32 = 40;
const SWATCH_HEIGHT: i32 = 28;
const SWATCH_GAP: i32 = 8;
const PALETTE_X: i32 = 16;
const PALETTE_Y: i32 = 68;

const WALLPAPER_LABEL_TOP: i32 = 262;
/// Положение кнопки Clear в клиентской области окна.
const WALLPAPER_CLEAR_X: i32 = 420;
const WALLPAPER_CLEAR_Y: i32 = 258;
const WALLPAPER_CLEAR_WIDTH: i32 = 72;

const RGB_Y: i32 = 200;
const RGB_GROUP_X: [i32; 3] = [16, 180, 344];
const RGB_STEP: u8 = 16;
const BUTTON_SIZE: i32 = 24;

const DOCK_LABEL_TOP: i32 = 416;
const DOCK_SLIDER_X: i32 = 130;
const DOCK_SLIDER_Y: i32 = 424;
const DOCK_AUTOHIDE_TOP: i32 = 446;
const DOCK_AUTOHIDE_SIZE: i32 = 16;
const DOCK_COLOR_LABEL_TOP: i32 = 478;
const DOCK_COLOR_X: i32 = 130;
const DOCK_COLOR_Y: i32 = 472;
const DOCK_COLOR_SWATCH: i32 = 26;
const DOCK_COLOR_GAP: i32 = 6;
const DOCK_COLOR_COLUMNS: usize = 8;

/// Палитра цветов дока.
const DOCK_COLORS: [u32; 12] = [
    0x001a222b,
    0x002c3d4d,
    0x003a2a20,
    0x0022382b,
    0x003d2233,
    0x002d223d,
    0x005a6a7a,
    0x00a8b6c4,
    0x00c8d0d8,
    0x00e8e0d0,
    0x003a5a8a,
    0x008a3a5a,
];
const DOCK_SLIDER_WIDTH: i32 = 220;
const DOCK_SLIDER_HEIGHT: i32 = 6;
const DOCK_KNOB_WIDTH: i32 = 10;

const BORDER_LABEL_TOP: i32 = 304;
const BORDER_PALETTE_X: i32 = 16;
const BORDER_PALETTE_Y: i32 = 328;
const BORDER_PALETTE_COLUMNS: usize = 6;
const BORDER_PALETTE_ROWS: usize = 2;
const BORDER_PREVIEW_X: i32 = 312;
const BORDER_PREVIEW_WIDTH: i32 = 192;
const BORDER_PREVIEW_HEIGHT: i32 = 64;

/// Палитра готовых цветов фона.
const PALETTE: [u32; PALETTE_COLUMNS * PALETTE_ROWS] = [
    0x001b2b38,
    0x002b3d4d,
    0x00131a22,
    0x0022382b,
    0x003d3322,
    0x002d223d,
    0x003d2226,
    0x00223d3d,
    0x004a5a6a,
    0x006a7a8a,
    0x00c8d0d8,
    0x00f0e8d8,
    0x003a5a8a,
    0x005a3a8a,
    0x008a3a5a,
    0x003a8a5a,
    0x00d07a20,
    0x0048a0d0,
];

/// Цвет рамок и заголовков окон по умолчанию.
pub const DEFAULT_BORDER_COLOR: u32 = crate::TITLE_COLOR;

/// Палитра готовых цветов рамок и заголовков окон.
const BORDER_PALETTE: [u32; BORDER_PALETTE_COLUMNS * BORDER_PALETTE_ROWS] = [
    0x002c5a7c,
    0x005a6a7a,
    0x0060b8e8,
    0x003a8a5a,
    0x00d07a20,
    0x00e81123,
    0x00c8d0d8,
    0x00ffffff,
    0x003a3a3a,
    0x008a6a3a,
    0x006a3a8a,
    0x00000000,
];

/// Цвет фона по умолчанию.
pub const DEFAULT_COLOR: u32 = 0x001b2b38;

/// Ёмкость пути к фотографии рабочего стола.
pub const WALLPAPER_CAPACITY: usize = 512;

/// Что изменилось после действия пользователя.
pub enum Outcome {
    Ignored,
    Redraw,
    /// Изменён цвет фона рабочего стола.
    BackgroundChanged,
    /// Изменён цвет рамок окон.
    BorderChanged,
    /// Изменён часовой пояс.
    TimezoneChanged,
    /// Фотография рабочего стола убрана.
    WallpaperCleared,
    /// Изменён масштаб дока.
    DockScaleChanged,
    /// Изменено автоскрытие дока.
    DockAutohideChanged,
    /// Изменён цвет дока.
    DockColorChanged,
}

/// Состояние окна preferences.
pub struct Preferences {
    tab: usize,
    dock_scale: i32,
    dock_autohide: bool,
    dock_color: u32,
    color: u32,
    border_color: u32,
    timezone: i32,
    timezone_saved: bool,
    wallpaper: [u8; WALLPAPER_CAPACITY],
    wallpaper_len: usize,
    /// Какие встроенные приложения убраны из дока.
    dock_hidden: [bool; APP_COUNT],
    /// Открыто ли маленькое окно со спонсорами.
    sponsors_open: bool,
}

impl Preferences {
    pub fn new() -> Self {
        Self {
            tab: 0,
            dock_scale: crate::dock::icon_scale(),
            dock_autohide: crate::dock::autohide(),
            dock_color: crate::dock::color(),
            color: DEFAULT_COLOR,
            border_color: DEFAULT_BORDER_COLOR,
            timezone: 0,
            timezone_saved: true,
            wallpaper: [0; WALLPAPER_CAPACITY],
            wallpaper_len: 0,
            dock_hidden: [false; APP_COUNT],
            sponsors_open: false,
        }
    }

    pub fn set_wallpaper(&mut self, path: &[u8]) {
        self.wallpaper_len = path.len().min(self.wallpaper.len());
        self.wallpaper[..self.wallpaper_len]
            .copy_from_slice(&path[..self.wallpaper_len]);
    }

    pub fn set_color(&mut self, color: u32) {
        self.color = color;
    }

    pub fn set_border_color(&mut self, color: u32) {
        self.border_color = color;
    }

    pub fn set_dock_hidden(&mut self, hidden: [bool; APP_COUNT]) {
        self.dock_hidden = hidden;
    }

    pub fn color(&self) -> u32 {
        self.color
    }

    pub fn border_color(&self) -> u32 {
        self.border_color
    }

    pub fn set_timezone(&mut self, minutes: i32, saved: bool) {
        self.timezone = minutes;
        self.timezone_saved = saved;
    }

    pub fn paint(&mut self, platform: &mut dyn Platform, area: window::Rect) {
        platform.fill_rect(area.x, area.y, area.width, area.height, WINDOW_COLOR);

        paint_tabs(platform, area, self.tab);

        match self.tab {
            0 => paint_look_and_feel(
                platform,
                area,
                self.color,
                self.border_color,
                self.dock_scale,
                self.dock_autohide,
                self.dock_color,
                &self.wallpaper[..self.wallpaper_len],
            ),
            1 => paint_about(platform, area),
            _ => paint_timezone(
                platform,
                area,
                self.timezone,
                self.timezone_saved,
            ),
        }

        if self.sponsors_open {
            paint_sponsors_popup(platform, area);
        }
    }

    pub fn handle_key(
        &mut self,
        platform: &mut dyn Platform,
        key: crate::Key,
    ) -> Outcome {
        if self.sponsors_open {
            return match key {
                crate::Key::Escape | crate::Key::Enter => {
                    self.sponsors_open = false;
                    Outcome::Redraw
                }
                _ => Outcome::Ignored,
            };
        }

        match key {
            crate::Key::Tab => {
                self.tab = (self.tab + 1) % 3;
                Outcome::Redraw
            }
            // PageUp/PageDown переключают цвет дока на вкладке оформления.
            crate::Key::PageUp if self.tab == 0 => self.cycle_dock_color(platform, -1),
            crate::Key::PageDown if self.tab == 0 => {
                self.cycle_dock_color(platform, 1)
            }
            crate::Key::ArrowLeft if self.tab == 2 => {
                self.adjust_timezone(platform, -1)
            }
            crate::Key::ArrowRight if self.tab == 2 => {
                self.adjust_timezone(platform, 1)
            }
            crate::Key::Char(b'-') | crate::Key::Char(b'_') if self.tab == 2 => {
                self.adjust_timezone(platform, -1)
            }
            crate::Key::Char(b'+') | crate::Key::Char(b'=') if self.tab == 2 => {
                self.adjust_timezone(platform, 1)
            }
            crate::Key::ArrowLeft | crate::Key::ArrowRight => {
                self.tab = (self.tab + 1) % 3;
                Outcome::Redraw
            }
            _ => Outcome::Ignored,
        }
    }

    fn cycle_dock_color(&mut self, platform: &mut dyn Platform, steps: i32) -> Outcome {
        let mut index = 0usize;

        for (position, color) in DOCK_COLORS.iter().enumerate() {
            if *color == self.dock_color {
                index = position;
                break;
            }
        }

        let count = DOCK_COLORS.len();
        let next = ((index as i32 + steps).rem_euclid(count as i32)) as usize;
        self.dock_color = DOCK_COLORS[next];
        crate::dock::set_color(self.dock_color);
        Outcome::DockColorChanged
    }

    fn adjust_timezone(&mut self, platform: &mut dyn Platform, steps: i32) -> Outcome {
        let minutes = crate::timezone::adjust(self.timezone, steps);

        if minutes == self.timezone {
            return Outcome::Redraw;
        }

        self.timezone = minutes;
        self.timezone_saved = platform.set_timezone_minutes(minutes);
        Outcome::TimezoneChanged
    }

    pub fn handle_click(
        &mut self,
        platform: &mut dyn Platform,
        area: window::Rect,
        x: i32,
        y: i32,
    ) -> Outcome {
        if self.sponsors_open {
            let popup = sponsor_popup_rect(area);
            let close = sponsor_close_rect(area);

            if close.contains(x, y) || !popup.contains(x, y) {
                self.sponsors_open = false;
            }

            return Outcome::Redraw;
        }

        let local_x = x - area.x;
        let local_y = y - area.y;

        if local_y < TAB_HEIGHT {
            if tab_rect(0).contains(local_x, local_y) {
                self.tab = 0;
                return Outcome::Redraw;
            }

            if tab_rect(1).contains(local_x, local_y) {
                self.tab = 1;
                return Outcome::Redraw;
            }

            if tab_rect(2).contains(local_x, local_y) {
                self.tab = 2;
                return Outcome::Redraw;
            }

            return Outcome::Ignored;
        }

        if self.tab == 2 {
            let minus = timezone_minus_rect(area);
            if minus.contains(x, y) {
                return self.adjust_timezone(platform, -1);
            }

            let plus = timezone_plus_rect(area);
            if plus.contains(x, y) {
                return self.adjust_timezone(platform, 1);
            }

            return Outcome::Ignored;
        }

        if self.tab == 1 && sponsor_button_rect(area).contains(x, y) {
            self.sponsors_open = true;
            return Outcome::Redraw;
        }

        if self.tab != 0 {
            return Outcome::Ignored;
        }

        // Флажок автоскрытия дока.
        let check_x = PALETTE_X;
        let check_y = DOCK_AUTOHIDE_TOP;
        if local_x >= check_x
            && local_x < check_x + DOCK_AUTOHIDE_SIZE + 200
            && local_y >= check_y
            && local_y < check_y + DOCK_AUTOHIDE_SIZE + 4
        {
            self.dock_autohide = !self.dock_autohide;
            crate::dock::set_autohide(self.dock_autohide);
            return Outcome::DockAutohideChanged;
        }

        // Палитра цвета дока.
        for index in 0..DOCK_COLORS.len() {
            let column = index % DOCK_COLOR_COLUMNS;
            let row = index / DOCK_COLOR_COLUMNS;
            let x = DOCK_COLOR_X + column as i32 * (DOCK_COLOR_SWATCH + DOCK_COLOR_GAP);
            let y = DOCK_COLOR_Y + row as i32 * (DOCK_COLOR_SWATCH + DOCK_COLOR_GAP);

            if local_x >= x && local_x < x + DOCK_COLOR_SWATCH
                && local_y >= y && local_y < y + DOCK_COLOR_SWATCH
            {
                if self.dock_color != DOCK_COLORS[index] {
                    self.dock_color = DOCK_COLORS[index];
                    crate::dock::set_color(self.dock_color);
                    return Outcome::DockColorChanged;
                }

                return Outcome::Redraw;
            }
        }

        // Ползунок размера дока.
        let slider_x = DOCK_SLIDER_X;
        let slider_y = DOCK_SLIDER_Y - 6;
        let slider_width = DOCK_SLIDER_WIDTH;
        let slider_height = DOCK_SLIDER_HEIGHT + 12;

        if local_x >= slider_x - 8
            && local_x <= slider_x + slider_width + 8
            && local_y >= slider_y
            && local_y <= slider_y + slider_height
        {
            let relative = (local_x - slider_x).clamp(0, slider_width);
            let scale = 60 + (relative * 60 / slider_width);
            let scale = ((scale + 5) / 10 * 10).clamp(60, 120);

            if scale != self.dock_scale {
                self.dock_scale = scale;
                crate::dock::set_icon_scale(scale);
                return Outcome::DockScaleChanged;
            }

            return Outcome::Redraw;
        }

        for index in 0..PALETTE.len() {
            if swatch_rect(index).contains(local_x, local_y) {
                return self.apply(platform, PALETTE[index]);
            }
        }

        for index in 0..BORDER_PALETTE.len() {
            if border_swatch_rect(index).contains(local_x, local_y) {
                return self.apply_border(platform, BORDER_PALETTE[index]);
            }
        }

        for (channel, group_x) in RGB_GROUP_X.iter().enumerate() {
            if minus_rect(*group_x).contains(local_x, local_y) {
                return self.adjust(platform, channel, -1);
            }

            if plus_rect(*group_x).contains(local_x, local_y) {
                return self.adjust(platform, channel, 1);
            }
        }

        if self.wallpaper_len > 0 && wallpaper_clear_rect(area).contains(x, y) {
            self.wallpaper_len = 0;
            save(
                platform,
                self.color,
                self.border_color,
                &[],
                &self.dock_hidden,
                self.dock_scale,
                self.dock_autohide,
                self.dock_color,
            );
            return Outcome::WallpaperCleared;
        }

        Outcome::Ignored
    }

    fn adjust(
        &mut self,
        platform: &mut dyn Platform,
        channel: usize,
        direction: i32,
    ) -> Outcome {
        let shift = (2 - channel) * 8;
        let current = ((self.color >> shift) & 0xff) as i32;
        let step = RGB_STEP as i32 * direction;
        let value = (current + step).clamp(0, 255) as u32;
        let color = (self.color & !(0xff << shift)) | (value << shift);

        self.apply(platform, color)
    }

    fn apply(&mut self, platform: &mut dyn Platform, color: u32) -> Outcome {
        if color == self.color {
            return Outcome::Redraw;
        }

        self.color = color;
        save(
            platform,
            color,
            self.border_color,
            &self.wallpaper[..self.wallpaper_len],
            &self.dock_hidden,
            self.dock_scale,
            self.dock_autohide,
            self.dock_color,
        );
        Outcome::BackgroundChanged
    }

    fn apply_border(&mut self, platform: &mut dyn Platform, color: u32) -> Outcome {
        if color == self.border_color {
            return Outcome::Redraw;
        }

        self.border_color = color;
        save(
            platform,
            self.color,
            color,
            &self.wallpaper[..self.wallpaper_len],
            &self.dock_hidden,
            self.dock_scale,
            self.dock_autohide,
            self.dock_color,
        );
        Outcome::BorderChanged
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self::new()
    }
}

fn paint_tabs(platform: &mut dyn Platform, area: window::Rect, active: usize) {
    platform.fill_rect(area.x, area.y, area.width, TAB_HEIGHT, TAB_BACKGROUND);

    for index in 0..3 {
        let rect = tab_rect(index);
        let color = if index == active {
            TAB_ACTIVE
        } else {
            TAB_BACKGROUND
        };

        platform.fill_rect(
            area.x + rect.x,
            area.y + rect.y,
            rect.width,
            rect.height,
            color,
        );

        let label = tab_label(index);

        platform.draw_text(
            area.x + rect.x + 10,
            area.y + 8,
            label,
            TEXT_COLOR,
            color,
        );
    }

    platform.fill_rect(
        area.x,
        area.y + TAB_HEIGHT - 1,
        area.width,
        1,
        BUTTON_BORDER,
    );
}

fn paint_look_and_feel(
    platform: &mut dyn Platform,
    area: window::Rect,
    color: u32,
    border_color: u32,
    dock_scale: i32,
    box_autohide: bool,
    dock_color: u32,
    wallpaper: &[u8],
) {
    platform.draw_text(
        area.x + PALETTE_X,
        area.y + 44,
        tr(Text::PrefDesktopBackground),
        SECTION_COLOR,
        WINDOW_COLOR,
    );

    for index in 0..PALETTE.len() {
        let rect = swatch_rect(index);
        let x = area.x + rect.x;
        let y = area.y + rect.y;

        platform.fill_rect(x, y, rect.width, rect.height, PALETTE[index]);

        if PALETTE[index] == color {
            platform.draw_rect(x - 2, y - 2, rect.width + 4, rect.height + 4, 0x00ffffff);
            platform.draw_rect(x - 3, y - 3, rect.width + 6, rect.height + 6, TAB_ACTIVE);
        } else {
            platform.draw_rect(x, y, rect.width, rect.height, BUTTON_BORDER);
        }
    }

    // Большой образец текущего цвета справа от палитры.
    let preview_x = area.x + 312;
    let preview_y = area.y + PALETTE_Y;
    platform.fill_rect(preview_x, preview_y, 192, 100, color);
    platform.draw_rect(preview_x, preview_y, 192, 100, BUTTON_BORDER);

    let mut hex = [b'#'; 7];
    hex_encode(color, &mut hex[1..]);
    platform.draw_text(
        area.x + 312 + (192 - 7 * 8) / 2,
        area.y + 176,
        &hex,
        SECTION_COLOR,
        WINDOW_COLOR,
    );

    for (channel, group_x) in RGB_GROUP_X.iter().enumerate() {
        let shift = (2 - channel) * 8;
        let value = ((color >> shift) & 0xff) as u8;
        let label = [b'R', b'G', b'B'][channel];

        platform.draw_text(
            area.x + group_x,
            area.y + RGB_Y + 4,
            &[label],
            TITLE_COLOR,
            WINDOW_COLOR,
        );

        paint_button(platform, area.x + minus_rect(*group_x).x, area.y + RGB_Y, b"-");
        paint_button(platform, area.x + plus_rect(*group_x).x, area.y + RGB_Y, b"+");

        let mut digits = [b'0'; 2];
        hex_encode(value as u32, &mut digits);

        platform.draw_text(
            area.x + group_x + 52,
            area.y + RGB_Y + 4,
            &digits,
            TEXT_COLOR,
            WINDOW_COLOR,
        );
    }

    platform.draw_text(
        area.x + PALETTE_X,
        area.y + WALLPAPER_LABEL_TOP,
        tr(Text::PrefWallpaper),
        SECTION_COLOR,
        WINDOW_COLOR,
    );

    if wallpaper.is_empty() {
        platform.draw_text(
            area.x + 112,
            area.y + WALLPAPER_LABEL_TOP,
            tr(Text::PrefNoWallpaper),
            HINT_COLOR,
            WINDOW_COLOR,
        );
    } else {
        platform.draw_text(
            area.x + 112,
            area.y + WALLPAPER_LABEL_TOP,
            file_name(wallpaper),
            TEXT_COLOR,
            WINDOW_COLOR,
        );
        paint_wide_button(
            platform,
            area.x + WALLPAPER_CLEAR_X,
            area.y + WALLPAPER_CLEAR_Y,
            WALLPAPER_CLEAR_WIDTH,
            tr(Text::PrefClear),
        );
    }

    platform.draw_text(
        area.x + PALETTE_X,
        area.y + BORDER_LABEL_TOP,
        tr(Text::PrefWindowBorders),
        SECTION_COLOR,
        WINDOW_COLOR,
    );

    for index in 0..BORDER_PALETTE.len() {
        let rect = border_swatch_rect(index);
        let x = area.x + rect.x;
        let y = area.y + rect.y;

        platform.fill_rect(x, y, rect.width, rect.height, BORDER_PALETTE[index]);

        if BORDER_PALETTE[index] == border_color {
            platform.draw_rect(x - 2, y - 2, rect.width + 4, rect.height + 4, 0x00ffffff);
            platform.draw_rect(x - 3, y - 3, rect.width + 6, rect.height + 6, TAB_ACTIVE);
        } else {
            platform.draw_rect(x, y, rect.width, rect.height, BUTTON_BORDER);
        }
    }

    // Образец выбранного цвета рамки справа от палитры.
    let preview_x = area.x + BORDER_PREVIEW_X;
    let preview_y = area.y + BORDER_PALETTE_Y;
    platform.fill_rect(
        preview_x,
        preview_y,
        BORDER_PREVIEW_WIDTH,
        BORDER_PREVIEW_HEIGHT,
        border_color,
    );
    platform.draw_rect(
        preview_x,
        preview_y,
        BORDER_PREVIEW_WIDTH,
        BORDER_PREVIEW_HEIGHT,
        BUTTON_BORDER,
    );

    let mut hex = [b'#'; 7];
    hex_encode(border_color, &mut hex[1..]);
    platform.draw_text(
        preview_x + (BORDER_PREVIEW_WIDTH - 7 * 8) / 2,
        preview_y + BORDER_PREVIEW_HEIGHT + 8,
        &hex,
        SECTION_COLOR,
        WINDOW_COLOR,
    );

    // Ползунок размера дока.
    platform.draw_text(
        area.x + PALETTE_X,
        area.y + DOCK_LABEL_TOP,
        tr(Text::PrefDockSize),
        SECTION_COLOR,
        WINDOW_COLOR,
    );

    let track_x = area.x + DOCK_SLIDER_X;
    let track_y = area.y + DOCK_SLIDER_Y;
    platform.fill_rect(
        track_x,
        track_y,
        DOCK_SLIDER_WIDTH,
        DOCK_SLIDER_HEIGHT,
        BUTTON_COLOR,
    );

    let fraction = ((dock_scale - 60) as i32 * DOCK_SLIDER_WIDTH / 60).clamp(0, DOCK_SLIDER_WIDTH);
    platform.fill_rect(
        track_x,
        track_y,
        fraction.max(1),
        DOCK_SLIDER_HEIGHT,
        TAB_ACTIVE,
    );

    let knob_x = track_x + fraction - DOCK_KNOB_WIDTH / 2;
    platform.fill_rect(
        knob_x,
        track_y - 4,
        DOCK_KNOB_WIDTH,
        DOCK_SLIDER_HEIGHT + 8,
        0x00ffffff,
    );
    platform.draw_rect(
        knob_x,
        track_y - 4,
        DOCK_KNOB_WIDTH,
        DOCK_SLIDER_HEIGHT + 8,
        BUTTON_BORDER,
    );

    let mut percent = [b'0'; 4];
    let mut percent_len = 0usize;
    let mut value = dock_scale.max(0);

    if value >= 100 {
        percent[0] = b'1';
        percent_len = 1;
        value -= 100;
        percent[1] = b'0' + (value / 10) as u8;
        percent[2] = b'0' + (value % 10) as u8;
        percent_len = 3;
    } else {
        percent[0] = b'0' + (value / 10) as u8;
        percent[1] = b'0' + (value % 10) as u8;
        percent_len = 2;
    }

    percent[percent_len] = b'%';
    percent_len += 1;
    platform.draw_text(
        track_x + DOCK_SLIDER_WIDTH + 12,
        track_y - 1,
        &percent[..percent_len],
        TEXT_COLOR,
        WINDOW_COLOR,
    );

    // Автоскрытие дока.
    let check_x = area.x + PALETTE_X;
    let check_y = area.y + DOCK_AUTOHIDE_TOP;
    platform.fill_rect(
        check_x,
        check_y,
        DOCK_AUTOHIDE_SIZE,
        DOCK_AUTOHIDE_SIZE,
        BUTTON_COLOR,
    );
    platform.draw_rect(
        check_x,
        check_y,
        DOCK_AUTOHIDE_SIZE,
        DOCK_AUTOHIDE_SIZE,
        BUTTON_BORDER,
    );

    if box_autohide {
        platform.fill_rect(check_x + 4, check_y + 4, 8, 8, TAB_ACTIVE);
    }

    platform.draw_text(
        check_x + DOCK_AUTOHIDE_SIZE + 8,
        check_y,
        tr(Text::PrefDockAutohide),
        TEXT_COLOR,
        WINDOW_COLOR,
    );

    // Цвет дока.
    platform.draw_text(
        area.x + PALETTE_X,
        area.y + DOCK_COLOR_LABEL_TOP,
        tr(Text::PrefDockColor),
        SECTION_COLOR,
        WINDOW_COLOR,
    );

    for index in 0..DOCK_COLORS.len() {
        let column = index % DOCK_COLOR_COLUMNS;
        let row = index / DOCK_COLOR_COLUMNS;
        let x = area.x + DOCK_COLOR_X + column as i32 * (DOCK_COLOR_SWATCH + DOCK_COLOR_GAP);
        let y = area.y + DOCK_COLOR_Y + row as i32 * (DOCK_COLOR_SWATCH + DOCK_COLOR_GAP);
        platform.fill_rect(x, y, DOCK_COLOR_SWATCH, DOCK_COLOR_SWATCH, DOCK_COLORS[index]);

        if DOCK_COLORS[index] == dock_color {
            platform.draw_rect(x - 2, y - 2, DOCK_COLOR_SWATCH + 4, DOCK_COLOR_SWATCH + 4, 0x00ffffff);
            platform.draw_rect(x - 3, y - 3, DOCK_COLOR_SWATCH + 6, DOCK_COLOR_SWATCH + 6, TAB_ACTIVE);
        } else {
            platform.draw_rect(x, y, DOCK_COLOR_SWATCH, DOCK_COLOR_SWATCH, BUTTON_BORDER);
        }
    }

    // Образец выбранного цвета дока.
    let preview_x = area.x + 430;
    let preview_y = area.y + DOCK_COLOR_Y;
    platform.fill_rect(preview_x, preview_y, 70, 30, dock_color);
    platform.draw_rect(preview_x, preview_y, 70, 30, BUTTON_BORDER);

    platform.draw_text(
        area.x + 430,
        area.y + DOCK_COLOR_Y + 34,
        b"PgUp/PgDn",
        HINT_COLOR,
        WINDOW_COLOR,
    );

    platform.draw_text(
        area.x + PALETTE_X,
        area.y + 548,
        tr(Text::PrefSavedAutomatically),
        HINT_COLOR,
        WINDOW_COLOR,
    );
}

/// Имя файла без каталогов.
fn file_name(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&byte| byte == b'/') {
        Some(index) => &path[index + 1..],
        None => path,
    }
}

fn wallpaper_clear_rect(area: window::Rect) -> window::Rect {
    window::Rect {
        x: area.x + WALLPAPER_CLEAR_X,
        y: area.y + WALLPAPER_CLEAR_Y,
        width: WALLPAPER_CLEAR_WIDTH,
        height: BUTTON_SIZE,
    }
}

fn paint_about(platform: &mut dyn Platform, area: window::Rect) {
    // Логотип такой же, как на экране входа: белая карточка по центру.
    let card_x = area.x + (area.width - ABOUT_CARD_WIDTH).max(0) / 2;
    let card_y = area.y + ABOUT_LOGO_TOP;

    platform.fill_rect(
        card_x,
        card_y,
        ABOUT_CARD_WIDTH,
        ABOUT_CARD_HEIGHT,
        CARD_COLOR,
    );
    platform.draw_rect(
        card_x,
        card_y,
        ABOUT_CARD_WIDTH,
        ABOUT_CARD_HEIGHT,
        CARD_BORDER,
    );

    crate::logo::paint(
        platform,
        card_x + (ABOUT_CARD_WIDTH - crate::logo::WIDTH) / 2,
        card_y + (ABOUT_CARD_HEIGHT - crate::logo::HEIGHT) / 2,
    );

    let mut info = [0u8; 320];
    let length = platform.system_info(&mut info);
    let max_chars = ((area.width - ABOUT_VALUE_X - 12).max(0) / 8) as usize;
    let mut y = area.y + ABOUT_INFO_TOP;
    let mut shown = false;

    for line in info[..length].split(|&byte| byte == b'\n') {
        if line.is_empty() {
            continue;
        }

        let (label, value) = match line.iter().position(|&byte| byte == b':') {
            Some(colon) => (&line[..colon], &line[(colon + 1).min(line.len())..]),
            None => (line, &[][..]),
        };
        let value = trim_start(value);
        let value = &value[..value.len().min(max_chars)];

        platform.draw_text(
            area.x + ABOUT_LABEL_X,
            y,
            label,
            SECTION_COLOR,
            WINDOW_COLOR,
        );
        platform.draw_text(
            area.x + ABOUT_VALUE_X,
            y,
            value,
            TEXT_COLOR,
            WINDOW_COLOR,
        );

        y += ABOUT_INFO_STEP;
        shown = true;
    }

    if !shown {
        platform.draw_text(
            area.x + ABOUT_LABEL_X,
            y,
            tr(Text::PrefNoSystemInfo),
            HINT_COLOR,
            WINDOW_COLOR,
        );
    }

    paint_wide_button(
        platform,
        sponsor_button_rect(area).x,
        sponsor_button_rect(area).y,
        SPONSOR_BUTTON_WIDTH,
        tr(Text::PrefSponsors),
    );
}

fn sponsor_button_rect(area: window::Rect) -> window::Rect {
    window::Rect {
        x: area.x + area.width - SPONSOR_BUTTON_WIDTH - SPONSOR_BUTTON_MARGIN,
        y: area.y + area.height - BUTTON_SIZE - SPONSOR_BUTTON_MARGIN,
        width: SPONSOR_BUTTON_WIDTH,
        height: BUTTON_SIZE,
    }
}

fn sponsor_popup_rect(area: window::Rect) -> window::Rect {
    window::Rect {
        x: area.x + (area.width - SPONSOR_POPUP_WIDTH).max(0) / 2,
        y: area.y + (area.height - SPONSOR_POPUP_HEIGHT).max(0) / 2,
        width: SPONSOR_POPUP_WIDTH.min(area.width),
        height: SPONSOR_POPUP_HEIGHT.min(area.height),
    }
}

fn sponsor_close_rect(area: window::Rect) -> window::Rect {
    let popup = sponsor_popup_rect(area);

    window::Rect {
        x: popup.x + popup.width - SPONSOR_CLOSE_SIZE - 4,
        y: popup.y + (SPONSOR_POPUP_HEADER - SPONSOR_CLOSE_SIZE) / 2,
        width: SPONSOR_CLOSE_SIZE,
        height: SPONSOR_CLOSE_SIZE,
    }
}

/// Маленькое окно со спонсорами поверх вкладки About.
fn paint_sponsors_popup(platform: &mut dyn Platform, area: window::Rect) {
    let popup = sponsor_popup_rect(area);

    // Тень, чтобы окно читалось поверх вкладки.
    platform.fill_rect(popup.x + 4, popup.y + 4, popup.width, popup.height, 0x00202020);
    platform.fill_rect(popup.x, popup.y, popup.width, popup.height, TAB_BACKGROUND);
    platform.draw_rect(popup.x, popup.y, popup.width, popup.height, BUTTON_BORDER);

    platform.fill_rect(
        popup.x + 1,
        popup.y + 1,
        popup.width - 2,
        SPONSOR_POPUP_HEADER,
        TITLE_COLOR,
    );
    platform.draw_text(
        popup.x + 8,
        popup.y + 7,
        tr(Text::PrefSponsors),
        TEXT_COLOR,
        TITLE_COLOR,
    );

    let close = sponsor_close_rect(area);
    platform.fill_rect(
        close.x,
        close.y,
        close.width,
        close.height,
        BUTTON_HOVER,
    );
    platform.draw_text(
        close.x + 5,
        close.y + 2,
        b"x",
        TEXT_COLOR,
        BUTTON_HOVER,
    );

    let first: &[u8] = b"DeepSeek V4.1 Flash";
    let second = tr(Text::PrefSponsorPartner);
    let max_chars = ((popup.width - 16).max(0) / 8) as usize;
    let second = &second[..second.len().min(max_chars)];

    platform.draw_text(
        popup.x + (popup.width - first.len() as i32 * 8) / 2,
        popup.y + 56,
        first,
        TEXT_COLOR,
        TAB_BACKGROUND,
    );
    platform.draw_text(
        popup.x + (popup.width - second.len() as i32 * 8) / 2,
        popup.y + 88,
        second,
        SECTION_COLOR,
        TAB_BACKGROUND,
    );
}

fn trim_start(mut value: &[u8]) -> &[u8] {
    while let Some((&first, rest)) = value.split_first() {
        if first != b' ' {
            break;
        }

        value = rest;
    }

    value
}

fn paint_timezone(
    platform: &mut dyn Platform,
    area: window::Rect,
    minutes: i32,
    saved: bool,
) {
    platform.draw_text(
        area.x + 16,
        area.y + TIMEZONE_LABEL_TOP,
        tr(Text::PrefTimeZone),
        SECTION_COLOR,
        WINDOW_COLOR,
    );

    let mut zone = [0u8; 16];
    let length = crate::timezone::format(minutes, &mut zone);
    platform.draw_text(
        area.x + 16,
        area.y + TIMEZONE_VALUE_TOP,
        &zone[..length],
        TITLE_COLOR,
        WINDOW_COLOR,
    );

    let minus = timezone_minus_rect(area);
    paint_button(platform, minus.x, minus.y, b"-");
    let plus = timezone_plus_rect(area);
    paint_button(platform, plus.x, plus.y, b"+");

    platform.draw_text(
        area.x + 100,
        area.y + TIMEZONE_BUTTON_TOP + 6,
        tr(Text::PrefThirtyMinutes),
        HINT_COLOR,
        WINDOW_COLOR,
    );

    platform.draw_text(
        area.x + 16,
        area.y + TIMEZONE_BUTTON_TOP + 52,
        tr(Text::PrefTimeZoneHint),
        HINT_COLOR,
        WINDOW_COLOR,
    );

    platform.draw_text(
        area.x + 16,
        area.y + TIMEZONE_BUTTON_TOP + 76,
        if saved {
            tr(Text::PrefTimeZoneSaved)
        } else {
            tr(Text::PrefTimeZoneSession)
        },
        if saved { SECTION_COLOR } else { ERROR_COLOR },
        WINDOW_COLOR,
    );

    let mut clock = [0u8; 20];
    let clock_len = platform.clock(&mut clock).min(clock.len());
    let first_line = clock[..clock_len]
        .split(|&byte| byte == b'\n')
        .next()
        .unwrap_or(&[]);

    platform.draw_text(
        area.x + 16,
        area.y + TIMEZONE_BUTTON_TOP + 108,
        tr(Text::PrefLocalTime),
        SECTION_COLOR,
        WINDOW_COLOR,
    );
    platform.draw_text(
        area.x + 16 + tr(Text::PrefLocalTime).len() as i32 * 8 + 12,
        area.y + TIMEZONE_BUTTON_TOP + 108,
        first_line,
        TEXT_COLOR,
        WINDOW_COLOR,
    );
}

fn timezone_minus_rect(area: window::Rect) -> window::Rect {
    window::Rect {
        x: area.x + 16,
        y: area.y + TIMEZONE_BUTTON_TOP,
        width: TIMEZONE_BUTTON_WIDTH,
        height: TIMEZONE_BUTTON_HEIGHT,
    }
}

fn timezone_plus_rect(area: window::Rect) -> window::Rect {
    window::Rect {
        x: area.x + 56,
        y: area.y + TIMEZONE_BUTTON_TOP,
        width: TIMEZONE_BUTTON_WIDTH,
        height: TIMEZONE_BUTTON_HEIGHT,
    }
}

fn paint_button(platform: &mut dyn Platform, x: i32, y: i32, glyph: &[u8]) {
    paint_wide_button(platform, x, y, BUTTON_SIZE, glyph);
}

fn paint_wide_button(
    platform: &mut dyn Platform,
    x: i32,
    y: i32,
    width: i32,
    label: &[u8],
) {
    platform.fill_rect(x, y, width, BUTTON_SIZE, BUTTON_COLOR);
    platform.draw_rect(x, y, width, BUTTON_SIZE, BUTTON_BORDER);
    platform.draw_text(
        x + (width - label.len() as i32 * 8) / 2,
        y + 4,
        label,
        TEXT_COLOR,
        BUTTON_COLOR,
    );
}

/// Подпись вкладки.
fn tab_label(index: usize) -> &'static [u8] {
    match index {
        0 => tr(Text::PrefLookAndFeel),
        1 => tr(Text::PrefAbout),
        _ => tr(Text::PrefDateTime),
    }
}

fn tab_rect(index: usize) -> window::Rect {
    // Ширина вкладки подстраивается под перевод, поэтому подписи не
    // наезжают друг на друга.
    let base = [140, 80, 110];
    let mut x = 8;

    for previous in 0..index {
        x += (tab_label(previous).len() as i32 * 8 + 20).max(base[previous]);
    }

    window::Rect {
        x,
        y: 0,
        width: (tab_label(index).len() as i32 * 8 + 20).max(base[index]),
        height: TAB_HEIGHT,
    }
}

fn swatch_rect(index: usize) -> window::Rect {
    let column = (index % PALETTE_COLUMNS) as i32;
    let row = (index / PALETTE_COLUMNS) as i32;

    window::Rect {
        x: PALETTE_X + column * (SWATCH_WIDTH + SWATCH_GAP),
        y: PALETTE_Y + row * (SWATCH_HEIGHT + SWATCH_GAP),
        width: SWATCH_WIDTH,
        height: SWATCH_HEIGHT,
    }
}

fn border_swatch_rect(index: usize) -> window::Rect {
    let column = (index % BORDER_PALETTE_COLUMNS) as i32;
    let row = (index / BORDER_PALETTE_COLUMNS) as i32;

    window::Rect {
        x: BORDER_PALETTE_X + column * (SWATCH_WIDTH + SWATCH_GAP),
        y: BORDER_PALETTE_Y + row * (SWATCH_HEIGHT + SWATCH_GAP),
        width: SWATCH_WIDTH,
        height: SWATCH_HEIGHT,
    }
}

fn minus_rect(group_x: i32) -> window::Rect {
    window::Rect {
        x: group_x + 20,
        y: RGB_Y,
        width: BUTTON_SIZE,
        height: BUTTON_SIZE,
    }
}

fn plus_rect(group_x: i32) -> window::Rect {
    window::Rect {
        x: group_x + 80,
        y: RGB_Y,
        width: BUTTON_SIZE,
        height: BUTTON_SIZE,
    }
}

fn hex_encode(value: u32, out: &mut [u8]) {
    let digits = b"0123456789abcdef";
    let count = out.len().min(8);

    for index in 0..count {
        let shift = (count - 1 - index) * 4;
        out[index] = digits[((value >> shift) & 0xf) as usize];
    }
}

/// Путь к файлу настроек в домашнем каталоге пользователя.
fn config_path(platform: &mut dyn Platform, out: &mut [u8]) -> Option<usize> {
    let mut home = [0u8; 96];
    let home_len = platform.home_dir(&mut home);

    if home_len == 0 {
        return None;
    }

    let suffix = b"/.pdesk.conf";
    let length = home_len + suffix.len();

    if length > out.len() {
        return None;
    }

    out[..home_len].copy_from_slice(&home[..home_len]);
    out[home_len..length].copy_from_slice(suffix);
    Some(length)
}

/// Настройки рабочего стола из `~/.pdesk.conf`.
pub struct Config {
    pub color: u32,
    pub border_color: u32,
    pub wallpaper: [u8; WALLPAPER_CAPACITY],
    pub wallpaper_len: usize,
    pub dock_hidden: [bool; APP_COUNT],
    pub dock_scale: i32,
    pub dock_autohide: bool,
    pub dock_color: u32,
}

impl Config {
    fn new() -> Self {
        Self {
            color: DEFAULT_COLOR,
            border_color: DEFAULT_BORDER_COLOR,
            wallpaper: [0; WALLPAPER_CAPACITY],
            wallpaper_len: 0,
            dock_hidden: [false; APP_COUNT],
            dock_scale: 100,
            dock_autohide: false,
            dock_color: 0x001a222b,
        }
    }
}

/// Загружает сохранённый цвет и фотографию рабочего стола.
pub fn load(platform: &mut dyn Platform) -> Config {
    let mut config = Config::new();
    let mut path = [0u8; 128];
    let Some(path_len) = config_path(platform, &mut path) else {
        return config;
    };

    let mut text = [0u8; WALLPAPER_CAPACITY + 256];
    let mut resolved = [0u8; 128];

    match platform.load_text_file(&path[..path_len], &mut text, &mut resolved) {
        Ok(info) if info.length > 0 => parse(&text[..info.length], &mut config),
        _ => {}
    }

    config
}

/// Сохраняет цвет фона и путь к фотографии.
///
/// Ошибки записи не мешают работе: настройка остаётся применённой до
/// конца сеанса.
pub fn save(
    platform: &mut dyn Platform,
    color: u32,
    border_color: u32,
    wallpaper: &[u8],
    dock_hidden: &[bool; APP_COUNT],
    dock_scale: i32,
    dock_autohide: bool,
    dock_color: u32,
) -> bool {
    let mut path = [0u8; 128];
    let Some(path_len) = config_path(platform, &mut path) else {
        return false;
    };

    let mut text = [0u8; WALLPAPER_CAPACITY + 96];
    let mut length = 0usize;

    for &byte in b"background=" {
        text[length] = byte;
        length += 1;
    }

    let mut hex = [b'0'; 6];
    hex_encode(color, &mut hex);
    text[length..length + 6].copy_from_slice(&hex);
    length += 6;
    text[length] = b'\n';
    length += 1;

    for &byte in b"border=" {
        text[length] = byte;
        length += 1;
    }

    hex_encode(border_color, &mut hex);
    text[length..length + 6].copy_from_slice(&hex);
    length += 6;
    text[length] = b'\n';
    length += 1;

    for &byte in b"dock_hidden=" {
        text[length] = byte;
        length += 1;
    }

    let mut mask = [b'0'; 8];
    hex_encode(dock_mask(dock_hidden), &mut mask);
    text[length..length + 8].copy_from_slice(&mask);
    length += 8;
    text[length] = b'\n';
    length += 1;

    for &byte in b"dock_size=" {
        text[length] = byte;
        length += 1;
    }

    let mut size_digits = [0u8; 4];
    let mut size_len = 0usize;
    let mut size = dock_scale.max(0);

    if size == 0 {
        size_digits[0] = b'0';
        size_len = 1;
    } else {
        while size > 0 && size_len < size_digits.len() {
            size_digits[size_len] = b'0' + (size % 10) as u8;
            size /= 10;
            size_len += 1;
        }
    }

    while size_len > 0 {
        size_len -= 1;
        text[length] = size_digits[size_len];
        length += 1;
    }

    text[length] = b'\n';
    length += 1;

    for &byte in b"dock_autohide=" {
        text[length] = byte;
        length += 1;
    }

    text[length] = if dock_autohide { b'1' } else { b'0' };
    length += 1;
    text[length] = b'\n';
    length += 1;

    for &byte in b"dock_color=" {
        text[length] = byte;
        length += 1;
    }

    hex_encode(dock_color, &mut hex);
    text[length..length + 6].copy_from_slice(&hex);
    length += 6;
    text[length] = b'\n';
    length += 1;

    if !wallpaper.is_empty() {
        for &byte in b"wallpaper=" {
            text[length] = byte;
            length += 1;
        }

        let count = wallpaper.len().min(text.len() - length - 1);
        text[length..length + count].copy_from_slice(&wallpaper[..count]);
        length += count;
        text[length] = b'\n';
        length += 1;
    }

    platform
        .save_text_file(&path[..path_len], &text[..length])
        .is_ok()
}

fn parse(text: &[u8], config: &mut Config) {
    let mut position = 0usize;

    while position < text.len() {
        let end = text[position..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map(|offset| position + offset)
            .unwrap_or(text.len());
        let line = &text[position..end];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        position = end + 1;

        if let Some(value) = line.strip_prefix(b"background=") {
            config.color = parse_color(value);
        } else if let Some(value) = line.strip_prefix(b"border=") {
            config.border_color = parse_color(value);
        } else if let Some(value) = line.strip_prefix(b"wallpaper=") {
            config.wallpaper_len = value.len().min(config.wallpaper.len());
            config.wallpaper[..config.wallpaper_len]
                .copy_from_slice(&value[..config.wallpaper_len]);
        } else if let Some(value) = line.strip_prefix(b"dock_hidden=") {
            config.dock_hidden = parse_dock_hidden(value);
        } else if let Some(value) = line.strip_prefix(b"dock_size=") {
            let mut number = 0i32;
            let mut digits = 0;

            for &byte in value {
                if byte.is_ascii_digit() {
                    number = number.saturating_mul(10).saturating_add((byte - b'0') as i32);
                    digits += 1;
                }
            }

            if digits > 0 {
                config.dock_scale = number.clamp(60, 120);
            }
        } else if let Some(value) = line.strip_prefix(b"dock_autohide=") {
            config.dock_autohide = value.first() == Some(&b'1');
        } else if let Some(value) = line.strip_prefix(b"dock_color=") {
            config.dock_color = parse_color(value);
        }
    }
}

/// Собирает маску убранных из дока приложений.
fn dock_mask(hidden: &[bool; APP_COUNT]) -> u32 {
    let mut mask = 0u32;

    for (index, &hidden) in hidden.iter().enumerate().take(32) {
        if hidden {
            mask |= 1 << index;
        }
    }

    mask
}

/// Разбирает маску убранных из дока приложений.
fn parse_dock_hidden(value: &[u8]) -> [bool; APP_COUNT] {
    let mut mask = 0u32;

    for &byte in value.iter().take(8) {
        let digit = match byte {
            b'0'..=b'9' => (byte - b'0') as u32,
            b'a'..=b'f' => (byte - b'a' + 10) as u32,
            b'A'..=b'F' => (byte - b'A' + 10) as u32,
            _ => return [false; APP_COUNT],
        };

        mask = (mask << 4) | digit;
    }

    let mut hidden = [false; APP_COUNT];

    for (index, slot) in hidden.iter_mut().enumerate() {
        *slot = mask & (1 << index) != 0;
    }

    hidden
}

fn parse_color(value: &[u8]) -> u32 {
    let mut color = 0u32;

    for (index, &byte) in value.iter().take(6).enumerate() {
        let digit = match byte {
            b'0'..=b'9' => (byte - b'0') as u32,
            b'a'..=b'f' => (byte - b'a' + 10) as u32,
            b'A'..=b'F' => (byte - b'A' + 10) as u32,
            _ => return DEFAULT_COLOR,
        };

        color = (color << 4) | digit;

        if index == 5 {
            return color;
        }
    }

    DEFAULT_COLOR
}
