// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Запуск сторонних статических ELF32-программ.
//!
//! Поддерживаются только `ET_EXEC`, `EM_386`, little-endian, без
//! интерпретатора (не PIE и не dynamic). Сегменты `PT_LOAD` копируются в
//! выделенные физические кадры, а виртуальные адреса программы временно
//! отображаются на них через таблицы страниц. После завершения программы
//! исходное тождественное отображение восстанавливается.
//!
//! Программа пока выполняется в ring 0 и общается с ядром через `int 0x80`.
//! Номера вызовов совпадают с Linux i386:
//!
//! * `eax = 1` (exit) / `eax = 252` (exit_group), `ebx = код возврата`;
//! * `eax = 4` (write), `ebx = fd`, `ecx = буфер`, `edx = длина`.
//!
//! Неизвестные вызовы возвращают `-1`.

use core::arch::asm;

use crate::arena;
use crate::fs::{self, FileLocation};
use crate::paging;
use crate::sysinfo;
use crate::usercopy;
use crate::vga;

/// Максимальный размер ELF-файла и стека программы.
///
/// Сами буферы больше не лежат в `.bss`: под них выделяется столько
/// памяти, сколько нужно, из [`arena`], поэтому на машине с малым
/// объёмом RAM загрузка маленькой программы не требует мегабайтов.
const ELF_BUFFER_SIZE: usize = 4 * 1024 * 1024;
const PROGRAM_STACK_SIZE: usize = 512 * 1024;

const PAGE_SIZE: u32 = 4096;

/// Запускать ELF-программы в ring 3.
///
/// На время перехода POSIX-ветки это отдельный переключатель: legacy-код
/// (shell, PDesk, Doom) продолжает работать в ring 0, а загруженные ELF —
/// в user mode. После появления процессов переключатель станет лишним.
const USER_MODE: bool = true;

/// Верх user-стека. Адрес выбран вне кучи (`0x4000_0000`), сегментов
/// типичного статического ELF и области MMIO.
const USER_STACK_TOP: u32 = 0xB000_0000;
const USER_STACK_BASE: u32 = USER_STACK_TOP - PROGRAM_STACK_SIZE as u32;

/// Программа не должна занимать первые мегабайты, где живут ядро,
/// загрузочные модули и статические буферы.
const PROGRAM_MIN_VADDR: u32 = 0x0100_0000; // 16 MiB
/// Выше начинается область framebuffer/MMIO, которую нельзя перекрывать.
const PROGRAM_MAX_VADDR: u32 = 0xE000_0000;

/// Куча для программ: glibc использует `brk` на старте, чтобы разместить
/// блок TLS. Физические страницы выделяются по мере роста `brk`, а не все
/// 8 МиБ сразу — на машинах с малым объёмом RAM это критично.
const HEAP_VADDR: u32 = 0x4000_0000;
const HEAP_SIZE: u32 = 32 * 1024 * 1024;

const FRAME_CEILING: u32 = 0x0FC0_0000; // 252 MiB (ниже identity-map 256 MiB)
/// Запас в верхней части RAM; кадры выделяются ниже него.
const FRAME_TOP_RESERVE: u32 = 0x0010_0000; // 1 MiB

const ELF_HEADER_SIZE: usize = 52;
const PROGRAM_HEADER_SIZE: usize = 32;

static mut RUNNING: bool = false;
/// Код возврата последнего завершившегося дочернего процесса.
static mut LAST_EXIT_CODE: i32 = 0;
/// Текущая глубина вложенных запусков через spawn.
static mut SPAWN_DEPTH: usize = 0;
/// Запустился ли дочерний ELF (а не упал на загрузке).
static mut SPAWN_ENTERED: bool = false;
/// Последний запуск `run_loaded` не смог загрузить ELF.
static mut LOAD_FAILED: bool = false;
/// Максимальная глубина вложенного запуска.
const SPAWN_MAX_DEPTH: usize = 8;
/// Программа запущена из графической оболочки: вывод в VGA не нужен.
static mut SILENT: bool = false;
/// Синхронный запуск выполняется внутри системного вызова пользовательского
/// pdesk: кадры родителя уже заняты, поэтому нельзя сбрасывать аллокатор.
static mut NESTED_FRAMES: bool = false;

/// Включает/выключает сохранение кадров для вложенного синхронного запуска.
pub fn set_nested_frames(value: bool) -> bool {
    unsafe {
        let previous = NESTED_FRAMES;
        NESTED_FRAMES = value;
        previous
    }
}
static mut OUT_ROW: usize = 0;
static mut OUT_COL: usize = 0;
/// Разбор escape-последовательностей в выводе программы.
static mut ESC_STATE: u8 = 0;
static mut ESC_PARAM: u32 = 0;
static mut ESC_PARAM2: u32 = 0;
static mut ESC_HAS_PARAM2: bool = false;
static mut FRAME_NEXT: u32 = 0;
static mut FRAME_FLOOR_CURRENT: u32 = 0;
/// Освобождённые физические кадры, которые можно выдать повторно.
const MAX_FREE_FRAMES: usize = 16384;
static mut FREE_FRAMES: [u32; MAX_FREE_FRAMES] = [0; MAX_FREE_FRAMES];
static mut FREE_FRAME_COUNT: usize = 0;
/// Какие кадры выданы каждому адресному пространству.
const MAX_SPACE_FRAMES: usize = 16384;
static mut SPACE_FRAMES: [[u32; MAX_SPACE_FRAMES]; paging::MAX_ADDRESS_SPACES] =
    [[0; MAX_SPACE_FRAMES]; paging::MAX_ADDRESS_SPACES];
static mut SPACE_FRAME_COUNT: [usize; paging::MAX_ADDRESS_SPACES] =
    [0; paging::MAX_ADDRESS_SPACES];

unsafe extern "C" {
    /// Переключает стек и передаёт управление точке входа программы.
    fn elf_enter(entry: u32, stack_top: u32);
    /// Переходит в ring 3 через `iret` и передаёт управление программе.
    fn elf_enter_user(entry: u32, stack_top: u32);
    /// Вход в ring 3 для планируемого процесса (без сохранения контекста).
    fn elf_enter_user_async(entry: u32, stack_top: u32);
    /// Восстанавливает стек ядра и возвращает управление в [`run`].
    fn elf_restore_kernel() -> !;
}

/// Выполняется ли сейчас загруженная программа.
pub fn active() -> bool {
    unsafe { RUNNING }
}

/// Обрабатывает исключение CPU во время работы программы.
pub fn handle_exception(vector: u32, error: u32, eip: u32) -> ! {
    let mut message = [b' '; 96];
    let mut len = 0usize;

    push(&mut message, &mut len, b"exec: program crashed: exception ");
    push_hex(&mut message, &mut len, vector, 2);
    push(&mut message, &mut len, b" at EIP 0x");
    push_hex(&mut message, &mut len, eip, 8);

    if vector == 14 {
        push(&mut message, &mut len, b" error 0x");
        push_hex(&mut message, &mut len, error, 4);
    }

    emit(&message[..len]);
    emit(b"\n");

    crate::process::exit_current(128 + vector as i32);

    if crate::process::current_style() == crate::process::Style::Scheduled {
        release_scheduled_space();
        crate::process::finish_current();
    }

    unsafe { elf_restore_kernel() }
}

/// Завершает программу по системному вызову `exit`.
pub fn exit_program(code: u32) -> ! {
    // Не оставляем звук играть после выхода игры.
    crate::drivers::audio::stream_stop();
    unsafe {
        LAST_EXIT_CODE = code as i32;
    }
    crate::process::exit_current(code as i32);

    if crate::process::current_style() == crate::process::Style::Scheduled {
        release_scheduled_space();
        crate::process::finish_current();
    }

    unsafe { elf_restore_kernel() }
}

/// Завершает программу по сигналу с действием по умолчанию.
pub fn terminate_program(signal: i32) -> ! {
    crate::drivers::audio::stream_stop();
    crate::process::exit_current_signal(signal);

    if crate::process::current_style() == crate::process::Style::Scheduled {
        release_scheduled_space();
        crate::process::finish_current();
    }

    unsafe { elf_restore_kernel() }
}

/// Выводит буфер программы в консоль (в pterm — в виртуальный экран).
pub fn write_output(pointer: u32, length: u32) -> i32 {
    if pointer == 0 || length == 0 {
        return 0;
    }

    // Ограничиваем один вызов, чтобы ошибка в программе не заставила
    // ядро читать гигантский диапазон памяти.
    let length = length.min(1024 * 1024) as usize;

    if !usercopy::access(pointer, length, false) {
        return -crate::errno::EFAULT;
    }

    let bytes = unsafe {
        core::slice::from_raw_parts(pointer as *const u8, length)
    };

    emit(bytes);
    length as i32
}

/// Выводит уже проверенные байты из буфера ядра (эхо терминала и т. п.).
pub fn write_kernel_output(bytes: &[u8]) {
    emit(bytes);
}

/// Реализация `writev(fd, iovec *iov, iovcnt)` (номер 146).
///
/// glibc использует его для сообщений об ошибках на старте. Каждый элемент
/// `iovec` — пара `{ base: u32, len: u32 }`. Возвращает число байт.
pub fn writev_output(vector: u32, count: u32) -> i32 {
    if count == 0 {
        return 0;
    }

    if vector == 0 {
        return -crate::errno::EFAULT;
    }

    let count = count.min(64);
    let mut total = 0i32;

    if !usercopy::access(vector, count as usize * 8, false) {
        return -crate::errno::EFAULT;
    }

    for index in 0..count {
        let entry = vector.wrapping_add(index * 8);
        let Some(base) = usercopy::read_u32(entry) else {
            return -crate::errno::EFAULT;
        };
        let Some(length) = usercopy::read_u32(entry.wrapping_add(4)) else {
            return -crate::errno::EFAULT;
        };

        if base != 0 && length != 0 {
            let written = write_output(base, length);

            if written < 0 {
                return written;
            }

            total = total.saturating_add(written);
        }
    }

    total
}

/// Реализация `uname(struct utsname *)` (номер 122).
///
/// Статические glibc-программы проверяют версию ядра на старте и без
/// разумного ответа печатают «kernel too old» и завершаются с кодом 127.
pub fn uname_output(pointer: u32) -> i32 {
    if pointer == 0 {
        return -crate::errno::EFAULT;
    }

    const FIELD: usize = 65;

    if !usercopy::access(pointer, FIELD * 6, true) {
        return -crate::errno::EFAULT;
    }

    let fields: [&[u8]; 6] = [
        b"Linux",
        b"perfix",
        b"6.1.0",
        b"Perfix 0.4.2",
        b"i686",
        b"(none)",
    ];

    unsafe {
        let output = pointer as *mut u8;

        for (index, value) in fields.iter().enumerate() {
            let start = output.add(index * FIELD);

            core::ptr::write_bytes(start, 0, FIELD);
            core::ptr::copy_nonoverlapping(
                value.as_ptr(),
                start,
                value.len().min(FIELD - 1),
            );
        }
    }

    0
}

/// Строит `argv` для запуска из оболочки: `argv[0]` — путь, далее
/// аргументы командной строки, разделённые пробелами.
fn split_program_argv<'a>(
    path: &'a [u8],
    args: &'a [u8],
    out: &mut [&'a [u8]; 64],
) -> usize {
    if out.is_empty() {
        return 0;
    }

    out[0] = path;
    let mut count = 1usize;
    let mut source = 0usize;

    while source < args.len() && count < out.len() {
        while source < args.len()
            && (args[source] == b' ' || args[source] == b'\t')
        {
            source += 1;
        }

        if source >= args.len() {
            break;
        }

        let start = source;

        while source < args.len()
            && args[source] != b' '
            && args[source] != b'\t'
        {
            source += 1;
        }

        out[count] = &args[start..source];
        count += 1;
    }

    count
}

/// Загружает и запускает ELF-файл. Возвращает строку, на которой нужно
/// показать следующее приглашение.
pub fn run(location: &FileLocation, start_row: usize) -> usize {
    run_with_args(location, start_row, b"")
}

/// Запускает ELF и передаёт строку аргументов как `argv[1]`.
pub fn run_with_args(location: &FileLocation, start_row: usize, args: &[u8]) -> usize {
    unsafe {
        OUT_ROW = start_row;
        OUT_COL = 0;
    }

    // Буфер ELF и стек программы живут только на время запуска. Метка
    // позволяет вернуть всю арену одним вызовом при любом исходе.
    // Дескрипторы нового процесса создаются в `load_program`; таблицы
    // других процессов при этом не затрагиваются.
    let mark = arena::mark();
    let mut argv_storage: [&[u8]; 64] = [&[]; 64];
    let argv_count = split_program_argv(location.path(), args, &mut argv_storage);
    let result = run_loaded(
        location,
        start_row,
        &argv_storage[..argv_count],
        false,
    );
    // Файлы закрываются при завершении процесса, пока его буферы ещё
    // живы. Здесь остаётся только освободить арену и остановить звук.
    crate::drivers::audio::stream_stop();
    arena::release(mark);
    result
}

/// Загружает и запускает ELF-программу по пути.
///
/// Используется графической оболочкой PDesk: программа работает в своём
/// окне, поэтому её консольный вывод подавляется. Возвращает 0 при
/// успешном запуске и -1, если путь или файл не удалось разобрать.
pub fn run_path(path: &[u8]) -> i32 {
    let mut resolved = [0u8; 512];

    let location = match crate::shell::parse_file_location(path, &mut resolved) {
        Ok(location) => location,
        Err(_) => return -1,
    };

    unsafe {
        SILENT = true;
    }

    let result = run(&location, 0);

    unsafe {
        SILENT = false;
    }

    let _ = result;

    if unsafe { LOAD_FAILED } {
        -2
    } else {
        0
    }
}

/// Запускает дочернюю ELF-программу синхронно (syscall 0x501).
///
/// Возвращает 0 при успехе (код возврата пишется в `exit_out`) или
/// отрицательный errno: -2 ENOENT, -8 ENOEXEC, -12 ENOMEM, -16 EBUSY.
pub fn spawn(path: &[u8], exit_out: *mut i32) -> i32 {
    if unsafe { SPAWN_DEPTH } >= SPAWN_MAX_DEPTH {
        return -16;
    }

    if path.is_empty() {
        return -2;
    }

    let mut resolved_path = [0u8; 512];
    let Some(path_length) = crate::shell::resolve_program(path, &mut resolved_path) else {
        return -2;
    };

    let mut resolved = [0u8; 512];
    let Ok(location) = crate::shell::parse_file_location(
        &resolved_path[..path_length],
        &mut resolved,
    ) else {
        return -2;
    };

    if fs::file_size(&location).is_err() {
        return -2;
    }

    let mark = arena::mark();
    let saved_row = unsafe { OUT_ROW };
    let saved_col = unsafe { OUT_COL };
    let saved_silent = unsafe { SILENT };

    unsafe {
        SPAWN_DEPTH += 1;
        SPAWN_ENTERED = false;
        LAST_EXIT_CODE = 0;
    }

    let _ = run_loaded(&location, 0, &[], true);

    let entered = unsafe { SPAWN_ENTERED };
    let code = unsafe { LAST_EXIT_CODE };

    // Синхронный `spawn` сам забирает зомби-ребёнка; отдельный `wait4`
    // появится вместе с `fork`.
    crate::process::reap_child(crate::process::current_pid(), crate::process::ANY_PID);

    unsafe {
        SPAWN_DEPTH -= 1;
        OUT_ROW = saved_row;
        OUT_COL = saved_col;
        SILENT = saved_silent;
        RUNNING = true;
    }

    arena::release(mark);

    if !entered {
        return -8;
    }

    if !exit_out.is_null()
        && !usercopy::write_u32(exit_out as u32, code as u32)
    {
        return -14; // EFAULT
    }

    0
}

/// Результат загрузки ELF: процесс уже создан, но ещё не запущен.
struct LoadedProgram {
    pid: u32,
    kernel_stack: u32,
    entry: u32,
    user_stack: u32,
}

/// Ошибка загрузки с errno для системного вызова.
struct LoadError {
    message: &'static [u8],
    errno: i32,
}

fn bad_program(message: &'static [u8]) -> LoadError {
    LoadError { message, errno: -8 } // ENOEXEC
}

fn out_of_memory() -> LoadError {
    LoadError {
        message: b"not enough memory to load program",
        errno: -12, // ENOMEM
    }
}

fn run_loaded(
    location: &FileLocation,
    start_row: usize,
    argv: &[&[u8]],
    nested: bool,
) -> usize {
    // Встроенная оболочка ядра и pterm передают FileLocation напрямую,
    // не проходя через POSIX execve. Раскрываем конечную ссылку в
    // отдельном кадре стека, чтобы `exec uname` находил
    // `/bin/uname -> toybox`, а argv[0] сохранял исходное имя программы.
    unsafe {
        LOAD_FAILED = false;
    }

    let source = match fs::resolve_path(location, true, 0, 0, &[0]) {
        Ok(resolved) => resolved,
        Err(error) => {
            unsafe {
                LOAD_FAILED = true;
            }
            return fail(start_row, error.message());
        }
    };
    let loaded = match load_program(
        &source,
        argv,
        &[],
        nested,
        crate::process::Style::Sync,
    ) {
        Ok(loaded) => loaded,
        Err(error) => {
            unsafe {
                LOAD_FAILED = true;
            }
            return fail(start_row, error.message);
        }
    };

    let parent_pid = crate::process::current_pid();
    let previous_esp0 = crate::gdt::set_kernel_stack(loaded.kernel_stack);
    crate::process::set_current(loaded.pid);
    crate::process::begin_user_execution();

    unsafe {
        RUNNING = true;
        SPAWN_ENTERED = true;

        if USER_MODE {
            elf_enter_user(loaded.entry, loaded.user_stack);
        } else {
            elf_enter(loaded.entry, loaded.user_stack);
        }

        RUNNING = false;
    }

    crate::process::set_current(parent_pid);
    crate::gdt::set_kernel_stack(previous_esp0);
    crate::gdt::release_kernel_stack(loaded.kernel_stack);

    // `execve` мог заменить адресное пространство процесса, поэтому
    // освобождаем то, которое записано в таблице процессов сейчас, а не
    // индекс, полученный при первом запуске.
    let actual_space = crate::process::take_space(loaded.pid);

    // Верхнеуровневый запуск не ждёт через `wait4` — забираем запись сами.
    // При вложенном `spawn` зомби забирает вызвавший родитель.
    if !nested {
        crate::process::reap(loaded.pid);
    }

    // Возврат к предыдущему адресному пространству (ядру или родителю).
    if actual_space >= 0 {
        release_address_space(actual_space as usize);
    }

    if !nested && unsafe { OUT_COL } > 0 {
        advance_line();
    }

    unsafe { OUT_ROW }
}

/// Образ ELF, загруженный в новое адресное пространство.
struct LoadedImage {
    space: usize,
    entry: u32,
    user_stack: u32,
}

/// Загружает ELF-образ в новое адресное пространство.
///
/// Новое пространство остаётся активным при успехе. На ошибке кадры и
/// пространство освобождаются, а активным снова становится прежний каталог.
fn load_image(
    location: &FileLocation,
    argv: &[&[u8]],
    envp: &[&[u8]],
    nested: bool,
) -> Result<LoadedImage, LoadError> {
    let size = fs::file_size(location)
        .map_err(|error| bad_program(error.message()))?;

    if size as usize > ELF_BUFFER_SIZE {
        return Err(bad_program(b"ELF file is too large (max 4 MiB)"));
    }

    let buffer = arena::allocate(size as usize, 16)
        .ok_or_else(out_of_memory)?;

    let file_size = fs::read_file(location, &mut buffer[..size as usize])
        .map_err(|error| bad_program(error.message()))?;

    let data = &buffer[..file_size];
    let header = parse_header(data).map_err(bad_program)?;
    validate_segments(data, &header).map_err(bad_program)?;

    let stack_base = if USER_MODE {
        USER_STACK_BASE
    } else {
        match arena::allocate(PROGRAM_STACK_SIZE, 16) {
            Some(stack) => stack.as_mut_ptr() as u32,
            None => return Err(out_of_memory()),
        }
    };

    // Вложенный запуск не должен сбрасывать аллокатор кадров к верху
    // RAM: иначе дочерний ELF получит те же кадры, что и родитель.
    if nested || unsafe { NESTED_FRAMES } {
        let floor = arena::next();

        unsafe {
            if floor > FRAME_FLOOR_CURRENT {
                FRAME_FLOOR_CURRENT = floor;
            }
        }
    } else if !prepare_frames() {
        return Err(out_of_memory());
    }

    let space = paging::create_address_space()
        .ok_or_else(out_of_memory)?;

    if let Err(message) = load_segments(data, &header) {
        release_address_space(space);
        return Err(bad_program(message));
    }

    if let Err(message) = map_heap() {
        release_address_space(space);
        return Err(bad_program(message));
    }

    if USER_MODE {
        if let Err(message) = map_user_stack() {
            release_address_space(space);
            return Err(bad_program(message));
        }
    }

    let user_stack = build_stack(
        location.path(),
        &header,
        data,
        stack_base,
        argv,
        envp,
    );

    Ok(LoadedImage {
        space,
        entry: header.entry,
        user_stack,
    })
}

/// Загружает ELF в отдельное адресное пространство и создаёт процесс.
///
/// Адресное пространство ребёнка остаётся активным при успехе: так
/// синхронный запуск сразу входит в программу. Асинхронный запуск сам
/// возвращает `CR3` родителя.
fn load_program(
    location: &FileLocation,
    argv: &[&[u8]],
    envp: &[&[u8]],
    nested: bool,
    style: crate::process::Style,
) -> Result<LoadedProgram, LoadError> {
    let image = load_image(location, argv, envp, nested)?;

    let kernel_stack = match crate::gdt::allocate_kernel_stack() {
        Some(top) => top,
        None => {
            release_address_space(image.space);
            return Err(out_of_memory());
        }
    };

    let parent_pid = crate::process::current_pid();
    let pid = match crate::process::create(parent_pid, style) {
        Some(pid) => pid,
        None => {
            crate::gdt::release_kernel_stack(kernel_stack);
            release_address_space(image.space);
            return Err(out_of_memory());
        }
    };

    // В установленной системе верхнеуровневые программы обычного
    // пользователя должны работать с его UID/GID, а не с UID 0 ядра.
    if parent_pid == crate::process::KERNEL_PID {
        if let Some((uid, gid)) = crate::auth::session_credentials() {
            crate::process::set_process_credentials(pid, uid, gid);
        }
    }

    crate::process::set_space(pid, image.space as i32);
    crate::process::reset_user_gs(pid);
    crate::process::set_stack(pid, kernel_stack);
    crate::process::set_entry(pid, image.entry, image.user_stack);
    crate::process::set_heap_state(pid, HEAP_VADDR, HEAP_VADDR + PAGE_SIZE);
    crate::process::set_identity(pid, location.path(), argv);
    // Загрузка нового образа эквивалентна успешному execve: родитель
    // больше не может менять группу процессов этого ребёнка, а
    // перехваченные сигналы сбрасываются в обработку по умолчанию.
    crate::process::mark_executed(pid);
    crate::signals::reset_on_exec(pid);

    // Верхнеуровневый запуск из оболочки начинает с чистой таблицей
    // дескрипторов; `spawn` из программы наследует файлы родителя.
    let parent = if nested {
        Some(crate::process::current_pid())
    } else {
        None
    };
    crate::sysfile::initialize_process(pid, parent);

    if style == crate::process::Style::Scheduled
        && !crate::process::prepare_scheduled(pid)
    {
        crate::process::reap(pid);
        crate::gdt::release_kernel_stack(kernel_stack);
        release_address_space(image.space);
        return Err(out_of_memory());
    }

    Ok(LoadedProgram {
        pid,
        kernel_stack,
        entry: image.entry,
        user_stack: image.user_stack,
    })
}

/// Вход в ring 3 для планируемого процесса, запущенного планировщиком.
pub fn enter_scheduled_current() -> ! {
    let (entry, user_stack) = crate::process::current_entry_and_stack();

    unsafe {
        RUNNING = true;

        if USER_MODE {
            elf_enter_user_async(entry, user_stack);
        } else {
            elf_enter(entry, user_stack);
            RUNNING = false;
        }
    }

    loop {
        unsafe {
            core::arch::asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}

/// Запускает ELF асинхронно: возвращает PID, не дожидаясь завершения.
pub fn spawn_async(path: &[u8]) -> i32 {
    if path.is_empty() {
        return -2;
    }

    let mut resolved_path = [0u8; 512];
    let Some(path_length) = crate::shell::resolve_program(path, &mut resolved_path) else {
        return -2;
    };

    let mut resolved = [0u8; 512];
    let Ok(location) = crate::shell::parse_file_location(
        &resolved_path[..path_length],
        &mut resolved,
    ) else {
        return -2;
    };
    let Ok(source) = fs::resolve_path(&location, true, 0, 0, &[0]) else {
        return -2;
    };

    if fs::file_size(&source).is_err() {
        return -2;
    }

    let parent_space = crate::process::space_of(crate::process::current_pid());
    let mark = arena::mark();
    let result = load_program(
        &source,
        &[],
        &[],
        true,
        crate::process::Style::Scheduled,
    );
    arena::release(mark);

    // Загрузка шла в адресном пространстве ребёнка.
    if parent_space >= 0 {
        paging::activate_space(parent_space as usize);
    } else {
        paging::activate_kernel_space();
    }

    match result {
        Ok(loaded) => loaded.pid as i32,
        Err(error) => error.errno,
    }
}

/// Запускает ELF-команду оболочки асинхронно, передавая ей аргументы.
///
/// Возвращает PID ребёнка или отрицательный errno. Используется
/// пользовательским pdesk для сеанса интерактивной программы в pterm.
pub fn spawn_async_command(command: &[u8]) -> i32 {
    let mut resolved_path = [0u8; 512];
    let Some((path_length, arguments)) =
        crate::shell::resolve_program_command(command, &mut resolved_path)
    else {
        return -2;
    };

    let mut resolved = [0u8; 512];
    let Ok(location) = crate::shell::parse_file_location(
        &resolved_path[..path_length],
        &mut resolved,
    ) else {
        return -2;
    };
    let Ok(source) = fs::resolve_path(&location, true, 0, 0, &[0]) else {
        return -2;
    };

    if fs::file_size(&source).is_err() {
        return -2;
    }

    let parent_space = crate::process::space_of(crate::process::current_pid());
    let mark = arena::mark();
    let mut argv_storage: [&[u8]; 64] = [&[]; 64];
    // argv[0] — имя из команды (например, `/bin/echo`), а не цель
    // символической ссылки: toybox выбирает апплет по argv[0].
    let argv_count = split_program_argv(location.path(), arguments, &mut argv_storage);
    let result = load_program(
        &source,
        &argv_storage[..argv_count],
        &[],
        true,
        crate::process::Style::Scheduled,
    );
    arena::release(mark);

    if parent_space >= 0 {
        paging::activate_space(parent_space as usize);
    } else {
        paging::activate_kernel_space();
    }

    match result {
        Ok(loaded) => loaded.pid as i32,
        Err(error) => error.errno,
    }
}

/// Реализация `fork` (номер 2).
///
/// Копирует адресное пространство и пользовательские регистры текущего
/// процесса. Ребёнок создаётся готовым к запуску и получает `EAX=0`;
/// родитель продолжает работу и получает PID ребёнка.
pub fn fork_user(frame: *mut u32) -> i32 {
    if frame.is_null() {
        return -22;
    }

    let parent_pid = crate::process::current_pid();
    let parent_space = crate::process::space_of(parent_pid);

    if parent_space < 0 {
        return -22; // EINVAL: у процесса нет пользовательского адресного пространства
    }

    let (parent_break, parent_heap_end) = crate::process::heap_state_of(parent_pid);

    // pusha-кадр: EDI, ESI, EBP, ESP, EBX, EDX, ECX, EAX;
    // сразу за ним — iret-кадр: EIP, CS, EFLAGS, user ESP, SS.
    let saved = unsafe {
        let p = frame;
        [
            *p.add(0),  // EDI
            *p.add(1),  // ESI
            *p.add(2),  // EBP
            *p.add(4),  // EBX
            *p.add(5),  // EDX
            *p.add(6),  // ECX
            *p.add(8),  // EIP
            *p.add(9),  // CS
            *p.add(10), // EFLAGS
            *p.add(11), // user ESP
            *p.add(12), // SS
        ]
    };

    let space = match paging::clone_address_space(
        parent_space as usize,
        allocate_frame,
        release_address_space,
    ) {
        Some(space) => space,
        None => return -12, // ENOMEM
    };

    let kernel_stack = match crate::gdt::allocate_kernel_stack() {
        Some(top) => top,
        None => {
            release_address_space(space);
            return -12;
        }
    };

    let child = match crate::process::create(
        parent_pid,
        crate::process::Style::Scheduled,
    ) {
        Some(pid) => pid,
        None => {
            crate::gdt::release_kernel_stack(kernel_stack);
            release_address_space(space);
            return -12;
        }
    };

    crate::process::set_space(child, space as i32);
    crate::process::set_stack(child, kernel_stack);
    crate::process::set_entry(child, saved[6], saved[9]);
    crate::process::set_heap_state(child, parent_break, parent_heap_end);
    crate::sysfile::inherit_process(parent_pid, child);

    if !crate::process::prepare_forked(child, saved) {
        crate::process::reap(child);
        crate::gdt::release_kernel_stack(kernel_stack);
        release_address_space(space);
        return -12;
    }

    // Ребёнок унаследовал селектор GS родителя: держим TLS-запись, пока
    // живы оба процесса.
    if let Some(index) = crate::process::index_of(child) {
        if let Some(process) = crate::process::process_at(index) {
            let gs = unsafe { (*process).user_gs };
            crate::gdt::retain_selector(gs);
        }
    }

    // Копирование шло в адресном пространстве ребёнка.
    paging::activate_space(parent_space as usize);
    child as i32
}

const EXEC_MAX_LIST: usize = 32;
const EXEC_LIST_BYTES: usize = 4096;
const EXEC_STRING_MAX: usize = 1024;

/// Читает массив строк `char *const list[]` из user mode в буфер ядра.
///
/// Возвращает число элементов; в `offsets`/`lengths` лежат границы строк.
fn read_user_string_list(
    list: u32,
    buffer: &mut [u8],
    offsets: &mut [u32; EXEC_MAX_LIST],
    lengths: &mut [u32; EXEC_MAX_LIST],
) -> Result<usize, i32> {
    if list == 0 {
        return Ok(0);
    }

    let mut count = 0usize;
    let mut used = 0usize;

    loop {
        let slot = list.wrapping_add((count as u32).wrapping_mul(4));
        let pointer = usercopy::read_u32(slot)
            .ok_or(-crate::errno::EFAULT)?;

        if pointer == 0 {
            break;
        }

        if count >= EXEC_MAX_LIST {
            return Err(-crate::errno::E2BIG);
        }

        let start = used;
        let mut length = 0usize;

        loop {
            if length >= EXEC_STRING_MAX || used >= buffer.len() {
                return Err(-crate::errno::E2BIG);
            }

            let address = pointer
                .checked_add(length as u32)
                .ok_or(-crate::errno::EFAULT)?;

            if !usercopy::access(address, 1, false) {
                return Err(-crate::errno::EFAULT);
            }

            let byte = unsafe { *(address as *const u8) };

            if byte == 0 {
                break;
            }

            buffer[used] = byte;
            used += 1;
            length += 1;
        }

        offsets[count] = start as u32;
        lengths[count] = length as u32;
        count += 1;
    }

    Ok(count)
}

/// Реализация `execve` (номер 11).
///
/// Заменяет образ текущего процесса, сохраняя PID, родителя и стек
/// ring 0. Старое адресное пространство освобождается только после
/// успешной загрузки нового.
pub fn execve_user(path: &[u8], argv_pointer: u32, envp_pointer: u32) -> i32 {
    if path.is_empty() {
        return -crate::errno::ENOENT;
    }

    let mut resolved_path = [0u8; 512];
    let Some(path_length) =
        crate::shell::resolve_program(path, &mut resolved_path)
    else {
        return -crate::errno::ENOENT;
    };

    let mut resolved = [0u8; 512];
    let Ok(location) = crate::shell::parse_file_location(
        &resolved_path[..path_length],
        &mut resolved,
    ) else {
        return -crate::errno::ENOENT;
    };

    if crate::procfs::is_proc_path(location.path()) {
        return match crate::procfs::metadata(location.path(), true) {
            Ok(metadata) if metadata.is_directory() => {
                if crate::process::set_current_cwd(location.path()) {
                    0
                } else {
                    -crate::errno::ENAMETOOLONG
                }
            }
            Ok(_) => -crate::errno::ENOTDIR,
            Err(error) => error,
        };
    }

    let credentials = crate::process::current_credentials();
    let location = match fs::resolve_path(
        &location,
        true,
        credentials.fsuid,
        credentials.fsgid,
        credentials.group_list(),
    ) {
        Ok(location) => location,
        Err(fs::TransferError::PermissionDenied) => {
            return -crate::errno::EACCES;
        }
        Err(fs::TransferError::NotFound) => return -crate::errno::ENOENT,
        Err(fs::TransferError::NotFile) => return -crate::errno::ENOTDIR,
        Err(fs::TransferError::Loop) => return -crate::errno::ELOOP,
        Err(fs::TransferError::NameTooLong) => {
            return -crate::errno::ENAMETOOLONG;
        }
        Err(_) => return -crate::errno::EIO,
    };

    if fs::file_size(&location).is_err() {
        return -crate::errno::ENOENT;
    }

    if let Err(error) = fs::check_traverse(
        &location,
        credentials.fsuid,
        credentials.fsgid,
        credentials.group_list(),
    ) {
        return match error {
            fs::TransferError::PermissionDenied => -crate::errno::EACCES,
            fs::TransferError::NotFound => -crate::errno::ENOENT,
            fs::TransferError::NotFile => -crate::errno::ENOTDIR,
            _ => -crate::errno::EIO,
        };
    }

    let metadata = match fs::metadata(&location) {
        Ok(metadata) => metadata,
        Err(_) => return -crate::errno::ENOENT,
    };

    if !fs::mode_allows(
        &metadata,
        credentials.fsuid,
        credentials.fsgid,
        credentials.group_list(),
        fs::MAY_EXEC,
    ) {
        return -crate::errno::EACCES;
    }

    // Разрешение пути и загрузчик аргументов разнесены по разным
    // функциям: поиск программы (включая разбор APP.MANIFEST) сам по
    // себе использует заметный стек, и в общей рамке с буферами
    // argv/envp он мог переполнить 32-КиБ стек ядра процесса.
    execve_resolved(&location, metadata, argv_pointer, envp_pointer)
}

/// Вторая половина `execve`: чтение аргументов и загрузка нового образа.
///
/// Вынесена в отдельную `#[inline(never)]` функцию, чтобы большие
/// буферы `argv`/`envp` не складывались со стеком поиска программы.
#[inline(never)]
fn execve_resolved(
    location: &FileLocation,
    metadata: fs::Metadata,
    argv_pointer: u32,
    envp_pointer: u32,
) -> i32 {
    let pid = crate::process::current_pid();
    let old_space = crate::process::space_of(pid);

    if old_space < 0 {
        return -crate::errno::EINVAL;
    }

    // Аргументы читаются из старого пространства до переключения `CR3`.
    let mut argv_buffer = [0u8; EXEC_LIST_BYTES];
    let mut argv_offsets = [0u32; EXEC_MAX_LIST];
    let mut argv_lengths = [0u32; EXEC_MAX_LIST];
    let argv_count = match read_user_string_list(
        argv_pointer,
        &mut argv_buffer,
        &mut argv_offsets,
        &mut argv_lengths,
    ) {
        Ok(count) => count,
        Err(error) => return error,
    };

    let mut envp_buffer = [0u8; EXEC_LIST_BYTES];
    let mut envp_offsets = [0u32; EXEC_MAX_LIST];
    let mut envp_lengths = [0u32; EXEC_MAX_LIST];
    let envp_count = match read_user_string_list(
        envp_pointer,
        &mut envp_buffer,
        &mut envp_offsets,
        &mut envp_lengths,
    ) {
        Ok(count) => count,
        Err(error) => return error,
    };

    let mut argv_slices: [&[u8]; EXEC_MAX_LIST] = [&[]; EXEC_MAX_LIST];
    for index in 0..argv_count {
        let start = argv_offsets[index] as usize;
        let end = start + argv_lengths[index] as usize;
        argv_slices[index] = &argv_buffer[start..end];
    }

    let mut envp_slices: [&[u8]; EXEC_MAX_LIST] = [&[]; EXEC_MAX_LIST];
    for index in 0..envp_count {
        let start = envp_offsets[index] as usize;
        let end = start + envp_lengths[index] as usize;
        envp_slices[index] = &envp_buffer[start..end];
    }

    let mark = arena::mark();
    let image = match load_image(
        location,
        &argv_slices[..argv_count],
        &envp_slices[..envp_count],
        true,
    ) {
        Ok(image) => image,
        Err(error) => {
            arena::release(mark);

            // На ошибке загрузчик уже вернул прежнее пространство, но
            // подстрахуемся явно.
            if old_space >= 0 {
                paging::activate_space(old_space as usize);
            }

            return error.errno;
        }
    };
    arena::release(mark);

    crate::process::set_space(pid, image.space as i32);
    crate::process::set_entry(pid, image.entry, image.user_stack);
    crate::process::set_heap_state(pid, HEAP_VADDR, HEAP_VADDR + PAGE_SIZE);

    // Set-ID биты применяются только после успешной загрузки образа;
    // при ошибке execve идентификаторы процесса не меняются.
    crate::process::apply_exec_credentials(
        metadata.mode,
        metadata.uid,
        metadata.gid,
    );
    crate::process::mark_current_executed();
    crate::process::set_identity(pid, location.path(), &argv_slices[..argv_count]);
    crate::process::reset_current_user_gs();
    crate::signals::reset_current_on_exec();

    // Успешный execve закрывает дескрипторы, помеченные FD_CLOEXEC.
    crate::sysfile::close_on_exec(pid);

    // Новое пространство занимает место старого: при выходе оно должно
    // вернуть тот же каталог, что вернуло бы старое.
    paging::inherit_previous(image.space, old_space as usize);

    // Старое пространство больше не нужно; активным остаётся новое.
    release_address_space(old_space as usize);

    unsafe {
        RUNNING = true;

        if USER_MODE {
            // Сохранённый контекст синхронного процесса уже лежит на его
            // стеке ring 0 с момента первого входа в user mode. Повторно
            // сохранять его здесь нельзя: выход вернулся бы в этот вызов,
            // а не в `run_loaded`. Планируемому процессу сохранение тоже
            // не нужно — он выходит через планировщик.
            elf_enter_user_async(image.entry, image.user_stack);
        } else {
            elf_enter(image.entry, image.user_stack);
        }
    }

    loop {
        unsafe {
            core::arch::asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}

/// Реализация `chdir(path)` (номер 12).
pub fn chdir_user(path: &[u8]) -> i32 {
    let mut resolved = [0u8; 512];
    let location = match crate::shell::parse_file_location(path, &mut resolved) {
        Ok(location) => location,
        Err(message) => {
            return -if message == b"Path is too long" {
                crate::errno::ENAMETOOLONG
            } else {
                crate::errno::ENOENT
            };
        }
    };

    let credentials = crate::process::current_credentials();
    let location = match fs::resolve_path(
        &location,
        true,
        credentials.fsuid,
        credentials.fsgid,
        credentials.group_list(),
    ) {
        Ok(location) => location,
        Err(fs::TransferError::PermissionDenied) => {
            return -crate::errno::EACCES;
        }
        Err(fs::TransferError::NotFound) => return -crate::errno::ENOENT,
        Err(fs::TransferError::NotFile) => return -crate::errno::ENOTDIR,
        Err(fs::TransferError::Loop) => return -crate::errno::ELOOP,
        Err(fs::TransferError::NameTooLong) => {
            return -crate::errno::ENAMETOOLONG;
        }
        Err(_) => return -crate::errno::EIO,
    };

    match fs::check_directory_access(
        &location,
        credentials.fsuid,
        credentials.fsgid,
        credentials.group_list(),
        fs::MAY_EXEC,
    ) {
        Ok(()) => {
            if crate::process::set_current_cwd(location.path()) {
                0
            } else {
                -crate::errno::ENAMETOOLONG
            }
        }
        Err(fs::TransferError::NotFound) => -crate::errno::ENOENT,
        Err(fs::TransferError::NotFile) => -crate::errno::ENOTDIR,
        Err(fs::TransferError::PermissionDenied) => -crate::errno::EACCES,
        Err(_) => -crate::errno::EIO,
    }
}

/// Реализация `getcwd(buf, size)` (номер 183).
///
/// Возвращает длину пути вместе с завершающим NUL (как Linux-вызов
/// `getcwd` в musl) или отрицательный `errno`.
pub fn getcwd_user(buffer: u32, size: u32) -> i32 {
    if size == 0 {
        return -crate::errno::EINVAL;
    }

    if buffer == 0 {
        return -crate::errno::EFAULT;
    }

    let cwd = crate::process::current_cwd();
    let needed = cwd.len() + 1;

    if needed > size as usize {
        return -crate::errno::ERANGE;
    }

    let mut output = [0u8; crate::process::CWD_MAX];
    output[..cwd.len()].copy_from_slice(cwd);
    output[cwd.len()] = 0;

    if !usercopy::copy_to_user(buffer, &output[..needed]) {
        return -crate::errno::EFAULT;
    }

    needed as i32
}

struct Header {
    entry: u32,
    phoff: usize,
    phentsize: usize,
    phnum: usize,
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3],
    ]))
}

fn parse_header(data: &[u8]) -> Result<Header, &'static [u8]> {
    if data.len() < ELF_HEADER_SIZE {
        return Err(b"not an ELF file");
    }

    if &data[..4] != b"\x7fELF" {
        return Err(b"not an ELF file");
    }

    if data[4] != 1 {
        return Err(b"only 32-bit ELF is supported");
    }

    if data[5] != 1 {
        return Err(b"only little-endian ELF is supported");
    }

    let e_type = read_u16(data, 16).ok_or(b"invalid ELF header" as &'static [u8])?;
    let e_machine = read_u16(data, 18).ok_or(b"invalid ELF header" as &'static [u8])?;
    let e_version = read_u32(data, 20).ok_or(b"invalid ELF header" as &'static [u8])?;

    if e_type != 2 {
        // ET_DYN (3) — это PIE, ET_REL (1) и прочие не являются
        // готовыми исполняемыми файлами.
        return Err(b"dynamic or PIE ELF is not supported");
    }

    if e_machine != 3 {
        return Err(b"not an i386 ELF");
    }

    if e_version != 1 {
        return Err(b"invalid ELF header");
    }

    let entry = read_u32(data, 24).ok_or(b"invalid ELF header" as &'static [u8])?;
    let phoff = read_u32(data, 28).ok_or(b"invalid ELF header" as &'static [u8])? as usize;
    let phentsize = read_u16(data, 42).ok_or(b"invalid ELF header" as &'static [u8])? as usize;
    let phnum = read_u16(data, 44).ok_or(b"invalid ELF header" as &'static [u8])? as usize;

    if phnum == 0 {
        return Err(b"ELF has no loadable segments");
    }

    if phentsize < PROGRAM_HEADER_SIZE || phnum > 256 {
        return Err(b"invalid ELF header");
    }

    let table_size = phentsize
        .checked_mul(phnum)
        .ok_or(b"invalid ELF header" as &'static [u8])?;
    let table_end = phoff
        .checked_add(table_size)
        .ok_or(b"invalid ELF header" as &'static [u8])?;

    if table_end > data.len() {
        return Err(b"invalid ELF header");
    }

    Ok(Header {
        entry,
        phoff,
        phentsize,
        phnum,
    })
}

fn segment_offset(header: &Header, index: usize) -> usize {
    header.phoff + index * header.phentsize
}

/// Проверяет все `PT_LOAD` до изменения отображения памяти.
fn validate_segments(
    data: &[u8],
    header: &Header,
) -> Result<(), &'static [u8]> {
    let mut load_seen = false;
    let mut entry_inside = false;

    for index in 0..header.phnum {
        let offset = segment_offset(header, index);
        let p_type = read_u32(data, offset).ok_or(b"invalid ELF header" as &'static [u8])?;

        if p_type == 3 {
            return Err(b"dynamic or PIE ELF is not supported");
        }

        if p_type != 1 {
            continue;
        }

        load_seen = true;

        let p_offset = read_u32(data, offset + 4)
            .ok_or(b"invalid ELF header" as &'static [u8])? as usize;
        let p_vaddr = read_u32(data, offset + 8)
            .ok_or(b"invalid ELF header" as &'static [u8])?;
        let p_filesz = read_u32(data, offset + 16)
            .ok_or(b"invalid ELF header" as &'static [u8])? as usize;
        let p_memsz = read_u32(data, offset + 20)
            .ok_or(b"invalid ELF header" as &'static [u8])? as usize;
        let flags = read_u32(data, offset + 24)
            .ok_or(b"invalid ELF header" as &'static [u8])?;

        if p_filesz > p_memsz {
            return Err(b"invalid ELF segment");
        }

        let file_end = p_offset
            .checked_add(p_filesz)
            .ok_or(b"invalid ELF segment" as &'static [u8])?;

        if file_end > data.len() {
            return Err(b"ELF segment is out of range");
        }

        let memory_end = p_vaddr as u64 + p_memsz as u64;

        if p_memsz != 0
            && (p_vaddr < PROGRAM_MIN_VADDR
                || memory_end > PROGRAM_MAX_VADDR as u64)
        {
            return Err(b"ELF segment overlaps kernel or MMIO area");
        }

        if p_memsz != 0 {
            let heap_start = HEAP_VADDR as u64;
            let heap_end = (HEAP_VADDR + HEAP_SIZE) as u64;

            if (p_vaddr as u64) < heap_end && heap_start < memory_end {
                return Err(b"ELF segment overlaps program heap area");
            }

            if USER_MODE
                && (p_vaddr as u64) < USER_STACK_TOP as u64
                && (USER_STACK_BASE as u64) < memory_end
            {
                return Err(b"ELF segment overlaps user stack");
            }
        }

        if flags & 0x1 == 0 {
            // Исполняемый сегмент обязателен, но ELF-загрузчик может
            // встретить и неисполняемые; ничего не делаем, просто
            // отмечаем точку входа отдельно.
        }

        if p_memsz != 0
            && header.entry >= p_vaddr
            && (header.entry as u64) < memory_end
        {
            entry_inside = true;
        }

        // Проверяем пересечение с уже проверенными сегментами.
        for other in 0..index {
            let other_offset = segment_offset(header, other);
            let other_type = read_u32(data, other_offset)
                .ok_or(b"invalid ELF header" as &'static [u8])?;

            if other_type != 1 {
                continue;
            }

            let other_vaddr = read_u32(data, other_offset + 8)
                .ok_or(b"invalid ELF header" as &'static [u8])?;
            let other_memsz = read_u32(data, other_offset + 20)
                .ok_or(b"invalid ELF header" as &'static [u8])? as u64;

            if other_memsz == 0 || p_memsz == 0 {
                continue;
            }

            let other_end = other_vaddr as u64 + other_memsz;

            if (p_vaddr as u64) < other_end
                && (other_vaddr as u64) < memory_end
            {
                return Err(b"ELF segments overlap each other");
            }
        }
    }

    if !load_seen {
        return Err(b"ELF has no loadable segments");
    }

    if !entry_inside {
        return Err(b"ELF entry point is out of range");
    }

    Ok(())
}

fn prepare_frames() -> bool {
    let ram = sysinfo::ram_kb().saturating_mul(1024);
    let ceiling = if ram == 0 {
        FRAME_CEILING as u64
    } else {
        ram.min(FRAME_CEILING as u64)
    };
    let top = (ceiling as u32)
        .saturating_sub(FRAME_TOP_RESERVE)
        & !(PAGE_SIZE - 1);

    unsafe {
        FRAME_NEXT = top;
        FREE_FRAME_COUNT = 0;

        let counts =
            core::ptr::addr_of_mut!(SPACE_FRAME_COUNT) as *mut usize;

        for index in 0..paging::MAX_ADDRESS_SPACES {
            counts.add(index).write_volatile(0);
        }
    }

    // Кадры не должны залезть в арену, где уже лежат буфер ELF и стек
    // программы (она растёт вверх, кадры — вниз).
    let floor = arena::next();

    unsafe {
        FRAME_FLOOR_CURRENT = floor;
    }

    top > floor + PAGE_SIZE
}

fn allocate_frame() -> Option<u32> {
    unsafe {
        let frame;

        if FREE_FRAME_COUNT > 0 {
            FREE_FRAME_COUNT -= 1;
            frame = FREE_FRAMES[FREE_FRAME_COUNT];
        } else {
            let next = FRAME_NEXT;

            if next < FRAME_FLOOR_CURRENT + PAGE_SIZE {
                return None;
            }

            frame = next - PAGE_SIZE;
            FRAME_NEXT = frame;
        }

        record_space_frame(frame);
        Some(frame)
    }
}

/// Запоминает кадр за активным адресным пространством.
fn record_space_frame(frame: u32) {
    unsafe {
        let Some(space) = paging::active_space() else {
            return;
        };

        let count = SPACE_FRAME_COUNT[space];

        if count < MAX_SPACE_FRAMES {
            SPACE_FRAMES[space][count] = frame;
            SPACE_FRAME_COUNT[space] = count + 1;
        }
    }
}

/// Возвращает кадры адресного пространства в общий пул и уничтожает его.
fn release_address_space(space: usize) {
    unsafe {
        if space >= paging::MAX_ADDRESS_SPACES {
            return;
        }

        let count = SPACE_FRAME_COUNT[space];

        for index in 0..count {
            if FREE_FRAME_COUNT < MAX_FREE_FRAMES {
                FREE_FRAMES[FREE_FRAME_COUNT] = SPACE_FRAMES[space][index];
                FREE_FRAME_COUNT += 1;
            }
        }

        SPACE_FRAME_COUNT[space] = 0;
    }

    paging::destroy_address_space(space);
}

/// Освобождает адресное пространство завершившегося планируемого процесса.
fn release_scheduled_space() {
    let pid = crate::process::current_pid();
    let space = crate::process::take_space(pid);

    if space >= 0 {
        release_address_space(space as usize);
    }
}

fn load_segments(
    data: &[u8],
    header: &Header,
) -> Result<(), &'static [u8]> {
    for index in 0..header.phnum {
        let offset = segment_offset(header, index);
        let p_type = read_u32(data, offset).ok_or(b"invalid ELF header" as &'static [u8])?;

        if p_type != 1 {
            continue;
        }

        let p_offset = read_u32(data, offset + 4)
            .ok_or(b"invalid ELF header" as &'static [u8])? as usize;
        let p_vaddr = read_u32(data, offset + 8)
            .ok_or(b"invalid ELF header" as &'static [u8])?;
        let p_filesz = read_u32(data, offset + 16)
            .ok_or(b"invalid ELF header" as &'static [u8])? as usize;
        let p_memsz = read_u32(data, offset + 20)
            .ok_or(b"invalid ELF header" as &'static [u8])? as usize;

        if p_memsz == 0 {
            continue;
        }

        let page_start = p_vaddr & !(PAGE_SIZE - 1);
        let memory_end = p_vaddr as u64 + p_memsz as u64;
        let page_end = ((memory_end + (PAGE_SIZE as u64 - 1))
            & !(PAGE_SIZE as u64 - 1)) as u32;

        let mut page = page_start;

        while page < page_end {
            let frame = match allocate_frame() {
                Some(frame) => frame,
                None => return Err(b"not enough memory to load program"),
            };

            if !paging::map_program_page(page, frame) {
                return Err(b"program uses too many 4 MiB regions");
            }

            // Новые страницы должны быть нулевыми: так автоматически
            // получается BSS без отдельного прохода.
            unsafe {
                let destination = page as *mut u8;

                for byte in 0..PAGE_SIZE as usize {
                    destination.add(byte).write_volatile(0);
                }
            }

            match page.checked_add(PAGE_SIZE) {
                Some(next) => page = next,
                None => break,
            }
        }

        if p_filesz != 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    data.as_ptr().add(p_offset),
                    p_vaddr as *mut u8,
                    p_filesz,
                );
            }

            // Проверяем, что файловая система действительно отдала все
            // байты: иначе программа получит повреждённый код.
            let loaded = unsafe {
                core::slice::from_raw_parts(
                    p_vaddr as *const u8,
                    p_filesz,
                )
            };

            if loaded != &data[p_offset..p_offset + p_filesz] {
                return Err(b"failed to load program into memory");
            }
        }
    }

    Ok(())
}

/// Отображает user-стек программы.
///
/// В отличие от legacy-режима, стек нельзя брать из арены ядра: страницы
/// арены доступны только supervisor. Поэтому под стек выделяются обычные
/// физические кадры и отображаются по фиксированному user-адресу.
fn map_user_stack() -> Result<(), &'static [u8]> {
    let mut page = USER_STACK_BASE;

    while page < USER_STACK_TOP {
        let frame = allocate_frame()
            .ok_or(b"not enough memory to load program" as &'static [u8])?;

        if !paging::map_program_page(page, frame) {
            return Err(b"program uses too many 4 MiB regions");
        }

        unsafe {
            let destination = page as *mut u8;

            for byte in 0..PAGE_SIZE as usize {
                destination.add(byte).write_volatile(0);
            }
        }

        page += PAGE_SIZE;
    }

    Ok(())
}

/// Готовит кучу программы к работе.
///
/// Сразу отображается только первая страница: остальные добавляются по
/// мере роста `brk`. Так glibc-программа на машине с 16 МиБ RAM не
/// требует 8 МиБ физической памяти ещё до запуска.
fn map_heap() -> Result<(), &'static [u8]> {
    map_heap_page(HEAP_VADDR)
}

/// Отображает одну страницу кучи на новый кадр и обнуляет её.
fn map_heap_page(page: u32) -> Result<(), &'static [u8]> {
    let frame = allocate_frame()
        .ok_or(b"not enough memory to load program" as &'static [u8])?;

    if !paging::map_program_page(page, frame) {
        return Err(b"program uses too many 4 MiB regions");
    }

    unsafe {
        let destination = page as *mut u8;

        for byte in 0..PAGE_SIZE as usize {
            destination.add(byte).write_volatile(0);
        }
    }

    Ok(())
}

/// Записывает монотонное время с момента загрузки в два указателя.
///
/// `seconds` и `micros` — отдельные адреса (см. `__plibc_gettimeofday`).
/// Doom и другие порты используют это время для таймера; RTC здесь не
/// подходит, потому что время должно идти монотонно.
pub fn write_timeval(seconds: u32, micros: u32) -> i32 {
    let frequency = crate::timer::frequency();
    let ticks = crate::timer::ticks();
    let whole = ticks / frequency;
    let remainder = ticks % frequency;
    let fraction = remainder.saturating_mul(1_000_000) / frequency;

    if seconds != 0 && !usercopy::write_u32(seconds, whole as u32) {
        return -crate::errno::EFAULT;
    }

    if micros != 0 && !usercopy::write_u32(micros, fraction as u32) {
        return -crate::errno::EFAULT;
    }

    0
}


/// Начало области, из которой `mmap` выдаёт анонимные отображения.
///
/// 0x4000_0000 занят кучей, 0xAFFC_0000..0xB000_0000 — стеком, а ELF
/// обычно грузится около 0x0804_8000. Диапазон ниже `MMAP_END` оставляет
/// место под будущие разделяемые библиотеки.
/// Размер страницы для диспетчера `mmap` (байтовый offset старого вызова).
pub const PAGE_SIZE_PUBLIC: u32 = PAGE_SIZE;

const USER_MMAP_START: u32 = 0x5000_0000;
const USER_MMAP_END: u32 = 0xA000_0000;

const MAP_SHARED: u32 = 0x01;
const MAP_PRIVATE: u32 = 0x02;
const MAP_FIXED: u32 = 0x10;
const MAP_ANONYMOUS: u32 = 0x20;
const MAP_GROWSDOWN: u32 = 0x0100;
const MAP_DENYWRITE: u32 = 0x0800;
const MAP_EXECUTABLE: u32 = 0x1000;
const MAP_LOCKED: u32 = 0x2000;
const MAP_NORESERVE: u32 = 0x4000;
const MAP_POPULATE: u32 = 0x8000;
const MAP_STACK: u32 = 0x20000;

const MREMAP_MAYMOVE: u32 = 1;
const MREMAP_FIXED: u32 = 2;

fn page_align_down(address: u32) -> u32 {
    address & !(PAGE_SIZE - 1)
}

fn page_align_up(address: u32) -> Option<u32> {
    (address as u64)
        .checked_add(PAGE_SIZE as u64 - 1)
        .map(|value| (value & !(PAGE_SIZE as u64 - 1)) as u32)
}

/// Возвращает кадр в общий пул и убирает его из списка адресного
/// пространства, чтобы `release_address_space` не вернул его повторно.
fn release_frame(frame: u32) {
    unsafe {
        if let Some(space) = paging::active_space() {
            let count = SPACE_FRAME_COUNT[space];

            for index in 0..count {
                if SPACE_FRAMES[space][index] == frame {
                    let last = count - 1;
                    SPACE_FRAMES[space][index] = SPACE_FRAMES[space][last];
                    SPACE_FRAME_COUNT[space] = last;
                    break;
                }
            }
        }

        if FREE_FRAME_COUNT < MAX_FREE_FRAMES {
            FREE_FRAMES[FREE_FRAME_COUNT] = frame;
            FREE_FRAME_COUNT += 1;
        }
    }
}

fn zero_user_page(address: u32) {
    unsafe {
        let destination = address as *mut u8;

        for byte in 0..PAGE_SIZE as usize {
            destination.add(byte).write_volatile(0);
        }
    }
}

fn map_anonymous_range(start: u32, pages: u32) -> bool {
    let mut page = start;

    for _ in 0..pages {
        let Some(frame) = allocate_frame() else {
            unmap_user_range(start, page);
            return false;
        };

        if !paging::map_program_page(page, frame) {
            release_frame(frame);
            unmap_user_range(start, page);
            return false;
        }

        zero_user_page(page);

        match page.checked_add(PAGE_SIZE) {
            Some(next) => page = next,
            None => {
                unmap_user_range(start, page);
                return false;
            }
        }
    }

    true
}

fn unmap_user_range(start: u32, end: u32) {
    let mut page = start;

    while page < end {
        if let Some(frame) = paging::unmap_program_page(page) {
            release_frame(frame);
        }

        match page.checked_add(PAGE_SIZE) {
            Some(next) => page = next,
            None => break,
        }
    }
}

fn range_is_free(start: u32, pages: u32) -> bool {
    let end = match (start as u64).checked_add(pages as u64 * PAGE_SIZE as u64) {
        Some(end) if end <= u32::MAX as u64 => end as u32,
        _ => return false,
    };

    if start < page_align_down(PAGE_SIZE) {
        return false;
    }

    let mut page = start;

    while page < end {
        if paging::user_page_mapped(page) {
            return false;
        }

        page += PAGE_SIZE;
    }

    true
}

/// `mmap2`/`mmap` (номера Linux i386 192/90).
///
/// Поддерживаются анонимные private/shared отображения — их используют
/// TLS, `malloc` и большинство статических программ. Файловые отображения
/// пока не реализованы: для них возвращается `ENODEV`.
pub fn mmap_user(
    address: u32,
    length: u32,
    _prot: u32,
    flags: u32,
    fd: u32,
    offset_pages: u32,
) -> i32 {
    if length == 0 {
        return -crate::errno::EINVAL;
    }

    let aligned_length = match page_align_up(length) {
        Some(value) => value,
        None => return -crate::errno::ENOMEM,
    };

    let pages = aligned_length / PAGE_SIZE;

    if pages == 0 {
        return -crate::errno::EINVAL;
    }

    let allowed = MAP_SHARED
        | MAP_PRIVATE
        | MAP_FIXED
        | MAP_ANONYMOUS
        | MAP_GROWSDOWN
        | MAP_DENYWRITE
        | MAP_EXECUTABLE
        | MAP_LOCKED
        | MAP_NORESERVE
        | MAP_POPULATE
        | MAP_STACK;

    if flags & !allowed != 0 {
        return -crate::errno::EINVAL;
    }

    if flags & MAP_ANONYMOUS == 0 || fd as i32 != -1 || offset_pages != 0 {
        return -crate::errno::ENODEV;
    }

    let fixed = flags & MAP_FIXED != 0;
    let start = if fixed {
        let start = page_align_down(address);

        if start < USER_MMAP_START
            || (start as u64) + (pages as u64 * PAGE_SIZE as u64)
                > USER_MMAP_END as u64
        {
            return -crate::errno::ENOMEM;
        }

        if !range_is_free(start, pages) {
            return -crate::errno::ENOMEM;
        }

        start
    } else {
        match paging::find_free_user_range(pages, USER_MMAP_START, USER_MMAP_END) {
            Some(start) => start,
            None => return -crate::errno::ENOMEM,
        }
    };

    if !map_anonymous_range(start, pages) {
        return -crate::errno::ENOMEM;
    }

    start as i32
}

/// `munmap(addr, len)` (номер Linux i386 91).
pub fn munmap_user(address: u32, length: u32) -> i32 {
    if address & (PAGE_SIZE - 1) != 0 {
        return -crate::errno::EINVAL;
    }

    if length == 0 {
        return 0;
    }

    let end = match (address as u64)
        .checked_add(length as u64)
        .and_then(|end| page_align_up(end as u32))
    {
        Some(end) => end,
        None => return -crate::errno::EINVAL,
    };

    unmap_user_range(address, end);
    0
}

/// `mprotect(addr, len, prot)` (номер Linux i386 125).
///
/// Страницы программ и так доступны на чтение/запись; вызов проверяет,
/// что диапазон отображён, и не меняет права до появления NX-битов.
pub fn mprotect_user(address: u32, length: u32, _prot: u32) -> i32 {
    if address & (PAGE_SIZE - 1) != 0 {
        return -crate::errno::EINVAL;
    }

    if length == 0 {
        return 0;
    }

    let end = match (address as u64)
        .checked_add(length as u64)
        .and_then(|end| page_align_up(end as u32))
    {
        Some(end) => end,
        None => return -crate::errno::EINVAL,
    };

    let mut page = address;

    while page < end {
        if !paging::user_page_mapped(page) {
            return -crate::errno::ENOMEM;
        }

        page += PAGE_SIZE;
    }

    0
}

/// `mremap(old, old_len, new_len, flags, new_addr)` (номер 163).
pub fn mremap_user(
    old_address: u32,
    old_length: u32,
    new_length: u32,
    flags: u32,
    new_address: u32,
) -> i32 {
    if old_address & (PAGE_SIZE - 1) != 0 {
        return -crate::errno::EINVAL;
    }

    if flags & !(MREMAP_MAYMOVE | MREMAP_FIXED) != 0 {
        return -crate::errno::EINVAL;
    }

    if flags & MREMAP_FIXED != 0 && flags & MREMAP_MAYMOVE == 0 {
        return -crate::errno::EINVAL;
    }

    if old_length == 0 || new_length == 0 {
        return -crate::errno::EINVAL;
    }

    let old_end = match page_align_up(old_length) {
        Some(length) => match old_address.checked_add(length) {
            Some(end) => end,
            None => return -crate::errno::EINVAL,
        },
        None => return -crate::errno::EINVAL,
    };

    let new_span = match page_align_up(new_length) {
        Some(length) => length,
        None => return -crate::errno::ENOMEM,
    };

    // Уменьшение: отрезаем хвост и оставляем отображение на месте.
    if new_span <= old_end - old_address {
        unmap_user_range(old_address + new_span, old_end);
        return old_address as i32;
    }

    let extra = new_span - (old_end - old_address);

    let in_place = range_is_free(old_end, extra / PAGE_SIZE);
    let fixed = flags & MREMAP_FIXED != 0;

    if !fixed && in_place && flags & MREMAP_MAYMOVE == 0 {
        if !map_anonymous_range(old_end, extra / PAGE_SIZE) {
            return -crate::errno::ENOMEM;
        }

        return old_address as i32;
    }

    if !fixed && in_place {
        if !map_anonymous_range(old_end, extra / PAGE_SIZE) {
            return -crate::errno::ENOMEM;
        }

        return old_address as i32;
    }

    if !fixed && flags & MREMAP_MAYMOVE == 0 {
        return -crate::errno::ENOMEM;
    }

    let target = if fixed {
        let target = page_align_down(new_address);

        if target < USER_MMAP_START
            || (target as u64) + (new_span as u64) > USER_MMAP_END as u64
            || !range_is_free(target, new_span / PAGE_SIZE)
        {
            return -crate::errno::ENOMEM;
        }

        target
    } else {
        match paging::find_free_user_range(
            new_span / PAGE_SIZE,
            USER_MMAP_START,
            USER_MMAP_END,
        ) {
            Some(target) => target,
            None => return -crate::errno::ENOMEM,
        }
    };

    if !map_anonymous_range(target, new_span / PAGE_SIZE) {
        return -crate::errno::ENOMEM;
    }

    unsafe {
        core::ptr::copy_nonoverlapping(
            old_address as *const u8,
            target as *mut u8,
            (old_end - old_address).min(new_span) as usize,
        );
    }

    unmap_user_range(old_address, old_end);
    target as i32
}


const CLOCK_REALTIME: u32 = 0;
const CLOCK_MONOTONIC: u32 = 1;
const CLOCK_PROCESS_CPUTIME_ID: u32 = 2;
const CLOCK_THREAD_CPUTIME_ID: u32 = 3;
const CLOCK_MONOTONIC_RAW: u32 = 4;
const CLOCK_BOOTTIME: u32 = 7;

const TIMER_ABSTIME: u32 = 1;

fn put_u64(pointer: u32, value: u64) -> bool {
    usercopy::write_u32(pointer, value as u32)
        && usercopy::write_u32(pointer.wrapping_add(4), (value >> 32) as u32)
}

fn read_u64(pointer: u32) -> Option<u64> {
    let low = usercopy::read_u32(pointer)?;
    let high = usercopy::read_u32(pointer.wrapping_add(4))?;
    Some(((high as u64) << 32) | low as u64)
}

/// Текущее время указанных часов в секундах и наносекундах.
fn clock_now(clock: u32) -> Option<(u64, u32)> {
    match clock {
        CLOCK_REALTIME => Some((crate::rtc::unix_now() as u64, 0)),
        CLOCK_MONOTONIC | CLOCK_MONOTONIC_RAW | CLOCK_BOOTTIME => {
            let frequency = crate::timer::frequency();
            let ticks = crate::timer::ticks();
            let seconds = ticks / frequency;
            let nanos = (ticks % frequency).saturating_mul(1_000_000_000) / frequency;
            Some((seconds, nanos as u32))
        }
        CLOCK_PROCESS_CPUTIME_ID | CLOCK_THREAD_CPUTIME_ID => {
            let frequency = crate::timer::frequency();
            let ticks = crate::process::current_cpu_ticks();
            Some((ticks / frequency, ((ticks % frequency) * 1_000_000_000 / frequency) as u32))
        }
        _ => None,
    }
}

/// `clock_gettime64` (номер 403): 64-битные `tv_sec` и `tv_nsec`.
pub fn clock_gettime64(clock: u32, pointer: u32) -> i32 {
    if pointer == 0 || !usercopy::access(pointer, 16, true) {
        return -crate::errno::EFAULT;
    }

    let Some((seconds, nanos)) = clock_now(clock) else {
        return -crate::errno::EINVAL;
    };

    if put_u64(pointer, seconds) && put_u64(pointer.wrapping_add(8), nanos as u64) {
        0
    } else {
        -crate::errno::EFAULT
    }
}

/// `clock_gettime` (номер 265): 32-битный `struct timespec`.
pub fn clock_gettime(clock: u32, pointer: u32) -> i32 {
    if pointer == 0 || !usercopy::access(pointer, 8, true) {
        return -crate::errno::EFAULT;
    }

    let Some((seconds, nanos)) = clock_now(clock) else {
        return -crate::errno::EINVAL;
    };

    if usercopy::write_u32(pointer, seconds as u32)
        && usercopy::write_u32(pointer.wrapping_add(4), nanos)
    {
        0
    } else {
        -crate::errno::EFAULT
    }
}

fn clock_resolution(clock: u32) -> Option<(u64, u32)> {
    match clock {
        CLOCK_REALTIME | CLOCK_MONOTONIC | CLOCK_MONOTONIC_RAW | CLOCK_BOOTTIME => {
            Some((0, 1_000_000))
        }
        CLOCK_PROCESS_CPUTIME_ID | CLOCK_THREAD_CPUTIME_ID => Some((0, 1_000_000)),
        _ => None,
    }
}

/// `clock_getres_time64` (номер 406).
pub fn clock_getres64(clock: u32, pointer: u32) -> i32 {
    let Some((seconds, nanos)) = clock_resolution(clock) else {
        return -crate::errno::EINVAL;
    };

    if pointer == 0 {
        return 0;
    }

    if !usercopy::access(pointer, 16, true) {
        return -crate::errno::EFAULT;
    }

    if put_u64(pointer, seconds) && put_u64(pointer.wrapping_add(8), nanos as u64) {
        0
    } else {
        -crate::errno::EFAULT
    }
}

/// `clock_getres` (номер 266).
pub fn clock_getres(clock: u32, pointer: u32) -> i32 {
    let Some((seconds, nanos)) = clock_resolution(clock) else {
        return -crate::errno::EINVAL;
    };

    if pointer == 0 {
        return 0;
    }

    if !usercopy::access(pointer, 8, true) {
        return -crate::errno::EFAULT;
    }

    if usercopy::write_u32(pointer, seconds as u32)
        && usercopy::write_u32(pointer.wrapping_add(4), nanos)
    {
        0
    } else {
        -crate::errno::EFAULT
    }
}

fn sleep_until(
    deadline: u64,
    clock: u32,
    flags: u32,
    rem: u32,
    rem64: bool,
) -> i32 {
    loop {
        crate::signals::check_alarm();

        if crate::signals::has_deliverable_signal() {
            if rem != 0 && flags & TIMER_ABSTIME == 0 {
                let remaining = crate::timer::remaining_tenth_millis(deadline);
                let nanos = remaining.saturating_mul(100_000);
                let seconds = nanos / 1_000_000_000;
                let nanos = (nanos % 1_000_000_000) as u32;

                if rem64 {
                    let _ = put_u64(rem, seconds);
                    let _ = put_u64(rem.wrapping_add(8), nanos as u64);
                } else {
                    let _ = usercopy::write_u32(rem, seconds as u32);
                    let _ = usercopy::write_u32(rem.wrapping_add(4), nanos);
                }
            }

            return -crate::errno::EINTR;
        }

        if crate::timer::expired(deadline) {
            return 0;
        }

        let _ = clock;
        crate::process::yield_now();
    }
}

fn clock_nanosleep_common(
    clock: u32,
    flags: u32,
    request: u32,
    remaining: u32,
    time64: bool,
) -> i32 {
    if clock == CLOCK_PROCESS_CPUTIME_ID || clock == CLOCK_THREAD_CPUTIME_ID {
        return -crate::errno::EINVAL;
    }

    if clock != CLOCK_REALTIME
        && clock != CLOCK_MONOTONIC
        && clock != CLOCK_MONOTONIC_RAW
        && clock != CLOCK_BOOTTIME
    {
        return -crate::errno::EINVAL;
    }

    if request == 0 {
        return -crate::errno::EFAULT;
    }

    if flags & !TIMER_ABSTIME != 0 {
        return -crate::errno::EINVAL;
    }

    let size = if time64 { 16 } else { 8 };

    if !usercopy::access(request, size, false) {
        return -crate::errno::EFAULT;
    }

    let (mut seconds, nanos) = if time64 {
        match (read_u64(request), read_u64(request.wrapping_add(8))) {
            (Some(seconds), Some(nanos)) => (seconds, nanos),
            _ => return -crate::errno::EFAULT,
        }
    } else {
        match (
            usercopy::read_u32(request),
            usercopy::read_u32(request.wrapping_add(4)),
        ) {
            (Some(seconds), Some(nanos)) => (seconds as u64, nanos as u64),
            _ => return -crate::errno::EFAULT,
        }
    };

    if nanos >= 1_000_000_000 {
        return -crate::errno::EINVAL;
    }

    if flags & TIMER_ABSTIME != 0 {
        let Some((now_seconds, now_nanos)) = clock_now(clock) else {
            return -crate::errno::EINVAL;
        };

        if seconds < now_seconds
            || (seconds == now_seconds && nanos <= now_nanos as u64)
        {
            return 0;
        }

        let mut delta_seconds = seconds - now_seconds;
        let mut delta_nanos = nanos as i64 - now_nanos as i64;

        if delta_nanos < 0 {
            delta_nanos += 1_000_000_000;
            if delta_seconds == 0 {
                return 0;
            }
            delta_seconds -= 1;
        }

        let deadline =
            crate::timer::deadline_nanos(delta_seconds, delta_nanos as u32);
        return sleep_until(deadline, clock, flags, remaining, time64);
    }

    if seconds == 0 && nanos == 0 {
        return 0;
    }

    let deadline = crate::timer::deadline_nanos(seconds, nanos as u32);
    sleep_until(deadline, clock, flags, remaining, time64)
}

/// `clock_nanosleep_time64` (номер 407).
pub fn clock_nanosleep64(
    clock: u32,
    flags: u32,
    request: u32,
    remaining: u32,
) -> i32 {
    clock_nanosleep_common(clock, flags, request, remaining, true)
}

/// `clock_nanosleep` (номер 267).
pub fn clock_nanosleep(
    clock: u32,
    flags: u32,
    request: u32,
    remaining: u32,
) -> i32 {
    clock_nanosleep_common(clock, flags, request, remaining, false)
}

/// `getrandom(buf, len, flags)` (номер 355).
///
/// Источник энтропии пока не собирает аппаратный шум; для инициализации
/// libc достаточно быстрого xorshift от TSC. Флаг GRND_NONBLOCK не меняет
/// поведение, потому что вызов никогда не блокируется.
pub fn getrandom_user(pointer: u32, length: u32, _flags: u32) -> i32 {
    let length = length.min(1024 * 1024) as usize;

    if length == 0 {
        return 0;
    }

    if pointer == 0 || !usercopy::access(pointer, length, true) {
        return -crate::errno::EFAULT;
    }

    let mut state = crate::timer::ticks()
        ^ ((crate::process::current_pid() as u64) << 32)
        ^ 0x9e37_79b9_7f4a_7c15;
    let output = unsafe { core::slice::from_raw_parts_mut(pointer as *mut u8, length) };

    for byte in output {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *byte = (state >> 24) as u8;
    }

    length as i32
}

/// `prlimit64(pid, resource, new_limit, old_limit)` (номер 340).
///
/// Ограничения описывают текущий профиль ядра. Установка новых значений
/// не поддерживается: POSIX-программы на старте только читают их.
pub fn prlimit64(
    pid: u32,
    resource: u32,
    new_limit: u32,
    old_limit: u32,
) -> i32 {
    if pid != 0 && pid != crate::process::current_pid() {
        return -crate::errno::EPERM;
    }

    if new_limit != 0 {
        return -crate::errno::EPERM;
    }

    let (current, maximum) = match resource {
        7 => (16u64, 16u64),                 // RLIMIT_NOFILE
        3 => (PROGRAM_STACK_SIZE as u64, PROGRAM_STACK_SIZE as u64),
        6 => (crate::process::MAX_PROCESSES as u64, crate::process::MAX_PROCESSES as u64),
        0 => (u64::MAX, u64::MAX),
        1 => (crate::sysfile::FILE_BUFFER_SIZE as u64, crate::sysfile::FILE_BUFFER_SIZE as u64),
        2 | 9 => (0x4000_0000u64, 0x4000_0000u64),
        _ => (u64::MAX, u64::MAX),
    };

    if old_limit == 0 {
        return 0;
    }

    if !usercopy::access(old_limit, 16, true) {
        return -crate::errno::EFAULT;
    }

    if put_u64(old_limit, current) && put_u64(old_limit.wrapping_add(8), maximum) {
        0
    } else {
        -crate::errno::EFAULT
    }
}

/// `ugetrlimit` (номер 191): две 32-битные границы.
pub fn ugetrlimit(resource: u32, pointer: u32) -> i32 {
    if pointer == 0 || !usercopy::access(pointer, 8, true) {
        return -crate::errno::EFAULT;
    }

    let limit = match resource {
        7 => 16u32,
        3 => PROGRAM_STACK_SIZE as u32,
        6 => crate::process::MAX_PROCESSES as u32,
        1 => crate::sysfile::FILE_BUFFER_SIZE as u32,
        2 | 9 => 0x4000_0000,
        _ => u32::MAX,
    };

    if usercopy::write_u32(pointer, limit)
        && usercopy::write_u32(pointer.wrapping_add(4), limit)
    {
        0
    } else {
        -crate::errno::EFAULT
    }
}

/// Реализация Linux-вызова `brk` (номер 45) для запущенной программы.
///
/// Возвращает текущую границу кучи; при успехе — новую. Новые страницы
/// отображаются и обнуляются по требованию. При нехватке памяти граница
/// остаётся прежней (как в Linux при неудачном `brk`). Уменьшение `brk`
/// не освобождает страницы — они будут переиспользованы при следующем
/// запуске, потому что кадры выделяются заново.
pub fn set_break(address: u32) -> u32 {
    let (current, mapped_end) = crate::process::current_heap_state();

    if address == 0 {
        return current;
    }

    if address < HEAP_VADDR || address > HEAP_VADDR + HEAP_SIZE {
        return current;
    }

    if address > current {
        let end = (address + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
        let mut page = mapped_end;

        while page < end {
            if map_heap_page(page).is_err() {
                return current;
            }

            crate::process::set_current_heap_mapped(page + PAGE_SIZE);
            page += PAGE_SIZE;
        }
    }

    crate::process::set_current_break(address);
    address
}

/// Тег вспомогательного вектора (`auxv`) для начального стека.
const AT_NULL: u32 = 0;
const AT_PHDR: u32 = 3;
const AT_PHENT: u32 = 4;
const AT_PHNUM: u32 = 5;
const AT_PAGESZ: u32 = 6;
const AT_ENTRY: u32 = 9;
const AT_UID: u32 = 11;
const AT_EUID: u32 = 12;
const AT_GID: u32 = 13;
const AT_EGID: u32 = 14;
const AT_HWCAP: u32 = 16;
const AT_CLKTCK: u32 = 17;
const AT_SECURE: u32 = 23;
const AT_RANDOM: u32 = 25;
const AT_EXECFN: u32 = 31;

/// Ищет виртуальный адрес таблицы program headers.
///
/// Обычно `PT_PHDR` отсутствует, и таблица лежит внутри первого
/// `PT_LOAD`, поэтому пересчитываем адрес по смещению в файле.
fn program_header_vaddr(data: &[u8], header: &Header) -> Option<u32> {
    for index in 0..header.phnum {
        let offset = segment_offset(header, index);
        let p_type = read_u32(data, offset)?;

        if p_type == 6 {
            // PT_PHDR прямо содержит виртуальный адрес таблицы.
            return read_u32(data, offset + 8);
        }

        if p_type != 1 {
            continue;
        }

        let p_offset = read_u32(data, offset + 4)? as usize;
        let p_vaddr = read_u32(data, offset + 8)?;
        let p_filesz = read_u32(data, offset + 16)? as usize;

        if let Some(delta) = header.phoff.checked_sub(p_offset) {
            if delta < p_filesz {
                return Some(p_vaddr.wrapping_add(delta as u32));
            }
        }
    }

    None
}

/// Строит начальный стек программы по ELF ABI:
/// `argc`, `argv`, `envp`, затем вспомогательный вектор `auxv`.
///
/// `auxv` нужен статическим glibc-программам: по `AT_PHDR`/`AT_PHNUM`
/// они находят `PT_TLS` и настраивают блок TLS.
/// Копирует строку в верхнюю часть user-стека (вниз от `cursor`) и
/// возвращает её адрес. Строка всегда завершается NUL.
fn push_stack_string(cursor: &mut u32, bytes: &[u8]) -> u32 {
    let length = bytes.len().min(EXEC_STRING_MAX - 1);
    *cursor = (*cursor).wrapping_sub(length as u32 + 1);
    let address = *cursor;

    unsafe {
        core::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            address as *mut u8,
            length,
        );
        (address as *mut u8).add(length).write_volatile(0);
    }

    address
}

/// Строит начальный стек программы по ELF ABI:
/// `argc`, `argv`, `envp`, затем вспомогательный вектор `auxv`.
///
/// `auxv` нужен статическим glibc-программам: по `AT_PHDR`/`AT_PHNUM`
/// они находят `PT_TLS` и настраивают блок TLS.
fn build_stack(
    path: &[u8],
    header: &Header,
    data: &[u8],
    base: u32,
    argv: &[&[u8]],
    envp: &[&[u8]],
) -> u32 {
    let top = (base + PROGRAM_STACK_SIZE as u32) & !0xF;
    let random_pointer = top - 32;
    let mut cursor = random_pointer;

    // Строки растут вниз от верхней части стека; ниже них будет кадр
    // argc/argv/envp/auxv.
    let name_pointer = push_stack_string(&mut cursor, path);

    let mut arg_pointers = [0u32; 64];
    let mut arg_count = 0usize;

    if argv.is_empty() {
        // execve(NULL) и запуск без аргументов: argv[0] — имя файла.
        arg_pointers[0] = name_pointer;
        arg_count = 1;
    } else {
        for argument in argv.iter().take(64) {
            arg_pointers[arg_count] = push_stack_string(&mut cursor, argument);
            arg_count += 1;
        }
    }

    let mut env_pointers = [0u32; 64];
    let mut env_count = 0usize;

    for variable in envp.iter().take(64) {
        env_pointers[env_count] = push_stack_string(&mut cursor, variable);
        env_count += 1;
    }

    let phdr = program_header_vaddr(data, header).unwrap_or(0);

    let auxv: [(u32, u32); 14] = [
        (AT_PHDR, phdr),
        (AT_PHENT, header.phentsize as u32),
        (AT_PHNUM, header.phnum as u32),
        (AT_PAGESZ, PAGE_SIZE),
        (AT_ENTRY, header.entry),
        (AT_UID, 0),
        (AT_EUID, 0),
        (AT_GID, 0),
        (AT_EGID, 0),
        (AT_SECURE, 0),
        (AT_RANDOM, random_pointer),
        (AT_HWCAP, 0),
        (AT_CLKTCK, 100),
        (AT_EXECFN, name_pointer),
    ];

    unsafe {
        // AT_RANDOM: 16 байт для stack guard glibc. Криптостойкость
        // здесь не требуется, главное — ненулевые значения.
        for index in 0..16u32 {
            (random_pointer as *mut u8).add(index as usize).write_volatile(
                (index as u8).wrapping_mul(37).wrapping_add(11),
            );
        }

        // argc + argv[...] + NULL + envp[...] + NULL + auxv + AT_NULL.
        let words = 1 + (arg_count + 1) + (env_count + 1) + auxv.len() * 2 + 2;
        let frame = ((cursor - (words as u32 * 4)) & !0xF) - 16;
        let mut output = frame as *mut u32;

        output.write_volatile(arg_count as u32);
        output = output.add(1);

        for index in 0..arg_count {
            output.write_volatile(arg_pointers[index]);
            output = output.add(1);
        }

        output.write_volatile(0);
        output = output.add(1);

        for index in 0..env_count {
            output.write_volatile(env_pointers[index]);
            output = output.add(1);
        }

        output.write_volatile(0);
        output = output.add(1);

        for (kind, value) in auxv {
            output.write_volatile(kind);
            output = output.add(1);
            output.write_volatile(value);
            output = output.add(1);
        }

        output.write_volatile(AT_NULL);
        output = output.add(1);
        output.write_volatile(0);

        frame
    }
}

fn fail(row: usize, message: &[u8]) -> usize {
    if unsafe { SILENT } {
        return row;
    }

    vga::print_at(row, 0, b"exec: ");
    vga::print_at(row, 6, message);

    if row + 1 > vga::height().saturating_sub(1) {
        vga::scroll_screen();
        return vga::height().saturating_sub(1);
    }

    row + 1
}

fn advance_line() {
    let height = vga::height();

    if height == 0 {
        return;
    }

    unsafe {
        OUT_COL = 0;

        if OUT_ROW + 1 >= height {
            vga::scroll_screen();
            OUT_ROW = height - 1;
        } else {
            OUT_ROW += 1;
        }
    }
}

fn emit(bytes: &[u8]) {
    // Программа в окне pterm пишет в экран терминала, а не в VGA.
    if crate::pterm::session_active() {
        crate::pterm::session_write(bytes);
        return;
    }

    // Сеанс пользовательского pdesk: вывод копится в кольце, которое
    // забирает ring-3 оболочка.
    if crate::pterm::userspace_session_active() {
        crate::pterm::userspace_session_write(bytes);
        return;
    }

    if unsafe { SILENT } && !vga::is_capturing() {
        return;
    }

    if vga::width() == 0 || vga::height() == 0 {
        return;
    }

    for &byte in bytes {
        unsafe {
            match ESC_STATE {
                0 => match byte {
                    27 => ESC_STATE = 1,
                    b'\n' => advance_line(),
                    b'\r' => OUT_COL = 0,
                    8 => move_cursor_back(1),
                    b'\t' => {
                        let next = (OUT_COL / 8 + 1) * 8;
                        move_cursor_forward(next - OUT_COL);
                    }
                    7 => {}
                    0x0b | 0x0c => {
                        vga::clear_screen();
                        OUT_ROW = 0;
                        OUT_COL = 0;
                    }
                    0..=31 => {}
                    _ => print_byte(byte),
                },
                1 => {
                    if byte == b'[' {
                        ESC_STATE = 2;
                        ESC_PARAM = 0;
                        ESC_PARAM2 = 0;
                        ESC_HAS_PARAM2 = false;
                    } else {
                        ESC_STATE = 0;
                    }
                }
                2 | 3 => {
                    if byte.is_ascii_digit() {
                        if ESC_HAS_PARAM2 {
                            ESC_PARAM2 = ESC_PARAM2
                                .saturating_mul(10)
                                .saturating_add((byte - b'0') as u32);
                        } else {
                            ESC_PARAM = ESC_PARAM
                                .saturating_mul(10)
                                .saturating_add((byte - b'0') as u32);
                        }
                        ESC_STATE = 3;
                    } else if byte == b';' {
                        ESC_HAS_PARAM2 = true;
                        ESC_PARAM2 = 0;
                        ESC_STATE = 2;
                    } else if byte == b'?' {
                        // Private-режимы (?25l и т.п.) на консоли не нужны.
                        ESC_PARAM = 0;
                        ESC_STATE = 2;
                    } else {
                        let param = ESC_PARAM;
                        let param2 = ESC_PARAM2;
                        let has2 = ESC_HAS_PARAM2;
                        ESC_STATE = 0;
                        ESC_PARAM = 0;
                        ESC_PARAM2 = 0;
                        ESC_HAS_PARAM2 = false;
                        escape_command(byte, param, param2, has2);
                    }
                }
                _ => ESC_STATE = 0,
            }
        }
    }
}

/// Выполняет простую VT100-последовательность, которую использует
/// readline MicroPython и другие консольные программы.
unsafe fn escape_command(command: u8, param: u32, param2: u32, has2: bool) {
    unsafe {
        match command {
            b'D' => move_cursor_back(param.max(1) as usize),
            b'C' => move_cursor_forward(param.max(1) as usize),
            b'A' => {
                OUT_ROW = OUT_ROW.saturating_sub(param.max(1) as usize);
            }
            b'B' => {
                for _ in 0..param.max(1) {
                    advance_line();
                }
            }
            b'H' | b'f' => {
                let row = param.max(1) as usize - 1;
                let col = if has2 { param2.max(1) as usize - 1 } else { 0 };
                OUT_ROW = row.min(vga::height().saturating_sub(1));
                OUT_COL = col.min(vga::width().saturating_sub(1));
            }
            b'm' => {}
            b'h' | b'l' => {}
            b'K' => match param {
                0 => erase_to_end(),
                1 => {
                    let width = vga::width();
                    let end = (OUT_COL + 1).min(width);

                    for col in 0..end {
                        vga::print_at(OUT_ROW, col, b" ");
                    }
                }
                _ => vga::fill_row(OUT_ROW, vga::COLOR_NORMAL),
            },
            b'J' => match param {
                0 => {
                    erase_to_end();

                    for row in OUT_ROW + 1..vga::height() {
                        vga::fill_row(row, vga::COLOR_NORMAL);
                    }
                }
                1 => {
                    let width = vga::width();

                    for row in 0..OUT_ROW {
                        vga::fill_row(row, vga::COLOR_NORMAL);
                    }

                    for col in 0..(OUT_COL + 1).min(width) {
                        vga::print_at(OUT_ROW, col, b" ");
                    }
                }
                _ => {
                    vga::clear_screen();
                    OUT_ROW = 0;
                    OUT_COL = 0;
                }
            },
            _ => {}
        }
    }
}

unsafe fn print_byte(byte: u8) {
    unsafe {
        let width = vga::width();
        let height = vga::height();

        if OUT_COL >= width {
            advance_line();
        }

        if OUT_ROW >= height {
            OUT_ROW = height - 1;
        }

        vga::print_at(OUT_ROW, OUT_COL, &[byte]);
        OUT_COL += 1;
    }
}

unsafe fn move_cursor_back(count: usize) {
    unsafe {
        let width = vga::width();

        for _ in 0..count {
            if OUT_COL > 0 {
                OUT_COL -= 1;
            } else if OUT_ROW > 0 {
                OUT_ROW -= 1;
                OUT_COL = width.saturating_sub(1);
            } else {
                break;
            }
        }
    }
}

unsafe fn move_cursor_forward(count: usize) {
    unsafe {
        let width = vga::width();

        for _ in 0..count {
            if OUT_COL + 1 < width {
                OUT_COL += 1;
            } else {
                advance_line();
            }
        }
    }
}

unsafe fn erase_to_end() {
    unsafe {
        let width = vga::width();

        for col in OUT_COL..width {
            vga::print_at(OUT_ROW, col, b" ");
        }
    }
}


fn push(out: &mut [u8], len: &mut usize, bytes: &[u8]) {
    for &byte in bytes {
        if *len >= out.len() {
            return;
        }

        out[*len] = byte;
        *len += 1;
    }
}

fn push_hex(out: &mut [u8], len: &mut usize, value: u32, digits: usize) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    for index in 0..digits {
        let shift = (digits - 1 - index) * 4;
        push(out, len, &[HEX[((value >> shift) & 0xF) as usize]]);
    }
}

/// Небольшая обёртка, чтобы ядро не оптимизировало ожидание прерывания.
#[allow(dead_code)]
fn pause() {
    unsafe {
        asm!("pause", options(nomem, nostack, preserves_flags));
    }
}
