// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Терминал консоли: `termios`, управляющий терминал и job control.
//!
//! Пока существует один терминал — системная консоль (VGA или окно
//! pterm). Он хранит `termios`, размер экрана, сессию и foreground-группу
//! процессов. Ввод проходит через простую line discipline: канонический
//! режим с редактированием строки, эхо, `ISIG`, `VEOF`, а также
//! неканонический режим с `VMIN`/`VTIME`. Вывод обрабатывается по
//! `OPOST`/`ONLCR`/`OCRNL`.
//!
//! Управляющий терминал не создаёт отдельного устройства: файлы
//! `/dev/tty` и `/dev/console` обслуживаются ядром. Фоновый процесс,
//! читающий терминал, получает `SIGTTIN`, а пишущий при `TOSTOP` —
//! `SIGTTOU`.

use crate::errno;
use crate::exec;
use crate::keyboard;
use crate::process;
use crate::signals;
use crate::timer;
use crate::usercopy;

pub const NCCS: usize = 19;

pub const VINTR: usize = 0;
pub const VQUIT: usize = 1;
pub const VERASE: usize = 2;
pub const VKILL: usize = 3;
pub const VEOF: usize = 4;
pub const VTIME: usize = 5;
pub const VMIN: usize = 6;
pub const VSWTC: usize = 7;
pub const VSTART: usize = 8;
pub const VSTOP: usize = 9;
pub const VSUSP: usize = 10;
pub const VEOL: usize = 11;
pub const VREPRINT: usize = 12;
pub const VDISCARD: usize = 13;
pub const VWERASE: usize = 14;
pub const VLNEXT: usize = 15;
pub const VEOL2: usize = 16;

pub const IGNBRK: u32 = 0o000001;
pub const BRKINT: u32 = 0o000002;
pub const IGNPAR: u32 = 0o000004;
pub const PARMRK: u32 = 0o000010;
pub const INPCK: u32 = 0o000020;
pub const ISTRIP: u32 = 0o000040;
pub const INLCR: u32 = 0o000100;
pub const IGNCR: u32 = 0o000200;
pub const ICRNL: u32 = 0o000400;
pub const IUCLC: u32 = 0o001000;
pub const IXON: u32 = 0o002000;
pub const IXANY: u32 = 0o004000;
pub const IXOFF: u32 = 0o010000;
pub const IMAXBEL: u32 = 0o020000;
pub const IUTF8: u32 = 0o040000;

pub const OPOST: u32 = 0o000001;
pub const OLCUC: u32 = 0o000002;
pub const ONLCR: u32 = 0o000004;
pub const OCRNL: u32 = 0o000010;
pub const ONOCR: u32 = 0o000020;
pub const ONLRET: u32 = 0o000040;

pub const CSIZE: u32 = 0o000060;
pub const CS5: u32 = 0o000000;
pub const CS6: u32 = 0o000020;
pub const CS7: u32 = 0o000040;
pub const CS8: u32 = 0o000060;
pub const CSTOPB: u32 = 0o000100;
pub const CREAD: u32 = 0o000200;
pub const PARENB: u32 = 0o000400;
pub const PARODD: u32 = 0o001000;
pub const HUPCL: u32 = 0o002000;
pub const CLOCAL: u32 = 0o004000;

pub const ISIG: u32 = 0o000001;
pub const ICANON: u32 = 0o000002;
pub const XCASE: u32 = 0o000004;
pub const ECHO: u32 = 0o000010;
pub const ECHOE: u32 = 0o000020;
pub const ECHOK: u32 = 0o000040;
pub const ECHONL: u32 = 0o000100;
pub const NOFLSH: u32 = 0o000200;
pub const TOSTOP: u32 = 0o000400;
pub const ECHOCTL: u32 = 0o001000;
pub const ECHOPRT: u32 = 0o002000;
pub const ECHOKE: u32 = 0o004000;
pub const FLUSHO: u32 = 0o010000;
pub const PENDIN: u32 = 0o040000;
pub const IEXTEN: u32 = 0o100000;
pub const EXTPROC: u32 = 0o200000;

const TCGETS: u32 = 0x5401;
const TCSETS: u32 = 0x5402;
const TCSETSW: u32 = 0x5403;
const TCSETSF: u32 = 0x5404;
const TCFLSH: u32 = 0x540B;
const TIOCEXCL: u32 = 0x540C;
const TIOCNXCL: u32 = 0x540D;
const TIOCSCTTY: u32 = 0x540E;
const TIOCGPGRP: u32 = 0x540F;
const TIOCSPGRP: u32 = 0x5410;
const TIOCOUTQ: u32 = 0x5411;
const TIOCSTI: u32 = 0x5412;
const TIOCGWINSZ: u32 = 0x5413;
const TIOCSWINSZ: u32 = 0x5414;
const FIONREAD: u32 = 0x541B;

/// Значение `O_NOCTTY` в Linux i386 ABI.
pub const O_NOCTTY: u32 = 0o000400;

const INPUT_CAPACITY: usize = 1024;
const CANON_CAPACITY: usize = 1024;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Termios {
    pub iflag: u32,
    pub oflag: u32,
    pub cflag: u32,
    pub lflag: u32,
    pub line: u8,
    pub cc: [u8; NCCS],
}

impl Termios {
    const fn sane() -> Self {
        let mut cc = [0u8; NCCS];
        cc[VINTR] = 3;
        cc[VQUIT] = 28;
        cc[VERASE] = 127;
        cc[VKILL] = 21;
        cc[VEOF] = 4;
        cc[VTIME] = 0;
        cc[VMIN] = 1;
        cc[VSWTC] = 0;
        cc[VSTART] = 17;
        cc[VSTOP] = 19;
        cc[VSUSP] = 26;
        cc[VEOL] = 0;
        cc[VREPRINT] = 18;
        cc[VDISCARD] = 31;
        cc[VWERASE] = 23;
        cc[VLNEXT] = 22;
        cc[VEOL2] = 0;

        Self {
            iflag: ICRNL | IXON,
            oflag: OPOST | ONLCR,
            cflag: 0o000017 | CS8 | CREAD | HUPCL,
            lflag: ISIG
                | ICANON
                | ECHO
                | ECHOE
                | ECHOK
                | ECHOCTL
                | ECHOKE
                | IEXTEN,
            line: 0,
            cc,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Winsize {
    pub rows: u16,
    pub cols: u16,
    pub xpixel: u16,
    pub ypixel: u16,
}

impl Winsize {
    const fn new() -> Self {
        Self {
            rows: 0,
            cols: 0,
            xpixel: 0,
            ypixel: 0,
        }
    }
}

static mut TERMIOS: Termios = Termios::sane();
static mut WINSIZE: Winsize = Winsize::new();
static mut SESSION: u32 = process::KERNEL_PID;
static mut FOREGROUND: u32 = process::KERNEL_PID;

/// Готовые к чтению байты (завершённые канонические строки или байты
/// неканонического режима).
static mut READY: [u8; INPUT_CAPACITY] = [0; INPUT_CAPACITY];
static mut READY_HEAD: usize = 0;
static mut READY_LEN: usize = 0;

/// Текущая редактируемая строка в каноническом режиме.
static mut CANON: [u8; CANON_CAPACITY] = [0; CANON_CAPACITY];
static mut CANON_LEN: usize = 0;

/// Был введён `VEOF` на пустой строке.
static mut EOF_PENDING: bool = false;
/// Следующий байт введён после `VLNEXT`.
static mut QUOTED: bool = false;

fn termios() -> Termios {
    unsafe { TERMIOS }
}

fn set_termios(value: Termios) {
    unsafe {
        TERMIOS = value;
    }
}

fn foreground_pgrp() -> u32 {
    unsafe { FOREGROUND }
}

fn session() -> u32 {
    unsafe { SESSION }
}

/// Есть ли у текущего процесса управляющий терминал.
pub fn has_controlling_terminal() -> bool {
    process::getsid(0) as u32 == session()
}

/// Публичный идентификатор foreground-группы (для тестов и ioctl).
pub fn current_foreground() -> u32 {
    foreground_pgrp()
}

/// Меняет foreground-группу терминала и возвращает прежнюю.
///
/// Используется ядром для сеанса интерактивной программы в пользовательском
/// pdesk, чтобы управляющие символы терминала (Ctrl+C) адресовались только
/// этой программе, а не группе оболочки.
pub fn set_foreground_pgrp(pgrp: u32) -> u32 {
    unsafe {
        let previous = FOREGROUND;
        FOREGROUND = pgrp;
        previous
    }
}

fn current_pgrp() -> u32 {
    process::current_pgrp().max(0) as u32
}

fn ready_push(byte: u8) {
    unsafe {
        if READY_LEN >= INPUT_CAPACITY {
            return;
        }

        let tail = (READY_HEAD + READY_LEN) % INPUT_CAPACITY;
        READY[tail] = byte;
        READY_LEN += 1;
    }
}

fn ready_push_slice(bytes: &[u8]) {
    for &byte in bytes {
        ready_push(byte);
    }
}

fn ready_pop(pointer: u32, count: usize) -> i32 {
    if !usercopy::access(pointer, count, true) {
        return -errno::EFAULT;
    }

    let output = unsafe {
        core::slice::from_raw_parts_mut(pointer as *mut u8, count)
    };

    let mut written = 0usize;

    unsafe {
        while written < count && READY_LEN > 0 {
            output[written] = READY[READY_HEAD];
            written += 1;
            READY_HEAD = (READY_HEAD + 1) % INPUT_CAPACITY;
            READY_LEN -= 1;
        }
    }

    written as i32
}

fn flush_input() {
    unsafe {
        READY_HEAD = 0;
        READY_LEN = 0;
        CANON_LEN = 0;
        EOF_PENDING = false;
        QUOTED = false;
    }
}

fn flush_output() {
    // Вывод синхронный: отдельной очереди нет.
}

/// Выводит байты с учётом `OPOST`.
fn output_processed(bytes: &[u8]) {
    let state = termios();

    if state.oflag & OPOST == 0 {
        exec::write_kernel_output(bytes);
        return;
    }

    let mut buffer = [0u8; 256];
    let mut length = 0usize;

    let flush = |buffer: &[u8]| {
        if !buffer.is_empty() {
            exec::write_kernel_output(buffer);
        }
    };

    for &byte in bytes {
        let bytes = [byte];
        let slice: &[u8] = match byte {
            b'\n' if state.oflag & ONLCR != 0 => b"\r\n",
            b'\r' if state.oflag & OCRNL != 0 => b"\n",
            _ => &bytes,
        };

        for &value in slice {
            if length == buffer.len() {
                flush(&buffer[..length]);
                length = 0;
            }

            buffer[length] = value;
            length += 1;
        }
    }

    flush(&buffer[..length]);
}

/// Эхо одного введённого байта.
fn echo_input(byte: u8) {
    let state = termios();

    if state.lflag & ECHO == 0 {
        return;
    }

    if byte == b'\n' {
        output_processed(b"\n");
        return;
    }

    if state.lflag & ECHOCTL != 0 {
        if byte == 0x7f {
            output_processed(b"^?");
            return;
        }

        if byte < 0x20 && byte != b'\t' {
            let visible = byte ^ 0x40;
            output_processed(&[b'^', visible]);
            return;
        }
    }

    output_processed(&[byte]);
}

fn echo_erase() {
    let state = termios();

    if state.lflag & ECHO == 0 {
        return;
    }

    if state.lflag & ECHOE != 0 {
        output_processed(b"\x08 \x08");
    } else if state.lflag & ECHO != 0 {
        output_processed(&[state.cc[VERASE]]);
    }
}

fn echo_newline() {
    let state = termios();

    if state.lflag & (ECHO | ECHONL) != 0 {
        output_processed(b"\n");
    }
}

fn append_canon(byte: u8) {
    unsafe {
        if CANON_LEN < CANON_CAPACITY {
            CANON[CANON_LEN] = byte;
            CANON_LEN += 1;
        }
    }
}

fn commit_canon() {
    unsafe {
        let line = core::slice::from_raw_parts(core::ptr::addr_of!(CANON) as *const u8, CANON_LEN);
        ready_push_slice(line);
        CANON_LEN = 0;
    }
}

fn erase_canon() -> bool {
    unsafe {
        if CANON_LEN == 0 {
            return false;
        }

        CANON_LEN -= 1;
        true
    }
}

fn erase_word_canon() -> bool {
    unsafe {
        if CANON_LEN == 0 {
            return false;
        }

        while CANON_LEN > 0
            && (CANON[CANON_LEN - 1] == b' '
                || CANON[CANON_LEN - 1] == b'\t')
        {
            CANON_LEN -= 1;
        }

        while CANON_LEN > 0
            && CANON[CANON_LEN - 1] != b' '
            && CANON[CANON_LEN - 1] != b'\t'
        {
            CANON_LEN -= 1;
        }

        true
    }
}

fn echo_canon_line() {
    let state = termios();

    if state.lflag & ECHO == 0 {
        return;
    }

    unsafe {
        let line = core::slice::from_raw_parts(core::ptr::addr_of!(CANON) as *const u8, CANON_LEN);

        for &byte in line {
            echo_input(byte);
        }
    }
}

fn send_foreground(signal: u32) {
    let group = foreground_pgrp();

    if group != 0 {
        signals::send_group_signal(group, signal);
    }
}

/// Обрабатывает сигнальные символы терминала. Возвращает `true`, если
/// байт был специальным и не должен попадать в поток ввода.
fn handle_signal_char(byte: u8) -> bool {
    let state = termios();

    if state.lflag & ISIG == 0 {
        return false;
    }

    let signal = if state.cc[VINTR] != 0 && byte == state.cc[VINTR] {
        signals::SIGINT
    } else if state.cc[VQUIT] != 0 && byte == state.cc[VQUIT] {
        signals::SIGQUIT
    } else if state.cc[VSUSP] != 0 && byte == state.cc[VSUSP] {
        signals::SIGTSTP
    } else {
        return false;
    };

    if state.lflag & ECHOCTL != 0 {
        output_processed(&[b'^', byte ^ 0x40]);
    }

    if state.lflag & NOFLSH == 0 {
        flush_input();
    }

    send_foreground(signal);
    true
}

fn canonical_input(byte: u8) {
    let state = termios();

    if state.lflag & IEXTEN != 0 && state.cc[VLNEXT] != 0 && byte == state.cc[VLNEXT] {
        unsafe {
            QUOTED = true;
        }
        if state.lflag & ECHOCTL != 0 {
            output_processed(b"^");
        }
        return;
    }

    if state.cc[VERASE] != 0 && byte == state.cc[VERASE] {
        if erase_canon() {
            echo_erase();
        }
        return;
    }

    if state.cc[VKILL] != 0 && byte == state.cc[VKILL] {
        unsafe {
            CANON_LEN = 0;
        }
        if state.lflag & (ECHOK | ECHOE) != 0 {
            echo_newline();
        }
        return;
    }

    if state.lflag & IEXTEN != 0 {
        if state.cc[VWERASE] != 0 && byte == state.cc[VWERASE] {
            if erase_word_canon() {
                echo_newline();
            }
            return;
        }

        if state.cc[VREPRINT] != 0 && byte == state.cc[VREPRINT] {
            echo_newline();
            echo_canon_line();
            return;
        }
    }

    if state.cc[VEOF] != 0 && byte == state.cc[VEOF] {
        if unsafe { CANON_LEN } > 0 {
            commit_canon();
        } else {
            unsafe {
                EOF_PENDING = true;
            }
        }
        return;
    }

    if byte == b'\n' {
        append_canon(byte);
        commit_canon();
        echo_newline();
        return;
    }

    if state.cc[VEOL] != 0 && byte == state.cc[VEOL] {
        append_canon(byte);
        commit_canon();
        echo_newline();
        return;
    }

    if state.cc[VEOL2] != 0 && byte == state.cc[VEOL2] {
        append_canon(byte);
        commit_canon();
        echo_newline();
        return;
    }

    append_canon(byte);
    echo_input(byte);
}

fn raw_input(byte: u8) {
    ready_push(byte);
    echo_input(byte);
}

/// Применяет входные флаги (`IGNCR`, `ICRNL`, `INLCR`) и передаёт байт
/// line discipline.
pub(crate) fn feed_byte(mut byte: u8) {
    let state = termios();

    unsafe {
        if QUOTED {
            QUOTED = false;
            if state.lflag & ICANON != 0 {
                append_canon(byte);
            } else {
                ready_push(byte);
            }
            echo_input(byte);
            return;
        }
    }

    if state.iflag & ISTRIP != 0 {
        byte &= 0x7f;
    }

    if byte == b'\r' {
        if state.iflag & IGNCR != 0 {
            return;
        }
        if state.iflag & ICRNL != 0 {
            byte = b'\n';
        }
    } else if byte == b'\n' && state.iflag & INLCR != 0 {
        byte = b'\r';
    }

    unsafe {
        if EOF_PENDING && byte != 0 {
            // После EOF новые данные относятся уже к следующему чтению.
            EOF_PENDING = false;
        }
    }

    if handle_signal_char(byte) {
        return;
    }

    if state.lflag & ICANON != 0 {
        canonical_input(byte);
    } else {
        raw_input(byte);
    }
}

pub(crate) fn key_to_bytes(key: keyboard::Key) -> ([u8; 8], usize) {
    use keyboard::Key;

    let mut bytes = [0u8; 8];

    match key {
        Key::Character(byte) => {
            bytes[0] = byte;
            (bytes, 1)
        }
        Key::Enter => {
            bytes[0] = b'\r';
            (bytes, 1)
        }
        Key::Backspace => {
            bytes[0] = 0x7f;
            (bytes, 1)
        }
        Key::Tab => {
            bytes[0] = b'\t';
            (bytes, 1)
        }
        Key::Escape => {
            bytes[0] = 27;
            (bytes, 1)
        }
        Key::Control(letter) => {
            bytes[0] = if letter.is_ascii_lowercase() {
                letter - b'a' + 1
            } else {
                letter
            };
            (bytes, 1)
        }
        Key::Delete => {
            bytes[..4].copy_from_slice(b"\x1b[3~");
            (bytes, 4)
        }
        Key::ArrowUp => {
            bytes[..3].copy_from_slice(b"\x1b[A");
            (bytes, 3)
        }
        Key::ArrowDown => {
            bytes[..3].copy_from_slice(b"\x1b[B");
            (bytes, 3)
        }
        Key::ArrowRight => {
            bytes[..3].copy_from_slice(b"\x1b[C");
            (bytes, 3)
        }
        Key::ArrowLeft => {
            bytes[..3].copy_from_slice(b"\x1b[D");
            (bytes, 3)
        }
        Key::Home => {
            bytes[..3].copy_from_slice(b"\x1b[H");
            (bytes, 3)
        }
        Key::End => {
            bytes[..3].copy_from_slice(b"\x1b[F");
            (bytes, 3)
        }
        Key::PageUp => {
            bytes[..4].copy_from_slice(b"\x1b[5~");
            (bytes, 4)
        }
        Key::PageDown => {
            bytes[..4].copy_from_slice(b"\x1b[6~");
            (bytes, 4)
        }
        Key::LayoutChanged | Key::PrintScreen | Key::None => (bytes, 0),
    }
}

/// Есть ли в line discipline готовые для чтения байты или EOF.
pub fn input_ready() -> bool {
    unsafe { READY_LEN > 0 || EOF_PENDING }
}

/// Забирает накопившиеся события клавиатуры в очередь терминала.
pub fn poll_input() {
    // В сеансе пользовательского pdesk клавиатуру забирает сама
    // оболочка через хост-вызов и передаёт сюда через `feed_key`.
    if crate::pterm::userspace_session_active() {
        return;
    }

    loop {
        // Во время интерактивного сеанса в pterm рабочий стол должен
        // оставаться живым: этот шаг обслуживает мышь и перерисовку, а
        // клавиатуру оставляет терминалу, пока фокус на окне pterm.
        crate::pterm::pump_desktop_events();

        if !crate::pterm::keyboard_for_terminal() {
            return;
        }

        let key = keyboard::read_key();

        if let keyboard::Key::None = key {
            return;
        }

        let (bytes, length) = key_to_bytes(key);

        for &byte in &bytes[..length] {
            feed_byte(byte);
        }

        if length == 0 {
            // LayoutChanged/PrintScreen не завершают опрос: за ними в
            // контроллере может уже стоять обычная клавиша.
            continue;
        }
    }
}

/// Проверяет, можно ли текущему процессу работать с терминалом.
///
/// `signal` — `SIGTTIN` для чтения или `SIGTTOU` для записи/смены
/// `termios`. Возвращает `0`, если операцию можно продолжать, или
/// отрицательный errno.
fn foreground_gate(signal: u32, block_means_error: bool) -> i32 {
    loop {
        if current_pgrp() == foreground_pgrp() {
            return 0;
        }

        if signals::current_signal_blocked(signal)
            || signals::current_signal_ignored(signal)
        {
            return if block_means_error {
                -errno::EIO
            } else {
                0
            };
        }

        if signals::current_signal_default_stop(signal) {
            process::stop_current(signal);

            // Если во время остановки пришёл обрабатываемый сигнал
            // (включая SIGKILL), системный вызов прерывается, чтобы он
            // был доставлен при возврате в user mode.
            if signals::interrupted() {
                return -errno::EINTR;
            }

            // После SIGCONT проверяем группу снова: если она всё ещё
            // фоновая, операция снова останавливает процесс.
            continue;
        }

        signals::send_group_signal(current_pgrp(), signal);
        return -errno::EINTR;
    }
}

fn wait_slice() {
    if !crate::pterm::userspace_session_active() {
        crate::pterm::pump_desktop_events();
    }

    process::yield_now();
    unsafe {
        core::arch::asm!("pause", options(nomem, nostack, preserves_flags));
    }
}

/// `read` со стандартного терминала.
pub fn read(pointer: u32, count: u32, nonblock: bool) -> i32 {
    if count == 0 {
        return 0;
    }

    if pointer == 0 || !usercopy::access(pointer, count as usize, true) {
        return -errno::EFAULT;
    }

    let count = count as usize;

    let gate = foreground_gate(signals::SIGTTIN, true);

    if gate < 0 {
        return gate;
    }

    let state = termios();

    if state.lflag & ICANON != 0 {
        return read_canonical(pointer, count, nonblock);
    }

    read_raw(pointer, count, nonblock)
}

fn read_canonical(pointer: u32, count: usize, nonblock: bool) -> i32 {
    loop {
        if unsafe { READY_LEN } > 0 {
            let available = unsafe { READY_LEN }.min(count);
            return ready_pop(pointer, available);
        }

        if unsafe { EOF_PENDING } {
            unsafe {
                EOF_PENDING = false;
            }
            return 0;
        }

        let gate = foreground_gate(signals::SIGTTIN, true);

        if gate < 0 {
            return gate;
        }

        if signals::interrupted() {
            return -errno::EINTR;
        }

        poll_input();

        if unsafe { READY_LEN } > 0 || unsafe { EOF_PENDING } {
            continue;
        }

        if nonblock {
            return -errno::EAGAIN;
        }

        wait_slice();
    }
}

fn read_raw(pointer: u32, count: usize, nonblock: bool) -> i32 {
    let state = termios();
    let vmin = state.cc[VMIN] as usize;
    let vtime = state.cc[VTIME] as u32;

    if nonblock {
        poll_input();
        if unsafe { READY_LEN } == 0 {
            return -errno::EAGAIN;
        }
        let available = unsafe { READY_LEN }.min(count);
        return ready_pop(pointer, available);
    }

    // VMIN=0, VTIME=0 — неблокирующее чтение.
    if vmin == 0 && vtime == 0 {
        if unsafe { READY_LEN } == 0 {
            return 0;
        }
        let available = unsafe { READY_LEN }.min(count);
        return ready_pop(pointer, available);
    }

    // VMIN=0, VTIME>0: таймер начинается сразу при вызове read.
    if vmin == 0 {
        let deadline = timer::deadline_millis(vtime.saturating_mul(100));

        loop {
            let gate = foreground_gate(signals::SIGTTIN, true);

            if gate < 0 {
                return gate;
            }

            if signals::interrupted() {
                return -errno::EINTR;
            }

            if unsafe { READY_LEN } > 0 {
                let available = unsafe { READY_LEN }.min(count);
                return ready_pop(pointer, available);
            }

            if timer::expired(deadline) {
                return 0;
            }

            poll_input();
            wait_slice();
        }
    }

    let wanted = vmin.min(count);
    let mut deadline = 0u64;
    let mut last_available = 0usize;

    loop {
        let gate = foreground_gate(signals::SIGTTIN, true);

        if gate < 0 {
            return gate;
        }

        if signals::interrupted() {
            return -errno::EINTR;
        }

        let available = unsafe { READY_LEN };

        if available >= wanted {
            let take = available.min(count);
            return ready_pop(pointer, take);
        }

        if available > 0 && available != last_available {
            // Таймер межбайтовой задержки запускается с первым байтом
            // и перезапускается при поступлении новых байтов.
            if vtime > 0 {
                deadline = timer::deadline_millis(vtime.saturating_mul(100));
            }
        }
        last_available = available;

        if deadline != 0 && timer::expired(deadline) {
            let take = unsafe { READY_LEN }.min(count);

            if take > 0 {
                return ready_pop(pointer, take);
            }
        }

        poll_input();
        wait_slice();
    }
}

/// `write` на стандартный терминал.
pub fn write(pointer: u32, count: u32) -> i32 {
    if count == 0 {
        return 0;
    }

    if pointer == 0 || !usercopy::access(pointer, count as usize, false) {
        return -errno::EFAULT;
    }

    let state = termios();

    if state.lflag & TOSTOP != 0 {
        let gate = foreground_gate(signals::SIGTTOU, false);

        if gate < 0 {
            return gate;
        }
    }

    let count = count as usize;
    let mut written = 0usize;
    let mut buffer = [0u8; 256];

    while written < count {
        let take = (count - written).min(buffer.len());
        let source = pointer
            .wrapping_add(written as u32);
        let destination = &mut buffer[..take];

        if !usercopy::copy_from_user(destination, source) {
            return if written > 0 {
                written as i32
            } else {
                -errno::EFAULT
            };
        }

        output_processed(destination);
        written += take;
    }

    written as i32
}

/// Открытие `/dev/tty` и `/dev/console`. `None` означает, что путь не
/// относится к терминалу.
pub fn open_path(path: &[u8], flags: u32) -> Option<i32> {
    if path == b"/dev/tty" {
        if !has_controlling_terminal() {
            return Some(-errno::ENXIO);
        }
        return Some(0);
    }

    if path == b"/dev/console" {
        if flags & O_NOCTTY == 0 && !has_controlling_terminal() {
            let _ = acquire_controlling_terminal();
        }
        return Some(0);
    }

    None
}

fn acquire_controlling_terminal() -> i32 {
    let pid = process::current_pid();
    let current_session = process::getsid(0) as u32;

    if current_session == session() {
        return 0;
    }

    if current_session != pid {
        return -errno::EPERM;
    }

    if session() != 0
        && session() != process::KERNEL_PID
        && process::current_credentials().euid != 0
    {
        return -errno::EPERM;
    }

    unsafe {
        SESSION = current_session;
        FOREGROUND = process::current_pgrp().max(0) as u32;
    }

    0
}

fn flush_selected(argument: u32) -> i32 {
    match argument {
        0 => {
            flush_input();
            0
        }
        1 => {
            flush_output();
            0
        }
        2 => {
            flush_input();
            flush_output();
            0
        }
        _ => -errno::EINVAL,
    }
}

fn read_termios(pointer: u32) -> i32 {
    let size = core::mem::size_of::<Termios>();
    let state = termios();
    let bytes = unsafe {
        core::slice::from_raw_parts(
            &state as *const Termios as *const u8,
            size,
        )
    };

    if usercopy::copy_to_user(pointer, bytes) {
        0
    } else {
        -errno::EFAULT
    }
}

fn write_termios(pointer: u32, flush: bool) -> i32 {
    let size = core::mem::size_of::<Termios>();
    let mut bytes = [0u8; 36];

    if size > bytes.len() || !usercopy::copy_from_user(&mut bytes[..size], pointer) {
        return -errno::EFAULT;
    }

    let gate = foreground_gate(signals::SIGTTOU, false);

    if gate < 0 {
        return gate;
    }

    if flush {
        flush_input();
    }

    let state = unsafe { &*(bytes.as_ptr() as *const Termios) };
    set_termios(*state);
    0
}

fn read_winsize(pointer: u32) -> i32 {
    let mut size = unsafe { WINSIZE };

    if size.rows == 0 || size.cols == 0 {
        let rows = crate::vga::height().max(1) as u16;
        let cols = crate::vga::width().max(1) as u16;
        size.rows = rows;
        size.cols = cols;
        unsafe {
            WINSIZE.rows = rows;
            WINSIZE.cols = cols;
        }
    }

    let bytes = unsafe {
        core::slice::from_raw_parts(
            &size as *const Winsize as *const u8,
            core::mem::size_of::<Winsize>(),
        )
    };

    if usercopy::copy_to_user(pointer, bytes) {
        0
    } else {
        -errno::EFAULT
    }
}

fn write_winsize(pointer: u32) -> i32 {
    let size = core::mem::size_of::<Winsize>();
    let mut bytes = [0u8; 8];

    if !usercopy::copy_from_user(&mut bytes[..size], pointer) {
        return -errno::EFAULT;
    }

    let new_size = unsafe { &*(bytes.as_ptr() as *const Winsize) };
    let changed = unsafe {
        let old = WINSIZE;
        WINSIZE = *new_size;
        old.rows != new_size.rows || old.cols != new_size.cols
    };

    if changed {
        send_foreground(signals::SIGWINCH);
    }

    0
}

/// `ioctl` для консольного дескриптора.
pub fn ioctl(request: u32, argument: u32) -> i32 {
    match request {
        TCGETS => read_termios(argument),
        TCSETS | TCSETSW => write_termios(argument, false),
        TCSETSF => write_termios(argument, true),
        TCFLSH => flush_selected(argument),
        TIOCEXCL | TIOCNXCL => 0,
        TIOCSCTTY => acquire_controlling_terminal(),
        TIOCGPGRP => {
            if !has_controlling_terminal() {
                return -errno::ENOTTY;
            }
            if usercopy::write_u32(argument, foreground_pgrp()) {
                0
            } else {
                -errno::EFAULT
            }
        }
        TIOCSPGRP => {
            if !has_controlling_terminal() {
                return -errno::ENOTTY;
            }

            let Some(group) = usercopy::read_u32(argument) else {
                return -errno::EFAULT;
            };

            if group == 0 || group != foreground_pgrp()
                && !signals::group_exists_in_session(group, session())
            {
                return -errno::EPERM;
            }

            let gate = foreground_gate(signals::SIGTTOU, false);

            if gate < 0 {
                return gate;
            }

            unsafe {
                FOREGROUND = group;
            }
            0
        }
        TIOCOUTQ | FIONREAD => {
            let available = if request == FIONREAD {
                unsafe { READY_LEN as u32 }
            } else {
                0
            };

            if usercopy::write_u32(argument, available) {
                0
            } else {
                -errno::EFAULT
            }
        }
        TIOCGWINSZ => read_winsize(argument),
        TIOCSWINSZ => write_winsize(argument),
        TIOCSTI => {
            if !has_controlling_terminal() {
                return -errno::ENOTTY;
            }

            let byte = argument as u8;
            poll_input();
            feed_byte(byte);
            0
        }
        _ => -errno::ENOTTY,
    }
}

/// Освобождает терминал при завершении лидера сессии и уведомляет
/// foreground-группу сигналами `SIGHUP` и `SIGCONT`.
pub fn on_session_leader_exit(leader_session: u32) {
    let foreground = unsafe {
        if SESSION != leader_session {
            return;
        }

        let foreground = FOREGROUND;
        SESSION = 0;
        FOREGROUND = 0;
        foreground
    };

    if foreground != 0 {
        signals::send_group_signal(foreground, signals::SIGHUP);
        signals::send_group_signal(foreground, signals::SIGCONT);
    }
}

/// Сбрасывает терминал при загрузке (используется только ядром).
pub fn init() {
    set_termios(Termios::sane());
    unsafe {
        WINSIZE = Winsize::new();
        SESSION = process::KERNEL_PID;
        FOREGROUND = process::KERNEL_PID;
    }
    flush_input();
    flush_output();
}
