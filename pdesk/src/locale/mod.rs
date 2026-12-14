// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Локализация pdesk.
//!
//! Все строки интерфейса собраны в одном каталоге [`Text`]. Приложение
//! запрашивает строку через [`tr`], а текущий язык хранится здесь же.
//! Добавление нового языка не требует изменять приложения: достаточно
//! добавить столбец перевода в [`messages`] и вариант в [`Language`].
//!
//! Строки хранятся в CP866 — в этой кодировке работает шрифт оболочки.
//! Исходники остаются в UTF-8: [`encode`] переводит их в CP866 на этапе
//! компиляции, поэтому в коде можно писать обычный читаемый текст.

/// Коды CP866 для букв, которых нет в стандартной таблице.
///
/// В стандартной CP866 белорусских `І` и `і` нет, а позиции `0xF8` и
/// `0xF9` заняты градусом и точкой. Чтобы не ломать стандартные значки,
/// буквы размещены в свободных позициях `0xFA` и `0xFB`.
pub const CP866_BELARUSIAN_I: u8 = 0xfa;
pub const CP866_BELARUSIAN_LOWER_I: u8 = 0xfb;
const CP866_UNKNOWN: u8 = b'?';

/// Поддерживаемые языки интерфейса.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    Ru,
    Be,
    /// Перфораторский — на этом этапе точная копия русского.
    Pf,
}

impl Language {
    /// Языки в порядке переключателя.
    pub const ALL: [Language; 4] = [
        Language::En,
        Language::Ru,
        Language::Be,
        Language::Pf,
    ];

    /// Код языка для `/etc/locale`.
    pub const fn code(self) -> &'static [u8] {
        match self {
            Language::En => b"en",
            Language::Ru => b"ru",
            Language::Be => b"be",
            Language::Pf => b"pf",
        }
    }

    /// Разбирает код из `/etc/locale`; всё неизвестное — английский.
    pub fn from_code(code: &[u8]) -> Self {
        match code {
            b"ru" => Language::Ru,
            b"be" => Language::Be,
            b"pf" => Language::Pf,
            _ => Language::En,
        }
    }

    /// Язык по индексу в [`Language::ALL`].
    pub fn from_index(index: usize) -> Self {
        Self::ALL[index.min(Self::ALL.len() - 1)]
    }
}

static mut CURRENT: Language = Language::En;

/// Текущий язык интерфейса.
pub fn language() -> Language {
    unsafe { CURRENT }
}

/// Устанавливает язык интерфейса.
pub fn set_language(language: Language) {
    unsafe {
        CURRENT = language;
    }
}

/// Устанавливает язык по коду из `/etc/locale`.
pub fn set_from_code(code: &[u8]) {
    set_language(Language::from_code(code));
}

/// Следующий язык в переключателе.
pub fn next_language() {
    let index = match language() {
        Language::En => 0,
        Language::Ru => 1,
        Language::Be => 2,
        Language::Pf => 3,
    };

    set_language(Language::ALL[(index + 1) % Language::ALL.len()]);
}

/// Макрос каталога: одна запись содержит переводы всех языков.
macro_rules! messages {
    ($($variant:ident { en: $en:literal, ru: $ru:literal, be: $be:literal $(,)? }),* $(,)?) => {
        /// Строка интерфейса.
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Text {
            $($variant),*
        }

        fn text_en(key: Text) -> &'static [u8] {
            match key {
                $(Text::$variant => loc!($en)),*
            }
        }

        fn text_ru(key: Text) -> &'static [u8] {
            match key {
                $(Text::$variant => loc!($ru)),*
            }
        }

        fn text_be(key: Text) -> &'static [u8] {
            match key {
                $(Text::$variant => loc!($be)),*
            }
        }
    };
}

/// Строка на текущем языке.
pub fn tr(key: Text) -> &'static [u8] {
    match language() {
        Language::En => text_en(key),
        Language::Ru | Language::Pf => text_ru(key),
        Language::Be => text_be(key),
    }
}

/// Переводит сообщение ядра, если для него есть строка каталога.
///
/// Сообщения об ошибках приходят из ядра как готовый текст; здесь
/// переводятся самые частые из них, а неизвестные остаются как есть.
pub fn backend_message(message: &'static [u8]) -> &'static [u8] {
    if language() == Language::En {
        return message;
    }

    match message {
        b"path not found" => tr(Text::ErrPathNotFound),
        b"not a directory" => tr(Text::ErrNotADirectory),
        b"filesystem is read-only" => tr(Text::ErrReadOnly),
        b"no free space" => tr(Text::ErrNoSpace),
        b"destination already exists" => tr(Text::ErrDestinationExists),
        b"directory is not empty" => tr(Text::ErrDirectoryNotEmpty),
        b"directory copying is not supported" => tr(Text::ErrDirectoryCopy),
        b"source and destination are the same" => tr(Text::ErrSamePath),
        b"not enough memory for copy" => tr(Text::ErrCopyMemory),
        b"unsupported filesystem" => tr(Text::ErrUnsupportedFs),
        b"ext4 operation failed" => tr(Text::ErrExt4),
        b"ext4 write disabled: unsafe features" => tr(Text::ErrExt4Write),
        b"invalid path" => tr(Text::ErrInvalidPath),
        b"invalid file name" => tr(Text::ErrInvalidFileName),
        b"permission denied" => tr(Text::ErrPermissionDenied),
        b"page not found (HTTP 404)" => tr(Text::BrowserErrNotFound),
        b"access denied (HTTP 403)" => tr(Text::BrowserErrAccess),
        b"server error (HTTP 5xx)" => tr(Text::BrowserErrServer),
        b"HTTP request failed" => tr(Text::BrowserErrRequest),
        _ => message,
    }
}

/// Кодировка CP866 для буквы Unicode.
const fn glyph_for(code: u32) -> u8 {
    // ASCII совпадает с CP866.
    if code < 0x80 {
        return code as u8;
    }

    // Кириллица А-Я.
    if code >= 0x410 && code <= 0x42f {
        return 0x80 + (code - 0x410) as u8;
    }

    // Строчная а-п и р-я в CP866 лежат в двух разных диапазонах.
    if code >= 0x430 && code <= 0x44f {
        let offset = code - 0x430;

        if offset < 16 {
            return 0xa0 + offset as u8;
        }

        return 0xe0 + (offset - 16) as u8;
    }

    match code {
        0x401 => 0xf0, // Ё
        0x451 => 0xf1, // ё
        0x404 => 0xf2, // Є
        0x454 => 0xf3, // є
        0x407 => 0xf4, // Ї
        0x457 => 0xf5, // ї
        0x40e => 0xf6, // Ў
        0x45e => 0xf7, // ў
        0x406 => CP866_BELARUSIAN_I,       // І
        0x456 => CP866_BELARUSIAN_LOWER_I, // і
        // Типографика, которой нет в CP866: заменяем ближайшим ASCII.
        0x00a0 => b' ',          // неразрывный пробел
        0x2010..=0x2015 => b'-', // дефис, минус, тире
        0x2212 => b'-',          // математический минус
        0x2018 | 0x2019 => b'\'', // ‘ ’
        0x201c | 0x201d => b'"',  // “ ”
        0x00ab | 0x00bb => b'"',  // « »
        0x2026 => b'.',           // …
        _ => CP866_UNKNOWN,
    }
}

/// Длина UTF-8 символа в байтах.
const fn utf8_width(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first < 0xe0 {
        2
    } else if first < 0xf0 {
        3
    } else {
        4
    }
}

/// Декодирует один символ UTF-8.
const fn decode(text: &str, index: usize) -> (u32, usize) {
    let bytes = text.as_bytes();
    let first = bytes[index];
    let width = utf8_width(first);

    if width == 1 {
        return (first as u32, 1);
    }

    if width == 2 {
        return (
            (((first & 0x1f) as u32) << 6) | ((bytes[index + 1] & 0x3f) as u32),
            2,
        );
    }

    if width == 3 {
        return (
            (((first & 0x0f) as u32) << 12)
                | (((bytes[index + 1] & 0x3f) as u32) << 6)
                | ((bytes[index + 2] & 0x3f) as u32),
            3,
        );
    }

    (
        (((first & 0x07) as u32) << 18)
            | (((bytes[index + 1] & 0x3f) as u32) << 12)
            | (((bytes[index + 2] & 0x3f) as u32) << 6)
            | ((bytes[index + 3] & 0x3f) as u32),
        4,
    )
}

/// Сколько байт CP866 займёт строка UTF-8 (один символ — один байт).
pub const fn encoded_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    let mut count = 0usize;

    while index < bytes.len() {
        index += utf8_width(bytes[index]);
        count += 1;
    }

    count
}

/// Переводит строку UTF-8 в CP866 на этапе компиляции.
pub const fn encode<const N: usize>(text: &str) -> [u8; N] {
    let bytes = text.as_bytes();
    let mut output = [0u8; N];
    let mut index = 0usize;
    let mut count = 0usize;

    while index < bytes.len() && count < N {
        let (code, width) = decode(text, index);
        output[count] = glyph_for(code);
        index += width;
        count += 1;
    }

    output
}

/// Переводит UTF-8-текст в CP866 для шрифта оболочки.
///
/// Используется для сетевых сообщений (например, IRC), которые приходят
/// в UTF-8. Неизвестные символы заменяются вопросительным знаком.
pub fn utf8_to_cp866(text: &[u8], out: &mut [u8]) -> usize {
    let mut index = 0usize;
    let mut length = 0usize;

    while index < text.len() && length < out.len() {
        let width = utf8_width(text[index]).min(text.len() - index);
        let (code, _) = decode_bytes(text, index);
        out[length] = glyph_for(code);
        length += 1;
        index += width;
    }

    length
}

/// Переводит текст из CP866 в UTF-8 для отправки в сеть.
pub fn cp866_to_utf8(text: &[u8], out: &mut [u8]) -> usize {
    let mut length = 0usize;

    for &byte in text {
        let code = unicode_for_glyph(byte);
        length = push_utf8(out, length, code);

        if length >= out.len() {
            break;
        }
    }

    length
}

/// Декодирует UTF-8 из байтового среза.
fn decode_bytes(text: &[u8], index: usize) -> (u32, usize) {
    let first = text[index];

    if first < 0x80 {
        return (first as u32, 1);
    }

    if first < 0xe0 && index + 1 < text.len() {
        return (
            (((first & 0x1f) as u32) << 6) | ((text[index + 1] & 0x3f) as u32),
            2,
        );
    }

    if first < 0xf0 && index + 2 < text.len() {
        return (
            (((first & 0x0f) as u32) << 12)
                | (((text[index + 1] & 0x3f) as u32) << 6)
                | ((text[index + 2] & 0x3f) as u32),
            3,
        );
    }

    if index + 3 < text.len() {
        return (
            (((first & 0x07) as u32) << 18)
                | (((text[index + 1] & 0x3f) as u32) << 12)
                | (((text[index + 2] & 0x3f) as u32) << 6)
                | ((text[index + 3] & 0x3f) as u32),
            4,
        );
    }

    (CP866_UNKNOWN as u32, 1)
}

/// Unicode-символ для байта CP866 (обратное [`glyph_for`]).
fn unicode_for_glyph(byte: u8) -> u32 {
    match byte {
        0x00..=0x7f => byte as u32,
        0x80..=0x9f => 0x410 + (byte - 0x80) as u32,
        0xa0..=0xaf => 0x430 + (byte - 0xa0) as u32,
        0xe0..=0xef => 0x440 + (byte - 0xe0) as u32,
        0xf0 => 0x401, // Ё
        0xf1 => 0x451, // ё
        0xf2 => 0x404, // Є
        0xf3 => 0x454, // є
        0xf4 => 0x407, // Ї
        0xf5 => 0x457, // ї
        0xf6 => 0x40e, // Ў
        0xf7 => 0x45e, // ў
        CP866_BELARUSIAN_I => 0x406,
        CP866_BELARUSIAN_LOWER_I => 0x456,
        _ => CP866_UNKNOWN as u32,
    }
}

/// Дописывает Unicode-символ в UTF-8 и возвращает новую длину.
fn push_utf8(buffer: &mut [u8], length: usize, code: u32) -> usize {
    let mut length = length;

    let write = |buffer: &mut [u8], length: &mut usize, byte: u8| {
        if *length < buffer.len() {
            buffer[*length] = byte;
            *length += 1;
        }
    };

    if code < 0x80 {
        write(buffer, &mut length, code as u8);
    } else if code < 0x800 {
        write(buffer, &mut length, 0xc0 | (code >> 6) as u8);
        write(buffer, &mut length, 0x80 | (code & 0x3f) as u8);
    } else {
        write(buffer, &mut length, 0xe0 | (code >> 12) as u8);
        write(buffer, &mut length, 0x80 | ((code >> 6) & 0x3f) as u8);
        write(buffer, &mut length, 0x80 | (code & 0x3f) as u8);
    }

    length
}

/// Строковый литерал в CP866.
macro_rules! loc {
    ($text:literal) => {{
        const LENGTH: usize = $crate::locale::encoded_len($text);
        const BYTES: [u8; LENGTH] = $crate::locale::encode::<LENGTH>($text);
        &BYTES
    }};
}

messages! {
    // Общие названия приложений и пунктов меню.
    AppTerminal { en: "Terminal", ru: "Терминал", be: "Тэрмінал" },
    AppBrowser { en: "Browser", ru: "Браузер", be: "Браўзер" },
    AppFiles { en: "Files", ru: "Файлы", be: "Файлы" },
    AppPview { en: "Pview", ru: "Просмотр", be: "Прагляд" },
    AppPaint { en: "Paint", ru: "Paint", be: "Paint" },
    PaintBrush { en: "Brush", ru: "Кисть", be: "Пэндзаль" },
    PaintEraser { en: "Eraser", ru: "Ластик", be: "Гумка" },
    PaintLine { en: "Line", ru: "Линия", be: "Лінія" },
    PaintRect { en: "Rectangle", ru: "Прямоугольник", be: "Прамавугольнік" },
    PaintEllipse { en: "Ellipse", ru: "Эллипс", be: "Эліпс" },
    PaintFill { en: "Fill", ru: "Заливка", be: "Заліўка" },
    PaintHint { en: "Ctrl+O open, Ctrl+S save, RMB pick / replace", ru: "Ctrl+O открыть, Ctrl+S сохранить, ПКМ цвет / замена", be: "Ctrl+O адкрыць, Ctrl+S захаваць, ПКМ колер / замена" },
    PaintNoMemory { en: "Not enough memory for the canvas", ru: "Не хватает памяти для холста", be: "Не хапае памяці для палатна" },
    PaintSaved { en: "Saved", ru: "Сохранено", be: "Захавана" },
    PaintSaveFailed { en: "Could not save the file", ru: "Не удалось сохранить файл", be: "Не ўдалося захаваць файл" },
    PaintOpened { en: "Opened", ru: "Открыто", be: "Адкрыта" },
    PaintPathEmpty { en: "Enter a file path", ru: "Введите путь к файлу", be: "Увядзіце шлях да файла" },
    PaintOpen { en: "Open image (BMP/PNG)", ru: "Открыть картинку (BMP/PNG)", be: "Адкрыць карцінку (BMP/PNG)" },
    PaintSaveAs { en: "Save as (BMP/PNG)", ru: "Сохранить как (BMP/PNG)", be: "Захаваць як (BMP/PNG)" },
    PaintDialogHint { en: "Enter - OK    Esc - cancel", ru: "Enter - ОК    Esc - отмена", be: "Enter - ОК    Esc - адмена" },

    AppTetris { en: "Tetris", ru: "Тетрис", be: "Тэтрыс" },
    AppSnake { en: "Snake", ru: "Змейка", be: "Змейка" },
    AppEditor { en: "Editor", ru: "Редактор", be: "Рэдактар" },
    AppMusic { en: "PMusic", ru: "PMusic", be: "PMusic" },
    AppIrc { en: "pIRC", ru: "pIRC", be: "pIRC" },
    IrcTitle { en: "pIRC - Internet Relay Chat", ru: "pIRC — интернет-чат IRC", be: "pIRC — інтэрнэт-чат IRC" },
    IrcNick { en: "Nickname", ru: "Ник", be: "Нік" },
    IrcChannel { en: "Channel", ru: "Канал", be: "Канал" },
    IrcHost { en: "Host", ru: "Хост", be: "Хост" },
    IrcPort { en: "Port", ru: "Порт", be: "Порт" },
    IrcTls { en: "Use TLS (ircs)", ru: "Использовать TLS (ircs)", be: "Выкарыстоўваць TLS (ircs)" },
    IrcAllowExpired { en: "Allow expired certificate", ru: "Разрешить просроченный сертификат", be: "Дазволіць пратэрмінаваны сертыфікат" },
    IrcExpiredWarning { en: "! Certificate dates are not checked", ru: "! Срок сертификата не проверяется", be: "! Тэрмін сертыфіката не правяраецца" },
    IrcCustom { en: "Custom server", ru: "Свой сервер", be: "Свой сервер" },
    IrcConnect { en: "Connect", ru: "Подключиться", be: "Падключыцца" },
    IrcSetupHint { en: "Tab - next field, Up/Down - server, Enter - connect", ru: "Tab — следующее поле, Вверх/Вниз — сервер, Enter — подключиться", be: "Tab — наступнае поле, Уверх/Уніз — сервер, Enter — падключыцца" },
    IrcChatHint { en: "Enter - send, Esc - disconnect, PgUp/PgDn - scroll", ru: "Enter — отправить, Esc — отключиться, PgUp/PgDn — прокрутка", be: "Enter — адправіць, Esc — адключыцца, PgUp/PgDn — пракрутка" },
    IrcConnecting { en: "Connecting...", ru: "Подключение...", be: "Падключэнне..." },
    IrcConnected { en: "Connected", ru: "Подключено", be: "Падключана" },
    IrcDisconnected { en: "Disconnected", ru: "Отключено", be: "Адключана" },
    IrcNoNetwork { en: "No network device", ru: "Нет сетевого устройства", be: "Няма сеткавага прыстасавання" },
    IrcCannotResolve { en: "Cannot resolve host", ru: "Не удалось разрешить хост", be: "Не ўдалося вырашыць хост" },
    IrcCannotConnect { en: "Cannot connect", ru: "Не удалось подключиться", be: "Не ўдалося падключыцца" },
    IrcNickInUse { en: "Nickname is already in use", ru: "Ник уже занят", be: "Нік ужо заняты" },
    IrcClosed { en: "Connection closed by server", ru: "Сервер закрыл соединение", be: "Сервер зачыніў злучэнне" },
    IrcSendFailed { en: "Send failed", ru: "Не удалось отправить", be: "Не ўдалося адправіць" },
    IrcUnknownCommand { en: "Unknown command", ru: "Неизвестная команда", be: "Невядомая каманда" },
    IrcUsers { en: "Users", ru: "Пользователи", be: "Карыстальнікі" },
    MusicTitle { en: "PMusic - MP3 on the PC Speaker", ru: "PMusic — MP3 на PC Speaker", be: "PMusic — MP3 на PC Speaker" },
    MusicSubtitle { en: "Monophonic: the melody line is played, not the full mix.", ru: "Монофония: звучит мелодическая линия, а не весь микс.", be: "Манафония: гучыць меладычная лінія, а не ўвесь мікс." },
    MusicHint { en: "Up/Down select, Enter play, Space pause, S stop, R refresh", ru: "Вверх/Вниз выбор, Enter играть, Пробел пауза, S стоп, R обновить", be: "Уверх/Уніз выбар, Enter іграць, Прабел пауза, S стоп, R абнавіць" },
    MusicNoHome { en: "Home directory is not available", ru: "Домашний каталог недоступен", be: "Хатні каталог недаступны" },
    MusicNoFiles { en: "No MP3 files in the home directory", ru: "В домашнем каталоге нет MP3-файлов", be: "У хатнім каталогу няма MP3-файлаў" },
    MusicFilesPrefix { en: "MP3 files: ", ru: "MP3-файлов: ", be: "MP3-файлаў: " },
    MusicNoMemory { en: "Not enough memory for playback", ru: "Не хватает памяти для воспроизведения", be: "Не хапае памяці для прайгравання" },
    MusicEmptyFile { en: "The file is empty", ru: "Файл пустой", be: "Файл пусты" },
    MusicPlayingPrefix { en: "Playing: ", ru: "Играет: ", be: "Іграе: " },
    MusicPaused { en: "Paused", ru: "Пауза", be: "Пауза" },
    MusicResumed { en: "Resumed", ru: "Продолжаем", be: "Працягваем" },
    MusicStopped { en: "Stopped", ru: "Остановлено", be: "Спынена" },
    MusicFinished { en: "Finished", ru: "Завершено", be: "Завершана" },
    MusicFrequencyPrefix { en: "Tone: ", ru: "Тон: ", be: "Тон: " },
    AppPreferences { en: "Preferences", ru: "Настройки", be: "Налады" },
    AppInstaller { en: "Install", ru: "Установка", be: "Усталяванне" },
    Shutdown { en: "Shutdown", ru: "Выключить", be: "Выключыць" },
    ExitToShell { en: "Exit to shell", ru: "Выйти в оболочку", be: "Выйсці ў абалонку" },
    DockRemove { en: "Remove", ru: "Убрать", be: "Прыбраць" },
    DockRestore { en: "Return to dock", ru: "Вернуть в док", be: "Вярнуць у док" },

    // Экран входа.
    Login { en: "login", ru: "логин", be: "лагін" },
    Password { en: "password", ru: "пароль", be: "пароль" },
    LoginIncorrect { en: "Login incorrect", ru: "Неверный логин или пароль", be: "Няверны лагін або пароль" },
    LoginHint { en: "Enter - sign in    Esc - console", ru: "Enter - вход    Esc - консоль", be: "Enter - уваход    Esc - кансоль" },

    // Установщик.
    InstallTitle { en: "Install Perfix on an ext4 partition", ru: "Установка Perfix на раздел ext4", be: "Усталяванне Perfix на раздзел ext4" },
    InstallSubtitle { en: "ext4 installs without formatting. Disks without a table can get MBR here.", ru: "ext4 — без форматирования. Диску без таблицы можно создать MBR здесь.", be: "ext4 — без фарматавання. Дыску без табліцы можна стварыць MBR тут." },
    Language { en: "Language", ru: "Язык", be: "Мова" },
    NoPartitions { en: "No partitions found.", ru: "Разделы не найдены.", be: "Раздзелы не знойдзены." },
    SelectPartition { en: "Select a partition. Only ext4 installs without formatting.", ru: "Выберите раздел. Только ext4 ставится без форматирования.", be: "Выберыце раздзел. Толькі ext4 ставіцца без фарматавання." },
    PartitionPrefix { en: "Partition ", ru: "Раздел ", be: "Раздзел " },
    DiskPrefix { en: "Disk ", ru: "Диск ", be: "Дыск " },
    NoMbrTag { en: "   no MBR ", ru: "   нет MBR", be: "   няма MBR" },
    Ext4Tag { en: "   ext4   ", ru: "   ext4   ", be: "   ext4   " },
    OtherTag { en: "   other  ", ru: "  другой  ", be: "   іншы   " },
    MibSuffix { en: " MiB", ru: " МиБ", be: " МіБ" },
    UserName { en: "User name", ru: "Имя пользователя", be: "Імя карыстальніка" },
    UserPassword { en: "User password", ru: "Пароль пользователя", be: "Пароль карыстальніка" },
    SuperuserPassword { en: "Superuser password", ru: "Пароль суперпользователя", be: "Пароль суперкарыстальніка" },
    TimeZone { en: "Time zone", ru: "Часовой пояс", be: "Часавы пояс" },
    InstallHint { en: "Tab: fields  Enter: install  L: language  Passwords are case-sensitive.", ru: "Tab — поля. Enter — установка. L — язык. Пароли учитывают регистр.", be: "Tab — палі. Enter — усталяванне. L — мова. Паролі ўлічваюць рэгістр." },
    FormatCheckbox { en: "Format as ext4 (erases partition data)  [Space]", ru: "Форматировать как ext4 (стирает данные раздела)  [Space]", be: "Фарматаваць як ext4 (сцірае даныя раздзела)  [Space]" },
    InstallButton { en: "Install", ru: "Установить", be: "Усталяваць" },
    CreateMbrButton { en: "Create MBR", ru: "Создать MBR", be: "Стварыць MBR" },
    MbrCreated { en: "MBR created: the disk now has one ext4 partition. Format is enabled.", ru: "Таблица MBR создана: на диске появился один раздел ext4. Форматирование включено.", be: "Табліца MBR створана: на дыску з'явіўся адзін раздзел ext4. Фарматаванне ўключана." },
    ErrCreateMbrFirst { en: "Create the MBR table first to install on this disk.", ru: "Сначала создайте таблицу MBR, чтобы установить систему на этот диск.", be: "Спачатку стварыце табліцу MBR, каб усталяваць сістэму на гэты дыск." },
    FormatEnabled { en: "Format enabled: the selected partition will be erased.", ru: "Форматирование включено: данные выбранного раздела будут стёрты.", be: "Фарматаванне ўключана: даныя выбранага раздзела будуць сцёртыя." },
    FormatDisabled { en: "Format disabled: only existing ext4 can be installed.", ru: "Форматирование выключено: можно ставить только на существующий ext4.", be: "Фарматаванне выключана: можна ставіць толькі на існуючы ext4." },
    InstallOkFormat { en: "Partition formatted as ext4, Perfix and GRUB installed.", ru: "Раздел отформатирован как ext4, Perfix и GRUB установлены.", be: "Раздзел адфарматаваны як ext4, Perfix і GRUB усталяваныя." },
    InstallOk { en: "Installed /perfix.elf and GRUB. Reboot to start Perfix.", ru: "Установлены /perfix.elf и GRUB. Перезагрузитесь для запуска Perfix.", be: "Усталяваныя /perfix.elf і GRUB. Перазагрузіцеся для запуску Perfix." },
    InstallFailedPrefix { en: "Install failed: ", ru: "Ошибка установки: ", be: "Памылка ўсталявання: " },
    ErrEnterUserName { en: "Enter a user name (1-16 characters).", ru: "Введите имя пользователя (1-16 символов).", be: "Увядзіце імя карыстальніка (1-16 сімвалаў)." },
    ErrUserNameChars { en: "User name may contain only letters, digits, '_' and '-'.", ru: "Имя может содержать только буквы, цифры, '_' и '-'.", be: "Імя можа змяшчаць толькі літары, лічбы, '_' і '-'." },
    ErrEnterPassword { en: "Enter a user password.", ru: "Введите пароль пользователя.", be: "Увядзіце пароль карыстальніка." },
    ErrEnterSuperPassword { en: "Enter a superuser password.", ru: "Введите пароль суперпользователя.", be: "Увядзіце пароль суперкарыстальніка." },
    ErrPartitionNotExt4 { en: "Partition is not ext4. Enable 'Format as ext4' to erase it.", ru: "Раздел не ext4. Включите 'Форматировать как ext4', чтобы стереть его.", be: "Раздзел не ext4. Уключыце 'Фарматаваць як ext4', каб сцерці яго." },

    // Ошибки установщика ядра.
    ErrNoPayload { en: "installer payload is missing (boot as ISO)", ru: "нет данных установщика (загрузитесь с ISO)", be: "няма даных усталявальніка (загрузіцеся з ISO)" },
    ErrPartitionNotFound { en: "partition not found", ru: "раздел не найден", be: "раздзел не знойдзены" },
    ErrNotExt4 { en: "only ext4 partitions are supported", ru: "поддерживаются только разделы ext4", be: "падтрымліваюцца толькі раздзелы ext4" },
    ErrNotMbr { en: "only MBR disks are supported", ru: "поддерживаются только диски MBR", be: "падтрымліваюцца толькі дыскі MBR" },
    ErrNoGap { en: "not enough space after MBR for core.img", ru: "недостаточно места после MBR для core.img", be: "недастаткова месца пасля MBR для core.img" },
    ErrMountFailed { en: "could not mount ext4 partition for writing", ru: "не удалось смонтировать раздел ext4 для записи", be: "не ўдалося зманіраваць раздзел ext4 для запісу" },
    ErrKernelWriteFailed { en: "could not write /perfix.elf", ru: "не удалось записать /perfix.elf", be: "не ўдалося запісаць /perfix.elf" },
    ErrBootWriteFailed { en: "could not write boot.img to MBR", ru: "не удалось записать boot.img в MBR", be: "не ўдалося запісаць boot.img у MBR" },
    ErrCoreWriteFailed { en: "could not write core.img after MBR", ru: "не удалось записать core.img после MBR", be: "не ўдалося запісаць core.img пасля MBR" },
    ErrGrubConfigWriteFailed { en: "could not write /boot/grub/grub.cfg", ru: "не удалось записать /boot/grub/grub.cfg", be: "не ўдалося запісаць /boot/grub/grub.cfg" },
    ErrMarkerWriteFailed { en: "could not write /etc/InstallSuccess", ru: "не удалось записать /etc/InstallSuccess", be: "не ўдалося запісаць /etc/InstallSuccess" },
    ErrAccountsWriteFailed { en: "could not create /etc/users or /home/<user>", ru: "не удалось создать /etc/users или /home/<user>", be: "не ўдалося стварыць /etc/users або /home/<user>" },
    ErrSystemFilesWriteFailed { en: "could not write /etc/pfpak/repo.list or CA certificates", ru: "не удалось записать /etc/pfpak/repo.list или сертификаты CA", be: "не ўдалося запісаць /etc/pfpak/repo.list або сертыфікаты CA" },
    ErrInvalidCredentials { en: "invalid user name or empty password", ru: "неверное имя пользователя или пустой пароль", be: "нявернае імя карыстальніка або пусты пароль" },
    ErrFormatFailed { en: "could not format partition as ext4", ru: "не удалось отформатировать раздел как ext4", be: "не ўдалося адфарматаваць раздзел як ext4" },
    ErrMbrExists { en: "disk already has a partition table", ru: "на диске уже есть таблица разделов", be: "на дыску ўжо ёсць табліца раздзелаў" },
    ErrDiskTooSmall { en: "disk is too small for a partition", ru: "диск слишком мал для раздела", be: "дыск занадта малы для раздзела" },
    ErrCreateMbrFailed { en: "could not create the MBR partition table", ru: "не удалось создать таблицу разделов MBR", be: "не ўдалося стварыць табліцу раздзелаў MBR" },

    // Файловый менеджер.
    FmUp { en: "Up", ru: "Вверх", be: "Уверх" },
    FmNew { en: "New", ru: "Создать", be: "Стварыць" },
    FmRename { en: "Rename", ru: "Переимен.", be: "Пераймен." },
    FmDelete { en: "Delete", ru: "Удалить", be: "Выдаліць" },
    FmCopy { en: "Copy", ru: "Копир.", be: "Капір." },
    FmCut { en: "Cut", ru: "Вырезать", be: "Вырэзаць" },
    FmPaste { en: "Paste", ru: "Вставить", be: "Уставіць" },
    FmOpen { en: "Open", ru: "Открыть", be: "Адкрыць" },
    FmNoPartitions { en: "No supported partitions found", ru: "Поддерживаемые разделы не найдены", be: "Прыдатныя раздзелы не знойдзены" },
    FmItemsPrefix { en: "Items: ", ru: "Элементов: ", be: "Элементаў: " },
    FmInvalidName { en: "Invalid file name", ru: "Неверное имя файла", be: "Нявернае імя файла" },
    FmNothingSelected { en: "nothing selected", ru: "ничего не выбрано", be: "нічога не выбрана" },
    FmFolderCreated { en: "Folder created", ru: "Папка создана", be: "Папка створана" },
    FmRenamed { en: "Renamed", ru: "Переименовано", be: "Перайменавана" },
    FmDeleted { en: "Deleted", ru: "Удалено", be: "Выдалена" },
    FmCutDone { en: "Cut", ru: "Вырезано", be: "Вырэзана" },
    FmCopied { en: "Copied", ru: "Скопировано", be: "Скапіравана" },
    FmMoved { en: "Moved", ru: "Перемещено", be: "Перамешчана" },
    FmClipboardEmpty { en: "Clipboard is empty", ru: "Буфер обмена пуст", be: "Буфер абмену пусты" },
    FmNewFolderPrefix { en: "New folder: ", ru: "Новая папка: ", be: "Новая папка: " },
    FmRenameToPrefix { en: "Rename to: ", ru: "Переименовать в: ", be: "Перайменаваць у: " },
    FmDeletePrefix { en: "Delete ", ru: "Удалить ", be: "Выдаліць " },
    FmYesNo { en: "? (y/n)", ru: "? (y/n)", be: "? (y/n)" },
    FmDisks { en: "Disks", ru: "Диски", be: "Дыскі" },
    FmName { en: "Name", ru: "Имя", be: "Імя" },
    FmSize { en: "Size", ru: "Размер", be: "Памер" },
    FmDir { en: "DIR", ru: "ПАПКА", be: "ПАПКА" },
    FmBytes { en: " bytes", ru: " байт", be: " байт" },
    FmOther { en: "other", ru: "другой", be: "іншы" },

    // Просмотр изображений.
    PvNoHome { en: "No home directory. Open an image from fmgr or pterm.", ru: "Нет домашнего каталога. Откройте изображение в fmgr или pterm.", be: "Няма хатняга каталога. Адкрыйце выяву ў fmgr або pterm." },
    PvNoImagesStatus { en: "No PNG or BMP images in the home directory.", ru: "В домашнем каталоге нет изображений PNG или BMP.", be: "У хатнім каталогу няма выяў PNG або BMP." },
    PvImagesPrefix { en: "Images: ", ru: "Изображений: ", be: "Выяў: " },
    PvNoImages { en: "No images. Put a PNG or BMP file in your home directory.", ru: "Нет изображений. Положите файл PNG или BMP в домашний каталог.", be: "Няма выяў. Пакладзіце файл PNG або BMP у хатні каталог." },
    PvNoMemory { en: "Not enough memory for an image buffer.", ru: "Недостаточно памяти для буфера изображения.", be: "Недастаткова памяці для буфера выявы." },
    PvShownAs { en: ", shown as ", ru: ", показано как ", be: ", паказана як " },
    PvWallpaperHint { en: "  W = wallpaper", ru: "  W = обои", be: "  W = шпалеры" },
    PvImages { en: "Images", ru: "Изображения", be: "Выявы" },
    PvWallpaper { en: "Wallpaper", ru: "Обои", be: "Шпалеры" },
    PvChooseImage { en: "Choose an image", ru: "Выберите изображение", be: "Выберыце выяву" },

    // Ошибки декодера изображений.
    ImgNotPng { en: "not a PNG file", ru: "это не файл PNG", be: "гэта не файл PNG" },
    ImgNotBmp { en: "not a BMP file", ru: "это не файл BMP", be: "гэта не файл BMP" },
    ImgPngHeader { en: "corrupted PNG header", ru: "повреждён заголовок PNG", be: "пашкоджаны загаловак PNG" },
    ImgPngNoHeader { en: "corrupted PNG (no header)", ru: "повреждён PNG (нет заголовка)", be: "пашкоджаны PNG (няма загалоўка)" },
    ImgPngChunk { en: "corrupted PNG chunk", ru: "повреждён блок PNG", be: "пашкоджаны блок PNG" },
    ImgPngNoData { en: "PNG has no image data", ru: "в PNG нет данных изображения", be: "у PNG няма даных выявы" },
    ImgPngFormat { en: "unsupported PNG color format", ru: "неподдерживаемый формат цвета PNG", be: "непадтрымліваемы фармат колеру PNG" },
    ImgPngCompressedHeader { en: "unsupported PNG (compressed header)", ru: "неподдерживаемый PNG (сжатый заголовок)", be: "непадтрымліваемы PNG (сціснуты загаловак)" },
    ImgInterlacedMemory { en: "not enough memory for interlaced PNG", ru: "недостаточно памяти для чересстрочного PNG", be: "недастаткова памяці для празрадковага PNG" },
    ImgUnexpectedPngEnd { en: "unexpected end of PNG data", ru: "неожиданный конец данных PNG", be: "нечаканы канец даных PNG" },
    ImgUnexpectedImageEnd { en: "unexpected end of image data", ru: "неожиданный конец данных изображения", be: "нечаканы канец даных выявы" },
    ImgUnexpectedFileEnd { en: "unexpected end of file", ru: "неожиданный конец файла", be: "нечаканы канец файла" },
    ImgZlibHeader { en: "corrupted zlib header", ru: "повреждён заголовок zlib", be: "пашкоджаны загаловак zlib" },
    ImgZlibStream { en: "unsupported zlib stream", ru: "неподдерживаемый поток zlib", be: "непадтрымліваемы паток zlib" },
    ImgDeflateHeader { en: "corrupted DEFLATE header", ru: "повреждён заголовок DEFLATE", be: "пашкоджаны загаловак DEFLATE" },
    ImgDeflateCode { en: "corrupted DEFLATE code", ru: "повреждён код DEFLATE", be: "пашкоджаны код DEFLATE" },
    ImgDeflateTable { en: "corrupted DEFLATE table", ru: "повреждена таблица DEFLATE", be: "пашкоджана табліца DEFLATE" },
    ImgDeflateLength { en: "bad DEFLATE length", ru: "неверная длина DEFLATE", be: "няверная даўжыня DEFLATE" },
    ImgDeflateDistance { en: "bad DEFLATE distance", ru: "неверное расстояние DEFLATE", be: "няверная адлегласць DEFLATE" },
    ImgDeflateRepeat { en: "corrupted DEFLATE repeat", ru: "повреждён повтор DEFLATE", be: "пашкоджаны паўтор DEFLATE" },
    ImgDeflateBlock { en: "invalid DEFLATE block", ru: "неверный блок DEFLATE", be: "няверны блок DEFLATE" },
    ImgStoredBlock { en: "corrupted stored block", ru: "повреждён несжатый блок", be: "пашкоджаны несціснуты блок" },
    ImgTooLarge { en: "image is too large", ru: "изображение слишком большое", be: "выява занадта вялікая" },
    ImgBmpHeader { en: "unsupported BMP header", ru: "неподдерживаемый заголовок BMP", be: "непадтрымліваемы загаловак BMP" },
    ImgBmpSize { en: "corrupted BMP size", ru: "повреждён размер BMP", be: "пашкоджаны памер BMP" },
    ImgBmpPalette { en: "corrupted BMP palette offset", ru: "повреждено смещение палитры BMP", be: "пашкоджана зрушэнне палітры BMP" },
    ImgBmpDepth { en: "unsupported BMP color depth", ru: "неподдерживаемая глубина цвета BMP", be: "непадтрымліваемая глыбіня колеру BMP" },
    ImgBmpCompressed { en: "unsupported compressed BMP", ru: "неподдерживаемый сжатый BMP", be: "непадтрымліваемы сціснуты BMP" },
    ImgBmpBitfields { en: "unsupported BMP bitfields", ru: "неподдерживаемые битовые поля BMP", be: "непадтрымліваемыя бітавыя поля BMP" },
    ImgFormat { en: "unsupported image format (need PNG, BMP or GIF)", ru: "неподдерживаемый формат изображения (нужен PNG, BMP или GIF)", be: "непадтрымліваемы фармат выявы (патрэбен PNG, BMP або GIF)" },

    // Настройки.
    PrefLookAndFeel { en: "Look and Feel", ru: "Внешний вид", be: "Знешні выгляд" },
    PrefAbout { en: "About", ru: "О системе", be: "Пра сістэму" },
    PrefDateTime { en: "Date & Time", ru: "Дата и время", be: "Дата і час" },
    PrefDesktopBackground { en: "Desktop background", ru: "Фон рабочего стола", be: "Фон працоўнага стала" },
    PrefWindowBorders { en: "Window borders", ru: "Рамки окон", be: "Рамкі акон" },
    PrefWallpaper { en: "Wallpaper", ru: "Обои", be: "Шпалеры" },
    PrefNoWallpaper { en: "None - open a photo in pview and press W", ru: "Нет - откройте фото в pview и нажмите W", be: "Няма - адкрыйце фота ў pview і націсніце W" },
    PrefClear { en: "Clear", ru: "Убрать", be: "Прыбраць" },
    PrefSavedAutomatically { en: "Changes are saved automatically.", ru: "Изменения сохраняются автоматически.", be: "Змены захоўваюцца аўтаматычна." },
    PrefNoSystemInfo { en: "System information unavailable", ru: "Системная информация недоступна", be: "Сістэмная інфармацыя недаступная" },
    PrefSponsors { en: "Sponsors", ru: "Спонсоры", be: "Спонсары" },
    PrefSponsorPartner { en: "Otkatka.by - Sliding gates across Minsk region", ru: "Otkatka.by - Откатные ворота по Минской области", be: "Otkatka.by - Адкатныя вароты па Мінскай вобласці" },
    PrefTimeZone { en: "Time zone", ru: "Часовой пояс", be: "Часавы пояс" },
    PrefThirtyMinutes { en: "30 minutes", ru: "30 минут", be: "30 хвілін" },
    PrefTimeZoneHint { en: "Use - / + or the arrow keys to change the time zone.", ru: "Меняйте пояс кнопками - / + или стрелками.", be: "Змяняйце пояс кнопкамі - / + або стрэлкамі." },
    PrefTimeZoneSaved { en: "Saved to /etc/timezone.", ru: "Сохранено в /etc/timezone.", be: "Захавана ў /etc/timezone." },
    PrefTimeZoneSession { en: "Applied for this session only (no writable /etc).", ru: "Применено только до перезагрузки (нет доступа к /etc).", be: "Ужыта толькі да перазагрузкі (няма доступу да /etc)." },
    PrefLocalTime { en: "Local time:", ru: "Местное время:", be: "Мясцовы час:" },
    PrefDockSize { en: "Dock size:", ru: "Размер дока:", be: "Памер дока:" },
    PrefDockAutohide { en: "Auto-hide dock", ru: "Автоскрытие дока", be: "Аўтасховішча дока" },
    PrefDockColor { en: "Dock color:", ru: "Цвет дока:", be: "Колер дока:" },

    // PfPak Store.
    StoreSearch { en: "Search:", ru: "Поиск:", be: "Пошук:" },
    StoreAll { en: "All", ru: "Все", be: "Усе" },
    StoreInstalled { en: "Installed", ru: "Установленные", be: "Усталяваныя" },
    StoreCategories { en: "Categories:", ru: "Категории:", be: "Катэгорыі:" },
    StoreCategoriesAll { en: "Categories: all", ru: "Категории: все", be: "Катэгорыі: усе" },
    StoreName { en: "Name", ru: "Название", be: "Назва" },
    StoreCategory { en: "Category", ru: "Категория", be: "Катэгорыя" },
    StoreNoPackages { en: "No packages", ru: "Нет пакетов", be: "Няма пакетаў" },
    StoreOther { en: "Other", ru: "Другое", be: "Іншае" },
    StoreNoSelected { en: "No package selected", ru: "Пакет не выбран", be: "Пакет не абраны" },
    StoreInstall { en: "Install", ru: "Установить", be: "Усталяваць" },
    StoreRemove { en: "Remove", ru: "Удалить", be: "Выдаліць" },
    StoreBack { en: "Back", ru: "Назад", be: "Назад" },
    StoreArchitectures { en: "Architectures:", ru: "Архитектуры:", be: "Архітэктуры:" },
    StoreType { en: "Type:", ru: "Тип:", be: "Тып:" },
    StorePackage { en: "Package:", ru: "Пакет:", be: "Пакет:" },
    StoreInstalledField { en: "Installed:", ru: "Установлен:", be: "Усталяваны:" },
    StoreYes { en: "yes", ru: "да", be: "так" },
    StoreNo { en: "no", ru: "нет", be: "не" },
    StoreDescription { en: "Description:", ru: "Описание:", be: "Апісанне:" },
    StoreCatalogHint { en: "Up/Down select, Enter details, Left/Right filter, letters search", ru: "Вверх/вниз - выбор, Enter - подробнее, влево/вправо - фильтр, буквы - поиск", be: "Уверх/уніз - выбар, Enter - падрабязней, улева/управа - фільтр, літары - пошук" },
    StoreDetailsHint { en: "i - install/remove, Esc - back", ru: "i - установить/удалить, Esc - назад", be: "i - усталяваць/выдаліць, Esc - назад" },
    StoreCatalogLoaded { en: "catalog loaded", ru: "каталог загружен", be: "каталог загружаны" },
    StoreCatalogEmpty { en: "no packages in repository", ru: "в репозитории нет пакетов", be: "у рэпазіторыі няма пакетаў" },
    StoreRepoMissing { en: "repo.list not found", ru: "файл repo.list не найден", be: "файл repo.list не знойдзены" },
    StoreRepoEmpty { en: "repo.list is empty", ru: "repo.list пуст", be: "repo.list пусты" },
    StoreRepoBad { en: "repo.list: bad line", ru: "repo.list: неверная строка", be: "repo.list: няправільны радок" },
    StoreUrlLong { en: "repo.list: url too long", ru: "repo.list: слишком длинный адрес", be: "repo.list: задоўгі адрас" },
    StoreIndexFailed { en: "cannot load INDEX", ru: "не удалось загрузить INDEX", be: "не ўдалося загрузіць INDEX" },
    StoreDone { en: "done", ru: "готово", be: "гатова" },

    // Браузер.
    BrowserUrl { en: "URL", ru: "Адрес", be: "Адрас" },
    BrowserEnterUrl { en: "Enter a URL", ru: "Введите адрес", be: "Увядзіце адрас" },
    BrowserLoading { en: "Loading...", ru: "Загрузка...", be: "Загрузка..." },
    BrowserHint { en: "Perfbrowse: type a URL and press Enter", ru: "Perfbrowse: введите адрес и нажмите Enter", be: "Perfbrowse: увядзіце адрас і націсніце Enter" },
    BrowserLinkHint { en: "Tab - links and fields, Enter - open or submit, Esc - cancel", ru: "Tab - ссылки и поля, Enter - открыть или отправить, Esc - отмена", be: "Tab - спасылкі і палі, Enter - адкрыць або адправіць, Esc - адмена" },
    BrowserField { en: "Field: ", ru: "Поле: ", be: "Поле: " },
    BrowserButton { en: "button", ru: "кнопка", be: "кнопка" },
    BrowserSubmit { en: "Submit", ru: "Отправить", be: "Адправіць" },
    BrowserReset { en: "Reset", ru: "Сброс", be: "Скід" },
    BrowserDownloading { en: "Downloading file...", ru: "Загрузка файла...", be: "Загрузка файла..." },
    BrowserDownloaded { en: "Saved: ", ru: "Сохранено: ", be: "Захавана: " },
    BrowserLink { en: "Link: ", ru: "Ссылка: ", be: "Спасылка: " },
    BrowserImageLoading { en: "Loading image...", ru: "Загрузка изображения...", be: "Загрузка выявы..." },
    BrowserImageFailed { en: "[image unavailable]", ru: "[изображение недоступно]", be: "[выява недаступная]" },
    BrowserUnsupportedUrl { en: "unsupported address", ru: "неподдерживаемый адрес", be: "непадтрымліваемы адрас" },
    BrowserErrNotFound { en: "page not found (HTTP 404)", ru: "страница не найдена (HTTP 404)", be: "старонка не знойдзена (HTTP 404)" },
    BrowserErrAccess { en: "access denied (HTTP 403)", ru: "доступ запрещён (HTTP 403)", be: "доступ забаронены (HTTP 403)" },
    BrowserErrServer { en: "server error (HTTP 5xx)", ru: "ошибка сервера (HTTP 5xx)", be: "памылка сервера (HTTP 5xx)" },
    BrowserErrRequest { en: "HTTP request failed", ru: "HTTP-запрос не выполнен", be: "HTTP-запыт не выкананы" },

    // Терминал.
    TermWelcome { en: "Perfix pterm", ru: "Perfix pterm", be: "Perfix pterm" },
    TermCommands { en: "Commands are executed by the Perfix shell.", ru: "Команды выполняет оболочка Perfix.", be: "Каманды выконвае абалонка Perfix." },
    TermHelp { en: "Type help to list commands, exit to close pdesk.", ru: "Введите help для списка команд, exit для выхода.", be: "Увядзіце help для спісу каманд, exit для выхаду." },
    TermPassword { en: "password: ", ru: "пароль: ", be: "пароль: " },
    TermElevCancelled { en: "elev: cancelled", ru: "elev: отменено", be: "elev: адменена" },
    TermElevUsage { en: "Usage: elev <command>", ru: "Использование: elev <команда>", be: "Выкарыстанне: elev <каманда>" },
    TermEditorUnsaved { en: "tedit: unsaved changes in the editor", ru: "tedit: в редакторе есть несохранённые изменения", be: "tedit: у рэдактары ёсць незахаваныя змены" },
    TermShutdownFailed { en: "shutdown: failed", ru: "выключение: ошибка", be: "выключэнне: памылка" },
    Reboot { en: "Reboot", ru: "Перезагрузка", be: "Перазагрузка" },
    WallpaperOpenFirst { en: "Open an image before setting a wallpaper.", ru: "Сначала откройте изображение, чтобы поставить обои.", be: "Спачатку адкрыйце выяву, каб паставіць шпалеры." },
    WallpaperSaved { en: "Wallpaper saved.", ru: "Обои сохранены.", be: "Шпалеры захаваныя." },
    WallpaperSession { en: "Wallpaper set for this session only.", ru: "Обои применены только до перезагрузки.", be: "Шпалеры ўжытыя толькі да перазагрузкі." },
    ErrNoWallpaperMemory { en: "not enough memory for a wallpaper", ru: "недостаточно памяти для обоев", be: "недастаткова памяці для шпалер" },
    ErrWallpaperNotReady { en: "wallpaper is not ready", ru: "обои ещё не готовы", be: "шпалеры яшчэ не гатовыя" },
    ErrFileAccess { en: "file access is not available", ru: "доступ к файлам недоступен", be: "доступ да файлаў недаступны" },
    ErrBrowserUnavailable { en: "browser is not available", ru: "браузер недоступен", be: "браўзер недаступны" },
    ErrGeneric { en: "operation failed", ru: "операция не удалась", be: "аперацыя не ўдалася" },

    // Игры.
    GameScore { en: "SCORE ", ru: "СЧЁТ ", be: "ЛІК " },
    GameLines { en: "LINES ", ru: "ЛИНИИ ", be: "ЛІНІІ " },
    GameNext { en: "NEXT", ru: "ДАЛЕЕ", be: "ДАЛЕЙ" },
    GameOver { en: "GAME OVER", ru: "КОНЕЦ ИГРЫ", be: "КАНЕЦ ГУЛЬНІ" },
    GameRestart { en: "ENTER - RESTART", ru: "ENTER - ЗАНОВО", be: "ENTER - ЗНОЎ" },
    GamePressArrow { en: "PRESS ARROW", ru: "НАЖМИТЕ СТРЕЛКУ", be: "НАЦІСНІЦЕ СТРЭЛКУ" },

    // Редактор.
    EditFile { en: "File", ru: "Файл", be: "Файл" },
    EditEdit { en: "Edit", ru: "Правка", be: "Праўка" },
    EditFormat { en: "Format", ru: "Формат", be: "Фармат" },
    EditView { en: "View", ru: "Вид", be: "Выгляд" },
    EditHelp { en: "Help", ru: "Справка", be: "Даведка" },
    EditSave { en: "Save", ru: "Сохранить", be: "Захаваць" },
    EditSaveAs { en: "Save As...", ru: "Сохранить как...", be: "Захаваць як..." },
    EditExit { en: "Exit", ru: "Выход", be: "Выхад" },
    EditCutLine { en: "Cut line", ru: "Вырезать строку", be: "Вырэзаць радок" },
    EditCopyLine { en: "Copy line", ru: "Копировать строку", be: "Капіяваць радок" },
    EditUndo { en: "Undo", ru: "Отменить", be: "Адмяніць" },
    EditRedo { en: "Redo", ru: "Повторить", be: "Паўтарыць" },
    EditFind { en: "Find...", ru: "Поиск...", be: "Пошук..." },
    EditReplace { en: "Replace...", ru: "Замена...", be: "Замена..." },
    EditPaste { en: "Paste", ru: "Вставить", be: "Уставіць" },
    EditWrapOn { en: "Word wrap: on", ru: "Перенос слов: вкл.", be: "Перанос слоў: укл." },
    EditWrapOff { en: "Word wrap: off", ru: "Перенос слов: выкл.", be: "Перанос слоў: выкл." },
    EditStatusOn { en: "Status bar: on", ru: "Строка состояния: вкл.", be: "Радок стану: укл." },
    EditStatusOff { en: "Status bar: off", ru: "Строка состояния: выкл.", be: "Радок стану: выкл." },
    EditShortcuts { en: "Keyboard shortcuts", ru: "Горячие клавиши", be: "Гарачыя клавішы" },
    EditAbout { en: "About tedit", ru: "О tedit", be: "Пра tedit" },
    EditTruncatedFile { en: "File truncated to 65536 bytes", ru: "Файл обрезан до 65536 байт", be: "Файл абрэзаны да 65536 байт" },
    EditNewFile { en: "New file", ru: "Новый файл", be: "Новы файл" },
    EditSavePrompt { en: "Save modified buffer? Y=yes N=no ^C=cancel", ru: "Сохранить изменения? Y=да N=нет ^C=отмена", be: "Захаваць змены? Y=так N=не ^C=адмена" },
    EditSaveAsPrompt { en: "Save as: enter a file name", ru: "Сохранить как: введите имя файла", be: "Захаваць як: увядзіце імя файла" },
    EditSaveNoName { en: "Save failed: no file name", ru: "Ошибка сохранения: нет имени файла", be: "Памылка захавання: няма імя файла" },
    EditSavedPrefix { en: "Saved: ", ru: "Сохранено: ", be: "Захавана: " },
    EditBytesSuffix { en: " bytes)", ru: " байт)", be: " байт)" },
    EditSaveFailedPrefix { en: "Save failed: ", ru: "Ошибка сохранения: ", be: "Памылка захавання: " },
    EditBufferFullFile { en: "Buffer full: file is too large", ru: "Буфер заполнен: файл слишком большой", be: "Буфер запоўнены: файл занадта вялікі" },
    EditLineTooLong { en: "Line is too long for the cut buffer", ru: "Строка слишком длинна для буфера", be: "Радок занадта доўгі для буфера" },
    EditNothingToCut { en: "Nothing to cut", ru: "Нечего вырезать", be: "Няма чаго вырэзаць" },
    EditCutLineHint { en: "Cut current line  (^U to paste)", ru: "Строка вырезана  (^U вставить)", be: "Радок вырэзаны  (^U уставіць)" },
    EditNothingToPaste { en: "Nothing to paste", ru: "Нечего вставить", be: "Няма чаго ўставіць" },
    EditBufferFullPaste { en: "Buffer full: cannot paste", ru: "Буфер заполнен: вставка невозможна", be: "Буфер запоўнены: устаўка немагчымая" },
    EditHelpHintFull { en: "^O save  ^S save as  ^W exit  ^C copy  ^X cut  ^V paste  ^Z undo  ^Y redo  ^F find  ^R replace", ru: "^O сохр.  ^S как  ^W выход  ^C копир.  ^X выр.  ^V вст.  ^Z отмена  ^Y повтор  ^F поиск  ^R замена", be: "^O захав.  ^S як  ^W выхад  ^C капіяваць  ^X выр.  ^V уставіць  ^Z адмена  ^Y паўтор  ^F пошук  ^R замена" },
    EditHelpHintShort { en: "Arrows move  ^O save  ^W exit  ^C copy  ^X cut  ^V paste  ^Z undo  ^F find", ru: "Стрелки - курсор  ^O сохр.  ^W выход  ^C копир.  ^X выр.  ^V вст.  ^Z отмена  ^F поиск", be: "Стрэлкі - курсор  ^O захав.  ^W выхад  ^C капіяваць  ^X выр.  ^V уставіць  ^Z адмена  ^F пошук" },
    EditAboutText { en: "tedit 0.3.2 - Perfix Notepad-style editor", ru: "tedit 0.3.2 - редактор Perfix в стиле Блокнота", be: "tedit 0.3.2 - рэдактар Perfix у стылі Нататніка" },
    EditUntitled { en: "untitled", ru: "без имени", be: "без імя" },
    EditModified { en: "  [Modified]", ru: "  [Изменён]", be: "  [Зменены]" },
    EditTruncated { en: "  [Truncated]", ru: "  [Обрезан]", be: "  [Абрэзаны]" },
    EditLinePrefix { en: "Ln ", ru: "Стр. ", be: "Рад. " },
    EditColumnPrefix { en: ", Col ", ru: ", Стлб ", be: ", Слп " },
    EditSaveAsTitle { en: "Save As", ru: "Сохранить как", be: "Захаваць як" },
    EditFileName { en: "File name:", ru: "Имя файла:", be: "Імя файла:" },
    EditPathHint { en: "/path/file.txt", ru: "/путь/файл.txt", be: "/шлях/файл.txt" },
    EditSaveCancel { en: "Enter - save   Esc - cancel", ru: "Enter - сохранить   Esc - отмена", be: "Enter - захаваць   Esc - адмена" },

    EditNothingToUndo { en: "Nothing to undo", ru: "Нечего отменять", be: "Няма чаго адмяніць" },
    EditUndoHint { en: "Undo", ru: "Отменено", be: "Адменена" },
    EditNothingToRedo { en: "Nothing to redo", ru: "Нечего повторять", be: "Няма чаго паўтарыць" },
    EditRedoHint { en: "Redo", ru: "Повторено", be: "Паўторана" },
    EditRedoUnavailable { en: "Redo unavailable: edit is too large", ru: "Повтор невозможен: правка слишком большая", be: "Паўтор немагчымы: праўка занадта вялікая" },
    EditCopiedLine { en: "Line copied  (^V to paste)", ru: "Строка скопирована  (^V вставить)", be: "Радок скапіяваны  (^V уставіць)" },
    EditSearchPrompt { en: "Find: ", ru: "Найти: ", be: "Знайсці: " },
    EditReplaceSearchPrompt { en: "Replace - find: ", ru: "Замена - найти: ", be: "Замена - знайсці: " },
    EditReplaceWithPrompt { en: "Replace with: ", ru: "Заменить на: ", be: "Замяніць на: " },
    EditReplaceConfirm { en: "Replace? Y=yes N=no A=all Esc=cancel", ru: "Заменить? Y=да N=нет A=все Esc=отмена", be: "Замяніць? Y=так N=не A=усе Esc=адмена" },
    EditNotFound { en: "Not found", ru: "Не найдено", be: "Не знойдзена" },
    EditSearchWrapped { en: "Search wrapped", ru: "Поиск с начала", be: "Пошук з пачатку" },
    EditQueryEmpty { en: "Empty search string", ru: "Пустая строка поиска", be: "Пусты радок пошуку" },
    EditReplacedPrefix { en: "Replaced: ", ru: "Заменено: ", be: "Замянілі: " },

    // Ошибки файловой системы, приходящие из ядра.
    ErrPathNotFound { en: "path not found", ru: "путь не найден", be: "шлях не знойдзены" },
    ErrNotADirectory { en: "not a directory", ru: "это не каталог", be: "гэта не каталог" },
    ErrReadOnly { en: "filesystem is read-only", ru: "файловая система только для чтения", be: "файлавая сістэма толькі для чытання" },
    ErrNoSpace { en: "no free space", ru: "нет свободного места", be: "няма вольнага месца" },
    ErrDestinationExists { en: "destination already exists", ru: "назначение уже существует", be: "прызначэнне ўжо існуе" },
    ErrDirectoryNotEmpty { en: "directory is not empty", ru: "каталог не пуст", be: "каталог не пусты" },
    ErrDirectoryCopy { en: "directory copying is not supported", ru: "копирование каталогов не поддерживается", be: "капіраванне каталогаў не падтрымліваецца" },
    ErrSamePath { en: "source and destination are the same", ru: "источник и назначение совпадают", be: "крыніца і прызначэнне супадаюць" },
    ErrCopyMemory { en: "not enough memory for copy", ru: "недостаточно памяти для копирования", be: "недастаткова памяці для капіравання" },
    ErrUnsupportedFs { en: "unsupported filesystem", ru: "неподдерживаемая файловая система", be: "непадтрымліваемая файлавая сістэма" },
    ErrExt4 { en: "ext4 operation failed", ru: "ошибка операции ext4", be: "памылка аперацыі ext4" },
    ErrExt4Write { en: "ext4 write disabled: unsafe features", ru: "запись ext4 отключена: небезопасные функции", be: "запіс ext4 адключаны: небяспечныя функцыі" },
    ErrInvalidPath { en: "invalid path", ru: "неверный путь", be: "няверны шлях" },
    ErrInvalidFileName { en: "invalid file name", ru: "неверное имя файла", be: "нявернае імя файла" },
    ErrPermissionDenied { en: "permission denied", ru: "доступ запрещён", be: "доступ забаронены" },
}
