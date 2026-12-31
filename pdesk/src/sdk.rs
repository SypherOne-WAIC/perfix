// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! SDK для сторонних приложений PDesk.
//!
//! Perfix не имеет планировщика процессов: сторонняя ELF-программа
//! выполняется синхронно внутри ядра (см. `kernel/src/exec.rs`). Поэтому
//! SDK работает по кооперативной схеме: PDesk открывает настоящее окно
//! рабочего стола и запускает программу, а каждый графический системный
//! вызов программы обслуживает этот модуль.
//!
//! Окно приложения немодальное: пока оно в фокусе, события получает
//! программа, а когда фокус уходит на рабочий стол, `poll` выполняет шаги
//! рабочего стола — окна и док остаются живыми. Приложение при этом
//! просто ждёт следующего события внутри `poll`. После выхода программы
//! управление возвращается обычному циклу рабочего стола.
//!
//! Регистрация приложений выполняется манифестами `APP.MANIFEST` в
//! каталогах `/apps/<имя>/`. PDesk сканирует их при каждом запуске, поэтому
//! иконки в доке и пункты меню перфоратора сохраняются после перезагрузки.

use crate::cursor;
use crate::image;
use crate::window::{self, Window};
use crate::{Key, Mouse, Platform, BUTTON_LEFT, BUTTON_RIGHT};

/// Номер системного вызова PDesk (`int 0x80`, EAX).
///
/// Вызовы Linux i386 занимают младшие номера, поэтому SDK использует
/// отдельный диапазон и не конфликтует с plibc.
pub const SYS_PDESK: u32 = 0x500;

/// Максимальное число сторонних приложений.
pub const MAX_APPS: usize = 8;

const NAME_CAPACITY: usize = 64;
const PATH_CAPACITY: usize = 192;
const CATEGORY_CAPACITY: usize = 32;
const VERSION_CAPACITY: usize = 16;
const MANIFEST_LIMIT: usize = 4096;
const MAX_COMMANDS: usize = 192;
const COMMAND_TEXT: usize = 96;

pub const OP_WINDOW_CREATE: u32 = 1;
pub const OP_WINDOW_SET_TITLE: u32 = 2;
pub const OP_WINDOW_SHOW: u32 = 3;
pub const OP_WINDOW_CLOSE: u32 = 4;
pub const OP_WINDOW_RESIZE: u32 = 5;
pub const OP_WINDOW_MINIMIZE: u32 = 6;
pub const OP_WINDOW_MAXIMIZE: u32 = 7;
pub const OP_DRAW_TEXT: u32 = 8;
pub const OP_DRAW_RECT_FILLED: u32 = 9;
pub const OP_DRAW_RECT: u32 = 10;
pub const OP_DRAW_IMAGE: u32 = 11;
pub const OP_EVENT_POLL: u32 = 12;
pub const OP_REGISTER_APP: u32 = 13;
pub const OP_DOCK_ADD_ICON: u32 = 14;
pub const OP_MENU_ADD_ITEM: u32 = 15;
pub const OP_QUERY_SCREEN: u32 = 16;
pub const OP_BEGIN_FRAME: u32 = 17;
pub const OP_UNREGISTER_APP: u32 = 18;
pub const OP_DRAW_PIXELS: u32 = 19;

/// Аргументы графического вызова. Раскладка совпадает с `pdesk_call`
/// в `plibc/include/pdesk.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Call {
    pub op: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub color: u32,
    pub color2: u32,
    pub flags: u32,
    pub ptr: u32,
    pub len: u32,
}

/// Событие, которое получает приложение.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Event {
    pub kind: i32,
    pub x: i32,
    pub y: i32,
    pub button: i32,
    pub key: i32,
    pub width: i32,
    pub height: i32,
    pub reserved: i32,
}

pub const EVENT_NONE: i32 = 0;
pub const EVENT_MOUSE_MOVE: i32 = 1;
pub const EVENT_MOUSE_DOWN: i32 = 2;
pub const EVENT_MOUSE_UP: i32 = 3;
pub const EVENT_KEY_DOWN: i32 = 4;
pub const EVENT_RESIZE: i32 = 5;
pub const EVENT_CLOSE: i32 = 6;
pub const EVENT_MINIMIZE: i32 = 7;
pub const EVENT_EXPOSE: i32 = 8;

pub const KEY_ENTER: i32 = 0x100;
pub const KEY_BACKSPACE: i32 = 0x101;
pub const KEY_TAB: i32 = 0x102;
pub const KEY_ESCAPE: i32 = 0x103;
pub const KEY_DELETE: i32 = 0x104;
pub const KEY_HOME: i32 = 0x105;
pub const KEY_END: i32 = 0x106;
pub const KEY_UP: i32 = 0x107;
pub const KEY_DOWN: i32 = 0x108;
pub const KEY_LEFT: i32 = 0x109;
pub const KEY_RIGHT: i32 = 0x10A;
pub const KEY_PAGE_UP: i32 = 0x10B;
pub const KEY_PAGE_DOWN: i32 = 0x10C;
pub const KEY_SCREENSHOT: i32 = 0x10D;
pub const KEY_CONTROL: i32 = 0x200;

/// Разобранный манифест стороннего приложения.
#[derive(Clone, Copy)]
pub struct ExternalApp {
    name: [u8; NAME_CAPACITY],
    name_len: usize,
    id: [u8; NAME_CAPACITY],
    id_len: usize,
    version: [u8; VERSION_CAPACITY],
    version_len: usize,
    executable: [u8; PATH_CAPACITY],
    executable_len: usize,
    icon: [u8; PATH_CAPACITY],
    icon_len: usize,
    category: [u8; CATEGORY_CAPACITY],
    category_len: usize,
    show_in_dock: bool,
    show_in_perforator: bool,
    /// Приложение работает только в текстовой консоли и не регистрируется
    /// в PDesk (Dock/Perforator), чтобы не открывать пустое GUI-окно.
    console_only: bool,
}

impl ExternalApp {
    pub const EMPTY: Self = Self {
        name: [0; NAME_CAPACITY],
        name_len: 0,
        id: [0; NAME_CAPACITY],
        id_len: 0,
        version: [0; VERSION_CAPACITY],
        version_len: 0,
        executable: [0; PATH_CAPACITY],
        executable_len: 0,
        icon: [0; PATH_CAPACITY],
        icon_len: 0,
        category: [0; CATEGORY_CAPACITY],
        category_len: 0,
        show_in_dock: false,
        show_in_perforator: false,
        console_only: false,
    };

    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_len]
    }

    pub fn id(&self) -> &[u8] {
        &self.id[..self.id_len]
    }

    pub fn version(&self) -> &[u8] {
        &self.version[..self.version_len]
    }

    pub fn executable(&self) -> &[u8] {
        &self.executable[..self.executable_len]
    }

    pub fn icon_path(&self) -> &[u8] {
        &self.icon[..self.icon_len]
    }

    pub fn category(&self) -> &[u8] {
        &self.category[..self.category_len]
    }

    pub fn show_in_dock(&self) -> bool {
        self.show_in_dock
    }

    pub fn show_in_perforator(&self) -> bool {
        self.show_in_perforator
    }
}

/// Загружает BMP/PNG-иконку из манифеста и уменьшает её до 48x48.
///
/// PDesk хранит готовую поверхность RGB565 и рисует её в доке и меню.
pub fn load_icon(platform: &mut dyn Platform, path: &[u8]) -> Option<image::Surface> {
    let mut surface = image::Surface::allocate(platform, 48, 48)?;

    if image::decode(platform, path, &mut surface, image::Scale::Fit).is_err() {
        return None;
    }

    Some(surface)
}

/// Приложения, зарегистрированные манифестами.
pub struct Registry {
    apps: [ExternalApp; MAX_APPS],
    count: usize,
}

impl Registry {
    pub fn new() -> Self {
        Self {
            apps: [ExternalApp::EMPTY; MAX_APPS],
            count: 0,
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn app(&self, index: usize) -> Option<&ExternalApp> {
        if index < self.count {
            Some(&self.apps[index])
        } else {
            None
        }
    }

    /// Ищет приложение по идентификатору.
    pub fn find(&self, id: &[u8]) -> Option<usize> {
        (0..self.count).find(|&index| self.apps[index].id() == id)
    }

    /// Ищет приложение по команде из терминала.
    ///
    /// Понимает `AppID`, `AppName`, полный путь к ELF, имя файла с `.elf`
    /// и без него, а также имя каталога приложения в `/apps`.
    pub fn find_command(&self, command: &[u8]) -> Option<usize> {
        let command = trim(command);
        let command = match command
            .iter()
            .position(|&byte| byte == b' ' || byte == b'\t')
        {
            Some(index) => &command[..index],
            None => command,
        };

        if command.is_empty() {
            return None;
        }

        for index in 0..self.count {
            let app = &self.apps[index];

            if app.id() == command
                || app.name() == command
                || app.executable() == command
            {
                return Some(index);
            }

            let executable = app.executable();
            let name = basename(executable);

            if name == command {
                return Some(index);
            }

            if let Some(stem) = name.strip_suffix(b".elf") {
                if stem == command {
                    return Some(index);
                }
            }

            if let Some(parent) = parent_name(executable) {
                if parent == command {
                    return Some(index);
                }
            }
        }

        None
    }

    /// Сканирует `/apps/*/APP.MANIFEST` и заполняет реестр.
    pub fn scan(&mut self, platform: &mut dyn Platform) {
        let mut entries = [crate::DirEntry::EMPTY; 64];
        let count = match platform.list_directory(b"/apps", &mut entries) {
            Ok(count) => count.min(entries.len()),
            Err(_) => return,
        };

        for entry in &entries[..count] {
            if !entry.is_dir {
                continue;
            }

            let mut path = [0u8; PATH_CAPACITY];
            let length = push_path(&mut path, 0, b"/apps/");
            let length = push_path(&mut path, length, entry.name());
            let length = push_path(&mut path, length, b"/APP.MANIFEST");

            let _ = self.load(platform, &path[..length]);
        }
    }

    /// Читает манифест по пути и добавляет приложение.
    ///
    /// Повторная регистрация того же `AppID` не создаёт дубликат.
    pub fn load(&mut self, platform: &mut dyn Platform, path: &[u8]) -> Result<usize, i32> {
        let size = platform.file_size(path).map_err(|_| -1)? as usize;

        if size == 0 || size > MANIFEST_LIMIT {
            return Err(-1);
        }

        let mut buffer = [0u8; MANIFEST_LIMIT];
        let read = platform
            .read_file_range(path, 0, &mut buffer[..size])
            .map_err(|_| -1)?;
        let app = parse_manifest(&buffer[..read]).ok_or(-1)?;

        if app.console_only {
            // Текстовые приложения запускаются оболочкой, не PDesk.
            return Err(-1);
        }

        if let Some(index) = self.find(app.id()) {
            return Ok(index);
        }

        if self.count >= MAX_APPS {
            return Err(-1);
        }

        let index = self.count;
        self.apps[index] = app;
        self.count += 1;
        Ok(index)
    }
}

/// Разбирает текст `APP.MANIFEST`.
///
/// Формат — строки `Ключ: значение`. Обязательны `AppName`, `AppID` и
/// `Executable`; остальные поля имеют значения по умолчанию.
pub fn parse_manifest(data: &[u8]) -> Option<ExternalApp> {
    let mut app = ExternalApp::EMPTY;
    let mut has_name = false;
    let mut has_id = false;
    let mut has_exec = false;
    let mut has_dock = false;
    let mut has_menu = false;

    for line in data.split(|&byte| byte == b'\n') {
        let line = trim(line);

        if line.is_empty() || line[0] == b'#' {
            continue;
        }

        let Some(colon) = line.iter().position(|&byte| byte == b':') else {
            continue;
        };

        let key = trim(&line[..colon]);
        let value = trim(&line[colon + 1..]);

        match key {
            b"AppName" | b"Name" => {
                app.name_len = copy_into(&mut app.name, value);
                has_name = app.name_len > 0;
            }
            b"AppID" | b"ID" => {
                app.id_len = copy_into(&mut app.id, value);
                has_id = app.id_len > 0;
            }
            b"Version" => {
                app.version_len = copy_into(&mut app.version, value);
            }
            b"Executable" | b"Exec" => {
                app.executable_len = copy_into(&mut app.executable, value);
                has_exec = app.executable_len > 0;
            }
            b"Icon" => {
                app.icon_len = copy_into(&mut app.icon, value);
            }
            b"Category" => {
                app.category_len = copy_into(&mut app.category, value);
            }
            b"ShowInDock" => {
                app.show_in_dock = parse_bool(value);
                has_dock = true;
            }
            b"ShowInPerforator" => {
                app.show_in_perforator = parse_bool(value);
                has_menu = true;
            }
            b"Console" => {
                app.console_only = parse_bool(value);
            }
            _ => {}
        }
    }

    if !(has_name && has_id && has_exec) {
        return None;
    }

    if !has_dock {
        app.show_in_dock = true;
    }

    if !has_menu {
        app.show_in_perforator = true;
    }

    Some(app)
}

fn parse_bool(value: &[u8]) -> bool {
    matches!(value, b"true" | b"True" | b"TRUE" | b"1" | b"yes" | b"on")
}

/// Последняя компонента пути (имя файла).
fn basename(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&byte| byte == b'/') {
        Some(index) => &path[index + 1..],
        None => path,
    }
}

/// Имя каталога, в котором лежит файл (`/apps/example/App.elf` → `example`).
fn parent_name(path: &[u8]) -> Option<&[u8]> {
    let end = path.iter().rposition(|&byte| byte == b'/')?;

    if end == 0 {
        return None;
    }

    let start = path[..end].iter().rposition(|&byte| byte == b'/').map_or(0, |i| i + 1);

    Some(&path[start..end])
}

fn trim(mut bytes: &[u8]) -> &[u8] {
    while let Some((&first, rest)) = bytes.split_first() {
        if first == b' ' || first == b'\t' || first == b'\r' {
            bytes = rest;
        } else {
            break;
        }
    }

    while let Some((&last, rest)) = bytes.split_last() {
        if last == b' ' || last == b'\t' || last == b'\r' {
            bytes = rest;
        } else {
            break;
        }
    }

    bytes
}

fn copy_into(target: &mut [u8], value: &[u8]) -> usize {
    let length = value.len().min(target.len());
    target[..length].copy_from_slice(&value[..length]);
    length
}

fn push_path(target: &mut [u8], length: usize, value: &[u8]) -> usize {
    let copy = value.len().min(target.len().saturating_sub(length));
    target[length..length + copy].copy_from_slice(&value[..copy]);
    length + copy
}

#[derive(Clone, Copy)]
struct Command {
    op: u8,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
    color2: u32,
    len: u16,
    /// Адрес пиксельного буфера для [`CMD_PIXELS`].
    ptr: u32,
    /// Байтов между строками пиксельного буфера.
    stride: u32,
    /// Формат пикселей [`CMD_PIXELS`].
    format: u32,
    text: [u8; COMMAND_TEXT],
}

impl Command {
    const EMPTY: Self = Self {
        op: 0,
        x: 0,
        y: 0,
        w: 0,
        h: 0,
        color: 0,
        color2: 0,
        len: 0,
        ptr: 0,
        stride: 0,
        format: 0,
        text: [0; COMMAND_TEXT],
    };
}

const CMD_FILL: u8 = 1;
const CMD_RECT: u8 = 2;
const CMD_TEXT: u8 = 3;
const CMD_IMAGE: u8 = 4;
const CMD_PIXELS: u8 = 5;

#[derive(Clone, Copy)]
enum Mode {
    None,
    Move(i32, i32),
    Resize(window::Edge, window::Rect, i32, i32),
}

struct Session {
    window: Window,
    title: [u8; window::TITLE_CAPACITY],
    title_len: usize,
    visible: bool,
    minimized: bool,
    maximized: bool,
    saved: (i32, i32, i32, i32),
    screen_width: i32,
    screen_height: i32,
    background: u32,
    commands: [Command; MAX_COMMANDS],
    command_count: usize,
    platform: *mut dyn Platform,
    closed: bool,
    mouse: Mouse,
    mode: Mode,
    press: Option<(i32, i32)>,
    image: Option<image::Surface>,
    /// Где окно было нарисовано в прошлом кадре.
    drawn_rect: Option<window::Rect>,
    /// Для какого прямоугольника сохранён фон из-под окна.
    snapshot_rect: Option<window::Rect>,
    /// Указатель с сохранением фона под ним.
    cursor: cursor::Cursor,
    /// Окно приложения на переднем плане.
    focused: bool,
    /// Фокус запрошен, но фон под окном ещё не снят.
    pending_activation: bool,
    /// После возврата фокуса нужно заново прочитать состояние мыши.
    resync_mouse: bool,
}

static mut SESSION: Option<Session> = None;

fn session() -> Option<&'static mut Session> {
    unsafe { (&mut *core::ptr::addr_of_mut!(SESSION)).as_mut() }
}

/// Есть ли сейчас активная сессия стороннего приложения.
pub(crate) fn active() -> bool {
    session().is_some()
}

/// Окно стороннего приложения сейчас на переднем плане.
pub(crate) fn focused() -> bool {
    session().map_or(false, |session| session.focused)
}

/// Запрашивает фокус для окна приложения.
pub(crate) fn request_focus() {
    let Some(session) = session() else {
        return;
    };

    if session.focused || session.closed {
        return;
    }

    // Свёрнутое окно разворачиваем, иначе фокус ушёл бы в никуда.
    session.visible = true;
    session.minimized = false;

    session.focused = true;
    session.pending_activation = true;
    session.resync_mouse = true;
    session.drawn_rect = None;
    session.snapshot_rect = None;
}

/// Был ли запрошен фокус, но фон ещё не снят.
pub(crate) fn activation_pending() -> bool {
    session().map_or(false, |session| session.pending_activation)
}

/// Завершает передачу фокуса: снимает фон из-под окна.
///
/// Вызывается рабочим столом после того, как он перерисовал себя без
/// окна приложения. Снимок делается уже с готового фона, поэтому
/// перетаскивание окна потом возвращает правильные пиксели.
pub(crate) fn activate(platform: &mut dyn Platform) {
    let Some(session) = session() else {
        return;
    };

    if !session.pending_activation {
        return;
    }

    session.pending_activation = false;

    if !session.visible {
        return;
    }

    let rect = window_rect(&session.window);
    session.snapshot_rect = None;

    if rect.width > 0
        && rect.height > 0
        && rect.width as usize <= crate::DRAG_BACKGROUND_WIDTH
        && rect.height as usize <= crate::DRAG_BACKGROUND_HEIGHT
    {
        let background = crate::drag_background();
        crate::read_drag_strip(platform, background, rect, rect);
        session.snapshot_rect = Some(rect);
    }

    session.drawn_rect = Some(rect);
}

/// Рисует окно приложения, пока оно не в фокусе.
///
/// Рабочий стол вызывает это после заливки фона и до отрисовки своих
/// окон, поэтому окно приложения оказывается под ними.
pub(crate) fn paint_unfocused(platform: &mut dyn Platform) {
    let Some(session) = session() else {
        return;
    };

    if !session.visible || session.focused {
        return;
    }

    session.render_content(platform, None);
}

/// Находится ли точка в видимом окне приложения.
pub(crate) fn window_contains(x: i32, y: i32) -> bool {
    session().map_or(false, |session| {
        session.visible && session.window.contains(x, y)
    })
}

fn work_area_height(screen_height: i32) -> i32 {
    (screen_height - 100).max(120)
}

/// Начинает сессию для приложения. Вызывается перед запуском ELF.
pub fn begin_session(
    platform: &mut dyn Platform,
    app: &ExternalApp,
    screen_width: i32,
    screen_height: i32,
) {
    let width = 480.min((screen_width - 16).max(160));
    let height = 320.min(work_area_height(screen_height));
    let mut window = Window::centered(
        screen_width,
        work_area_height(screen_height),
        width,
        height,
        b"Application",
    );
    window.set_title(app.name());

    let mut title = [0u8; window::TITLE_CAPACITY];
    let title_len = app.name().len().min(title.len());
    title[..title_len].copy_from_slice(&app.name()[..title_len]);

    // Ссылка на платформу живёт весь запуск программы; сессия хранит
    // только сырой указатель и не удерживает заимствование.
    let pointer: *mut dyn Platform = unsafe { core::mem::transmute(platform) };

    unsafe {
        *core::ptr::addr_of_mut!(SESSION) = Some(Session {
            window,
            title,
            title_len,
            visible: true,
            minimized: false,
            maximized: false,
            saved: (0, 0, 0, 0),
            screen_width,
            screen_height,
            background: crate::WINDOW_COLOR,
            commands: [Command::EMPTY; MAX_COMMANDS],
            command_count: 0,
            platform: pointer,
            closed: false,
            mouse: Mouse::default(),
            mode: Mode::None,
            press: None,
            image: None,
            drawn_rect: None,
            snapshot_rect: None,
            cursor: cursor::Cursor::new(0, 0),
            focused: true,
            pending_activation: false,
            resync_mouse: true,
        });
    }
}

/// Завершает сессию и освобождает её состояние.
pub fn end_session() {
    unsafe {
        *core::ptr::addr_of_mut!(SESSION) = None;
    }
}

/// Запускает внешнее приложение в модальной графической сессии.
pub fn run(
    platform: &mut dyn Platform,
    app: &ExternalApp,
    screen_width: i32,
    screen_height: i32,
) -> i32 {
    begin_session(platform, app, screen_width, screen_height);
    let result = platform.launch_program(app.executable());
    end_session();
    result
}

/// Запускает программу по пути, когда манифест приложения неизвестен.
///
/// Используется хост-вызовом `0x510`: ring-3 pdesk передаёт только путь
/// ELF, а ядро создаёт для него такую же графическую сессию SDK.
pub fn run_executable(
    platform: &mut dyn Platform,
    executable: &[u8],
    screen_width: i32,
    screen_height: i32,
) -> i32 {
    let mut app = ExternalApp::EMPTY;
    let name = basename(executable);
    app.name_len = copy_into(&mut app.name, name);
    app.id_len = copy_into(&mut app.id, name);
    app.executable_len = copy_into(&mut app.executable, executable);
    app.show_in_dock = false;
    app.show_in_perforator = false;
    run(platform, &app, screen_width, screen_height)
}

/// Обработчик системного вызова `int 0x80` с номером [`SYS_PDESK`].
///
/// # Safety
///
/// `call` должен указывать на корректную структуру [`Call`].
pub unsafe fn dispatch(call: *mut Call) -> i32 {
    if call.is_null() {
        return -1;
    }

    let call = unsafe { &*call };

    match call.op {
        OP_REGISTER_APP | OP_DOCK_ADD_ICON | OP_MENU_ADD_ITEM => register(call),
        OP_UNREGISTER_APP => unregister(call),
        _ => match session() {
            Some(session) => session.handle(call),
            None => -1,
        },
    }
}

/// Удаляет регистрацию: стирает файл манифеста.
///
/// Иконка и пункт меню исчезнут после следующего запуска PDesk, потому что
/// именно манифест является источником регистрации.
fn unregister(call: &Call) -> i32 {
    let Some(session) = session() else {
        return -1;
    };
    let platform = unsafe { &mut *session.platform };
    let path = unsafe { bytes(call.ptr, call.len) };

    if path.is_empty() || path.len() > PATH_CAPACITY {
        return -1;
    }

    match platform.remove_path(path) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

fn register(call: &Call) -> i32 {
    let Some(session) = session() else {
        return -1;
    };
    let platform = unsafe { &mut *session.platform };
    let path = unsafe { bytes(call.ptr, call.len) };

    if path.is_empty() || path.len() > PATH_CAPACITY {
        return -1;
    }

    let mut registry = Registry::new();

    match registry.load(platform, path) {
        Ok(index) => {
            let app = &registry.apps[index];

            match call.op {
                OP_DOCK_ADD_ICON if !app.show_in_dock => -1,
                OP_MENU_ADD_ITEM if !app.show_in_perforator => -1,
                _ => 0,
            }
        }
        Err(code) => code,
    }
}

unsafe fn bytes<'a>(pointer: u32, length: u32) -> &'a [u8] {
    if pointer == 0 || length == 0 {
        return &[];
    }

    // Программа и ядро используют одно адресное пространство.
    unsafe { core::slice::from_raw_parts(pointer as *const u8, length as usize) }
}

impl Session {
    fn platform(&mut self) -> &mut dyn Platform {
        unsafe { &mut *self.platform }
    }

    fn handle(&mut self, call: &Call) -> i32 {
        match call.op {
            OP_WINDOW_CREATE => self.create(call),
            OP_WINDOW_SET_TITLE => {
                let title = unsafe { bytes(call.ptr, call.len) };
                self.set_title(title);
                0
            }
            OP_WINDOW_SHOW => {
                self.visible = true;
                self.minimized = false;
                self.render();
                0
            }
            OP_WINDOW_CLOSE => {
                self.closed = true;
                self.visible = false;
                self.focused = false;
                self.pending_activation = false;
                self.hide();
                0
            }
            OP_WINDOW_RESIZE => {
                self.resize(call.w.max(1), call.h.max(1));
                self.render();
                0
            }
            OP_WINDOW_MINIMIZE => {
                self.minimized = true;
                self.visible = false;
                self.focused = false;
                self.pending_activation = false;
                self.hide();
                0
            }
            OP_WINDOW_MAXIMIZE => {
                self.toggle_maximize();
                self.render();
                0
            }
            OP_DRAW_TEXT => self.push_text(call),
            OP_DRAW_RECT_FILLED => self.push_rect(call, CMD_FILL),
            OP_DRAW_RECT => self.push_rect(call, CMD_RECT),
            OP_DRAW_IMAGE => self.push_image(call),
            OP_DRAW_PIXELS => self.push_pixels(call),
            OP_EVENT_POLL => self.poll(call.ptr as *mut Event, call.len),
            OP_QUERY_SCREEN => {
                (self.screen_width & 0xFFFF) | ((self.screen_height & 0xFFFF) << 16)
            }
            OP_BEGIN_FRAME => {
                self.command_count = 0;
                0
            }
            _ => -1,
        }
    }

    fn create(&mut self, call: &Call) -> i32 {
        let width = if call.w > 0 { call.w } else { self.window.width };
        let height = if call.h > 0 { call.h } else { self.window.height };
        let width = width.clamp(160, self.screen_width.max(160));
        let height = height.clamp(120, work_area_height(self.screen_height).max(120));

        self.window.width = width;
        self.window.height = height;

        if call.x != 0 || call.y != 0 {
            self.window.x = call.x;
            self.window.y = call.y;
        }

        let (x, y) = self.window.clamped_position(
            self.window.x,
            self.window.y,
            self.screen_width,
            self.screen_height,
        );
        self.window.x = x;
        self.window.y = y;

        if call.color != 0 {
            self.background = call.color & 0x00FF_FFFF;
        }

        let title = unsafe { bytes(call.ptr, call.len) };

        if !title.is_empty() {
            self.set_title(title);
        }

        self.visible = true;
        self.minimized = false;
        0
    }

    fn set_title(&mut self, title: &[u8]) {
        let length = title.len().min(self.title.len());
        self.title[..length].copy_from_slice(&title[..length]);
        self.title_len = length;
        self.window.set_title(&self.title[..length]);
    }

    fn resize(&mut self, width: i32, height: i32) {
        self.window.width = width.clamp(160, self.screen_width.max(160));
        self.window.height = height.clamp(120, self.screen_height.max(120));
        let (x, y) = self.window.clamped_position(
            self.window.x,
            self.window.y,
            self.screen_width,
            self.screen_height,
        );
        self.window.x = x;
        self.window.y = y;
    }

    fn toggle_maximize(&mut self) {
        if self.maximized {
            let (x, y, width, height) = self.saved;
            self.window.x = x;
            self.window.y = y;
            self.window.width = width;
            self.window.height = height;
            self.maximized = false;
        } else {
            self.saved = (
                self.window.x,
                self.window.y,
                self.window.width,
                self.window.height,
            );
            self.window.x = 0;
            self.window.y = 0;
            self.window.width = self.screen_width;
            self.window.height = work_area_height(self.screen_height);
            self.maximized = true;
        }
    }

    fn push(&mut self, command: Command) -> i32 {
        if self.command_count >= self.commands.len() {
            return -1;
        }

        self.commands[self.command_count] = command;
        self.command_count += 1;
        0
    }

    fn push_text(&mut self, call: &Call) -> i32 {
        let text = unsafe { bytes(call.ptr, call.len) };
        let mut command = Command::EMPTY;
        command.op = CMD_TEXT;
        command.x = call.x;
        command.y = call.y;
        command.color = call.color;
        command.color2 = call.color2;
        command.len = text.len().min(COMMAND_TEXT) as u16;
        command.text[..command.len as usize].copy_from_slice(&text[..command.len as usize]);
        self.push(command)
    }

    fn push_rect(&mut self, call: &Call, op: u8) -> i32 {
        let mut command = Command::EMPTY;
        command.op = op;
        command.x = call.x;
        command.y = call.y;
        command.w = call.w;
        command.h = call.h;
        command.color = call.color;
        self.push(command)
    }

    fn push_image(&mut self, call: &Call) -> i32 {
        let path = unsafe { bytes(call.ptr, call.len) };
        let platform = unsafe { &mut *self.platform };

        if self.image.is_none() {
            match image::Surface::allocate(platform, 256, 256) {
                Some(surface) => self.image = Some(surface),
                None => return -1,
            }
        }

        let surface = match self.image.as_mut() {
            Some(surface) => surface,
            None => return -1,
        };

        if !surface.resize(256, 256) {
            return -1;
        }

        if image::decode(platform, path, surface, image::Scale::Fit).is_err() {
            return -1;
        }

        let mut command = Command::EMPTY;
        command.op = CMD_IMAGE;
        command.x = call.x;
        command.y = call.y;
        command.w = call.w;
        command.h = call.h;
        self.push(command)
    }

    /// Ставит в очередь копирование пиксельного буфера приложения.
    ///
    /// Буфер читается во время отрисовки кадра, поэтому он должен
    /// оставаться в памяти до возврата из `pdesk_event_poll`.
    fn push_pixels(&mut self, call: &Call) -> i32 {
        if call.ptr == 0 || call.w <= 0 || call.h <= 0 {
            return -1;
        }

        let width = call.w as u32;
        let bytes_per_pixel = match call.flags {
            image::PIXELS_RGB565 => 2u32,
            image::PIXELS_RGB888 => 3u32,
            image::PIXELS_XRGB8888 => 4u32,
            _ => return -1,
        };

        let Some(row_bytes) = width.checked_mul(bytes_per_pixel) else {
            return -1;
        };
        let stride = if call.len == 0 { row_bytes } else { call.len };

        if stride < row_bytes {
            return -1;
        }

        let mut command = Command::EMPTY;
        command.op = CMD_PIXELS;
        command.x = call.x;
        command.y = call.y;
        command.w = call.w;
        command.h = call.h;
        command.ptr = call.ptr;
        command.stride = stride;
        command.format = call.flags;
        self.push(command)
    }

    /// Возвращает на экран фон под окном, нарисованным в прошлом кадре.
    fn restore_drawn(&mut self, platform: &mut dyn Platform) {
        let Some(old) = self.drawn_rect else {
            return;
        };

        if self.snapshot_rect == Some(old) {
            let background = crate::drag_background();
            crate::write_drag_strip(platform, background, old, old);
        } else {
            platform.fill_rect(
                old.x,
                old.y,
                old.width,
                old.height,
                crate::DESKTOP_COLOR,
            );
        }
    }

    /// Убирает окно с экрана, возвращая сохранённый фон.
    fn hide(&mut self) {
        let platform = unsafe { &mut *self.platform };
        self.cursor.erase(platform);
        self.restore_drawn(platform);

        self.drawn_rect = None;
        self.snapshot_rect = None;
        self.draw_cursor(platform);
        platform.present();
    }

    /// Восстанавливает фон под прошлым окном и снимает его под новым.
    ///
    /// Без этого при перетаскивании окна SDK остаются шлейфы: сессия
    /// рисует только само окно и не знает, что было под ним.
    fn prepare_window(&mut self, platform: &mut dyn Platform) {
        let rect = window_rect(&self.window);

        if self.drawn_rect == Some(rect) {
            return;
        }

        self.restore_drawn(platform);
        self.snapshot_rect = None;

        if rect.width > 0
            && rect.height > 0
            && rect.width as usize <= crate::DRAG_BACKGROUND_WIDTH
            && rect.height as usize <= crate::DRAG_BACKGROUND_HEIGHT
        {
            let background = crate::drag_background();
            crate::read_drag_strip(platform, background, rect, rect);
            self.snapshot_rect = Some(rect);
        }

        self.drawn_rect = Some(rect);
    }

    /// Рисует рамку и содержимое окна без указателя.
    fn render_content(
        &mut self,
        platform: &mut dyn Platform,
        hover: Option<window::Control>,
    ) {
        if !self.visible {
            return;
        }

        self.window.paint(platform, self.maximized, hover);

        let area = self.window.content();
        platform.fill_rect(area.x, area.y, area.width, area.height, self.background);

        for index in 0..self.command_count {
            let command = self.commands[index];
            self.draw_command(platform, &command, area);
        }
    }

    /// Полная перерисовка окна приложения вместе с указателем.
    fn render(&mut self) {
        if !self.visible {
            return;
        }

        let platform = unsafe { &mut *self.platform };
        self.cursor.erase(platform);
        self.prepare_window(platform);

        let hover = self.control_hover();
        self.render_content(platform, hover);

        self.draw_cursor(platform);
        platform.present();
    }

    fn control_hover(&self) -> Option<window::Control> {
        self.window.control_at(self.mouse.x, self.mouse.y)
    }

    fn draw_command(
        &mut self,
        platform: &mut dyn Platform,
        command: &Command,
        area: window::Rect,
    ) {
        match command.op {
            CMD_FILL => {
                let rect = clip(
                    area,
                    window::Rect {
                        x: area.x + command.x,
                        y: area.y + command.y,
                        width: command.w,
                        height: command.h,
                    },
                );

                if rect.width > 0 && rect.height > 0 {
                    platform.fill_rect(rect.x, rect.y, rect.width, rect.height, command.color);
                }
            }
            CMD_RECT => {
                let rect = window::Rect {
                    x: area.x + command.x,
                    y: area.y + command.y,
                    width: command.w,
                    height: command.h,
                };
                let clipped = clip(area, rect);

                if clipped.width <= 0 || clipped.height <= 0 {
                    return;
                }

                platform.fill_rect(clipped.x, clipped.y, clipped.width, 1, command.color);
                platform.fill_rect(
                    clipped.x,
                    clipped.y + clipped.height - 1,
                    clipped.width,
                    1,
                    command.color,
                );
                platform.fill_rect(clipped.x, clipped.y, 1, clipped.height, command.color);
                platform.fill_rect(
                    clipped.x + clipped.width - 1,
                    clipped.y,
                    1,
                    clipped.height,
                    command.color,
                );
            }
            CMD_TEXT => {
                let text = &command.text[..command.len as usize];
                let width = crate::terminal::CHAR_WIDTH;
                let height = crate::terminal::CHAR_HEIGHT;

                for (index, &byte) in text.iter().enumerate() {
                    let x = area.x + command.x + index as i32 * width;
                    let y = area.y + command.y;

                    if x < area.x
                        || x + width > area.x + area.width
                        || y < area.y
                        || y + height > area.y + area.height
                    {
                        continue;
                    }

                    platform.draw_text(x, y, &[byte], command.color, command.color2);
                }
            }
            CMD_IMAGE => {
                if let Some(surface) = &self.image {
                    image::blit_fit(
                        platform,
                        surface,
                        area.x + command.x,
                        area.y + command.y,
                        command.w,
                        command.h,
                    );
                }
            }
            CMD_PIXELS => {
                let rect = window::Rect {
                    x: area.x + command.x,
                    y: area.y + command.y,
                    width: command.w,
                    height: command.h,
                };
                let clipped = clip(area, rect);

                if clipped.width > 0 && clipped.height > 0 {
                    image::blit_pixels(
                        platform,
                        command.ptr,
                        command.stride as usize,
                        command.format,
                        (clipped.x - rect.x) as usize,
                        (clipped.y - rect.y) as usize,
                        clipped.x,
                        clipped.y,
                        clipped.width as usize,
                        clipped.height as usize,
                    );
                }
            }
            _ => {}
        }
    }

    /// Рисует тот же указатель, что и рабочий стол.
    fn draw_cursor(&mut self, platform: &mut dyn Platform) {
        self.cursor.x = self.mouse.x;
        self.cursor.y = self.mouse.y;
        self.cursor.draw(platform);
    }

    /// Ожидает событие для приложения.
    ///
    /// `timeout_ms == 0` — ждать до первого события.
    fn poll(&mut self, out: *mut Event, timeout_ms: u32) -> i32 {
        if out.is_null() {
            return -1;
        }

        if self.closed {
            self.write_event(out, EVENT_CLOSE, 0, 0, 0, 0);
            return 1;
        }

        let start = self.platform().ticks();
        let per_second = self.platform().ticks_per_second().max(1);
        let deadline = start.saturating_add(per_second * timeout_ms as u64 / 1000);
        let mut rendered = false;

        loop {
            if self.closed {
                self.write_event(out, EVENT_CLOSE, 0, 0, 0, 0);
                return 1;
            }

            if !self.focused {
                // Приложение в фоне: отдаём процессор рабочему столу.
                // Программа остаётся приостановленной внутри poll и
                // продолжит работу, когда окно снова получит фокус.
                let platform = unsafe { &mut *self.platform };
                self.cursor.erase(platform);
                crate::pump_desktop(platform);

                if crate::desktop_quit_requested() {
                    self.closed = true;
                    self.write_event(out, EVENT_CLOSE, 0, 0, 0, 0);
                    return 1;
                }

                if !self.focused {
                    self.platform().idle();
                    continue;
                }

                rendered = false;
            }

            if self.resync_mouse {
                let mouse = self.platform().mouse();
                self.mouse = mouse;
                self.resync_mouse = false;
                rendered = false;
            }

            if self.visible && !rendered {
                self.render();
                rendered = true;
            }

            if let Some(key) = self.platform().read_key() {
                if key == Key::Quit {
                    self.closed = true;
                    self.write_event(out, EVENT_CLOSE, 0, 0, 0, 0);
                    return 1;
                }

                let code = key_code(key);
                self.write_event(out, EVENT_KEY_DOWN, 0, 0, 0, code);
                return 1;
            }

            let mouse = self.platform().mouse();

            if let Some(event) = self.update_mouse(mouse) {
                if self.visible {
                    self.render();
                }

                unsafe {
                    core::ptr::write(out, event);
                }

                return 1;
            }

            if timeout_ms > 0 && self.platform().ticks() >= deadline {
                return 0;
            }

            self.platform().idle();
        }
    }

    fn write_event(&self, out: *mut Event, kind: i32, x: i32, y: i32, button: i32, key: i32) {
        let mut event = self.event(kind, x, y, button);
        event.key = key;

        unsafe {
            core::ptr::write(out, event);
        }
    }

    fn update_mouse(&mut self, mouse: Mouse) -> Option<Event> {
        let moved = mouse.x != self.mouse.x || mouse.y != self.mouse.y;
        let previous = self.mouse;
        let left_was = previous.buttons & BUTTON_LEFT != 0;
        let left_is = mouse.buttons & BUTTON_LEFT != 0;
        let right_was = previous.buttons & BUTTON_RIGHT != 0;
        let right_is = mouse.buttons & BUTTON_RIGHT != 0;
        self.mouse = mouse;

        // Нажатие мимо окна передаёт управление рабочему столу.
        // Если рабочий стол ещё не активен (сессия запущена из ring-3
        // pdesk через хост-вызов), окно остаётся модальным.
        if crate::desktop_active()
            && ((left_is && !left_was) || (right_is && !right_was))
            && !self.window.contains(mouse.x, mouse.y)
        {
            self.focused = false;
            self.pending_activation = false;
            self.mode = Mode::None;
            self.press = None;
            self.drawn_rect = None;
            self.snapshot_rect = None;
            crate::sync_desktop_mouse(previous);
            return None;
        }

        let area = self.window.content();
        let local_x = mouse.x - area.x;
        let local_y = mouse.y - area.y;
        let inside_client = area.contains(mouse.x, mouse.y);

        match self.mode {
            Mode::Move(dx, dy) if left_is => {
                let (x, y) = self.window.clamped_position(
                    mouse.x - dx,
                    mouse.y - dy,
                    self.screen_width,
                    self.screen_height,
                );
                self.window.x = x;
                self.window.y = y;
                return Some(self.event(EVENT_MOUSE_MOVE, local_x, local_y, 0));
            }
            Mode::Move(..) => self.mode = Mode::None,
            Mode::Resize(edge, origin, start_x, start_y) => {
                if left_is {
                    let rect = window::resize_rect(
                        origin,
                        edge,
                        mouse.x - start_x,
                        mouse.y - start_y,
                        160,
                        120,
                        self.screen_width,
                        self.screen_height,
                    );
                    self.window.set_geometry(rect);
                    return Some(self.event(EVENT_RESIZE, local_x, local_y, 0));
                }

                self.mode = Mode::None;
                return Some(self.event(EVENT_RESIZE, local_x, local_y, 0));
            }
            Mode::None => {}
        }

        if left_is && !left_was && self.window.contains(mouse.x, mouse.y) {
            if let Some(control) = self.window.control_at(mouse.x, mouse.y) {
                match control {
                    window::Control::Close => {
                        self.closed = true;
                        self.visible = false;
                        self.focused = false;
                        self.pending_activation = false;
                        self.hide();
                        return Some(self.event(EVENT_CLOSE, local_x, local_y, 0));
                    }
                    window::Control::Maximize => {
                        self.toggle_maximize();
                        return Some(self.event(EVENT_RESIZE, local_x, local_y, 0));
                    }
                    window::Control::Minimize => {
                        self.minimized = true;
                        self.visible = false;
                        self.focused = false;
                        self.pending_activation = false;
                        self.hide();
                        return Some(self.event(EVENT_MINIMIZE, local_x, local_y, 0));
                    }
                }
            }

            if let Some(edge) = self.window.resize_edge_at(mouse.x, mouse.y) {
                let origin = window_rect(&self.window);
                self.mode = Mode::Resize(edge, origin, mouse.x, mouse.y);
                return None;
            }

            if self.window.contains_title(mouse.x, mouse.y) {
                self.mode = Mode::Move(mouse.x - self.window.x, mouse.y - self.window.y);
                return None;
            }
        }

        if left_is && !left_was && inside_client {
            self.press = Some((local_x, local_y));
            return Some(self.event(EVENT_MOUSE_DOWN, local_x, local_y, 1));
        }

        if right_is && !right_was && inside_client {
            return Some(self.event(EVENT_MOUSE_DOWN, local_x, local_y, 2));
        }

        if !left_is && left_was {
            if let Some((x, y)) = self.press.take() {
                if inside_client {
                    return Some(self.event(EVENT_MOUSE_UP, local_x, local_y, 1));
                }

                return Some(self.event(EVENT_MOUSE_UP, x, y, 1));
            }
        }

        if moved {
            return Some(self.event(EVENT_MOUSE_MOVE, local_x, local_y, 0));
        }

        None
    }

    fn event(&self, kind: i32, x: i32, y: i32, button: i32) -> Event {
        let area = self.window.content();
        Event {
            kind,
            x,
            y,
            button,
            key: 0,
            width: area.width,
            height: area.height,
            reserved: 0,
        }
    }
}

fn window_rect(window: &Window) -> window::Rect {
    window::Rect {
        x: window.x,
        y: window.y,
        width: window.width,
        height: window.height,
    }
}

fn key_code(key: Key) -> i32 {
    match key {
        Key::Char(byte) => byte as i32,
        Key::Enter => KEY_ENTER,
        Key::Backspace => KEY_BACKSPACE,
        Key::Tab => KEY_TAB,
        Key::Escape => KEY_ESCAPE,
        Key::Delete => KEY_DELETE,
        Key::Home => KEY_HOME,
        Key::End => KEY_END,
        Key::ArrowUp => KEY_UP,
        Key::ArrowDown => KEY_DOWN,
        Key::ArrowLeft => KEY_LEFT,
        Key::ArrowRight => KEY_RIGHT,
        Key::PageUp => KEY_PAGE_UP,
        Key::PageDown => KEY_PAGE_DOWN,
        Key::Control(byte) => KEY_CONTROL + byte as i32,
        Key::LayoutChanged => KEY_CONTROL + 0x7F,
        Key::Quit => KEY_ESCAPE,
        Key::Screenshot => KEY_SCREENSHOT,
    }
}

fn clip(area: window::Rect, rect: window::Rect) -> window::Rect {
    let left = rect.x.max(area.x);
    let top = rect.y.max(area.y);
    let right = (rect.x + rect.width).min(area.x + area.width);
    let bottom = (rect.y + rect.height).min(area.y + area.height);

    window::Rect {
        x: left,
        y: top,
        width: (right - left).max(0),
        height: (bottom - top).max(0),
    }
}

