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
/// Отступ между иконками и часами.
const CLOCK_GAP: i32 = 12;

const DOCK_COLOR: u32 = 0x001a222b;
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
        let count = items as i32;
        let icons_width = count * ICON_SIZE + (count - 1) * ICON_GAP;
        let width = 2 * DOCK_PADDING + icons_width + 2 * CLOCK_GAP + 1 + CLOCK_WIDTH;
        let x = ((screen_width - width) / 2).max(0);
        let y = (screen_height - DOCK_HEIGHT - DOCK_MARGIN).max(0);

        Self {
            x,
            y,
            width,
            height: DOCK_HEIGHT,
            items,
            apps,
            builtin,
            visible,
            menu_apps: builtin + external,
            external,
            slots,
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
        Rect {
            x: self.x + DOCK_PADDING + index as i32 * (ICON_SIZE + ICON_GAP),
            y: self.y + DOCK_PADDING,
            width: ICON_SIZE,
            height: ICON_SIZE,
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
        external_icons: &[Option<image::Surface>],
        running: &[bool],
    ) {
        platform.fill_rect(self.x, self.y, self.width, self.height, DOCK_COLOR);
        platform.draw_rect(self.x, self.y, self.width, self.height, DOCK_BORDER);

        for index in 0..self.items {
            let highlighted = matches!(hover, Some(Hover::Dock(hovered)) if hovered == index)
                || (index == 0 && menu_open);

            paint_icon(
                platform,
                self.icon(index),
                self.item_rect(index),
                highlighted,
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
        let divider_x = self.x + DOCK_PADDING
            + self.items as i32 * ICON_SIZE
            + (self.items as i32 - 1) * ICON_GAP
            + CLOCK_GAP;
        platform.fill_rect(
            divider_x,
            self.y + DOCK_PADDING,
            1,
            ICON_SIZE,
            DOCK_BORDER,
        );

        paint_clock(platform, self.clock_rect(), clock);
    }

    /// Область часов в правой части дока.
    pub fn clock_rect(&self) -> Rect {
        Rect {
            x: self.x + self.width - DOCK_PADDING - CLOCK_WIDTH,
            y: self.y + DOCK_PADDING,
            width: CLOCK_WIDTH,
            height: ICON_SIZE,
        }
    }
}

/// Рисует время и дату: две строки, разделённые `\n`.
fn paint_clock(platform: &mut dyn Platform, rect: Rect, clock: &[u8]) {
    let mut split = clock.len();

    for (index, &byte) in clock.iter().enumerate() {
        if byte == b'\n' {
            split = index;
            break;
        }
    }

    let time = &clock[..split];

    if !time.is_empty() {
        platform.draw_text(rect.x, rect.y + 6, time, TEXT_COLOR, DOCK_COLOR);
    }

    if split + 1 < clock.len() {
        platform.draw_text(
            rect.x,
            rect.y + 26,
            &clock[split + 1..],
            TEXT_COLOR,
            DOCK_COLOR,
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
        _ => Icon::Installer,
    }
}

/// Рисует иконку на плитке.
fn paint_icon(
    platform: &mut dyn Platform,
    icon: Icon,
    rect: Rect,
    highlighted: bool,
    external_icons: &[Option<image::Surface>],
) {
    let tile = if highlighted { ICON_HOVER_COLOR } else { ICON_COLOR };

    platform.fill_rect(rect.x, rect.y, rect.width, rect.height, tile);
    platform.draw_rect(rect.x, rect.y, rect.width, rect.height, DOCK_BORDER);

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
        Icon::Installer => paint_installer(platform, rect),
        Icon::External(index) => paint_external(platform, rect, external_icons.get(index)),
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

        if index >= builtin && index < apps {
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