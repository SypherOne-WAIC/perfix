// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! pdesk — графическая оболочка Perfix.
//!
//! Оболочка собирается как отдельный crate `pdesk` и ничего не знает о
//! внутренностях ядра: всё взаимодействие идёт через трейт [`Platform`],
//! который ядро реализует в `kernel/src/gui.rs`. Благодаря этому pdesk
//! можно собрать отдельно от ядра.
//!
//! В оболочке есть рабочий стол, док в стиле macOS с часами и несколько
//! окон-приложений: терминал pterm, графический браузер Perfbrowse, тетрис
//! и змейка. Окна можно перетаскивать за заголовок, сворачивать,
//! разворачивать на весь экран и закрывать (кнопки справа, как в Windows).
//! Левая иконка дока (перфоратор) открывает меню со всеми программами,
//! кнопкой выключения и выходом в консольную оболочку.

#![no_std]

mod image;
mod locale;
mod logo;
mod login;
mod screenshot;
mod timezone;

pub mod browser;
pub mod clipboard;
pub mod cursor;
pub mod dock;
pub mod editor;
pub mod fmgr;
pub mod hostabi;
pub mod installer;
pub mod store;
pub mod mp3;
pub mod music;
pub mod paint;
pub mod pirc;
pub mod preferences;
pub mod pview;
pub mod sdk;
pub mod snake;
pub mod terminal;
pub mod tetris;
pub mod window;

/// GUI-приложения оболочки.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum App {
    Terminal,
    Browser,
    Files,
    Pview,
    Paint,
    Tetris,
    Snake,
    Editor,
    Music,
    Irc,
    Preferences,
    Store,
    Installer,
}

impl App {
    /// Все приложения в порядке иконок дока.
    ///
    /// Установщик всегда последний: на установленной системе он скрывается
    /// простым уменьшением количества видимых приложений на единицу.
    pub const ALL: [App; 13] = [
        App::Terminal,
        App::Browser,
        App::Files,
        App::Pview,
        App::Paint,
        App::Tetris,
        App::Snake,
        App::Editor,
        App::Music,
        App::Irc,
        App::Preferences,
        App::Store,
        App::Installer,
    ];

    /// Номер приложения (индекс в [`App::ALL`]).
    pub const fn index(self) -> usize {
        match self {
            App::Terminal => 0,
            App::Browser => 1,
            App::Files => 2,
            App::Pview => 3,
            App::Paint => 4,
            App::Tetris => 5,
            App::Snake => 6,
            App::Editor => 7,
            App::Music => 8,
            App::Irc => 9,
            App::Preferences => 10,
            App::Store => 11,
            App::Installer => 12,
        }
    }

    /// Заголовок окна приложения.
    pub fn title(self) -> &'static [u8] {
        use locale::{tr, Text};

        match self {
            App::Terminal => tr(Text::AppTerminal),
            App::Browser => tr(Text::AppBrowser),
            App::Files => tr(Text::AppFiles),
            App::Pview => tr(Text::AppPview),
            App::Paint => tr(Text::AppPaint),
            App::Tetris => tr(Text::AppTetris),
            App::Snake => tr(Text::AppSnake),
            App::Editor => tr(Text::AppEditor),
            App::Music => tr(Text::AppMusic),
            App::Irc => tr(Text::AppIrc),
            App::Preferences => tr(Text::AppPreferences),
            App::Store => b"PfPak Store",
            App::Installer => tr(Text::AppInstaller),
        }
    }

    /// Размер окна приложения (ширина, высота) в пикселях.
    pub const fn size(self) -> (i32, i32) {
        let chrome_width = 2 * (window::BORDER + window::PADDING);
        let chrome_height =
            2 * window::BORDER + window::TITLE_HEIGHT + 2 * window::PADDING;

        match self {
            App::Terminal => (
                terminal::COLS as i32 * terminal::CHAR_WIDTH + chrome_width,
                terminal::ROWS as i32 * terminal::CHAR_HEIGHT + chrome_height,
            ),
            App::Browser => (
                browser::CONTENT_WIDTH + chrome_width,
                browser::CONTENT_HEIGHT + chrome_height,
            ),
            App::Files => (
                fmgr::CONTENT_WIDTH + chrome_width,
                fmgr::CONTENT_HEIGHT + chrome_height,
            ),
            App::Pview => (
                pview::CONTENT_WIDTH + chrome_width,
                pview::CONTENT_HEIGHT + chrome_height,
            ),
            App::Paint => (
                paint::CONTENT_WIDTH + chrome_width,
                paint::CONTENT_HEIGHT + chrome_height,
            ),
            App::Tetris => (
                tetris::CONTENT_WIDTH + chrome_width,
                tetris::CONTENT_HEIGHT + chrome_height,
            ),
            App::Snake => (
                snake::CONTENT_WIDTH + chrome_width,
                snake::CONTENT_HEIGHT + chrome_height,
            ),
            App::Editor => (
                editor::CONTENT_WIDTH + chrome_width,
                editor::CONTENT_HEIGHT + chrome_height,
            ),
            App::Music => (
                music::CONTENT_WIDTH + chrome_width,
                music::CONTENT_HEIGHT + chrome_height,
            ),
            App::Irc => (
                pirc::CONTENT_WIDTH + chrome_width,
                pirc::CONTENT_HEIGHT + chrome_height,
            ),
            App::Preferences => (
                preferences::CONTENT_WIDTH + chrome_width,
                preferences::CONTENT_HEIGHT + chrome_height,
            ),
            App::Store => (680 + chrome_width, 470 + chrome_height),
            App::Installer => (
                installer::CONTENT_WIDTH + chrome_width,
                installer::CONTENT_HEIGHT + chrome_height,
            ),
        }
    }

    /// Минимальный размер окна при изменении размера мышью.
    ///
    /// Игры и редактор рассчитаны на фиксированное игровое поле или
    /// знакоместа, поэтому меньше своего содержимого они не становятся.
    /// Остальные приложения сами подстраивают разметку под клиентскую
    /// область и могут сжиматься сильнее.
    pub const fn min_size(self) -> (i32, i32) {
        let chrome_width = 2 * (window::BORDER + window::PADDING);
        let chrome_height =
            2 * window::BORDER + window::TITLE_HEIGHT + 2 * window::PADDING;

        let (width, height) = match self {
            App::Terminal => (24 * terminal::CHAR_WIDTH, 8 * terminal::CHAR_HEIGHT),
            App::Browser => (320, 160),
            App::Files => (fmgr::CONTENT_WIDTH, 220),
            App::Pview => (420, 300),
            App::Paint => (paint::CONTENT_WIDTH, paint::CONTENT_HEIGHT),
            App::Tetris => (tetris::CONTENT_WIDTH, tetris::CONTENT_HEIGHT),
            App::Snake => (snake::CONTENT_WIDTH, snake::CONTENT_HEIGHT),
            App::Editor => (480, 300),
            // PMusic рисует текст и список по фиксированным координатам,
            // поэтому меньше своего содержимого окно не становится.
            App::Music => (music::CONTENT_WIDTH, music::CONTENT_HEIGHT),
            // pIRC рассчитан на фиксированную сетку 640x440: при меньшем
            // размере поля и строка ввода перестают помещаться, поэтому
            // окно нельзя уменьшить ниже исходного.
            App::Irc => (pirc::CONTENT_WIDTH, pirc::CONTENT_HEIGHT),
            // Настройки рассчитаны на фиксированную сетку: окно нельзя
            // уменьшить ниже исходного размера.
            App::Preferences => (preferences::CONTENT_WIDTH, preferences::CONTENT_HEIGHT),
            App::Store => (680, 470),
            App::Installer => (installer::CONTENT_WIDTH, installer::CONTENT_HEIGHT),
        };

        (width + chrome_width, height + chrome_height)
    }
}

/// Клавиша, которую понимает оболочка.
///
/// Ядро переводит скан-коды PS/2 в эти события и само отвечает за
/// переключение раскладки клавиатуры.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Печатный символ в кодировке CP866.
    Char(u8),
    Enter,
    Backspace,
    Tab,
    Escape,
    Delete,
    Home,
    End,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    PageUp,
    PageDown,
    /// Ctrl+<буква>; буква всегда латинская в нижнем регистре.
    Control(u8),
    /// Сменилась раскладка клавиатуры.
    LayoutChanged,
    /// Запрос на выход из оболочки (Ctrl+Q).
    Quit,
    /// Снимок экрана (Print Screen).
    Screenshot,
}

/// Состояние мыши в пиксельных координатах экрана.
#[derive(Clone, Copy, Default)]
pub struct Mouse {
    pub x: i32,
    pub y: i32,
    pub buttons: u8,
}

/// Левая кнопка мыши.
pub const BUTTON_LEFT: u8 = 0x01;
/// Правая кнопка мыши.
pub const BUTTON_RIGHT: u8 = 0x02;
/// Средняя кнопка мыши.
pub const BUTTON_MIDDLE: u8 = 0x04;

/// Версия графической оболочки.
pub const VERSION: &str = "0.4.2";

/// Цвета рабочего стола и окон в формате 0x00RRGGBB.
pub const DESKTOP_COLOR: u32 = 0x001b2b38;
pub const WINDOW_COLOR: u32 = 0x000c0c0c;
pub const BORDER_COLOR: u32 = 0x005a6a7a;
pub const TITLE_COLOR: u32 = 0x002c5a7c;
pub const TITLE_TEXT_COLOR: u32 = 0x00ffffff;
pub const TEXT_COLOR: u32 = 0x00d0d0d0;
pub const PROMPT_COLOR: u32 = 0x0060e080;

/// Результат выполнения команды оболочки в окне pterm.
#[derive(Clone, Copy, Default)]
pub struct CommandResult {
    /// Сколько байт вывода записано в буфер (строки через `\n`).
    pub length: usize,
    /// Длина нового приглашения оболочки.
    pub prompt_length: usize,
    /// Команда работала на полном экране: нужна полная перерисовка.
    pub fullscreen: bool,
}

/// Раздел ext4, доступный установщику.
#[derive(Clone, Copy, Default)]
pub struct InstallTarget {
    /// Номер раздела в таблице MBR (с единицы).
    pub number: u32,
    /// Размер раздела в секторах.
    pub sectors: u32,
    /// Раздел уже содержит ext4.
    pub ext4: bool,
    /// Индекс блочного устройства.
    pub device: u32,
    /// Диск целиком без таблицы разделов: доступна кнопка создания MBR.
    pub needs_mbr: bool,
}

/// Ошибка установки Perfix.
///
/// Ядро возвращает код, а текст на нужном языке выбирает оболочка —
/// поэтому сообщение не зависит от языка ядра.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    NoPayload,
    PartitionNotFound,
    NotExt4,
    NotMbr,
    NoGap,
    MountFailed,
    KernelWriteFailed,
    BootWriteFailed,
    CoreWriteFailed,
    GrubConfigWriteFailed,
    MarkerWriteFailed,
    AccountsWriteFailed,
    SystemFilesWriteFailed,
    InvalidCredentials,
    FormatFailed,
    MbrExists,
    DiskTooSmall,
    CreateMbrFailed,
}

impl InstallError {
    /// Текст ошибки на текущем языке интерфейса.
    pub fn message(self) -> &'static [u8] {
        use locale::{tr, Text};

        match self {
            InstallError::NoPayload => tr(Text::ErrNoPayload),
            InstallError::PartitionNotFound => tr(Text::ErrPartitionNotFound),
            InstallError::NotExt4 => tr(Text::ErrNotExt4),
            InstallError::NotMbr => tr(Text::ErrNotMbr),
            InstallError::NoGap => tr(Text::ErrNoGap),
            InstallError::MountFailed => tr(Text::ErrMountFailed),
            InstallError::KernelWriteFailed => tr(Text::ErrKernelWriteFailed),
            InstallError::BootWriteFailed => tr(Text::ErrBootWriteFailed),
            InstallError::CoreWriteFailed => tr(Text::ErrCoreWriteFailed),
            InstallError::GrubConfigWriteFailed => tr(Text::ErrGrubConfigWriteFailed),
            InstallError::MarkerWriteFailed => tr(Text::ErrMarkerWriteFailed),
            InstallError::AccountsWriteFailed => tr(Text::ErrAccountsWriteFailed),
            InstallError::SystemFilesWriteFailed => tr(Text::ErrSystemFilesWriteFailed),
            InstallError::InvalidCredentials => tr(Text::ErrInvalidCredentials),
            InstallError::FormatFailed => tr(Text::ErrFormatFailed),
            InstallError::MbrExists => tr(Text::ErrMbrExists),
            InstallError::DiskTooSmall => tr(Text::ErrDiskTooSmall),
            InstallError::CreateMbrFailed => tr(Text::ErrCreateMbrFailed),
        }
    }
}

/// Максимальная длина имени в списке файлового менеджера.
pub const FILE_NAME_CAPACITY: usize = 128;

/// Запись каталога для файлового менеджера.
#[derive(Clone, Copy)]
pub struct DirEntry {
    pub name: [u8; FILE_NAME_CAPACITY],
    pub name_len: usize,
    pub is_dir: bool,
    pub size: u64,
}

impl DirEntry {
    pub const EMPTY: Self = Self {
        name: [0; FILE_NAME_CAPACITY],
        name_len: 0,
        is_dir: false,
        size: 0,
    };

    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
}

/// Раздел на боковой панели файлового менеджера.
#[derive(Clone, Copy)]
pub struct DiskEntry {
    pub name: [u8; 8],
    pub name_len: usize,
    /// 0 — другой, 1 — exFAT, 2 — ext4.
    pub kind: u8,
    pub sectors: u32,
}

impl DiskEntry {
    pub const EMPTY: Self = Self {
        name: [0; 8],
        name_len: 0,
        kind: 0,
        sectors: 0,
    };

    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
}

/// Результат загрузки текстового файла для GUI-редактора.
#[derive(Clone, Copy, Default)]
pub struct LoadedText {
    /// Сколько байт текста записано в буфер.
    pub length: usize,
    /// Файл уже существовал (иначе это новый файл).
    pub existed: bool,
    /// Файл не поместился в буфер и был обрезан.
    pub truncated: bool,
    /// Длина абсолютного пути, записанного во второй буфер.
    pub path_length: usize,
}

/// Интерфейс, через который pdesk работает с железом.
///
/// Реализуется ядром Perfix; при необходимости можно подставить заглушку,
/// например для проверки оболочки на хосте.
pub trait Platform {
    /// Размер экрана в пикселях.
    fn screen_size(&mut self) -> (i32, i32);

    /// Код языка из `/etc/locale` (`en`, `ru`, `be`, `pf`).
    ///
    /// Оболочка применяет его при запуске; неизвестный код означает
    /// английский.
    fn locale(&mut self) -> &'static [u8] {
        b"en"
    }

    /// Заливает прямоугольник.
    fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32);

    /// Рисует рамку толщиной в один пиксель.
    fn draw_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32);

    /// Рисует строку шрифтом 8x16.
    fn draw_text(&mut self, x: i32, y: i32, text: &[u8], foreground: u32, background: u32);

    /// Читает цвет пикселя.
    fn read_pixel(&mut self, x: i32, y: i32) -> u32;

    /// Записывает цвет пикселя.
    fn write_pixel(&mut self, x: i32, y: i32, color: u32);

    /// Сохраняет прямоугольник экрана в буфер (по строкам, без отступа).
    fn read_rect(&mut self, x: i32, y: i32, width: i32, height: i32, out: &mut [u32]);

    /// Возвращает прямоугольник экрана из буфера [`Platform::read_rect`].
    fn write_rect(&mut self, x: i32, y: i32, width: i32, height: i32, data: &[u32]);

    /// Показывает подготовленный кадр на экране.
    ///
    /// Платформа может рисовать в теневой буфер и переносить его сюда
    /// целиком, чтобы на экран не попадали промежуточные состояния окон.
    fn present(&mut self) {}

    /// Следующее нажатие клавиши, если оно есть.
    fn read_key(&mut self) -> Option<Key>;

    /// Текущее состояние мыши.
    fn mouse(&mut self) -> Mouse;

    /// Текущий часовой пояс в минутах относительно UTC.
    fn timezone_minutes(&mut self) -> i32 {
        0
    }

    /// Есть ли сохранённый пояс в `/etc/timezone`.
    fn timezone_saved(&mut self) -> bool {
        false
    }

    /// Устанавливает часовой пояс и сохраняет его в `/etc/timezone`.
    ///
    /// Возвращает `false`, если сохранить файл не удалось: смещение всё
    /// равно остаётся применённым до перезагрузки.
    fn set_timezone_minutes(&mut self, minutes: i32) -> bool {
        let _ = minutes;
        false
    }

    /// Записывает в `out` сводку о системе (строки `label: value`) и
    /// возвращает длину текста. Используется вкладкой About.
    fn system_info(&mut self, out: &mut [u8]) -> usize {
        let _ = out;
        0
    }

    /// Записывает в `out` текущее приглашение оболочки (раскладка и каталог)
    /// и возвращает его длину.
    fn prompt(&mut self, out: &mut [u8]) -> usize;

    /// Выполняет команду консольной оболочки Perfix.
    ///
    /// Вывод построчно пишется в `output` через `\n`, новое приглашение —
    /// в `prompt`. Обычные команды выполняются ядром в виртуальной консоли,
    /// полноэкранные (tedit, mouse, диагностика, выключение) — на настоящем
    /// экране; в этом случае нужно перерисовать весь рабочий стол.
    fn run_command(
        &mut self,
        command: &[u8],
        output: &mut [u8],
        prompt: &mut [u8],
    ) -> CommandResult;

    /// Это интерактивная программа, которой нужен терминал в окне pterm?
    ///
    /// По умолчанию все команды выполняются через [`Platform::run_command`].
    /// Ядро Perfix возвращает `true` для ELF-программ.
    fn is_interactive_command(&mut self, command: &[u8]) -> bool {
        let _ = command;
        false
    }

    /// Выполняет интерактивную программу прямо в окне терминала.
    ///
    /// Программа получает клавиатуру и выводит текст в `terminal`, которая
    /// рисует экран в клиентской области `area`. Возвращённый результат
    /// используется так же, как результат [`Platform::run_command`].
    fn run_interactive(
        &mut self,
        command: &[u8],
        terminal: &mut terminal::Terminal,
        area: window::Rect,
    ) -> CommandResult {
        let _ = (terminal, area);
        let mut output = [0u8; 1];
        let mut prompt = [0u8; 1];
        self.run_command(command, &mut output, &mut prompt)
    }

    /// Нужно ли спрашивать пароль суперпользователя для `elev`.
    ///
    /// На установочном носителе без учётных записей сеанс уже имеет права
    /// суперпользователя, и пароль не запрашивается.
    fn super_password_required(&mut self) -> bool;

    /// Требуется ли вход в систему перед запуском рабочего стола.
    fn login_required(&mut self) -> bool;

    /// Проверяет логин и пароль и открывает сеанс при успехе.
    fn authenticate(&mut self, login: &[u8], password: &[u8]) -> bool;

    /// Выполняет команду с правами суперпользователя.
    ///
    /// `command` — текст после `elev`, `password` — введённый пароль.
    /// Неверный пароль возвращает сообщение в `output`, команда при этом
    /// не выполняется.
    fn run_elevated_command(
        &mut self,
        command: &[u8],
        password: &[u8],
        output: &mut [u8],
        prompt: &mut [u8],
    ) -> CommandResult;

    /// Перечисляет каталог по абсолютному пути (`/dsk/a1/...`).
    fn list_directory(
        &mut self,
        path: &[u8],
        out: &mut [DirEntry],
    ) -> Result<usize, &'static [u8]>;

    /// Заполняет `out` разделами, доступными файловому менеджеру.
    fn disk_list(&mut self, out: &mut [DiskEntry]) -> usize;

    /// Создаёт каталог по абсолютному пути.
    fn create_directory(&mut self, path: &[u8]) -> Result<(), &'static [u8]>;

    /// Удаляет файл или пустой каталог.
    fn remove_path(&mut self, path: &[u8]) -> Result<(), &'static [u8]>;

    /// Переименовывает файл или пустой каталог.
    fn rename_path(
        &mut self,
        source: &[u8],
        destination: &[u8],
    ) -> Result<(), &'static [u8]>;

    /// Копирует файл (`moving == false`) или перемещает его.
    fn copy_path(
        &mut self,
        source: &[u8],
        destination: &[u8],
        moving: bool,
    ) -> Result<(), &'static [u8]>;

    /// Выключает компьютер (кнопка Shutdown в меню дока).
    ///
    /// Возвращает `false`, если выключить питание не удалось.
    fn shutdown(&mut self) -> bool;

    /// Перезагружает машину. `false` — перезагрузка недоступна.
    fn reboot(&mut self) -> bool {
        false
    }

    /// Записывает текущие время и дату для часов в доке.
    ///
    /// Формат — две строки через `\n`: `HH:MM` и `DD.MM.YYYY`.
    /// Возвращает длину или 0, если время недоступно.
    fn clock(&mut self, out: &mut [u8]) -> usize;

    /// Монотонный счётчик тактов (TSC) для игровых таймеров.
    fn ticks(&mut self) -> u64;

    /// Сколько тактов [`Platform::ticks`] проходит за секунду.
    ///
    /// Ядро калибрует это значение по RTC при первом обращении.
    fn ticks_per_second(&mut self) -> u64;

    /// Заполняет `out` списком разделов ext4, доступных для установки.
    ///
    /// Возвращает количество записей.
    fn install_targets(&mut self, out: &mut [InstallTarget]) -> usize;

    /// Создаёт на диске таблицу MBR с одним разделом на весь диск.
    ///
    /// Вызывается только для цели с `needs_mbr`. После успеха список
    /// целей нужно запросить заново: на диске появится раздел.
    fn create_mbr(&mut self, device: u32) -> Result<(), InstallError> {
        let _ = device;
        Err(InstallError::CreateMbrFailed)
    }

    /// Устанавливает Perfix на раздел с указанным номером.
    ///
    /// При `format` раздел сначала форматируется в ext4 (данные теряются).
    /// `locale` — код языка, который нужно записать в `/etc/locale`.
    /// `Ok(())` — ядро и GRUB записаны; иначе возвращается код ошибки.
    fn install_perfix(
        &mut self,
        partition_number: u32,
        format: bool,
        username: &[u8],
        password: &[u8],
        super_password: &[u8],
        timezone_minutes: i32,
        locale: &[u8],
    ) -> Result<(), InstallError>;

    /// Включает PC Speaker на указанной частоте.
    ///
    /// `hz == 0` выключает звук. Платформа без динамика игнорирует вызов.
    fn speaker_tone(&mut self, hz: u32) {
        let _ = hz;
    }

    /// Записывает домашний каталог текущего пользователя.
    ///
    /// Возвращает длину пути или 0, если вход в систему не выполнялся
    /// (например, на установочном носителе).
    fn home_dir(&mut self, out: &mut [u8]) -> usize {
        let _ = out;
        0
    }

    /// Доступен ли установщик Perfix.
    ///
    /// На уже установленной системе он скрыт из дока и меню.
    fn installer_available(&mut self) -> bool {
        true
    }

    /// Возвращает размер двоичного файла.
    fn file_size(&mut self, name: &[u8]) -> Result<u64, &'static [u8]> {
        let _ = name;
        Err(locale::tr(locale::Text::ErrFileAccess))
    }

    /// Читает часть двоичного файла по смещению.
    fn read_file_range(
        &mut self,
        name: &[u8],
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, &'static [u8]> {
        let _ = (name, offset, out);
        Err(locale::tr(locale::Text::ErrFileAccess))
    }

    /// Выделяет буфер для изображений. Память освобождается при выходе
    /// из pdesk.
    fn allocate_buffer(&mut self, size: usize) -> Option<&'static mut [u8]> {
        let _ = size;
        None
    }

    /// Загружает текстовый файл для GUI-редактора.
    ///
    /// Текст пишется в `out` (CP866), абсолютный путь — в `path`.
    /// Отсутствующий файл — это не ошибка: возвращается пустой текст
    /// с `existed == false`.
    fn load_text_file(
        &mut self,
        name: &[u8],
        out: &mut [u8],
        path: &mut [u8],
    ) -> Result<LoadedText, &'static [u8]>;

    /// Сохраняет текст GUI-редактора (CP866) в файл по абсолютному пути.
    ///
    /// Возвращает размер записанного UTF-8 текста в байтах.
    fn save_text_file(&mut self, path: &[u8], text: &[u8]) -> Result<usize, &'static [u8]>;

    /// Сохраняет двоичный файл (например, картинку Paint) по абсолютному пути.
    ///
    /// Текст не перекодируется: байты пишутся как есть. Возвращает размер
    /// записанного файла.
    fn save_binary_file(
        &mut self,
        path: &[u8],
        data: &[u8],
    ) -> Result<usize, &'static [u8]> {
        let _ = (path, data);
        Err(locale::tr(locale::Text::ErrFileAccess))
    }

    /// Загружает страницу Perfbrowse и возвращает её текст (CP866/ASCII).
    ///
    /// Ошибка — статическая строка для строки состояния браузера.
    fn browse(&mut self, url: &[u8], out: &mut [u8]) -> Result<usize, &'static [u8]> {
        let _ = (url, out);
        Err(locale::tr(locale::Text::ErrBrowserUnavailable))
    }

    /// Загружает произвольный ресурс (HTML или картинку) и возвращает
    /// только тело ответа.
    ///
    /// В отличие от [`Platform::browse`], содержимое не преобразуется в
    /// текст: графический браузер сам разбирает HTML и декодирует
    /// изображения. `allow_truncate` разрешает обрезать слишком большой
    /// ответ (для страниц); для картинок обрезанный поток бесполезен и
    /// должен считаться ошибкой.
    fn fetch_resource(
        &mut self,
        url: &[u8],
        out: &mut [u8],
        allow_truncate: bool,
    ) -> Result<usize, &'static [u8]> {
        let _ = (url, out, allow_truncate);
        Err(locale::tr(locale::Text::ErrBrowserUnavailable))
    }

    /// Отправляет форму методом POST и возвращает тело ответа.
    ///
    /// `body` — уже закодированные `application/x-www-form-urlencoded`
    /// данные. Ошибка — статическая строка для строки состояния.
    fn submit_resource(
        &mut self,
        url: &[u8],
        body: &[u8],
        out: &mut [u8],
        allow_truncate: bool,
    ) -> Result<usize, &'static [u8]> {
        let _ = (url, body, out, allow_truncate);
        Err(locale::tr(locale::Text::ErrBrowserUnavailable))
    }

    /// Устанавливает постоянное TCP-соединение с хостом.
    ///
    /// `host` — имя (разрешается через DNS) или IPv4-адрес. В отличие от
    /// [`Platform::fetch_resource`], соединение остаётся открытым, пока
    /// приложение не вызовет [`Platform::tcp_close`]. Ошибка — статическая
    /// строка: `no network device`, `cannot resolve host` или
    /// `cannot connect`.
    fn tcp_connect(&mut self, host: &[u8], port: u16) -> Result<(), &'static [u8]> {
        let _ = (host, port);
        Err(b"tcp unsupported")
    }

    /// Отправляет данные в открытое TCP-соединение.
    fn tcp_send(&mut self, data: &[u8]) -> bool {
        let _ = data;
        false
    }

    /// Забирает уже принятые данные из TCP-соединения.
    ///
    /// Возвращает количество байт; 0 означает, что данных пока нет.
    fn tcp_receive(&mut self, out: &mut [u8]) -> usize {
        let _ = out;
        0
    }

    /// Закрыл ли удалённый хост соединение.
    fn tcp_peer_closed(&mut self) -> bool {
        false
    }

    /// Закрывает TCP-соединение.
    fn tcp_close(&mut self) {}

    /// Открывает TCP-соединение и выполняет поверх него TLS 1.3.
    ///
    /// `host` используется для SNI и проверки имени в сертификате. Если
    /// `allow_expired` истинно, срок действия сертификатов не проверяется
    /// (подпись, имя и доверие к корню остаются обязательными). После
    /// успешного вызова обмен идёт через [`Platform::tls_send`] и
    /// [`Platform::tls_receive`]. Ошибка — статическая строка с причиной.
    fn tls_connect(
        &mut self,
        host: &[u8],
        port: u16,
        allow_expired: bool,
    ) -> Result<(), &'static [u8]> {
        let _ = (host, port, allow_expired);
        Err(b"tls unsupported")
    }

    /// Отправляет данные в TLS-соединение.
    fn tls_send(&mut self, data: &[u8]) -> bool {
        let _ = data;
        false
    }

    /// Неблокирующее чтение расшифрованных данных из TLS-соединения.
    ///
    /// Возвращает 0, если данных пока нет. Не должна задерживать интерфейс.
    fn tls_receive(&mut self, out: &mut [u8]) -> usize {
        let _ = out;
        0
    }

    /// Закрыл ли удалённый хост TLS-соединение.
    fn tls_peer_closed(&mut self) -> bool {
        false
    }

    /// Закрывает TLS-соединение и лежащий под ним TCP.
    fn tls_close(&mut self) {}

    /// Запускает ELF-программу и ждёт её завершения.
    ///
    /// Используется SDK сторонних приложений: ядро загружает статический
    /// ELF32 (`ET_EXEC`, i386) и передаёт ему управление. Пока программа
    /// работает, каждый её графический вызов обслуживает [`sdk::dispatch`].
    /// Возвращает 0 при успехе и отрицательный код ошибки.
    fn launch_program(&mut self, path: &[u8]) -> i32 {
        let _ = path;
        -1
    }

    /// Вызывается, когда событий нет: позволяет ядру не грузить процессор.
    fn idle(&mut self) {}
}

/// Причина выхода из оболочки.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExitReason {
    /// Пользователь закрыл оболочку: Ctrl+Q, `exit` в pterm или пункт
    /// "Exit to shell" в меню дока.
    Quit,
}

/// Какие области экрана нужно перерисовать.
///
/// Порядок вариантов задаёт приоритет:
/// `None < Cursor < Chrome < Window < Windows < Full`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Repaint {
    None,
    Cursor,
    /// Док, меню и часы (без окон).
    Chrome,
    /// Только изменённое окно приложения (без очистки фона).
    Window,
    /// Все окна без заливки всего рабочего стола.
    Windows,
    /// Весь рабочий стол.
    Full,
}

/// Результат обработки нажатия клавиши рабочим столом.
enum KeyOutcome {
    Ignore,
    Redraw,
    /// Нужно перерисовать все окна (например, открылось новое).
    Windows,
    /// Нужна полная перерисовка (команда работала на всём экране).
    Fullscreen,
    Quit,
}

/// Период падения фигуры в тетрисе.
const TETRIS_PERIOD_MS: u64 = 700;
/// Период шага змейки.
const SNAKE_PERIOD_MS: u64 = 200;
/// Зазор между окном и краем экрана.
const SCREEN_MARGIN: i32 = 8;

/// Высота рабочей области над доком.
fn work_height(screen_height: i32) -> i32 {
    (screen_height - dock::DOCK_HEIGHT - dock::DOCK_MARGIN - SCREEN_MARGIN).max(120)
}

/// Подгоняет размер окна приложения под разрешение framebufferа.
///
/// Окно не должно выходить за экран или прятаться под доком: на маленьких
/// разрешениях (например, 800x600) высокие окна вроде терминала сжимаются
/// по высоте, а на больших остаются привычного размера.
fn fit_size(app: App, screen_width: i32, screen_height: i32) -> (i32, i32) {
    let (preferred_width, preferred_height) = app.size();
    let (min_width, min_height) = app.min_size();
    let work_height = work_height(screen_height);

    let mut width = preferred_width.min((screen_width - SCREEN_MARGIN).max(1));
    let mut height = preferred_height.min(work_height);

    // Минимум важен для игр, но не может быть больше рабочей области.
    if width < min_width {
        width = min_width.min(screen_width);
    }

    if height < min_height {
        height = min_height.min(work_height);
    }

    (width, height)
}

/// Окно приложения и его состояние на рабочем столе.
struct AppWindow {
    window: window::Window,
    open: bool,
    maximized: bool,
    /// Размеры окна до разворачивания: (x, y, ширина, высота).
    saved: (i32, i32, i32, i32),
}

/// Действие контекстного меню дока.
#[derive(Clone, Copy)]
enum ContextAction {
    /// Убрать встроенное приложение из дока.
    Remove(usize),
    /// Вернуть встроенное приложение в док.
    Restore(usize),
}

/// Открытое контекстное меню с одной командой.
#[derive(Clone, Copy)]
struct ContextMenu {
    action: ContextAction,
    rect: dock::Rect,
}

impl AppWindow {
    fn new(app: App, screen_width: i32, screen_height: i32, open: bool) -> Self {
        let (width, height) = fit_size(app, screen_width, screen_height);
        let window = window::Window::centered(
            screen_width,
            work_height(screen_height),
            width,
            height,
            app.title(),
        );

        Self {
            saved: (window.x, window.y, width, height),
            window,
            open,
            maximized: false,
        }
    }

    /// Разворачивает окно на весь экран или возвращает прежние размеры.
    fn toggle_maximize(&mut self, screen_width: i32, screen_height: i32) {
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
            self.window.width = screen_width;
            self.window.height = screen_height;
            self.maximized = true;
        }
    }
}

/// Состояние рабочего стола оболочки.
struct Desktop {
    screen_width: i32,
    screen_height: i32,
    /// Окна приложений в порядке [`App::ALL`].
    windows: [AppWindow; 13],
    /// Сколько приложений видно в доке и меню (установщик скрывается).
    app_count: usize,
    /// Активное приложение: получает клавиатуру и рисуется поверх остальных.
    focus: App,
    terminal: terminal::Terminal,
    browser: browser::Browser,
    tetris: tetris::Tetris,
    snake: snake::Snake,
    files: fmgr::Fmgr,
    pview: pview::Pview,
    paint: paint::Paint,
    editor: editor::Editor,
    music: music::Music,
    pirc: pirc::Pirc,
    preferences: preferences::Preferences,
    store: store::Store,
    installer: installer::Installer,
    cursor: cursor::Cursor,
    /// Док с иконками приложений.
    dock: dock::Dock,
    /// Какие встроенные приложения убраны из дока.
    dock_hidden: [bool; dock::APP_COUNT],
    /// Открытое контекстное меню иконки или меню перфоратора.
    context: Option<ContextMenu>,
    /// Указатель наведён на пункт контекстного меню.
    context_hover: bool,
    /// Открыто ли меню лончера-перфоратора.
    menu_open: bool,
    /// Элемент дока или меню под указателем.
    hover: Option<dock::Hover>,
    /// Кнопка управления окна под указателем.
    control_hover: Option<(App, window::Control)>,
    /// Запрошен выход в консольную оболочку.
    quit_requested: bool,
    /// Запрошен снимок экрана (Print Screen).
    screenshot_requested: bool,
    /// Время и дата для часов в доке ("HH:MM\nDD.MM.YYYY").
    clock: [u8; 20],
    clock_len: usize,
    /// Счётчик циклов до следующего чтения RTC.
    clock_ticks: u32,
    last_mouse: Mouse,
    /// Перетаскивание окна: приложение и смещение указателя в заголовке.
    drag: Option<(App, i32, i32)>,
    /// Изменение размера: приложение, край, геометрия при нажатии и точка нажатия.
    resize: Option<(App, window::Edge, window::Rect, i32, i32)>,
    /// Новый размер окна, который нужно отрисовать в этом кадре.
    pending_resize: Option<(App, window::Rect)>,
    /// Момент следующего шага игр (в тактах TSC).
    next_tetris: u64,
    next_snake: u64,
    /// Окно, которое нужно перерисовать отдельно (шаг игры).
    dirty_app: Option<App>,
    /// Область, которую перед перерисовкой окон нужно залить фоном
    /// рабочего стола (старое место окна или закрытого меню).
    damage: Option<window::Rect>,
    /// Фон, снятый из-под перетаскиваемого окна.
    drag_background_rect: Option<window::Rect>,
    /// Новое положение окна, которое нужно отрисовать в этом кадре.
    pending_drag: Option<(App, i32, i32)>,
    /// Команда после `elev`, ожидающая пароль суперпользователя.
    pending_super: Option<([u8; terminal::COLS], usize)>,
    /// Цвет фона рабочего стола.
    background: u32,
    /// Заранее уменьшенная фотография на весь экран (RGB565).
    wallpaper: Option<image::Surface>,
    /// Путь к выбранной фотографии для `~/.pdesk.conf`.
    wallpaper_path: [u8; WALLPAPER_CAPACITY],
    wallpaper_path_len: usize,
    /// Сторонние приложения из `/apps/*/APP.MANIFEST`.
    external: sdk::Registry,
    /// Иконки сторонних приложений, уменьшенные до размера дока.
    external_icons: [Option<image::Surface>; sdk::MAX_APPS],
    /// BMP-иконки встроенных приложений (и перфоратора) из /usr/share/pdesk/icons.
    builtin_icons: [Option<image::Surface>; dock::BUILTIN_ICON_SLOTS],
    /// Включено ли автоскрытие дока.
    dock_autohide: bool,
    /// Виден ли док прямо сейчас.
    dock_shown: bool,
    /// Какие сторонние приложения сейчас запущены.
    external_running: [bool; sdk::MAX_APPS],
}

/// Ёмкость пути к фотографии на рабочем столе.
const WALLPAPER_CAPACITY: usize = 512;

/// Максимальный размер окна, которое можно перетаскивать.
pub(crate) const DRAG_BACKGROUND_WIDTH: usize = 1024;
pub(crate) const DRAG_BACKGROUND_HEIGHT: usize = 768;
const DRAG_BACKGROUND_AREA: usize = DRAG_BACKGROUND_WIDTH * DRAG_BACKGROUND_HEIGHT;

/// Фон под перетаскиваемым окном.
///
/// Хранится отдельно от [`Desktop`], потому что рабочий стол создаётся на
/// стеке, а несколько мегабайт фона туда класть нельзя.
static mut DRAG_BACKGROUND: [u32; DRAG_BACKGROUND_AREA] = [0; DRAG_BACKGROUND_AREA];

pub(crate) fn drag_background() -> &'static mut [u32] {
    let background = core::ptr::addr_of_mut!(DRAG_BACKGROUND);

    unsafe { &mut (&mut *background)[..] }
}

/// Части `a`, не покрытые `b`. Оба прямоугольника одного размера.
fn difference_rects(a: window::Rect, b: window::Rect) -> [Option<window::Rect>; 4] {
    let top_height = (b.y - a.y).clamp(0, a.height);
    let bottom_start = (b.y + b.height - a.y).clamp(0, a.height);
    let middle_top = b.y.max(a.y);
    let middle_bottom = (b.y + b.height).min(a.y + a.height);
    let left_width = (b.x - a.x).clamp(0, a.width);
    let right_start = (b.x + b.width - a.x).clamp(0, a.width);

    [
        (top_height > 0).then_some(window::Rect {
            x: a.x,
            y: a.y,
            width: a.width,
            height: top_height,
        }),
        (bottom_start < a.height).then_some(window::Rect {
            x: a.x,
            y: a.y + bottom_start,
            width: a.width,
            height: a.height - bottom_start,
        }),
        (middle_bottom > middle_top && left_width > 0).then_some(window::Rect {
            x: a.x,
            y: middle_top,
            width: left_width,
            height: middle_bottom - middle_top,
        }),
        (middle_bottom > middle_top && right_start < a.width).then_some(window::Rect {
            x: a.x + right_start,
            y: middle_top,
            width: a.width - right_start,
            height: middle_bottom - middle_top,
        }),
    ]
}

/// Возвращает часть сохранённого фона на экран.
pub(crate) fn write_drag_strip(
    platform: &mut dyn Platform,
    buffer: &[u32],
    origin: window::Rect,
    area: window::Rect,
) {
    let stride = DRAG_BACKGROUND_WIDTH;

    for row in area.y..area.y + area.height {
        let start = (row - origin.y) as usize * stride + (area.x - origin.x) as usize;
        let end = start + area.width as usize;

        platform.write_rect(area.x, row, area.width, 1, &buffer[start..end]);
    }
}

/// Встроенные BMP 48x48 для иконок дока.
///
/// Сначала pdesk пытается прочитать `/usr/share/pdesk/icons/<имя>.bmp`
/// (их может заменить дизайнер), а при отсутствии декодирует этот
/// встроенный запасной вариант — так иконки корректно масштабируются
/// при любом размере дока.
const BUILTIN_ICON_BMP: [&[u8]; dock::BUILTIN_ICON_SLOTS] = [
    include_bytes!("../assets/icons/terminal.bmp"),
    include_bytes!("../assets/icons/browser.bmp"),
    include_bytes!("../assets/icons/files.bmp"),
    include_bytes!("../assets/icons/pview.bmp"),
    include_bytes!("../assets/icons/paint.bmp"),
    include_bytes!("../assets/icons/tetris.bmp"),
    include_bytes!("../assets/icons/snake.bmp"),
    include_bytes!("../assets/icons/editor.bmp"),
    include_bytes!("../assets/icons/music.bmp"),
    include_bytes!("../assets/icons/irc.bmp"),
    include_bytes!("../assets/icons/preferences.bmp"),
    include_bytes!("../assets/icons/store.bmp"),
    include_bytes!("../assets/icons/installer.bmp"),
    include_bytes!("../assets/icons/perforator.bmp"),
];

/// Декодирует встроенную BMP-иконку в поверхность 48x48.
fn load_embedded_icon(
    platform: &mut dyn Platform,
    data: &[u8],
) -> Option<image::Surface> {
    let mut surface = image::Surface::allocate(platform, 48, 48)?;

    if image::decode_memory(platform, data, &mut surface, image::Scale::Fit).is_err() {
        return None;
    }

    Some(surface)
}

/// Снимает с экрана часть фона в буфер, выровненный по `origin`.
pub(crate) fn read_drag_strip(
    platform: &mut dyn Platform,
    buffer: &mut [u32],
    origin: window::Rect,
    area: window::Rect,
) {
    let stride = DRAG_BACKGROUND_WIDTH;

    for row in area.y..area.y + area.height {
        let start = (row - origin.y) as usize * stride + (area.x - origin.x) as usize;
        let end = start + area.width as usize;

        platform.read_rect(area.x, row, area.width, 1, &mut buffer[start..end]);
    }
}

/// Сдвигает сохранённый фон из положения `old` в положение `new`.
///
/// `copy_within` сводится к `memmove`, который реализован в ядре,
/// поэтому даже полный прямоугольник сдвигается быстро.
fn shift_drag_background(old: window::Rect, new: window::Rect) {
    let stride = DRAG_BACKGROUND_WIDTH;
    let width = old.width as usize;
    let height = old.height as usize;
    let dx = new.x - old.x;
    let dy = new.y - old.y;

    if dx == 0 && dy == 0 {
        return;
    }

    let background = drag_background();

    if dy > 0 && (dy as usize) < height {
        let shift = dy as usize * stride;
        background.copy_within(shift..height * stride, 0);
    } else if dy < 0 && ((-dy) as usize) < height {
        let shift = (-dy) as usize * stride;
        background.copy_within(0..(height - (-dy) as usize) * stride, shift);
    }

    if dx > 0 && (dx as usize) < width {
        let shift = dx as usize;

        for row in 0..height {
            let start = row * stride;
            background.copy_within(start + shift..start + width, start);
        }
    } else if dx < 0 && ((-dx) as usize) < width {
        let shift = (-dx) as usize;

        for row in 0..height {
            let start = row * stride;
            background.copy_within(start..start + width - shift, start + shift);
        }
    }
}

impl Desktop {
    fn new(
        screen_width: i32,
        screen_height: i32,
        app_count: usize,
        background: u32,
    ) -> Self {
        let app_count = app_count.min(App::ALL.len());
        let mut terminal = terminal::Terminal::new();
        terminal.reset();

        let mut editor = editor::Editor::new();
        editor.reset();

        let dock_hidden = [false; dock::APP_COUNT];

        Self {
            screen_width,
            screen_height,
            windows: [
                AppWindow::new(App::Terminal, screen_width, screen_height, true),
                AppWindow::new(App::Browser, screen_width, screen_height, false),
                AppWindow::new(App::Files, screen_width, screen_height, false),
                AppWindow::new(App::Pview, screen_width, screen_height, false),
                AppWindow::new(App::Paint, screen_width, screen_height, false),
                AppWindow::new(App::Tetris, screen_width, screen_height, false),
                AppWindow::new(App::Snake, screen_width, screen_height, false),
                AppWindow::new(App::Editor, screen_width, screen_height, false),
                AppWindow::new(App::Music, screen_width, screen_height, false),
                AppWindow::new(App::Irc, screen_width, screen_height, false),
                AppWindow::new(App::Preferences, screen_width, screen_height, false),
                AppWindow::new(App::Store, screen_width, screen_height, false),
                AppWindow::new(App::Installer, screen_width, screen_height, false),
            ],
            app_count,
            focus: App::Terminal,
            terminal,
            browser: browser::Browser::new(),
            tetris: tetris::Tetris::new(),
            snake: snake::Snake::new(),
            files: fmgr::Fmgr::new(),
            pview: pview::Pview::new(),
            paint: paint::Paint::new(),
            editor,
            music: music::Music::new(),
            pirc: pirc::Pirc::new(),
            preferences: preferences::Preferences::new(),
            store: store::Store::new(),
            installer: installer::Installer::new(),
            cursor: cursor::Cursor::new(screen_width / 2, screen_height / 2),
            dock: dock::Dock::new(
                screen_width,
                screen_height,
                app_count,
                0,
                &dock_hidden,
            ),
            dock_hidden,
            context: None,
            context_hover: false,
            menu_open: false,
            hover: None,
            control_hover: None,
            quit_requested: false,
            screenshot_requested: false,
            clock: [0; 20],
            clock_len: 0,
            clock_ticks: 0,
            last_mouse: Mouse {
                x: screen_width / 2,
                y: screen_height / 2,
                buttons: 0,
            },
            drag: None,
            resize: None,
            pending_resize: None,
            next_tetris: 0,
            next_snake: 0,
            dirty_app: None,
            damage: None,
            drag_background_rect: None,
            pending_drag: None,
            pending_super: None,
            background,
            wallpaper: None,
            wallpaper_path: [0; WALLPAPER_CAPACITY],
            wallpaper_path_len: 0,
            external: sdk::Registry::new(),
            external_icons: core::array::from_fn(|_| None),
            builtin_icons: core::array::from_fn(|_| None),
            dock_autohide: dock::autohide(),
            dock_shown: !dock::autohide(),
            external_running: [false; sdk::MAX_APPS],
        }
    }

    /// Порядок отрисовки: активное окно последним (оно сверху).
    fn draw_order(&self) -> [App; 13] {
        let mut order = App::ALL;

        let mut index = 0;
        while index < order.len() {
            if order[index] == self.focus {
                let focus = order[index];
                let mut current = index;

                while current + 1 < order.len() {
                    order[current] = order[current + 1];
                    current += 1;
                }

                order[order.len() - 1] = focus;
                break;
            }

            index += 1;
        }

        order
    }
}

impl Desktop {
    /// Заливает область фоном: фотографией или сплошным цветом.
    fn paint_background(
        &self,
        platform: &mut dyn Platform,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) {
        if let Some(wallpaper) = &self.wallpaper {
            image::blit_region(platform, wallpaper, x, y, width, height);
        } else {
            platform.fill_rect(x, y, width, height, self.background);
        }
    }

    /// Загружает фотографию и уменьшает её до размера экрана.
    ///
    /// Буфер берётся из арены ядра. Если памяти не хватает, фон остаётся
    /// прежним, а просмотрщик показывает сообщение об ошибке.
    fn set_wallpaper(
        &mut self,
        platform: &mut dyn Platform,
        path: &[u8],
    ) -> Result<(), &'static [u8]> {
        let screen_width = self.screen_width.max(1) as u32;
        let screen_height = self.screen_height.max(1) as u32;
        let reuse = matches!(
            &self.wallpaper,
            Some(surface)
                if surface.width == screen_width && surface.height == screen_height
        );

        if !reuse {
            match image::Surface::allocate(platform, screen_width, screen_height) {
                Some(surface) => self.wallpaper = Some(surface),
                None => return Err(locale::tr(locale::Text::ErrNoWallpaperMemory)),
            }
        }

        let surface = self
            .wallpaper
            .as_mut()
            .ok_or(locale::tr(locale::Text::ErrWallpaperNotReady))?;
        image::decode(platform, path, surface, image::Scale::Cover)?;

        self.wallpaper_path_len = path.len().min(self.wallpaper_path.len());
        self.wallpaper_path[..self.wallpaper_path_len]
            .copy_from_slice(&path[..self.wallpaper_path_len]);
        Ok(())
    }

    /// Убирает фотографию, оставляя сплошной цвет фона.
    fn clear_wallpaper(&mut self) {
        self.wallpaper = None;
        self.wallpaper_path_len = 0;
    }

    /// Сохраняет путь к фотографии в состоянии окна настроек.
    fn remember_wallpaper(&mut self, path: &[u8]) {
        self.wallpaper_path_len = path.len().min(self.wallpaper_path.len());
        self.wallpaper_path[..self.wallpaper_path_len]
            .copy_from_slice(&path[..self.wallpaper_path_len]);
        self.preferences.set_wallpaper(path);
    }

    /// Полная перерисовка: рабочий стол, окна, док и меню.
    fn paint_all(&mut self, platform: &mut dyn Platform) {
        self.paint_background(
            platform,
            0,
            0,
            self.screen_width,
            self.screen_height,
        );
        self.paint_sdk_below(platform);
        self.paint_windows(platform);
        self.paint_chrome(platform);
    }

    /// Рисует окно стороннего приложения под окнами рабочего стола.
    ///
    /// Пока приложение в фокусе, его окно рисует сама SDK-сессия. Когда
    /// фокус уходит на рабочий стол, окно остаётся видимым, но уходит
    /// на задний план.
    fn paint_sdk_below(&self, platform: &mut dyn Platform) {
        if sdk::active() && !sdk::focused() {
            sdk::paint_unfocused(platform);
        }
    }

    /// Перерисовка всех открытых окон в порядке наложения.
    fn paint_windows(&mut self, platform: &mut dyn Platform) {
        for app in self.draw_order() {
            self.paint_app(platform, app);
        }
    }

    /// Перерисовка всех окон, кроме `skip` (перетаскиваемого).
    fn paint_windows_except(&mut self, platform: &mut dyn Platform, skip: App) {
        for app in self.draw_order() {
            if app != skip {
                self.paint_app(platform, app);
            }
        }
    }

    /// Отрисовывает шаг перетаскивания окна.
    ///
    /// Старый фон возвращается из сохранённой копии, поэтому на экране не
    /// бывает кадра с залитым рабочим столом — именно он и давал мигание.
    /// Прилипание окна к краям экрана при отпускании кнопки мыши.
    ///
    /// Верхний край разворачивает окно, левый/правый — половина рабочей
    /// области. Возвращает true, если геометрия изменилась.
    fn snap_window(&mut self, app: App, mouse_x: i32, mouse_y: i32) -> bool {
        const SNAP_EDGE: i32 = 12;

        let index = app.index();

        if !self.windows[index].open || self.windows[index].maximized {
            return false;
        }

        let width = self.screen_width;
        let height = work_height(self.screen_height);
        let mut target = None;

        if mouse_y <= SNAP_EDGE {
            self.windows[index].toggle_maximize(self.screen_width, self.screen_height);
            return true;
        } else if mouse_x <= SNAP_EDGE {
            target = Some(crate::window::Rect {
                x: 0,
                y: 0,
                width: width / 2,
                height,
            });
        } else if mouse_x >= width - SNAP_EDGE {
            target = Some(crate::window::Rect {
                x: width / 2,
                y: 0,
                width: width - width / 2,
                height,
            });
        }

        let Some(rect) = target else {
            return false;
        };

        let (min_width, min_height) = app.min_size();
        let rect = crate::window::Rect {
            width: rect.width.max(min_width),
            height: rect.height.max(min_height),
            ..rect
        };
        self.windows[index].window.set_geometry(rect);
        self.windows[index].maximized = false;
        true
    }

    fn render_drag(&mut self, platform: &mut dyn Platform, app: App, x: i32, y: i32) {
        let index = app.index();

        if !self.windows[index].open || self.windows[index].maximized {
            self.drag = None;
            self.resize = None;
            self.drag_background_rect = None;
            return;
        }

        let width = self.windows[index].window.width;
        let height = self.windows[index].window.height;
        let area = width as usize * height as usize;

        if width > DRAG_BACKGROUND_WIDTH as i32
            || height > DRAG_BACKGROUND_HEIGHT as i32
            || area > DRAG_BACKGROUND_AREA
        {
            // Не должны сюда попадать: перетаскивание развёрнутого окна
            // запрещено, а остальные окна меньше буфера.
            self.windows[index].window.x = x;
            self.windows[index].window.y = y;
            self.paint_windows(platform);
            self.paint_chrome(platform);
            return;
        }

        let old = window_rect(&self.windows[index].window);
        let new = window::Rect {
            x,
            y,
            width,
            height,
        };

        match self.drag_background_rect {
            Some(previous) => {
                // Возвращаем только те части старого окна, которые не будут
                // закрыты новым положением. Пересечение остаётся на экране,
                // поэтому при мелких шагах не видно кадра с пустым фоном.
                let background = drag_background();

                for area in difference_rects(previous, new).iter().flatten() {
                    write_drag_strip(platform, background, previous, *area);
                }

                shift_drag_background(previous, new);

                let background = drag_background();

                for area in difference_rects(new, previous).iter().flatten() {
                    read_drag_strip(platform, background, new, *area);
                }
            }
            None => {
                // Первый шаг: под окном ещё нет снимка фона. Восстанавливаем
                // его один раз, перерисовав всё, что находится ниже окна.
                self.paint_background(platform, old.x, old.y, old.width, old.height);
                self.paint_sdk_below(platform);
                self.paint_windows_except(platform, app);
                self.paint_chrome(platform);

                let background = drag_background();

                for row in 0..height {
                    let start = row as usize * DRAG_BACKGROUND_WIDTH;
                    let end = start + width as usize;

                    platform.read_rect(
                        x,
                        y + row,
                        width,
                        1,
                        &mut background[start..end],
                    );
                }
            }
        }

        self.drag_background_rect = Some(new);
        self.windows[index].window.x = x;
        self.windows[index].window.y = y;
        self.paint_app(platform, app);
        self.paint_chrome(platform);
    }

    /// Отрисовывает окно с новым размером во время потягивания за край.
    fn render_resize(&mut self, platform: &mut dyn Platform, app: App, rect: window::Rect) {
        let index = app.index();

        if !self.windows[index].open || self.windows[index].maximized {
            self.resize = None;
            return;
        }

        let old = window_rect(&self.windows[index].window);

        // Старое место окна очищаем и заново рисуем всё, что под ним:
        // рабочий стол здесь однотонный, поэтому достаточно заливки.
        self.paint_background(platform, old.x, old.y, old.width, old.height);
        self.paint_sdk_below(platform);
        self.paint_windows_except(platform, app);
        self.paint_chrome(platform);

        self.windows[index].window.set_geometry(rect);
        // Изменение размера — действие пользователя: окно выходит наверх.
        self.focus = app;
        self.paint_app(platform, app);
        self.paint_chrome(platform);
    }

    /// Перерисовка одного окна вместе с содержимым приложения.
    fn paint_app(&mut self, platform: &mut dyn Platform, app: App) {
        let index = app.index();

        if !self.windows[index].open {
            return;
        }

        let maximized = self.windows[index].maximized;
        let hover = match self.control_hover {
            Some((hover_app, control)) if hover_app == app => Some(control),
            _ => None,
        };

        if app == App::Editor {
            let mut title = [0u8; window::TITLE_CAPACITY];
            let length = self.editor.title(&mut title);
            self.windows[index].window.set_title(&title[..length]);
        }

        self.windows[index].window.paint(platform, maximized, hover);

        // Каждое приложение само заливает свою клиентскую область, поэтому
        // здесь нет промежуточной тёмной заливки — она давала заметное
        // мерцание при вводе, игре и перетаскивании окна.
        let area = self.windows[index].window.content();

        match app {
            App::Terminal => self.terminal.paint(platform, area),
            App::Browser => self.browser.paint(platform, area),
            App::Files => self.files.paint(platform, area),
            App::Pview => self.pview.paint(platform, area),
            App::Paint => self.paint.paint(platform, area),
            App::Tetris => self.tetris.paint(platform, area.x, area.y),
            App::Snake => self.snake.paint(platform, area.x, area.y),
            App::Editor => self.editor.paint(platform, area),
            App::Music => self.music.paint(platform, area),
            App::Irc => self.pirc.paint(platform, area),
            App::Preferences => self.preferences.paint(platform, area),
            App::Store => self.store.paint(platform, area),
            App::Installer => self.installer.paint(platform, area),
        }
    }

    /// Перерисовка дока, часов и меню. Рисуется поверх окон.
    fn paint_chrome(&mut self, platform: &mut dyn Platform) {
        if self.dock_shown || self.menu_open || self.context.is_some() {
            self.dock.paint(
                platform,
                self.menu_open,
                self.hover,
                &self.clock[..self.clock_len],
                &self.builtin_icons,
                &self.external_icons,
                &self.external_running,
            );
        }

        if self.menu_open {
            let menu = dock::menu_rect(&self.dock, self.screen_width);
            dock::paint_menu(
                platform,
                &menu,
                self.hover,
                &self.dock,
                &self.external,
                &self.builtin_icons,
                &self.external_icons,
                &self.dock_hidden,
            );
        }

        if let Some(context) = self.context {
            let label = match context.action {
                ContextAction::Remove(_) => locale::tr(locale::Text::DockRemove),
                ContextAction::Restore(_) => locale::tr(locale::Text::DockRestore),
            };
            dock::paint_context(platform, &context.rect, label, self.context_hover);
        }
    }

    /// Выполняет запрошенную перерисовку, не забывая про указатель мыши.
    fn apply(&mut self, platform: &mut dyn Platform, repaint: Repaint) {
        if repaint == Repaint::None {
            return;
        }

        self.cursor.erase(platform);

        // Старое место сдвинутого/закрытого окна или меню заливаем фоном,
        // а не перерисовываем весь экран.
        if let Some(rect) = self.damage.take() {
            self.paint_background(
                platform,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
            );
        }

        if let Some((app, rect)) = self.pending_resize.take() {
            // Изменение размера стирает старую рамку и перерисовывает всё,
            // что было под окном, затем рисует окно уже нового размера.
            self.dirty_app = None;
            self.render_resize(platform, app, rect);
        } else if let Some((app, x, y)) = self.pending_drag.take() {
            // Перетаскивание рисует себя само: возвращает фон из копии и
            // перерисовывает только перемещаемое окно.
            self.dirty_app = None;
            self.render_drag(platform, app, x, y);
        } else {
            match repaint {
                Repaint::None => {}
                Repaint::Cursor => {}
                Repaint::Chrome => self.paint_chrome(platform),
                Repaint::Window => {
                    // Шаг игры или ввод меняет только активное окно.
                    match self.dirty_app.take() {
                        Some(app) => self.paint_app(platform, app),
                        None => self.paint_windows(platform),
                    }

                    // Открытое меню дока и контекстная подсказка рисуются
                    // поверх окон.
                    if self.menu_open || self.context.is_some() {
                        self.paint_chrome(platform);
                    }
                }
                Repaint::Windows => {
                    self.dirty_app = None;
                    self.paint_windows(platform);
                    self.paint_chrome(platform);
                }
                Repaint::Full => {
                    self.dirty_app = None;
                    self.paint_all(platform);
                }
            }
        }

        self.cursor.draw(platform);
        platform.present();
    }

    /// Показывает окно приложения и делает его активным.
    fn open_app(&mut self, app: App) {
        if app.index() >= self.app_count {
            return;
        }

        self.windows[app.index()].open = true;
        self.focus = app;
        self.menu_open = false;
        self.drag = None;
        self.resize = None;
    }

    /// Сканирует `/apps` и подготавливает Dock и меню к сторонним приложениям.
    fn load_external(&mut self, platform: &mut dyn Platform) {
        self.external.scan(platform);

        for index in 0..self.external.count() {
            let mut path = [0u8; 192];
            let mut length = 0usize;

            if let Some(app) = self.external.app(index) {
                length = app.icon_path().len().min(path.len());
                path[..length].copy_from_slice(&app.icon_path()[..length]);
            }

            if length > 0 {
                self.external_icons[index] = sdk::load_icon(platform, &path[..length]);
            }
        }

        self.dock = dock::Dock::new(
            self.screen_width,
            self.screen_height,
            self.app_count,
            self.external.count(),
            &self.dock_hidden,
        );
    }

    /// Загружает BMP 48x48 для встроенных приложений и перфоратора.
    ///
    /// Файлы лежат в `/usr/share/pdesk/icons/<имя>.bmp`; при отсутствии
    /// используется прежний процедурный рисунок (или буква при малом
    /// размере, чтобы ничего не вылезало за плитку).
    fn load_builtin_icons(&mut self, platform: &mut dyn Platform) {
        const NAMES: [&[u8]; dock::BUILTIN_ICON_SLOTS] = [
            b"terminal",
            b"browser",
            b"files",
            b"pview",
            b"paint",
            b"tetris",
            b"snake",
            b"editor",
            b"music",
            b"irc",
            b"preferences",
            b"store",
            b"installer",
            b"perforator",
        ];

        for (index, name) in NAMES.iter().enumerate() {
            let mut path = [0u8; 64];
            let mut length = 0usize;

            for &byte in b"/usr/share/pdesk/icons/" {
                path[length] = byte;
                length += 1;
            }

            for &byte in *name {
                path[length] = byte;
                length += 1;
            }

            for &byte in b".bmp" {
                path[length] = byte;
                length += 1;
            }

            self.builtin_icons[index] = sdk::load_icon(platform, &path[..length])
                .or_else(|| load_embedded_icon(platform, BUILTIN_ICON_BMP[index]));
        }
    }

    /// Перестраивает док после скрытия или возврата приложения.
    fn rebuild_dock(&mut self) {
        self.dock = dock::Dock::new(
            self.screen_width,
            self.screen_height,
            self.app_count,
            self.external.count(),
            &self.dock_hidden,
        );
        self.context = None;
        self.context_hover = false;
        self.hover = None;
    }

    /// Применяет сохранённый или новый набор убранных приложений.
    fn set_dock_hidden(&mut self, hidden: [bool; dock::APP_COUNT]) {
        self.dock_hidden = hidden;
        self.preferences.set_dock_hidden(hidden);
        self.rebuild_dock();
    }

    /// Записывает состав дока в `~/.pdesk.conf`.
    fn persist_dock(&mut self, platform: &mut dyn Platform) {
        preferences::save(
            platform,
            self.background,
            self.preferences.border_color(),
            &self.wallpaper_path[..self.wallpaper_path_len],
            &self.dock_hidden,
            dock::icon_scale(),
            dock::autohide(),
            dock::color(),
        );
    }

    /// Убирает встроенное приложение из дока.
    fn remove_from_dock(&mut self, platform: &mut dyn Platform, app: usize) {
        if app < self.app_count && app < dock::APP_COUNT {
            let mut hidden = self.dock_hidden;
            hidden[app] = true;
            self.set_dock_hidden(hidden);
            self.persist_dock(platform);
        }
    }

    /// Возвращает встроенное приложение в док.
    fn restore_to_dock(&mut self, platform: &mut dyn Platform, app: usize) {
        if app < self.app_count && app < dock::APP_COUNT {
            let mut hidden = self.dock_hidden;
            hidden[app] = false;
            self.set_dock_hidden(hidden);
            self.persist_dock(platform);
        }
    }

    /// Запускает стороннее приложение в его окне.
    ///
    /// Программа выполняется синхронно, но её `poll` возвращает управление
    /// рабочему столу, пока окно приложения не в фокусе, поэтому остальные
    /// окна и док остаются интерактивными.
    fn launch_external(&mut self, platform: &mut dyn Platform, index: usize) -> Repaint {
        // Одновременно работает только одна SDK-сессия.
        if sdk::active() {
            return Repaint::None;
        }

        if index >= self.external.count() || self.external_running[index] {
            return Repaint::None;
        }

        let length = match self.external.app(index) {
            Some(app) => app.executable().len(),
            None => 0,
        };

        if length == 0 {
            return Repaint::None;
        }

        self.external_running[index] = true;
        self.cursor.erase(platform);

        {
            if let Some(app) = self.external.app(index) {
                let _ = sdk::run(
                    platform,
                    app,
                    self.screen_width,
                    self.screen_height,
                );
            }
        }

        self.external_running[index] = false;
        Repaint::Full
    }

    /// После закрытия активного окна выбирает другое открытое.
    fn ensure_focus(&mut self) {
        if self.windows[self.focus.index()].open {
            return;
        }

        for app in App::ALL {
            if self.windows[app.index()].open {
                self.focus = app;
                return;
            }
        }
    }

    /// Периодически обновляет часы в доке.
    ///
    /// RTC читается не в каждом цикле: опрос CMOS слишком дорог для
    /// цикла ожидания событий.
    fn refresh_clock(&mut self, platform: &mut dyn Platform) -> Repaint {
        self.clock_ticks += 1;

        if self.clock_ticks < 8192 {
            return Repaint::None;
        }

        self.clock_ticks = 0;

        let mut buffer = [0u8; 20];
        let length = platform.clock(&mut buffer).min(buffer.len());

        if length == self.clock_len && buffer[..length] == self.clock[..length] {
            return Repaint::None;
        }

        self.clock[..length].copy_from_slice(&buffer[..length]);
        self.clock_len = length;
        Repaint::Chrome
    }

    /// Читает время для часов при старте оболочки.
    fn refresh_clock_initial(&mut self, platform: &mut dyn Platform) {
        self.clock_ticks = 8191;
        self.refresh_clock(platform);
    }
}

impl Desktop {
    /// Обрабатывает клавишу для активного приложения.
    fn handle_key(&mut self, platform: &mut dyn Platform, key: Key) -> KeyOutcome {
        if key == Key::Quit {
            return KeyOutcome::Quit;
        }

        if key == Key::Screenshot {
            self.screenshot_requested = true;
            return KeyOutcome::Ignore;
        }

        if !self.windows[self.focus.index()].open {
            return KeyOutcome::Ignore;
        }

        match self.focus {
            App::Terminal => self.handle_terminal_key(platform, key),
            App::Browser => {
                if self.browser.handle_key(key) {
                    KeyOutcome::Redraw
                } else {
                    KeyOutcome::Ignore
                }
            }
            App::Files => match self.files.handle_key(platform, key) {
                fmgr::Outcome::Ignored => KeyOutcome::Ignore,
                fmgr::Outcome::Redraw => KeyOutcome::Redraw,
                fmgr::Outcome::OpenEditor => {
                    let mut path = [0u8; fmgr::PATH_CAPACITY];
                    let length = self.files.open_path(&mut path);
                    self.open_editor(platform, &path[..length])
                }
                fmgr::Outcome::OpenImage => {
                    let mut path = [0u8; fmgr::PATH_CAPACITY];
                    let length = self.files.open_path(&mut path);
                    self.open_pview(platform, &path[..length])
                }
            },
            App::Pview => match self.pview.handle_key(platform, key) {
                pview::Outcome::Ignored => KeyOutcome::Ignore,
                pview::Outcome::Redraw => KeyOutcome::Redraw,
                pview::Outcome::Wallpaper => self.apply_wallpaper(platform),
            },
            App::Paint => {
                if self.paint.handle_key(platform, key) {
                    KeyOutcome::Redraw
                } else {
                    KeyOutcome::Ignore
                }
            }
            App::Tetris => {
                if self.tetris.handle_key(key) {
                    KeyOutcome::Redraw
                } else {
                    KeyOutcome::Ignore
                }
            }
            App::Snake => {
                if self.snake.handle_key(key) {
                    KeyOutcome::Redraw
                } else {
                    KeyOutcome::Ignore
                }
            }
            App::Editor => match self.editor.handle_key(platform, key) {
                editor::EditorOutcome::Ignored => KeyOutcome::Ignore,
                editor::EditorOutcome::Redraw => KeyOutcome::Redraw,
                editor::EditorOutcome::Close => {
                    let index = App::Editor.index();
                    self.windows[index].open = false;
                    self.editor.reset();
                    self.ensure_focus();
                    // Закрытое окно нужно затереть фоном рабочего стола.
                    KeyOutcome::Fullscreen
                }
            },
            App::Music => {
                if self.music.handle_key(platform, key) {
                    KeyOutcome::Redraw
                } else {
                    KeyOutcome::Ignore
                }
            }
            App::Irc => {
                if self.pirc.handle_key(platform, key) {
                    KeyOutcome::Redraw
                } else {
                    KeyOutcome::Ignore
                }
            }
            App::Preferences => match self.preferences.handle_key(platform, key) {
                preferences::Outcome::Ignored => KeyOutcome::Ignore,
                preferences::Outcome::Redraw => KeyOutcome::Redraw,
                preferences::Outcome::BackgroundChanged => {
                    self.background = self.preferences.color();
                    KeyOutcome::Fullscreen
                }
                preferences::Outcome::BorderChanged => {
                    window::set_border_color(self.preferences.border_color());
                    KeyOutcome::Fullscreen
                }
                preferences::Outcome::TimezoneChanged => {
                    // Часы в доке должны сразу показать новое время.
                    self.clock_ticks = 8191;
                    KeyOutcome::Windows
                }
                preferences::Outcome::WallpaperCleared => {
                    self.clear_wallpaper();
                    KeyOutcome::Fullscreen
                }
                preferences::Outcome::DockScaleChanged => {
                    self.rebuild_dock();
                    KeyOutcome::Fullscreen
                }
                preferences::Outcome::DockAutohideChanged => {
                    self.dock_autohide = dock::autohide();
                    self.dock_shown = !self.dock_autohide;
                    KeyOutcome::Fullscreen
                }
                preferences::Outcome::DockColorChanged => KeyOutcome::Fullscreen,
            },
            App::Store => {
                if self.store.handle_key(platform, key) {
                    KeyOutcome::Redraw
                } else {
                    KeyOutcome::Ignore
                }
            }
            App::Installer => {
                if self.installer.handle_key(platform, key) {
                    KeyOutcome::Redraw
                } else {
                    KeyOutcome::Ignore
                }
            }
        }
    }

    /// Ввод в терминале: строка ввода и выполнение команд оболочки.
    fn handle_terminal_key(&mut self, platform: &mut dyn Platform, key: Key) -> KeyOutcome {
        if key != Key::Enter {
            return if self.terminal.handle_key(key) {
                KeyOutcome::Redraw
            } else {
                KeyOutcome::Ignore
            };
        }

        // Enter: строку ввода выполняет настоящая оболочка Perfix.
        let mut command = [0u8; terminal::COLS];
        let command_len = self.terminal.take_input(&mut command);

        // Строка ввода может быть паролем для ожидающей команды elev.
        if let Some((pending, pending_len)) = self.pending_super.take() {
            self.terminal.set_secret(false);

            if command_len == 0 {
                self.terminal.push_line(locale::tr(locale::Text::TermElevCancelled));
                return KeyOutcome::Redraw;
            }

            let mut output = [0u8; terminal::OUTPUT_CAPACITY];
            let mut prompt = [0u8; terminal::PROMPT_CAPACITY];
            let result = platform.run_elevated_command(
                &pending[..pending_len],
                &command[..command_len],
                &mut output,
                &mut prompt,
            );

            return self.command_outcome(result, &output, &prompt);
        }

        self.terminal.echo(&command[..command_len]);

        if command_len == 0 {
            return KeyOutcome::Redraw;
        }

        let command = &command[..command_len];
        self.terminal.history_add(command);

        // Локальные команды окна: очистка и выход из pdesk.
        if command == b"exit" {
            return KeyOutcome::Quit;
        }

        if command == b"clear" {
            self.terminal.clear();
            return KeyOutcome::Redraw;
        }

        // paint открывает рисовалку из терминала.
        if command == b"paint" {
            self.open_app(App::Paint);
            return KeyOutcome::Windows;
        }

        // store открывает магазин приложений PfPak Store.
        if command == b"store" || command == b"pfpak-store" {
            self.open_app(App::Store);
            return KeyOutcome::Windows;
        }

        // tedit в pterm открывает графический редактор, а не консольный.
        // Если /bin/tedit установлен (ring 3), команда идёт обычным путём
        // интерактивной программы и работает в окне терминала.
        if let Some(argument) = command_argument(command, b"tedit") {
            if !platform.is_interactive_command(command) {
                return self.open_editor(platform, argument);
            }
        }

        // pview в pterm открывает графический просмотрщик изображений.
        if let Some(argument) = command_argument(command, b"pview") {
            return self.open_pview(platform, argument);
        }

        // browse/perfbrowse открывают графический браузер.
        if let Some(argument) = command_argument(command, b"browse")
            .or_else(|| command_argument(command, b"perfbrowse"))
        {
            self.browser.open(argument);
            self.open_app(App::Browser);
            return KeyOutcome::Windows;
        }

        // pmusic открывает проигрыватель MP3 на PC Speaker.
        if let Some(argument) = command_argument(command, b"pmusic")
            .or_else(|| command_argument(command, b"music"))
        {
            self.music.open(platform, argument);
            self.open_app(App::Music);
            return KeyOutcome::Windows;
        }

        // elev: на установленной системе спрашиваем пароль прямо в pterm.
        if let Some(argument) = command_argument(command, b"elev") {
            if argument.is_empty() {
                self.terminal.push_line(locale::tr(locale::Text::TermElevUsage));
                return KeyOutcome::Redraw;
            }

            if platform.super_password_required() {
                let mut stored = [0u8; terminal::COLS];
                let length = argument.len().min(terminal::COLS);
                stored[..length].copy_from_slice(&argument[..length]);
                self.pending_super = Some((stored, length));
                self.terminal.set_secret(true);
                return KeyOutcome::Redraw;
            }

            let mut output = [0u8; terminal::OUTPUT_CAPACITY];
            let mut prompt = [0u8; terminal::PROMPT_CAPACITY];
            let result =
                platform.run_elevated_command(argument, b"", &mut output, &mut prompt);

            return self.command_outcome(result, &output, &prompt);
        }

        // Стороннее приложение из манифеста: имя, AppID или путь
        // запускают его в собственном окне PDesk без `exec`.
        if let Some(index) = self.external.find_command(command) {
            return match self.launch_external(platform, index) {
                Repaint::Full => KeyOutcome::Fullscreen,
                _ => KeyOutcome::Ignore,
            };
        }

        let mut output = [0u8; terminal::OUTPUT_CAPACITY];
        let mut prompt = [0u8; terminal::PROMPT_CAPACITY];

        // ELF-программа получает клавиатуру и экран прямо в окне pterm,
        // не переключая рабочий стол на полноэкранную консоль.
        if platform.is_interactive_command(command) {
            let area = self.windows[App::Terminal.index()].window.content();
            let empty: [u8; 0] = [];
            let result = platform.run_interactive(command, &mut self.terminal, area);
            return self.command_outcome(result, &empty, &empty);
        }

        let result = platform.run_command(command, &mut output, &mut prompt);

        self.command_outcome(result, &output, &prompt)
    }

    /// Дописывает вывод команды в терминал и обновляет приглашение.
    fn command_outcome(
        &mut self,
        result: CommandResult,
        output: &[u8],
        prompt: &[u8],
    ) -> KeyOutcome {
        self.terminal.append_text(&output[..result.length]);

        if result.prompt_length > 0 {
            self.terminal
                .set_prompt(&prompt[..result.prompt_length.min(prompt.len())]);
        }

        if result.fullscreen {
            KeyOutcome::Fullscreen
        } else {
            KeyOutcome::Redraw
        }
    }

    /// Открывает просмотрщик изображений с файлом или списком картинок.
    fn open_pview(
        &mut self,
        platform: &mut dyn Platform,
        argument: &[u8],
    ) -> KeyOutcome {
        self.pview.open(platform, argument);
        self.open_app(App::Pview);
        KeyOutcome::Windows
    }

    /// Ставит текущую картинку pview фоном рабочего стола и сохраняет выбор.
    fn apply_wallpaper(&mut self, platform: &mut dyn Platform) -> KeyOutcome {
        let mut path = [0u8; WALLPAPER_CAPACITY];
        let length = self.pview.current_path(&mut path);

        if length == 0 {
            self.pview.set_error(locale::tr(locale::Text::WallpaperOpenFirst));
            return KeyOutcome::Redraw;
        }

        match self.set_wallpaper(platform, &path[..length]) {
            Ok(()) => {
                self.remember_wallpaper(&path[..length]);
                let saved = preferences::save(
                    platform,
                    self.background,
                    self.preferences.border_color(),
                    &path[..length],
                    &self.dock_hidden,
                    dock::icon_scale(),
                    dock::autohide(),
                    dock::color(),
                );

                if saved {
                    self.pview.set_status(locale::tr(locale::Text::WallpaperSaved));
                } else {
                    self.pview
                        .set_status(locale::tr(locale::Text::WallpaperSession));
                }

                KeyOutcome::Fullscreen
            }
            Err(message) => {
                self.pview.set_error(message);
                KeyOutcome::Redraw
            }
        }
    }

    /// Открывает GUI-редактор с файлом из команды `tedit`.
    ///
    /// Без аргумента открывается пустой документ без имени (как кнопка
    /// «Создать» в «Блокноте»); сохранить его можно после `tedit <файл>`.
    fn open_editor(
        &mut self,
        platform: &mut dyn Platform,
        argument: &[u8],
    ) -> KeyOutcome {
        if self.editor.is_dirty() {
            self.terminal
                .push_line(locale::tr(locale::Text::TermEditorUnsaved));
            return KeyOutcome::Redraw;
        }

        if argument.is_empty() {
            // Новый документ сразу получает путь в домашнем каталоге
            // пользователя, поэтому Ctrl+O сохраняет его туда.
            let mut home = [0u8; editor::PATH_CAPACITY];
            let home_len = platform.home_dir(&mut home).min(home.len());

            if home_len > 0 {
                let mut path = [0u8; editor::PATH_CAPACITY];
                let mut length = home_len;

                path[..length].copy_from_slice(&home[..length]);

                if path[length - 1] != b'/' && length < path.len() {
                    path[length] = b'/';
                    length += 1;
                }

                length = push_text(&mut path, length, locale::tr(locale::Text::EditUntitled));
                self.editor.open(&path[..length], b"", false, false);
            } else {
                self.editor.reset();
            }

            self.open_app(App::Editor);
            return KeyOutcome::Windows;
        }

        match self.editor.load(platform, argument) {
            Ok(()) => {
                self.open_app(App::Editor);
                KeyOutcome::Windows
            }
            Err(message) => {
                let mut line = [0u8; 96];
                let mut length = push_text(&mut line, 0, b"tedit: ");
                length = push_text(&mut line, length, message);
                self.terminal.push_line(&line[..length]);
                KeyOutcome::Redraw
            }
        }
    }

    /// Элемент дока или меню под указателем.
    fn hit_chrome(&self, x: i32, y: i32) -> Option<dock::Hover> {
        if let Some(context) = self.context {
            if context.rect.contains(x, y) {
                return None;
            }
        }

        if self.menu_open {
            let menu = dock::menu_rect(&self.dock, self.screen_width);

            if let Some(index) = dock::menu_hit(&menu, x, y, self.dock.menu_apps) {
                return Some(dock::Hover::Menu(index));
            }

            // Внутри панели меню, но мимо пунктов.
            if menu.contains(x, y) {
                return None;
            }
        }

        if self.dock_shown || self.menu_open || self.context.is_some() {
            self.dock.hit(x, y).map(dock::Hover::Dock)
        } else {
            None
        }
    }

    /// Самое верхнее окно под указателем.
    fn window_at(&self, x: i32, y: i32) -> Option<App> {
        let order = self.draw_order();

        for app in order.iter().rev() {
            let index = app.index();

            if self.windows[index].open && self.windows[index].window.contains(x, y) {
                return Some(*app);
            }
        }

        None
    }

    /// Кнопка управления окна под указателем.
    fn control_at(&self, x: i32, y: i32) -> Option<(App, window::Control)> {
        let order = self.draw_order();

        for app in order.iter().rev() {
            let index = app.index();

            if !self.windows[index].open {
                continue;
            }

            if let Some(control) = self.windows[index].window.control_at(x, y) {
                return Some((*app, control));
            }
        }

        None
    }

    /// Обновляет таймеры игр и отложенную загрузку Perfbrowse.
    fn tick(&mut self, platform: &mut dyn Platform) -> Repaint {
        let mut repaint = Repaint::None;

        if self.windows[App::Browser.index()].open
            && self.browser.pending()
            && self.browser.tick(platform)
        {
            self.dirty_app = Some(App::Browser);
            repaint = Repaint::Window;
        }

        if self
            .music
            .tick(platform, self.windows[App::Music.index()].open)
        {
            self.dirty_app = Some(App::Music);
            repaint = repaint.max(Repaint::Window);
        }

        // IRC опрашивается всегда, пока соединение открыто: так PING
        // получает ответ, даже если окно свёрнуто или не в фокусе.
        if self.pirc.tick(platform) && self.windows[App::Irc.index()].open {
            self.dirty_app = Some(App::Irc);

            if self.focus == App::Irc {
                repaint = repaint.max(Repaint::Window);
            } else {
                // Окно не сверху: перерисовываем все окна по порядку,
                // чтобы не закрасить лежащие выше приложения.
                repaint = repaint.max(Repaint::Windows);
            }
        }

        let tetris_active =
            self.windows[App::Tetris.index()].open && self.focus == App::Tetris;
        let snake_active = self.windows[App::Snake.index()].open && self.focus == App::Snake;

        if !tetris_active && !snake_active {
            return repaint;
        }

        let ticks = platform.ticks();
        let per_second = platform.ticks_per_second().max(1);

        if tetris_active && ticks >= self.next_tetris {
            self.next_tetris = ticks + per_second * TETRIS_PERIOD_MS / 1000;

            if self.tetris.step() {
                self.dirty_app = Some(App::Tetris);
                repaint = repaint.max(Repaint::Window);
            }
        }

        if snake_active && ticks >= self.next_snake {
            self.next_snake = ticks + per_second * SNAKE_PERIOD_MS / 1000;

            if self.snake.step() {
                self.dirty_app = Some(App::Snake);
                repaint = repaint.max(Repaint::Window);
            }
        }

        repaint
    }
}

impl Desktop {
    /// Обрабатывает положение и кнопки мыши.
    fn handle_mouse(&mut self, platform: &mut dyn Platform, mouse: Mouse) -> Repaint {
        let moved = mouse.x != self.last_mouse.x || mouse.y != self.last_mouse.y;
        let left_was = self.last_mouse.buttons & BUTTON_LEFT != 0;
        let left_is = mouse.buttons & BUTTON_LEFT != 0;
        let right_was = self.last_mouse.buttons & BUTTON_RIGHT != 0;
        let right_is = mouse.buttons & BUTTON_RIGHT != 0;
        self.last_mouse = mouse;

        let mut repaint = Repaint::None;

        if moved {
            self.cursor.x = mouse.x.clamp(0, self.screen_width - 1);
            self.cursor.y = mouse.y.clamp(0, self.screen_height - 1);
            repaint = Repaint::Cursor;
        }

        // Автоскрытие: док появляется, как только курсор оказывается
        // на уровне его верхней границы (или ниже).
        let show_from = (self.dock.y - 2).max(0);
        let want_shown = !self.dock_autohide
            || self.menu_open
            || self.context.is_some()
            || mouse.y >= show_from;

        if want_shown != self.dock_shown {
            self.dock_shown = want_shown;
            repaint = repaint.max(Repaint::Full);
        }

        let hover = self.hit_chrome(mouse.x, mouse.y);

        if hover != self.hover {
            self.hover = hover;
            repaint = repaint.max(Repaint::Chrome);
        }

        let control_hover = self.control_at(mouse.x, mouse.y);

        if control_hover != self.control_hover {
            self.control_hover = control_hover;
            repaint = repaint.max(Repaint::Window);
        }

        let context_hover = matches!(
            self.context,
            Some(context) if context.rect.contains(mouse.x, mouse.y)
        );

        if context_hover != self.context_hover {
            self.context_hover = context_hover;
            repaint = repaint.max(Repaint::Chrome);
        } else if self.context.is_none() {
            self.context_hover = false;
        }

        // Правая кнопка: контекстное меню иконки дока или пункта меню
        // перфоратора. Пипетка Paint обрабатывается ниже, если меню нет.
        if right_is && !right_was {
            if let Some(context) = self.context.take() {
                self.context_hover = false;
                self.damage = Some(dock_rect(context.rect));
                repaint = repaint.max(Repaint::Windows);
            }

            if let Some(index) = self.dock.hit(mouse.x, mouse.y) {
                if index > 0 && index - 1 < self.dock.visible {
                    if let Some(app) = self.dock.builtin_at(index - 1) {
                        let anchor = self.dock.item_rect(index);
                        let rect = dock::context_rect(
                            anchor,
                            self.screen_width,
                            self.screen_height,
                            false,
                        );
                        self.context = Some(ContextMenu {
                            action: ContextAction::Remove(app),
                            rect,
                        });
                        self.context_hover = rect.contains(mouse.x, mouse.y);
                        return repaint.max(Repaint::Chrome);
                    }
                }

                return repaint;
            }

            if self.menu_open {
                let menu = dock::menu_rect(&self.dock, self.screen_width);

                if let Some(index) =
                    dock::menu_hit(&menu, mouse.x, mouse.y, self.dock.menu_apps)
                {
                    if index < self.dock.builtin && self.dock_hidden[index] {
                        let item = dock::menu_item_rect(&menu, index, self.dock.menu_apps);
                        let rect = dock::context_rect(
                            item,
                            self.screen_width,
                            self.screen_height,
                            true,
                        );
                        self.context = Some(ContextMenu {
                            action: ContextAction::Restore(index),
                            rect,
                        });
                        self.context_hover = rect.contains(mouse.x, mouse.y);
                        return repaint.max(Repaint::Chrome);
                    }

                    return repaint;
                }

                if menu.contains(mouse.x, mouse.y) {
                    return repaint;
                }
            }

            // Правая кнопка в Paint берёт цвет пипеткой.
            if let Some(App::Paint) = self.window_at(mouse.x, mouse.y) {
                let index = App::Paint.index();
                let content = self.windows[index].window.content();

                if content.contains(mouse.x, mouse.y) {
                    self.focus = App::Paint;

                    if self.paint.pick_color(content, mouse.x, mouse.y) {
                        self.dirty_app = Some(App::Paint);
                        return repaint.max(Repaint::Window);
                    }
                }
            }
        }

        let mut closed_menu = false;

        if left_is && !left_was {
            // 0. Пункт контекстного меню.
            if let Some(context) = self.context.take() {
                let inside = context.rect.contains(mouse.x, mouse.y);
                self.context_hover = false;
                self.damage = Some(dock_rect(context.rect));
                repaint = repaint.max(Repaint::Windows);

                if inside {
                    self.menu_open = false;
                    self.drag = None;
                    self.resize = None;

                    match context.action {
                        ContextAction::Remove(app) => {
                            self.remove_from_dock(platform, app)
                        }
                        ContextAction::Restore(app) => {
                            self.restore_to_dock(platform, app)
                        }
                    }

                    return Repaint::Full;
                }
            }

            // 1. Пункты открытого меню лончера.
            if self.menu_open {
                let menu = dock::menu_rect(&self.dock, self.screen_width);

                if let Some(index) =
                    dock::menu_hit(&menu, mouse.x, mouse.y, self.dock.menu_apps)
                {
                    self.menu_open = false;
                    self.drag = None;
                    self.resize = None;
                    self.damage = Some(dock_rect(menu));

                    if index < self.dock.builtin {
                        self.open_app(App::ALL[index]);
                    } else if index < self.dock.menu_apps {
                        // Стороннее приложение из манифеста.
                        let external = index - self.dock.builtin;

                        // Сессия могла быть запущена из терминала, а не из
                        // дока: в этом случае external_running ещё false,
                        // но окно приложения уже существует.
                        if sdk::active() || self.external_running[external] {
                            sdk::request_focus();
                        } else {
                            return self
                                .launch_external(platform, external)
                                .max(Repaint::Windows);
                        }
                    } else if index == self.dock.menu_apps {
                        if !platform.shutdown() {
                            self.terminal.push_line(locale::tr(locale::Text::TermShutdownFailed));
                        }
                    } else if index == self.dock.menu_apps + 1 {
                        let _ = platform.reboot();
                    } else {
                        // Exit to shell: выйти из pdesk в консольную оболочку.
                        self.quit_requested = true;
                    }

                    return repaint.max(Repaint::Windows);
                }

                if menu.contains(mouse.x, mouse.y) {
                    self.drag = None;
                    self.resize = None;
                    return repaint;
                }

                // Клик мимо меню закрывает его.
                self.menu_open = false;
                closed_menu = true;
                self.damage = Some(dock_rect(menu));
                repaint = repaint.max(Repaint::Windows);
            }

            // 2. Иконки дока.
            if let Some(index) = self.dock.hit(mouse.x, mouse.y) {
                self.drag = None;
                self.resize = None;

                if index == 0 {
                    // Перфоратор: открыть или закрыть меню.
                    let was_open = self.menu_open;
                    self.menu_open = !closed_menu;

                    if was_open || !self.menu_open {
                        return repaint.max(Repaint::Windows);
                    }

                    return repaint.max(Repaint::Chrome);
                } else if index - 1 < self.dock.visible {
                    // Встроенное приложение: показать окно.
                    if let Some(app) = self.dock.builtin_at(index - 1) {
                        self.open_app(App::ALL[app]);
                    }
                } else {
                    // Стороннее приложение: запустить его ELF-файл или
                    // вернуть фокус уже работающему.
                    let external = index - 1 - self.dock.visible;

                    if sdk::active() || self.external_running[external] {
                        sdk::request_focus();
                    } else {
                        return self
                            .launch_external(platform, external)
                            .max(Repaint::Windows);
                    }
                }

                return repaint.max(Repaint::Windows);
            }

            // 2.5. Видимое окно работающего SDK-приложения.
            if sdk::active()
                && !sdk::focused()
                && sdk::window_contains(mouse.x, mouse.y)
                && self.window_at(mouse.x, mouse.y).is_none()
            {
                sdk::request_focus();
                return repaint.max(Repaint::Windows);
            }

            // 3. Кнопки управления окна в заголовке.
            if let Some((app, control)) = self.control_at(mouse.x, mouse.y) {
                self.drag = None;
                self.resize = None;
                self.focus = app;
                let index = app.index();
                let old = window_rect(&self.windows[index].window);

                // Не закрываем и не сворачиваем терминал, пока в нём
                // выполняется интерактивная программа: её сеанс привязан
                // к окну и переживёт нажатие только как обычный клик.
                if app == App::Terminal
                    && self.terminal.is_session_active()
                    && matches!(
                        control,
                        window::Control::Close | window::Control::Minimize
                    )
                {
                    return repaint;
                }

                match control {
                    window::Control::Close => {
                        // Несохранённый документ сначала спрашивает Y/N.
                        if app == App::Editor && !self.editor.close_requested() {
                            self.focus = app;
                            self.dirty_app = Some(App::Editor);
                            return repaint.max(Repaint::Window);
                        }

                        if app == App::Preferences {
                            self.persist_dock(platform);
                        }

                        self.windows[index].open = false;

                        // Закрытие терминала начинает новую сессию и
                        // отменяет неоконченный запрос пароля elev.
                        if app == App::Terminal {
                            self.terminal.reset();
                            self.pending_super = None;
                        }

                        // Закрытие браузера очищает страницу и адрес.
                        if app == App::Browser {
                            self.browser.reset();
                        }

                        // Закрытие редактора сбрасывает документ.
                        if app == App::Editor {
                            self.editor.reset();
                        }

                        // Закрытие Paint очищает холст.
                        if app == App::Paint {
                            self.paint.reset();
                        }

                        // Закрытие pIRC разрывает соединение IRC.
                        if app == App::Irc {
                            self.pirc.reset(platform);
                        }

                        self.damage = Some(old);
                        self.ensure_focus();
                    }
                    window::Control::Minimize => {
                        self.windows[index].open = false;
                        self.damage = Some(old);
                        self.ensure_focus();
                    }
                    window::Control::Maximize => {
                        self.damage = Some(old);
                        self.windows[index].toggle_maximize(self.screen_width, self.screen_height);
                    }
                }

                return repaint.max(Repaint::Windows);
            }

            // 4. Окно под указателем: фокус и перетаскивание за заголовок.
            if let Some(app) = self.window_at(mouse.x, mouse.y) {
                let focus_changed = self.focus != app;
                self.focus = app;
                self.menu_open = false;
                let index = app.index();

                // Край окна: начинаем изменение размера. Проверяем раньше
                // содержимого, иначе нижняя кромка досталась бы приложению.
                if !self.windows[index].maximized {
                    if let Some(edge) =
                        self.windows[index].window.resize_edge_at(mouse.x, mouse.y)
                    {
                        self.drag = None;
                        self.resize = None;
                        self.drag_background_rect = None;
                        self.resize = Some((
                            app,
                            edge,
                            window_rect(&self.windows[index].window),
                            mouse.x,
                            mouse.y,
                        ));
                        return repaint.max(Repaint::Windows);
                    }
                }

                if app == App::Irc {
                    let content = self.windows[index].window.content();

                    if content.contains(mouse.x, mouse.y)
                        && self.pirc.handle_click(platform, content, mouse.x, mouse.y)
                    {
                        return repaint.max(Repaint::Window);
                    }
                }

                if app == App::Preferences {
                    let content = self.windows[index].window.content();

                    if content.contains(mouse.x, mouse.y) {
                        return match self.preferences.handle_click(
                            platform,
                            content,
                            mouse.x,
                            mouse.y,
                        ) {
                            preferences::Outcome::Ignored => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    repaint
                                }
                            }
                            preferences::Outcome::Redraw => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    self.dirty_app = Some(App::Preferences);
                                    repaint.max(Repaint::Window)
                                }
                            }
                            preferences::Outcome::BackgroundChanged => {
                                self.background = self.preferences.color();
                                repaint.max(Repaint::Full)
                            }
                            preferences::Outcome::BorderChanged => {
                                window::set_border_color(self.preferences.border_color());
                                repaint.max(Repaint::Full)
                            }
                            preferences::Outcome::TimezoneChanged => {
                                self.clock_ticks = 8191;
                                self.dirty_app = Some(App::Preferences);
                                repaint.max(Repaint::Windows)
                            }
                            preferences::Outcome::WallpaperCleared => {
                                self.clear_wallpaper();
                                repaint.max(Repaint::Full)
                            }
                            preferences::Outcome::DockScaleChanged => {
                                self.rebuild_dock();
                                repaint.max(Repaint::Full)
                            }
                            preferences::Outcome::DockAutohideChanged => {
                                self.dock_autohide = dock::autohide();
                                self.dock_shown = !self.dock_autohide;
                                repaint.max(Repaint::Full)
                            }
                            preferences::Outcome::DockColorChanged => {
                                repaint.max(Repaint::Full)
                            }
                        };
                    }
                }

                if app == App::Store {
                    let content = self.windows[index].window.content();

                    if content.contains(mouse.x, mouse.y) {
                        self.store
                            .handle_click(platform, content, mouse.x, mouse.y);

                        if focus_changed {
                            return repaint.max(Repaint::Windows);
                        }

                        self.dirty_app = Some(App::Store);
                        return repaint.max(Repaint::Window);
                    }
                }

                if app == App::Installer {
                    let content = self.windows[index].window.content();

                    if content.contains(mouse.x, mouse.y) {
                        self.installer
                            .handle_click(platform, content, mouse.x, mouse.y);

                        if focus_changed {
                            return repaint.max(Repaint::Windows);
                        }

                        self.dirty_app = Some(App::Installer);
                        return repaint.max(Repaint::Window);
                    }
                }

                if app == App::Editor {
                    let content = self.windows[index].window.content();

                    // Клик в заголовке оставляем перетаскиванию окна.
                    if content.contains(mouse.x, mouse.y) {
                        let old = window_rect(&self.windows[index].window);

                        return match self.editor.handle_click(platform, content, mouse.x, mouse.y) {
                            editor::ClickOutcome::Ignored => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    repaint
                                }
                            }
                            editor::ClickOutcome::Redraw => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    self.dirty_app = Some(App::Editor);
                                    repaint.max(Repaint::Window)
                                }
                            }
                            editor::ClickOutcome::Close => {
                                self.windows[index].open = false;
                                self.editor.reset();
                                self.damage = Some(old);
                                self.ensure_focus();
                                repaint.max(Repaint::Windows)
                            }
                        };
                    }
                }

                if app == App::Paint {
                    let content = self.windows[index].window.content();

                    if content.contains(mouse.x, mouse.y) {
                        let outcome =
                            self.paint.handle_click(platform, content, mouse.x, mouse.y);

                        return match outcome {
                            paint::ClickOutcome::Ignored => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    repaint
                                }
                            }
                            paint::ClickOutcome::Redraw
                            | paint::ClickOutcome::StrokeStarted => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    self.dirty_app = Some(App::Paint);
                                    repaint.max(Repaint::Window)
                                }
                            }
                        };
                    }
                }

                if app == App::Files {
                    let content = self.windows[index].window.content();

                    if content.contains(mouse.x, mouse.y) {
                        let old = window_rect(&self.windows[index].window);
                        let ticks = platform.ticks();

                        return match self.files.handle_click(
                            platform,
                            content,
                            mouse.x,
                            mouse.y,
                            ticks,
                        ) {
                            fmgr::Outcome::Ignored => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    repaint
                                }
                            }
                            fmgr::Outcome::Redraw => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    self.dirty_app = Some(App::Files);
                                    repaint.max(Repaint::Window)
                                }
                            }
                            fmgr::Outcome::OpenEditor => {
                                let mut path = [0u8; fmgr::PATH_CAPACITY];
                                let length = self.files.open_path(&mut path);
                                let _ = old;

                                match self.open_editor(platform, &path[..length]) {
                                    KeyOutcome::Ignore => repaint,
                                    KeyOutcome::Redraw => {
                                        self.dirty_app = Some(self.focus);
                                        repaint.max(Repaint::Window)
                                    }
                                    KeyOutcome::Windows => repaint.max(Repaint::Windows),
                                    KeyOutcome::Fullscreen => repaint.max(Repaint::Full),
                                    KeyOutcome::Quit => repaint,
                                }
                            }
                            fmgr::Outcome::OpenImage => {
                                let mut path = [0u8; fmgr::PATH_CAPACITY];
                                let length = self.files.open_path(&mut path);

                                match self.open_pview(platform, &path[..length]) {
                                    KeyOutcome::Ignore => repaint,
                                    KeyOutcome::Redraw => {
                                        self.dirty_app = Some(self.focus);
                                        repaint.max(Repaint::Window)
                                    }
                                    KeyOutcome::Windows => repaint.max(Repaint::Windows),
                                    KeyOutcome::Fullscreen => repaint.max(Repaint::Full),
                                    KeyOutcome::Quit => repaint,
                                }
                            }
                        };
                    }
                }

                if app == App::Pview {
                    let content = self.windows[index].window.content();

                    if content.contains(mouse.x, mouse.y) {
                        let outcome =
                            self.pview.handle_click(platform, content, mouse.x, mouse.y);

                        let result = match outcome {
                            pview::Outcome::Ignored => KeyOutcome::Ignore,
                            pview::Outcome::Redraw => KeyOutcome::Redraw,
                            pview::Outcome::Wallpaper => {
                                self.apply_wallpaper(platform)
                            }
                        };

                        return match result {
                            KeyOutcome::Ignore => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    repaint
                                }
                            }
                            KeyOutcome::Redraw => {
                                if focus_changed {
                                    repaint.max(Repaint::Windows)
                                } else {
                                    self.dirty_app = Some(App::Pview);
                                    repaint.max(Repaint::Window)
                                }
                            }
                            KeyOutcome::Windows => repaint.max(Repaint::Windows),
                            KeyOutcome::Fullscreen => repaint.max(Repaint::Full),
                            KeyOutcome::Quit => repaint,
                        };
                    }
                }

                if app == App::Browser {
                    let content = self.windows[index].window.content();

                    if content.contains(mouse.x, mouse.y)
                        && self.browser.handle_click(content, mouse.x, mouse.y)
                    {
                        self.dirty_app = Some(App::Browser);
                        return repaint.max(Repaint::Window);
                    }
                }

                if !self.windows[index].maximized
                    && self.windows[index].window.contains_title(mouse.x, mouse.y)
                {
                    let window = &self.windows[index].window;
                    self.drag = Some((app, mouse.x - window.x, mouse.y - window.y));
                    self.drag_background_rect = None;
                }

                return repaint.max(Repaint::Windows);
            }
        } else if !left_is && left_was {
            let dragged = self.drag.take();
            self.resize = None;

            // Снап к краям экрана: верх — развернуть, лево/право — половина.
            if let Some((app, _, _)) = dragged {
                if self.snap_window(app, mouse.x, mouse.y) {
                    return repaint.max(Repaint::Full);
                }
            }

            // Отпускание кнопки завершает фигуру в Paint.
            if self.paint.stroke_active() {
                let index = App::Paint.index();
                let content = self.windows[index].window.content();
                self.paint.handle_release(content, mouse.x, mouse.y);
                self.dirty_app = Some(App::Paint);
                return repaint.max(Repaint::Window);
            }
        }

        // Движение с зажатой кнопкой продолжает штрих Paint.
        if left_is && self.paint.stroke_active() {
            let index = App::Paint.index();

            if self.windows[index].open {
                let content = self.windows[index].window.content();

                if self.paint.handle_drag(content, mouse.x, mouse.y) {
                    self.dirty_app = Some(App::Paint);
                    return repaint.max(Repaint::Window);
                }
            }
        }

        if let Some((app, edge, origin, press_x, press_y)) = self.resize {
            if !left_is {
                self.resize = None;
                return repaint;
            }

            let index = app.index();

            if !self.windows[index].open || self.windows[index].maximized {
                self.resize = None;
                return repaint;
            }

            let (min_width, min_height) = app.min_size();
            let rect = window::resize_rect(
                origin,
                edge,
                mouse.x - press_x,
                mouse.y - press_y,
                min_width,
                min_height,
                self.screen_width,
                self.screen_height,
            );

            let window = &self.windows[index].window;

            if rect.x != window.x
                || rect.y != window.y
                || rect.width != window.width
                || rect.height != window.height
            {
                // Отрисовку откладываем до apply, чтобы указатель не попал
                // в перерисовываемую область.
                self.pending_resize = Some((app, rect));
                repaint = repaint.max(Repaint::Cursor);
            }

            return repaint;
        }

        if let Some((app, offset_x, offset_y)) = self.drag {
            if !left_is {
                self.drag = None;
                self.resize = None;
                self.drag_background_rect = None;
                return repaint;
            }

            let index = app.index();

            if !self.windows[index].open || self.windows[index].maximized {
                self.drag = None;
                self.resize = None;
                self.drag_background_rect = None;
                return repaint;
            }

            let (x, y) = self.windows[index].window.clamped_position(
                mouse.x - offset_x,
                mouse.y - offset_y,
                self.screen_width,
                self.screen_height,
            );

            if x != self.windows[index].window.x || y != self.windows[index].window.y {
                // Отрисовку откладываем до apply: сначала нужно убрать
                // указатель, чтобы он не попал в сохранённый фон.
                self.pending_drag = Some((app, x, y));
                repaint = repaint.max(Repaint::Cursor);
            }
        }

        repaint
    }

    /// Фокус на окне терминала с идущим интерактивным сеансом.
    fn interactive_terminal_focused(&self) -> bool {
        let index = App::Terminal.index();
        self.focus == App::Terminal
            && self.windows[index].open
            && self.terminal.is_session_active()
    }

    /// Один шаг цикла рабочего стола.
    ///
    /// Используется и основным циклом, и SDK-сессией: пока стороннее
    /// приложение не в фокусе, оно крутит этот шаг вместо ожидания,
    /// поэтому окна и док остаются живыми.
    fn pump(&mut self, platform: &mut dyn Platform) -> bool {
        let mut repaint = Repaint::None;

        while let Some(key) = platform.read_key() {
            match self.handle_key(platform, key) {
                KeyOutcome::Ignore => {}
                KeyOutcome::Redraw => {
                    self.dirty_app = Some(self.focus);
                    repaint = repaint.max(Repaint::Window);
                }
                KeyOutcome::Windows => repaint = repaint.max(Repaint::Windows),
                KeyOutcome::Fullscreen => repaint = Repaint::Full,
                KeyOutcome::Quit => {
                    self.quit_requested = true;
                    break;
                }
            }
        }

        if self.quit_requested {
            return true;
        }

        let mouse = platform.mouse();
        repaint = repaint.max(self.handle_mouse(platform, mouse));
        repaint = repaint.max(self.tick(platform));
        repaint = repaint.max(self.refresh_clock(platform));

        // Пока окно SDK видимо, но не в фокусе, оно лежит под окнами
        // рабочего стола. Любая перерисовка окон должна заново нарисовать
        // и его, иначе на экране останутся дыры.
        if sdk::activation_pending() {
            repaint = Repaint::Full;
        } else if sdk::active()
            && !sdk::focused()
            && repaint >= Repaint::Window
        {
            repaint = Repaint::Full;
        }

        self.apply(platform, repaint);

        if self.screenshot_requested {
            self.screenshot_requested = false;
            let _ = screenshot::capture(platform);
        }

        // Рабочий стол уже нарисован без окна SDK: снимаем фон под ним
        // и передаём фокус приложению.
        if sdk::activation_pending() {
            self.cursor.erase(platform);
            sdk::activate(platform);
        }

        if repaint == Repaint::None {
            platform.idle();
        }

        false
    }
}

/// Активный рабочий стол, которому SDK-сессия отдаёт управление.
static mut ACTIVE_DESKTOP: *mut Desktop = core::ptr::null_mut();

/// Статическое хранилище рабочего стола.
///
/// `Desktop` занимает около 190 КиБ. На стеке ядра (256 КиБ) он оставлял
/// слишком мало места вложенным вызовам: чтение ext4 переполняло стек,
/// затирало защитную зону и `.bss` — в том числе текущий язык интерфейса.
/// Поэтому состояние оболочки хранится вне стека.
static mut DESKTOP_STORAGE: core::mem::MaybeUninit<Desktop> =
    core::mem::MaybeUninit::uninit();

/// Активен ли рабочий стол в этом экземпляре pdesk.
pub(crate) fn desktop_active() -> bool {
    unsafe { !ACTIVE_DESKTOP.is_null() }
}

/// Выполняет один шаг рабочего стола из SDK-сессии.
pub(crate) fn pump_desktop(platform: &mut dyn Platform) {
    unsafe {
        let desktop = ACTIVE_DESKTOP;

        if !desktop.is_null() {
            let _ = (&mut *desktop).pump(platform);
        }
    }
}

/// Обслуживает рабочий стол во время интерактивной программы в pterm.
///
/// Программа синхронно занимает ядро и обычно ждёт ввод через терминал,
/// поэтому обычный цикл `run` в это время стоит. Этот шаг кооперативно
/// обрабатывает мышь, часы и перерисовку, оставляя клавиатуру терминалу,
/// пока фокус на окне pterm. Если пользователь переключил фокус на другое
/// окно, клавиши забирает сам рабочий стол — так окна остаются живыми.
pub fn pump_interactive(platform: &mut dyn Platform) {
    unsafe {
        let desktop = ACTIVE_DESKTOP;

        if desktop.is_null() {
            return;
        }

        let desktop = &mut *desktop;

        if !desktop.terminal.is_session_active() {
            return;
        }

        let mut repaint = Repaint::None;

        // Клавиатура принадлежит интерактивной программе, только пока
        // фокус на окне терминала. Иначе обрабатываем её как обычно.
        if !desktop.interactive_terminal_focused() {
            while let Some(key) = platform.read_key() {
                match desktop.handle_key(platform, key) {
                    KeyOutcome::Ignore => {}
                    KeyOutcome::Redraw => {
                        desktop.dirty_app = Some(desktop.focus);
                        repaint = repaint.max(Repaint::Window);
                    }
                    KeyOutcome::Windows => repaint = repaint.max(Repaint::Windows),
                    KeyOutcome::Fullscreen => repaint = repaint.max(Repaint::Full),
                    KeyOutcome::Quit => {
                        desktop.quit_requested = true;
                        break;
                    }
                }
            }
        }

        if desktop.quit_requested {
            return;
        }

        let mouse = platform.mouse();
        repaint = repaint.max(desktop.handle_mouse(platform, mouse));
        repaint = repaint.max(desktop.tick(platform));
        repaint = repaint.max(desktop.refresh_clock(platform));
        desktop.apply(platform, repaint);
    }
}

/// Перерисовывает экран интерактивной программы в окне pterm вместе с
/// указателем мыши и остальным рабочим столом.
///
/// Вызывается при каждом выводе программы вместо прямой отрисовки только
/// клиентской области: так курсор мыши не затирается выводом, а окно pterm
/// можно двигать и изменять в размере во время сеанса.
pub fn repaint_interactive(platform: &mut dyn Platform) {
    unsafe {
        let desktop = ACTIVE_DESKTOP;

        if desktop.is_null() {
            return;
        }

        let desktop = &mut *desktop;

        if !desktop.terminal.is_session_active() {
            return;
        }

        let repaint = if desktop.interactive_terminal_focused() {
            desktop.dirty_app = Some(App::Terminal);
            Repaint::Window
        } else {
            Repaint::Windows
        };

        desktop.apply(platform, repaint);
    }
}

/// Находится ли клавиатурный фокус на активном сеансе pterm.
pub fn interactive_terminal_focused() -> bool {
    unsafe {
        let desktop = ACTIVE_DESKTOP;

        if desktop.is_null() {
            return false;
        }

        (&*desktop).interactive_terminal_focused()
    }
}

/// Синхронизирует состояние кнопок мыши перед передачей ввода столу.
pub(crate) fn sync_desktop_mouse(mouse: Mouse) {
    unsafe {
        let desktop = ACTIVE_DESKTOP;

        if !desktop.is_null() {
            (*desktop).last_mouse = mouse;
        }
    }
}

/// Просил ли рабочий стол завершить работу.
pub(crate) fn desktop_quit_requested() -> bool {
    unsafe {
        let desktop = ACTIVE_DESKTOP;

        !desktop.is_null() && (*desktop).quit_requested
    }
}

/// Переводит прямоугольник дока в общий прямоугольник экрана.
fn dock_rect(rect: dock::Rect) -> window::Rect {
    window::Rect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// Прямоугольник окна на экране.
fn window_rect(window: &window::Window) -> window::Rect {
    window::Rect {
        x: window.x,
        y: window.y,
        width: window.width,
        height: window.height,
    }
}

/// Возвращает аргумент команды `name` (текст после имени).
///
/// Повторяет разбор консольной оболочки: имя должно совпадать целиком,
/// аргумент отделяется пробелом или табуляцией.
fn command_argument<'a>(input: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let rest = input.strip_prefix(name)?;

    if rest.is_empty() {
        return Some(rest);
    }

    if rest[0] != b' ' && rest[0] != b'\t' {
        return None;
    }

    let mut start = 0usize;
    let mut end = rest.len();

    while start < end && (rest[start] == b' ' || rest[start] == b'\t') {
        start += 1;
    }

    while end > start && (rest[end - 1] == b' ' || rest[end - 1] == b'\t') {
        end -= 1;
    }

    Some(&rest[start..end])
}

/// Дописывает текст в буфер и возвращает новую длину.
pub fn push_text(buffer: &mut [u8], length: usize, text: &[u8]) -> usize {
    let mut length = length;

    for &byte in text {
        if length >= buffer.len() {
            break;
        }

        buffer[length] = byte;
        length += 1;
    }

    length
}

/// Дописывает число в десятичном виде и возвращает новую длину.
pub fn push_decimal(buffer: &mut [u8], length: usize, value: u32) -> usize {
    if value == 0 {
        return push_text(buffer, length, b"0");
    }

    let mut digits = [0u8; 10];
    let mut count = 0usize;
    let mut value = value;

    while value > 0 && count < digits.len() {
        digits[count] = b'0' + (value % 10) as u8;
        value /= 10;
        count += 1;
    }

    let mut length = length;

    while count > 0 {
        count -= 1;
        length = push_text(buffer, length, &[digits[count]]);
    }

    length
}

/// Запускает оболочку и работает до её закрытия.
///
/// Ядро запускает оболочку автоматически при загрузке и по команде
/// `guinit`; после возврата управление переходит обратно в консольную
/// оболочку Perfix.
pub fn run(platform: &mut dyn Platform) -> ExitReason {
    // Язык интерфейса выбирается при установке и хранится в /etc/locale.
    locale::set_from_code(platform.locale());

    // На установленной системе сначала показываем графический вход.
    if platform.login_required() && !login::run(platform) {
        return ExitReason::Quit;
    }

    let (screen_width, screen_height) = platform.screen_size();
    let screen_width = screen_width.max(1);
    let screen_height = screen_height.max(1);

    let app_count = if platform.installer_available() {
        App::ALL.len()
    } else {
        App::ALL.len() - 1
    };

    let config = preferences::load(platform);

    dock::set_icon_scale(config.dock_scale);
    dock::set_autohide(config.dock_autohide);
    dock::set_color(config.dock_color);
    // Создаём рабочий стол сразу в статическом хранилище, чтобы его
    // ~190 КиБ не занимали стек ядра.
    let desktop = unsafe {
        let slot = core::ptr::addr_of_mut!(DESKTOP_STORAGE);
        (*slot).write(Desktop::new(
            screen_width,
            screen_height,
            app_count,
            config.color,
        ))
    };
    desktop.preferences.set_color(config.color);
    desktop.preferences.set_border_color(config.border_color);
    window::set_border_color(config.border_color);
    desktop
        .preferences
        .set_wallpaper(&config.wallpaper[..config.wallpaper_len]);
    desktop.load_builtin_icons(platform);
    desktop.set_dock_hidden(config.dock_hidden);

    if config.wallpaper_len > 0
        && desktop
            .set_wallpaper(platform, &config.wallpaper[..config.wallpaper_len])
            .is_err()
    {
        // Файл пропал или памяти не хватает: возвращаемся к сплошному цвету,
        // чтобы при следующей загрузке не пытаться снова и снова.
        desktop.clear_wallpaper();
        desktop.preferences.set_wallpaper(&[]);
        preferences::save(
            platform,
            config.color,
            config.border_color,
            &[],
            &config.dock_hidden,
            config.dock_scale,
            config.dock_autohide,
            config.dock_color,
        );
    }
    let timezone = platform.timezone_minutes();
    let timezone_saved = platform.timezone_saved();
    desktop.preferences.set_timezone(timezone, timezone_saved);

    let mut prompt = [0u8; terminal::PROMPT_CAPACITY];
    let prompt_len = platform.prompt(&mut prompt);
    desktop.terminal.set_prompt(&prompt[..prompt_len]);

    // Сторонние приложения регистрируются манифестами в /apps.
    desktop.load_external(platform);

    desktop.refresh_clock_initial(platform);

    desktop.paint_all(platform);
    desktop.cursor.draw(platform);
    platform.present();

    unsafe {
        ACTIVE_DESKTOP = desktop as *mut Desktop;
    }

    loop {
        if desktop.pump(platform) {
            desktop.cursor.erase(platform);

            unsafe {
                ACTIVE_DESKTOP = core::ptr::null_mut();
            }

            return ExitReason::Quit;
        }
    }
}
