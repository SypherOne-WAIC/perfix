// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Выполнение команд консольной оболочки для окна pterm.
//!
//! pdesk — отдельный crate и не имеет доступа к файловой системе, поэтому
//! команды выполняет ядро:
//!
//! * обычные команды работают в виртуальной консоли 80x40, её текст затем
//!   копируется в окно pterm;
//! * полноэкранные команды (tedit, mouse, divzero, pagefault, halt)
//!   получают настоящий экран целиком, после чего pdesk перерисовывается;
//! * `guinit` из pterm запрещён, чтобы не запустить оболочку рекурсивно.

use crate::{auth, keyboard, shell, vga};
use pdesk::terminal::Terminal;
use pdesk::window::Rect;

/// Виртуальная консоль, в которую пишет вывод команд pterm.
static mut CONSOLE: vga::CaptureConsole = vga::CaptureConsole::new();

/// Отдельная виртуальная консоль для команд, вызванных из `/bin/sh`
/// через системный вызов: pterm в этот момент ждёт интерактивную программу
/// и не использует CONSOLE.
static mut SYSCALL_CONSOLE: vga::CaptureConsole = vga::CaptureConsole::new();

/// Терминал pdesk, в который выводит интерактивная программа.
static mut SESSION_TERMINAL: *mut Terminal = core::ptr::null_mut();
static mut SESSION_ACTIVE: bool = false;

/// Работает ли сейчас интерактивная программа в окне pterm.
pub fn session_active() -> bool {
    unsafe { SESSION_ACTIVE }
}

/// Буфер вывода интерактивной программы пользовательского pdesk.
///
/// Пока ring-3 pdesk показывает сеанс pterm, вывод дочерней программы
/// попадает сюда, а оболочка забирает его через хост-вызов `0x510`.
const USERS_RING_SIZE: usize = 64 * 1024;
static mut USERS_ACTIVE: bool = false;
static mut USERS_PID: u32 = 0;
static mut USERS_PARENT: u32 = 0;
static mut USERS_RING: [u8; USERS_RING_SIZE] = [0; USERS_RING_SIZE];
static mut USERS_HEAD: usize = 0;
static mut USERS_TAIL: usize = 0;
static mut USERS_LEN: usize = 0;
static mut USERS_PREV_FOREGROUND: u32 = 0;

/// Идёт ли сейчас сеанс интерактивной программы пользовательского pdesk.
pub fn userspace_session_active() -> bool {
    unsafe { USERS_ACTIVE }
}

/// Запускает сеанс: дочерний процесс уже создан (или это локальный cat).
pub fn userspace_session_begin(pid: u32) {
    unsafe {
        USERS_ACTIVE = true;
        USERS_PID = pid;
        USERS_PARENT = crate::process::current_pid();
        USERS_HEAD = 0;
        USERS_TAIL = 0;
        USERS_LEN = 0;
        USERS_PREV_FOREGROUND = 0;
    }
}

/// Делает группу дочерней программы foreground-группой терминала на время
/// сеанса и запоминает прежнюю для восстановления в `userspace_session_end`.
pub fn userspace_session_set_foreground(pgrp: u32) {
    unsafe {
        USERS_PREV_FOREGROUND = crate::tty::set_foreground_pgrp(pgrp);
    }
}

/// Завершает сеанс пользовательского pdesk.
pub fn userspace_session_end() {
    unsafe {
        if USERS_PREV_FOREGROUND != 0 {
            crate::tty::set_foreground_pgrp(USERS_PREV_FOREGROUND);
            USERS_PREV_FOREGROUND = 0;
        }

        USERS_ACTIVE = false;
        USERS_PID = 0;
        USERS_PARENT = 0;
        USERS_HEAD = 0;
        USERS_TAIL = 0;
        USERS_LEN = 0;
    }
}

/// PID дочерней программы сеанса; 0 — локальный `cat`.
pub fn userspace_session_pid() -> u32 {
    unsafe { USERS_PID }
}

/// Отмечает, что дочерняя программа сеанса завершилась, сохраняя
/// накопленный вывод до вызова [`userspace_session_end`].
pub fn userspace_session_done() {
    unsafe {
        USERS_PID = 0;
    }
}

/// Забирает накопленный вывод программы.
pub fn userspace_session_read(out: &mut [u8]) -> usize {
    unsafe {
        let mut written = 0usize;

        while written < out.len() && USERS_LEN > 0 {
            out[written] = USERS_RING[USERS_HEAD];
            USERS_HEAD = (USERS_HEAD + 1) % USERS_RING_SIZE;
            USERS_LEN -= 1;
            written += 1;
        }

        written
    }
}

/// Принимает вывод программы в кольцевой буфер.
pub fn userspace_session_write(bytes: &[u8]) {
    if !userspace_session_active() {
        return;
    }

    let mut consumed = 0usize;

    while consumed < bytes.len() {
        let (space, tail, active_parent) = unsafe {
            (
                USERS_RING_SIZE - USERS_LEN,
                USERS_TAIL,
                crate::process::current_pid() == USERS_PARENT,
            )
        };

        if space == 0 {
            // Буфер заполнен: отдаём процессор оболочке, чтобы она
            // забрала накопленный вывод. Сама оболочка писать сюда не
            // должна, иначе получится взаимная блокировка.
            if active_parent || !userspace_session_active() {
                return;
            }

            crate::process::yield_now();
            continue;
        }

        let chunk = (bytes.len() - consumed).min(space);
        let first = chunk.min(USERS_RING_SIZE - tail);
        unsafe {
            USERS_RING[tail..tail + first]
                .copy_from_slice(&bytes[consumed..consumed + first]);

            if chunk > first {
                USERS_RING[..chunk - first]
                    .copy_from_slice(&bytes[consumed + first..consumed + chunk]);
            }

            USERS_TAIL = (tail + chunk) % USERS_RING_SIZE;
            USERS_LEN += chunk;
        }

        consumed += chunk;
    }
}

/// Принимает вывод интерактивной программы и перерисовывает окно.
pub fn session_write(bytes: &[u8]) {
    if !session_active() {
        return;
    }

    unsafe {
        if let Some(terminal) = SESSION_TERMINAL.as_mut() {
            terminal.session_feed(bytes);
        }
    }

    crate::gui::repaint_interactive_session();
}

/// Делает кооперативный шаг рабочего стола во время сеанса pterm.
pub fn pump_desktop_events() {
    if session_active() {
        crate::gui::pump_interactive_session();
    }
}

/// Должна ли клавиатура сейчас попадать в терминал, а не в рабочий стол.
pub fn keyboard_for_terminal() -> bool {
    crate::gui::interactive_terminal_focused()
}

/// Простой интерактивный `cat` без аргументов для систем без /bin/cat.
///
/// Повторяет поведение канонического терминала: печатает вводимые символы,
/// по Enter выводит строку, по Backspace стирает символ, по Ctrl+D на пустой
/// строке завершается, а по Ctrl+C прерывается. Мышь при этом продолжает
/// работать через общий кооперативный шаг pdesk.
fn run_interactive_cat() {
    let mut line = [0u8; 256];
    let mut length = 0usize;

    loop {
        pump_desktop_events();

        if !keyboard_for_terminal() {
            crate::process::yield_now();
            unsafe {
                core::arch::asm!("pause", options(nomem, nostack, preserves_flags));
            }
            continue;
        }

        match keyboard::read_key() {
            keyboard::Key::None => {
                crate::process::yield_now();
                unsafe {
                    core::arch::asm!("pause", options(nomem, nostack, preserves_flags));
                }
            }
            keyboard::Key::LayoutChanged | keyboard::Key::PrintScreen => {}
            keyboard::Key::Enter => {
                session_write(b"\r\n");

                if length > 0 {
                    session_write(&line[..length]);
                }

                session_write(b"\r\n");
                length = 0;
            }
            keyboard::Key::Backspace => {
                if length > 0 {
                    length -= 1;
                    session_write(b"\x08 \x08");
                }
            }
            keyboard::Key::Character(byte) => {
                if length < line.len() {
                    line[length] = byte;
                    length += 1;
                    session_write(&[byte]);
                }
            }
            keyboard::Key::Control(b'c') => {
                session_write(b"^C\r\n");
                break;
            }
            keyboard::Key::Control(b'd') => {
                if length > 0 {
                    session_write(&line[..length]);
                    length = 0;
                } else {
                    break;
                }
            }
            _ => {}
        }
    }
}


/// Команды, которые нельзя выполнять через syscall из ring-3 оболочки:
/// им нужен настоящий экран или они запускают вложенный рабочий стол.
fn is_syscall_forbidden(name: &[u8]) -> bool {
    matches!(
        name,
        b"guinit"
            | b"tedit"
            | b"mouse"
            | b"divzero"
            | b"pagefault"
            | b"browse"
            | b"perfbrowse"
            | b"install"
            | b"setup"
            | b"exec"
            | b"run"
    )
}

fn execute_syscall_command(
    command: &[u8],
    output: &mut [u8],
) -> Result<(usize, i32), i32> {
    let console = unsafe { &mut *core::ptr::addr_of_mut!(SYSCALL_CONSOLE) };

    vga::begin_capture(console);
    shell::set_syscall_mode(true);
    let mut row = 0usize;
    let status = shell::execute(command, &mut row);
    shell::set_syscall_mode(false);
    vga::end_capture();

    let length = copy_screen(console.cells(), output);
    Ok((length, status))
}

/// Выполняет команду консольной оболочки по запросу ring-3 программы.
///
/// `password` передаётся только для `elev`: без него или с неверным
/// паролем возвращается `Err(-EACCES)`, чтобы оболочка могла спросить
/// пароль и повторить вызов. Возвращает длину вывода и код возврата.
pub fn run_kernel_command(
    command: &[u8],
    password: Option<&[u8]>,
    output: &mut [u8],
) -> Result<(usize, i32), i32> {
    let command = trim(command);

    if command.is_empty() {
        return Ok((0, 0));
    }

    let name = command_name(command);

    if is_syscall_forbidden(name) {
        let length = copy_message(output, b"command is not available from sh");
        return Ok((length, 1));
    }

    if name == b"elev" {
        let argument = trim(&command[name.len()..]);

        if argument.is_empty() {
            let length = copy_message(output, b"Usage: elev <command>");
            return Ok((length, 1));
        }

        let argument_name = command_name(argument);

        if is_syscall_forbidden(argument_name) {
            let length =
                copy_message(output, b"command is not available from sh");
            return Ok((length, 1));
        }

        if !auth::is_elevated() {
            let Some(password) = password else {
                return Err(-crate::errno::EACCES);
            };

            if !auth::authorize_password(password) {
                return Err(-crate::errno::EACCES);
            }
        }

        let previous = auth::is_elevated();
        auth::set_elevated(true);
        let result = execute_syscall_command(argument, output);
        auth::set_elevated(previous);
        return result;
    }

    execute_syscall_command(command, output)
}

/// Выполняет ELF-программу в окне pterm.
///
/// Программа получает клавиатуру через `read(0)`, а её вывод через
/// `write(1/2)` попадает в экран терминала. Рабочий стол и окно pterm
/// остаются на месте: после завершения программы pdesk перерисует окно
/// из обновлённой прокрутки терминала.
pub fn run_interactive(
    command: &[u8],
    terminal: &mut Terminal,
    area: Rect,
) -> pdesk::CommandResult {
    let _ = area;
    let result = pdesk::CommandResult::default();

    unsafe {
        SESSION_TERMINAL = terminal as *mut Terminal;
        SESSION_ACTIVE = true;
    }

    terminal.begin_session();
    crate::gui::repaint_interactive_session();

    if !shell::run_program(command, 0) {
        if shell::is_interactive_cat(command) {
            run_interactive_cat();
        } else {
            terminal.session_feed(b"exec: program not found\n");
            crate::gui::repaint_interactive_session();
        }
    }

    terminal.end_session();

    unsafe {
        SESSION_ACTIVE = false;
        SESSION_TERMINAL = core::ptr::null_mut();
    }

    result
}

/// Команды, которым нужен настоящий экран целиком.
const CONSOLE_COMMANDS: [&[u8]; 5] = [b"tedit", b"mouse", b"divzero", b"pagefault", b"halt"];

/// Выполняет команду оболочки.
///
/// Вывод записывается в `output` строками через `\n`, новое приглашение
/// (раскладка и текущий каталог) — в `prompt`.
pub fn run_command(command: &[u8], output: &mut [u8], prompt: &mut [u8]) -> pdesk::CommandResult {
    let mut result = pdesk::CommandResult::default();

    // Каталог мог измениться, поэтому приглашение обновляем всегда.
    let mut buffer = [0u8; 80];
    let prompt_size = shell::prompt_text(&mut buffer);
    let copy = prompt_size.min(prompt.len());
    prompt[..copy].copy_from_slice(&buffer[..copy]);
    result.prompt_length = copy;

    let command = trim(command);

    if command.is_empty() {
        return result;
    }

    let name = command_name(command);

    if name == b"guinit" {
        result.length = copy_message(output, b"guinit: pdesk is already running");
        return result;
    }

    if is_console_command(name) {
        // Отдаём команде настоящий экран: pdesk перерисуется после возврата.
        // Теневой буфер GUI на время команды отключаем, иначе вывод
        // интерактивной программы остаётся в нём и экран выглядит чёрным.
        let shadow = vga::gui_shadow_suspend();

        vga::clear_screen();

        let mut row = 0usize;
        shell::execute(command, &mut row);

        vga::clear_screen();
        vga::gui_shadow_resume(shadow);
        result.fullscreen = true;
        return result;
    }

    let console = unsafe { &mut *core::ptr::addr_of_mut!(CONSOLE) };

    vga::begin_capture(console);

    let mut row = 0usize;
    shell::execute(command, &mut row);

    vga::end_capture();

    result.length = copy_screen(console.cells(), output);
    result
}

/// Выполняет команду после `elev` с проверкой пароля суперпользователя.
///
/// Пароль вводится в окне pterm, поэтому здесь нет консольного запроса:
/// при неверном пароле возвращается сообщение, а команда не выполняется.
pub fn run_elevated_command(
    command: &[u8],
    password: &[u8],
    output: &mut [u8],
    prompt: &mut [u8],
) -> pdesk::CommandResult {
    let mut result = pdesk::CommandResult::default();

    let mut buffer = [0u8; 80];
    let prompt_size = shell::prompt_text(&mut buffer);
    let copy = prompt_size.min(prompt.len());
    prompt[..copy].copy_from_slice(&buffer[..copy]);
    result.prompt_length = copy;

    let command = trim(command);

    if command.is_empty() {
        result.length = copy_message(output, b"usage: elev <command>");
        return result;
    }

    if !auth::authorize_password(password) {
        result.length = copy_message(output, b"elev: incorrect password");
        return result;
    }

    auth::set_elevated(true);
    let elevated = run_command(command, output, prompt);
    auth::set_elevated(false);

    elevated
}

/// Отбрасывает пробелы и табуляции по краям команды.
fn trim(input: &[u8]) -> &[u8] {
    let mut start = 0usize;
    let mut end = input.len();

    while start < end && (input[start] == b' ' || input[start] == b'\t') {
        start += 1;
    }

    while end > start && (input[end - 1] == b' ' || input[end - 1] == b'\t') {
        end -= 1;
    }

    &input[start..end]
}

/// Возвращает имя команды — текст до первого пробела.
fn command_name(input: &[u8]) -> &[u8] {
    let mut end = 0usize;

    while end < input.len() && input[end] != b' ' && input[end] != b'\t' {
        end += 1;
    }

    &input[..end]
}

fn is_console_command(name: &[u8]) -> bool {
    CONSOLE_COMMANDS.iter().any(|command| *command == name)
}

/// Копирует строку сообщения в буфер вывода.
fn copy_message(output: &mut [u8], message: &[u8]) -> usize {
    let length = message.len().min(output.len());
    output[..length].copy_from_slice(&message[..length]);
    length
}

/// Копирует непустые строки виртуальной консоли в буфер вывода.
///
/// Пустые строки в начале и в конце отбрасываются, хвостовые пробелы
/// в строках — тоже: так в окно попадает только осмысленный текст.
fn copy_screen(cells: &[u8], output: &mut [u8]) -> usize {
    let width = vga::CAPTURE_WIDTH;
    let height = vga::CAPTURE_HEIGHT;

    let mut first = height;
    let mut last = 0usize;

    for row in 0..height {
        let line = &cells[row * width..(row + 1) * width];

        if line.iter().any(|&byte| byte != b' ') {
            if first == height {
                first = row;
            }

            last = row;
        }
    }

    if first == height {
        return 0;
    }

    let mut length = 0usize;

    for row in first..=last {
        let line = &cells[row * width..(row + 1) * width];
        let mut end = width;

        while end > 0 && line[end - 1] == b' ' {
            end -= 1;
        }

        if row > first {
            if length >= output.len() {
                break;
            }

            output[length] = b'\n';
            length += 1;
        }

        for &byte in &line[..end] {
            if length >= output.len() {
                break;
            }

            output[length] = byte;
            length += 1;
        }
    }

    length
}
