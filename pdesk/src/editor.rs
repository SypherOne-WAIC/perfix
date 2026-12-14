// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! GUI-редактор `tedit` в стиле «Блокнота» Windows.
//!
//! Окно повторяет привычный вид: строка меню, белое поле текста, строка
//! состояния и вертикальная полоса прокрутки. Горячие клавиши:
//! Ctrl+O — сохранить, Ctrl+S — сохранить как, Ctrl+W — выйти,
//! Ctrl+C/Ctrl+X/Ctrl+V — копировать/вырезать/вставить строку через
//! общий буфер обмена, Ctrl+Z/Ctrl+Y — отменить/повторить, Ctrl+F/Ctrl+R —
//! поиск/замена, Ctrl+G — подсказка.

use crate::clipboard;
use crate::locale::{backend_message, tr, Text};
use crate::window::Rect;
use crate::{push_decimal, push_text, Key, Platform};

/// Ширина клиентской области окна.
pub const CONTENT_WIDTH: i32 = 732;
/// Высота клиентской области окна.
pub const CONTENT_HEIGHT: i32 = 556;

/// Максимальный размер редактируемого текста (как в консольном tedit).
///
/// 64 КиБ хватает для полного текста GNU GPL v3.0 (около 35 КБ) и
/// оставляет место для правок. Буфер редактора хранится в [`Editor`],
/// поэтому файл не приходится копировать через промежуточный массив.
pub const MAX_TEXT: usize = 65536;
/// Ёмкость абсолютного пути к файлу.
pub const PATH_CAPACITY: usize = 512;

const STATUS_CAPACITY: usize = 160;
/// Максимальная длина строки поиска/замены.
const QUERY_CAPACITY: usize = 128;
/// Глубина истории отмены (шагов).
const UNDO_ENTRIES: usize = 64;

const CHAR_WIDTH: i32 = 8;
const CHAR_HEIGHT: i32 = 16;

const MENU_HEIGHT: i32 = 22;
const STATUS_HEIGHT: i32 = 22;
const TEXT_LEFT: i32 = 8;
const TEXT_RIGHT: i32 = 8;
const SCROLLBAR_WIDTH: i32 = 12;
const TEXT_TOP: i32 = MENU_HEIGHT;

/// Сколько знакомест текста помещается по горизонтали.
pub const COLUMNS: usize =
    ((CONTENT_WIDTH - TEXT_LEFT - TEXT_RIGHT - SCROLLBAR_WIDTH) / CHAR_WIDTH) as usize;
/// Сколько строк текста помещается по вертикали.
pub const ROWS: usize =
    ((CONTENT_HEIGHT - MENU_HEIGHT - STATUS_HEIGHT) / CHAR_HEIGHT) as usize;

const PAPER: u32 = 0x00ffffff;
const INK: u32 = 0x00000000;
const MENU_BG: u32 = 0x00f0f0f0;
const MENU_TEXT: u32 = 0x00202020;
const MENU_BORDER: u32 = 0x00c8c8c8;
const STATUS_BG: u32 = 0x00f0f0f0;
const STATUS_TEXT: u32 = 0x00404040;
const STATUS_ERROR: u32 = 0x00b00000;
const SCROLL_TRACK: u32 = 0x00f0f0f0;
const SCROLL_THUMB: u32 = 0x00b8b8b8;

/// Режим работы редактора.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Edit,
    /// Ctrl+W при несохранённых изменениях: ждём Y/N/Ctrl+C.
    ConfirmExit,
    /// Save As: ввод пути к новому файлу.
    SaveAs,
    /// Поиск: ввод строки.
    Search,
    /// Замена: ввод искомой строки.
    ReplaceSearch,
    /// Замена: ввод строки замены.
    ReplaceWith,
    /// Замена: подтверждение Y/N/A для текущего совпадения.
    ReplaceConfirm,
}

/// Открытое выпадающее меню строки меню.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    File,
    Edit,
    Format,
    View,
    Help,
}

/// Пункты строки меню: меню, подпись и смещение от левого края области.
const MENU_BUTTONS: [(Menu, Text); 5] = [
    (Menu::File, Text::EditFile),
    (Menu::Edit, Text::EditEdit),
    (Menu::Format, Text::EditFormat),
    (Menu::View, Text::EditView),
    (Menu::Help, Text::EditHelp),
];

const MENU_BUTTON_PAD: i32 = 6;
/// Промежуток между кнопками строки меню.
const MENU_BUTTON_GAP: i32 = 4;
/// Отступ первой кнопки от левого края.
const MENU_BUTTON_LEFT: i32 = 8;

/// Кнопки меню с учётом длины перевода: подписи не наезжают друг на друга.
fn menu_buttons() -> [(Menu, Text, i32); 5] {
    let mut result = [(Menu::File, Text::EditFile, MENU_BUTTON_LEFT); 5];
    let mut offset = MENU_BUTTON_LEFT;

    for (index, &(menu, label)) in MENU_BUTTONS.iter().enumerate() {
        result[index] = (menu, label, offset);
        offset += tr(label).len() as i32 * CHAR_WIDTH
            + 2 * MENU_BUTTON_PAD
            + MENU_BUTTON_GAP;
    }

    result
}
const MENU_PANEL_WIDTH: i32 = 190;
const MENU_ROW_HEIGHT: i32 = 20;
const MENU_PANEL_PAD: i32 = 4;
const MENU_PANEL_BG: u32 = 0x00f8f8f8;
const MENU_PANEL_BORDER: u32 = 0x00a0a0a0;

/// Что делать оболочке после клика мышью.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ClickOutcome {
    /// Клик вне редактора или по пустому месту.
    Ignored,
    /// Нужно перерисовать окно.
    Redraw,
    /// Редактор просит закрыть окно.
    Close,
}

/// Что делать оболочке после обработки клавиши.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditorOutcome {
    /// Клавиша ничего не изменила.
    Ignored,
    /// Нужно перерисовать окно.
    Redraw,
    /// Редактор просит закрыть окно.
    Close,
}

/// Максимальный объём данных одного шага отмены.
const UNDO_DATA: usize = 256;
const UNDO_INSERT: u8 = 1;
const UNDO_DELETE: u8 = 2;
const UNDO_REPLACE: u8 = 3;

/// Один шаг истории: вставка, удаление или замена участка текста.
#[derive(Clone, Copy)]
struct UndoEntry {
    kind: u8,
    pos: usize,
    old_len: usize,
    new_len: usize,
    cursor_before: usize,
    cursor_after: usize,
    group: u32,
    data: [u8; UNDO_DATA],
}

impl UndoEntry {
    const fn empty() -> Self {
        Self {
            kind: 0,
            pos: 0,
            old_len: 0,
            new_len: 0,
            cursor_before: 0,
            cursor_after: 0,
            group: 0,
            data: [0; UNDO_DATA],
        }
    }
}

/// Кольцевая история отмены.
struct UndoState {
    entries: [UndoEntry; UNDO_ENTRIES],
    head: usize,
    count: usize,
    applied: usize,
    next_group: u32,
    merge: bool,
}

impl UndoState {
    const fn new() -> Self {
        Self {
            entries: [UndoEntry::empty(); UNDO_ENTRIES],
            head: 0,
            count: 0,
            applied: 0,
            next_group: 1,
            merge: false,
        }
    }

    fn reset(&mut self) {
        self.head = 0;
        self.count = 0;
        self.applied = 0;
        self.next_group = 1;
        self.merge = false;
    }

    fn at(&self, logical: usize) -> usize {
        (self.head + logical) % UNDO_ENTRIES
    }

    fn push(&mut self, mut entry: UndoEntry, mergeable: bool) {
        // Новая правка после отмены обрезает ветку повтора.
        if self.applied < self.count {
            self.count = self.applied;
        }

        let slot = if self.count < UNDO_ENTRIES {
            let slot = self.at(self.count);
            self.count += 1;
            slot
        } else {
            let slot = self.head;
            self.head = (self.head + 1) % UNDO_ENTRIES;
            slot
        };

        if entry.group == 0 {
            entry.group = self.next_group;
            self.next_group = self.next_group.wrapping_add(1).max(1);
        }

        self.entries[slot] = entry;
        self.applied = self.count;
        self.merge = mergeable;
    }
}

static mut UNDO_STATE: UndoState = UndoState::new();

fn undo_state() -> &'static mut UndoState {
    unsafe { &mut *core::ptr::addr_of_mut!(UNDO_STATE) }
}

mod undo {
    pub fn reset() {
        super::undo_state().reset();
    }
}

/// Состояние GUI-редактора.
pub struct Editor {
    data: [u8; MAX_TEXT],
    len: usize,
    cursor: usize,
    top_offset: usize,
    /// Сколько столбцов и строк текста помещается в текущем окне.
    view_columns: usize,
    view_rows: usize,
    /// Абсолютный путь к файлу (для dock-запуска — `untitled`).
    name: [u8; PATH_CAPACITY],
    name_len: usize,
    dirty: bool,
    existed: bool,
    truncated: bool,
    mode: Mode,
    status: [u8; STATUS_CAPACITY],
    status_len: usize,
    status_error: bool,
    /// Строка поиска, введённая последний раз.
    find: [u8; QUERY_CAPACITY],
    find_len: usize,
    /// Строка замены, введённая последний раз.
    replace: [u8; QUERY_CAPACITY],
    replace_len: usize,
    /// Текущий ввод в диалоге поиска/замены.
    prompt: [u8; QUERY_CAPACITY],
    prompt_len: usize,
    /// Позиция текущего совпадения для замены.
    match_pos: usize,
    /// Сколько замен выполнено командой «заменить все».
    replaced: usize,
    /// Открытое меню (None — все закрыты).
    menu: Option<Menu>,
    /// Мягкий перенос длинных строк.
    wrap: bool,
    /// Показывать строку состояния.
    show_status: bool,
    /// Путь, введённый в диалоге Save As.
    save_as_path: [u8; PATH_CAPACITY],
    save_as_len: usize,
}

impl Editor {
    pub const fn new() -> Self {
        Self {
            data: [0; MAX_TEXT],
            len: 0,
            cursor: 0,
            top_offset: 0,
            view_columns: COLUMNS,
            view_rows: ROWS,
            name: [0; PATH_CAPACITY],
            name_len: 0,
            dirty: false,
            existed: false,
            truncated: false,
            mode: Mode::Edit,
            status: [0; STATUS_CAPACITY],
            status_len: 0,
            status_error: false,
            find: [0; QUERY_CAPACITY],
            find_len: 0,
            replace: [0; QUERY_CAPACITY],
            replace_len: 0,
            prompt: [0; QUERY_CAPACITY],
            prompt_len: 0,
            match_pos: 0,
            replaced: 0,
            menu: None,
            wrap: true,
            show_status: true,
            save_as_path: [0; PATH_CAPACITY],
            save_as_len: 0,
        }
    }

    /// Начинает новую пустую сессию без имени.
    ///
    /// Используется, когда домашний каталог недоступен. В обычном сеансе
    /// новый документ открывается с путём `/home/<имя>/untitled`.
    pub fn reset(&mut self) {
        self.len = 0;
        self.cursor = 0;
        self.top_offset = 0;
        self.name_len = 0;
        self.dirty = false;
        self.existed = false;
        self.truncated = false;
        self.mode = Mode::Edit;
        self.find_len = 0;
        self.replace_len = 0;
        self.prompt_len = 0;
        self.match_pos = 0;
        self.replaced = 0;
        undo::reset();
        self.menu = None;
        self.save_as_len = 0;
        self.clear_status();
    }

    /// Открывает файл с уже загруженным текстом.
    pub fn open(
        &mut self,
        path: &[u8],
        text: &[u8],
        existed: bool,
        truncated: bool,
    ) {
        let length = text.len().min(MAX_TEXT);
        self.data[..length].copy_from_slice(&text[..length]);
        self.set_loaded(path, length, existed, truncated);
    }

    /// Загружает файл прямо в буфер редактора.
    ///
    /// Текст читается непосредственно в `data`, без промежуточной копии
    /// на стеке. Это позволяет открывать большие файлы (например, полный
    /// текст GNU GPL v3.0) и не расходовать лишние 64 КиБ стека.
    pub fn load(
        &mut self,
        platform: &mut dyn Platform,
        name: &[u8],
    ) -> Result<(), &'static [u8]> {
        let mut path = [0u8; PATH_CAPACITY];
        let info = platform.load_text_file(name, &mut self.data, &mut path)?;
        let length = info.length.min(MAX_TEXT);
        let path_length = info.path_length.min(PATH_CAPACITY);
        self.set_loaded(&path[..path_length], length, info.existed, info.truncated);
        Ok(())
    }

    /// Приводит состояние редактора к только что загруженному тексту.
    ///
    /// `length` — сколько байт уже лежит в `data`; `path` — имя файла.
    fn set_loaded(
        &mut self,
        path: &[u8],
        length: usize,
        existed: bool,
        truncated: bool,
    ) {
        self.len = length.min(MAX_TEXT);
        self.name_len = path.len().min(PATH_CAPACITY);
        self.name[..self.name_len].copy_from_slice(&path[..self.name_len]);
        self.cursor = 0;
        self.top_offset = 0;
        self.dirty = false;
        self.existed = existed;
        self.truncated = truncated;
        self.mode = Mode::Edit;
        self.find_len = 0;
        self.replace_len = 0;
        self.prompt_len = 0;
        self.match_pos = 0;
        self.replaced = 0;
        undo::reset();
        self.menu = None;
        self.save_as_len = 0;
        self.clear_status();

        if truncated {
            self.set_status(tr(Text::EditTruncatedFile), true);
        } else if !existed {
            self.set_status(tr(Text::EditNewFile), false);
        }
    }

    /// Есть ли несохранённые изменения.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Ширина «виртуальной строки» для расчёта переносов.
    ///
    /// При выключенном переносе строка не разрывается, поэтому длина
    /// логической строки не ограничена видимой шириной окна.
    fn columns(&self) -> usize {
        if self.wrap {
            self.view_columns
        } else {
            MAX_TEXT * 2
        }
    }

    /// Запоминает, сколько знакомест текста помещается в окне.
    ///
    /// Вызывается при каждой отрисовке: окно можно растянуть или сжать
    /// мышью, и перенос строк должен следовать за его шириной.
    fn set_viewport(&mut self, area: Rect) {
        self.view_columns = (((area.width - TEXT_LEFT - TEXT_RIGHT - SCROLLBAR_WIDTH)
            / CHAR_WIDTH)
            .clamp(1, COLUMNS as i32)) as usize;
        self.view_rows = (((area.height - MENU_HEIGHT - STATUS_HEIGHT) / CHAR_HEIGHT)
            .clamp(1, ROWS as i32)) as usize;
    }

    /// Просит закрыть редактор: при изменениях сначала показывает вопрос.
    ///
    /// Возвращает `true`, если окно можно закрывать сразу.
    pub fn close_requested(&mut self) -> bool {
        matches!(self.request_close(), EditorOutcome::Close)
    }

    fn request_close(&mut self) -> EditorOutcome {
        if self.dirty {
            self.mode = Mode::ConfirmExit;
            self.menu = None;
            self.set_status(tr(Text::EditSavePrompt), false);
            EditorOutcome::Redraw
        } else {
            EditorOutcome::Close
        }
    }

    /// Открывает диалог Save As. Поле заранее заполняется текущим путём
    /// файла, чтобы его можно было сохранить поверх, не набирая имя
    /// заново. Для документа без пути используется домашний каталог.
    fn request_save_as(&mut self, platform: &mut dyn Platform) {
        self.mode = Mode::SaveAs;
        self.menu = None;
        self.save_as_len = 0;

        if self.name_len > 0 {
            self.save_as_len = self.name_len.min(PATH_CAPACITY);
            self.save_as_path[..self.save_as_len]
                .copy_from_slice(&self.name[..self.save_as_len]);
            self.set_status(tr(Text::EditSaveAsPrompt), false);
            return;
        }

        let mut home = [0u8; PATH_CAPACITY];
        let length = platform.home_dir(&mut home).min(PATH_CAPACITY);

        if length > 0 {
            self.save_as_path[..length].copy_from_slice(&home[..length]);
            self.save_as_len = length;

            if self.save_as_path[self.save_as_len - 1] != b'/'
                && self.save_as_len < PATH_CAPACITY
            {
                self.save_as_path[self.save_as_len] = b'/';
                self.save_as_len += 1;
            }
        }

        self.set_status(tr(Text::EditSaveAsPrompt), false);
    }

    /// Ввод пути в диалоге Save As.
    fn handle_save_as_key(
        &mut self,
        platform: &mut dyn Platform,
        key: Key,
    ) -> EditorOutcome {
        match key {
            Key::Char(ch) if ch >= 0x20 => {
                if self.save_as_len < self.save_as_path.len() {
                    self.save_as_path[self.save_as_len] = ch;
                    self.save_as_len += 1;
                }

                EditorOutcome::Redraw
            }
            Key::Backspace => {
                if self.save_as_len > 0 {
                    self.save_as_len -= 1;
                }

                EditorOutcome::Redraw
            }
            Key::Enter => {
                if self.save_as_len == 0 {
                    self.set_status(tr(Text::EditSaveNoName), true);
                    return EditorOutcome::Redraw;
                }

                let mut path = [0u8; PATH_CAPACITY];
                path[..self.save_as_len].copy_from_slice(&self.save_as_path[..self.save_as_len]);

                if self.save_as(platform, &path[..self.save_as_len]) {
                    self.mode = Mode::Edit;
                }

                EditorOutcome::Redraw
            }
            Key::Escape | Key::Control(b'c') => {
                self.mode = Mode::Edit;
                self.clear_status();
                EditorOutcome::Redraw
            }
            Key::Control(b'o') => {
                self.save(platform);
                EditorOutcome::Redraw
            }
            _ => EditorOutcome::Ignored,
        }
    }

    /// Имя файла без каталога.
    fn base_name(&self) -> &[u8] {
        if self.name_len == 0 {
            return tr(Text::EditUntitled);
        }

        let name = &self.name[..self.name_len];

        match name.iter().rposition(|&byte| byte == b'/') {
            Some(index) if index + 1 < name.len() => &name[index + 1..],
            _ => name,
        }
    }

    /// Заголовок окна: `файл - tedit`, со звёздочкой при изменениях.
    pub fn title(&self, out: &mut [u8]) -> usize {
        let mut length = push_text(out, 0, self.base_name());

        if self.dirty {
            length = push_text(out, length, b" *");
        }

        push_text(out, length, b" - tedit")
    }

    fn clear_status(&mut self) {
        self.status_len = 0;
        self.status_error = false;
    }

    fn set_status(&mut self, text: &[u8], error: bool) {
        let length = text.len().min(self.status.len());
        self.status[..length].copy_from_slice(&text[..length]);
        self.status_len = length;
        self.status_error = error;
    }

    fn set_error(&mut self, prefix: &[u8], message: &[u8]) {
        let mut buffer = [0u8; STATUS_CAPACITY];
        let mut length = push_text(&mut buffer, 0, prefix);
        length = push_text(&mut buffer, length, message);
        let length = length.min(self.status.len());
        self.status[..length].copy_from_slice(&buffer[..length]);
        self.status_len = length;
        self.status_error = true;
    }

    /// Сохраняет файл. Возвращает `true` при успехе.
    fn save(&mut self, platform: &mut dyn Platform) -> bool {
        if self.name_len == 0 {
            self.set_status(tr(Text::EditSaveNoName), true);
            return false;
        }

        match platform.save_text_file(&self.name[..self.name_len], &self.data[..self.len]) {
            Ok(bytes) => {
                self.dirty = false;
                self.existed = true;

                let mut line = [0u8; STATUS_CAPACITY];
                let mut length = push_text(&mut line, 0, tr(Text::EditSavedPrefix));
                length = push_text(&mut line, length, self.base_name());
                length = push_text(&mut line, length, b" (");
                length = push_decimal(&mut line, length, bytes as u32);
                length = push_text(&mut line, length, tr(Text::EditBytesSuffix));
                self.set_status(&line[..length], false);

                true
            }
            Err(message) => {
                self.set_error(tr(Text::EditSaveFailedPrefix), backend_message(message));
                false
            }
        }
    }

    /// Сохраняет текст по введённому в Save As пути.
    fn save_as(&mut self, platform: &mut dyn Platform, path: &[u8]) -> bool {
        match platform.save_text_file(path, &self.data[..self.len]) {
            Ok(bytes) => {
                self.name_len = path.len().min(PATH_CAPACITY);
                self.name[..self.name_len].copy_from_slice(&path[..self.name_len]);
                self.dirty = false;
                self.existed = true;

                let mut line = [0u8; STATUS_CAPACITY];
                let mut length = push_text(&mut line, 0, tr(Text::EditSavedPrefix));
                length = push_text(&mut line, length, self.base_name());
                length = push_text(&mut line, length, b" (");
                length = push_decimal(&mut line, length, bytes as u32);
                length = push_text(&mut line, length, tr(Text::EditBytesSuffix));
                self.set_status(&line[..length], false);

                true
            }
            Err(message) => {
                self.set_error(tr(Text::EditSaveFailedPrefix), backend_message(message));
                false
            }
        }
    }

    /// Обрабатывает клавишу редактора.
    pub fn handle_key(&mut self, platform: &mut dyn Platform, key: Key) -> EditorOutcome {
        // Любая клавиша закрывает открытое меню.
        self.menu = None;

        if self.mode == Mode::ConfirmExit {
            return self.handle_confirm_key(platform, key);
        }

        if self.mode == Mode::SaveAs {
            return self.handle_save_as_key(platform, key);
        }

        if matches!(
            self.mode,
            Mode::Search | Mode::ReplaceSearch | Mode::ReplaceWith | Mode::ReplaceConfirm
        ) {
            return self.handle_find_key(key);
        }

        match key {
            Key::Char(ch) => {
                self.clear_status();
                self.insert(&[ch], true);
                EditorOutcome::Redraw
            }
            Key::Enter => {
                self.clear_status();
                self.insert(b"\n", false);
                EditorOutcome::Redraw
            }
            Key::Tab => {
                self.clear_status();
                self.insert(b"    ", false);
                EditorOutcome::Redraw
            }
            Key::Backspace => {
                self.clear_status();
                self.delete_before();
                EditorOutcome::Redraw
            }
            Key::Delete => {
                self.clear_status();
                self.delete_at();
                EditorOutcome::Redraw
            }
            Key::ArrowLeft => {
                self.clear_status();
                self.undo_break();
                if self.cursor > 0 {
                    self.cursor -= 1;
                }
                EditorOutcome::Redraw
            }
            Key::ArrowRight => {
                self.clear_status();
                self.undo_break();
                if self.cursor < self.len {
                    self.cursor += 1;
                }
                EditorOutcome::Redraw
            }
            Key::ArrowUp => {
                self.clear_status();
                self.undo_break();
                self.move_up();
                EditorOutcome::Redraw
            }
            Key::ArrowDown => {
                self.clear_status();
                self.undo_break();
                self.move_down();
                EditorOutcome::Redraw
            }
            Key::Home => {
                self.clear_status();
                self.undo_break();
                self.cursor = line_start(&self.data[..self.len], self.cursor);
                EditorOutcome::Redraw
            }
            Key::End => {
                self.clear_status();
                self.undo_break();
                self.cursor = line_end(&self.data[..self.len], self.cursor);
                EditorOutcome::Redraw
            }
            Key::PageUp => {
                self.clear_status();
                self.undo_break();
                for _ in 0..self.view_rows.saturating_sub(1) {
                    self.move_up();
                }
                EditorOutcome::Redraw
            }
            Key::PageDown => {
                self.clear_status();
                self.undo_break();
                for _ in 0..self.view_rows.saturating_sub(1) {
                    self.move_down();
                }
                EditorOutcome::Redraw
            }
            Key::Control(b'o') => {
                self.undo_break();
                self.save(platform);
                EditorOutcome::Redraw
            }
            Key::Control(b's') => {
                self.undo_break();
                self.request_save_as(platform);
                EditorOutcome::Redraw
            }
            Key::Control(b'w') => self.request_close(),
            Key::Control(b'x') => {
                self.cut_line();
                EditorOutcome::Redraw
            }
            Key::Control(b'c') => {
                self.copy_line();
                EditorOutcome::Redraw
            }
            Key::Control(b'v') => {
                self.paste();
                EditorOutcome::Redraw
            }
            Key::Control(b'k') => {
                self.cut_line();
                EditorOutcome::Redraw
            }
            Key::Control(b'u') => {
                self.paste();
                EditorOutcome::Redraw
            }
            Key::Control(b'z') => {
                self.undo();
                EditorOutcome::Redraw
            }
            Key::Control(b'y') => {
                self.redo();
                EditorOutcome::Redraw
            }
            Key::Control(b'f') => {
                self.mode = Mode::Search;
                self.prompt_len = 0;
                self.clear_status();
                self.undo_break();
                EditorOutcome::Redraw
            }
            Key::Control(b'r') => {
                self.mode = Mode::ReplaceSearch;
                self.prompt_len = 0;
                self.clear_status();
                self.undo_break();
                EditorOutcome::Redraw
            }
            Key::Control(b'g') => {
                self.set_status(tr(Text::EditHelpHintFull), false);
                EditorOutcome::Redraw
            }
            Key::LayoutChanged | Key::Escape | Key::Control(_) | Key::Screenshot => {
                self.clear_status();
                EditorOutcome::Redraw
            }
            Key::Quit => EditorOutcome::Ignored,
        }
    }

    fn handle_confirm_key(
        &mut self,
        platform: &mut dyn Platform,
        key: Key,
    ) -> EditorOutcome {
        match key {
            Key::Char(b'y') | Key::Char(b'Y') => {
                if self.save(platform) {
                    EditorOutcome::Close
                } else {
                    self.mode = Mode::Edit;
                    EditorOutcome::Redraw
                }
            }
            Key::Char(b'n') | Key::Char(b'N') => EditorOutcome::Close,
            Key::Escape | Key::Control(b'c') => {
                self.mode = Mode::Edit;
                self.clear_status();
                EditorOutcome::Redraw
            }
            Key::Control(b'o') => {
                self.save(platform);
                EditorOutcome::Redraw
            }
            _ => EditorOutcome::Ignored,
        }
    }

    fn insert(&mut self, bytes: &[u8], mergeable: bool) {
        let at = self.cursor.min(self.len);
        if !self.insert_raw(at, bytes) {
            return;
        }
        let after = self.cursor;
        self.record_insert(at, bytes, at, after, mergeable);
    }

    /// Вставляет байты без записи в историю. Возвращает успех.
    fn insert_raw(&mut self, at: usize, bytes: &[u8]) -> bool {
        if bytes.is_empty() || self.len + bytes.len() > self.data.len() {
            if !bytes.is_empty() {
                self.set_status(tr(Text::EditBufferFullFile), true);
            }
            return false;
        }

        let at = at.min(self.len);
        let extra = bytes.len();

        let mut index = self.len;
        while index > at {
            self.data[index + extra - 1] = self.data[index - 1];
            index -= 1;
        }

        self.data[at..at + extra].copy_from_slice(bytes);
        self.len += extra;
        self.cursor = at + extra;
        self.dirty = true;
        true
    }

    /// Удаляет байты без записи в историю. Возвращает число удалённых.
    fn delete_raw(&mut self, at: usize, count: usize) -> usize {
        let at = at.min(self.len);
        let count = count.min(self.len - at);

        if count == 0 {
            return 0;
        }

        let mut index = at;
        while index + count < self.len {
            self.data[index] = self.data[index + count];
            index += 1;
        }

        self.len -= count;
        count
    }

    fn record_insert(
        &mut self,
        pos: usize,
        bytes: &[u8],
        cursor_before: usize,
        cursor_after: usize,
        mergeable: bool,
    ) {
        let stored = bytes.len().min(UNDO_DATA);
        let state = undo_state();

        if mergeable && state.merge && state.applied == state.count && state.applied > 0 {
            let idx = state.at(state.applied - 1);
            let last = &mut state.entries[idx];
            if last.kind == UNDO_INSERT
                && last.old_len == last.new_len
                && last.pos + last.old_len == pos
                && last.old_len + stored <= UNDO_DATA
            {
                last.data[last.old_len..last.old_len + stored].copy_from_slice(&bytes[..stored]);
                last.old_len += stored;
                last.new_len += stored;
                last.cursor_after = cursor_after;
                return;
            }
        }

        let mut entry = UndoEntry::empty();
        entry.kind = UNDO_INSERT;
        entry.pos = pos;
        entry.old_len = bytes.len();
        entry.new_len = stored;
        entry.cursor_before = cursor_before;
        entry.cursor_after = cursor_after;
        entry.data[..stored].copy_from_slice(&bytes[..stored]);
        state.push(entry, mergeable);
    }

    fn record_delete(
        &mut self,
        pos: usize,
        bytes: &[u8],
        cursor_before: usize,
        cursor_after: usize,
        mergeable: bool,
    ) {
        // Слишком длинное удаление не помещается в шаг истории.
        if bytes.len() > UNDO_DATA {
            undo_state().merge = false;
            return;
        }

        let state = undo_state();

        if mergeable && state.merge && state.applied == state.count && state.applied > 0 {
            let idx = state.at(state.applied - 1);
            let last = &mut state.entries[idx];
            if last.kind == UNDO_DELETE && last.pos + last.old_len == pos && last.old_len + bytes.len() <= UNDO_DATA {
                // Удаление назад: новые байты идут перед прежними.
                let old = last.old_len;
                let mut i = old;
                while i > 0 {
                    last.data[i - 1 + bytes.len()] = last.data[i - 1];
                    i -= 1;
                }
                last.data[..bytes.len()].copy_from_slice(bytes);
                last.pos = pos;
                last.old_len = old + bytes.len();
                last.cursor_after = cursor_after;
                return;
            }
            if last.kind == UNDO_DELETE && last.pos == pos && last.old_len + bytes.len() <= UNDO_DATA {
                // Удаление вперёд: байты продолжают прежний диапазон.
                last.data[last.old_len..last.old_len + bytes.len()].copy_from_slice(bytes);
                last.old_len += bytes.len();
                last.cursor_after = cursor_after;
                return;
            }
        }

        let mut entry = UndoEntry::empty();
        entry.kind = UNDO_DELETE;
        entry.pos = pos;
        entry.old_len = bytes.len();
        entry.cursor_before = cursor_before;
        entry.cursor_after = cursor_after;
        entry.data[..bytes.len()].copy_from_slice(bytes);
        state.push(entry, mergeable);
    }

    fn delete_before(&mut self) {
        if self.cursor > 0 {
            let pos = self.cursor - 1;
            let byte = self.data[pos];
            self.delete_raw(pos, 1);
            self.cursor = pos;
            self.dirty = true;
            self.record_delete(pos, &[byte], pos + 1, pos, true);
        }
    }

    fn delete_at(&mut self) {
        if self.cursor < self.len {
            let pos = self.cursor;
            let byte = self.data[pos];
            let before = self.cursor;
            self.delete_raw(pos, 1);
            self.dirty = true;
            self.record_delete(pos, &[byte], before, self.cursor, true);
        }
    }

    fn undo_break(&self) {
        undo_state().merge = false;
    }

    fn undo(&mut self) {
        let state = undo_state();
        if state.applied == 0 {
            state.merge = false;
            self.set_status(tr(Text::EditNothingToUndo), false);
            return;
        }

        state.applied -= 1;
        let idx = state.at(state.applied);
        let entry = state.entries[idx];
        state.merge = false;
        self.apply_inverse(&entry);
        self.cursor = entry.cursor_before.min(self.len);
        self.dirty = true;
        self.set_status(tr(Text::EditUndoHint), false);
    }

    fn redo(&mut self) {
        let state = undo_state();
        if state.applied >= state.count {
            state.merge = false;
            self.set_status(tr(Text::EditNothingToRedo), false);
            return;
        }

        let idx = state.at(state.applied);
        let entry = state.entries[idx];
        state.applied += 1;
        state.merge = false;

        if !self.apply_forward(&entry) {
            state.applied -= 1;
            self.set_status(tr(Text::EditRedoUnavailable), true);
            return;
        }

        self.cursor = entry.cursor_after.min(self.len);
        self.dirty = true;
        self.set_status(tr(Text::EditRedoHint), false);
    }

    fn apply_inverse(&mut self, entry: &UndoEntry) {
        match entry.kind {
            UNDO_INSERT => {
                self.delete_raw(entry.pos, entry.old_len);
            }
            UNDO_DELETE => {
                self.insert_raw(entry.pos, &entry.data[..entry.old_len]);
            }
            UNDO_REPLACE => {
                self.delete_raw(entry.pos, entry.new_len);
                self.insert_raw(entry.pos, &entry.data[..entry.old_len]);
            }
            _ => {}
        }
    }

    fn apply_forward(&mut self, entry: &UndoEntry) -> bool {
        match entry.kind {
            UNDO_INSERT => {
                if entry.new_len != entry.old_len {
                    return false;
                }
                self.insert_raw(entry.pos, &entry.data[..entry.new_len])
            }
            UNDO_DELETE => {
                self.delete_raw(entry.pos, entry.old_len);
                true
            }
            UNDO_REPLACE => {
                self.delete_raw(entry.pos, entry.old_len);
                if entry.old_len + entry.new_len > UNDO_DATA {
                    return false;
                }
                self.insert_raw(entry.pos, &entry.data[entry.old_len..entry.old_len + entry.new_len])
            }
            _ => false,
        }
    }

    fn move_up(&mut self) {
        let data = &self.data[..self.len];
        let mut cursor = self.cursor;
        move_up(data, &mut cursor);
        self.cursor = cursor;
    }

    fn move_down(&mut self) {
        let data = &self.data[..self.len];
        let mut cursor = self.cursor;
        move_down(data, &mut cursor);
        self.cursor = cursor;
    }

    /// Возвращает диапазон текущей строки вместе с переводом строки.
    fn line_span(&self) -> (usize, usize) {
        let data = &self.data[..self.len];
        let start = line_start(data, self.cursor);
        let end = line_end(data, self.cursor);
        let end = if end < self.len { end + 1 } else { end };
        (start, end)
    }

    fn copy_line(&mut self) {
        let (start, end) = self.line_span();

        if start >= end {
            self.set_status(tr(Text::EditNothingToCut), true);
            return;
        }

        clipboard::set(&self.data[start..end]);
        self.set_status(tr(Text::EditCopiedLine), false);
    }

    fn cut_line(&mut self) {
        let (start, end) = self.line_span();

        if start >= end {
            self.set_status(tr(Text::EditNothingToCut), true);
            return;
        }

        clipboard::set(&self.data[start..end]);

        let count = end - start;
        let cursor_before = self.cursor;
        let mut deleted = [0u8; UNDO_DATA];
        let record = count <= UNDO_DATA;
        if record {
            deleted[..count].copy_from_slice(&self.data[start..end]);
        }

        self.delete_raw(start, count);
        self.cursor = start.min(self.len);
        self.dirty = true;

        if record {
            let after = self.cursor;
            self.record_delete(start, &deleted[..count], cursor_before, after, false);
        }

        self.set_status(tr(Text::EditCutLineHint), false);
    }

    fn paste(&mut self) {
        if clipboard::is_empty() {
            self.set_status(tr(Text::EditNothingToPaste), true);
            return;
        }

        let text = clipboard::get();

        if self.len + text.len() > self.data.len() {
            self.set_status(tr(Text::EditBufferFullPaste), true);
            return;
        }

        self.insert(text, false);
    }

    /// Ищет строку `find` начиная с позиции `from`.
    fn find_at(&self, from: usize) -> Option<usize> {
        let needle = &self.find[..self.find_len];
        if needle.is_empty() {
            return None;
        }

        let data = &self.data[..self.len];
        if needle.len() > data.len() {
            return None;
        }

        let last = data.len() - needle.len();
        let mut index = from.min(last);

        loop {
            if &data[index..index + needle.len()] == needle {
                return Some(index);
            }
            if index == last {
                return None;
            }
            index += 1;
        }
    }

    /// Ищет совпадение с переходом в начало и сообщает о переносе поиска.
    fn search_from(&self, from: usize) -> (Option<usize>, bool) {
        if let Some(pos) = self.find_at(from) {
            return (Some(pos), false);
        }

        if from > 0 {
            if let Some(pos) = self.find_at(0) {
                if pos < from {
                    return (Some(pos), true);
                }
            }
        }

        (None, false)
    }

    /// Заменяет совпадение в позиции `pos` на строку замены.
    fn replace_at(&mut self, pos: usize) -> bool {
        let old_len = self.find_len;
        let new_len = self.replace_len;

        if old_len + new_len > UNDO_DATA {
            self.set_status(tr(Text::EditLineTooLong), true);
            return false;
        }

        let mut entry = UndoEntry::empty();
        entry.kind = UNDO_REPLACE;
        entry.pos = pos;
        entry.old_len = old_len;
        entry.new_len = new_len;
        entry.cursor_before = self.cursor;
        entry.data[..old_len].copy_from_slice(&self.data[pos..pos + old_len]);
        entry.data[old_len..old_len + new_len].copy_from_slice(&self.replace[..new_len]);

        let replacement = self.replace;
        self.delete_raw(pos, old_len);
        self.insert_raw(pos, &replacement[..new_len]);
        entry.cursor_after = self.cursor;
        self.dirty = true;
        undo_state().push(entry, false);
        true
    }

    /// Обрабатывает ввод в диалогах поиска и замены.
    fn handle_find_key(&mut self, key: Key) -> EditorOutcome {
        match self.mode {
            Mode::Search => match key {
                Key::Char(ch) if ch >= 0x20 => {
                    if self.prompt_len < QUERY_CAPACITY {
                        self.prompt[self.prompt_len] = ch;
                        self.prompt_len += 1;
                    }
                    EditorOutcome::Redraw
                }
                Key::Backspace => {
                    self.prompt_len = self.prompt_len.saturating_sub(1);
                    EditorOutcome::Redraw
                }
                Key::Enter => {
                    self.commit_search();
                    EditorOutcome::Redraw
                }
                Key::Escape | Key::Control(b'c') => {
                    self.mode = Mode::Edit;
                    self.clear_status();
                    EditorOutcome::Redraw
                }
                Key::Control(_) | Key::LayoutChanged | Key::Quit => EditorOutcome::Redraw,
                _ => EditorOutcome::Redraw,
            },
            Mode::ReplaceSearch => match key {
                Key::Char(ch) if ch >= 0x20 => {
                    if self.prompt_len < QUERY_CAPACITY {
                        self.prompt[self.prompt_len] = ch;
                        self.prompt_len += 1;
                    }
                    EditorOutcome::Redraw
                }
                Key::Backspace => {
                    self.prompt_len = self.prompt_len.saturating_sub(1);
                    EditorOutcome::Redraw
                }
                Key::Enter => {
                    if self.prompt_len == 0 {
                        self.set_status(tr(Text::EditQueryEmpty), true);
                        return EditorOutcome::Redraw;
                    }
                    self.find_len = self.prompt_len;
                    self.find[..self.find_len].copy_from_slice(&self.prompt[..self.find_len]);
                    self.prompt_len = 0;
                    self.mode = Mode::ReplaceWith;
                    self.clear_status();
                    EditorOutcome::Redraw
                }
                Key::Escape | Key::Control(b'c') => {
                    self.mode = Mode::Edit;
                    self.clear_status();
                    EditorOutcome::Redraw
                }
                _ => EditorOutcome::Redraw,
            },
            Mode::ReplaceWith => match key {
                Key::Char(ch) if ch >= 0x20 => {
                    if self.prompt_len < QUERY_CAPACITY {
                        self.prompt[self.prompt_len] = ch;
                        self.prompt_len += 1;
                    }
                    EditorOutcome::Redraw
                }
                Key::Backspace => {
                    self.prompt_len = self.prompt_len.saturating_sub(1);
                    EditorOutcome::Redraw
                }
                Key::Enter => {
                    self.replace_len = self.prompt_len;
                    self.replace[..self.replace_len]
                        .copy_from_slice(&self.prompt[..self.replace_len]);
                    self.prompt_len = 0;
                    self.replaced = 0;
                    let from = self.cursor.min(self.len);
                    let (found, wrapped) = self.search_from(from);
                    match found {
                        Some(pos) => {
                            self.match_pos = pos;
                            self.cursor = pos;
                            self.mode = Mode::ReplaceConfirm;
                            if wrapped {
                                self.set_status(tr(Text::EditSearchWrapped), false);
                            } else {
                                self.clear_status();
                            }
                        }
                        None => {
                            self.mode = Mode::Edit;
                            self.set_status(tr(Text::EditNotFound), true);
                        }
                    }
                    EditorOutcome::Redraw
                }
                Key::Escape | Key::Control(b'c') => {
                    self.mode = Mode::Edit;
                    self.clear_status();
                    EditorOutcome::Redraw
                }
                _ => EditorOutcome::Redraw,
            },
            Mode::ReplaceConfirm => match key {
                Key::Char(b'y') | Key::Char(b'Y') => {
                    self.replace_and_next();
                    EditorOutcome::Redraw
                }
                Key::Char(b'n') | Key::Char(b'N') => {
                    self.skip_and_next();
                    EditorOutcome::Redraw
                }
                Key::Char(b'a') | Key::Char(b'A') => {
                    self.replace_all();
                    EditorOutcome::Redraw
                }
                Key::Escape | Key::Control(b'c') => {
                    self.mode = Mode::Edit;
                    self.clear_status();
                    EditorOutcome::Redraw
                }
                _ => EditorOutcome::Redraw,
            },
            _ => EditorOutcome::Ignored,
        }
    }

    fn commit_search(&mut self) {
        if self.prompt_len == 0 {
            self.set_status(tr(Text::EditQueryEmpty), true);
            return;
        }

        self.find_len = self.prompt_len;
        self.find[..self.find_len].copy_from_slice(&self.prompt[..self.find_len]);
        let from = self.cursor.min(self.len);
        let (found, wrapped) = self.search_from(from);

        match found {
            Some(pos) => {
                self.cursor = pos;
                self.mode = Mode::Edit;
                if wrapped {
                    self.set_status(tr(Text::EditSearchWrapped), false);
                } else {
                    self.clear_status();
                }
            }
            None => {
                self.mode = Mode::Edit;
                self.set_status(tr(Text::EditNotFound), true);
            }
        }
    }

    fn replace_and_next(&mut self) {
        let pos = self.match_pos;
        if pos + self.find_len > self.len {
            self.mode = Mode::Edit;
            self.set_status(tr(Text::EditNotFound), true);
            return;
        }

        if self.replace_at(pos) {
            self.replaced += 1;
        }

        let from = (pos + self.replace_len).min(self.len);
        let (found, _) = self.search_from(from);
        match found {
            Some(next) => {
                self.match_pos = next;
                self.cursor = next;
            }
            None => {
                self.mode = Mode::Edit;
                self.cursor = from.min(self.len);
                self.report_replaced();
            }
        }
    }

    fn skip_and_next(&mut self) {
        let from = (self.match_pos + self.find_len).min(self.len);
        let (found, _) = self.search_from(from);
        match found {
            Some(next) => {
                self.match_pos = next;
                self.cursor = next;
            }
            None => {
                self.mode = Mode::Edit;
                self.report_replaced();
            }
        }
    }

    fn replace_all(&mut self) {
        let mut pos = 0usize;
        let mut count = 0usize;

        loop {
            let (found, _) = self.search_from(pos);
            let Some(index) = found else {
                break;
            };

            if index + self.find_len > self.len {
                break;
            }

            if !self.replace_at(index) {
                break;
            }

            count += 1;
            pos = index + self.replace_len;
            if pos > self.len {
                break;
            }
        }

        self.replaced += count;
        self.mode = Mode::Edit;
        self.cursor = pos.min(self.len);
        self.report_replaced();
    }

    fn report_replaced(&mut self) {
        let mut message = [0u8; STATUS_CAPACITY];
        let mut len = push_text(&mut message, 0, tr(Text::EditReplacedPrefix));
        len = push_decimal(&mut message, len, self.replaced as u32);
        self.set_status(&message[..len], false);
        self.replaced = 0;
    }

    /// Ставит курсор по координатам мыши или работает с меню.
    pub fn handle_click(
        &mut self,
        platform: &mut dyn Platform,
        area: Rect,
        x: i32,
        y: i32,
    ) -> ClickOutcome {
        // В диалоге Save As мышь не меняет курсор и меню.
        if self.mode == Mode::SaveAs {
            return ClickOutcome::Ignored;
        }

        // Строка меню.
        if y >= area.y && y < area.y + MENU_HEIGHT {
            for (menu, label, offset) in menu_buttons() {
                if menu_button_rect(area, offset, tr(label)).contains(x, y) {
                    self.menu = if self.menu == Some(menu) {
                        None
                    } else {
                        Some(menu)
                    };
                    return ClickOutcome::Redraw;
                }
            }

            if self.menu.is_some() {
                self.menu = None;
                return ClickOutcome::Redraw;
            }

            return ClickOutcome::Ignored;
        }

        // Открытое выпадающее меню.
        if let Some(menu) = self.menu {
            let panel = menu_panel_rect(area, menu);

            if panel.contains(x, y) {
                let index = ((y - panel.y - MENU_PANEL_PAD) / MENU_ROW_HEIGHT).max(0) as usize;

                if index < menu_len(menu) {
                    return self.activate_menu(platform, menu, index);
                }

                return ClickOutcome::Redraw;
            }

            // Клик мимо меню закрывает его и больше ничего не делает.
            self.menu = None;
            return ClickOutcome::Redraw;
        }

        self.set_viewport(area);

        let text_x = area.x + TEXT_LEFT;
        let text_y = area.y + TEXT_TOP;
        let text_width = area.width - TEXT_LEFT - TEXT_RIGHT - SCROLLBAR_WIDTH;
        let text_height = self.view_rows as i32 * CHAR_HEIGHT;

        if x < text_x || x >= text_x + text_width || y < text_y || y >= text_y + text_height {
            return ClickOutcome::Ignored;
        }

        let row = ((y - text_y) / CHAR_HEIGHT) as usize;
        let col = ((x - text_x) / CHAR_WIDTH) as usize;
        let data = &self.data[..self.len];

        self.cursor = offset_from_visual(
            data,
            self.top_offset,
            row,
            col.min(self.view_columns - 1),
            self.columns(),
        );
        self.mode = Mode::Edit;
        self.clear_status();
        self.ensure_visible();

        ClickOutcome::Redraw
    }

    /// Выполняет пункт выпадающего меню.
    fn activate_menu(
        &mut self,
        platform: &mut dyn Platform,
        menu: Menu,
        index: usize,
    ) -> ClickOutcome {
        self.menu = None;

        match (menu, index) {
            (Menu::File, 0) => {
                self.save(platform);
                ClickOutcome::Redraw
            }
            (Menu::File, 1) => {
                self.request_save_as(platform);
                ClickOutcome::Redraw
            }
            (Menu::File, _) => match self.request_close() {
                EditorOutcome::Close => ClickOutcome::Close,
                _ => ClickOutcome::Redraw,
            },
            (Menu::Edit, 0) => {
                self.undo();
                ClickOutcome::Redraw
            }
            (Menu::Edit, 1) => {
                self.redo();
                ClickOutcome::Redraw
            }
            (Menu::Edit, 2) => {
                self.cut_line();
                ClickOutcome::Redraw
            }
            (Menu::Edit, 3) => {
                self.copy_line();
                ClickOutcome::Redraw
            }
            (Menu::Edit, 4) => {
                self.paste();
                ClickOutcome::Redraw
            }
            (Menu::Edit, 5) => {
                self.mode = Mode::Search;
                self.prompt_len = 0;
                self.clear_status();
                self.undo_break();
                ClickOutcome::Redraw
            }
            (Menu::Edit, _) => {
                self.mode = Mode::ReplaceSearch;
                self.prompt_len = 0;
                self.clear_status();
                self.undo_break();
                ClickOutcome::Redraw
            }
            (Menu::Format, _) => {
                self.wrap = !self.wrap;
                self.ensure_visible();
                ClickOutcome::Redraw
            }
            (Menu::View, _) => {
                self.show_status = !self.show_status;
                ClickOutcome::Redraw
            }
            (Menu::Help, 0) => {
                self.set_status(
                    tr(Text::EditHelpHintShort),
                    false,
                );
                ClickOutcome::Redraw
            }
            (Menu::Help, _) => {
                self.set_status(tr(Text::EditAboutText), false);
                ClickOutcome::Redraw
            }
        }
    }

    fn ensure_visible(&mut self) {
        let data = &self.data[..self.len];
        let columns = self.columns();
        let mut cursor = self.cursor;
        let mut top = self.top_offset;
        ensure_visible_in(data, &mut cursor, &mut top, columns, self.view_rows);
        self.cursor = cursor;
        self.top_offset = top;
    }

    /// Рисует редактор в клиентской области окна.
    pub fn paint(&mut self, platform: &mut dyn Platform, area: Rect) {
        self.set_viewport(area);
        platform.fill_rect(area.x, area.y, area.width, area.height, PAPER);

        // Строка меню, как в «Блокноте».
        platform.fill_rect(area.x, area.y, area.width, MENU_HEIGHT, MENU_BG);

        for (menu, label, offset) in menu_buttons() {
            let button = menu_button_rect(area, offset, tr(label));
            let background = if self.menu == Some(menu) {
                MENU_PANEL_BG
            } else {
                MENU_BG
            };

            if self.menu == Some(menu) {
                platform.fill_rect(
                    button.x,
                    button.y,
                    button.width,
                    button.height,
                    background,
                );
            }

            platform.draw_text(
                area.x + offset,
                area.y + 3,
                tr(label),
                MENU_TEXT,
                background,
            );
        }

        platform.fill_rect(
            area.x,
            area.y + MENU_HEIGHT - 1,
            area.width,
            1,
            MENU_BORDER,
        );

        self.ensure_visible();

        let data = &self.data[..self.len];
        let columns = self.columns();
        let mut pos = self.top_offset.min(data.len());

        for row in 0..self.view_rows {
            let mut line = [b' '; COLUMNS];
            let mut col = 0usize;

            while col < COLUMNS && pos < data.len() && data[pos] != b'\n' {
                line[col] = match data[pos] {
                    b'\t' => b' ',
                    0x20..=0x7e | 0x80..=0xff => data[pos],
                    _ => b'.',
                };

                pos += 1;
                col += 1;
            }

            platform.draw_text(
                area.x + TEXT_LEFT,
                area.y + TEXT_TOP + row as i32 * CHAR_HEIGHT,
                &line[..self.view_columns],
                INK,
                PAPER,
            );

            if pos < data.len() && data[pos] == b'\n' {
                pos += 1;
            } else if !self.wrap {
                // Без переноса остаток длинной строки не показываем.
                while pos < data.len() && data[pos] != b'\n' {
                    pos += 1;
                }

                if pos < data.len() {
                    pos += 1;
                }
            }
        }

        self.paint_scrollbar(platform, area, data, columns);

        if self.show_status {
            self.paint_status(platform, area, data);
        }

        // Каретка — тонкая вертикальная черта.
        if self.mode != Mode::SaveAs {
            let (row, col) = cursor_screen(data, self.cursor, self.top_offset, columns);
            let col = col.min(self.view_columns - 1);

            platform.fill_rect(
                area.x + TEXT_LEFT + col as i32 * CHAR_WIDTH,
                area.y + TEXT_TOP + row as i32 * CHAR_HEIGHT,
                2,
                CHAR_HEIGHT,
                INK,
            );
        }

        // Открытое меню рисуется поверх текста.
        if let Some(menu) = self.menu {
            self.paint_menu(platform, area, menu);
        }

        // Диалог Save As — поверх всего остального.
        if self.mode == Mode::SaveAs {
            self.paint_save_dialog(platform, area);
        }
    }

    /// Рисует модальный диалог Save As с полем ввода пути.
    fn paint_save_dialog(&self, platform: &mut dyn Platform, area: Rect) {
        let width = 460.min(area.width - 40).max(200);
        let height = 108;
        let panel = Rect {
            x: area.x + (area.width - width) / 2,
            y: area.y + (area.height - height) / 2,
            width,
            height,
        };

        // Затемнение под диалогом не нужно — панель с рамкой читается и так.
        platform.fill_rect(panel.x, panel.y, panel.width, panel.height, MENU_PANEL_BG);
        platform.draw_rect(
            panel.x,
            panel.y,
            panel.width,
            panel.height,
            MENU_PANEL_BORDER,
        );

        platform.draw_text(
            panel.x + 10,
            panel.y + 6,
            tr(Text::EditSaveAsTitle),
            MENU_TEXT,
            MENU_PANEL_BG,
        );
        platform.draw_text(
            panel.x + 10,
            panel.y + 30,
            tr(Text::EditFileName),
            MENU_TEXT,
            MENU_PANEL_BG,
        );

        let input = Rect {
            x: panel.x + 10,
            y: panel.y + 48,
            width: panel.width - 20,
            height: 24,
        };

        platform.fill_rect(input.x, input.y, input.width, input.height, PAPER);
        platform.draw_rect(input.x, input.y, input.width, input.height, MENU_PANEL_BORDER);

        let max_chars = ((input.width - 8) / CHAR_WIDTH).max(1) as usize;
        let start = self.save_as_len.saturating_sub(max_chars);
        let text = &self.save_as_path[start..self.save_as_len];
        let text_x = input.x + 4;
        let text_y = input.y + 4;

        if self.save_as_len == 0 {
            platform.draw_text(
                text_x,
                text_y,
                tr(Text::EditPathHint),
                STATUS_TEXT,
                PAPER,
            );
        } else {
            platform.draw_text(text_x, text_y, text, INK, PAPER);

            let caret_chars = self.save_as_len - start;
            platform.fill_rect(
                text_x + caret_chars as i32 * CHAR_WIDTH,
                text_y,
                2,
                CHAR_HEIGHT,
                INK,
            );
        }

        platform.draw_text(
            panel.x + 10,
            panel.y + 82,
            tr(Text::EditSaveCancel),
            STATUS_TEXT,
            MENU_PANEL_BG,
        );
    }

    /// Рисует выпадающее меню с пунктами и подсказками клавиш.
    fn paint_menu(&self, platform: &mut dyn Platform, area: Rect, menu: Menu) {
        let panel = menu_panel_rect(area, menu);

        platform.fill_rect(
            panel.x,
            panel.y,
            panel.width,
            panel.height,
            MENU_PANEL_BG,
        );
        platform.draw_rect(
            panel.x,
            panel.y,
            panel.width,
            panel.height,
            MENU_PANEL_BORDER,
        );

        for index in 0..menu_len(menu) {
            let row_y = panel.y + MENU_PANEL_PAD + index as i32 * MENU_ROW_HEIGHT;
            let label = menu_label(menu, index, self.wrap, self.show_status);

            platform.draw_text(
                panel.x + 10,
                row_y + 2,
                tr(label),
                MENU_TEXT,
                MENU_PANEL_BG,
            );

            let shortcut = menu_shortcut(menu, index);

            if !shortcut.is_empty() {
                let shortcut_x = panel.x + panel.width
                    - 10
                    - shortcut.len() as i32 * CHAR_WIDTH;
                platform.draw_text(
                    shortcut_x,
                    row_y + 2,
                    shortcut,
                    STATUS_TEXT,
                    MENU_PANEL_BG,
                );
            }
        }
    }

    fn paint_scrollbar(
        &self,
        platform: &mut dyn Platform,
        area: Rect,
        data: &[u8],
        columns: usize,
    ) {
        let track_x = area.x + area.width - SCROLLBAR_WIDTH;
        let track_y = area.y + TEXT_TOP;
        let track_height = self.view_rows as i32 * CHAR_HEIGHT;

        platform.fill_rect(track_x, track_y, SCROLLBAR_WIDTH, track_height, SCROLL_TRACK);

        let total_rows = total_visual_rows(data, columns).max(1);
        let visible = self.view_rows;
        let thumb_height = (track_height * visible as i32 / total_rows as i32)
            .clamp(12, track_height);
        let top_row = visual_rows_before(data, self.top_offset, columns);
        let max_top = total_rows.saturating_sub(visible);
        let thumb_y = if max_top == 0 {
            0
        } else {
            (track_height - thumb_height) * top_row as i32 / max_top as i32
        };

        platform.fill_rect(
            track_x + 2,
            track_y + thumb_y,
            SCROLLBAR_WIDTH - 4,
            thumb_height,
            SCROLL_THUMB,
        );
    }

    fn paint_status(&self, platform: &mut dyn Platform, area: Rect, data: &[u8]) {
        let status_y = area.y + area.height - STATUS_HEIGHT;

        platform.fill_rect(area.x, status_y, area.width, STATUS_HEIGHT, STATUS_BG);
        platform.fill_rect(area.x, status_y, area.width, 1, MENU_BORDER);

        let mut left = [b' '; 96];
        let mut left_len = 0usize;

        if matches!(
            self.mode,
            Mode::Search | Mode::ReplaceSearch | Mode::ReplaceWith | Mode::ReplaceConfirm
        ) {
            if matches!(self.mode, Mode::ReplaceConfirm) {
                left_len = push_text(&mut left, 0, tr(Text::EditReplaceConfirm));
            } else {
                let label = match self.mode {
                    Mode::Search => tr(Text::EditSearchPrompt),
                    Mode::ReplaceSearch => tr(Text::EditReplaceSearchPrompt),
                    _ => tr(Text::EditReplaceWithPrompt),
                };
                left_len = push_text(&mut left, 0, label);
                left_len = push_text(&mut left, left_len, &self.prompt[..self.prompt_len]);
            }
        } else if self.status_len > 0 {
            left_len = push_text(&mut left, 0, &self.status[..self.status_len]);
        } else {
            left_len = push_text(&mut left, left_len, self.base_name());

            if self.dirty {
                left_len = push_text(&mut left, left_len, tr(Text::EditModified));
            }

            if self.truncated {
                left_len = push_text(&mut left, left_len, tr(Text::EditTruncated));
            }
        }

        let color = if self.status_error {
            STATUS_ERROR
        } else {
            STATUS_TEXT
        };

        platform.draw_text(
            area.x + 8,
            status_y + 3,
            &left[..left_len.min(left.len())],
            color,
            STATUS_BG,
        );

        let mut right = [0u8; 32];
        let mut right_len = push_text(&mut right, 0, tr(Text::EditLinePrefix));
        right_len = push_decimal(&mut right, right_len, line_number(data, self.cursor) as u32 + 1);
        right_len = push_text(&mut right, right_len, tr(Text::EditColumnPrefix));
        right_len = push_decimal(
            &mut right,
            right_len,
            (self.cursor - line_start(data, self.cursor)) as u32 + 1,
        );

        let right_x = area.x + area.width - 8 - right_len as i32 * CHAR_WIDTH;

        platform.draw_text(
            right_x,
            status_y + 3,
            &right[..right_len],
            STATUS_TEXT,
            STATUS_BG,
        );
    }
}

fn line_start(data: &[u8], pos: usize) -> usize {
    let mut index = pos.min(data.len());

    while index > 0 && data[index - 1] != b'\n' {
        index -= 1;
    }

    index
}

fn line_end(data: &[u8], pos: usize) -> usize {
    let mut index = pos.min(data.len());

    while index < data.len() && data[index] != b'\n' {
        index += 1;
    }

    index
}

fn line_number(data: &[u8], pos: usize) -> usize {
    data[..pos.min(data.len())]
        .iter()
        .filter(|&&byte| byte == b'\n')
        .count()
}

fn move_up(data: &[u8], cursor: &mut usize) {
    let start = line_start(data, *cursor);

    if start == 0 {
        return;
    }

    let previous_end = start - 1;
    let previous_start = line_start(data, previous_end);
    let column = *cursor - start;
    let previous_len = previous_end - previous_start;

    *cursor = previous_start + column.min(previous_len);
}

fn move_down(data: &[u8], cursor: &mut usize) {
    let end = line_end(data, *cursor);

    if end >= data.len() {
        return;
    }

    let start = line_start(data, *cursor);
    let column = *cursor - start;
    let next_start = end + 1;
    let next_end = line_end(data, next_start);

    *cursor = next_start + column.min(next_end - next_start);
}

fn visual_distance(data: &[u8], from: usize, to: usize, columns: usize) -> (usize, usize) {
    let mut row = 0usize;
    let mut col = 0usize;
    let mut pos = from;

    while pos < to {
        if data[pos] == b'\n' {
            row += 1;
            col = 0;
        } else {
            if col == columns {
                row += 1;
                col = 0;
            }

            col += 1;
        }

        pos += 1;
    }

    (row, col)
}

fn visual_row_start(data: &[u8], target: usize, columns: usize) -> usize {
    let target = target.min(data.len());
    let mut row_start = 0usize;
    let mut col = 0usize;
    let mut pos = 0usize;

    while pos < target {
        if data[pos] == b'\n' {
            pos += 1;
            row_start = pos;
            col = 0;
        } else {
            if col == columns {
                row_start = pos;
                col = 0;
            }

            pos += 1;
            col += 1;
        }
    }

    row_start
}

fn next_row_start(data: &[u8], offset: usize, columns: usize) -> usize {
    let mut pos = offset.min(data.len());
    let mut col = 0usize;

    while pos < data.len() {
        if data[pos] == b'\n' {
            return pos + 1;
        }

        pos += 1;
        col += 1;

        if col == columns {
            if pos < data.len() && data[pos] == b'\n' {
                return pos + 1;
            }

            return pos;
        }
    }

    data.len()
}

fn ensure_visible_in(
    data: &[u8],
    cursor: &mut usize,
    top: &mut usize,
    columns: usize,
    rows: usize,
) {
    if *cursor > data.len() {
        *cursor = data.len();
    }

    if *top > data.len() {
        *top = data.len();
    }

    if *cursor < *top {
        *top = visual_row_start(data, *cursor, columns);
    }

    let mut guard = 0usize;

    loop {
        let (row, _) = cursor_screen(data, *cursor, *top, columns);

        if row < rows {
            break;
        }

        let next = next_row_start(data, *top, columns);

        if next <= *top {
            *top = *cursor;
            break;
        }

        *top = next;
        guard += 1;

        if guard > MAX_TEXT {
            break;
        }
    }
}

/// Позиция курсора на экране относительно начала области текста.
fn cursor_screen(
    data: &[u8],
    cursor: usize,
    top: usize,
    columns: usize,
) -> (usize, usize) {
    let from = top.min(data.len());
    let to = cursor.min(data.len());

    if to < from {
        return (0, 0);
    }

    let (row, col) = visual_distance(data, from, to, columns);

    // Позиция сразу после последнего столбца — «ожидание переноса».
    if col == columns {
        (row, columns - 1)
    } else {
        (row, col)
    }
}

fn total_visual_rows(data: &[u8], columns: usize) -> usize {
    let mut row = 0usize;
    let mut col = 0usize;

    for &byte in data {
        if byte == b'\n' {
            row += 1;
            col = 0;
        } else {
            if col == columns {
                row += 1;
                col = 0;
            }

            col += 1;
        }
    }

    row + 1
}

fn visual_rows_before(data: &[u8], offset: usize, columns: usize) -> usize {
    visual_distance(data, 0, offset.min(data.len()), columns).0
}

fn offset_from_visual(
    data: &[u8],
    from: usize,
    row: usize,
    col: usize,
    columns: usize,
) -> usize {
    let mut pos = from.min(data.len());
    let mut current_row = 0usize;
    let mut current_col = 0usize;

    while pos < data.len() && current_row < row {
        if data[pos] == b'\n' {
            current_row += 1;
            current_col = 0;
            pos += 1;
        } else {
            if current_col == columns {
                current_row += 1;
                current_col = 0;
            } else {
                current_col += 1;
                pos += 1;
            }
        }
    }

    let mut remaining = col;

    while pos < data.len() && remaining > 0 && data[pos] != b'\n' {
        pos += 1;
        remaining -= 1;
    }

    pos
}

/// Прямоугольник кнопки меню в строке меню.
fn menu_button_rect(area: Rect, offset: i32, label: &[u8]) -> Rect {
    Rect {
        x: area.x + offset - MENU_BUTTON_PAD,
        y: area.y,
        width: label.len() as i32 * CHAR_WIDTH + 2 * MENU_BUTTON_PAD,
        height: MENU_HEIGHT,
    }
}

/// Прямоугольник выпадающей панели меню.
fn menu_panel_rect(area: Rect, menu: Menu) -> Rect {
    let offset = menu_buttons()
        .iter()
        .find(|(item, _, _)| *item == menu)
        .map(|(_, _, offset)| *offset)
        .unwrap_or(MENU_BUTTON_LEFT);

    let width = MENU_PANEL_WIDTH.min(area.width - offset);
    let height = MENU_PANEL_PAD * 2 + menu_len(menu) as i32 * MENU_ROW_HEIGHT;

    Rect {
        x: area.x + offset - MENU_BUTTON_PAD,
        y: area.y + MENU_HEIGHT,
        width: width.max(40),
        height,
    }
}

/// Количество пунктов в меню.
fn menu_len(menu: Menu) -> usize {
    match menu {
        Menu::File => 3,
        Menu::Edit => 7,
        Menu::Help => 2,
        Menu::Format | Menu::View => 1,
    }
}

/// Подпись пункта меню (зависит от текущих настроек).
fn menu_label(menu: Menu, index: usize, wrap: bool, show_status: bool) -> Text {
    match (menu, index) {
        (Menu::File, 0) => Text::EditSave,
        (Menu::File, 1) => Text::EditSaveAs,
        (Menu::File, _) => Text::EditExit,
        (Menu::Edit, 0) => Text::EditUndo,
        (Menu::Edit, 1) => Text::EditRedo,
        (Menu::Edit, 2) => Text::EditCutLine,
        (Menu::Edit, 3) => Text::EditCopyLine,
        (Menu::Edit, 4) => Text::EditPaste,
        (Menu::Edit, 5) => Text::EditFind,
        (Menu::Edit, _) => Text::EditReplace,
        (Menu::Format, _) => {
            if wrap {
                Text::EditWrapOn
            } else {
                Text::EditWrapOff
            }
        }
        (Menu::View, _) => {
            if show_status {
                Text::EditStatusOn
            } else {
                Text::EditStatusOff
            }
        }
        (Menu::Help, 0) => Text::EditShortcuts,
        (Menu::Help, _) => Text::EditAbout,
    }
}

/// Подсказка о горячей клавише пункта меню.
fn menu_shortcut(menu: Menu, index: usize) -> &'static [u8] {
    match (menu, index) {
        (Menu::File, 0) => b"Ctrl+O",
        (Menu::File, 1) => b"Ctrl+S",
        (Menu::File, _) => b"Ctrl+W",
        (Menu::Edit, 0) => b"Ctrl+Z",
        (Menu::Edit, 1) => b"Ctrl+Y",
        (Menu::Edit, 2) => b"Ctrl+X",
        (Menu::Edit, 3) => b"Ctrl+C",
        (Menu::Edit, 4) => b"Ctrl+V",
        (Menu::Edit, 5) => b"Ctrl+F",
        (Menu::Edit, _) => b"Ctrl+R",
        _ => b"",
    }
}

