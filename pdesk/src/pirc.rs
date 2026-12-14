// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! pIRC — клиент Internet Relay Chat.
//!
//! На первом экране выбирается сервер (или вводятся свои хост и порт),
//! ник и канал. После подключения показывается прокручиваемая переписка
//! и строка ввода. Соединение опрашивается из [`Desktop::tick`], поэтому
//! сообщения принимаются, даже когда окно свёрнуто или не в фокусе.
//!
//! Поддерживаются классический IRC на порту 6667 и защищённый IRC поверх
//! TLS 1.3 (`ircs`, обычно порт 6697). В свой адрес можно ввести
//! `ircs://host:6697` или включить TLS отдельным переключателем.
//! Реализованы регистрация NICK/USER, JOIN, PRIVMSG, PING/PONG,
//! уведомления о входе и выходе. Команды `/join`, `/part`, `/nick`,
//! `/msg`, `/me`, `/quit`, `/clear` и `/help` вводятся прямо в строке
//! сообщения.
//!
//! [`Desktop::tick`]: crate::Desktop

use crate::locale::{self, tr, Text};
use crate::window::Rect;
use crate::{push_decimal, push_text, Key, Platform, TEXT_COLOR};

/// Ширина клиентской области окна.
pub const CONTENT_WIDTH: i32 = 640;
/// Высота клиентской области окна.
pub const CONTENT_HEIGHT: i32 = 440;

const HOST_CAPACITY: usize = 96;
const PORT_CAPACITY: usize = 8;
const NICK_CAPACITY: usize = 32;
const CHANNEL_CAPACITY: usize = 64;
const INPUT_CAPACITY: usize = 240;
const LINE_CAPACITY: usize = 160;
const MAX_LINES: usize = 200;
const RX_CAPACITY: usize = 4096;
const STATUS_CAPACITY: usize = 180;
const WRAP_WIDTH: usize = 76;

const MAX_SERVERS: usize = 6;
const CUSTOM_SERVER: usize = 5;
const PERFIX_SERVER: usize = 3;

/// Предустановленные IRC-серверы: имя, хост, порт, TLS.
const SERVERS: [(&[u8], &[u8], u16, bool); 5] = [
    (b"Libera.Chat (TLS)", b"irc.libera.chat", 6697, true),
    (b"OFTC (TLS)", b"irc.oftc.net", 6697, true),
    (b"Rizon (TLS)", b"irc.rizon.net", 6697, true),
    (b"perfix IRC (TLS)", b"perfix.irc-server.org", 6697, true),
    (b"Local test", b"10.0.2.2", 6667, false),
];

const FOCUS_SERVER: usize = 0;
const FOCUS_NICK: usize = 1;
const FOCUS_CHANNEL: usize = 2;
const FOCUS_HOST: usize = 3;
const FOCUS_PORT: usize = 4;
const FOCUS_TLS: usize = 5;
const FOCUS_CONNECT: usize = 6;
const FOCUS_INSECURE: usize = 7;

/// Верх кнопки Connect в координатах клиентской области.
const CONNECT_TOP: i32 = 326;
/// Верх переключателя TLS для своего сервера.
const CUSTOM_TLS_TOP: i32 = 240;
/// Верх переключателя просроченного сертификата для пресета perfix IRC.
const PRESET_INSECURE_TOP: i32 = 240;
/// Верх того же переключателя для своего сервера (под переключателем TLS).
const CUSTOM_INSECURE_TOP: i32 = 268;

const BACKGROUND: u32 = 0x000c0c0c;
const HEADER_COLOR: u32 = 0x00ffffff;
const HINT_COLOR: u32 = 0x0090a0b0;
const SELECTED_COLOR: u32 = 0x002c5a7c;
const ROW_BORDER: u32 = 0x00304050;
const ACCENT_COLOR: u32 = 0x0038a0d0;
const SUCCESS_COLOR: u32 = 0x0060e080;
const ERROR_COLOR: u32 = 0x00f07070;
const INPUT_COLOR: u32 = 0x00141c24;

/// Состояние приложения.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Setup,
    Chat,
}

/// Клиент IRC и его интерфейс.
pub struct Pirc {
    phase: Phase,
    server: usize,
    focus: usize,

    nick: [u8; NICK_CAPACITY],
    nick_len: usize,
    channel: [u8; CHANNEL_CAPACITY],
    channel_len: usize,
    host: [u8; HOST_CAPACITY],
    host_len: usize,
    port: [u8; PORT_CAPACITY],
    port_len: usize,
    /// Использовать TLS для своего сервера (если в хосте нет схемы).
    custom_secure: bool,
    /// Разрешить подключение с просроченным сертификатом.
    ///
    /// Доступно только для пресета perfix IRC и своего сервера; остальные
    /// проверки сертификата при этом сохраняются.
    allow_expired: bool,

    active_host: [u8; HOST_CAPACITY],
    active_host_len: usize,
    active_port: u16,
    /// Текущее соединение защищено TLS.
    secure: bool,

    input: [u8; INPUT_CAPACITY],
    input_len: usize,

    lines: [[u8; LINE_CAPACITY]; MAX_LINES],
    line_lengths: [usize; MAX_LINES],
    line_count: usize,
    scroll: usize,

    rx: [u8; RX_CAPACITY],
    rx_len: usize,

    status: [u8; STATUS_CAPACITY],
    status_len: usize,
    status_error: bool,

    nick_attempts: u8,
    next_poll: u64,
}

impl Pirc {
    pub fn new() -> Self {
        let mut pirc = Self {
            phase: Phase::Setup,
            server: 0,
            focus: FOCUS_SERVER,
            nick: [0; NICK_CAPACITY],
            nick_len: 0,
            channel: [0; CHANNEL_CAPACITY],
            channel_len: 0,
            host: [0; HOST_CAPACITY],
            host_len: 0,
            port: [0; PORT_CAPACITY],
            port_len: 0,
            custom_secure: false,
            allow_expired: false,
            active_host: [0; HOST_CAPACITY],
            active_host_len: 0,
            active_port: 0,
            secure: false,
            input: [0; INPUT_CAPACITY],
            input_len: 0,
            lines: [[0; LINE_CAPACITY]; MAX_LINES],
            line_lengths: [0; MAX_LINES],
            line_count: 0,
            scroll: 0,
            rx: [0; RX_CAPACITY],
            rx_len: 0,
            status: [0; STATUS_CAPACITY],
            status_len: 0,
            status_error: false,
            nick_attempts: 0,
            next_poll: 0,
        };

        pirc.nick_len = push_text(&mut pirc.nick, 0, b"perfix");
        pirc.channel_len = push_text(&mut pirc.channel, 0, b"#perfix");
        pirc.host_len = push_text(&mut pirc.host, 0, b"irc.example.org");
        pirc.port_len = push_text(&mut pirc.port, 0, b"6667");
        pirc
    }

    fn set_status(&mut self, text: &[u8], error: bool) {
        self.status_len = text.len().min(STATUS_CAPACITY);
        self.status[..self.status_len].copy_from_slice(&text[..self.status_len]);
        self.status_error = error;
    }

    /// Закрывает текущее соединение (TLS или обычный TCP).
    fn close_connection(&mut self, platform: &mut dyn Platform) {
        if self.secure {
            platform.tls_close();
        } else {
            platform.tcp_close();
        }
    }

    /// Разрывает соединение при закрытии окна, сохраняя настройки.
    pub fn reset(&mut self, platform: &mut dyn Platform) {
        if self.phase == Phase::Chat {
            let _ = self.send_raw(platform, b"QUIT :pIRC closed\r\n");
            self.close_connection(platform);
        }

        self.phase = Phase::Setup;
        self.focus = FOCUS_SERVER;
        self.secure = false;
        self.input_len = 0;
        self.rx_len = 0;
        self.line_count = 0;
        self.scroll = 0;
        self.nick_attempts = 0;
        self.status_len = 0;
        self.status_error = false;
    }

    /// Опрашивает сеть. Возвращает `true`, если состояние изменилось.
    pub fn tick(&mut self, platform: &mut dyn Platform) -> bool {
        if self.phase != Phase::Chat {
            return false;
        }

        // Сеть опрашиваем примерно 50 раз в секунду, а не на каждом
        // витке рабочего стола: драйвер и стек не должны крутиться зря.
        let now = platform.ticks();

        if now < self.next_poll {
            return false;
        }

        let per_second = platform.ticks_per_second().max(1);
        self.next_poll = now.saturating_add((per_second / 50).max(1));

        let mut changed = false;

        // За один тик разбираем несколько порций, чтобы не задерживать
        // перерисовку при большом потоке сообщений.
        for _ in 0..16 {
            let mut chunk = [0u8; 512];
            let count = if self.secure {
                platform.tls_receive(&mut chunk)
            } else {
                platform.tcp_receive(&mut chunk)
            };

            if count == 0 {
                break;
            }

            self.feed(platform, &chunk[..count]);
            changed = true;
        }

        let closed = if self.secure {
            platform.tls_peer_closed()
        } else {
            platform.tcp_peer_closed()
        };

        if self.phase == Phase::Chat && closed {
            self.finish_pending(platform);
            self.close_connection(platform);
            self.phase = Phase::Setup;
            self.secure = false;
            self.set_status(tr(Text::IrcClosed), true);
            self.add_system(tr(Text::IrcClosed));
            changed = true;
        }

        changed
    }

    /// Обрабатывает клик в клиентской области окна.
    ///
    /// На экране настройки можно выбрать сервер, перейти к полю или нажать
    /// Connect. В режиме чата клики пока не нужны.
    pub fn handle_click(
        &mut self,
        platform: &mut dyn Platform,
        area: Rect,
        x: i32,
        y: i32,
    ) -> bool {
        if self.phase == Phase::Chat {
            return false;
        }

        let list_x = area.x + 16;
        let list_y = area.y + 44;

        for index in 0..MAX_SERVERS {
            let row = Rect {
                x: list_x,
                y: list_y + index as i32 * 26,
                width: 248,
                height: 24,
            };

            if row.contains(x, y) {
                self.select_server(index);
                self.focus = FOCUS_SERVER;
                return true;
            }
        }

        let field_x = area.x + 288;
        let fields = [
            (FOCUS_NICK, area.y + 44),
            (FOCUS_CHANNEL, area.y + 92),
            (FOCUS_HOST, area.y + 140),
            (FOCUS_PORT, area.y + 188),
        ];

        for (field, top) in fields {
            let box_rect = Rect {
                x: field_x,
                y: top,
                width: 336,
                height: 42,
            };

            if box_rect.contains(x, y) {
                // Поля своего сервера неактивны, пока не выбран Custom.
                if (field == FOCUS_HOST || field == FOCUS_PORT)
                    && self.server != CUSTOM_SERVER
                {
                    return false;
                }

                self.focus = field;
                return true;
            }
        }

        if self.server == CUSTOM_SERVER {
            let toggle = Rect {
                x: field_x,
                y: area.y + CUSTOM_TLS_TOP,
                width: 336,
                height: 26,
            };

            if toggle.contains(x, y) {
                self.focus = FOCUS_TLS;
                self.toggle_secure();
                return true;
            }
        }

        if self.expired_option_visible() {
            let toggle = Rect {
                x: field_x,
                y: area.y + self.expired_top(),
                width: 336,
                height: 26,
            };

            if toggle.contains(x, y) {
                self.focus = FOCUS_INSECURE;
                self.allow_expired = !self.allow_expired;
                return true;
            }
        }

        let button = Rect {
            x: field_x,
            y: area.y + CONNECT_TOP,
            width: 160,
            height: 28,
        };

        if button.contains(x, y) {
            self.focus = FOCUS_CONNECT;
            self.connect(platform);
            return true;
        }

        false
    }

    /// Обрабатывает нажатие клавиши. Возвращает `true` при изменении экрана.
    pub fn handle_key(&mut self, platform: &mut dyn Platform, key: Key) -> bool {
        if self.phase == Phase::Chat {
            self.handle_chat_key(platform, key)
        } else {
            self.handle_setup_key(platform, key)
        }
    }

    fn handle_setup_key(&mut self, platform: &mut dyn Platform, key: Key) -> bool {
        match key {
            Key::Tab => {
                self.next_focus();
                true
            }
            Key::ArrowUp => {
                if self.focus == FOCUS_SERVER {
                    let server = if self.server == 0 {
                        MAX_SERVERS - 1
                    } else {
                        self.server - 1
                    };
                    self.select_server(server);
                    self.clamp_focus();
                    true
                } else {
                    false
                }
            }
            Key::ArrowDown => {
                if self.focus == FOCUS_SERVER {
                    self.select_server((self.server + 1) % MAX_SERVERS);
                    self.clamp_focus();
                    true
                } else {
                    false
                }
            }
            Key::Enter => {
                self.connect(platform);
                true
            }
            Key::Char(b' ') if self.focus == FOCUS_TLS => {
                self.toggle_secure();
                true
            }
            Key::Char(b' ') if self.focus == FOCUS_INSECURE => {
                self.allow_expired = !self.allow_expired;
                true
            }
            Key::Backspace => self.edit_backspace(),
            Key::Char(byte) => self.edit_char(byte),
            _ => false,
        }
    }

    /// Переключает TLS и подставляет типичный порт, если поле не меняли.
    fn toggle_secure(&mut self) {
        self.custom_secure = !self.custom_secure;

        let (from, to): (&[u8], &[u8]) = if self.custom_secure {
            (b"6667", b"6697")
        } else {
            (b"6697", b"6667")
        };

        if &self.port[..self.port_len] == from {
            self.port_len = to.len();
            self.port[..to.len()].copy_from_slice(to);
        }
    }

    /// Выбирает сервер и выставляет безопасные значения по умолчанию.
    ///
    /// Для perfix IRC сертификат сейчас просрочен, поэтому галочка
    /// «Разрешить просроченный сертификат» включается сразу; для
    /// остальных серверов она сбрасывается.
    fn select_server(&mut self, index: usize) {
        self.server = index;
        self.allow_expired = index == PERFIX_SERVER;
    }

    /// Показывать ли переключатель просроченного сертификата.
    ///
    /// Только для пресета perfix IRC и своего сервера: остальные пресеты
    /// всегда используют обычную строгую проверку.
    fn expired_option_visible(&self) -> bool {
        self.server == PERFIX_SERVER || self.server == CUSTOM_SERVER
    }

    /// Верх переключателя просроченного сертификата в клиентской области.
    fn expired_top(&self) -> i32 {
        if self.server == CUSTOM_SERVER {
            CUSTOM_INSECURE_TOP
        } else {
            PRESET_INSECURE_TOP
        }
    }

    fn next_focus(&mut self) {
        let order: &[usize] = if self.server == CUSTOM_SERVER {
            &[
                FOCUS_SERVER,
                FOCUS_NICK,
                FOCUS_CHANNEL,
                FOCUS_HOST,
                FOCUS_PORT,
                FOCUS_TLS,
                FOCUS_INSECURE,
                FOCUS_CONNECT,
            ]
        } else if self.server == PERFIX_SERVER {
            &[
                FOCUS_SERVER,
                FOCUS_NICK,
                FOCUS_CHANNEL,
                FOCUS_INSECURE,
                FOCUS_CONNECT,
            ]
        } else {
            &[FOCUS_SERVER, FOCUS_NICK, FOCUS_CHANNEL, FOCUS_CONNECT]
        };

        let position = order
            .iter()
            .position(|&field| field == self.focus)
            .unwrap_or(0);
        self.focus = order[(position + 1) % order.len()];
    }

    /// Сбрасывает фокус с полей своего сервера при выборе предустановки.
    fn clamp_focus(&mut self) {
        let custom = self.server == CUSTOM_SERVER;
        let perfix = self.server == PERFIX_SERVER;

        if !custom
            && (self.focus == FOCUS_HOST
                || self.focus == FOCUS_PORT
                || self.focus == FOCUS_TLS)
        {
            self.focus = FOCUS_SERVER;
        }

        if !custom && !perfix && self.focus == FOCUS_INSECURE {
            self.focus = FOCUS_SERVER;
        }
    }

    fn edit_char(&mut self, byte: u8) -> bool {
        if byte < 0x20 || byte == 0x7f {
            return false;
        }

        if self.focus == FOCUS_HOST {
            self.select_server(CUSTOM_SERVER);
        }

        let target: Option<(&mut [u8], &mut usize)> = match self.focus {
            FOCUS_NICK => Some((&mut self.nick, &mut self.nick_len)),
            FOCUS_CHANNEL => Some((&mut self.channel, &mut self.channel_len)),
            FOCUS_HOST => Some((&mut self.host, &mut self.host_len)),
            FOCUS_PORT => Some((&mut self.port, &mut self.port_len)),
            _ => None,
        };

        let Some((field, length)) = target else {
            return false;
        };

        if self.focus == FOCUS_PORT && !byte.is_ascii_digit() {
            return false;
        }

        if *length >= field.len() {
            return false;
        }

        field[*length] = byte;
        *length += 1;
        true
    }

    fn edit_backspace(&mut self) -> bool {
        let target: Option<&mut usize> = match self.focus {
            FOCUS_NICK => Some(&mut self.nick_len),
            FOCUS_CHANNEL => Some(&mut self.channel_len),
            FOCUS_HOST => Some(&mut self.host_len),
            FOCUS_PORT => Some(&mut self.port_len),
            _ => None,
        };

        match target {
            Some(length) if *length > 0 => {
                *length -= 1;
                true
            }
            _ => false,
        }
    }

    fn handle_chat_key(&mut self, platform: &mut dyn Platform, key: Key) -> bool {
        match key {
            Key::Escape => {
                self.disconnect(platform, b"Leaving");
                true
            }
            Key::Enter => {
                self.send_input(platform);
                true
            }
            Key::Backspace => {
                if self.input_len > 0 {
                    self.input_len -= 1;
                    true
                } else {
                    false
                }
            }
            Key::Char(byte) => {
                if byte < 0x20 || byte == 0x7f || self.input_len >= self.input.len() {
                    return false;
                }

                self.input[self.input_len] = byte;
                self.input_len += 1;
                true
            }
            Key::PageUp => {
                let max = self.line_count.saturating_sub(1);

                if self.scroll < max {
                    self.scroll += 1;
                    true
                } else {
                    false
                }
            }
            Key::PageDown => {
                if self.scroll > 0 {
                    self.scroll -= 1;
                    true
                } else {
                    false
                }
            }
            Key::Home => {
                let max = self.line_count.saturating_sub(1);

                if self.scroll != max {
                    self.scroll = max;
                    true
                } else {
                    false
                }
            }
            Key::End => {
                if self.scroll != 0 {
                    self.scroll = 0;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// Хост, порт и TLS выбранного сервера.
    ///
    /// Для своего сервера поддерживаются схемы `irc://` и `ircs://`
    /// (в том числе с портом прямо в строке) и отдельный переключатель TLS.
    fn target(&self) -> Option<(&[u8], u16, bool)> {
        if self.server < SERVERS.len() {
            let server = SERVERS[self.server];
            Some((server.1, server.2, server.3))
        } else {
            self.custom_target()
        }
    }

    fn custom_target(&self) -> Option<(&[u8], u16, bool)> {
        let text = &self.host[..self.host_len];

        if text.is_empty() {
            return None;
        }

        let (scheme_secure, rest) = split_irc_scheme(text);
        let (host, url_port) = split_host_port(rest);

        if host.is_empty() {
            return None;
        }

        let secure = scheme_secure.unwrap_or(self.custom_secure);
        let port = match url_port {
            Some(port) => parse_port(port)?,
            None => match parse_port(&self.port[..self.port_len]) {
                Some(port) => port,
                None => {
                    if secure {
                        6697
                    } else {
                        6667
                    }
                }
            },
        };

        Some((host, port, secure))
    }

    fn connect(&mut self, platform: &mut dyn Platform) {
        if self.nick_len == 0 {
            self.set_status(tr(Text::IrcNick), true);
            return;
        }

        if self.channel_len == 0 {
            self.set_status(tr(Text::IrcChannel), true);
            return;
        }

        if self.target().is_none() {
            self.set_status(tr(Text::IrcCannotResolve), true);
            return;
        }

        let mut active = [0u8; HOST_CAPACITY];
        let (active_len, port, secure) = {
            let (host, port, secure) = self.target().unwrap();
            let length = host.len().min(active.len());
            active[..length].copy_from_slice(&host[..length]);
            (length, port, secure)
        };

        self.set_status(tr(Text::IrcConnecting), false);

        let allow_expired = self.allow_expired && self.expired_option_visible();
        let result = if secure {
            platform.tls_connect(&active[..active_len], port, allow_expired)
        } else {
            platform.tcp_connect(&active[..active_len], port)
        };

        match result {
            Ok(()) => {
                self.phase = Phase::Chat;
                self.secure = secure;
                self.active_host = active;
                self.active_host_len = active_len;
                self.active_port = port;
                self.nick_attempts = 0;
                self.next_poll = 0;
                self.rx_len = 0;
                self.input_len = 0;
                self.scroll = 0;
                self.line_count = 0;
                self.add_system(tr(Text::IrcConnecting));

                if secure && allow_expired {
                    self.add_system(tr(Text::IrcExpiredWarning));
                }

                self.send_registration(platform);
            }
            Err(message) => {
                self.phase = Phase::Setup;
                self.secure = false;
                self.set_connect_error(message);
            }
        }
    }

    fn set_connect_error(&mut self, message: &'static [u8]) {
        let text = match message {
            b"no network device" => tr(Text::IrcNoNetwork),
            b"cannot resolve host" => tr(Text::IrcCannotResolve),
            b"cannot connect" => tr(Text::IrcCannotConnect),
            _ => locale::backend_message(message),
        };
        self.set_status(text, true);
    }

    fn disconnect(&mut self, platform: &mut dyn Platform, reason: &[u8]) {
        if self.phase == Phase::Chat {
            let mut line = [0u8; 128];
            let mut length = push_text(&mut line, 0, b"QUIT :");
            length = push_text(&mut line, length, reason);
            length = push_text(&mut line, length, b"\r\n");
            let _ = self.send_raw(platform, &line[..length]);
            self.close_connection(platform);
        }

        self.phase = Phase::Setup;
        self.input_len = 0;
        self.rx_len = 0;
        self.nick_attempts = 0;
        self.set_status(tr(Text::IrcDisconnected), false);
    }

    fn send_registration(&mut self, platform: &mut dyn Platform) {
        let mut line = [0u8; 256];

        let mut length = push_text(&mut line, 0, b"NICK ");
        length = push_text(&mut line, length, &self.nick[..self.nick_len]);
        length = push_text(&mut line, length, b"\r\n");
        let _ = self.send_raw(platform, &line[..length]);

        let mut length = push_text(&mut line, 0, b"USER ");
        length = push_text(&mut line, length, &self.nick[..self.nick_len]);
        length = push_text(&mut line, length, b" 0 * :Perfix pIRC\r\n");
        let _ = self.send_raw(platform, &line[..length]);
    }

    fn send_join(&mut self, platform: &mut dyn Platform) {
        let mut line = [0u8; 128];
        let mut length = push_text(&mut line, 0, b"JOIN ");
        length = push_text(&mut line, length, &self.channel[..self.channel_len]);
        length = push_text(&mut line, length, b"\r\n");
        let _ = self.send_raw(platform, &line[..length]);
    }

    fn send_raw(&mut self, platform: &mut dyn Platform, data: &[u8]) -> bool {
        let sent = if self.secure {
            platform.tls_send(data)
        } else {
            platform.tcp_send(data)
        };

        if sent {
            return true;
        }

        self.set_status(tr(Text::IrcSendFailed), true);
        false
    }

    fn send_privmsg(&mut self, platform: &mut dyn Platform, target: &[u8], text: &[u8]) {
        let mut utf8 = [0u8; INPUT_CAPACITY * 3];
        let text_len = locale::cp866_to_utf8(text, &mut utf8);

        let mut line = [0u8; INPUT_CAPACITY * 3 + 128];
        let mut length = push_text(&mut line, 0, b"PRIVMSG ");
        length = push_text(&mut line, length, target);
        length = push_text(&mut line, length, b" :");
        length = push_text(&mut line, length, &utf8[..text_len]);
        length = push_text(&mut line, length, b"\r\n");
        let _ = self.send_raw(platform, &line[..length]);
    }

    fn send_action(&mut self, platform: &mut dyn Platform, text: &[u8]) {
        let mut utf8 = [0u8; INPUT_CAPACITY * 3];
        let text_len = locale::cp866_to_utf8(text, &mut utf8);

        let mut line = [0u8; INPUT_CAPACITY * 3 + 160];
        let mut length = push_text(&mut line, 0, b"PRIVMSG ");
        length = push_text(&mut line, length, &self.channel[..self.channel_len]);
        length = push_text(&mut line, length, b" :\x01ACTION ");
        length = push_text(&mut line, length, &utf8[..text_len]);
        length = push_text(&mut line, length, b"\x01\r\n");
        let _ = self.send_raw(platform, &line[..length]);

        let mut display = [0u8; LINE_CAPACITY];
        let mut shown = push_text(&mut display, 0, b"* ");
        shown = push_text(&mut display, shown, &self.nick[..self.nick_len]);
        shown = push_text(&mut display, shown, b" ");
        shown = push_text(&mut display, shown, text);
        self.add_wrapped(&display[..shown]);
    }

    fn send_input(&mut self, platform: &mut dyn Platform) {
        let mut raw = [0u8; INPUT_CAPACITY];
        let raw_len = self.input_len.min(raw.len());
        raw[..raw_len].copy_from_slice(&self.input[..raw_len]);
        self.input_len = 0;

        let mut start = 0usize;
        let mut end = raw_len;

        while start < end && raw[start] == b' ' {
            start += 1;
        }

        while end > start && raw[end - 1] == b' ' {
            end -= 1;
        }

        if start == end {
            return;
        }

        let text = &raw[start..end];

        if text[0] == b'/' {
            self.run_command(platform, &text[1..]);
            return;
        }

        let mut target = [0u8; CHANNEL_CAPACITY];
        let target_len = self.channel_len.min(target.len());
        target[..target_len].copy_from_slice(&self.channel[..target_len]);
        self.send_privmsg(platform, &target[..target_len], text);

        let mut display = [0u8; LINE_CAPACITY];
        let mut shown = push_text(&mut display, 0, b"<");
        shown = push_text(&mut display, shown, &self.nick[..self.nick_len]);
        shown = push_text(&mut display, shown, b"> ");
        shown = push_text(&mut display, shown, text);
        self.add_wrapped(&display[..shown]);
    }

    fn run_command(&mut self, platform: &mut dyn Platform, command: &[u8]) {
        let (name, rest) = split_word(command);

        if name.eq_ignore_ascii_case(b"join") {
            let channel = first_word(rest);

            if channel.is_empty() {
                self.add_system(tr(Text::IrcUnknownCommand));
                return;
            }

            let length = channel.len().min(self.channel.len());
            self.channel[..length].copy_from_slice(&channel[..length]);
            self.channel_len = length;
            self.send_join(platform);
            return;
        }

        if name.eq_ignore_ascii_case(b"part") {
            let reason = if rest.is_empty() { b"Leaving".as_slice() } else { rest };
            let mut line = [0u8; 128];
            let mut length = push_text(&mut line, 0, b"PART ");
            length = push_text(&mut line, length, &self.channel[..self.channel_len]);
            length = push_text(&mut line, length, b" :");
            length = push_text(&mut line, length, reason);
            length = push_text(&mut line, length, b"\r\n");
            let _ = self.send_raw(platform, &line[..length]);
            return;
        }

        if name.eq_ignore_ascii_case(b"nick") {
            let nick = first_word(rest);

            if nick.is_empty() {
                self.add_system(tr(Text::IrcUnknownCommand));
                return;
            }

            let length = nick.len().min(self.nick.len());
            self.nick[..length].copy_from_slice(&nick[..length]);
            self.nick_len = length;

            let mut line = [0u8; 128];
            let mut written = push_text(&mut line, 0, b"NICK ");
            written = push_text(&mut line, written, &self.nick[..self.nick_len]);
            written = push_text(&mut line, written, b"\r\n");
            let _ = self.send_raw(platform, &line[..written]);
            return;
        }

        if name.eq_ignore_ascii_case(b"msg") {
            let (target, message) = split_word(rest);

            if target.is_empty() || message.is_empty() {
                self.add_system(tr(Text::IrcUnknownCommand));
                return;
            }

            self.send_privmsg(platform, target, message);

            let mut display = [0u8; LINE_CAPACITY];
            let mut shown = push_text(&mut display, 0, b"-> *");
            shown = push_text(&mut display, shown, target);
            shown = push_text(&mut display, shown, b"* ");
            shown = push_text(&mut display, shown, message);
            self.add_wrapped(&display[..shown]);
            return;
        }

        if name.eq_ignore_ascii_case(b"me") {
            if !rest.is_empty() {
                self.send_action(platform, rest);
            }

            return;
        }

        if name.eq_ignore_ascii_case(b"quit") {
            let reason = if rest.is_empty() { b"Bye".as_slice() } else { rest };
            self.disconnect(platform, reason);
            return;
        }

        if name.eq_ignore_ascii_case(b"clear") {
            self.line_count = 0;
            self.scroll = 0;
            return;
        }

        if name.eq_ignore_ascii_case(b"help") {
            self.add_system(b"/join #chan  /part  /nick name  /msg nick text");
            self.add_system(b"/me text  /quit  /clear");
            return;
        }

        self.add_system(tr(Text::IrcUnknownCommand));
    }

    fn feed(&mut self, platform: &mut dyn Platform, data: &[u8]) {
        for &byte in data {
            if self.rx_len >= RX_CAPACITY {
                // Слишком длинная строка без перевода: сбрасываем буфер.
                self.rx_len = 0;
            }

            self.rx[self.rx_len] = byte;
            self.rx_len += 1;
        }

        loop {
            let end = match self.rx[..self.rx_len].iter().position(|&byte| byte == b'\n') {
                Some(end) => end,
                None => break,
            };

            let mut line = [0u8; 512];
            let mut length = end.min(line.len());
            line[..length].copy_from_slice(&self.rx[..length]);

            if length > 0 && line[length - 1] == b'\r' {
                length -= 1;
            }

            let consumed = end + 1;
            self.rx.copy_within(consumed..self.rx_len, 0);
            self.rx_len -= consumed;

            self.process_line(platform, &line[..length]);
        }
    }

    fn finish_pending(&mut self, platform: &mut dyn Platform) {
        if self.rx_len == 0 {
            return;
        }

        let mut line = [0u8; 512];
        let length = self.rx_len.min(line.len());
        line[..length].copy_from_slice(&self.rx[..length]);
        self.rx_len = 0;
        self.process_line(platform, &line[..length]);
    }

    fn process_line(&mut self, platform: &mut dyn Platform, line: &[u8]) {
        let mut rest = line;

        // IRCv3-теги: @time=...;account=... в начале строки.
        if rest.first() == Some(&b'@') {
            match rest.iter().position(|&byte| byte == b' ') {
                Some(space) => rest = &rest[space + 1..],
                None => return,
            }
        }

        let mut prefix: &[u8] = b"";

        if rest.first() == Some(&b':') {
            let end = rest
                .iter()
                .position(|&byte| byte == b' ')
                .unwrap_or(rest.len());
            prefix = &rest[1..end];
            rest = if end < rest.len() { &rest[end + 1..] } else { b"" };
        }

        let command_end = rest
            .iter()
            .position(|&byte| byte == b' ')
            .unwrap_or(rest.len());
        let command = &rest[..command_end];
        rest = if command_end < rest.len() {
            &rest[command_end + 1..]
        } else {
            b""
        };

        let mut params: [&[u8]; 4] = [b""; 4];
        let mut count = 0usize;
        let mut rest = rest;

        while count < params.len() && !rest.is_empty() {
            while rest.first() == Some(&b' ') {
                rest = &rest[1..];
            }

            if rest.is_empty() {
                break;
            }

            if rest[0] == b':' {
                params[count] = &rest[1..];
                count += 1;
                break;
            }

            let end = rest
                .iter()
                .position(|&byte| byte == b' ')
                .unwrap_or(rest.len());
            params[count] = &rest[..end];
            count += 1;
            rest = if end < rest.len() { &rest[end + 1..] } else { b"" };
        }

        let nick = nick_from_prefix(prefix);

        if command == b"PING" {
            let token = if count > 0 { params[0] } else { b"" };
            let mut reply = [0u8; 128];
            let mut length = push_text(&mut reply, 0, b"PONG :");
            length = push_text(&mut reply, length, token);
            length = push_text(&mut reply, length, b"\r\n");
            let _ = self.send_raw(platform, &reply[..length]);
            return;
        }

        if command == b"001" {
            self.set_status(tr(Text::IrcConnected), false);
            self.add_system(tr(Text::IrcConnected));
            self.send_join(platform);
            return;
        }

        if command == b"433" {
            self.nick_attempts = self.nick_attempts.saturating_add(1);

            if self.nick_attempts <= 3 && self.nick_len + 1 < self.nick.len() {
                self.nick[self.nick_len] = b'_';
                self.nick_len += 1;
                self.set_status(tr(Text::IrcNickInUse), true);

                let mut line = [0u8; 64];
                let mut length = push_text(&mut line, 0, b"NICK ");
                length = push_text(&mut line, length, &self.nick[..self.nick_len]);
                length = push_text(&mut line, length, b"\r\n");
                let _ = self.send_raw(platform, &line[..length]);
            } else {
                self.add_system(tr(Text::IrcNickInUse));
            }
            return;
        }

        if command == b"372" && count > 1 {
            self.add_remote(params[1]);
            return;
        }

        if command == b"353" && count > 3 {
            let mut display = [0u8; LINE_CAPACITY];
            let mut shown = push_text(&mut display, 0, tr(Text::IrcUsers));
            shown = push_text(&mut display, shown, b": ");
            shown = push_text(&mut display, shown, params[3]);
            self.add_wrapped(&display[..shown]);
            return;
        }

        if command == b"PRIVMSG" && count > 1 {
            let text = params[1];

            if text.len() > 8 && text[0] == 1 && text[text.len() - 1] == 1 {
                let inner = &text[1..text.len() - 1];

                if let Some(message) = inner.strip_prefix(b"ACTION ") {
                    let mut display = [0u8; LINE_CAPACITY];
                    let mut shown = push_text(&mut display, 0, b"* ");
                    shown = push_text(&mut display, shown, nick);
                    shown = push_text(&mut display, shown, b" ");
                    shown = push_text(&mut display, shown, message);
                    self.add_remote(&display[..shown]);
                    return;
                }
            }

            let mut display = [0u8; LINE_CAPACITY];
            let mut shown = push_text(&mut display, 0, b"<");
            shown = push_text(&mut display, shown, nick);
            shown = push_text(&mut display, shown, b"> ");
            shown = push_text(&mut display, shown, text);
            self.add_remote(&display[..shown]);
            return;
        }

        if command == b"NOTICE" && count > 1 {
            let mut display = [0u8; LINE_CAPACITY];
            let mut shown = push_text(&mut display, 0, b"-");
            shown = push_text(&mut display, shown, nick);
            shown = push_text(&mut display, shown, b"- ");
            shown = push_text(&mut display, shown, params[1]);
            self.add_remote(&display[..shown]);
            return;
        }

        if command == b"JOIN" {
            let who = if nick.is_empty() { params[0] } else { nick };
            let mut display = [0u8; LINE_CAPACITY];
            let mut shown = push_text(&mut display, 0, b"* ");
            shown = push_text(&mut display, shown, who);
            shown = push_text(&mut display, shown, b" joined");
            self.add_remote(&display[..shown]);
            return;
        }

        if command == b"PART" {
            let reason = if count > 1 { params[1] } else { b"" };
            let mut display = [0u8; LINE_CAPACITY];
            let mut shown = push_text(&mut display, 0, b"* ");
            shown = push_text(&mut display, shown, nick);
            shown = push_text(&mut display, shown, b" left");

            if !reason.is_empty() {
                shown = push_text(&mut display, shown, b" (");
                shown = push_text(&mut display, shown, reason);
                shown = push_text(&mut display, shown, b")");
            }

            self.add_remote(&display[..shown]);
            return;
        }

        if command == b"QUIT" {
            let reason = if count > 0 { params[0] } else { b"" };
            let mut display = [0u8; LINE_CAPACITY];
            let mut shown = push_text(&mut display, 0, b"* ");
            shown = push_text(&mut display, shown, nick);
            shown = push_text(&mut display, shown, b" quit");

            if !reason.is_empty() {
                shown = push_text(&mut display, shown, b" (");
                shown = push_text(&mut display, shown, reason);
                shown = push_text(&mut display, shown, b")");
            }

            self.add_remote(&display[..shown]);
            return;
        }

        if command == b"NICK" && count > 0 {
            let mut display = [0u8; LINE_CAPACITY];
            let mut shown = push_text(&mut display, 0, b"* ");
            shown = push_text(&mut display, shown, nick);
            shown = push_text(&mut display, shown, b" is now ");
            shown = push_text(&mut display, shown, params[0]);
            self.add_remote(&display[..shown]);
            return;
        }

        if command == b"ERROR" {
            if count > 0 {
                self.add_remote(params[0]);
            }

            self.close_connection(platform);
            self.phase = Phase::Setup;
            self.secure = false;
            self.set_status(tr(Text::IrcClosed), true);
        }
    }

    /// Добавляет сообщение из сети, перекодировав UTF-8 в CP866.
    fn add_remote(&mut self, text: &[u8]) {
        let mut converted = [0u8; LINE_CAPACITY];
        let length = locale::utf8_to_cp866(text, &mut converted);
        self.add_wrapped(&converted[..length]);
    }

    fn add_system(&mut self, text: &[u8]) {
        let mut line = [0u8; LINE_CAPACITY];
        let mut length = push_text(&mut line, 0, b"-!- ");
        length = push_text(&mut line, length, text);
        self.add_wrapped(&line[..length]);
    }

    fn add_wrapped(&mut self, text: &[u8]) {
        self.scroll = 0;

        if text.is_empty() {
            self.add_line(b"");
            return;
        }

        let mut rest = text;

        while !rest.is_empty() {
            if rest.len() <= WRAP_WIDTH {
                self.add_line(rest);
                return;
            }

            let mut split = WRAP_WIDTH;

            for index in (1..WRAP_WIDTH).rev() {
                if rest[index] == b' ' {
                    split = index;
                    break;
                }
            }

            self.add_line(&rest[..split]);
            rest = &rest[split..];

            while rest.first() == Some(&b' ') {
                rest = &rest[1..];
            }
        }
    }

    fn add_line(&mut self, text: &[u8]) {
        if self.line_count == MAX_LINES {
            self.lines.copy_within(1..MAX_LINES, 0);
            self.line_lengths.copy_within(1..MAX_LINES, 0);
            self.line_count -= 1;
        }

        let length = text.len().min(LINE_CAPACITY);
        self.lines[self.line_count][..length].copy_from_slice(&text[..length]);
        self.line_lengths[self.line_count] = length;
        self.line_count += 1;
    }

    /// Рисует окно приложения.
    pub fn paint(&mut self, platform: &mut dyn Platform, area: Rect) {
        platform.fill_rect(area.x, area.y, area.width, area.height, BACKGROUND);

        if self.phase == Phase::Chat {
            self.paint_chat(platform, area);
        } else {
            self.paint_setup(platform, area);
        }
    }

    fn paint_setup(&self, platform: &mut dyn Platform, area: Rect) {
        platform.draw_text(
            area.x + 16,
            area.y + 8,
            tr(Text::IrcTitle),
            HEADER_COLOR,
            BACKGROUND,
        );

        // Список серверов.
        let list_x = area.x + 16;
        let list_y = area.y + 44;

        for index in 0..MAX_SERVERS {
            let row = Rect {
                x: list_x,
                y: list_y + index as i32 * 26,
                width: 248,
                height: 24,
            };
            let selected = index == self.server;
            let focused = self.focus == FOCUS_SERVER && selected;
            let background = if selected { SELECTED_COLOR } else { BACKGROUND };

            platform.fill_rect(row.x, row.y, row.width, row.height, background);
            platform.draw_rect(
                row.x,
                row.y,
                row.width,
                row.height,
                if focused { ACCENT_COLOR } else { ROW_BORDER },
            );

            let name = if index < SERVERS.len() {
                SERVERS[index].0
            } else {
                tr(Text::IrcCustom)
            };
            platform.draw_text(row.x + 8, row.y + 4, name, TEXT_COLOR, background);
        }

        // Адрес выбранного сервера.
        let info_y = list_y + MAX_SERVERS as i32 * 26 + 8;
        let mut info = [0u8; 160];

        let length = match self.target() {
            Some((host, port, secure)) => {
                let mut length = if secure {
                    push_text(&mut info, 0, b"ircs://")
                } else {
                    push_text(&mut info, 0, b"irc://")
                };

                length = push_text(&mut info, length, host);
                length = push_text(&mut info, length, b":");
                push_decimal(&mut info, length, port as u32)
            }
            None => push_text(&mut info, 0, b"?"),
        };

        platform.draw_text(
            list_x,
            info_y,
            head(&info[..length], 32),
            HINT_COLOR,
            BACKGROUND,
        );

        // Поля справа.
        let field_x = area.x + 288;
        self.paint_field(
            platform,
            field_x,
            area.y + 44,
            tr(Text::IrcNick),
            &self.nick[..self.nick_len],
            self.focus == FOCUS_NICK,
        );
        self.paint_field(
            platform,
            field_x,
            area.y + 92,
            tr(Text::IrcChannel),
            &self.channel[..self.channel_len],
            self.focus == FOCUS_CHANNEL,
        );

        let custom = self.server == CUSTOM_SERVER;
        self.paint_field(
            platform,
            field_x,
            area.y + 140,
            tr(Text::IrcHost),
            if custom { &self.host[..self.host_len] } else { b"" },
            custom && self.focus == FOCUS_HOST,
        );
        self.paint_field(
            platform,
            field_x,
            area.y + 188,
            tr(Text::IrcPort),
            if custom { &self.port[..self.port_len] } else { b"" },
            custom && self.focus == FOCUS_PORT,
        );

        if custom {
            let box_y = area.y + CUSTOM_TLS_TOP;
            let focused = self.focus == FOCUS_TLS;

            platform.fill_rect(field_x, box_y, 18, 18, INPUT_COLOR);
            platform.draw_rect(
                field_x,
                box_y,
                18,
                18,
                if focused { ACCENT_COLOR } else { ROW_BORDER },
            );

            if self.custom_secure {
                platform.fill_rect(field_x + 4, box_y + 4, 10, 10, SUCCESS_COLOR);
            }

            platform.draw_text(
                field_x + 26,
                box_y + 2,
                tr(Text::IrcTls),
                TEXT_COLOR,
                BACKGROUND,
            );
        }

        if self.expired_option_visible() {
            let box_y = area.y + self.expired_top();
            let focused = self.focus == FOCUS_INSECURE;

            platform.fill_rect(field_x, box_y, 18, 18, INPUT_COLOR);
            platform.draw_rect(
                field_x,
                box_y,
                18,
                18,
                if focused { ACCENT_COLOR } else { ROW_BORDER },
            );

            if self.allow_expired {
                platform.fill_rect(field_x + 4, box_y + 4, 10, 10, ERROR_COLOR);
            }

            platform.draw_text(
                field_x + 26,
                box_y + 2,
                tr(Text::IrcAllowExpired),
                TEXT_COLOR,
                BACKGROUND,
            );

            if self.allow_expired {
                platform.draw_text(
                    field_x,
                    box_y + 28,
                    tr(Text::IrcExpiredWarning),
                    ERROR_COLOR,
                    BACKGROUND,
                );
            }
        }

        let button = Rect {
            x: field_x,
            y: area.y + CONNECT_TOP,
            width: 160,
            height: 28,
        };
        let button_background = if self.focus == FOCUS_CONNECT {
            SELECTED_COLOR
        } else {
            INPUT_COLOR
        };
        platform.fill_rect(
            button.x,
            button.y,
            button.width,
            button.height,
            button_background,
        );
        platform.draw_rect(
            button.x,
            button.y,
            button.width,
            button.height,
            if self.focus == FOCUS_CONNECT {
                ACCENT_COLOR
            } else {
                ROW_BORDER
            },
        );
        platform.draw_text(
            button.x + 12,
            button.y + 6,
            tr(Text::IrcConnect),
            TEXT_COLOR,
            button_background,
        );

        platform.draw_text(
            area.x + 16,
            area.y + area.height - 40,
            tr(Text::IrcSetupHint),
            HINT_COLOR,
            BACKGROUND,
        );

        self.paint_status(platform, area);
    }

    fn paint_field(
        &self,
        platform: &mut dyn Platform,
        x: i32,
        y: i32,
        label: &[u8],
        value: &[u8],
        focused: bool,
    ) {
        platform.draw_text(x, y, label, HINT_COLOR, BACKGROUND);

        let box_rect = Rect {
            x,
            y: y + 18,
            width: 336,
            height: 24,
        };
        let background = if focused { SELECTED_COLOR } else { INPUT_COLOR };

        platform.fill_rect(
            box_rect.x,
            box_rect.y,
            box_rect.width,
            box_rect.height,
            background,
        );
        platform.draw_rect(
            box_rect.x,
            box_rect.y,
            box_rect.width,
            box_rect.height,
            if focused { ACCENT_COLOR } else { ROW_BORDER },
        );
        platform.draw_text(
            box_rect.x + 8,
            box_rect.y + 4,
            tail(value, ((box_rect.width - 16) / 8) as usize),
            TEXT_COLOR,
            background,
        );
    }

    fn paint_chat(&self, platform: &mut dyn Platform, area: Rect) {
        let mut header = [0u8; 192];
        let mut length = push_text(&mut header, 0, &self.channel[..self.channel_len]);
        length = push_text(&mut header, length, b" @ ");
        length = push_text(&mut header, length, &self.active_host[..self.active_host_len]);
        length = push_text(&mut header, length, b":");
        length = push_decimal(&mut header, length, self.active_port as u32);

        platform.draw_text(
            area.x + 16,
            area.y + 8,
            head(&header[..length], ((area.width - 32) / 8) as usize),
            HEADER_COLOR,
            BACKGROUND,
        );

        let input_top = area.y + area.height - 76;
        let top = area.y + 30;
        let visible = ((input_top - top) / 16).max(1) as usize;
        let start = self
            .line_count
            .saturating_sub(visible)
            .saturating_sub(self.scroll);

        for row in 0..visible {
            let index = start + row;

            if index >= self.line_count {
                break;
            }

            platform.draw_text(
                area.x + 16,
                top + row as i32 * 16,
                &self.lines[index][..self.line_lengths[index]],
                TEXT_COLOR,
                BACKGROUND,
            );
        }

        let input = Rect {
            x: area.x + 16,
            y: input_top,
            width: area.width - 32,
            height: 28,
        };
        platform.fill_rect(input.x, input.y, input.width, input.height, INPUT_COLOR);
        platform.draw_rect(input.x, input.y, input.width, input.height, ACCENT_COLOR);

        let max_chars = ((input.width - 16) / 8) as usize;
        let shown = tail(&self.input[..self.input_len], max_chars.saturating_sub(2));
        let mut prompt = [0u8; INPUT_CAPACITY + 4];
        let mut length = push_text(&mut prompt, 0, b"> ");
        length = push_text(&mut prompt, length, shown);
        platform.draw_text(
            input.x + 8,
            input.y + 6,
            &prompt[..length],
            TEXT_COLOR,
            INPUT_COLOR,
        );

        let cursor_x = input.x + 8 + length as i32 * 8;
        platform.fill_rect(cursor_x, input.y + 6, 2, 16, SUCCESS_COLOR);

        platform.draw_text(
            area.x + 16,
            input_top + 34,
            tr(Text::IrcChatHint),
            HINT_COLOR,
            BACKGROUND,
        );

        self.paint_status(platform, area);
    }

    fn paint_status(&self, platform: &mut dyn Platform, area: Rect) {
        if self.status_len == 0 {
            return;
        }

        let color = if self.status_error {
            ERROR_COLOR
        } else {
            SUCCESS_COLOR
        };
        platform.draw_text(
            area.x + 16,
            area.y + area.height - 16,
            head(&self.status[..self.status_len], ((area.width - 32) / 8) as usize),
            color,
            BACKGROUND,
        );
    }
}

/// Не больше `max` байт с начала строки.
fn head(text: &[u8], max: usize) -> &[u8] {
    if text.len() > max {
        &text[..max]
    } else {
        text
    }
}

/// Не больше `max` байт с конца строки: при вводе виден хвост.
fn tail(text: &[u8], max: usize) -> &[u8] {
    if text.len() > max {
        &text[text.len() - max..]
    } else {
        text
    }
}

/// Отделяет схему `irc://` или `ircs://`.
///
/// Возвращает признак TLS (`Some(true)` для `ircs`, `Some(false)` для
/// `irc`) и оставшуюся часть строки.
fn split_irc_scheme(text: &[u8]) -> (Option<bool>, &[u8]) {
    if let Some(rest) = text.strip_prefix(b"ircs://") {
        (Some(true), rest)
    } else if let Some(rest) = text.strip_prefix(b"irc://") {
        (Some(false), rest)
    } else {
        (None, text)
    }
}

/// Делит `host:port` на хост и необязательный порт.
///
/// Учитывает IPv6 в квадратных скобках: `[::1]:6697`.
fn split_host_port(text: &[u8]) -> (&[u8], Option<&[u8]>) {
    // Хвост после `?` или `/` в IRC-ссылке не относится к адресу.
    let end = text
        .iter()
        .position(|&byte| byte == b'/' || byte == b'?')
        .unwrap_or(text.len());
    let address = &text[..end];

    if address.first() == Some(&b'[') {
        if let Some(close) = address.iter().position(|&byte| byte == b']') {
            let host = &address[1..close];
            let rest = &address[close + 1..];

            if let Some(port) = rest.strip_prefix(b":") {
                return (host, Some(port));
            }

            return (host, None);
        }
    }

    match address.iter().rposition(|&byte| byte == b':') {
        Some(colon) if colon > 0 => {
            let port = &address[colon + 1..];

            if !port.is_empty() && port.iter().all(|byte| byte.is_ascii_digit()) {
                (&address[..colon], Some(port))
            } else {
                (address, None)
            }
        }
        _ => (address, None),
    }
}

fn parse_port(text: &[u8]) -> Option<u16> {    if text.is_empty() {
        return None;
    }

    let mut value = 0u32;

    for &byte in text {
        if !byte.is_ascii_digit() {
            return None;
        }

        value = value * 10 + (byte - b'0') as u32;

        if value > 65535 {
            return None;
        }
    }

    if value == 0 {
        return None;
    }

    Some(value as u16)
}

fn split_word(text: &[u8]) -> (&[u8], &[u8]) {
    let mut start = 0usize;

    while start < text.len() && text[start] == b' ' {
        start += 1;
    }

    let end = text[start..]
        .iter()
        .position(|&byte| byte == b' ')
        .map(|offset| start + offset)
        .unwrap_or(text.len());
    let mut rest = if end < text.len() { &text[end + 1..] } else { b"" };

    while rest.first() == Some(&b' ') {
        rest = &rest[1..];
    }

    (&text[start..end], rest)
}

fn first_word(text: &[u8]) -> &[u8] {
    split_word(text).0
}

fn nick_from_prefix(prefix: &[u8]) -> &[u8] {
    let end = prefix
        .iter()
        .position(|&byte| byte == b'!' || byte == b'@')
        .unwrap_or(prefix.len());
    &prefix[..end]
}
