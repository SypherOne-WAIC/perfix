// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! GUI-установщик Perfix на разделы ext4.
//!
//! Окно показывает только разделы ext4: остальные файловые системы
//! установщик не принимает. Выбор раздела — стрелками или мышью,
//! установка — Enter или кнопкой Install.

use crate::locale::{tr, Text};
use crate::window::Rect;
use crate::{push_decimal, push_text, InstallTarget, Key, Platform, TEXT_COLOR, WINDOW_COLOR};

/// Ширина клиентской области окна.
pub const CONTENT_WIDTH: i32 = 620;
/// Высота клиентской области окна.
pub const CONTENT_HEIGHT: i32 = 480;

const MAX_TARGETS: usize = 8;
const LIST_TOP: i32 = 92;
const ROW_HEIGHT: i32 = 24;
const MAX_ROWS: usize = 5;
const BUTTON_WIDTH: i32 = 200;
const BUTTON_HEIGHT: i32 = 30;
const BUTTON_BOTTOM: i32 = 60;

/// Строка выбора языка над списком разделов.
const LANGUAGE_TOP: i32 = 64;
const LANGUAGE_HEIGHT: i32 = 22;
const LANGUAGE_BUTTON_X: i32 = 160;
const LANGUAGE_BUTTON_WIDTH: i32 = 52;
const LANGUAGE_BUTTON_GAP: i32 = 8;

/// Поля учётных записей.
const FIELD_TOP: i32 = 224;
const FIELD_HEIGHT: i32 = 22;
const FIELD_GAP: i32 = 30;
const USERNAME_MAX: usize = 16;
const PASSWORD_MAX: usize = 64;
/// Поле часового пояса — после паролей.
const TIMEZONE_TOP: i32 = 316;
const TIMEZONE_HEIGHT: i32 = 22;
const TIMEZONE_BUTTON: i32 = 22;
/// Ни одно поле не выбрано: работают обычные горячие клавиши.
const FOCUS_NONE: usize = 4;

const HEADER_COLOR: u32 = 0x00ffffff;
const HINT_COLOR: u32 = 0x0090a0b0;
const SELECTED_COLOR: u32 = 0x002c5a7c;
const ROW_BORDER: u32 = 0x00304050;
const BUTTON_COLOR: u32 = 0x002c5a7c;
const BUTTON_BORDER: u32 = 0x0060e080;
const SUCCESS_COLOR: u32 = 0x0060e080;
const ERROR_COLOR: u32 = 0x00f07070;

/// Состояние окна установщика.
pub struct Installer {
    targets: [InstallTarget; MAX_TARGETS],
    count: usize,
    selected: usize,
    /// Форматировать раздел перед установкой.
    format: bool,
    loaded: bool,
    status: [u8; 200],
    status_len: usize,
    status_error: bool,
    username: [u8; USERNAME_MAX],
    username_len: usize,
    password: [u8; PASSWORD_MAX],
    password_len: usize,
    super_password: [u8; PASSWORD_MAX],
    super_password_len: usize,
    /// Часовой пояс в минутах относительно UTC.
    timezone: i32,
    /// 0 — имя, 1 — пароль, 2 — пароль суперпользователя,
    /// 3 — часовой пояс, 4 — ничего.
    focus: usize,
}

impl Installer {
    pub const fn new() -> Self {
        Self {
            targets: [InstallTarget {
                number: 0,
                sectors: 0,
                ext4: false,
                device: 0,
                needs_mbr: false,
            }; MAX_TARGETS],
            count: 0,
            selected: 0,
            format: false,
            loaded: false,
            status: [0; 200],
            status_len: 0,
            status_error: false,
            username: [0; USERNAME_MAX],
            username_len: 0,
            password: [0; PASSWORD_MAX],
            password_len: 0,
            super_password: [0; PASSWORD_MAX],
            super_password_len: 0,
            timezone: 0,
            focus: FOCUS_NONE,
        }
    }

    fn field_rect(&self, area: Rect, index: usize) -> Rect {
        Rect {
            x: area.x + 16,
            y: area.y + FIELD_TOP + index as i32 * FIELD_GAP,
            width: area.width - 32,
            height: FIELD_HEIGHT,
        }
    }

    /// Кнопка выбора языка в строке над списком разделов.
    fn language_button_rect(&self, area: Rect, index: usize) -> Rect {
        Rect {
            x: area.x + LANGUAGE_BUTTON_X
                + index as i32 * (LANGUAGE_BUTTON_WIDTH + LANGUAGE_BUTTON_GAP),
            y: area.y + LANGUAGE_TOP,
            width: LANGUAGE_BUTTON_WIDTH,
            height: LANGUAGE_HEIGHT,
        }
    }

    /// Проверяет учётные данные перед установкой.
    fn credentials_error(&self) -> Option<&'static [u8]> {
        if self.username_len == 0 {
            return Some(tr(Text::ErrEnterUserName));
        }

        for &byte in &self.username[..self.username_len] {
            if !(byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-') {
                return Some(tr(Text::ErrUserNameChars));
            }
        }

        if self.password_len == 0 {
            return Some(tr(Text::ErrEnterPassword));
        }

        if self.super_password_len == 0 {
            return Some(tr(Text::ErrEnterSuperPassword));
        }

        None
    }

    /// Добавляет символ в выбранное поле.
    fn insert_field_char(&mut self, ch: u8) {
        if ch < 0x20 {
            return;
        }

        match self.focus {
            0 => {
                let allowed = ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'-';

                if allowed && self.username_len < USERNAME_MAX {
                    self.username[self.username_len] = ch;
                    self.username_len += 1;
                }
            }
            1 => {
                if self.password_len < PASSWORD_MAX {
                    self.password[self.password_len] = ch;
                    self.password_len += 1;
                }
            }
            2 => {
                if self.super_password_len < PASSWORD_MAX {
                    self.super_password[self.super_password_len] = ch;
                    self.super_password_len += 1;
                }
            }
            _ => {}
        }
    }

    fn backspace_field(&mut self) {
        match self.focus {
            0 => {
                if self.username_len > 0 {
                    self.username_len -= 1;
                }
            }
            1 => {
                if self.password_len > 0 {
                    self.password_len -= 1;
                }
            }
            2 => {
                if self.super_password_len > 0 {
                    self.super_password_len -= 1;
                }
            }
            _ => {}
        }
    }

    fn set_status(&mut self, text: &[u8], error: bool) {
        let length = text.len().min(self.status.len());
        self.status[..length].copy_from_slice(&text[..length]);
        self.status_len = length;
        self.status_error = error;
    }

    fn set_error(&mut self, prefix: &[u8], message: &[u8]) {
        let mut buffer = [0u8; 200];
        let mut length = 0usize;
        length = push_text(&mut buffer, length, prefix);
        length = push_text(&mut buffer, length, message);
        let length = length.min(self.status.len());
        self.status[..length].copy_from_slice(&buffer[..length]);
        self.status_len = length;
        self.status_error = true;
    }

    /// Загружает список целей при первом показе окна.
    fn ensure_targets(&mut self, platform: &mut dyn Platform) {
        if !self.loaded {
            self.timezone = platform.timezone_minutes();
            self.refresh(platform);
        }
    }

    fn refresh(&mut self, platform: &mut dyn Platform) {
        let mut list = [InstallTarget {
            number: 0,
            sectors: 0,
            ext4: false,
            device: 0,
            needs_mbr: false,
        }; MAX_TARGETS];
        let count = platform.install_targets(&mut list).min(MAX_TARGETS);

        self.targets = list;
        self.count = count;
        self.selected = 0;
        self.loaded = true;

        if count == 0 {
            self.set_status(tr(Text::NoPartitions), true);
        } else {
            self.set_status(tr(Text::SelectPartition), false);
        }
    }

    fn adjust_timezone(&mut self, steps: i32) {
        self.timezone = crate::timezone::adjust(self.timezone, steps);
    }

    /// Нужно ли показать кнопку создания MBR для выбранной цели.
    fn selected_needs_mbr(&self) -> bool {
        self.count > 0
            && self.selected < self.count
            && self.targets[self.selected].needs_mbr
    }

    /// Создаёт MBR на выбранном диске и обновляет список целей.
    fn create_mbr(&mut self, platform: &mut dyn Platform) {
        if !self.selected_needs_mbr() {
            return;
        }

        let device = self.targets[self.selected].device;

        match platform.create_mbr(device) {
            Ok(()) => {
                self.refresh(platform);
                self.format = true;

                // Выбираем появившийся на этом диске раздел.
                for index in 0..self.count {
                    if self.targets[index].device == device
                        && !self.targets[index].needs_mbr
                    {
                        self.selected = index;
                        break;
                    }
                }

                self.set_status(tr(Text::MbrCreated), false);
            }
            Err(error) => self.set_error(tr(Text::InstallFailedPrefix), error.message()),
        }
    }

    fn timezone_rect(&self, area: Rect) -> Rect {
        Rect {
            x: area.x + 16,
            y: area.y + TIMEZONE_TOP,
            width: area.width - 32,
            height: TIMEZONE_HEIGHT,
        }
    }

    fn timezone_minus_rect(&self, area: Rect) -> Rect {
        Rect {
            x: area.x + area.width - 96,
            y: area.y + TIMEZONE_TOP,
            width: TIMEZONE_BUTTON,
            height: TIMEZONE_HEIGHT,
        }
    }

    fn timezone_plus_rect(&self, area: Rect) -> Rect {
        Rect {
            x: area.x + area.width - 56,
            y: area.y + TIMEZONE_TOP,
            width: TIMEZONE_BUTTON,
            height: TIMEZONE_HEIGHT,
        }
    }

    fn install(&mut self, platform: &mut dyn Platform) {
        if self.count == 0 || self.selected >= self.count {
            return;
        }

        if let Some(message) = self.credentials_error() {
            self.set_status(message, true);
            return;
        }

        let target = self.targets[self.selected];

        if target.needs_mbr {
            self.set_status(tr(Text::ErrCreateMbrFirst), true);
            return;
        }

        if !target.ext4 && !self.format {
            self.set_status(tr(Text::ErrPartitionNotExt4), true);
            return;
        }

        let number = target.number as u32;

        match platform.install_perfix(
            number,
            self.format,
            &self.username[..self.username_len],
            &self.password[..self.password_len],
            &self.super_password[..self.super_password_len],
            self.timezone,
            crate::locale::language().code(),
        ) {
            Ok(()) => {
                if self.format {
                    self.set_status(tr(Text::InstallOkFormat), false);
                } else {
                    self.set_status(tr(Text::InstallOk), false);
                }
                // После форматирования файловая система стала ext4.
                if self.format {
                    self.targets[self.selected].ext4 = true;
                }
            }
            Err(error) => self.set_error(tr(Text::InstallFailedPrefix), error.message()),
        }
    }

    /// Обрабатывает клавиши окна. Возвращает `true`, если нужна перерисовка.
    pub fn handle_key(&mut self, platform: &mut dyn Platform, key: Key) -> bool {
        self.ensure_targets(platform);

        if self.focus != FOCUS_NONE {
            if self.focus == 3 {
                match key {
                    Key::Char(b'-') | Key::Char(b'_') | Key::ArrowLeft => {
                        self.adjust_timezone(-1);
                        return true;
                    }
                    Key::Char(b'+') | Key::Char(b'=') | Key::ArrowRight => {
                        self.adjust_timezone(1);
                        return true;
                    }
                    Key::Tab => {
                        self.focus = (self.focus + 1) % (FOCUS_NONE + 1);
                        return true;
                    }
                    Key::Enter => {
                        self.focus = FOCUS_NONE;
                        self.install(platform);
                        return true;
                    }
                    Key::Escape => {
                        self.focus = FOCUS_NONE;
                        return true;
                    }
                    _ => return false,
                }
            }

            match key {
                Key::Char(ch) => {
                    self.insert_field_char(ch);
                    return true;
                }
                Key::Backspace => {
                    self.backspace_field();
                    return true;
                }
                Key::Tab => {
                    self.focus = (self.focus + 1) % (FOCUS_NONE + 1);
                    return true;
                }
                Key::Enter => {
                    self.focus = FOCUS_NONE;
                    self.install(platform);
                    return true;
                }
                Key::Escape => {
                    self.focus = FOCUS_NONE;
                    return true;
                }
                _ => return false,
            }
        }

        match key {
            Key::Tab => {
                self.focus = 0;
                true
            }
            Key::ArrowUp if self.count > 0 => {
                self.selected = if self.selected == 0 {
                    self.count - 1
                } else {
                    self.selected - 1
                };
                true
            }
            Key::ArrowDown if self.count > 0 => {
                self.selected = (self.selected + 1) % self.count;
                true
            }
            Key::Home if self.count > 0 => {
                self.selected = 0;
                true
            }
            Key::End if self.count > 0 => {
                self.selected = self.count - 1;
                true
            }
            Key::Enter => {
                self.install(platform);
                true
            }
            Key::ArrowLeft | Key::Char(b'-') | Key::Char(b'_') => {
                self.adjust_timezone(-1);
                true
            }
            Key::ArrowRight | Key::Char(b'+') | Key::Char(b'=') => {
                self.adjust_timezone(1);
                true
            }
            Key::Char(b' ') | Key::Char(b'f') | Key::Char(b'F') => {
                self.format = !self.format;
                if self.format {
                    self.set_status(tr(Text::FormatEnabled), false);
                } else {
                    self.set_status(tr(Text::FormatDisabled), false);
                }
                true
            }
            Key::Char(b'm') | Key::Char(b'M') if self.selected_needs_mbr() => {
                self.create_mbr(platform);
                true
            }
            Key::Char(b'l') | Key::Char(b'L') => {
                crate::locale::next_language();
                self.status_len = 0;
                true
            }
            Key::Char(b'r') | Key::Char(b'R') => {
                self.refresh(platform);
                true
            }
            _ => false,
        }
    }

    fn button_rect(&self, area: Rect) -> Rect {
        Rect {
            x: area.x + 16,
            y: area.y + area.height - BUTTON_BOTTOM,
            width: BUTTON_WIDTH,
            height: BUTTON_HEIGHT,
        }
    }

    /// Кнопка создания MBR — только для диска без таблицы разделов.
    fn mbr_button_rect(&self, area: Rect) -> Rect {
        let install = self.button_rect(area);

        Rect {
            x: install.x + BUTTON_WIDTH + 12,
            y: install.y,
            width: BUTTON_WIDTH,
            height: BUTTON_HEIGHT,
        }
    }

    /// Прямоугольник переключателя форматирования.
    fn checkbox_rect(&self, area: Rect) -> Rect {
        Rect {
            x: area.x + 16,
            y: area.y + area.height - 100,
            width: area.width - 32,
            height: 22,
        }
    }

    /// Обрабатывает щелчок мышью внутри клиентской области.
    pub fn handle_click(
        &mut self,
        platform: &mut dyn Platform,
        area: Rect,
        x: i32,
        y: i32,
    ) -> bool {
        self.ensure_targets(platform);

        for index in 0..3 {
            if self.field_rect(area, index).contains(x, y) {
                self.focus = index;
                return true;
            }
        }

        if self.timezone_minus_rect(area).contains(x, y) {
            self.focus = 3;
            self.adjust_timezone(-1);
            return true;
        }

        if self.timezone_plus_rect(area).contains(x, y) {
            self.focus = 3;
            self.adjust_timezone(1);
            return true;
        }

        if self.timezone_rect(area).contains(x, y) {
            self.focus = 3;
            return true;
        }

        if self.checkbox_rect(area).contains(x, y) {
            self.format = !self.format;

            if self.format {
                self.set_status(tr(Text::FormatEnabled), false);
            } else {
                self.set_status(tr(Text::FormatDisabled), false);
            }

            return true;
        }

        for index in 0..crate::locale::Language::ALL.len() {
            if self.language_button_rect(area, index).contains(x, y) {
                crate::locale::set_language(crate::locale::Language::from_index(index));
                self.status_len = 0;
                return true;
            }
        }

        if self.selected_needs_mbr() && self.mbr_button_rect(area).contains(x, y) {
            self.create_mbr(platform);
            return true;
        }

        if self.button_rect(area).contains(x, y) {
            self.install(platform);
            return true;
        }

        let list_top = area.y + LIST_TOP;

        if x >= area.x + 16
            && x < area.x + area.width - 16
            && y >= list_top
            && y < list_top + self.count as i32 * ROW_HEIGHT
        {
            let index = ((y - list_top) / ROW_HEIGHT) as usize;

            if index < self.count {
                self.selected = index;
                self.focus = FOCUS_NONE;
                return true;
            }
        }

        false
    }

    /// Рисует окно установщика.
    pub fn paint(&mut self, platform: &mut dyn Platform, area: Rect) {
        self.ensure_targets(platform);

        platform.fill_rect(area.x, area.y, area.width, area.height, WINDOW_COLOR);

        platform.draw_text(
            area.x + 16,
            area.y + 12,
            tr(Text::InstallTitle),
            HEADER_COLOR,
            WINDOW_COLOR,
        );
        // Подзаголовок не должен выходить за рамку: обрезаем по ширине
        // клиентской области на случай длинного перевода.
        let subtitle = tr(Text::InstallSubtitle);
        let subtitle_max =
            ((area.width - 32) / crate::terminal::CHAR_WIDTH).max(0) as usize;
        platform.draw_text(
            area.x + 16,
            area.y + 38,
            &subtitle[..subtitle.len().min(subtitle_max)],
            HINT_COLOR,
            WINDOW_COLOR,
        );

        // Выбор языка сразу меняет весь интерфейс и записывается в
        // /etc/locale при установке.
        platform.draw_text(
            area.x + 16,
            area.y + LANGUAGE_TOP + 3,
            tr(Text::Language),
            HINT_COLOR,
            WINDOW_COLOR,
        );

        for index in 0..crate::locale::Language::ALL.len() {
            let button = self.language_button_rect(area, index);
            let active = crate::locale::language() == crate::locale::Language::from_index(index);
            let background = if active { SELECTED_COLOR } else { WINDOW_COLOR };

            platform.fill_rect(button.x, button.y, button.width, button.height, background);
            platform.draw_rect(
                button.x,
                button.y,
                button.width,
                button.height,
                if active { BUTTON_BORDER } else { ROW_BORDER },
            );

            let code = crate::locale::Language::from_index(index).code();
            let upper = [code[0].to_ascii_uppercase(), code[1].to_ascii_uppercase()];
            platform.draw_text(
                button.x + (button.width - 2 * 8) / 2,
                button.y + (LANGUAGE_HEIGHT - 16) / 2,
                &upper,
                TEXT_COLOR,
                background,
            );
        }

        let list_top = area.y + LIST_TOP;

        if self.count == 0 {
            platform.draw_text(
                area.x + 16,
                list_top + 8,
                tr(Text::NoPartitions),
                ERROR_COLOR,
                WINDOW_COLOR,
            );
        }

        for index in 0..self.count.min(MAX_ROWS) {
            let row = Rect {
                x: area.x + 16,
                y: list_top + index as i32 * ROW_HEIGHT,
                width: area.width - 32,
                height: ROW_HEIGHT - 2,
            };

            if index == self.selected {
                platform.fill_rect(row.x, row.y, row.width, row.height, SELECTED_COLOR);
            }

            platform.draw_rect(row.x, row.y, row.width, row.height, ROW_BORDER);

            let target = self.targets[index];
            let mut line = [b' '; 64];
            let mut length = 0usize;

            if target.needs_mbr {
                length = push_text(&mut line, length, tr(Text::DiskPrefix));
                let letter = [b'a' + (target.device as u8 % 26)];
                length = push_text(&mut line, length, &letter);
                length = push_text(&mut line, length, tr(Text::NoMbrTag));
            } else {
                length = push_text(&mut line, length, tr(Text::PartitionPrefix));
                length = push_decimal(&mut line, length, target.number as u32);
                length = push_text(
                    &mut line,
                    length,
                    if target.ext4 { tr(Text::Ext4Tag) } else { tr(Text::OtherTag) },
                );
            }

            length = push_decimal(
                &mut line,
                length,
                (target.sectors / 2048) as u32,
            );
            length = push_text(&mut line, length, tr(Text::MibSuffix));

            platform.draw_text(
                row.x + 10,
                row.y + (ROW_HEIGHT - 16) / 2 - 1,
                &line[..length],
                TEXT_COLOR,
                if index == self.selected {
                    SELECTED_COLOR
                } else {
                    WINDOW_COLOR
                },
            );
        }

        let labels: [&[u8]; 3] = [
            tr(Text::UserName),
            tr(Text::UserPassword),
            tr(Text::SuperuserPassword),
        ];

        for index in 0..3 {
            let field = self.field_rect(area, index);
            let active = self.focus == index;
            let background = if active { SELECTED_COLOR } else { WINDOW_COLOR };

            platform.fill_rect(
                field.x,
                field.y,
                field.width,
                field.height,
                background,
            );
            platform.draw_rect(
                field.x,
                field.y,
                field.width,
                field.height,
                if active { BUTTON_BORDER } else { ROW_BORDER },
            );
            platform.draw_text(
                field.x + 8,
                field.y + (FIELD_HEIGHT - 16) / 2,
                labels[index],
                HINT_COLOR,
                background,
            );

            let value_x = field.x
                + 8
                + labels[index].len() as i32 * crate::terminal::CHAR_WIDTH
                + 16;

            match index {
                0 => platform.draw_text(
                    value_x,
                    field.y + (FIELD_HEIGHT - 16) / 2,
                    &self.username[..self.username_len],
                    TEXT_COLOR,
                    background,
                ),
                1 => {
                    let masked = [b'*'; PASSWORD_MAX];
                    platform.draw_text(
                        value_x,
                        field.y + (FIELD_HEIGHT - 16) / 2,
                        &masked[..self.password_len],
                        TEXT_COLOR,
                        background,
                    );
                }
                _ => {
                    let masked = [b'*'; PASSWORD_MAX];
                    platform.draw_text(
                        value_x,
                        field.y + (FIELD_HEIGHT - 16) / 2,
                        &masked[..self.super_password_len],
                        TEXT_COLOR,
                        background,
                    );
                }
            }
        }

        let timezone = self.timezone_rect(area);
        let timezone_active = self.focus == 3;
        let timezone_background = if timezone_active {
            SELECTED_COLOR
        } else {
            WINDOW_COLOR
        };

        platform.fill_rect(
            timezone.x,
            timezone.y,
            timezone.width,
            timezone.height,
            timezone_background,
        );
        platform.draw_rect(
            timezone.x,
            timezone.y,
            timezone.width,
            timezone.height,
            if timezone_active { BUTTON_BORDER } else { ROW_BORDER },
        );
        platform.draw_text(
            timezone.x + 8,
            timezone.y + (TIMEZONE_HEIGHT - 16) / 2,
            tr(Text::TimeZone),
            HINT_COLOR,
            timezone_background,
        );

        let mut zone = [0u8; 16];
        let zone_len = crate::timezone::format(self.timezone, &mut zone);
        platform.draw_text(
            timezone.x + 160,
            timezone.y + (TIMEZONE_HEIGHT - 16) / 2,
            &zone[..zone_len],
            TEXT_COLOR,
            timezone_background,
        );

        for (button, glyph) in [
            (self.timezone_minus_rect(area), b"-".as_slice()),
            (self.timezone_plus_rect(area), b"+".as_slice()),
        ] {
            platform.fill_rect(
                button.x,
                button.y + 1,
                button.width,
                button.height - 2,
                BUTTON_COLOR,
            );
            platform.draw_rect(
                button.x,
                button.y + 1,
                button.width,
                button.height - 2,
                BUTTON_BORDER,
            );
            platform.draw_text(
                button.x + (button.width - 8) / 2,
                button.y + 3,
                glyph,
                TEXT_COLOR,
                BUTTON_COLOR,
            );
        }

        platform.draw_text(
            area.x + 16,
            area.y + TIMEZONE_TOP + 32,
            tr(Text::InstallHint),
            HINT_COLOR,
            WINDOW_COLOR,
        );

        let checkbox = self.checkbox_rect(area);
        let box_size = 16;

        platform.fill_rect(
            checkbox.x,
            checkbox.y + 2,
            box_size,
            box_size,
            if self.format { SELECTED_COLOR } else { WINDOW_COLOR },
        );
        platform.draw_rect(
            checkbox.x,
            checkbox.y + 2,
            box_size,
            box_size,
            if self.format { BUTTON_BORDER } else { ROW_BORDER },
        );
        platform.draw_text(
            checkbox.x + box_size + 8,
            checkbox.y + 4,
            tr(Text::FormatCheckbox),
            if self.format { ERROR_COLOR } else { HINT_COLOR },
            WINDOW_COLOR,
        );

        let button = self.button_rect(area);
        platform.fill_rect(
            button.x,
            button.y,
            button.width,
            button.height,
            BUTTON_COLOR,
        );
        platform.draw_rect(
            button.x,
            button.y,
            button.width,
            button.height,
            BUTTON_BORDER,
        );
        platform.draw_text(
            button.x + 56,
            button.y + (BUTTON_HEIGHT - 16) / 2,
            tr(Text::InstallButton),
            TEXT_COLOR,
            BUTTON_COLOR,
        );

        // Кнопка видна только для диска без таблицы разделов. Если MBR
        // уже есть, её нет вовсе — даже неактивной.
        if self.selected_needs_mbr() {
            let mbr_button = self.mbr_button_rect(area);

            platform.fill_rect(
                mbr_button.x,
                mbr_button.y,
                mbr_button.width,
                mbr_button.height,
                BUTTON_COLOR,
            );
            platform.draw_rect(
                mbr_button.x,
                mbr_button.y,
                mbr_button.width,
                mbr_button.height,
                BUTTON_BORDER,
            );
            platform.draw_text(
                mbr_button.x + 36,
                mbr_button.y + (BUTTON_HEIGHT - 16) / 2,
                tr(Text::CreateMbrButton),
                TEXT_COLOR,
                BUTTON_COLOR,
            );
        }

        let status_y = area.y + area.height - 24;
        let status_color = if self.status_error {
            ERROR_COLOR
        } else {
            SUCCESS_COLOR
        };
        let max_chars = ((area.width - 32) / 8).max(0) as usize;
        let length = self.status_len.min(max_chars);

        platform.draw_text(
            area.x + 16,
            status_y,
            &self.status[..length],
            status_color,
            WINDOW_COLOR,
        );
    }
}
