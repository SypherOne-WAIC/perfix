// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Perfbrowse — графический браузер pdesk.
//!
//! Ядро загружает ресурсы через [`Platform::fetch_resource`], а окно само
//! разбирает HTML, раскладывает текст с переносом по словам, показывает
//! картинки PNG/BMP и делает ссылки выбираемыми. Поддерживаются формы,
//! скачивание файлов, таблицы в виде выровненных столбцов и подмножество
//! CSS (цвет текста и фона, жирность, простые селекторы).
//!
//! Сеть, DNS, HTTP и TLS остаются в ядре; pdesk по-прежнему не знает
//! внутренностей Perfix. Адреса `https://` загружаются по TLS 1.3 с
//! проверкой сертификатов, ошибки приходят текстом в строку состояния.

use crate::image::{self, Surface};
use crate::locale::{backend_message, tr, Text};
use crate::{Key, PROMPT_COLOR, Platform, TEXT_COLOR, WINDOW_COLOR};

/// Ширина клиентской области окна.
pub const CONTENT_WIDTH: i32 = 720;
/// Высота клиентской области окна.
pub const CONTENT_HEIGHT: i32 = 480;

const CHAR_WIDTH: i32 = 8;
const CHAR_HEIGHT: i32 = 16;
const URL_HEIGHT: i32 = 24;
const STATUS_HEIGHT: i32 = 16;
const TEXT_TOP: i32 = URL_HEIGHT + STATUS_HEIGHT;
const URL_CAPACITY: usize = 768;
const STATUS_CAPACITY: usize = 96;
const PAGE_CAPACITY: usize = 32 * 1024;
const MAX_LINE: usize = 240;
const BAR_COLOR: u32 = 0x00161c22;

const LINK_COLOR: u32 = 0x005a9bd6;
const LINK_SELECTED_COLOR: u32 = 0x00ffffff;
const LINK_SELECTED_BG: u32 = 0x002c5a7c;
const HINT_COLOR: u32 = 0x00808080;

const FIELD_COLOR: u32 = 0x00182028;
const FIELD_FOCUS_COLOR: u32 = 0x002c5a7c;
const FIELD_BORDER_COLOR: u32 = 0x00486070;
const FIELD_BUTTON_COLOR: u32 = 0x00204058;
const FIELD_PLACEHOLDER_COLOR: u32 = 0x00707880;

/// Каталог загрузок внутри домашнего каталога пользователя.
const DOWNLOAD_SUBDIR: &[u8] = b"Downloads";
/// Запасной домашний каталог, если вход в систему ещё не выполнялся
/// (например, система запущена с установочного носителя).
const DOWNLOAD_FALLBACK_HOME: &[u8] = b"/home/user";
const DOWNLOAD_DATA_CAPACITY: usize = 512 * 1024;
const DOWNLOAD_PATH_CAPACITY: usize = 512;
const DOWNLOAD_NAME_CAPACITY: usize = 128;

/// Сколько строк страницы помещается в окне.
const ROWS: usize = (CONTENT_HEIGHT - TEXT_TOP) as usize / CHAR_HEIGHT as usize;

const MAX_LINKS: usize = 48;
const LINK_URL_CAPACITY: usize = 256;
const MAX_IMAGES: usize = 6;
const IMAGE_URL_CAPACITY: usize = 384;
const MAX_FORMS: usize = 8;
const FORM_URL_CAPACITY: usize = 384;
const MAX_FIELDS: usize = 24;
const FIELD_NAME_CAPACITY: usize = 64;
const FIELD_VALUE_CAPACITY: usize = 128;
const FIELD_PLACEHOLDER_CAPACITY: usize = 64;
const MAX_CONTROLS: usize = MAX_LINKS + MAX_FIELDS;
const FORM_QUERY_CAPACITY: usize = 768;
const NO_FORM: u8 = 0xff;
/// Метаданные поля ввода начинаются с этого значения, чтобы не
/// пересекаться с номерами ссылок.
const FIELD_META_BASE: u8 = 128;

const FIELD_TEXT: u8 = 0;
const FIELD_PASSWORD: u8 = 1;
const FIELD_SUBMIT: u8 = 2;
const FIELD_HIDDEN: u8 = 3;
const FIELD_CHECKBOX: u8 = 4;
const FIELD_RESET: u8 = 5;

/// Максимальный размер загружаемой картинки. Больше не влезет в окно
/// без заметной потери качества, а память на старых машинах ограничена.
const IMAGE_DATA_CAPACITY: usize = 192 * 1024;
/// Картинка не растягивается сверх естественного размера, но большие
/// фотографии уменьшаются до этих границ.
const MAX_IMAGE_WIDTH: u32 = 704;
const MAX_IMAGE_HEIGHT: u32 = 240;

/// Пустая ссылка (обычный текст) в таблице метаданных.
const NO_LINK: u8 = 0xff;
/// Символ-заполнитель картинки в потоке глифов.
const IMAGE_GLYPH: u8 = 0;

const IMAGE_TODO: u8 = 0;
const IMAGE_OK: u8 = 1;
const IMAGE_FAILED: u8 = 2;

/// Цвета для глифа: `0xFFFFFFFF` означает «взять цвет по умолчанию».
const COLOR_INHERIT: u32 = 0xFFFF_FFFF;
const GLYPH_BOLD: u8 = 1;

const MAX_CSS_RULES: usize = 64;
const CSS_SELECTOR_CAPACITY: usize = 64;
const MAX_STYLE_DEPTH: usize = 64;

const TABLE_MAX_ROWS: usize = 16;
const TABLE_MAX_COLS: usize = 6;
const TABLE_CELL_CAPACITY: usize = 48;
const TABLE_TOTAL_WIDTH: usize = 84;

/// Сырой HTML текущей страницы.
static mut HTML: [u8; PAGE_CAPACITY] = [0; PAGE_CAPACITY];
/// Символы страницы после разбора HTML.
static mut GLYPHS: [u8; PAGE_CAPACITY] = [0; PAGE_CAPACITY];
/// Для каждого символа: номер ссылки или [`NO_LINK`].
static mut META: [u8; PAGE_CAPACITY] = [0; PAGE_CAPACITY];
/// Цвет переднего плана и фона для каждого символа.
static mut GLYPH_FG: [u32; PAGE_CAPACITY] = [COLOR_INHERIT; PAGE_CAPACITY];
static mut GLYPH_BG: [u32; PAGE_CAPACITY] = [COLOR_INHERIT; PAGE_CAPACITY];
/// Дополнительные атрибуты глифа (например, [`GLYPH_BOLD`]).
static mut GLYPH_FLAGS: [u8; PAGE_CAPACITY] = [0; PAGE_CAPACITY];
static mut LINK_URLS: [[u8; LINK_URL_CAPACITY]; MAX_LINKS] =
    [[0; LINK_URL_CAPACITY]; MAX_LINKS];
static mut LINK_URL_LENS: [u16; MAX_LINKS] = [0; MAX_LINKS];
static mut IMAGE_URLS: [[u8; IMAGE_URL_CAPACITY]; MAX_IMAGES] =
    [[0; IMAGE_URL_CAPACITY]; MAX_IMAGES];
static mut IMAGE_URL_LENS: [u16; MAX_IMAGES] = [0; MAX_IMAGES];
/// Буфер для загруженного файла картинки до декодирования.
static mut IMAGE_DATA: [u8; IMAGE_DATA_CAPACITY] = [0; IMAGE_DATA_CAPACITY];
/// Буфер для скачиваемого файла. Отдельный от страницы и картинок:
/// файл сохраняется на диск целиком, без разбора HTML.
static mut DOWNLOAD_DATA: [u8; DOWNLOAD_DATA_CAPACITY] =
    [0; DOWNLOAD_DATA_CAPACITY];
/// Признак ссылки с атрибутом `download`.
static mut LINK_DOWNLOAD: [u8; MAX_LINKS] = [0; MAX_LINKS];


fn html_buffer() -> &'static mut [u8] {
    unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(HTML) as *mut u8,
            PAGE_CAPACITY,
        )
    }
}

fn image_buffer() -> &'static mut [u8] {
    unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(IMAGE_DATA) as *mut u8,
            IMAGE_DATA_CAPACITY,
        )
    }
}

fn download_buffer() -> &'static mut [u8] {
    unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(DOWNLOAD_DATA) as *mut u8,
            DOWNLOAD_DATA_CAPACITY,
        )
    }
}

fn document() -> (&'static [u8], &'static [u8]) {
    unsafe {
        (
            core::slice::from_raw_parts(core::ptr::addr_of!(GLYPHS) as *const u8, PAGE_CAPACITY),
            core::slice::from_raw_parts(core::ptr::addr_of!(META) as *const u8, PAGE_CAPACITY),
        )
    }
}

fn document_styles() -> (&'static [u32], &'static [u32], &'static [u8]) {
    unsafe {
        (
            core::slice::from_raw_parts(
                core::ptr::addr_of!(GLYPH_FG) as *const u32,
                PAGE_CAPACITY,
            ),
            core::slice::from_raw_parts(
                core::ptr::addr_of!(GLYPH_BG) as *const u32,
                PAGE_CAPACITY,
            ),
            core::slice::from_raw_parts(
                core::ptr::addr_of!(GLYPH_FLAGS) as *const u8,
                PAGE_CAPACITY,
            ),
        )
    }
}

/// Наследуемые свойства текста, собранные из CSS.
#[derive(Clone, Copy)]
struct Style {
    fg: u32,
    bg: u32,
    flags: u8,
}

impl Style {
    const EMPTY: Self = Self {
        fg: COLOR_INHERIT,
        bg: COLOR_INHERIT,
        flags: 0,
    };
}

/// Одно правило CSS.
#[derive(Clone, Copy)]
struct CssRule {
    selector: [u8; CSS_SELECTOR_CAPACITY],
    selector_len: u8,
    fg: u32,
    bg: u32,
    flags: u8,
    specificity: u16,
}

impl CssRule {
    const EMPTY: Self = Self {
        selector: [0; CSS_SELECTOR_CAPACITY],
        selector_len: 0,
        fg: COLOR_INHERIT,
        bg: COLOR_INHERIT,
        flags: 0,
        specificity: 0,
    };

    fn selector(&self) -> &[u8] {
        &self.selector[..self.selector_len as usize]
    }
}

fn link_url_copy(index: usize, out: &mut [u8]) -> usize {
    if index >= MAX_LINKS {
        return 0;
    }

    unsafe {
        let urls = &*core::ptr::addr_of!(LINK_URLS);
        let lens = &*core::ptr::addr_of!(LINK_URL_LENS);
        let length = (lens[index] as usize).min(out.len());
        out[..length].copy_from_slice(&urls[index][..length]);
        length
    }
}

fn image_url(index: usize, out: &mut [u8]) -> usize {
    if index >= MAX_IMAGES {
        return 0;
    }

    unsafe {
        let urls = &*core::ptr::addr_of!(IMAGE_URLS);
        let lens = &*core::ptr::addr_of!(IMAGE_URL_LENS);
        let length = (lens[index] as usize).min(out.len());
        out[..length].copy_from_slice(&urls[index][..length]);
        length
    }
}

fn link_is_download(index: usize) -> bool {
    if index >= MAX_LINKS {
        return false;
    }

    unsafe { (*core::ptr::addr_of!(LINK_DOWNLOAD))[index] != 0 }
}

/// Одно поле формы: текстовый ввод, кнопка или флажок.
#[derive(Clone, Copy)]
struct Field {
    name: [u8; FIELD_NAME_CAPACITY],
    name_len: u8,
    value: [u8; FIELD_VALUE_CAPACITY],
    value_len: u8,
    placeholder: [u8; FIELD_PLACEHOLDER_CAPACITY],
    placeholder_len: u8,
    form: u8,
    kind: u8,
    width: u8,
    checked: u8,
}

impl Field {
    const EMPTY: Self = Self {
        name: [0; FIELD_NAME_CAPACITY],
        name_len: 0,
        value: [0; FIELD_VALUE_CAPACITY],
        value_len: 0,
        placeholder: [0; FIELD_PLACEHOLDER_CAPACITY],
        placeholder_len: 0,
        form: NO_FORM,
        kind: FIELD_TEXT,
        width: 0,
        checked: 0,
    };

    fn name(&self) -> &[u8] {
        &self.name[..self.name_len as usize]
    }

    fn value(&self) -> &[u8] {
        &self.value[..self.value_len as usize]
    }
}

/// Форма: адрес отправки уже разрешён относительно страницы.
#[derive(Clone, Copy)]
struct FormDef {
    action: [u8; FORM_URL_CAPACITY],
    action_len: u16,
    post: bool,
}

impl FormDef {
    const EMPTY: Self = Self {
        action: [0; FORM_URL_CAPACITY],
        action_len: 0,
        post: false,
    };

    fn action(&self) -> &[u8] {
        &self.action[..self.action_len as usize]
    }
}

/// Результат разбора страницы.
struct Parsed {
    length: usize,
    links: u8,
    images: u8,
    field_count: u8,
    form_count: u8,
    control_count: u8,
}

/// Состояние окна Perfbrowse.
pub struct Browser {
    url: [u8; URL_CAPACITY],
    url_len: usize,
    status: [u8; STATUS_CAPACITY],
    status_len: usize,
    doc_len: usize,
    total_rows: usize,
    scroll: usize,
    /// Идёт загрузка страницы или картинок; pdesk вызывает `tick`.
    pending: bool,
    /// Загружается сама страница (ввод адреса временно заблокирован).
    loading_page: bool,
    delay: u8,
    link_count: u8,
    image_count: u8,
    image_state: [u8; MAX_IMAGES],
    images: [Option<Surface>; MAX_IMAGES],
    /// Ширина вёрстки, для которой посчитан `total_rows`.
    columns: usize,
    /// Выбранная ссылка или [`NO_LINK`].
    selected: u8,
    /// Ввод идёт в адресную строку, а не в элемент страницы.
    url_focused: bool,
    /// Поля текущей страницы и их формы.
    fields: [Field; MAX_FIELDS],
    forms: [FormDef; MAX_FORMS],
    field_count: usize,
    form_count: usize,
    /// Порядок обхода Tab: ссылки и поля в порядке появления в HTML.
    controls: [u8; MAX_CONTROLS],
    control_count: usize,
    focus_slot: usize,
    /// Текущая загрузка — скачивание файла, а не страницы.
    downloading: bool,
    /// Отправка формы методом POST.
    posting: bool,
    post_body: [u8; FORM_QUERY_CAPACITY],
    post_len: usize,
}

impl Browser {
    pub fn new() -> Self {
        Self {
            url: [0; URL_CAPACITY],
            url_len: 0,
            status: [0; STATUS_CAPACITY],
            status_len: 0,
            doc_len: 0,
            total_rows: 0,
            scroll: 0,
            pending: false,
            loading_page: false,
            delay: 0,
            link_count: 0,
            image_count: 0,
            image_state: [IMAGE_TODO; MAX_IMAGES],
            images: core::array::from_fn(|_| None),
            columns: columns_for_width(CONTENT_WIDTH),
            selected: NO_LINK,
            url_focused: true,
            fields: [Field::EMPTY; MAX_FIELDS],
            forms: [FormDef::EMPTY; MAX_FORMS],
            field_count: 0,
            form_count: 0,
            controls: [0; MAX_CONTROLS],
            control_count: 0,
            focus_slot: 0,
            downloading: false,
            posting: false,
            post_body: [0; FORM_QUERY_CAPACITY],
            post_len: 0,
        }
    }

    /// Возвращает окно в исходное состояние.
    ///
    /// Уже выделенные поверхности картинок сохраняются: они будут
    /// переиспользованы при следующей загрузке, поэтому арена ядра не
    /// растёт при каждом открытии окна.
    pub fn reset(&mut self) {
        let images = core::mem::replace(
            &mut self.images,
            core::array::from_fn(|_| None),
        );
        *self = Self {
            images,
            ..Self::new()
        };
    }

    /// Заполняет адресную строку и запускает загрузку.
    pub fn open(&mut self, url: &[u8]) {
        let length = url.len().min(URL_CAPACITY);
        self.url[..length].copy_from_slice(&url[..length]);
        self.url_len = length;
        self.selected = NO_LINK;
        self.request_load();
    }

    /// Есть ли незавершённая работа (страница или картинки).
    pub fn pending(&self) -> bool {
        self.pending
    }

    fn set_status(&mut self, text: &[u8]) {
        let length = text.len().min(STATUS_CAPACITY);
        self.status[..length].copy_from_slice(&text[..length]);
        self.status_len = length;
    }

    fn clear_document(&mut self) {
        self.doc_len = 0;
        self.total_rows = 0;
        self.scroll = 0;
        self.link_count = 0;
        self.image_count = 0;
        self.selected = NO_LINK;
        self.field_count = 0;
        self.form_count = 0;
        self.control_count = 0;
        self.focus_slot = 0;
        self.downloading = false;
        self.posting = false;
        self.post_len = 0;
    }

    fn request_load(&mut self) {
        if self.url_len == 0 {
            self.set_status(tr(Text::BrowserEnterUrl));
            return;
        }

        if !supported_url(&self.url[..self.url_len]) {
            self.clear_document();
            self.pending = false;
            self.loading_page = false;
            self.set_status(tr(Text::BrowserUnsupportedUrl));
            return;
        }

        // Схема https:// поддерживается так же, как http://: запрос уходит в
        // ядро, где TLS 1.3 проверяет цепочку сертификатов. Ошибки (нет сети,
        // отказ в доверии, таймаут) ядро возвращает текстом в статус окна.
        self.clear_document();
        self.pending = true;
        self.loading_page = true;
        self.delay = 2;
        self.downloading = is_download_url(&self.url[..self.url_len]);
        self.set_status(if self.downloading {
            tr(Text::BrowserDownloading)
        } else {
            tr(Text::BrowserLoading)
        });
    }

    /// Начинает скачивание файла, даже если адрес не похож на файл.
    fn request_download(&mut self, url: &[u8]) {
        let length = url.len().min(URL_CAPACITY);
        self.url[..length].copy_from_slice(&url[..length]);
        self.url_len = length;
        self.selected = NO_LINK;
        self.clear_document();
        self.pending = true;
        self.loading_page = true;
        self.delay = 2;
        self.downloading = true;
        self.set_status(tr(Text::BrowserDownloading));
    }

    /// Обрабатывает клавишу. Возвращает `true`, если нужна перерисовка.
    pub fn handle_key(&mut self, key: Key) -> bool {
        if self.loading_page {
            return false;
        }

        if let Key::Control(b'l') = key {
            return self.focus_url(true);
        }

        if self.url_focused {
            return self.handle_url_key(key);
        }

        if self.selected != NO_LINK && self.selected >= FIELD_META_BASE {
            return self.handle_field_key(key);
        }

        match key {
            Key::Char(byte) => {
                // Печать при выбранной ссылке возвращает ввод в адресную
                // строку, как в обычном браузере.
                self.focus_url(false);
                self.handle_url_char(byte)
            }
            Key::Backspace => {
                self.focus_url(false);

                if self.url_len > 0 {
                    self.url_len -= 1;
                    true
                } else {
                    false
                }
            }
            Key::Enter => {
                if self.selected != NO_LINK {
                    self.open_selected()
                } else {
                    self.request_load();
                    true
                }
            }
            Key::Tab => self.select_next(),
            Key::Escape => {
                if self.selected == NO_LINK && self.status_len == 0 {
                    return false;
                }

                self.focus_url(true);
                true
            }
            Key::ArrowUp => self.scroll_by(-1),
            Key::ArrowDown => self.scroll_by(1),
            Key::PageUp => self.scroll_by(-(ROWS as isize)),
            Key::PageDown => self.scroll_by(ROWS as isize),
            Key::Home => {
                self.scroll = 0;
                true
            }
            Key::End => {
                self.scroll = self.total_rows.saturating_sub(ROWS);
                true
            }
            _ => false,
        }
    }

    /// Переводит фокус между адресной строкой и страницей.
    fn focus_url(&mut self, clear: bool) -> bool {
        self.url_focused = true;
        self.selected = NO_LINK;

        if clear {
            self.url_len = 0;
            self.clear_document();
            self.pending = false;
            self.loading_page = false;
        }

        self.set_status(b"");
        true
    }

    fn handle_url_char(&mut self, byte: u8) -> bool {
        if (32..127).contains(&byte) && self.url_len < URL_CAPACITY {
            self.url[self.url_len] = byte;
            self.url_len += 1;
            true
        } else {
            false
        }
    }

    /// Клавиши при вводе в адресную строку. Стрелки по-прежнему
    /// прокручивают страницу: отдельного курсора в строке нет.
    fn handle_url_key(&mut self, key: Key) -> bool {
        match key {
            Key::Char(byte) => self.handle_url_char(byte),
            Key::Backspace => {
                if self.url_len > 0 {
                    self.url_len -= 1;
                    true
                } else {
                    false
                }
            }
            Key::Enter => {
                self.request_load();
                true
            }
            Key::Tab => {
                if self.control_count == 0 {
                    return false;
                }

                self.selected = NO_LINK;
                self.select_next()
            }
            Key::Escape => {
                if self.status_len == 0 {
                    return false;
                }

                self.set_status(b"");
                true
            }
            Key::ArrowUp => self.scroll_by(-1),
            Key::ArrowDown => self.scroll_by(1),
            Key::PageUp => self.scroll_by(-(ROWS as isize)),
            Key::PageDown => self.scroll_by(ROWS as isize),
            Key::Home => {
                self.scroll = 0;
                true
            }
            Key::End => {
                self.scroll = self.total_rows.saturating_sub(ROWS);
                true
            }
            _ => false,
        }
    }

    /// Выбирает следующий элемент управления и показывает подсказку.
    fn select_next(&mut self) -> bool {
        if self.control_count == 0 {
            return false;
        }

        self.url_focused = false;

        if self.selected == NO_LINK {
            self.focus_slot = 0;
        } else {
            self.focus_slot = (self.focus_slot + 1) % self.control_count;
        }

        self.selected = self.controls[self.focus_slot];
        self.show_focus_status();
        true
    }

    fn show_focus_status(&mut self) {
        if self.selected != NO_LINK && self.selected >= FIELD_META_BASE {
            let index = (self.selected - FIELD_META_BASE) as usize;

            if let Some(field) = self.fields.get(index) {
                let mut line = [0u8; STATUS_CAPACITY];
                let prefix = tr(Text::BrowserField);
                let mut used = prefix.len().min(line.len());
                line[..used].copy_from_slice(&prefix[..used]);

                let name = if field.name_len == 0 {
                    tr(Text::BrowserButton)
                } else {
                    field.name()
                };
                let copy = name.len().min(line.len() - used);
                line[used..used + copy].copy_from_slice(&name[..copy]);
                used += copy;
                self.set_status(&line[..used]);
            }

            return;
        }

        if self.selected == NO_LINK {
            self.set_status(b"");
            return;
        }

        let mut url = [0u8; LINK_URL_CAPACITY];
        let length = link_url_copy(self.selected as usize, &mut url);
        let mut line = [0u8; STATUS_CAPACITY];
        let prefix = tr(Text::BrowserLink);
        let mut used = prefix.len().min(line.len());
        line[..used].copy_from_slice(&prefix[..used]);

        let copy = length.min(line.len() - used);
        line[used..used + copy].copy_from_slice(&url[..copy]);
        used += copy;

        self.set_status(&line[..used]);
    }

    fn set_focus(&mut self, control: u8) {
        self.url_focused = false;
        self.selected = control;

        for slot in 0..self.control_count {
            if self.controls[slot] == control {
                self.focus_slot = slot;
                break;
            }
        }

        self.show_focus_status();
    }

    fn handle_field_key(&mut self, key: Key) -> bool {
        let index = (self.selected - FIELD_META_BASE) as usize;

        if index >= self.field_count {
            self.selected = NO_LINK;
            return true;
        }

        let kind = self.fields[index].kind;

        match key {
            Key::Char(byte) => match kind {
                FIELD_TEXT | FIELD_PASSWORD => {
                    if byte >= 0x20
                        && (self.fields[index].value_len as usize)
                            < FIELD_VALUE_CAPACITY
                    {
                        let length = self.fields[index].value_len as usize;
                        self.fields[index].value[length] = byte;
                        self.fields[index].value_len += 1;
                        true
                    } else {
                        false
                    }
                }
                FIELD_CHECKBOX => {
                    if byte == b' ' {
                        self.fields[index].checked ^= 1;
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            },
            Key::Backspace if kind == FIELD_TEXT || kind == FIELD_PASSWORD => {
                let field = &mut self.fields[index];

                if field.value_len > 0 {
                    field.value_len -= 1;
                    true
                } else {
                    false
                }
            }
            Key::Enter => self.activate_field(index),
            Key::Tab => self.select_next(),
            Key::Escape => self.focus_url(false),
            Key::ArrowUp => self.scroll_by(-1),
            Key::ArrowDown => self.scroll_by(1),
            _ => false,
        }
    }

    /// Enter на поле: отправка формы, сброс или переключение флажка.
    fn activate_field(&mut self, index: usize) -> bool {
        let field = self.fields[index];
        let form = field.form;

        match field.kind {
            FIELD_CHECKBOX => {
                self.fields[index].checked ^= 1;
                true
            }
            FIELD_SUBMIT => self.submit_form(form, Some(index)),
            FIELD_RESET => {
                self.reset_form(form);
                true
            }
            FIELD_TEXT | FIELD_PASSWORD => {
                if form != NO_FORM {
                    self.submit_form(form, None)
                } else {
                    self.selected = NO_LINK;
                    true
                }
            }
            _ => false,
        }
    }

    fn reset_form(&mut self, form: u8) {
        if form == NO_FORM {
            return;
        }

        for field in &mut self.fields[..self.field_count] {
            if field.form == form {
                if matches!(field.kind, FIELD_TEXT | FIELD_PASSWORD) {
                    field.value_len = 0;
                } else if field.kind == FIELD_CHECKBOX {
                    field.checked = 0;
                }
            }
        }
    }

    /// Собирает данные формы и открывает результат (GET) или отправляет
    /// их методом POST.
    fn submit_form(&mut self, form_index: u8, pressed: Option<usize>) -> bool {
        if form_index == NO_FORM || form_index as usize >= self.form_count {
            return false;
        }

        let form = self.forms[form_index as usize];
        let mut body = [0u8; FORM_QUERY_CAPACITY];
        let mut length = 0usize;

        for index in 0..self.field_count {
            let field = &self.fields[index];
            if field.form != form_index || field.name_len == 0 {
                continue;
            }

            let include = match field.kind {
                FIELD_TEXT | FIELD_PASSWORD | FIELD_HIDDEN => true,
                FIELD_CHECKBOX => field.checked != 0,
                FIELD_SUBMIT => pressed == Some(index),
                _ => false,
            };

            if !include {
                continue;
            }

            if length > 0 && length < body.len() {
                body[length] = b'&';
                length += 1;
            }

            length = url_encode(&mut body, length, field.name());
            length = push_byte(&mut body, length, b'=');
            let value = if field.kind == FIELD_CHECKBOX && field.value_len == 0 {
                b"on" as &[u8]
            } else {
                field.value()
            };
            length = url_encode(&mut body, length, value);
        }

        if form.post {
            let action = form.action();
            let action_len = action.len().min(URL_CAPACITY);
            self.url[..action_len].copy_from_slice(&action[..action_len]);
            self.url_len = action_len;
            self.clear_document();
            self.post_body[..length].copy_from_slice(&body[..length]);
            self.post_len = length;
            self.posting = true;
            self.pending = true;
            self.loading_page = true;
            self.delay = 2;
            self.set_status(tr(Text::BrowserLoading));
            return true;
        }

        let action = form.action();
        let mut url = [0u8; URL_CAPACITY];
        let mut used = action.len().min(url.len());
        url[..used].copy_from_slice(&action[..used]);

        if length > 0 {
            let separator = if url[..used].contains(&b'?') {
                b'&'
            } else {
                b'?'
            };
            used = push_byte(&mut url, used, separator);
            let copy = length.min(url.len().saturating_sub(used));
            url[used..used + copy].copy_from_slice(&body[..copy]);
            used += copy;
        }

        self.open(&url[..used]);
        true
    }

    /// Открывает выбранную ссылку или скачивает файл.
    fn open_selected(&mut self) -> bool {
        if self.selected == NO_LINK || self.selected >= FIELD_META_BASE {
            return false;
        }

        let mut url = [0u8; LINK_URL_CAPACITY];
        let length = link_url_copy(self.selected as usize, &mut url);

        if length == 0 {
            return false;
        }

        if link_is_download(self.selected as usize) || is_download_url(&url[..length]) {
            self.request_download(&url[..length]);
        } else {
            self.open(&url[..length]);
        }

        true
    }

    fn scroll_by(&mut self, delta: isize) -> bool {
        let max = self.total_rows.saturating_sub(ROWS);

        self.scroll = if delta < 0 {
            self.scroll.saturating_sub((-delta) as usize)
        } else {
            (self.scroll + delta as usize).min(max)
        };

        true
    }

    /// Выполняет отложенную загрузку. Возвращает `true`, если страница
    /// или картинка обновились.
    pub fn tick(&mut self, platform: &mut dyn Platform) -> bool {
        if !self.pending {
            return false;
        }

        if self.delay > 0 {
            self.delay -= 1;
            return false;
        }

        if self.loading_page {
            self.loading_page = false;
            let mut url = [0u8; URL_CAPACITY];
            url[..self.url_len].copy_from_slice(&self.url[..self.url_len]);

            if self.downloading {
                let data = download_buffer();

                match platform.fetch_resource(&url[..self.url_len], data, false) {
                    Ok(length) => {
                        let bytes = &data[..length];
                        self.save_download(platform, bytes);
                    }
                    Err(message) => self.set_status(backend_message(message)),
                }

                self.downloading = false;
                self.pending = false;
                return true;
            }

            let html = html_buffer();
            let result = if self.posting {
                let body = &self.post_body[..self.post_len];
                platform.submit_resource(&url[..self.url_len], body, html, true)
            } else {
                platform.fetch_resource(&url[..self.url_len], html, true)
            };
            self.posting = false;

            match result {
                Ok(length) => {
                    self.parse_page(&url[..self.url_len], &html[..length]);
                    self.set_status(b"");
                }
                Err(message) => {
                    self.clear_document();
                    self.set_status(backend_message(message));
                }
            }

            if self.image_count == 0 {
                self.pending = false;
            }

            return true;
        }

        // Картинки грузятся по одной за кадр: страница остаётся отзывчивой,
        // даже если на ней несколько больших фотографий.
        for index in 0..self.image_count as usize {
            if self.image_state[index] == IMAGE_TODO {
                self.load_image(platform, index);
                self.total_rows =
                    count_rows(self.doc_len, self.columns, &self.images, &self.image_state);
                return true;
            }
        }

        self.pending = false;
        true
    }

    fn parse_page(&mut self, base: &[u8], html: &[u8]) {
        self.fields = [Field::EMPTY; MAX_FIELDS];
        self.forms = [FormDef::EMPTY; MAX_FORMS];
        let parsed = parse_document(
            base,
            html,
            &mut self.fields,
            &mut self.forms,
            &mut self.controls,
        );

        self.doc_len = parsed.length;
        self.link_count = parsed.links;
        self.image_count = parsed.images;
        self.field_count = parsed.field_count as usize;
        self.form_count = parsed.form_count as usize;
        self.control_count = parsed.control_count as usize;
        self.image_state = [IMAGE_TODO; MAX_IMAGES];
        self.scroll = 0;
        self.selected = NO_LINK;
        self.url_focused = true;
        self.focus_slot = 0;
        self.total_rows =
            count_rows(self.doc_len, self.columns, &self.images, &self.image_state);
    }

    /// Сохраняет скачанный файл в каталог загрузок.
    fn save_download(&mut self, platform: &mut dyn Platform, data: &[u8]) {
        let mut name = [0u8; DOWNLOAD_NAME_CAPACITY];
        let name_len = download_name(&self.url[..self.url_len], &mut name);

        // Каталог загрузок живёт в домашнем каталоге текущего пользователя,
        // а не в жёстко заданном `/home/user`. Если сеанс ещё не открыт,
        // ядро отдаёт `/` — тогда используется прежний запасной путь.
        let mut dir = [0u8; DOWNLOAD_PATH_CAPACITY];
        let mut dir_len = platform.home_dir(&mut dir).min(dir.len());

        if dir_len == 0 || (dir_len == 1 && dir[0] == b'/') {
            dir_len = DOWNLOAD_FALLBACK_HOME.len();
            dir[..dir_len].copy_from_slice(DOWNLOAD_FALLBACK_HOME);
        }

        // Убираем завершающий слэш, чтобы не получить `//Downloads`.
        while dir_len > 1 && dir[dir_len - 1] == b'/' {
            dir_len -= 1;
        }

        if dir_len < dir.len() && dir[dir_len - 1] != b'/' {
            dir[dir_len] = b'/';
            dir_len += 1;
        }

        let sub_len = DOWNLOAD_SUBDIR.len().min(dir.len() - dir_len);
        dir[dir_len..dir_len + sub_len].copy_from_slice(&DOWNLOAD_SUBDIR[..sub_len]);
        dir_len += sub_len;

        let download_dir = &dir[..dir_len];

        let mut path = [0u8; DOWNLOAD_PATH_CAPACITY];
        let mut length = dir_len.min(path.len());
        path[..length].copy_from_slice(&dir[..length]);

        if length < path.len() {
            path[length] = b'/';
            length += 1;
        }

        let copy = name_len.min(path.len().saturating_sub(length));
        path[length..length + copy].copy_from_slice(&name[..copy]);
        length += copy;

        // Каталог может отсутствовать на свежей системе; ошибка
        // «уже существует» здесь безвредна.
        let _ = platform.create_directory(download_dir);

        match platform.save_binary_file(&path[..length], data) {
            Ok(_) => {
                let mut line = [0u8; STATUS_CAPACITY];
                let prefix = tr(Text::BrowserDownloaded);
                let used = prefix.len().min(line.len());
                line[..used].copy_from_slice(&prefix[..used]);
                let copy = name_len.min(line.len().saturating_sub(used));
                line[used..used + copy].copy_from_slice(&name[..copy]);
                self.set_status(&line[..used + copy]);
            }
            Err(message) => self.set_status(backend_message(message)),
        }
    }

    fn load_image(&mut self, platform: &mut dyn Platform, index: usize) {
        let mut url = [0u8; IMAGE_URL_CAPACITY];
        let length = image_url(index, &mut url);

        if length == 0 {
            self.image_state[index] = IMAGE_FAILED;
            return;
        }

        let data = image_buffer();

        match platform.fetch_resource(&url[..length], data, false) {
            Ok(size) => {
                let data = &data[..size];

                let Ok((width, height)) = image::dimensions_memory(data) else {
                    self.image_state[index] = IMAGE_FAILED;
                    return;
                };

                let (target_width, target_height) = fit_image(width, height);

                let mut surface = match self.images[index].take() {
                    Some(mut surface) => {
                        if surface.resize(target_width, target_height) {
                            surface
                        } else {
                            match Surface::allocate(platform, target_width, target_height) {
                                Some(replacement) => replacement,
                                None => {
                                    self.images[index] = Some(surface);
                                    self.image_state[index] = IMAGE_FAILED;
                                    return;
                                }
                            }
                        }
                    }
                    None => match Surface::allocate(platform, target_width, target_height) {
                        Some(surface) => surface,
                        None => {
                            self.image_state[index] = IMAGE_FAILED;
                            return;
                        }
                    },
                };

                match image::decode_memory(platform, data, &mut surface, image::Scale::Fit) {
                    Ok(()) => {
                        self.images[index] = Some(surface);
                        self.image_state[index] = IMAGE_OK;
                    }
                    Err(_) => {
                        self.images[index] = Some(surface);
                        self.image_state[index] = IMAGE_FAILED;
                    }
                }
            }
            Err(_) => self.image_state[index] = IMAGE_FAILED,
        }
    }

    /// Открывает ссылку под указателем. Возвращает `true`, если ссылка
    /// найдена и загрузка начата.
    pub fn handle_click(
        &mut self,
        area: crate::window::Rect,
        x: i32,
        y: i32,
    ) -> bool {
        // Клик по адресной строке всегда возвращает ввод в неё, даже
        // если до этого был выбран элемент страницы.
        if x >= area.x
            && x < area.x + area.width
            && y >= area.y
            && y < area.y + URL_HEIGHT
        {
            self.focus_url(false);
            return true;
        }

        if self.loading_page || self.doc_len == 0 {
            return false;
        }

        let top = area.y + TEXT_TOP;
        let bottom = area.y + area.height;

        if x < area.x || x >= area.x + area.width || y < top || y >= bottom {
            return false;
        }

        let columns = columns_for_width(area.width);
        let (glyphs, meta) = document();
        let (fg_colors, bg_colors, flags) = document_styles();
        let glyphs = &glyphs[..self.doc_len.min(glyphs.len())];
        let meta = &meta[..glyphs.len()];
        let mut position = 0usize;
        let mut skip = self.scroll;
        let mut line_y = top;
        let mut line = [b' '; MAX_LINE];
        let mut line_meta = [NO_LINK; MAX_LINE];
        let mut line_fg = [COLOR_INHERIT; MAX_LINE];
        let mut line_bg = [COLOR_INHERIT; MAX_LINE];
        let mut line_flags = [0u8; MAX_LINE];

        while position < glyphs.len() && line_y < bottom {
            let (length, picture) = next_line(
                glyphs,
                meta,
                fg_colors,
                bg_colors,
                flags,
                &mut position,
                columns,
                &mut line,
                &mut line_meta,
                &mut line_fg,
                &mut line_bg,
                &mut line_flags,
            );

            if let Some(index) = picture {
                let rows = image_rows(&self.images[index as usize], self.image_state[index as usize]);

                if skip >= rows {
                    skip -= rows;
                    line_y += rows as i32 * CHAR_HEIGHT;
                    continue;
                }

                let hidden = skip;
                skip = 0;

                if y >= line_y - hidden as i32 * CHAR_HEIGHT
                    && y < line_y + (rows - hidden) as i32 * CHAR_HEIGHT
                {
                    return false;
                }

                line_y += rows as i32 * CHAR_HEIGHT;
                continue;
            }

            if skip > 0 {
                skip -= 1;
                continue;
            }

            if y >= line_y && y < line_y + CHAR_HEIGHT {
                let mut column = 0usize;

                while column < length {
                    let link = line_meta[column];
                    let start = column;

                    while column < length && line_meta[column] == link {
                        column += 1;
                    }

                    if link == NO_LINK {
                        continue;
                    }

                    let left = area.x + 6 + start as i32 * CHAR_WIDTH;
                    let right = left + (column - start) as i32 * CHAR_WIDTH;

                    if x >= left && x < right {
                        if link >= FIELD_META_BASE {
                            let index = (link - FIELD_META_BASE) as usize;
                            self.set_focus(link);

                            if index < self.field_count
                                && matches!(
                                    self.fields[index].kind,
                                    FIELD_SUBMIT | FIELD_RESET | FIELD_CHECKBOX
                                )
                            {
                                self.activate_field(index);
                            }

                            return true;
                        }

                        self.set_focus(link);
                        self.open_selected();
                        return true;
                    }
                }
            }

            line_y += CHAR_HEIGHT;
        }

        false
    }

    /// Рисует адресную строку, состояние и содержимое страницы.
    pub fn paint(&mut self, platform: &mut dyn Platform, area: crate::window::Rect) {
        platform.fill_rect(area.x, area.y, area.width, area.height, WINDOW_COLOR);

        // Адресная строка.
        platform.fill_rect(area.x, area.y, area.width, URL_HEIGHT, BAR_COLOR);
        platform.draw_text(area.x + 6, area.y + 4, tr(Text::BrowserUrl), PROMPT_COLOR, BAR_COLOR);

        let label = tr(Text::BrowserUrl);
        let input_x = area.x + 6 + label.len() as i32 * CHAR_WIDTH + 8;
        let visible = ((area.width - (input_x - area.x)) as usize / CHAR_WIDTH as usize).max(1);
        let start = self.url_len.saturating_sub(visible);
        let shown = &self.url[..self.url_len][start..];
        platform.draw_text(
            input_x,
            area.y + 4,
            shown,
            TEXT_COLOR,
            BAR_COLOR,
        );

        if self.url_focused {
            let caret = input_x + (shown.len() as i32 * CHAR_WIDTH).min(
                (visible as i32 - 1).max(0) * CHAR_WIDTH,
            );
            platform.fill_rect(caret, area.y + 4, 1, CHAR_HEIGHT, TEXT_COLOR);
        }

        // Строка состояния.
        if self.status_len > 0 {
            platform.draw_text(
                area.x + 6,
                area.y + URL_HEIGHT + 2,
                &self.status[..self.status_len],
                TEXT_COLOR,
                WINDOW_COLOR,
            );
        }

        let top = area.y + TEXT_TOP;
        let bottom = area.y + area.height;
        let columns = columns_for_width(area.width);

        if self.doc_len == 0 {
            if !self.pending {
                platform.draw_text(
                    area.x + 6,
                    top,
                    tr(Text::BrowserHint),
                    TEXT_COLOR,
                    WINDOW_COLOR,
                );
                platform.draw_text(
                    area.x + 6,
                    top + CHAR_HEIGHT,
                    tr(Text::BrowserLinkHint),
                    HINT_COLOR,
                    WINDOW_COLOR,
                );
            }

            return;
        }

        // При изменении ширины окна перенос строк другой, поэтому
        // пересчитываем высоту документа и не даём прокрутке уехать
        // за его конец.
        if columns != self.columns {
            self.columns = columns;
            self.total_rows = count_rows(self.doc_len, columns, &self.images, &self.image_state);
            let visible = ((bottom - top) / CHAR_HEIGHT).max(1) as usize;
            self.scroll = self.scroll.min(self.total_rows.saturating_sub(visible));
        }

        let (glyphs, meta) = document();
        let (fg_colors, bg_colors, flags) = document_styles();
        let glyphs = &glyphs[..self.doc_len.min(glyphs.len())];
        let meta = &meta[..glyphs.len()];
        let mut position = 0usize;
        let mut skip = self.scroll;
        let mut line_y = top;
        let mut line = [b' '; MAX_LINE];
        let mut line_meta = [NO_LINK; MAX_LINE];
        let mut line_fg = [COLOR_INHERIT; MAX_LINE];
        let mut line_bg = [COLOR_INHERIT; MAX_LINE];
        let mut line_flags = [0u8; MAX_LINE];

        while position < glyphs.len() && line_y < bottom {
            let (length, picture) = next_line(
                glyphs,
                meta,
                fg_colors,
                bg_colors,
                flags,
                &mut position,
                columns,
                &mut line,
                &mut line_meta,
                &mut line_fg,
                &mut line_bg,
                &mut line_flags,
            );

            if let Some(index) = picture {
                let index = index as usize;
                let rows = image_rows(&self.images[index], self.image_state[index]);

                if skip >= rows {
                    skip -= rows;
                    continue;
                }

                let hidden = skip;
                skip = 0;
                let draw_y = line_y - hidden as i32 * CHAR_HEIGHT;

                match self.image_state[index] {
                    IMAGE_OK => {
                        if let Some(surface) = &self.images[index] {
                            let free = (area.width - surface.width as i32).max(0);
                            let draw_x = area.x + free / 2;
                            image::blit_clipped(
                                platform,
                                surface,
                                draw_x,
                                draw_y,
                                area.x,
                                top,
                                area.width,
                                bottom - top,
                            );
                        }
                    }
                    IMAGE_FAILED => draw_hint(
                        platform,
                        area,
                        top,
                        bottom,
                        draw_y,
                        tr(Text::BrowserImageFailed),
                    ),
                    _ => draw_hint(
                        platform,
                        area,
                        top,
                        bottom,
                        draw_y,
                        tr(Text::BrowserImageLoading),
                    ),
                }

                line_y += rows as i32 * CHAR_HEIGHT;
                continue;
            }

            if skip > 0 {
                skip -= 1;
                continue;
            }

            draw_line(
                platform,
                area.x + 6,
                line_y,
                &line[..length],
                &line_meta[..length],
                &line_fg[..length],
                &line_bg[..length],
                &line_flags[..length],
                self.selected,
                &self.fields,
            );
            line_y += CHAR_HEIGHT;
        }
    }
}

fn columns_for_width(width: i32) -> usize {
    (((width - 12) / CHAR_WIDTH).max(8) as usize).min(MAX_LINE)
}

fn image_rows(surface: &Option<Surface>, state: u8) -> usize {
    if state == IMAGE_OK {
        if let Some(surface) = surface {
            return (surface.height as usize)
                .div_ceil(CHAR_HEIGHT as usize)
                .max(1);
        }
    }

    1
}

fn draw_hint(
    platform: &mut dyn Platform,
    area: crate::window::Rect,
    top: i32,
    bottom: i32,
    y: i32,
    text: &[u8],
) {
    if y >= top && y + CHAR_HEIGHT <= bottom {
        platform.draw_text(area.x + 6, y, text, HINT_COLOR, WINDOW_COLOR);
    }
}

fn draw_line(
    platform: &mut dyn Platform,
    x: i32,
    y: i32,
    text: &[u8],
    meta: &[u8],
    fg_colors: &[u32],
    bg_colors: &[u32],
    flags: &[u8],
    selected: u8,
    fields: &[Field; MAX_FIELDS],
) {
    let mut column = 0usize;

    while column < text.len() {
        let link = meta[column];
        let start = column;

        while column < text.len() && meta[column] == link {
            column += 1;
        }

        if link != NO_LINK && link >= FIELD_META_BASE {
            let index = (link - FIELD_META_BASE) as usize;
            draw_field(
                platform,
                x + start as i32 * CHAR_WIDTH,
                y,
                column - start,
                selected == link,
                fields.get(index),
            );
            continue;
        }

        let (foreground, background) = if link == NO_LINK {
            let fg = fg_colors.get(start).copied().unwrap_or(COLOR_INHERIT);
            let bg = bg_colors.get(start).copied().unwrap_or(COLOR_INHERIT);
            (
                if fg == COLOR_INHERIT { TEXT_COLOR } else { fg },
                if bg == COLOR_INHERIT { WINDOW_COLOR } else { bg },
            )
        } else if link == selected {
            (LINK_SELECTED_COLOR, LINK_SELECTED_BG)
        } else {
            let bg = bg_colors.get(start).copied().unwrap_or(COLOR_INHERIT);
            (
                LINK_COLOR,
                if bg == COLOR_INHERIT { WINDOW_COLOR } else { bg },
            )
        };

        let left = x + start as i32 * CHAR_WIDTH;
        let width = (column - start) as i32 * CHAR_WIDTH;

        if background != WINDOW_COLOR {
            platform.fill_rect(left, y, width, CHAR_HEIGHT, background);
        }

        platform.draw_text(left, y, &text[start..column], foreground, background);

        if flags.get(start).copied().unwrap_or(0) & GLYPH_BOLD != 0 {
            platform.draw_text(
                left + 1,
                y,
                &text[start..column],
                foreground,
                background,
            );
        }

        if link != NO_LINK {
            platform.fill_rect(left, y + CHAR_HEIGHT - 2, width, 1, foreground);
        }
    }
}

/// Рисует поле ввода, кнопку или флажок на месте его заполнителя.
fn draw_field(
    platform: &mut dyn Platform,
    x: i32,
    y: i32,
    columns: usize,
    focused: bool,
    field: Option<&Field>,
) {
    let width = (columns as i32 * CHAR_WIDTH).max(CHAR_WIDTH);
    let background = if focused {
        FIELD_FOCUS_COLOR
    } else if field.map(|value| value.kind) == Some(FIELD_SUBMIT) {
        FIELD_BUTTON_COLOR
    } else {
        FIELD_COLOR
    };

    platform.fill_rect(x, y + 1, width, CHAR_HEIGHT - 2, background);
    platform.draw_rect(x, y + 1, width, CHAR_HEIGHT - 2, FIELD_BORDER_COLOR);

    let Some(field) = field else {
        return;
    };

    if field.kind == FIELD_CHECKBOX {
        let mark: &[u8] = if field.checked != 0 { b"[x]" } else { b"[ ]" };
        platform.draw_text(x + 4, y, mark, TEXT_COLOR, background);
        return;
    }

    let inner = columns.saturating_sub(2);

    if inner == 0 {
        return;
    }

    if field.kind == FIELD_SUBMIT || field.kind == FIELD_RESET {
        let label = field.value();
        let label = &label[..label.len().min(inner)];
        let offset = ((inner - label.len()) / 2) as i32;
        platform.draw_text(
            x + (1 + offset) as i32 * CHAR_WIDTH,
            y,
            label,
            TEXT_COLOR,
            background,
        );
        return;
    }

    if field.kind == FIELD_HIDDEN {
        return;
    }

    let mut line = [b' '; FIELD_VALUE_CAPACITY];
    let value = field.value();
    let (shown, color) = if value.is_empty() {
        let placeholder = &field.placeholder[..field.placeholder_len as usize];
        (&placeholder[..placeholder.len().min(inner)], FIELD_PLACEHOLDER_COLOR)
    } else {
        let start = if focused {
            value.len().saturating_sub(inner)
        } else {
            0
        };
        (&value[start..value.len().min(start + inner)], TEXT_COLOR)
    };

    if field.kind == FIELD_PASSWORD {
        let count = shown.len().min(line.len());

        for slot in &mut line[..count] {
            *slot = b'*';
        }

        platform.draw_text(x + 8, y, &line[..count], color, background);
    } else {
        platform.draw_text(x + 8, y, shown, color, background);
    }

    if focused && field.kind != FIELD_PASSWORD && shown.len() < inner {
        let caret_x = x + 8 + shown.len() as i32 * CHAR_WIDTH;
        platform.fill_rect(caret_x, y + 3, 1, CHAR_HEIGHT - 6, TEXT_COLOR);
    }
}

/// Берёт из документа одну строку с переносом по словам.
///
/// Возвращает длину строки и, если встретилась картинка, её номер.
/// Картинка всегда занимает отдельную строку.
fn next_line(
    glyphs: &[u8],
    meta: &[u8],
    fg_colors: &[u32],
    bg_colors: &[u32],
    flags: &[u8],
    position: &mut usize,
    width: usize,
    out: &mut [u8],
    out_meta: &mut [u8],
    out_fg: &mut [u32],
    out_bg: &mut [u32],
    out_flags: &mut [u8],
) -> (usize, Option<u8>) {
    let width = width.min(out.len());
    let mut length = 0usize;

    if *position >= glyphs.len() {
        return (0, None);
    }

    if glyphs[*position] == IMAGE_GLYPH {
        let index = meta[*position];
        *position += 1;
        return (0, Some(index));
    }

    if glyphs[*position] == b'\n' {
        *position += 1;
        return (0, None);
    }

    while *position < glyphs.len() && glyphs[*position] == b' ' {
        *position += 1;
    }

    if *position >= glyphs.len() {
        return (0, None);
    }

    if glyphs[*position] == IMAGE_GLYPH {
        let index = meta[*position];
        *position += 1;
        return (0, Some(index));
    }

    if glyphs[*position] == b'\n' {
        *position += 1;
        return (0, None);
    }

    loop {
        if *position >= glyphs.len() {
            break;
        }

        let byte = glyphs[*position];

        if byte == b'\n' {
            *position += 1;
            break;
        }

        if byte == IMAGE_GLYPH {
            break;
        }

        if byte == b' ' {
            *position += 1;
            continue;
        }

        let start = *position;

        while *position < glyphs.len() {
            let byte = glyphs[*position];

            if byte == b' ' || byte == b'\n' || byte == IMAGE_GLYPH {
                break;
            }

            *position += 1;
        }

        let word_length = *position - start;

        if word_length > width {
            if length > 0 {
                *position = start;
                break;
            }

            let take = width.min(word_length);
            out[..take].copy_from_slice(&glyphs[start..start + take]);
            out_meta[..take].copy_from_slice(&meta[start..start + take]);
            out_fg[..take].copy_from_slice(&fg_colors[start..start + take]);
            out_bg[..take].copy_from_slice(&bg_colors[start..start + take]);
            out_flags[..take].copy_from_slice(&flags[start..start + take]);
            *position = start + take;
            return (take, None);
        }

        if length > 0 && length + 1 + word_length > width {
            *position = start;
            break;
        }

        if length > 0 {
            out[length] = b' ';
            out_meta[length] = NO_LINK;
            out_fg[length] = COLOR_INHERIT;
            out_bg[length] = COLOR_INHERIT;
            out_flags[length] = 0;
            length += 1;
        }

        out[length..length + word_length]
            .copy_from_slice(&glyphs[start..start + word_length]);
        out_meta[length..length + word_length]
            .copy_from_slice(&meta[start..start + word_length]);
        out_fg[length..length + word_length]
            .copy_from_slice(&fg_colors[start..start + word_length]);
        out_bg[length..length + word_length]
            .copy_from_slice(&bg_colors[start..start + word_length]);
        out_flags[length..length + word_length]
            .copy_from_slice(&flags[start..start + word_length]);
        length += word_length;

        if *position < glyphs.len() && glyphs[*position] == b'\n' {
            *position += 1;
            break;
        }

        if *position < glyphs.len() && glyphs[*position] == IMAGE_GLYPH {
            break;
        }
    }

    (length, None)
}

/// Считает высоту документа в текстовых строках.
fn count_rows(
    doc_len: usize,
    columns: usize,
    images: &[Option<Surface>; MAX_IMAGES],
    states: &[u8; MAX_IMAGES],
) -> usize {
    let (glyphs, meta) = document();
    let (fg_colors, bg_colors, flags) = document_styles();
    let glyphs = &glyphs[..doc_len.min(glyphs.len())];
    let meta = &meta[..glyphs.len()];
    let mut position = 0usize;
    let mut rows = 0usize;
    let mut line = [b' '; MAX_LINE];
    let mut line_meta = [NO_LINK; MAX_LINE];
    let mut line_fg = [COLOR_INHERIT; MAX_LINE];
    let mut line_bg = [COLOR_INHERIT; MAX_LINE];
    let mut line_flags = [0u8; MAX_LINE];

    while position < glyphs.len() {
        let (_, picture) = next_line(
            glyphs,
            meta,
            fg_colors,
            bg_colors,
            flags,
            &mut position,
            columns,
            &mut line,
            &mut line_meta,
            &mut line_fg,
            &mut line_bg,
            &mut line_flags,
        );

        rows += match picture {
            Some(index) => image_rows(&images[index as usize], states[index as usize]),
            None => 1,
        };
    }

    rows
}

/// Подбирает размер картинки для показа в окне.
fn fit_image(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (1, 1);
    }

    if width <= MAX_IMAGE_WIDTH && height <= MAX_IMAGE_HEIGHT {
        return (width, height);
    }

    let width_limit = MAX_IMAGE_WIDTH as u64;
    let height_limit = MAX_IMAGE_HEIGHT as u64;

    if width as u64 * height_limit <= height as u64 * width_limit {
        let scaled = (width as u64 * height_limit / height as u64).max(1);
        (scaled as u32, MAX_IMAGE_HEIGHT)
    } else {
        let scaled = (height as u64 * width_limit / width as u64).max(1);
        (MAX_IMAGE_WIDTH, scaled as u32)
    }
}

// ---------------------------------------------------------------------------
// Разбор HTML
// ---------------------------------------------------------------------------

/// Кодировка исходного HTML.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Charset {
    Utf8,
    Windows1251,
}

/// Переводит код Unicode в CP866 — кодировку шрифта pdesk.
///
/// Кириллица в CP866 идёт двумя непрерывными блоками: заглавные
/// `0x80..0x9F` и строчные `0xA0..0xAF` + `0xE0..0xEF`. Остальное —
/// типографика, которую заменяем ближайшим ASCII-символом.
fn unicode_to_cp866(code: u16) -> Option<u8> {
    match code {
        0x0020..=0x007E => Some(code as u8),
        0x00A0 => Some(b' '),
        0x0410..=0x042F => Some(0x80 + (code - 0x0410) as u8), // А..Я
        0x0430..=0x043F => Some(0xA0 + (code - 0x0430) as u8), // а..п
        0x0440..=0x044F => Some(0xE0 + (code - 0x0440) as u8), // р..я
        0x0401 => Some(0xF0),                                  // Ё
        0x0451 => Some(0xF1),                                  // ё
        0x0404 => Some(0xF2),                                  // Є
        0x0454 => Some(0xF3),                                  // є
        0x0406 => Some(0xFA),                                  // І
        0x0456 => Some(0xFB),                                  // і
        0x0407 => Some(0xF4),                                  // Ї
        0x0457 => Some(0xF5),                                  // ї
        0x040E => Some(0xF6),                                  // Ў
        0x045E => Some(0xF7),                                  // ў
        0x2116 => Some(0xFC),                                  // №
        0x00AB | 0x00BB => Some(b'"'),                         // « »
        0x2013 | 0x2014 | 0x2212 => Some(b'-'),                // – — −
        0x2018 | 0x2019 | 0x2032 => Some(b'\''),               // ‘ ’ ′
        0x201C | 0x201D | 0x2033 => Some(b'"'),                // “ ” ″
        0x2026 => Some(b'.'),                                  // …
        0x00B7 | 0x2022 => Some(b'.'),                         // · •
        0x00B0 => Some(0xF8),                                  // °
        _ => None,
    }
}

/// Переводит байт Windows-1251 в CP866.
fn windows1251_to_cp866(byte: u8) -> Option<u8> {
    match byte {
        0x00..=0x7F => Some(byte),
        0xC0..=0xCF => Some(0x80 + (byte - 0xC0)), // А..П
        0xD0..=0xDF => Some(0x90 + (byte - 0xD0)), // Р..Я
        0xE0..=0xEF => Some(0xA0 + (byte - 0xE0)), // а..п
        0xF0..=0xFF => Some(0xE0 + (byte - 0xF0)), // р..я
        0xA8 => Some(0xF0),                        // Ё
        0xB8 => Some(0xF1),                        // ё
        0xA1 => Some(0xF6),                        // Ў
        0xA2 => Some(0xF7),                        // ў
        0xAA => Some(0xF2),                        // Є
        0xBA => Some(0xF3),                        // є
        0xAF => Some(0xF4),                        // Ї
        0xBF => Some(0xF5),                        // ї
        0xB2 => Some(0xFA),                        // І
        0xB3 => Some(0xFB),                        // і
        0x80 => Some(b' '),
        0x82 | 0x83 | 0x84 | 0x91 | 0x92 | 0x93 | 0x94 => Some(b'"'),
        0x85 => Some(b'.'),
        0x96 | 0x97 => Some(b'-'),
        0xA0 => Some(b' '),
        0xAB | 0xBB => Some(b'"'),
        0xB0 => Some(0xF8),
        0xB7 => Some(b'.'),
        _ => None,
    }
}

/// Декодер UTF-8 в CP866.
///
/// Работает потоково: многобайтный символ может прийти по частям.
/// Некорректная последовательность не теряет данные — накопленные
/// байты отдаются как готовые коды CP866.
struct Utf8Decoder {
    pending: [u8; 3],
    pending_len: usize,
    needed: usize,
}

impl Utf8Decoder {
    const fn new() -> Self {
        Self {
            pending: [0; 3],
            pending_len: 0,
            needed: 0,
        }
    }

    fn reset(&mut self) {
        self.pending_len = 0;
        self.needed = 0;
    }

    /// Принимает байт и записывает до четырёх кодов CP866 в `out`.
    fn feed(&mut self, byte: u8, out: &mut [u8; 4]) -> usize {
        if self.needed == 0 {
            return self.start(byte, out);
        }

        if byte & 0xC0 != 0x80 {
            let mut written = 0;

            for index in 0..self.pending_len {
                out[written] = self.pending[index];
                written += 1;
            }

            self.reset();
            return written + self.start(byte, &mut out[written..]);
        }

        self.pending[self.pending_len] = byte;
        self.pending_len += 1;

        if self.pending_len < self.needed {
            return 0;
        }

        let code = if self.needed == 2 {
            ((self.pending[0] as u16 & 0x1F) << 6) | (self.pending[1] as u16 & 0x3F)
        } else {
            ((self.pending[0] as u16 & 0x0F) << 12)
                | ((self.pending[1] as u16 & 0x3F) << 6)
                | (self.pending[2] as u16 & 0x3F)
        };

        self.reset();
        out[0] = unicode_to_cp866(code).unwrap_or(b'?');
        1
    }

    fn start(&mut self, byte: u8, out: &mut [u8]) -> usize {
        if byte < 0x80 {
            out[0] = byte;
            return 1;
        }

        let needed = if byte & 0xE0 == 0xC0 {
            2
        } else if byte & 0xF0 == 0xE0 {
            3
        } else {
            0
        };

        if needed == 0 {
            // Не начало UTF-8: байт уже является кодом CP866.
            out[0] = byte;
            return 1;
        }

        self.pending[0] = byte;
        self.pending_len = 1;
        self.needed = needed;
        0
    }
}

/// Определяет кодировку по BOM и `<meta charset=...>`.
///
/// HTTP-заголовки в pdesk не передаются, поэтому ориентируемся на сам
/// документ. По умолчанию считаем текст UTF-8: это самый частый случай,
/// а некорректные последовательности декодер отдаёт как CP866.
fn detect_charset(html: &[u8]) -> Charset {
    if html.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Charset::Utf8;
    }

    let limit = html.len().min(4096);

    if let Some(found) = find_ignore_case(&html[..limit], 0, b"charset") {
        let mut index = found + b"charset".len();

        while index < limit && matches!(html[index], b' ' | b'\t' | b'\r' | b'\n') {
            index += 1;
        }

        if index < limit && html[index] == b'=' {
            index += 1;

            while index < limit
                && matches!(html[index], b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'')
            {
                index += 1;
            }

            let start = index;

            while index < limit
                && !matches!(
                    html[index],
                    b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b';' | b'>'
                )
            {
                index += 1;
            }

            let value = &html[start..index];

            if eq_ignore_case(value, b"windows-1251")
                || eq_ignore_case(value, b"cp1251")
                || eq_ignore_case(value, b"win-1251")
            {
                return Charset::Windows1251;
            }
        }
    }

    Charset::Utf8
}

/// Строит поток глифов и таблицы ссылок/картинок.
struct Builder<'a> {
    out: &'a mut [u8],
    meta: &'a mut [u8],
    link_urls: &'a mut [[u8; LINK_URL_CAPACITY]; MAX_LINKS],
    link_lens: &'a mut [u16; MAX_LINKS],
    link_download: &'a mut [u8; MAX_LINKS],
    image_urls: &'a mut [[u8; IMAGE_URL_CAPACITY]; MAX_IMAGES],
    image_lens: &'a mut [u16; MAX_IMAGES],
    controls: &'a mut [u8; MAX_CONTROLS],
    control_count: usize,
    length: usize,
    link_count: usize,
    image_count: usize,
    current_link: u8,
    pending_space: bool,
    charset: Charset,
    decoder: Utf8Decoder,
    style: Style,
}

impl Builder<'_> {
    fn push_raw(&mut self, byte: u8, link: u8) {
        if self.length < self.out.len() {
            self.out[self.length] = byte;
            self.meta[self.length] = link;
            unsafe {
                (*core::ptr::addr_of_mut!(GLYPH_FG))[self.length] = self.style.fg;
                (*core::ptr::addr_of_mut!(GLYPH_BG))[self.length] = self.style.bg;
                (*core::ptr::addr_of_mut!(GLYPH_FLAGS))[self.length] = self.style.flags;
            }
            self.length += 1;
        }
    }

    /// Добавляет готовый код CP866 с учётом отложенного пробела.
    fn push_code(&mut self, byte: u8) {
        if self.pending_space && self.length > 0 && self.out[self.length - 1] != b'\n' {
            self.push_raw(b' ', NO_LINK);
        }

        self.pending_space = false;
        self.push_raw(byte, self.current_link);
    }

    /// Добавляет очередной байт исходного текста.
    fn push(&mut self, byte: u8) {
        match self.charset {
            Charset::Utf8 => {
                let mut out = [0u8; 4];
                let count = self.decoder.feed(byte, &mut out);

                for index in 0..count {
                    self.push_code(out[index]);
                }
            }
            Charset::Windows1251 => {
                let code = windows1251_to_cp866(byte).unwrap_or(b'?');
                self.push_code(code);
            }
        }
    }

    /// Добавляет символ, полученный из HTML-сущности.
    fn push_unicode(&mut self, code: u16) {
        let byte = unicode_to_cp866(code).unwrap_or(b'?');
        self.push_code(byte);
    }

    fn newline(&mut self) {
        if self.length > 0 && self.out[self.length - 1] != b'\n' {
            self.push_raw(b'\n', NO_LINK);
        }

        self.pending_space = false;
    }

    fn start_link(&mut self, url: &[u8], download: bool) {
        if self.link_count >= MAX_LINKS {
            return;
        }

        let index = self.link_count;
        let length = copy_trimmed(&mut self.link_urls[index], url);
        self.link_lens[index] = length as u16;
        self.link_download[index] = download as u8;
        self.link_count += 1;
        self.current_link = index as u8;

        if self.control_count < self.controls.len() {
            self.controls[self.control_count] = index as u8;
            self.control_count += 1;
        }
    }

    fn end_link(&mut self) {
        self.current_link = NO_LINK;
    }

    /// Вставляет поле в поток глифов как неделимое слово.
    fn field(&mut self, index: usize, width: usize, checkbox: bool) {
        if self.length > 0 {
            let previous = self.out[self.length - 1];
            if previous != b'\n' && previous != b' ' {
                self.push_raw(b' ', NO_LINK);
            }
        }

        let width = width.max(3);
        let code = FIELD_META_BASE + index as u8;
        self.push_raw(b'[', code);

        for _ in 0..width.saturating_sub(2) {
            self.push_raw(if checkbox { b'_' } else { b'_' }, code);
        }

        self.push_raw(b']', code);
        self.push_raw(b' ', NO_LINK);
        self.pending_space = false;
    }

    fn control(&mut self, code: u8) {
        if self.control_count < self.controls.len() {
            self.controls[self.control_count] = code;
            self.control_count += 1;
        }
    }

    fn image(&mut self, url: &[u8]) {
        if self.image_count >= MAX_IMAGES {
            return;
        }

        let index = self.image_count;
        let length = copy_trimmed(&mut self.image_urls[index], url);
        self.image_lens[index] = length as u16;
        self.image_count += 1;

        self.newline();
        self.push_raw(IMAGE_GLYPH, index as u8);
        self.push_raw(b'\n', NO_LINK);
        self.pending_space = false;
    }

    /// Раскладывает простую таблицу в выровненные текстовые столбцы.
    fn table(&mut self, source: &[u8]) {
        let mut cells = [[[0u8; TABLE_CELL_CAPACITY]; TABLE_MAX_COLS]; TABLE_MAX_ROWS];
        let mut lens = [[0u8; TABLE_MAX_COLS]; TABLE_MAX_ROWS];
        let mut header = [false; TABLE_MAX_ROWS];
        let mut row_count = 0usize;
        let mut column_count = 0usize;
        let mut index = 0usize;

        while index < source.len() && row_count < TABLE_MAX_ROWS {
            let Some(row_start) = find_tag_start(source, index, b"tr") else {
                break;
            };
            let Some(row_open_end) = find_tag_end(source, row_start) else {
                break;
            };

            let next_row = find_tag_start(source, row_open_end + 1, b"tr")
                .unwrap_or(source.len());
            let row_end = find_ignore_case(source, row_open_end + 1, b"</tr")
                .map(|position| position.min(next_row))
                .unwrap_or(next_row);

            let mut cell_index = 0usize;
            let mut position = row_open_end + 1;

            while position < row_end && cell_index < TABLE_MAX_COLS {
                let td = find_tag_start(source, position, b"td");
                let th = find_tag_start(source, position, b"th");
                let next_cell = match (td, th) {
                    (Some(left), Some(right)) => Some(left.min(right)),
                    (Some(position), None) | (None, Some(position)) => Some(position),
                    (None, None) => None,
                };
                let Some(cell_start) = next_cell.filter(|&start| start < row_end) else {
                    break;
                };
                let Some(cell_open_end) = find_tag_end(source, cell_start) else {
                    break;
                };

                let tag = &source[cell_start + 1..cell_open_end];
                if tag.first().map(|&byte| byte.to_ascii_lowercase()) == Some(b't')
                    && tag.get(1).map(|&byte| byte.to_ascii_lowercase()) == Some(b'h')
                {
                    header[row_count] = true;
                }

                let next_td = find_tag_start(source, cell_open_end + 1, b"td")
                    .unwrap_or(row_end);
                let next_th = find_tag_start(source, cell_open_end + 1, b"th")
                    .unwrap_or(row_end);
                let content_end = next_td.min(next_th).min(row_end);

                let length = plain_text_copy(
                    &source[cell_open_end + 1..content_end],
                    &mut cells[row_count][cell_index],
                );
                lens[row_count][cell_index] =
                    length.min(TABLE_CELL_CAPACITY) as u8;
                if length > 0 {
                    column_count = column_count.max(cell_index + 1);
                }
                cell_index += 1;
                position = content_end;
            }

            row_count += 1;
            index = row_end.saturating_add(1);
        }

        if row_count == 0 || column_count == 0 {
            return;
        }

        let mut widths = [0usize; TABLE_MAX_COLS];

        for row in 0..row_count {
            for column in 0..column_count {
                widths[column] =
                    widths[column].max(lens[row][column] as usize);
            }
        }

        for width in widths.iter_mut().take(column_count) {
            *width = (*width).max(3);
        }

        let mut total: usize =
            widths[..column_count].iter().sum::<usize>() + 3 * (column_count - 1);

        while total > TABLE_TOTAL_WIDTH {
            let mut widest = 0usize;
            for column in 1..column_count {
                if widths[column] > widths[widest] {
                    widest = column;
                }
            }
            if widths[widest] <= 3 {
                break;
            }
            widths[widest] -= 1;
            total -= 1;
        }

        for row in 0..row_count {
            self.newline();

            for column in 0..column_count {
                let length = lens[row][column] as usize;
                let shown = length.min(widths[column]);

                for &byte in &cells[row][column][..shown] {
                    self.push_raw(byte, NO_LINK);
                }
                for _ in shown..widths[column] {
                    self.push_raw(b' ', NO_LINK);
                }

                if column + 1 < column_count {
                    self.push_raw(b' ', NO_LINK);
                    self.push_raw(b'|', NO_LINK);
                    self.push_raw(b' ', NO_LINK);
                }
            }

            if row == 0 && header[0] {
                self.newline();
                for column in 0..column_count {
                    for _ in 0..widths[column] {
                        self.push_raw(b'-', NO_LINK);
                    }
                    if column + 1 < column_count {
                        self.push_raw(b'-', NO_LINK);
                        self.push_raw(b'+', NO_LINK);
                        self.push_raw(b'-', NO_LINK);
                    }
                }
            }
        }

        self.newline();
        self.pending_space = false;
    }
}

/// Обрезает пробелы и переводы строк по краям.
fn trim_ascii(mut value: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = value {
        if matches!(first, b' ' | b'\t' | b'\r' | b'\n') {
            value = rest;
        } else {
            break;
        }
    }

    while let [rest @ .., last] = value {
        if matches!(last, b' ' | b'\t' | b'\r' | b'\n') {
            value = rest;
        } else {
            break;
        }
    }

    value
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn named_color(name: &[u8]) -> Option<u32> {
    const COLORS: &[(&[u8], u32)] = &[
        (b"black", 0x000000),
        (b"white", 0xFFFFFF),
        (b"red", 0xFF0000),
        (b"green", 0x008000),
        (b"lime", 0x00FF00),
        (b"blue", 0x0000FF),
        (b"yellow", 0xFFFF00),
        (b"orange", 0xFFA500),
        (b"purple", 0x800080),
        (b"gray", 0x808080),
        (b"grey", 0x808080),
        (b"silver", 0xC0C0C0),
        (b"maroon", 0x800000),
        (b"navy", 0x000080),
        (b"teal", 0x008080),
        (b"olive", 0x808000),
        (b"aqua", 0x00FFFF),
        (b"cyan", 0x00FFFF),
        (b"fuchsia", 0xFF00FF),
        (b"magenta", 0xFF00FF),
    ];

    COLORS
        .iter()
        .find(|(candidate, _)| eq_ignore_case(candidate, name))
        .map(|(_, value)| *value)
}

/// Разбирает значение CSS-цвета: `#rgb`, `#rrggbb`, `rgb(...)` или имя.
fn parse_css_color(value: &[u8]) -> Option<u32> {
    let value = trim_ascii(value);

    if let Some(hex) = value.strip_prefix(b"#") {
        return match hex.len() {
            3 => {
                let r = hex_value(hex[0])? as u32;
                let g = hex_value(hex[1])? as u32;
                let b = hex_value(hex[2])? as u32;
                Some(((r * 17) << 16) | ((g * 17) << 8) | (b * 17))
            }
            6 => {
                let mut result = 0u32;
                for &byte in hex {
                    result = (result << 4) | hex_value(byte)? as u32;
                }
                Some(result)
            }
            _ => None,
        };
    }

    if value.len() > 4 && eq_ignore_case(&value[..3], b"rgb") {
        let open = value.iter().position(|&byte| byte == b'(')?;
        let close = value.iter().rposition(|&byte| byte == b')')?;
        let inner = &value[open + 1..close];
        let mut parts = [0u32; 3];
        let mut count = 0usize;
        for part in inner.split(|&byte| byte == b',') {
            if count >= 3 {
                return None;
            }
            let part = trim_ascii(part);
            let mut number = 0u32;
            let mut digits = 0usize;
            for &byte in part {
                if !byte.is_ascii_digit() {
                    break;
                }
                number = number.saturating_mul(10).saturating_add((byte - b'0') as u32);
                digits += 1;
            }
            if digits == 0 {
                return None;
            }
            parts[count] = number.min(255);
            count += 1;
        }
        if count == 3 {
            return Some((parts[0] << 16) | (parts[1] << 8) | parts[2]);
        }
        return None;
    }

    named_color(value)
}

/// Применяет одно CSS-объявление к стилю, если оно поддерживается.
fn apply_css_declaration(style: &mut Style, name: &[u8], value: &[u8]) {
    let value = trim_ascii(value);

    if eq_ignore_case(name, b"color") {
        if let Some(color) = parse_css_color(value) {
            style.fg = color;
        }
    } else if eq_ignore_case(name, b"background")
        || eq_ignore_case(name, b"background-color")
    {
        if let Some(color) = parse_css_color(value) {
            style.bg = color;
        }
    } else if eq_ignore_case(name, b"font-weight") {
        if eq_ignore_case(value, b"bold")
            || value == b"600"
            || value == b"700"
            || value == b"800"
            || value == b"900"
        {
            style.flags |= GLYPH_BOLD;
        }
    }
}

/// Разбирает строку объявлений `color: red; background: #fff`.
fn parse_css_declarations(style: &mut Style, declarations: &[u8]) {
    for declaration in declarations.split(|&byte| byte == b';') {
        let Some(colon) = declaration.iter().position(|&byte| byte == b':') else {
            continue;
        };
        let name = trim_ascii(&declaration[..colon]);
        let value = trim_ascii(&declaration[colon + 1..]);
        apply_css_declaration(style, name, value);
    }
}

/// Считает специфичность простого селектора.
fn selector_specificity(selector: &[u8]) -> u16 {
    let mut specificity = 0u16;

    for &byte in selector {
        match byte {
            b'#' => specificity = specificity.saturating_add(100),
            b'.' => specificity = specificity.saturating_add(10),
            _ => {}
        }
    }

    if selector
        .first()
        .map(|&byte| byte != b'.' && byte != b'#' && byte != b'*')
        .unwrap_or(false)
    {
        specificity = specificity.saturating_add(1);
    }

    specificity
}

/// Разбирает содержимое тега `<style>` в таблицу правил.
fn parse_stylesheet(css: &[u8], rules: &mut [CssRule; MAX_CSS_RULES]) -> usize {
    let mut count = 0usize;
    let mut index = 0usize;

    while index < css.len() && count < rules.len() {
        // Пропускаем комментарии и пробелы между правилами.
        if css[index..].starts_with(b"/*") {
            if let Some(end) = find_ignore_case(css, index + 2, b"*/") {
                index = end + 2;
            } else {
                break;
            }
            continue;
        }

        if matches!(css[index], b' ' | b'\t' | b'\r' | b'\n' | b';') {
            index += 1;
            continue;
        }

        let Some(open) = css[index..].iter().position(|&byte| byte == b'{') else {
            break;
        };
        let open = index + open;
        let Some(close) = css[open + 1..].iter().position(|&byte| byte == b'}') else {
            break;
        };
        let close = open + 1 + close;

        let selectors = trim_ascii(&css[index..open]);
        let declarations = &css[open + 1..close];

        for selector in selectors.split(|&byte| byte == b',') {
            if count >= rules.len() {
                break;
            }

            let selector = trim_ascii(selector);

            // Вложенные at-правила и сложные селекторы пропускаем.
            if selector.is_empty() || selector.contains(&b' ') || selector.contains(&b'>') {
                continue;
            }

            let mut rule = CssRule::EMPTY;
            let length = selector.len().min(CSS_SELECTOR_CAPACITY);
            rule.selector[..length].copy_from_slice(&selector[..length]);
            rule.selector_len = length as u8;
            rule.specificity = selector_specificity(selector);

            let mut style = Style::EMPTY;
            parse_css_declarations(&mut style, declarations);
            rule.fg = style.fg;
            rule.bg = style.bg;
            rule.flags = style.flags;

            rules[count] = rule;
            count += 1;
        }

        index = close + 1;
    }

    count
}

/// Проверяет, входит ли класс в атрибут `class`.
fn class_contains(classes: &[u8], name: &[u8]) -> bool {
    classes
        .split(|&byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        .any(|candidate| !candidate.is_empty() && candidate == name)
}

/// Сопоставляет простой селектор с тегом. Возвращает специфичность.
fn selector_matches(selector: &[u8], tag: &[u8], attributes: &[u8]) -> Option<u16> {
    let mut index = 0usize;
    let mut specificity = 0u16;

    if index < selector.len() && selector[index] != b'.' && selector[index] != b'#' {
        let start = index;
        while index < selector.len()
            && selector[index] != b'.'
            && selector[index] != b'#'
        {
            index += 1;
        }
        let name = &selector[start..index];
        if name != b"*" && !eq_ignore_case(name, tag) {
            return None;
        }
        if name != b"*" {
            specificity += 1;
        }
    }

    let classes = attribute(attributes, b"class").unwrap_or(b"");
    let id = attribute(attributes, b"id").unwrap_or(b"");

    while index < selector.len() {
        let marker = selector[index];
        if marker != b'.' && marker != b'#' {
            return None;
        }
        index += 1;
        let start = index;
        while index < selector.len()
            && selector[index] != b'.'
            && selector[index] != b'#'
        {
            index += 1;
        }
        let name = &selector[start..index];
        if name.is_empty() {
            return None;
        }

        if marker == b'.' {
            if !class_contains(classes, name) {
                return None;
            }
            specificity += 10;
        } else {
            if id != name {
                return None;
            }
            specificity += 100;
        }
    }

    Some(specificity)
}

/// Вычисляет стиль элемента с учётом наследования, CSS-правил и
/// inline-атрибута `style`.
fn style_for_element(
    parent: Style,
    tag: &[u8],
    attributes: &[u8],
    rules: &[CssRule],
    rule_count: usize,
) -> Style {
    let mut style = parent;
    let mut best_fg = 0u16;
    let mut best_bg = 0u16;
    let mut best_flags = 0u16;

    for rule in &rules[..rule_count] {
        let Some(specificity) = selector_matches(rule.selector(), tag, attributes) else {
            continue;
        };
        let specificity = specificity.max(rule.specificity);

        if rule.fg != COLOR_INHERIT && specificity >= best_fg {
            style.fg = rule.fg;
            best_fg = specificity;
        }
        if rule.bg != COLOR_INHERIT && specificity >= best_bg {
            style.bg = rule.bg;
            best_bg = specificity;
        }
        if rule.flags != 0 && specificity >= best_flags {
            style.flags |= rule.flags;
            best_flags = specificity;
        }
    }

    // Стандартные стили для тегов, которые встречаются почти на каждой
    // странице даже без собственного CSS.
    if eq_ignore_case(tag, b"body") || eq_ignore_case(tag, b"html") {
        if style.fg == COLOR_INHERIT {
            style.fg = TEXT_COLOR;
        }
        if style.bg == COLOR_INHERIT {
            style.bg = WINDOW_COLOR;
        }
    }

    if matches!(
        tag,
        b"b" | b"strong" | b"th" | b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6"
    ) {
        style.flags |= GLYPH_BOLD;
    }

    if let Some(value) = attribute(attributes, b"style") {
        let mut inline = Style::EMPTY;
        parse_css_declarations(&mut inline, value);

        if inline.fg != COLOR_INHERIT {
            style.fg = inline.fg;
        }
        if inline.bg != COLOR_INHERIT {
            style.bg = inline.bg;
        }
        if inline.flags != 0 {
            style.flags |= inline.flags;
        }
    }

    style
}

/// Теги, которые не имеют закрывающей пары и не должны попадать в
/// стек стилей.
fn void_tag(name: &[u8]) -> bool {
    matches!(
        name,
        b"br" | b"hr"
            | b"img"
            | b"input"
            | b"meta"
            | b"link"
            | b"area"
            | b"base"
            | b"col"
            | b"embed"
            | b"param"
            | b"source"
            | b"track"
            | b"wbr"
    )
}

/// Разбирает положительное число из атрибута.
fn attribute_number(attributes: &[u8], name: &[u8]) -> Option<usize> {
    let value = attribute(attributes, name)?;
    let mut number = 0usize;
    let mut digits = 0usize;

    for &byte in value {
        if !byte.is_ascii_digit() {
            break;
        }

        number = number.saturating_mul(10).saturating_add((byte - b'0') as usize);
        digits += 1;
    }

    if digits == 0 { None } else { Some(number) }
}

/// Добавляет форму и разрешает её action относительно страницы.
fn add_form(
    forms: &mut [FormDef; MAX_FORMS],
    count: &mut usize,
    base: &[u8],
    attributes: &[u8],
) -> u8 {
    if *count >= MAX_FORMS {
        return NO_FORM;
    }

    let index = *count;
    let mut form = FormDef::EMPTY;
    let action = attribute(attributes, b"action").unwrap_or(base);

    if let Some(length) = resolve_url(base, action, &mut form.action) {
        form.action_len = length as u16;
    } else {
        let length = copy_trimmed(&mut form.action, base);
        form.action_len = length as u16;
    }

    form.post = attribute(attributes, b"method")
        .map(|method| eq_ignore_case(method, b"post"))
        .unwrap_or(false);

    forms[index] = form;
    *count += 1;
    index as u8
}

/// Добавляет поле формы в таблицу.
fn add_field(
    fields: &mut [Field; MAX_FIELDS],
    count: &mut usize,
    name: &[u8],
    value: &[u8],
    placeholder: &[u8],
    form: u8,
    kind: u8,
    width: usize,
    checked: bool,
) -> Option<usize> {
    if *count >= MAX_FIELDS {
        return None;
    }

    let index = *count;
    let mut field = Field::EMPTY;

    for (slot, source) in field.name.iter_mut().zip(name.iter()) {
        *slot = *source;
        field.name_len += 1;
    }

    for (slot, source) in field.value.iter_mut().zip(value.iter()) {
        *slot = *source;
        field.value_len += 1;
    }

    for (slot, source) in field.placeholder.iter_mut().zip(placeholder.iter()) {
        *slot = *source;
        field.placeholder_len += 1;
    }

    field.form = form;
    field.kind = kind;
    field.width = width.min(255) as u8;
    field.checked = checked as u8;
    fields[index] = field;
    *count += 1;
    Some(index)
}

/// Разбирает HTML и возвращает длину документа и число элементов.
fn parse_document(
    base: &[u8],
    html: &[u8],
    fields: &mut [Field; MAX_FIELDS],
    forms: &mut [FormDef; MAX_FORMS],
    controls: &mut [u8; MAX_CONTROLS],
) -> Parsed {
    let out = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(GLYPHS) as *mut u8,
            PAGE_CAPACITY,
        )
    };
    let meta = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(META) as *mut u8,
            PAGE_CAPACITY,
        )
    };
    let link_urls = unsafe { &mut *core::ptr::addr_of_mut!(LINK_URLS) };
    let link_lens = unsafe { &mut *core::ptr::addr_of_mut!(LINK_URL_LENS) };
    let link_download = unsafe { &mut *core::ptr::addr_of_mut!(LINK_DOWNLOAD) };
    let image_urls = unsafe { &mut *core::ptr::addr_of_mut!(IMAGE_URLS) };
    let image_lens = unsafe { &mut *core::ptr::addr_of_mut!(IMAGE_URL_LENS) };

    let mut field_count = 0usize;
    let mut form_count = 0usize;
    let mut current_form = NO_FORM;
    let mut rules = [CssRule::EMPTY; MAX_CSS_RULES];
    let mut rule_count = 0usize;
    let mut style_stack = [Style::EMPTY; MAX_STYLE_DEPTH];
    let mut style_depth = 0usize;

    let mut builder = Builder {
        out,
        meta,
        link_urls,
        link_lens,
        link_download,
        image_urls,
        image_lens,
        controls,
        control_count: 0,
        length: 0,
        link_count: 0,
        image_count: 0,
        current_link: NO_LINK,
        pending_space: false,
        charset: detect_charset(html),
        decoder: Utf8Decoder::new(),
        style: Style::EMPTY,
    };

    // BOM не является текстом страницы: пропускаем его, иначе он
    // превратится в знак вопроса.
    let mut index = if html.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };

    while index < html.len() && builder.length < builder.out.len() {
        let byte = html[index];

        if byte == b'<' {
            let Some(end) = find_tag_end(html, index) else {
                break;
            };

            let tag = &html[index + 1..end];
            let closing = tag.first() == Some(&b'/');
            let body = if closing { &tag[1..] } else { tag };
            let name_end = body
                .iter()
                .position(|&b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/'))
                .unwrap_or(body.len());
            let name = &body[..name_end];
            let attributes = &body[name_end..];

            if !closing && eq_ignore_case(name, b"style") {
                if let Some(found) = find_ignore_case(html, end + 1, b"</style") {
                    let after = html[found..]
                        .iter()
                        .position(|&b| b == b'>')
                        .map(|offset| found + offset + 1)
                        .unwrap_or(html.len());
                    rule_count = parse_stylesheet(
                        &html[end + 1..found],
                        &mut rules,
                    );
                    index = after;
                } else {
                    break;
                }
                continue;
            }

            if !closing && eq_ignore_case(name, b"script") {
                if let Some(found) = find_ignore_case(html, end + 1, b"</script") {
                    index = html[found..]
                        .iter()
                        .position(|&b| b == b'>')
                        .map(|offset| found + offset + 1)
                        .unwrap_or(html.len());
                } else {
                    break;
                }

                continue;
            }

            if !closing && eq_ignore_case(name, b"table") {
                if let Some(found) = find_ignore_case(html, end + 1, b"</table") {
                    let after = html[found..]
                        .iter()
                        .position(|&b| b == b'>')
                        .map(|offset| found + offset + 1)
                        .unwrap_or(html.len());
                    builder.table(&html[end + 1..found]);
                    index = after;
                } else {
                    break;
                }
                continue;
            }

            let previous_style = builder.style;
            let restore_style = !closing && void_tag(name);

            if closing {
                if !void_tag(name) && style_depth > 0 {
                    style_depth -= 1;
                    builder.style = style_stack[style_depth];
                }
            } else {
                let style = style_for_element(
                    builder.style,
                    name,
                    attributes,
                    &rules,
                    rule_count,
                );

                if !void_tag(name) {
                    if style_depth < MAX_STYLE_DEPTH {
                        style_stack[style_depth] = builder.style;
                        style_depth += 1;
                    }
                    builder.style = style;
                } else {
                    builder.style = style;
                }
            }

            if eq_ignore_case(name, b"a") {
                if closing {
                    builder.end_link();
                } else if let Some(href) = attribute(attributes, b"href") {
                    let mut scratch = [0u8; IMAGE_URL_CAPACITY];

                    if let Some(length) = resolve_url(base, href, &mut scratch) {
                        if length > 0 {
                            let download = has_attribute(attributes, b"download");
                            builder.start_link(&scratch[..length], download);
                        }
                    }
                }
            } else if eq_ignore_case(name, b"form") {
                builder.newline();

                if closing {
                    current_form = NO_FORM;
                } else {
                    current_form = add_form(forms, &mut form_count, base, attributes);
                }
            } else if !closing && eq_ignore_case(name, b"input") {
                let type_name = attribute(attributes, b"type").unwrap_or(b"text");
                let name_value = attribute(attributes, b"name").unwrap_or(b"");
                let value = attribute(attributes, b"value").unwrap_or(b"");
                let placeholder = attribute(attributes, b"placeholder").unwrap_or(b"");
                let (kind, width, checked, visible) = if eq_ignore_case(type_name, b"hidden") {
                    (FIELD_HIDDEN, 0usize, false, false)
                } else if eq_ignore_case(type_name, b"password") {
                    let size = attribute_number(attributes, b"size").unwrap_or(20);
                    (FIELD_PASSWORD, size.clamp(6, 56) + 2, false, true)
                } else if eq_ignore_case(type_name, b"checkbox") {
                    (FIELD_CHECKBOX, 3usize, has_attribute(attributes, b"checked"), true)
                } else if eq_ignore_case(type_name, b"radio") {
                    (FIELD_CHECKBOX, 3usize, has_attribute(attributes, b"checked"), true)
                } else if eq_ignore_case(type_name, b"submit")
                    || eq_ignore_case(type_name, b"image")
                {
                    let label = if value.is_empty() {
                        tr(Text::BrowserSubmit)
                    } else {
                        value
                    };
                    ((FIELD_SUBMIT), label.len().clamp(6, 36) + 4, false, true)
                } else if eq_ignore_case(type_name, b"reset") {
                    let label = if value.is_empty() {
                        tr(Text::BrowserReset)
                    } else {
                        value
                    };
                    ((FIELD_RESET), label.len().clamp(6, 36) + 4, false, true)
                } else if eq_ignore_case(type_name, b"button") {
                    (FIELD_RESET, 0usize, false, false)
                } else {
                    let size = attribute_number(attributes, b"size").unwrap_or(20);
                    (FIELD_TEXT, size.clamp(6, 56) + 2, false, true)
                };

                if visible && width > 0 {
                    let label = if kind == FIELD_SUBMIT || kind == FIELD_RESET {
                        if value.is_empty() {
                            if kind == FIELD_SUBMIT {
                                tr(Text::BrowserSubmit)
                            } else {
                                tr(Text::BrowserReset)
                            }
                        } else {
                            value
                        }
                    } else {
                        value
                    };

                    if let Some(index) = add_field(
                        fields,
                        &mut field_count,
                        name_value,
                        label,
                        placeholder,
                        current_form,
                        kind,
                        width,
                        checked,
                    ) {
                        let field_width = fields[index].width as usize;
                        builder.control(FIELD_META_BASE + index as u8);
                        builder.field(index, field_width, kind == FIELD_CHECKBOX);
                    }
                } else if kind == FIELD_HIDDEN {
                    let _ = add_field(
                        fields,
                        &mut field_count,
                        name_value,
                        value,
                        b"",
                        current_form,
                        kind,
                        width,
                        checked,
                    );
                }
            } else if !closing && eq_ignore_case(name, b"textarea") {
                let mut close = None;

                if let Some(found) = find_ignore_case(html, end + 1, b"</textarea") {
                    close = html[found..]
                        .iter()
                        .position(|&b| b == b'>')
                        .map(|offset| (found, found + offset + 1));
                }

                let (inner, after) = match close {
                    Some((start, after)) => (&html[end + 1..start], after),
                    None => (&html[end + 1..], html.len()),
                };
                let mut value = [0u8; FIELD_VALUE_CAPACITY];
                let length = copy_trimmed(&mut value, inner);
                let placeholder = attribute(attributes, b"placeholder").unwrap_or(b"");
                let name_value = attribute(attributes, b"name").unwrap_or(b"");
                let cols = attribute_number(attributes, b"cols").unwrap_or(40);
                let width = cols.clamp(6, 56) + 2;

                if let Some(index) = add_field(
                    fields,
                    &mut field_count,
                    name_value,
                    &value[..length],
                    placeholder,
                    current_form,
                    FIELD_TEXT,
                    width,
                    false,
                ) {
                    builder.control(FIELD_META_BASE + index as u8);
                    builder.field(index, width, false);
                }

                index = after;
                continue;
            } else if !closing && eq_ignore_case(name, b"button") {
                let mut close = None;

                if let Some(found) = find_ignore_case(html, end + 1, b"</button") {
                    close = html[found..]
                        .iter()
                        .position(|&b| b == b'>')
                        .map(|offset| (found, found + offset + 1));
                }

                let (inner, after) = match close {
                    Some((start, after)) => (&html[end + 1..start], after),
                    None => (&html[end + 1..], html.len()),
                };
                let mut label = [0u8; FIELD_VALUE_CAPACITY];
                let label_len = plain_text_copy(inner, &mut label);
                let name_value = attribute(attributes, b"name").unwrap_or(b"");
                let kind_attr = attribute(attributes, b"type").unwrap_or(b"submit");
                let kind = if eq_ignore_case(kind_attr, b"reset") {
                    FIELD_RESET
                } else if eq_ignore_case(kind_attr, b"submit") {
                    FIELD_SUBMIT
                } else {
                    FIELD_HIDDEN
                };

                if kind != FIELD_HIDDEN {
                    let width = label_len.clamp(6, 36) + 4;

                    if let Some(index) = add_field(
                        fields,
                        &mut field_count,
                        name_value,
                        &label[..label_len],
                        b"",
                        current_form,
                        kind,
                        width,
                        false,
                    ) {
                        builder.control(FIELD_META_BASE + index as u8);
                        builder.field(index, width, false);
                    }
                }

                index = after;
                continue;
            } else if !closing && eq_ignore_case(name, b"img") {
                if let Some(source) = attribute(attributes, b"src") {
                    let mut scratch = [0u8; IMAGE_URL_CAPACITY];

                    if let Some(length) = resolve_url(base, source, &mut scratch) {
                        if length > 0 {
                            builder.image(&scratch[..length]);
                        }
                    }
                }
            } else if block_tag(name) {
                builder.newline();
            }

            if restore_style {
                builder.style = previous_style;
            }

            index = end + 1;
            continue;
        }

        if matches!(byte, b'\n' | b'\r' | b'\t' | b' ') {
            builder.pending_space = true;
            index += 1;
            continue;
        }

        if byte == b'&' {
            if let Some((decoded, consumed)) = decode_entity(&html[index..]) {
                builder.push_unicode(decoded);
                index += consumed;
                continue;
            }
        }

        if byte < 0x20 {
            builder.pending_space = true;
            index += 1;
            continue;
        }

        builder.push(byte);
        index += 1;
    }

    Parsed {
        length: builder.length,
        links: builder.link_count as u8,
        images: builder.image_count as u8,
        field_count: field_count as u8,
        form_count: form_count as u8,
        control_count: builder.control_count as u8,
    }
}

fn eq_ignore_case(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
}

fn find_ignore_case(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() || from >= haystack.len() {
        return None;
    }

    let last = haystack.len() - needle.len();

    for index in from..=last {
        if eq_ignore_case(&haystack[index..index + needle.len()], needle) {
            return Some(index);
        }
    }

    None
}

/// Находит `>` за пределами кавычек.
fn find_tag_end(html: &[u8], start: usize) -> Option<usize> {
    let mut quote = 0u8;
    let mut index = start + 1;

    while index < html.len() {
        let byte = html[index];

        if quote == 0 {
            if byte == b'"' || byte == b'\'' {
                quote = byte;
            } else if byte == b'>' {
                return Some(index);
            }
        } else if byte == quote {
            quote = 0;
        }

        index += 1;
    }

    None
}

/// Ищет начало открывающего тега `<name ...>` начиная с `from`,
/// пропуская закрывающие теги. Граница имени проверяется, чтобы `<tr`
/// не совпал с `<track>`.
fn find_tag_start(html: &[u8], from: usize, name: &[u8]) -> Option<usize> {
    let mut index = from;

    while index + 1 + name.len() < html.len() {
        let found = find_ignore_case(html, index, b"<")?;

        if html[found + 1..].starts_with(b"/") {
            index = found + 2;
            continue;
        }

        if found + 1 + name.len() > html.len() {
            return None;
        }

        if eq_ignore_case(&html[found + 1..found + 1 + name.len()], name) {
            let next = html.get(found + 1 + name.len()).copied();
            if matches!(
                next,
                Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')
            ) {
                return Some(found);
            }
        }

        index = found + 1;
    }

    None
}

fn block_tag(name: &[u8]) -> bool {
    matches!(
        name,
        b"p" | b"div"
            | b"br"
            | b"tr"
            | b"li"
            | b"ul"
            | b"ol"
            | b"table"
            | b"section"
            | b"article"
            | b"header"
            | b"footer"
            | b"h1"
            | b"h2"
            | b"h3"
            | b"h4"
            | b"h5"
            | b"h6"
    )
}

/// Ищет значение атрибута в хвосте тега.
fn attribute<'a>(attributes: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut index = 0usize;

    while index < attributes.len() {
        while index < attributes.len()
            && matches!(attributes[index], b' ' | b'\t' | b'\r' | b'\n' | b'/')
        {
            index += 1;
        }

        if index >= attributes.len() {
            break;
        }

        let start = index;

        while index < attributes.len()
            && !matches!(
                attributes[index],
                b'=' | b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'
            )
        {
            index += 1;
        }

        let attribute_name = &attributes[start..index];

        while index < attributes.len()
            && matches!(attributes[index], b' ' | b'\t' | b'\r' | b'\n')
        {
            index += 1;
        }

        if index >= attributes.len() || attributes[index] != b'=' {
            continue;
        }

        index += 1;

        while index < attributes.len()
            && matches!(attributes[index], b' ' | b'\t' | b'\r' | b'\n')
        {
            index += 1;
        }

        let value = if index < attributes.len()
            && (attributes[index] == b'"' || attributes[index] == b'\'')
        {
            let quote = attributes[index];
            index += 1;
            let start = index;

            while index < attributes.len() && attributes[index] != quote {
                index += 1;
            }

            let value = &attributes[start..index];

            if index < attributes.len() {
                index += 1;
            }

            value
        } else {
            let start = index;

            while index < attributes.len()
                && !matches!(attributes[index], b' ' | b'\t' | b'\r' | b'\n' | b'>')
            {
                index += 1;
            }

            &attributes[start..index]
        };

        if eq_ignore_case(attribute_name, name) {
            return Some(value);
        }
    }

    None
}

/// Проверяет наличие атрибута-флага (`download`, `checked` и т. п.).
fn has_attribute(attributes: &[u8], name: &[u8]) -> bool {
    let mut index = 0usize;

    while index < attributes.len() {
        while index < attributes.len()
            && matches!(attributes[index], b' ' | b'\t' | b'\r' | b'\n' | b'/')
        {
            index += 1;
        }

        let start = index;

        while index < attributes.len()
            && !matches!(
                attributes[index],
                b'=' | b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'
            )
        {
            index += 1;
        }

        if start == index {
            index += 1;
            continue;
        }

        if eq_ignore_case(&attributes[start..index], name) {
            return true;
        }

        while index < attributes.len() && attributes[index] != b' ' && attributes[index] != b'\t'
            && attributes[index] != b'\r' && attributes[index] != b'\n'
        {
            index += 1;
        }
    }

    false
}

/// Копирует видимый текст фрагмента HTML без тегов.
fn plain_text_copy(source: &[u8], out: &mut [u8]) -> usize {
    let mut input = 0usize;
    let mut length = 0usize;
    let mut space = false;

    while input < source.len() {
        let byte = source[input];

        if byte == b'<' {
            match find_tag_end(source, input) {
                Some(end) => {
                    input = end + 1;
                    continue;
                }
                None => break,
            }
        }

        if matches!(byte, b'\n' | b'\r' | b'\t' | b' ') {
            space = length > 0;
            input += 1;
            continue;
        }

        let mut code = byte;

        if byte == b'&' {
            if let Some((decoded, consumed)) = decode_entity(&source[input..]) {
                code = unicode_to_cp866(decoded).unwrap_or(b'?');
                input += consumed;

                if space && length < out.len() {
                    out[length] = b' ';
                    length += 1;
                }
                space = false;

                if length < out.len() {
                    out[length] = code;
                    length += 1;
                }

                continue;
            }
        }

        if code < 0x20 {
            input += 1;
            continue;
        }

        if space && length < out.len() {
            out[length] = b' ';
            length += 1;
        }
        space = false;

        if length < out.len() {
            out[length] = code;
            length += 1;
        }

        input += 1;
    }

    length
}

fn push_byte(buffer: &mut [u8], length: usize, byte: u8) -> usize {
    if length < buffer.len() {
        buffer[length] = byte;
        length + 1
    } else {
        length
    }
}

/// Процентное кодирование для `application/x-www-form-urlencoded`.
fn url_encode(out: &mut [u8], mut length: usize, bytes: &[u8]) -> usize {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            length = push_byte(out, length, byte);
        } else if byte == b' ' {
            length = push_byte(out, length, b'+');
        } else {
            length = push_byte(out, length, b'%');
            length = push_byte(out, length, HEX[(byte >> 4) as usize]);
            length = push_byte(out, length, HEX[(byte & 0x0f) as usize]);
        }
    }

    length
}

fn hex_nibble(byte: u8) -> Option<usize> {
    match byte {
        b'0'..=b'9' => Some((byte - b'0') as usize),
        b'a'..=b'f' => Some((byte - b'a' + 10) as usize),
        b'A'..=b'F' => Some((byte - b'A' + 10) as usize),
        _ => None,
    }
}

fn is_download_url(url: &[u8]) -> bool {
    let end = url
        .iter()
        .position(|&byte| byte == b'?' || byte == b'#')
        .unwrap_or(url.len());
    let url = &url[..end];
    let name = match url.iter().rposition(|&byte| byte == b'/') {
        Some(index) => &url[index + 1..],
        None => url,
    };
    let Some(dot) = name.iter().rposition(|&byte| byte == b'.') else {
        return false;
    };
    let extension = &name[dot + 1..];

    const EXTENSIONS: [&[u8]; 24] = [
        b"zip", b"7z", b"rar", b"gz", b"bz2", b"xz", b"tar", b"iso", b"img", b"bin", b"elf",
        b"mp3", b"ogg", b"wav", b"flac", b"mp4", b"avi", b"mkv", b"pdf", b"png", b"jpg",
        b"jpeg", b"gif", b"bmp",
    ];

    EXTENSIONS
        .iter()
        .any(|candidate| eq_ignore_case(extension, candidate))
}

/// Извлекает имя файла из URL и очищает его от недопустимых символов.
fn download_name(url: &[u8], out: &mut [u8]) -> usize {
    let end = url
        .iter()
        .position(|&byte| byte == b'?' || byte == b'#')
        .unwrap_or(url.len());
    let url = &url[..end];
    let mut name = match url.iter().rposition(|&byte| byte == b'/') {
        Some(index) => &url[index + 1..],
        None => url,
    };

    if name.is_empty() {
        name = b"download";
    }

    let mut length = 0usize;
    let mut index = 0usize;

    while index < name.len() && length < out.len() {
        let byte = name[index];

        if byte == b'%' && index + 2 < name.len() {
            if let (Some(high), Some(low)) =
                (hex_nibble(name[index + 1]), hex_nibble(name[index + 2]))
            {
                let decoded = (high * 16 + low) as u8;

                if decoded >= 0x20 && !matches!(decoded, b'/' | b'\\' | b':') {
                    out[length] = decoded;
                    length += 1;
                }

                index += 3;
                continue;
            }
        }

        if byte >= 0x20 && !matches!(byte, b'/' | b'\\' | b':') {
            out[length] = byte;
            length += 1;
        }

        index += 1;
    }

    if length == 0 {
        let fallback = b"download";
        let copy = fallback.len().min(out.len());
        out[..copy].copy_from_slice(&fallback[..copy]);
        return copy;
    }

    length
}

/// Декодирует HTML-сущность в начале `source` (`&...;`).
fn decode_entity(source: &[u8]) -> Option<(u16, usize)> {
    let limit = source.len().min(12);
    let end = source[..limit].iter().position(|&b| b == b';')?;
    let entity = &source[1..end];

    let decoded = if eq_ignore_case(entity, b"amp") {
        b'&' as u16
    } else if eq_ignore_case(entity, b"lt") {
        b'<' as u16
    } else if eq_ignore_case(entity, b"gt") {
        b'>' as u16
    } else if eq_ignore_case(entity, b"quot") {
        b'"' as u16
    } else if eq_ignore_case(entity, b"apos") || entity == b"#39" {
        b'\'' as u16
    } else if eq_ignore_case(entity, b"nbsp") {
        b' ' as u16
    } else if eq_ignore_case(entity, b"ndash") || eq_ignore_case(entity, b"mdash") {
        b'-' as u16
    } else if eq_ignore_case(entity, b"laquo") || eq_ignore_case(entity, b"raquo") {
        b'"' as u16
    } else if entity.first() == Some(&b'#') {
        let digits = if entity.get(1) == Some(&b'x') || entity.get(1) == Some(&b'X') {
            u32::from_str_radix(core::str::from_utf8(&entity[2..]).unwrap_or(""), 16).ok()
        } else {
            core::str::from_utf8(&entity[1..])
                .ok()
                .and_then(|text| text.parse::<u32>().ok())
        };

        match digits.filter(|&code| (32..0x10000).contains(&code)) {
            Some(code) => code as u16,
            None => return None,
        }
    } else {
        return None;
    };

    Some((decoded, end + 1))
}

/// Копирует строку, обрезая пробелы и декодируя `&amp;` и подобное.
fn copy_trimmed(out: &mut [u8], source: &[u8]) -> usize {
    let mut length = 0usize;
    let mut index = 0usize;

    while index < source.len() && matches!(source[index], b' ' | b'\t' | b'\r' | b'\n') {
        index += 1;
    }

    while index < source.len() && length < out.len() {
        let byte = source[index];

        if byte == b'&' {
            if let Some((decoded, consumed)) = decode_entity(&source[index..]) {
                // В адресах оставляем только ASCII: для путей и параметров
                // этого достаточно, а не-ASCII лучше не трогать.
                if decoded < 0x80 {
                    out[length] = decoded as u8;
                    length += 1;
                    index += consumed;
                    continue;
                }
            }
        }

        out[length] = byte;
        length += 1;
        index += 1;
    }

    while length > 0 && matches!(out[length - 1], b' ' | b'\t' | b'\r' | b'\n') {
        length -= 1;
    }

    length
}

// ---------------------------------------------------------------------------
// Адреса
// ---------------------------------------------------------------------------

/// Позиция двоеточия схемы, если адрес начинается со схемы.
///
/// `host:8080/path` схемой не считается: после двоеточия идёт цифра.
fn scheme_end(url: &[u8]) -> Option<usize> {
    let colon = url.iter().position(|&b| b == b':')?;

    if colon == 0 || !url[0].is_ascii_alphabetic() {
        return None;
    }

    if !url[..colon]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }

    if url.get(colon + 1).map_or(false, |byte| byte.is_ascii_digit()) {
        return None;
    }

    Some(colon)
}

fn supported_url(url: &[u8]) -> bool {
    match scheme_end(url) {
        None => true,
        Some(end) => eq_ignore_case(&url[..end], b"http") || eq_ignore_case(&url[..end], b"https"),
    }
}

/// Приводит относительную ссылку к абсолютной.
fn resolve_url(base: &[u8], reference: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut decoded = [0u8; IMAGE_URL_CAPACITY];
    let length = copy_trimmed(&mut decoded, reference);
    let reference = &decoded[..length];

    if reference.is_empty() {
        return None;
    }

    if scheme_end(reference).is_some() {
        return Some(copy_trimmed(out, reference));
    }

    let mut start = 0usize;

    while reference[start..].starts_with(b"./") {
        start += 2;
    }

    let mut parents = 0usize;

    while reference[start..].starts_with(b"../") {
        start += 3;
        parents += 1;
    }

    let reference = &reference[start..];
    let scheme_length = scheme_end(base).map(|end| end + 1).unwrap_or(0);

    // Схема и authority базового адреса.
    let authority_start = if scheme_length > 0 {
        if base.get(scheme_length..scheme_length + 2) == Some(b"//") {
            scheme_length + 2
        } else {
            scheme_length
        }
    } else {
        0
    };

    let mut authority_end = authority_start;

    while authority_end < base.len() && !matches!(base[authority_end], b'/' | b'?' | b'#') {
        authority_end += 1;
    }

    // Ссылка на тот же документ.
    if reference.first() == Some(&b'#') || reference.first() == Some(&b'?') {
        let keep = if reference[0] == b'#' {
            base.iter().position(|&b| b == b'#').unwrap_or(base.len())
        } else {
            base.iter()
                .position(|&b| b == b'?' || b == b'#')
                .unwrap_or(base.len())
        };

        let head = keep.min(out.len());
        out[..head].copy_from_slice(&base[..head]);
        let mut used = head;

        if reference[0] == b'?' {
            let copy = reference.len().min(out.len() - used);
            out[used..used + copy].copy_from_slice(&reference[..copy]);
            used += copy;
        }

        return Some(used);
    }

    let mut used;

    if reference.starts_with(b"//") {
        if scheme_length > 0 {
            used = scheme_length.min(out.len());
            out[..used].copy_from_slice(&base[..used]);
        } else {
            let prefix = b"http:";
            used = prefix.len();
            out[..used].copy_from_slice(prefix);
        }

        let copy = reference.len().min(out.len() - used);
        out[used..used + copy].copy_from_slice(&reference[..copy]);
        return Some(used + copy);
    }

    if reference.first() == Some(&b'/') {
        used = authority_end.min(out.len());
        out[..used].copy_from_slice(&base[..used]);

        if scheme_length == 0 {
            // Базовый адрес без схемы: добавляем http://.
            out.copy_within(0..used, 7);
            out[..7].copy_from_slice(b"http://");
            used += 7;
        }
    } else {
        let mut directory_end = base.len();

        while directory_end > 0 && base[directory_end - 1] != b'/' {
            directory_end -= 1;
        }

        // У базового адреса может не быть пути после хоста
        // (`http://example.com`): тогда относительная ссылка идёт от корня.
        if directory_end <= authority_end {
            used = authority_end.min(out.len());
            out[..used].copy_from_slice(&base[..used]);

            if out.get(used.saturating_sub(1)) != Some(&b'/') && used < out.len() {
                out[used] = b'/';
                used += 1;
            }
        } else {
            used = directory_end.min(out.len());
            out[..used].copy_from_slice(&base[..used]);
        }

        // Поднимаемся по "../" на столько каталогов, сколько нужно.
        for _ in 0..parents {
            if used <= authority_end + 1 {
                break;
            }

            used -= 1; // завершающий '/'

            while used > authority_end + 1 && out[used - 1] != b'/' {
                used -= 1;
            }
        }

        if used <= authority_end {
            used = authority_end.min(out.len());
            out[..used].copy_from_slice(&base[..used]);

            if out.get(used.saturating_sub(1)) != Some(&b'/') && used < out.len() {
                out[used] = b'/';
                used += 1;
            }
        }
    }

    let copy = reference.len().min(out.len() - used);
    out[used..used + copy].copy_from_slice(&reference[..copy]);
    Some(used + copy)
}
