// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! pterm — терминал в окне pdesk.
//!
//! Команды выполняет консольная оболочка Perfix: ядро запускает их в
//! виртуальной консоли 80x40 и возвращает текст вывода (см.
//! `kernel/src/pterm.rs`). Здесь хранятся только прокручиваемый буфер
//! вывода, строка ввода и приглашение с раскладкой и каталогом.

use crate::clipboard;
use crate::locale::{tr, Text};
use crate::{Key, Platform, PROMPT_COLOR, TEXT_COLOR, WINDOW_COLOR};

/// Ширина терминала в символах.
pub const COLS: usize = 80;
/// Высота терминала в символах (последняя строка — строка ввода).
pub const ROWS: usize = 40;
/// Ширина знакоместа шрифта 8x16.
pub const CHAR_WIDTH: i32 = 8;
/// Высота знакоместа шрифта 8x16.
pub const CHAR_HEIGHT: i32 = 16;
/// Предельная длина приглашения оболочки.
pub const PROMPT_CAPACITY: usize = 64;
/// Ёмкость буфера вывода одной команды (строки через `\n`).
pub const OUTPUT_CAPACITY: usize = COLS * ROWS + ROWS;

/// Маркер растрового логотипа в выводе команды `fetch`.
///
/// Ядро не может нарисовать картинку в текстовую консоль, поэтому
/// `fetch` печатает этот маркер отдельной строкой, а pterm сам
/// подставляет настоящий логотип Perfix.
pub const LOGO_MARKER: &[u8] = b"\x1b[PLOGO]";

/// Сколько текстовых строк занимает логотип по высоте.
pub const LOGO_ROWS: usize =
    (crate::logo::HEIGHT as usize + CHAR_HEIGHT as usize - 1) / CHAR_HEIGHT as usize;

/// Сколько логотипов может быть видно в прокрутке одновременно.
const LOGO_SPANS: usize = 4;

/// Сколько последних команд хранит история (как в консольной оболочке).
const HISTORY_DEPTH: usize = 16;

/// Сколько строк прокручиваемого вывода помещается в окне.
const SCROLL_ROWS: usize = ROWS - 1;

/// Состояние окна терминала.
pub struct Terminal {
    lines: [[u8; COLS]; SCROLL_ROWS],
    lengths: [usize; SCROLL_ROWS],
    count: usize,
    input: [u8; COLS],
    input_len: usize,
    /// Позиция каретки в строке ввода (0..=input_len).
    cursor: usize,
    prompt: [u8; PROMPT_CAPACITY],
    prompt_len: usize,
    /// История команд: 0 — самая старая, `history_count - 1` — последняя.
    history: [[u8; COLS]; HISTORY_DEPTH],
    history_lengths: [usize; HISTORY_DEPTH],
    history_count: usize,
    /// Позиция просмотра истории; `None` — редактируется текущий ввод.
    history_pos: Option<usize>,
    /// Неоконченная строка, сохранённая при входе в историю.
    draft: [u8; COLS],
    draft_len: usize,
    /// Вводится пароль: символы не показываются, строка подписана `password:`.
    secret: bool,
    /// Идёт сеанс интерактивной программы: экран программы занимает всё окно.
    session_active: bool,
    /// Экран интерактивной программы (80x40, без строки приглашения).
    session_cells: [[u8; COLS]; ROWS],
    session_row: usize,
    session_col: usize,
    /// Состояние разбора escape-последовательностей вывода программы.
    session_esc: u8,
    session_params: [u32; 8],
    session_param_count: usize,
    session_private: bool,
    /// Сохранённый экран для полноэкранных программ (скрытие курсора
    /// после очистки экрана): при показе курсора экран очищается/возвращается.
    session_saved_cells: [[u8; COLS]; ROWS],
    session_saved_row: usize,
    session_saved_col: usize,
    session_saved_valid: bool,
    session_cursor_hidden: bool,
    session_clear_pending: bool,
    /// Отдельное сохранение курсора для `ESC[s`/`ESC[u` и `ESC 7`/`ESC 8`.
    session_cursor_saved: bool,
    session_cursor_saved_row: usize,
    session_cursor_saved_col: usize,
    /// Строки буфера, на которых нарисован растровый логотип `fetch`.
    logo_rows: [usize; LOGO_SPANS],
    logo_count: usize,
}

impl Terminal {
    pub fn new() -> Self {
        Self {
            lines: [[b' '; COLS]; SCROLL_ROWS],
            lengths: [0; SCROLL_ROWS],
            count: 0,
            input: [0; COLS],
            input_len: 0,
            cursor: 0,
            prompt: [0; PROMPT_CAPACITY],
            prompt_len: 0,
            history: [[0; COLS]; HISTORY_DEPTH],
            history_lengths: [0; HISTORY_DEPTH],
            history_count: 0,
            history_pos: None,
            draft: [0; COLS],
            draft_len: 0,
            secret: false,
            session_active: false,
            session_cells: [[b' '; COLS]; ROWS],
            session_row: 0,
            session_col: 0,
            session_esc: 0,
            session_params: [0; 8],
            session_param_count: 0,
            session_private: false,
            session_saved_cells: [[b' '; COLS]; ROWS],
            session_saved_row: 0,
            session_saved_col: 0,
            session_saved_valid: false,
            session_cursor_hidden: false,
            session_clear_pending: false,
            session_cursor_saved: false,
            session_cursor_saved_row: 0,
            session_cursor_saved_col: 0,
            logo_rows: [0; LOGO_SPANS],
            logo_count: 0,
        }
    }

    /// Переключает ввод пароля (символы маскируются).
    pub fn set_secret(&mut self, secret: bool) {
        self.secret = secret;
    }

    /// Устанавливает приглашение оболочки (раскладка и текущий каталог).
    pub fn set_prompt(&mut self, text: &[u8]) {
        self.prompt_len = text.len().min(PROMPT_CAPACITY);
        self.prompt[..self.prompt_len].copy_from_slice(&text[..self.prompt_len]);
    }

    /// Добавляет строку в буфер вывода с прокруткой.
    pub fn push_line(&mut self, text: &[u8]) {
        let text = &text[..text.len().min(COLS)];

        if self.count == SCROLL_ROWS {
            for row in 1..SCROLL_ROWS {
                self.lines[row - 1] = self.lines[row];
                self.lengths[row - 1] = self.lengths[row];
            }

            self.count -= 1;

            // Логотипы прокручиваются вместе с текстом; полностью
            // ушедшие за верхнюю границу строки забываются.
            let mut index = 0usize;

            while index < self.logo_count {
                if self.logo_rows[index] > 0 {
                    self.logo_rows[index] -= 1;
                    index += 1;
                } else {
                    for next in index + 1..self.logo_count {
                        self.logo_rows[next - 1] = self.logo_rows[next];
                    }

                    self.logo_count -= 1;
                }
            }
        }

        let row = self.count;
        self.lines[row] = [b' '; COLS];
        self.lines[row][..text.len()].copy_from_slice(text);
        self.lengths[row] = text.len();
        self.count += 1;
    }

    /// Добавляет многострочный текст вывода команды.
    ///
    /// Строка-маркер [`LOGO_MARKER`] не попадает в буфер: вместо неё
    /// запоминается место, где терминал должен нарисовать логотип.
    pub fn append_text(&mut self, text: &[u8]) {
        let mut start = 0usize;

        for (index, &byte) in text.iter().enumerate() {
            if byte == b'\n' {
                self.append_line(&text[start..index]);
                start = index + 1;
            }
        }

        if start < text.len() {
            self.append_line(&text[start..]);
        }
    }

    fn append_line(&mut self, line: &[u8]) {
        if line.starts_with(LOGO_MARKER) {
            self.add_logo();
        } else {
            self.push_line(line);
        }
    }

    fn add_logo(&mut self) {
        if self.logo_count == LOGO_SPANS {
            for index in 1..LOGO_SPANS {
                self.logo_rows[index - 1] = self.logo_rows[index];
            }

            self.logo_count -= 1;
        }

        self.logo_rows[self.logo_count] = self.count;
        self.logo_count += 1;
    }

    /// Выводит в буфер строку с приглашением и введённой командой.
    pub fn echo(&mut self, command: &[u8]) {
        let mut line = [b' '; COLS];
        let mut length = 0usize;

        for &byte in &self.prompt[..self.prompt_len] {
            if length >= COLS {
                break;
            }

            line[length] = byte;
            length += 1;
        }

        for &byte in command {
            if length >= COLS {
                break;
            }

            line[length] = byte;
            length += 1;
        }

        self.push_line(&line[..length]);
    }

    /// Забирает введённую строку и очищает строку ввода.
    pub fn take_input(&mut self, out: &mut [u8]) -> usize {
        let length = self.input_len.min(out.len());
        out[..length].copy_from_slice(&self.input[..length]);
        self.input_len = 0;
        self.cursor = 0;
        self.history_pos = None;
        self.draft_len = 0;
        length
    }

    /// Добавляет выполненную команду в историю.
    pub fn history_add(&mut self, command: &[u8]) {
        if command.is_empty() {
            return;
        }

        let length = command.len().min(COLS);

        // Две одинаковые команды подряд не дублируются.
        if self.history_count > 0 {
            let last = self.history_count - 1;

            if self.history_lengths[last] == length
                && self.history[last][..length] == command[..length]
            {
                return;
            }
        }

        let slot = if self.history_count < HISTORY_DEPTH {
            self.history_count
        } else {
            // Сдвигаем историю влево, освобождая последний слот.
            for index in 1..HISTORY_DEPTH {
                self.history[index - 1] = self.history[index];
                self.history_lengths[index - 1] = self.history_lengths[index];
            }

            HISTORY_DEPTH - 1
        };

        self.history[slot][..length].copy_from_slice(&command[..length]);
        self.history_lengths[slot] = length;
        self.history_count = (self.history_count + 1).min(HISTORY_DEPTH);
        self.history_pos = None;
        self.draft_len = 0;
    }

    /// Подставляет в строку ввода команду истории.
    fn load_history(&mut self, index: usize) {
        let length = self.history_lengths[index];

        self.input = [0; COLS];
        self.input[..length].copy_from_slice(&self.history[index][..length]);
        self.input_len = length;
        self.cursor = length;
        self.history_pos = Some(index);
    }

    /// Листает историю к предыдущей (более старой) команде.
    fn history_previous(&mut self) -> bool {
        if self.history_count == 0 {
            return false;
        }

        let target = match self.history_pos {
            Some(position) => position.saturating_sub(1),
            None => {
                // Запоминаем неоконченный ввод, чтобы вернуть его вниз.
                self.draft[..self.input_len]
                    .copy_from_slice(&self.input[..self.input_len]);
                self.draft_len = self.input_len;
                self.history_count - 1
            }
        };

        self.load_history(target);
        true
    }

    /// Листает историю к следующей (более новой) команде.
    fn history_next(&mut self) -> bool {
        let Some(position) = self.history_pos else {
            return false;
        };

        if position + 1 < self.history_count {
            self.load_history(position + 1);
            return true;
        }

        // После самой новой команды возвращаем неоконченный ввод.
        let length = self.draft_len.min(COLS);

        self.input = [0; COLS];
        self.input[..length].copy_from_slice(&self.draft[..length]);
        self.input_len = length;
        self.cursor = length;
        self.history_pos = None;
        true
    }

    /// Очищает экран терминала.
    pub fn clear(&mut self) {
        self.count = 0;
        self.logo_count = 0;
    }

    /// Начинает новую сессию: очищает экран и печатает приветствие.
    pub fn reset(&mut self) {
        self.clear();
        self.input_len = 0;
        self.cursor = 0;
        self.history_pos = None;
        self.draft_len = 0;
        self.secret = false;

        self.push_line(tr(Text::TermWelcome));
        self.push_line(tr(Text::TermCommands));
        self.push_line(tr(Text::TermHelp));
        self.push_line(b"");
    }

    /// Обрабатывает редактирование строки ввода.
    ///
    /// Возвращает `true`, если содержимое окна изменилось.
    pub fn handle_key(&mut self, key: Key) -> bool {
        match key {
            Key::Char(ch) => {
                // Оставляем место под приглашение и каретку.
                if self.input_len + self.prompt_len < COLS {
                    self.input
                        .copy_within(self.cursor..self.input_len, self.cursor + 1);
                    self.input[self.cursor] = ch;
                    self.input_len += 1;
                    self.cursor += 1;
                    true
                } else {
                    false
                }
            }

            Key::Backspace => {
                if self.cursor > 0 {
                    self.input
                        .copy_within(self.cursor..self.input_len, self.cursor - 1);
                    self.input_len -= 1;
                    self.cursor -= 1;
                    true
                } else {
                    false
                }
            }

            Key::Delete => {
                if self.cursor < self.input_len {
                    self.input
                        .copy_within(self.cursor + 1..self.input_len, self.cursor);
                    self.input_len -= 1;
                    true
                } else {
                    false
                }
            }

            Key::ArrowLeft => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    true
                } else {
                    false
                }
            }

            Key::ArrowRight => {
                if self.cursor < self.input_len {
                    self.cursor += 1;
                    true
                } else {
                    false
                }
            }

            Key::Home => {
                if self.cursor > 0 {
                    self.cursor = 0;
                    true
                } else {
                    false
                }
            }

            Key::End => {
                if self.cursor < self.input_len {
                    self.cursor = self.input_len;
                    true
                } else {
                    false
                }
            }

            Key::ArrowUp => self.history_previous(),
            Key::ArrowDown => self.history_next(),

            Key::Control(b'c') => {
                if self.input_len > 0 {
                    clipboard::set(&self.input[..self.input_len]);
                    true
                } else {
                    false
                }
            }

            Key::Control(b'x') => {
                if self.input_len > 0 {
                    clipboard::set(&self.input[..self.input_len]);
                    self.input_len = 0;
                    self.cursor = 0;
                    true
                } else {
                    false
                }
            }

            Key::Control(b'v') => self.paste_clipboard(),

            _ => false,
        }
    }

    /// Вставляет буфер обмена в строку ввода.
    fn paste_clipboard(&mut self) -> bool {
        let text = clipboard::get();
        if text.is_empty() {
            return false;
        }

        let mut changed = false;

        for &byte in text {
            if byte == b'\n' || byte == b'\r' || byte < 0x20 {
                continue;
            }

            if self.input_len + self.prompt_len >= COLS {
                break;
            }

            self.input
                .copy_within(self.cursor..self.input_len, self.cursor + 1);
            self.input[self.cursor] = byte;
            self.input_len += 1;
            self.cursor += 1;
            changed = true;
        }

        changed
    }

    /// Идёт ли сейчас сеанс интерактивной программы в pterm.
    pub fn is_session_active(&self) -> bool {
        self.session_active
    }

    /// Начинает сеанс интерактивной программы в окне pterm.
    ///
    /// Экран программы — это отдельная сетка 80x40. В неё переносится
    /// видимый хвост прокрутки, чтобы запуск программы не выглядел как
    /// очистка терминала. Строка ввода pterm на время сеанса скрыта.
    pub fn begin_session(&mut self) {
        self.session_active = true;
        self.session_cells = [[b' '; COLS]; ROWS];

        let rows = self.count.min(ROWS - 1);
        let start = self.count - rows;

        for row in 0..rows {
            self.session_cells[row] = self.lines[start + row];
        }

        self.session_row = rows;
        self.session_col = 0;
        self.session_esc = 0;
        self.session_params = [0; 8];
        self.session_param_count = 0;
        self.session_private = false;
        self.session_saved_valid = false;
        self.session_cursor_hidden = false;
        self.session_clear_pending = false;
        self.session_cursor_saved = false;

        // История перенесена в экран сеанса: при завершении программы
        // прокрутка будет собрана из него, без дублирования строк.
        self.count = 0;
    }

    /// Завершает сеанс и переносит экран программы в прокрутку pterm.
    pub fn end_session(&mut self) {
        if !self.session_active {
            return;
        }

        self.session_active = false;

        for row in 0..ROWS {
            let line = self.session_cells[row];
            let mut length = 0usize;

            for col in 0..COLS {
                if line[col] != b' ' {
                    length = col + 1;
                }
            }

            if length > 0 {
                self.push_line(&line[..length]);
            }
        }

        self.input_len = 0;
        self.cursor = 0;
        self.history_pos = None;
        self.draft_len = 0;
    }

    /// Принимает вывод интерактивной программы.
    ///
    /// Поддерживаются перевод строки, возврат каретки, забой и основные
    /// VT100-последовательности: позиционирование курсора с параметрами,
    /// `ESC[K`/`ESC[J`, `ESC[s`/`ESC[u`, SGR и private-режимы `?25l/h`
    /// (скрытие/показ курсора). Полноэкранные программы вроде toybox
    /// `top` очищают экран и скрывают курсор, а при выходе показывают его:
    /// в этот момент экран возвращается к состоянию до запуска программы,
    /// чтобы после выхода не оставался кадр `top`.
    pub fn session_feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.session_feed_byte(byte);
        }
    }

    fn session_feed_byte(&mut self, byte: u8) {
        match self.session_esc {
            0 => match byte {
                27 => self.session_esc = 1,
                b'\n' => self.session_newline(),
                b'\r' => self.session_col = 0,
                8 => self.session_move_back(1),
                b'\t' => {
                    let next = (self.session_col / 8 + 1) * 8;
                    self.session_move_forward(next - self.session_col);
                }
                7 => {}
                0x0b | 0x0c => self.session_clear_all(),
                0..=31 => {}
                _ => {
                    if self.session_col >= COLS {
                        self.session_newline();
                    }

                    self.session_cells[self.session_row][self.session_col] = byte;
                    self.session_col += 1;
                }
            },
            1 => match byte {
                b'[' => {
                    self.session_esc = 2;
                    self.session_params = [0; 8];
                    self.session_param_count = 0;
                    self.session_private = false;
                }
                b'7' => {
                    self.session_cursor_saved = true;
                    self.session_cursor_saved_row = self.session_row;
                    self.session_cursor_saved_col = self.session_col;
                    self.session_esc = 0;
                }
                b'8' => {
                    if self.session_cursor_saved {
                        self.session_row = self.session_cursor_saved_row;
                        self.session_col = self.session_cursor_saved_col;
                    }
                    self.session_esc = 0;
                }
                _ => self.session_esc = 0,
            },
            2 => {
                if byte == b'?' && self.session_param_count == 0 {
                    self.session_private = true;
                } else if byte.is_ascii_digit() {
                    if self.session_param_count == 0 {
                        self.session_param_count = 1;
                    }

                    let index = self.session_param_count - 1;

                    if index < self.session_params.len() {
                        self.session_params[index] = self.session_params[index]
                            .saturating_mul(10)
                            .saturating_add((byte - b'0') as u32);
                    }
                } else if byte == b';' {
                    if self.session_param_count == 0 {
                        self.session_param_count = 1;
                    }

                    if self.session_param_count < self.session_params.len() {
                        self.session_param_count += 1;
                        self.session_params[self.session_param_count - 1] = 0;
                    }
                } else if (0x40..=0x7e).contains(&byte) {
                    if self.session_param_count == 0 {
                        self.session_param_count = 1;
                        self.session_params[0] = 0;
                    }

                    self.session_esc = 0;
                    let private = self.session_private;

                    if private {
                        self.session_private_command(byte);
                    } else {
                        self.session_command(byte);
                    }

                    self.session_params = [0; 8];
                    self.session_param_count = 0;
                    self.session_private = false;
                } else if byte == 27 {
                    self.session_esc = 1;
                    self.session_params = [0; 8];
                    self.session_param_count = 0;
                    self.session_private = false;
                } else {
                    self.session_esc = 0;
                    self.session_params = [0; 8];
                    self.session_param_count = 0;
                    self.session_private = false;
                }
            }
            _ => self.session_esc = 0,
        }
    }

    fn session_param(&self, index: usize) -> u32 {
        if index < self.session_param_count {
            self.session_params[index]
        } else {
            0
        }
    }

    fn session_clear_all(&mut self) {
        self.session_cells = [[b' '; COLS]; ROWS];
        self.session_row = 0;
        self.session_col = 0;
        self.session_clear_pending = true;
    }

    fn session_private_command(&mut self, command: u8) {
        let mode = self.session_param(0);

        match (command, mode) {
            (b'l', 25) => {
                self.session_cursor_hidden = true;

                if self.session_cursor_hidden
                    && self.session_clear_pending
                    && !self.session_saved_valid
                {
                    self.session_saved_cells = self.session_cells;
                    self.session_saved_row = self.session_row;
                    self.session_saved_col = self.session_col;
                    self.session_saved_valid = true;
                }

                self.session_clear_pending = false;
            }
            (b'h', 25) => {
                self.session_cursor_hidden = false;

                if self.session_saved_valid {
                    self.session_cells = self.session_saved_cells;
                    self.session_row = self.session_saved_row;
                    self.session_col = self.session_saved_col;
                    self.session_saved_valid = false;
                }

                self.session_clear_pending = false;
            }
            (b'h', 1049) | (b'h', 1047) | (b'h', 47) => {
                if !self.session_saved_valid {
                    self.session_saved_cells = self.session_cells;
                    self.session_saved_row = self.session_row;
                    self.session_saved_col = self.session_col;
                    self.session_saved_valid = true;
                }

                self.session_clear_all();
            }
            (b'l', 1049) | (b'l', 1047) | (b'l', 47) => {
                if self.session_saved_valid {
                    self.session_cells = self.session_saved_cells;
                    self.session_row = self.session_saved_row;
                    self.session_col = self.session_saved_col;
                    self.session_saved_valid = false;
                }
            }
            _ => {}
        }
    }

    fn session_command(&mut self, command: u8) {
        match command {
            b'D' => {
                let step = self.session_param(0).max(1) as usize;
                self.session_col = self.session_col.saturating_sub(step);
            }
            b'C' => {
                let step = self.session_param(0).max(1) as usize;
                self.session_col = (self.session_col + step).min(COLS - 1);
            }
            b'A' => {
                let step = self.session_param(0).max(1) as usize;
                self.session_row = self.session_row.saturating_sub(step);
            }
            b'B' => {
                let step = self.session_param(0).max(1) as usize;
                self.session_row = (self.session_row + step).min(ROWS - 1);
            }
            b'G' => {
                let column = self.session_param(0).max(1) as usize;
                self.session_col = column.saturating_sub(1).min(COLS - 1);
            }
            b'd' => {
                let row = self.session_param(0).max(1) as usize;
                self.session_row = row.saturating_sub(1).min(ROWS - 1);
            }
            b'H' | b'f' => {
                let row = self.session_param(0).max(1) as usize;
                let column = self.session_param(1).max(1) as usize;
                self.session_row = row.saturating_sub(1).min(ROWS - 1);
                self.session_col = column.saturating_sub(1).min(COLS - 1);
            }
            b'K' => match self.session_param(0) {
                0 => self.session_erase_to_end(),
                1 => {
                    for col in 0..=self.session_col.min(COLS - 1) {
                        self.session_cells[self.session_row][col] = b' ';
                    }
                }
                _ => self.session_cells[self.session_row] = [b' '; COLS],
            },
            b'J' => match self.session_param(0) {
                0 => {
                    if self.session_row == 0 && self.session_col == 0 {
                        self.session_clear_all();
                    } else {
                        self.session_erase_to_end();

                        for row in self.session_row + 1..ROWS {
                            self.session_cells[row] = [b' '; COLS];
                        }
                    }
                }
                1 => {
                    for row in 0..self.session_row {
                        self.session_cells[row] = [b' '; COLS];
                    }

                    for col in 0..=self.session_col.min(COLS - 1) {
                        self.session_cells[self.session_row][col] = b' ';
                    }
                }
                _ => self.session_clear_all(),
            },
            b's' => {
                self.session_cursor_saved = true;
                self.session_cursor_saved_row = self.session_row;
                self.session_cursor_saved_col = self.session_col;
            }
            b'u' => {
                if self.session_cursor_saved {
                    self.session_row = self.session_cursor_saved_row;
                    self.session_col = self.session_cursor_saved_col;
                }
            }
            _ => {}
        }
    }

    fn session_newline(&mut self) {
        self.session_col = 0;

        if self.session_row + 1 < ROWS {
            self.session_row += 1;
        } else {
            self.session_scroll();
        }
    }

    fn session_scroll(&mut self) {
        self.session_cells.copy_within(1..ROWS, 0);
        self.session_cells[ROWS - 1] = [b' '; COLS];
        self.session_row = ROWS - 1;
    }

    fn session_move_back(&mut self, count: usize) {
        for _ in 0..count {
            if self.session_col > 0 {
                self.session_col -= 1;
            } else if self.session_row > 0 {
                self.session_row -= 1;
                self.session_col = COLS - 1;
            } else {
                break;
            }
        }
    }

    fn session_move_forward(&mut self, count: usize) {
        for _ in 0..count {
            if self.session_col + 1 < COLS {
                self.session_col += 1;
            } else {
                self.session_newline();
            }
        }
    }

    fn session_erase_to_end(&mut self) {
        for col in self.session_col..COLS {
            self.session_cells[self.session_row][col] = b' ';
        }
    }

    /// Рисует экран работающей интерактивной программы.
    pub fn session_paint(&self, platform: &mut dyn Platform, area: crate::window::Rect) {
        platform.fill_rect(area.x, area.y, area.width, area.height, WINDOW_COLOR);

        let columns = (area.width / CHAR_WIDTH).max(1) as usize;
        let rows = (area.height / CHAR_HEIGHT).max(1) as usize;
        let columns = columns.min(COLS);
        let rows = rows.min(ROWS);

        for row in 0..rows {
            let line = &self.session_cells[row];
            let mut length = 0usize;

            for col in 0..columns {
                if line[col] != b' ' {
                    length = col + 1;
                }
            }

            if length > 0 {
                platform.draw_text(
                    area.x,
                    area.y + row as i32 * CHAR_HEIGHT,
                    &line[..length],
                    TEXT_COLOR,
                    WINDOW_COLOR,
                );
            }
        }

        if self.session_row < rows && self.session_col < columns {
            platform.fill_rect(
                area.x + self.session_col as i32 * CHAR_WIDTH,
                area.y + self.session_row as i32 * CHAR_HEIGHT,
                2,
                CHAR_HEIGHT,
                PROMPT_COLOR,
            );
        }
    }

    /// Рисует содержимое терминала в клиентской области окна.
    ///
    /// Размер области может отличаться от 80x40: окно подстраивается под
    /// разрешение экрана и тянется мышью, поэтому показываем столько
    /// столбцов и строк, сколько помещается, прижимая вывод к нижней
    /// строке ввода.
    pub fn paint(&self, platform: &mut dyn Platform, area: crate::window::Rect) {
        // Пока в окне работает интерактивная программа, источник содержимого
        // — экран сеанса, а не обычная прокрутка оболочки. Это важно и для
        // перерисовки рабочего стола во время сеанса (например, при движении
        // мыши): иначе окно pterm затиралось бы пустой прокруткой.
        if self.session_active {
            self.session_paint(platform, area);
            return;
        }

        platform.fill_rect(area.x, area.y, area.width, area.height, WINDOW_COLOR);

        let columns = (area.width / CHAR_WIDTH).max(1) as usize;
        let rows = (area.height / CHAR_HEIGHT).max(1) as usize;
        let scroll_rows = rows.saturating_sub(1).max(1);
        let start = self.count.saturating_sub(scroll_rows);

        for (index, row) in (start..self.count).enumerate() {
            let length = self.lengths[row].min(columns);

            platform.draw_text(
                area.x,
                area.y + index as i32 * CHAR_HEIGHT,
                &self.lines[row][..length],
                TEXT_COLOR,
                WINDOW_COLOR,
            );
        }

        // Растровый логотип `fetch` рисуется поверх пустых колонок слева
        // от полей. Показываем его только целиком, чтобы не залезть на
        // рамку окна при прокрутке.
        if area.width >= crate::logo::WIDTH {
            for index in 0..self.logo_count {
                let row = self.logo_rows[index];

                if row < start || row >= self.count {
                    continue;
                }

                let y = area.y + (row - start) as i32 * CHAR_HEIGHT;

                if y + crate::logo::HEIGHT > area.y + area.height {
                    continue;
                }

                crate::logo::paint(platform, area.x, y);
            }
        }

        let input_y = area.y + (rows - 1) as i32 * CHAR_HEIGHT;
        let caret_x;

        if self.secret {
            // Пароль не показываем: только подпись и звёздочки.
            let label = tr(Text::TermPassword);
            let label_len = label.len().min(columns);
            let stars_len = self
                .input_len
                .min(columns.saturating_sub(label_len));

            platform.draw_text(
                area.x,
                input_y,
                &label[..label_len],
                PROMPT_COLOR,
                WINDOW_COLOR,
            );

            let stars = [b'*'; COLS];
            platform.draw_text(
                area.x + label_len as i32 * CHAR_WIDTH,
                input_y,
                &stars[..stars_len],
                TEXT_COLOR,
                WINDOW_COLOR,
            );

            let cursor = self.cursor.min(stars_len);
            caret_x = area.x + (label_len + cursor) as i32 * CHAR_WIDTH;
        } else {
            let prompt_len = self.prompt_len.min(columns);
            let input_len = self.input_len.min(columns - prompt_len);

            platform.draw_text(
                area.x,
                input_y,
                &self.prompt[..prompt_len],
                PROMPT_COLOR,
                WINDOW_COLOR,
            );
            platform.draw_text(
                area.x + prompt_len as i32 * CHAR_WIDTH,
                input_y,
                &self.input[..input_len],
                TEXT_COLOR,
                WINDOW_COLOR,
            );

            let cursor = self.cursor.min(input_len);
            caret_x = area.x + (prompt_len + cursor) as i32 * CHAR_WIDTH;
        }

        // Каретка — тонкая вертикальная черта, как в tedit.
        platform.fill_rect(
            caret_x,
            input_y,
            2,
            CHAR_HEIGHT,
            PROMPT_COLOR,
        );
    }
}
