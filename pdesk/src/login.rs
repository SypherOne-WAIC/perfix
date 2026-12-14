// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Экран входа в pdesk.
//!
//! Показывается при загрузке установленной системы до рабочего стола.
//! Небольшая панель по центру: логотип Perfix, поле логина и поле пароля.
//! Ввод целиком с клавиатуры: `Tab`/`Enter` переключают поля, `Enter`
//! в поле пароля выполняет вход, `Esc` возвращает в текстовую консоль.

use crate::locale::{tr, Text};
use crate::{Platform, TEXT_COLOR};

/// Ширина панели входа.
const PANEL_WIDTH: i32 = 380;
/// Высота панели входа.
const PANEL_HEIGHT: i32 = 324;
/// Ширина белой карточки под логотип.
const LOGO_CARD_WIDTH: i32 = 260;
/// Высота белой карточки под логотип.
const LOGO_CARD_HEIGHT: i32 = 141;
/// Ширина полей ввода.
const FIELD_WIDTH: i32 = 300;
/// Высота полей ввода.
const FIELD_HEIGHT: i32 = 28;
/// Отступ текста внутри поля.
const FIELD_TEXT_OFFSET: i32 = 8;

const PANEL_COLOR: u32 = 0x00141c24;
const PANEL_BORDER: u32 = 0x005a6a7a;
const PANEL_SHADOW: u32 = 0x00070b10;
const CARD_COLOR: u32 = 0x00ffffff;
const CARD_BORDER: u32 = 0x00c8d0d8;
const FIELD_COLOR: u32 = 0x000c1117;
const FIELD_BORDER: u32 = 0x00404c58;
const FIELD_FOCUS: u32 = 0x002c5a7c;
const LABEL_COLOR: u32 = 0x00a8b6c4;
const PLACEHOLDER_COLOR: u32 = 0x00607080;
const ERROR_COLOR: u32 = 0x00e06060;

/// Какое поле сейчас редактируется.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Login,
    Password,
}

struct State {
    login: [u8; 16],
    login_len: usize,
    password: [u8; 64],
    password_len: usize,
    focus: Focus,
    error: bool,
    dirty: bool,
}

impl State {
    fn new() -> Self {
        Self {
            login: [0; 16],
            login_len: 0,
            password: [0; 64],
            password_len: 0,
            focus: Focus::Login,
            error: false,
            dirty: true,
        }
    }

    fn current_len(&self) -> usize {
        match self.focus {
            Focus::Login => self.login_len,
            Focus::Password => self.password_len,
        }
    }

    fn push(&mut self, byte: u8) {
        self.error = false;

        match self.focus {
            Focus::Login => {
                if self.login_len < self.login.len() {
                    self.login[self.login_len] = byte;
                    self.login_len += 1;
                }
            }
            Focus::Password => {
                if self.password_len < self.password.len() {
                    self.password[self.password_len] = byte;
                    self.password_len += 1;
                }
            }
        }

        self.dirty = true;
    }

    fn backspace(&mut self) {
        self.error = false;

        match self.focus {
            Focus::Login => self.login_len = self.login_len.saturating_sub(1),
            Focus::Password => {
                self.password_len = self.password_len.saturating_sub(1);
            }
        }

        self.dirty = true;
    }

    fn toggle(&mut self) {
        self.focus = match self.focus {
            Focus::Login => Focus::Password,
            Focus::Password => Focus::Login,
        };
        self.dirty = true;
    }
}

/// Показывает экран входа.
///
/// Возвращает `true`, если вход выполнен. `false` означает, что
/// пользователь отказался от графического входа (`Esc`): ядро покажет
/// обычный текстовый `login:`.
pub fn run(platform: &mut dyn Platform) -> bool {
    let mut state = State::new();

    loop {
        if state.dirty {
            paint(platform, &state);
            platform.present();
            state.dirty = false;
        }

        let Some(key) = platform.read_key() else {
            platform.idle();
            continue;
        };

        match key {
            crate::Key::Char(byte) if byte >= 0x20 => state.push(byte),
            crate::Key::Backspace | crate::Key::Delete => state.backspace(),
            crate::Key::Tab | crate::Key::ArrowUp | crate::Key::ArrowDown => state.toggle(),
            crate::Key::Enter => match state.focus {
                Focus::Login => {
                    state.focus = Focus::Password;
                    state.dirty = true;
                }
                Focus::Password => {
                    if platform.authenticate(&state.login[..state.login_len], &state.password[..state.password_len]) {
                        return true;
                    }

                    state.password_len = 0;
                    state.focus = Focus::Password;
                    state.error = true;
                    state.dirty = true;
                }
            },
            crate::Key::Escape | crate::Key::Quit => return false,
            _ => {}
        }
    }
}

fn paint(platform: &mut dyn Platform, state: &State) {
    let (screen_width, screen_height) = platform.screen_size();
    let x = ((screen_width - PANEL_WIDTH) / 2).max(0);
    let y = ((screen_height - PANEL_HEIGHT) / 2).max(0);

    platform.fill_rect(
        0,
        0,
        screen_width,
        screen_height,
        crate::DESKTOP_COLOR,
    );

    // Тень и панель.
    platform.fill_rect(x + 5, y + 5, PANEL_WIDTH, PANEL_HEIGHT, PANEL_SHADOW);
    platform.fill_rect(x, y, PANEL_WIDTH, PANEL_HEIGHT, PANEL_COLOR);
    platform.draw_rect(x, y, PANEL_WIDTH, PANEL_HEIGHT, PANEL_BORDER);

    // Карточка с логотипом.
    let card_x = x + (PANEL_WIDTH - LOGO_CARD_WIDTH) / 2;
    let card_y = y + 20;
    platform.fill_rect(card_x, card_y, LOGO_CARD_WIDTH, LOGO_CARD_HEIGHT, CARD_COLOR);
    platform.draw_rect(
        card_x,
        card_y,
        LOGO_CARD_WIDTH,
        LOGO_CARD_HEIGHT,
        CARD_BORDER,
    );

    let logo_x = card_x + (LOGO_CARD_WIDTH - crate::logo::WIDTH) / 2;
    let logo_y = card_y + (LOGO_CARD_HEIGHT - crate::logo::HEIGHT) / 2;
    crate::logo::paint(platform, logo_x, logo_y);

    let field_x = x + (PANEL_WIDTH - FIELD_WIDTH) / 2;
    let login_label_y = card_y + LOGO_CARD_HEIGHT + 16;
    let login_y = login_label_y + 20;
    let password_label_y = login_y + FIELD_HEIGHT + 16;
    let password_y = password_label_y + 20;

    platform.draw_text(field_x, login_label_y, tr(Text::Login), LABEL_COLOR, PANEL_COLOR);
    draw_field(
        platform,
        field_x,
        login_y,
        &state.login[..state.login_len],
        false,
        state.focus == Focus::Login,
        state.focus == Focus::Login && !state.error,
    );

    platform.draw_text(
        field_x,
        password_label_y,
        tr(Text::Password),
        LABEL_COLOR,
        PANEL_COLOR,
    );
    draw_field(
        platform,
        field_x,
        password_y,
        &state.password[..state.password_len],
        true,
        state.focus == Focus::Password,
        state.focus == Focus::Password && !state.error,
    );

    let error_y = password_y + FIELD_HEIGHT + 10;

    if state.error {
        let message = tr(Text::LoginIncorrect);
        let message_x = x + (PANEL_WIDTH - message.len() as i32 * 8) / 2;
        platform.draw_text(message_x, error_y, message, ERROR_COLOR, PANEL_COLOR);
    } else {
        let hint = tr(Text::LoginHint);
        let hint_x = x + (PANEL_WIDTH - hint.len() as i32 * 8) / 2;
        platform.draw_text(hint_x, error_y, hint, PLACEHOLDER_COLOR, PANEL_COLOR);
    }
}

fn draw_field(
    platform: &mut dyn Platform,
    x: i32,
    y: i32,
    text: &[u8],
    masked: bool,
    focused: bool,
    show_caret: bool,
) {
    let border = if focused { FIELD_FOCUS } else { FIELD_BORDER };

    platform.fill_rect(x, y, FIELD_WIDTH, FIELD_HEIGHT, FIELD_COLOR);
    platform.draw_rect(x, y, FIELD_WIDTH, FIELD_HEIGHT, border);

    let text_x = x + FIELD_TEXT_OFFSET;
    let text_y = y + 6;
    let capacity = ((FIELD_WIDTH - 2 * FIELD_TEXT_OFFSET) / 8) as usize;

    let length = text.len().min(capacity);

    for index in 0..length {
        let byte = if masked { b'*' } else { text[index] };
        platform.draw_text(
            text_x + index as i32 * 8,
            text_y,
            &[byte],
            TEXT_COLOR,
            FIELD_COLOR,
        );
    }

    if show_caret && length < capacity {
        platform.fill_rect(
            text_x + length as i32 * 8,
            text_y,
            1,
            16,
            TEXT_COLOR,
        );
    }
}
