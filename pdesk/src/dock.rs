// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Док рабочего стола в стиле macOS и меню-лончер перфоратора.
//!
//! Док прижат к нижнему краю по центру. Его ширина зависит от количества
//! иконок: крайняя левая — перфоратор (лончер), дальше идут иконки
//! GUI-приложений. Нажатие на перфоратор открывает над доком меню со всеми
//! приложениями и кнопкой выключения компьютера.

use crate::image;
use crate::locale::{tr, Text};
use crate::sdk::Registry;
use crate::{App, Platform, PROMPT_COLOR, TEXT_COLOR};

/// Максимальное количество GUI-приложений pdesk.
pub const APP_COUNT: usize = App::ALL.len();
/// Слоты встроенных иконок: приложения + иконка перфоратора.
pub const BUILTIN_ICON_SLOTS: usize = APP_COUNT + 1;

/// Сколько пунктов в меню: все видимые приложения, выключение и выход.
pub const MENU_EXTRA: usize = 3;

/// Размер иконки в доке.
pub const ICON_SIZE: i32 = 48;
/// Промежуток между иконками.
pub const ICON_GAP: i32 = 8;
/// Отступ внутри дока.
pub const DOCK_PADDING: i32 = 8;
/// Отступ дока от нижнего края экрана.
pub const DOCK_MARGIN: i32 = 12;
/// Высота дока.
pub const DOCK_HEIGHT: i32 = ICON_SIZE + 2 * DOCK_PADDING;
/// Ширина области часов в правой части дока.
pub const CLOCK_WIDTH: i32 = 80;
/// Узкая область часов: только время без даты (при мелких иконках).
pub const CLOCK_NARROW_WIDTH: i32 = 56;
/// Отступ между иконками и часами.
const CLOCK_GAP: i32 = 12;

/// Текущий масштаб иконок дока в процентах (настраивается в Preferences).
static mut ICON_SCALE: i32 = 100;
/// Автоскрытие дока: показывать только при наведении на нижний край.
static mut AUTOHIDE: bool = false;

/// Включено ли автоскрытие дока.
pub fn autohide() -> bool {
    unsafe { AUTOHIDE }
}

/// Включает/выключает автоскрытие дока.
pub fn set_autohide(value: bool) {
    unsafe {
        AUTOHIDE = value;
    }
}

/// Текущий масштаб дока (60..120 %).
pub fn icon_scale() -> i32 {
    unsafe { ICON_SCALE }
}

/// Задаёт масштаб дока; значения вне 60..120 % ограничиваются.
pub fn set_icon_scale(percent: i32) {
    unsafe {
        ICON_SCALE = percent.clamp(60, 120);
    }
}

/// Загружает масштаб дока из `/etc/dock.conf`.
pub fn load_settings(platform: &mut dyn Platform) {
    let mut text = [0u8; 64];
    let mut path = [0u8; 64];

    if let Ok(info) = platform.load_text_file(b"/etc/dock.conf", &mut text, &mut path) {
        for line in text[..info.length].split(|&byte| byte == b'\n') {
            let line = if line.ends_with(b"\r") {
                &line[..line.len() - 1]
            } else {
                line
            };
            let Some(equal) = line.iter().position(|&byte| byte == b'=') else {
                continue;
            };
            let key = &line[..equal];
            let value = &line[equal + 1..];

            if key == b"size" {
                let mut number = 0i32;
                let mut digits = 0;

                for &byte in value {
                    if byte.is_ascii_digit() {
                        number = number.saturating_mul(10).saturating_add((byte - b'0') as i32);
                        digits += 1;
                    }
                }

                if digits > 0 {
                    set_icon_scale(number);
                }
            } else if key == b"autohide" {
                set_autohide(value.first() == Some(&b'1'));
            } else if key == b"color" {
                let mut number = 0u32;
                let mut digits = 0;

                for &byte in value {
                    if let Some(digit) = (byte as char).to_digit(16) {
                        number = (number << 4) | digit;
                        digits += 1;
                    }
                }

                if digits == 6 {
                    set_color(number);
                }
            }
        }
    }
}

/// Сохраняет масштаб дока в `/etc/dock.conf`.
pub fn save_settings(platform: &mut dyn Platform) -> bool {
    let mut text = [0u8; 32];
    let mut length = 0usize;
    let value = icon_scale();

    for &byte in b"size=" {
        text[length] = byte;
        length += 1;
    }

    let mut digits = [0u8; 4];
    let mut count = 0usize;
    let mut value = value;

    while value > 0 && count < digits.len() {
        digits[count] = b'0' + (value % 10) as u8;
        value /= 10;
        count += 1;
    }

    while count > 0 {
        count -= 1;
        text[length] = digits[count];
        length += 1;
    }

    text[length] = b'\n';
    length += 1;

    for &byte in b"autohide=" {
        text[length] = byte;
        length += 1;
    }

    text[length] = if autohide() { b'1' } else { b'0' };
    length += 1;
    text[length] = b'\n';
    length += 1;

    for &byte in b"color=" {
        text[length] = byte;
        length += 1;
    }

    let value = color();
    for shift in [20u32, 16, 12, 8, 4, 0] {
        let digit = ((value >> shift) & 0xf) as u8;
        text[length] = if digit < 10 { b'0' + digit } else { b'a' + digit - 10 };
        length += 1;
    }

    text[length] = b'\n';
    length += 1;
    platform.save_text_file(b"/etc/dock.conf", &text[..length]).is_ok()
}

const DOCK_COLOR: u32 = 0x001a222b;

/// Текущий цвет фона дока (изменяется в Preferences).
static mut DOCK_COLOR_VALUE: u32 = DOCK_COLOR;

/// Текущий цвет дока.
pub fn color() -> u32 {
    unsafe { DOCK_COLOR_VALUE }
}

/// Задаёт цвет дока.
pub fn set_color(value: u32) {
    unsafe {
        DOCK_COLOR_VALUE = value & 0x00ff_ffff;
    }
}

/// Контрастный цвет текста для выбранного фона дока.
fn text_color(background: u32) -> u32 {
    let red = (background >> 16) & 0xff;
    let green = (background >> 8) & 0xff;
    let blue = background & 0xff;
    let luminance = red * 299 + green * 587 + blue * 114;

    if luminance > 128_000 {
        0x0016_1c22
    } else {
        TEXT_COLOR
    }
}
const DOCK_BORDER: u32 = 0x005a6a7a;
const ICON_COLOR: u32 = 0x00161c22;
const ICON_HOVER_COLOR: u32 = 0x002c5a7c;
const MENU_COLOR: u32 = 0x00161c22;
const TERMINAL_SCREEN: u32 = 0x000c0c0c;

/// Иконка дока.
#[derive(Clone, Copy)]
pub enum Icon {
    /// Перфоратор — лончер меню.
    Perforator,
    /// Приложение-терминал.
    Terminal,
    /// Графический браузер Perfbrowse.
    Browser,
    /// Файловый менеджер.
    Files,
    /// Просмотрщик изображений.
    Pview,
    /// Растровая рисовалка.
    Paint,
    /// Тетрис.
    Tetris,
    /// Змейка.
    Snake,
    /// Магазин приложений PfPak Store.
    Store,
    /// Текстовый редактор.
    Editor,
    /// Проигрыватель MP3 на PC Speaker.
    Music,
    /// Клиент IRC.
    Irc,
    /// Настройки внешнего вида.
    Preferences,
    /// Установщик Perfix на ext4.
    Installer,
    /// Стороннее приложение, зарегистрированное манифестом.
    External(usize),
}

/// Элемент дока или меню под указателем мыши.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hover {
    Dock(usize),
    Menu(usize),
}

/// Прямоугольная область экрана.
#[derive(Clone, Copy)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x
            && x < self.x + self.width
            && y >= self.y
            && y < self.y + self.height
    }
}

/// Док с иконками приложений.
pub struct Dock {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Количество иконок: лончер и видимые приложения.
    pub items: usize,
    /// Количество видимых приложений в доке (встроенные + сторонние).
    pub apps: usize,
    /// Сколько всего встроенных приложений (включая убранные из дока).
    pub builtin: usize,
    /// Сколько встроенных приложений сейчас видно в доке.
    pub visible: usize,
    /// Сколько пунктов меню занимают приложения (все встроенные + сторонние).
    pub menu_apps: usize,
    /// Сколько приложений зарегистрировано манифестами.
    pub external: usize,
    /// Индексы видимых встроенных приложений в порядке [`App::ALL`].
    slots: [usize; APP_COUNT],
    /// Размер иконки с учётом масштаба и сжатия под ширину экрана.
    icon_size: i32,
    /// Промежуток между иконками.
    gap: i32,
    /// Ширина часов (0 — часы скрыты, если док не помещается).
    clock_width: i32,
    /// Показывать ли часы.
    clock_visible: bool,
}

impl Dock {
    pub fn new(
        screen_width: i32,
        screen_height: i32,
        builtin: usize,
        external: usize,
        hidden: &[bool; APP_COUNT],
    ) -> Self {
        let builtin = builtin.min(APP_COUNT);
        let external = external.min(crate::sdk::MAX_APPS);

        let mut slots = [0usize; APP_COUNT];
        let mut count = 0usize;

        for index in 0..builtin {
            if !hidden[index] {
                slots[count] = index;
                count += 1;
            }
        }

        let visible = count;
        let apps = visible + external;
        let items = apps + 1;

        // Планируем размер: масштаб из Preferences, затем автоматическое
        // сжатие, чтобы док помещался в ширину экрана при любом числе
        // приложений и разрешении.
        let scale = icon_scale();
        let mut icon_size = (ICON_SIZE * scale / 100).clamp(24, 72);
        let mut gap = (ICON_GAP * scale / 100).clamp(3, 12);
        // При мелких иконках часы показывают только время (одна строка),
        // при крупных — время и дату.
        let mut clock_width = if icon_size >= 40 {
            CLOCK_WIDTH
        } else {
            CLOCK_NARROW_WIDTH
        };
        let mut clock_visible = true;
        let max_width = (screen_width - 2 * DOCK_MARGIN).max(160);

        let mut width = dock_width(items as i32, icon_size, gap, clock_width);
        let mut iterations = 0usize;

        while width > max_width && iterations < 128 {
            iterations += 1;
            if icon_size > 20 {
                icon_size -= 2;
            } else if gap > 2 {
                gap -= 1;
            } else if clock_visible {
                clock_visible = false;
            } else {
                break;
            }

            clock_width = if icon_size >= 40 {
                CLOCK_WIDTH
            } else {
                CLOCK_NARROW_WIDTH
            };
            width = if clock_visible {
                dock_width(items as i32, icon_size, gap, clock_width)
            } else {
                dock_width(items as i32, icon_size, gap, 0)
            };
        }

        let width = if clock_visible {
            dock_width(items as i32, icon_size, gap, clock_width)
        } else {
            dock_width(items as i32, icon_size, gap, 0)
        }
        .min(max_width);
        let height = icon_size + 2 * DOCK_PADDING;
        let x = ((screen_width - width) / 2).max(0);
        let y = (screen_height - height - DOCK_MARGIN).max(0);

        Self {
            x,
            y,
            width,
            height,
            items,
            apps,
            builtin,
            visible,
            menu_apps: builtin + external,
            external,
            slots,
            icon_size,
            gap,
            clock_width: if clock_visible { clock_width } else { 0 },
            clock_visible,
        }
    }

    /// Индекс встроенного приложения для видимой ячейки дока.
    pub fn builtin_at(&self, slot: usize) -> Option<usize> {
        if slot < self.visible {
            Some(self.slots[slot])
        } else {
            None
        }
    }

    /// Иконка по номеру: 0 — перфоратор, дальше приложения.
    pub fn icon(&self, index: usize) -> Icon {
        if index == 0 {
            return Icon::Perforator;
        }

        if index - 1 < self.visible {
            return builtin_icon(self.slots[index - 1]);
        }

        Icon::External(index - 1 - self.visible)
    }

    pub fn item_rect(&self, index: usize) -> Rect {
        let width = self.icon_size;
        Rect {
            x: self.x + DOCK_PADDING + index as i32 * (width + self.gap),
            y: self.y + DOCK_PADDING,
            width,
            height: width,
        }
    }

    /// Номер иконки под указателем.
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        for index in 0..self.items {
            if self.item_rect(index).contains(x, y) {
                return Some(index);
            }
        }

        None
    }

    /// Рисует док: иконки, разделитель и часы справа.
    pub fn paint(
        &self,
        platform: &mut dyn Platform,
        menu_open: bool,
        hover: Option<Hover>,
        clock: &[u8],
        builtin_icons: &[Option<image::Surface>],
        external_icons: &[Option<image::Surface>],
        running: &[bool],
    ) {
        let dock_color = color();
        platform.fill_rect(self.x, self.y, self.width, self.height, dock_color);
        platform.draw_rect(self.x, self.y, self.width, self.height, DOCK_BORDER);

        for index in 0..self.items {
            let highlighted = matches!(hover, Some(Hover::Dock(hovered)) if hovered == index)
                || (index == 0 && menu_open);

            paint_icon(
                platform,
                self.icon(index),
                self.item_rect(index),
                highlighted,
                builtin_icons,
                external_icons,
            );

            // Индикатор запущенного стороннего приложения.
            if let Icon::External(external) = self.icon(index) {
                if running.get(external).copied().unwrap_or(false) {
                    let rect = self.item_rect(index);
                    platform.fill_rect(rect.x + 18, rect.y + rect.height - 4, 12, 2, 0x0060e080);
                }
            }
        }

        // Разделитель между иконками и часами.
        if self.clock_visible {
            let divider_x = self.x + DOCK_PADDING
                + self.items as i32 * self.icon_size
                + (self.items as i32 - 1) * self.gap
                + CLOCK_GAP;
            platform.fill_rect(
                divider_x,
                self.y + DOCK_PADDING,
                1,
                self.icon_size,
                DOCK_BORDER,
            );

            paint_clock(
                platform,
                self.clock_rect(),
                clock,
                dock_color,
                text_color(dock_color),
            );
        }
    }

    /// Область часов в правой части дока.
    pub fn clock_rect(&self) -> Rect {
        Rect {
            x: self.x + self.width - DOCK_PADDING - self.clock_width,
            y: self.y + DOCK_PADDING,
            width: self.clock_width,
            height: self.icon_size,
        }
    }
}

/// Ширина дока при заданном размере иконок.
fn dock_width(items: i32, icon: i32, gap: i32, clock: i32) -> i32 {
    let icons = items * icon + (items - 1) * gap;

    if clock > 0 {
        2 * DOCK_PADDING + icons + 2 * CLOCK_GAP + 1 + clock
    } else {
        2 * DOCK_PADDING + icons
    }
}

/// Рисует время и дату: две строки, разделённые `\n`.
fn paint_clock(
    platform: &mut dyn Platform,
    rect: Rect,
    clock: &[u8],
    background: u32,
    foreground: u32,
) {
    let mut split = clock.len();

    for (index, &byte) in clock.iter().enumerate() {
        if byte == b'\n' {
            split = index;
            break;
        }
    }

    let time = &clock[..split];

    // Узкая область: только время, по центру по вертикали.
    if rect.width < CLOCK_WIDTH {
        if !time.is_empty() {
            let width = time.len() as i32 * 8;
            platform.draw_text(
                rect.x + (rect.width - width).max(0) / 2,
                rect.y + (rect.height - 16).max(0) / 2,
                time,
                foreground,
                background,
            );
        }

        return;
    }

    if !time.is_empty() {
        platform.draw_text(rect.x, rect.y + 6, time, foreground, background);
    }

    if split + 1 < clock.len() {
        platform.draw_text(
            rect.x,
            rect.y + 26,
            &clock[split + 1..],
            foreground,
            background,
        );
    }
}


/// Иконка встроенного приложения по индексу в [`App::ALL`].
fn builtin_icon(index: usize) -> Icon {
    match index {
        0 => Icon::Terminal,
        1 => Icon::Browser,
        2 => Icon::Files,
        3 => Icon::Pview,
        4 => Icon::Paint,
        5 => Icon::Tetris,
        6 => Icon::Snake,
        7 => Icon::Editor,
        8 => Icon::Music,
        9 => Icon::Irc,
        10 => Icon::Preferences,
        11 => Icon::Store,
        _ => Icon::Installer,
    }
}

/// Рисует иконку на плитке.
fn paint_icon(
    platform: &mut dyn Platform,
    icon: Icon,
    rect: Rect,
    highlighted: bool,
    builtin_icons: &[Option<image::Surface>],
    external_icons: &[Option<image::Surface>],
) {
    let tile = if highlighted { ICON_HOVER_COLOR } else { ICON_COLOR };

    platform.fill_rect(rect.x, rect.y, rect.width, rect.height, tile);
    platform.draw_rect(rect.x, rect.y, rect.width, rect.height, DOCK_BORDER);

    // Встроенные приложения используют BMP 48x48 из /usr/share/pdesk/icons,
    // как и внешние. Если иконки нет, при малом размере рисуем букву,
    // чтобы процедурный рисунок не вылезал за плитку.
    let builtin_slot = builtin_slot(icon);
    let builtin_surface = builtin_slot.and_then(|slot| builtin_icons.get(slot));

    if let Some(Some(surface)) = builtin_surface {
        image::blit_fit(
            platform,
            surface,
            rect.x + 4,
            rect.y + 4,
            rect.width - 8,
            rect.height - 8,
        );
        return;
    }

    if builtin_slot.is_some() && rect.width < 40 {
        let label = icon_label(icon);

        platform.draw_text(
            rect.x + rect.width / 2 - 4,
            rect.y + rect.height / 2 - 8,
            &[label],
            0x00a8bccc,
            tile,
        );
        return;
    }

    match icon {
        Icon::Perforator => paint_perforator(platform, rect),
        Icon::Terminal => paint_terminal(platform, rect),
        Icon::Browser => paint_browser(platform, rect),
        Icon::Files => paint_files_icon(platform, rect),
        Icon::Pview => paint_pview(platform, rect),
        Icon::Paint => paint_paint(platform, rect),
        Icon::Tetris => paint_tetris(platform, rect),
        Icon::Snake => paint_snake(platform, rect),
        Icon::Editor => paint_editor(platform, rect),
        Icon::Music => paint_music(platform, rect),
        Icon::Irc => paint_irc(platform, rect),
        Icon::Preferences => paint_preferences(platform, rect),
        Icon::Store => {
            let x = rect.x + 8;
            let y = rect.y + 10;
            platform.fill_rect(x, y + 6, rect.width - 16, rect.height - 20, 0x00d0a040);
            platform.fill_rect(x + 6, y, rect.width - 28, 6, 0x00d0a040);
            platform.fill_rect(x + 10, y + 2, 4, 4, 0x00161c22);
            platform.fill_rect(x + rect.width - 24, y + 2, 4, 4, 0x00161c22);
            platform.draw_text(x + 8, y + 14, b"P", 0x00161c22, 0x00d0a040);
        }
        Icon::Installer => paint_installer(platform, rect),
        Icon::External(index) => paint_external(platform, rect, external_icons.get(index)),
    }
}

/// Слот встроенной иконки в массиве загруженных BMP.
fn builtin_slot(icon: Icon) -> Option<usize> {
    match icon {
        Icon::Perforator => Some(APP_COUNT),
        Icon::Terminal => Some(0),
        Icon::Browser => Some(1),
        Icon::Files => Some(2),
        Icon::Pview => Some(3),
        Icon::Paint => Some(4),
        Icon::Tetris => Some(5),
        Icon::Snake => Some(6),
        Icon::Editor => Some(7),
        Icon::Music => Some(8),
        Icon::Irc => Some(9),
        Icon::Preferences => Some(10),
        Icon::Store => Some(11),
        Icon::Installer => Some(12),
        Icon::External(_) => None,
    }
}

/// Буква-заглушка для встроенной иконки без BMP.
fn icon_label(icon: Icon) -> u8 {
    match icon {
        Icon::Perforator => b'P',
        Icon::Terminal => b'T',
        Icon::Browser => b'W',
        Icon::Files => b'F',
        Icon::Pview => b'I',
        Icon::Paint => b'A',
        Icon::Tetris => b'T',
        Icon::Snake => b'S',
        Icon::Editor => b'E',
        Icon::Music => b'M',
        Icon::Irc => b'#',
        Icon::Preferences => b'G',
        Icon::Store => b'S',
        Icon::Installer => b'D',
        Icon::External(_) => b'?',
    }
}

/// Иконка стороннего приложения: BMP из манифеста или заглушка.
fn paint_external(
    platform: &mut dyn Platform,
    rect: Rect,
    surface: Option<&Option<image::Surface>>,
) {
    if let Some(Some(surface)) = surface {
        image::blit_fit(
            platform,
            surface,
            rect.x + 4,
            rect.y + 4,
            rect.width - 8,
            rect.height - 8,
        );
        return;
    }

    // Если иконки нет, рисуем рамку и вопросительный знак.
    platform.draw_rect(rect.x + 8, rect.y + 8, rect.width - 16, rect.height - 16, 0x00a8bccc);
    platform.draw_text(
        rect.x + 18,
        rect.y + 16,
        b"?",
        0x00a8bccc,
        ICON_COLOR,
    );
}

/// Иконка терминала: тёмный экран с зелёным приглашением.
fn paint_terminal(platform: &mut dyn Platform, rect: Rect) {
    let inner = Rect {
        x: rect.x + 8,
        y: rect.y + 10,
        width: rect.width - 16,
        height: rect.height - 20,
    };

    platform.fill_rect(inner.x, inner.y, inner.width, inner.height, TERMINAL_SCREEN);
    platform.draw_text(
        inner.x + 2,
        inner.y + (inner.height - 16) / 2,
        b">_",
        PROMPT_COLOR,
        TERMINAL_SCREEN,
    );
}

/// Иконка браузера: синяя веб-страница с надписью www.
fn paint_browser(platform: &mut dyn Platform, rect: Rect) {
    let inner = Rect {
        x: rect.x + 8,
        y: rect.y + 10,
        width: rect.width - 16,
        height: rect.height - 20,
    };
    let page = 0x00183860;

    platform.fill_rect(inner.x, inner.y, inner.width, inner.height, page);
    platform.draw_rect(inner.x, inner.y, inner.width, inner.height, 0x0030a0e0);
    platform.draw_text(
        inner.x + 2,
        inner.y + (inner.height - 16) / 2,
        b"www",
        0x0060c0f0,
        page,
    );
}

/// Иконка файлового менеджера: жёлтая папка.
fn paint_files_icon(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    platform.fill_rect(x + 10, y + 16, 28, 20, 0x00e0b040);
    platform.fill_rect(x + 12, y + 12, 12, 6, 0x00e0b040);
    platform.draw_rect(x + 10, y + 16, 28, 20, 0x00a07820);
    platform.fill_rect(x + 14, y + 22, 20, 2, 0x00a07820);
}

/// Иконка просмотрщика: пейзаж в синей рамке — небо, солнце и горы.
fn paint_pview(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    // Рамка картины и небо.
    platform.fill_rect(x + 9, y + 10, 30, 28, 0x00183860);
    platform.draw_rect(x + 9, y + 10, 30, 28, 0x0030a0e0);

    // Солнце.
    platform.fill_rect(x + 28, y + 14, 6, 6, 0x00f0d020);

    // Горы: широкая зелёная вершина и склон справа.
    platform.fill_rect(x + 12, y + 31, 24, 5, 0x0040d040);
    platform.fill_rect(x + 14, y + 27, 12, 5, 0x0090d020);
    platform.fill_rect(x + 18, y + 23, 5, 5, 0x00b0e060);
    platform.fill_rect(x + 26, y + 28, 8, 8, 0x0030a040);
}

/// Иконка Paint: палитра с кистью.
fn paint_paint(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    // Лист бумаги.
    platform.fill_rect(x + 11, y + 12, 26, 26, 0x00ffffff);
    platform.draw_rect(x + 11, y + 12, 26, 26, 0x00506070);

    // Цветные мазки.
    platform.fill_rect(x + 15, y + 16, 6, 6, 0x00e04040);
    platform.fill_rect(x + 22, y + 16, 6, 6, 0x0040a0e0);
    platform.fill_rect(x + 15, y + 23, 6, 6, 0x00f0c020);
    platform.fill_rect(x + 22, y + 23, 6, 6, 0x0040c060);

    // Кисть по диагонали.
    for offset in 0..10 {
        platform.fill_rect(x + 30 + offset, y + 30 - offset, 2, 2, 0x00c08040);
    }
    platform.fill_rect(x + 38, y + 19, 4, 4, 0x00f0d020);
}

/// Иконка тетриса: несколько цветных блоков.
fn paint_tetris(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    platform.fill_rect(x + 14, y + 12, 12, 12, 0x00f0d020);
    platform.fill_rect(x + 26, y + 12, 12, 12, 0x0038d8f0);
    platform.fill_rect(x + 14, y + 24, 12, 12, 0x00f05050);
    platform.fill_rect(x + 26, y + 24, 12, 12, 0x0040d040);
}

/// Иконка змейки: изогнутая цепочка пикселей.
fn paint_snake(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    platform.fill_rect(x + 12, y + 14, 8, 8, 0x0090d020);
    platform.fill_rect(x + 20, y + 14, 8, 8, 0x0090d020);
    platform.fill_rect(x + 28, y + 14, 8, 8, 0x0090d020);
    platform.fill_rect(x + 28, y + 22, 8, 8, 0x0090d020);
    platform.fill_rect(x + 20, y + 22, 8, 8, 0x0090d020);
    platform.fill_rect(x + 20, y + 30, 8, 8, 0x00f05050);
}

/// Иконка редактора: белый лист в синей рамке со строками текста.
fn paint_editor(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    platform.fill_rect(x + 12, y + 8, 24, 32, 0x00ffffff);
    platform.fill_rect(x + 12, y + 8, 24, 5, 0x003060c0);
    platform.fill_rect(x + 16, y + 18, 16, 2, 0x00404040);
    platform.fill_rect(x + 16, y + 23, 16, 2, 0x00404040);
    platform.fill_rect(x + 16, y + 28, 12, 2, 0x00404040);
    platform.fill_rect(x + 16, y + 33, 9, 2, 0x00404040);
}
/// Иконка PMusic: динамик и звуковые полосы.
fn paint_music(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    platform.fill_rect(x + 12, y + 19, 7, 10, 0x00a8bccc);
    platform.fill_rect(x + 19, y + 14, 5, 20, 0x00a8bccc);
    platform.fill_rect(x + 30, y + 20, 3, 4, 0x0038d8f0);
    platform.fill_rect(x + 34, y + 16, 3, 12, 0x0060e080);
    platform.fill_rect(x + 38, y + 22, 3, 5, 0x0038d8f0);
}

/// Иконка IRC: облачко сообщения с решёткой канала.
fn paint_irc(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    platform.fill_rect(x + 9, y + 12, 30, 20, 0x00a8bccc);
    platform.fill_rect(x + 12, y + 32, 8, 5, 0x00a8bccc);
    platform.fill_rect(x + 9, y + 36, 11, 3, 0x00a8bccc);
    platform.fill_rect(x + 13, y + 16, 22, 12, 0x00161c22);

    // Решётка "#" в центре облачка.
    platform.fill_rect(x + 19, y + 18, 2, 8, 0x0038d8f0);
    platform.fill_rect(x + 27, y + 18, 2, 8, 0x0038d8f0);
    platform.fill_rect(x + 17, y + 20, 14, 2, 0x0038d8f0);
    platform.fill_rect(x + 17, y + 24, 14, 2, 0x0060e080);
}

/// Иконка настроек: шестерёнка из восьми зубцов и светлый центр.
fn paint_preferences(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;
    let center_x = x + 24;
    let center_y = y + 24;

    platform.fill_rect(center_x - 3, center_y - 15, 6, 30, 0x00a8bccc);
    platform.fill_rect(center_x - 15, center_y - 3, 30, 6, 0x00a8bccc);
    platform.fill_rect(center_x - 11, center_y - 11, 22, 22, 0x00a8bccc);

    for offset in [-9i32, 9] {
        platform.fill_rect(center_x - 3 + offset, center_y - 13, 6, 5, 0x00a8bccc);
        platform.fill_rect(center_x - 3 + offset, center_y + 8, 6, 5, 0x00a8bccc);
        platform.fill_rect(center_x - 13, center_y - 3 + offset, 5, 6, 0x00a8bccc);
        platform.fill_rect(center_x + 8, center_y - 3 + offset, 5, 6, 0x00a8bccc);
    }

    platform.fill_rect(center_x - 7, center_y - 7, 14, 14, 0x00161c22);
    platform.fill_rect(center_x - 4, center_y - 4, 8, 8, 0x0038d8f0);
}

/// Иконка установщика: диск с направленной вниз стрелкой.
fn paint_installer(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    platform.fill_rect(x + 10, y + 14, 28, 20, 0x00b0b8c0);
    platform.fill_rect(x + 10, y + 24, 28, 4, 0x00506070);
    platform.fill_rect(x + 32, y + 17, 3, 3, 0x0060e080);

    // Стрелка вниз.
    platform.fill_rect(x + 23, y + 6, 3, 10, 0x00f0d020);
    platform.fill_rect(x + 20, y + 12, 9, 3, 0x00f0d020);
}

/// Иконка перфоратора: корпус, сверло, рукоятка и шнур.
fn paint_perforator(platform: &mut dyn Platform, rect: Rect) {
    let x = rect.x;
    let y = rect.y;

    // Корпус дрели.
    platform.fill_rect(x + 14, y + 20, 20, 10, 0x00c8c8c8);
    // Патрон и сверло.
    platform.fill_rect(x + 32, y + 18, 5, 14, 0x00808080);
    platform.fill_rect(x + 37, y + 22, 5, 6, 0x00d8d8d8);
    platform.fill_rect(x + 41, y + 24, 2, 2, 0x00ffffff);
    // Рукоятка и курок.
    platform.fill_rect(x + 10, y + 16, 8, 18, 0x0060b8e8);
    platform.fill_rect(x + 16, y + 30, 4, 6, 0x00404040);
    // Сетевой шнур.
    platform.fill_rect(x + 6, y + 32, 6, 2, 0x00303030);
}

const MENU_WIDTH: i32 = 180;
const MENU_ITEM_HEIGHT: i32 = 26;
const MENU_PADDING: i32 = 4;
const MENU_SEPARATOR: i32 = 8;

/// Сколько пунктов в меню при заданном числе приложений.
pub fn menu_items(apps: usize) -> usize {
    apps + MENU_EXTRA
}

/// Прямоугольник меню — над иконкой перфоратора.
pub fn menu_rect(dock: &Dock, screen_width: i32) -> Rect {
    let apps = dock.menu_apps as i32;
    let system = MENU_EXTRA as i32;
    let height = 2 * MENU_PADDING
        + apps * MENU_ITEM_HEIGHT
        + MENU_SEPARATOR
        + system * MENU_ITEM_HEIGHT;
    let max_x = (screen_width - MENU_WIDTH - 8).max(8);

    Rect {
        x: dock.x.clamp(8, max_x),
        y: dock.y - height - 8,
        width: MENU_WIDTH,
        height,
    }
}

/// Прямоугольник пункта меню: сначала приложения, затем системные пункты.
pub fn menu_item_rect(menu: &Rect, index: usize, apps: usize) -> Rect {
    let apps = apps as i32;
    let index = index as i32;

    let offset = if index < apps {
        index * MENU_ITEM_HEIGHT
    } else {
        apps * MENU_ITEM_HEIGHT + MENU_SEPARATOR + (index - apps) * MENU_ITEM_HEIGHT
    };

    Rect {
        x: menu.x + MENU_PADDING,
        y: menu.y + MENU_PADDING + offset,
        width: menu.width - 2 * MENU_PADDING,
        height: MENU_ITEM_HEIGHT,
    }
}

/// Номер пункта меню под указателем.
pub fn menu_hit(menu: &Rect, x: i32, y: i32, apps: usize) -> Option<usize> {
    for index in 0..menu_items(apps) {
        if menu_item_rect(menu, index, apps).contains(x, y) {
            return Some(index);
        }
    }

    None
}

/// Название пункта меню.
pub fn menu_label<'a>(index: usize, builtin: usize, registry: &'a Registry) -> &'a [u8] {
    if index < builtin {
        return App::ALL[index].title();
    }

    let external = registry.count();
    let apps = builtin + external;

    if index < apps {
        return match registry.app(index - builtin) {
            Some(app) => app.name(),
            None => b"",
        };
    }

    if index == apps {
        tr(Text::Shutdown)
    } else if index == apps + 1 {
        tr(Text::Reboot)
    } else {
        tr(Text::ExitToShell)
    }
}

/// Рисует меню лончера.
pub fn paint_menu(
    platform: &mut dyn Platform,
    menu: &Rect,
    hover: Option<Hover>,
    dock: &Dock,
    registry: &Registry,
    builtin_icons: &[Option<image::Surface>],
    external_icons: &[Option<image::Surface>],
    hidden: &[bool; APP_COUNT],
) {
    platform.fill_rect(menu.x, menu.y, menu.width, menu.height, DOCK_BORDER);
    platform.fill_rect(
        menu.x + 2,
        menu.y + 2,
        menu.width - 4,
        menu.height - 4,
        MENU_COLOR,
    );

    let builtin = dock.builtin;
    let apps = dock.menu_apps;

    for index in 0..menu_items(apps) {
        let rect = menu_item_rect(menu, index, apps);
        let highlighted = matches!(hover, Some(Hover::Menu(hovered)) if hovered == index);
        let background = if highlighted { ICON_HOVER_COLOR } else { MENU_COLOR };

        if highlighted {
            platform.fill_rect(rect.x, rect.y, rect.width, rect.height, background);
        }

        let mut text_x = rect.x + 8;

        if index < builtin {
            if let Some(Some(surface)) = builtin_icons.get(index) {
                image::blit_fit(platform, surface, rect.x + 5, rect.y + 5, 16, 16);
                text_x = rect.x + 28;
            }
        } else if index < apps {
            if let Some(Some(surface)) = external_icons.get(index - builtin) {
                image::blit_fit(platform, surface, rect.x + 5, rect.y + 5, 16, 16);
                text_x = rect.x + 28;
            }
        }

        platform.draw_text(
            text_x,
            rect.y + (rect.height - 16) / 2,
            menu_label(index, builtin, registry),
            TEXT_COLOR,
            background,
        );

        // Точка у приложения, убранного из дока: его можно вернуть
        // правой кнопкой.
        if index < builtin && hidden.get(index).copied().unwrap_or(false) {
            platform.fill_rect(
                rect.x + rect.width - 12,
                rect.y + rect.height / 2 - 2,
                4,
                4,
                0x0060e080,
            );
        }
    }

    // Разделитель между приложениями и системными пунктами.
    let separator_y =
        menu.y + MENU_PADDING + apps as i32 * MENU_ITEM_HEIGHT + MENU_SEPARATOR / 2;
    platform.fill_rect(menu.x + 6, separator_y, menu.width - 12, 1, DOCK_BORDER);
}

const CONTEXT_WIDTH: i32 = 168;
const CONTEXT_ITEM_HEIGHT: i32 = 26;
const CONTEXT_PADDING: i32 = 4;

/// Прямоугольник контекстного меню рядом с элементом.
///
/// `to_right` используется для пунктов меню перфоратора: подсказка
/// появляется сбоку, а для иконок дока — над иконкой.
pub fn context_rect(
    anchor: Rect,
    screen_width: i32,
    screen_height: i32,
    to_right: bool,
) -> Rect {
    let height = 2 * CONTEXT_PADDING + CONTEXT_ITEM_HEIGHT;
    let (mut x, mut y) = if to_right {
        (
            anchor.x + anchor.width + 4,
            anchor.y + anchor.height / 2 - height / 2,
        )
    } else {
        (
            anchor.x + anchor.width / 2 - CONTEXT_WIDTH / 2,
            anchor.y - height - 6,
        )
    };

    if to_right && x + CONTEXT_WIDTH > screen_width - 8 {
        x = anchor.x - CONTEXT_WIDTH - 4;
    }

    x = x.clamp(8, (screen_width - CONTEXT_WIDTH - 8).max(8));
    y = y.clamp(8, (screen_height - height - 8).max(8));

    Rect {
        x,
        y,
        width: CONTEXT_WIDTH,
        height,
    }
}

/// Единственный пункт контекстного меню.
pub fn context_item_rect(menu: &Rect) -> Rect {
    Rect {
        x: menu.x + CONTEXT_PADDING,
        y: menu.y + CONTEXT_PADDING,
        width: menu.width - 2 * CONTEXT_PADDING,
        height: CONTEXT_ITEM_HEIGHT,
    }
}

/// Рисует контекстное меню с одной командой.
pub fn paint_context(
    platform: &mut dyn Platform,
    menu: &Rect,
    label: &[u8],
    hovered: bool,
) {
    platform.fill_rect(menu.x, menu.y, menu.width, menu.height, DOCK_BORDER);
    platform.fill_rect(
        menu.x + 2,
        menu.y + 2,
        menu.width - 4,
        menu.height - 4,
        MENU_COLOR,
    );

    let item = context_item_rect(menu);
    let background = if hovered { ICON_HOVER_COLOR } else { MENU_COLOR };

    if hovered {
        platform.fill_rect(item.x, item.y, item.width, item.height, background);
    }

    platform.draw_text(
        item.x + 8,
        item.y + (item.height - 16) / 2,
        label,
        TEXT_COLOR,
        background,
    );
}