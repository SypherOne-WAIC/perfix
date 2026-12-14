// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Минимальная интеграция pdesk на amd64.
//!
//! Пока реализована графическая часть: рабочий стол, окна, док, мышь и
//! клавиатура. Команды оболочки внутри pterm и файловые операции
//! появятся после порта shell/exec; до этого pterm сообщает, что
//! консоль ещё не подключена.

use crate::{console, gfx, keyboard, mouse, rtc, timer};

struct Platform;

fn copy_prompt(out: &mut [u8]) -> usize {
    let mut buffer = [0u8; 80];
    let length = crate::shell::prompt_text(&mut buffer);
    copy_text(&buffer[..length], out)
}

fn copy_text(text: &[u8], out: &mut [u8]) -> usize {
    let length = text.len().min(out.len());
    out[..length].copy_from_slice(&text[..length]);
    length
}

/// Заглушка команды оболочки внутри pterm.
fn stubbed_command(output: &mut [u8], prompt: &mut [u8]) -> pdesk::CommandResult {
    let message = b"the amd64 shell is not connected to pdesk yet\n";
    let length = copy_text(message, output);
    let prompt_length = copy_prompt(prompt);

    pdesk::CommandResult {
        length,
        prompt_length,
        fullscreen: false,
    }
}

static mut SESSION_TERMINAL: *mut pdesk::terminal::Terminal = core::ptr::null_mut();
static mut SESSION_AREA: pdesk::window::Rect = pdesk::window::Rect {
    x: 0,
    y: 0,
    width: 0,
    height: 0,
};

static mut STREAM_BUFFER: [u8; 64] = [0; 64];
static mut STREAM_LENGTH: usize = 0;
static mut STREAM_LAST_PAINT: u64 = 0;

fn paint_terminal_session(
    terminal: &pdesk::terminal::Terminal,
    area: pdesk::window::Rect,
) {
    let mut platform = Platform;
    terminal.session_paint(&mut platform, area);
    pdesk::Platform::present(&mut platform);
}

fn stream_write(bytes: &[u8]) {
    unsafe {
        for &byte in bytes {
            if STREAM_LENGTH < 64 {
                STREAM_BUFFER[STREAM_LENGTH] = byte;
                STREAM_LENGTH += 1;
            }

            // Эхо набранных символов должно появляться сразу, а не
            // только после Enter; при потоковом выводе кадры всё же
            // ограничиваем по времени TSC (~15 мс).
            let now = core::arch::x86_64::_rdtsc();
            let elapsed = now.wrapping_sub(STREAM_LAST_PAINT);
            let flush = byte == b'\n'
                || byte == b'>'
                || STREAM_LENGTH == 64
                || elapsed > 50_000_000;

            if !flush {
                continue;
            }

            if let Some(terminal) = SESSION_TERMINAL.as_mut() {
                terminal.session_feed(&STREAM_BUFFER[..STREAM_LENGTH]);
                paint_terminal_session(terminal, SESSION_AREA);
            }

            STREAM_LAST_PAINT = now;
            STREAM_LENGTH = 0;
        }
    }
}

impl pdesk::Platform for Platform {
    fn screen_size(&mut self) -> (i32, i32) {
        (gfx::width() as i32, gfx::height() as i32)
    }

    fn locale(&mut self) -> &'static [u8] {
        crate::locale::code()
    }

    fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        gfx::fill_rect(x, y, width, height, color);
    }

    fn draw_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        gfx::draw_rect(x, y, width, height, color);
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &[u8], foreground: u32, background: u32) {
        gfx::draw_text(x, y, text, foreground, background);
    }

    fn read_pixel(&mut self, x: i32, y: i32) -> u32 {
        gfx::get_pixel(x, y)
    }

    fn write_pixel(&mut self, x: i32, y: i32, color: u32) {
        gfx::put_pixel(x, y, color);
    }

    fn read_rect(&mut self, x: i32, y: i32, width: i32, height: i32, out: &mut [u32]) {
        gfx::read_rect(x, y, width, height, out);
    }

    fn write_rect(&mut self, x: i32, y: i32, width: i32, height: i32, data: &[u32]) {
        gfx::write_rect(x, y, width, height, data);
    }

    fn present(&mut self) {
        gfx::present();
    }

    fn is_interactive_command(&mut self, command: &[u8]) -> bool {
        crate::shell::is_program_command(command)
    }

    fn run_interactive(
        &mut self,
        command: &[u8],
        terminal: &mut pdesk::terminal::Terminal,
        area: pdesk::window::Rect,
    ) -> pdesk::CommandResult {
        unsafe {
            SESSION_TERMINAL = terminal as *mut pdesk::terminal::Terminal;
            SESSION_AREA = area;
            STREAM_LENGTH = 0;
            STREAM_LAST_PAINT = 0;
        }

        terminal.begin_session();
        paint_terminal_session(terminal, area);

        crate::console::set_stream(Some(stream_write));
        crate::console::set_suppressed(true);
        let found = crate::shell::run_program(command, 0);
        crate::console::set_suppressed(false);
        crate::console::set_stream(None);

        if !found {
            terminal.session_feed(b"exec: program not found\n");
        }

        terminal.end_session();

        unsafe {
            SESSION_TERMINAL = core::ptr::null_mut();
            STREAM_LENGTH = 0;
        }

        pdesk::CommandResult::default()
    }

    fn read_key(&mut self) -> Option<pdesk::Key> {
        loop {
            match keyboard::read_key() {
                keyboard::Key::None => return None,
                keyboard::Key::Character(ch) => return Some(pdesk::Key::Char(ch)),
                keyboard::Key::Enter => return Some(pdesk::Key::Enter),
                keyboard::Key::Backspace => return Some(pdesk::Key::Backspace),
                keyboard::Key::Tab => return Some(pdesk::Key::Tab),
                keyboard::Key::Escape => return Some(pdesk::Key::Escape),
                keyboard::Key::Delete => return Some(pdesk::Key::Delete),
                keyboard::Key::Home => return Some(pdesk::Key::Home),
                keyboard::Key::End => return Some(pdesk::Key::End),
                keyboard::Key::ArrowUp => return Some(pdesk::Key::ArrowUp),
                keyboard::Key::ArrowDown => return Some(pdesk::Key::ArrowDown),
                keyboard::Key::ArrowLeft => return Some(pdesk::Key::ArrowLeft),
                keyboard::Key::ArrowRight => return Some(pdesk::Key::ArrowRight),
                keyboard::Key::PageUp => return Some(pdesk::Key::PageUp),
                keyboard::Key::PageDown => return Some(pdesk::Key::PageDown),
                keyboard::Key::Control(ch) => return Some(pdesk::Key::Control(ch)),
                keyboard::Key::LayoutChanged => return Some(pdesk::Key::LayoutChanged),
                keyboard::Key::PrintScreen => return Some(pdesk::Key::Screenshot),
            }
        }
    }

    fn mouse(&mut self) -> pdesk::Mouse {
        mouse::poll();
        let (x, y, buttons) = mouse::state();

        pdesk::Mouse { x, y, buttons }
    }

    fn idle(&mut self) {
        crate::net::poll();
    }

    fn prompt(&mut self, out: &mut [u8]) -> usize {
        copy_prompt(out)
    }

    fn run_command(
        &mut self,
        command: &[u8],
        output: &mut [u8],
        prompt: &mut [u8],
    ) -> pdesk::CommandResult {
        console::begin_capture(output);
        let mut row = 0usize;
        crate::shell::execute(command, &mut row);
        let length = console::end_capture();
        let prompt_length = copy_prompt(prompt);

        pdesk::CommandResult {
            length,
            prompt_length,
            fullscreen: false,
        }
    }

    fn super_password_required(&mut self) -> bool {
        crate::auth::login_required()
    }

    fn login_required(&mut self) -> bool {
        crate::auth::login_required()
    }

    fn authenticate(&mut self, login: &[u8], password: &[u8]) -> bool {
        if !crate::auth::authenticate(login, password) {
            return false;
        }

        let home = crate::auth::home();

        if !home.is_empty() {
            crate::shell::set_initial_directory(home);
        }

        true
    }

    fn run_elevated_command(
        &mut self,
        command: &[u8],
        password: &[u8],
        output: &mut [u8],
        prompt: &mut [u8],
    ) -> pdesk::CommandResult {
        let mut result = pdesk::CommandResult::default();
        result.prompt_length = copy_prompt(prompt);

        if command.is_empty() {
            result.length = copy_text(b"usage: elev <command>", output);
            return result;
        }

        // Проверяем пароль суперпользователя и включаем повышенные права
        // ровно на время выполнения команды (как в консольном elev).
        if !crate::auth::authorize_password(password) {
            result.length = copy_text(b"elev: incorrect password", output);
            return result;
        }

        crate::auth::set_elevated(true);
        console::begin_capture(output);
        let mut row = 0usize;
        crate::shell::execute(command, &mut row);
        result.length = console::end_capture();
        crate::auth::set_elevated(false);
        result
    }

    fn browse(&mut self, url: &[u8], out: &mut [u8]) -> Result<usize, &'static [u8]> {
        crate::browser::load(url, out)
    }

    fn fetch_resource(
        &mut self,
        url: &[u8],
        out: &mut [u8],
        allow_truncate: bool,
    ) -> Result<usize, &'static [u8]> {
        let response = crate::http::fetch(url, out, allow_truncate, 15)?;
        finish_http_response(response, out)
    }

    fn submit_resource(
        &mut self,
        url: &[u8],
        body: &[u8],
        out: &mut [u8],
        allow_truncate: bool,
    ) -> Result<usize, &'static [u8]> {
        let response = crate::http::fetch_post(url, body, out, allow_truncate, 15)?;
        finish_http_response(response, out)
    }

    fn tcp_connect(&mut self, host: &[u8], port: u16) -> Result<(), &'static [u8]> {
        if !crate::net::ready() {
            return Err(b"no network device");
        }

        let address = if let Some(address) = crate::net::parse_ipv4(host) {
            address
        } else {
            crate::net::dns::resolve(host)
                .ok_or(b"cannot resolve host" as &'static [u8])?
        };

        if crate::net::tcp::connect(address, port) {
            Ok(())
        } else {
            Err(b"cannot connect")
        }
    }

    fn tcp_send(&mut self, data: &[u8]) -> bool {
        crate::net::tcp::send(data)
    }

    fn tcp_receive(&mut self, out: &mut [u8]) -> usize {
        crate::net::poll();
        crate::net::tcp::read(out)
    }

    fn tcp_peer_closed(&mut self) -> bool {
        crate::net::tcp::peer_closed()
    }

    fn tcp_close(&mut self) {
        crate::net::tcp::close()
    }

    fn tls_connect(
        &mut self,
        host: &[u8],
        port: u16,
        allow_expired: bool,
    ) -> Result<(), &'static [u8]> {
        if !crate::net::ready() {
            return Err(b"no network device");
        }

        let address = if let Some(address) = crate::net::parse_ipv4(host) {
            address
        } else {
            crate::net::dns::resolve(host)
                .ok_or(b"cannot resolve host" as &'static [u8])?
        };

        if !crate::net::tcp::connect(address, port) {
            return Err(b"cannot connect");
        }

        if let Err(message) = crate::tls::connect_with(host, allow_expired) {
            crate::tls::close();
            return Err(message);
        }

        Ok(())
    }

    fn tls_send(&mut self, data: &[u8]) -> bool {
        crate::tls::send(data)
    }

    fn tls_receive(&mut self, out: &mut [u8]) -> usize {
        crate::tls::read_nonblocking(out)
    }

    fn tls_peer_closed(&mut self) -> bool {
        crate::tls::peer_closed()
    }

    fn tls_close(&mut self) {
        crate::tls::close()
    }

    fn list_directory(
        &mut self,
        path: &[u8],
        out: &mut [pdesk::DirEntry],
    ) -> Result<usize, &'static [u8]> {
        crate::fsbridge::list_directory(path, out)
    }

    fn disk_list(&mut self, out: &mut [pdesk::DiskEntry]) -> usize {
        crate::fsbridge::disk_list(out)
    }

    fn create_directory(&mut self, path: &[u8]) -> Result<(), &'static [u8]> {
        crate::fsbridge::create_directory(path)
    }

    fn remove_path(&mut self, path: &[u8]) -> Result<(), &'static [u8]> {
        crate::fsbridge::remove_path(path)
    }

    fn rename_path(
        &mut self,
        source: &[u8],
        destination: &[u8],
    ) -> Result<(), &'static [u8]> {
        crate::fsbridge::rename_path(source, destination)
    }

    fn copy_path(
        &mut self,
        source: &[u8],
        destination: &[u8],
        moving: bool,
    ) -> Result<(), &'static [u8]> {
        crate::fsbridge::copy_path(source, destination, moving)
    }

    fn shutdown(&mut self) -> bool {
        crate::power::shutdown()
    }

    fn reboot(&mut self) -> bool {
        crate::power::reboot();
    }

    fn speaker_tone(&mut self, hz: u32) {
        crate::speaker::set_frequency(hz);
    }

    fn installer_available(&mut self) -> bool {
        crate::installer::available()
    }

    fn system_info(&mut self, out: &mut [u8]) -> usize {
        crate::fetch::summary(out)
    }

    fn allocate_buffer(&mut self, size: usize) -> Option<&'static mut [u8]> {
        if size == 0 {
            return Some(&mut []);
        }

        let address = crate::memory::arena_alloc(size, 16)?;

        Some(unsafe {
            core::slice::from_raw_parts_mut(address as *mut u8, size)
        })
    }

    fn home_dir(&mut self, out: &mut [u8]) -> usize {
        let home = crate::auth::home();
        let home = if home.is_empty() { b"/" as &[u8] } else { home };

        copy_text(home, out)
    }

    fn timezone_minutes(&mut self) -> i32 {
        crate::rtc::timezone_minutes()
    }

    fn timezone_saved(&mut self) -> bool {
        crate::rtc::timezone_loaded()
    }

    fn set_timezone_minutes(&mut self, minutes: i32) -> bool {
        crate::rtc::set_timezone_minutes(minutes);
        crate::rtc::persist_timezone(minutes)
    }

    fn clock(&mut self, out: &mut [u8]) -> usize {
        let Some((year, month, day, hour, minute)) = rtc::now() else {
            return 0;
        };

        let text = format_clock(year, month, day, hour, minute);

        match core::str::from_utf8(&text) {
            Ok(text) => copy_text(text.as_bytes(), out),
            Err(_) => 0,
        }
    }

    fn ticks(&mut self) -> u64 {
        timer::ticks()
    }

    fn ticks_per_second(&mut self) -> u64 {
        timer::frequency()
    }

    fn install_targets(&mut self, out: &mut [pdesk::InstallTarget]) -> usize {
        let mut targets = [crate::installer::InstallTarget::EMPTY; 8];
        let count = crate::installer::targets(&mut targets).min(out.len());

        for (index, target) in targets[..count].iter().enumerate() {
            out[index] = pdesk::InstallTarget {
                number: target.number as u32,
                sectors: target.sectors,
                ext4: target.ext4,
                device: target.device as u32,
                needs_mbr: target.needs_mbr,
            };
        }

        count
    }

    fn create_mbr(&mut self, device: u32) -> Result<(), pdesk::InstallError> {
        crate::installer::create_mbr(device as usize).map_err(convert_install_error)
    }

    fn install_perfix(
        &mut self,
        partition_number: u32,
        format: bool,
        username: &[u8],
        password: &[u8],
        super_password: &[u8],
        timezone_minutes: i32,
        locale: &[u8],
    ) -> Result<(), pdesk::InstallError> {
        let result = crate::installer::install_with_format(
            partition_number as usize,
            format,
            username,
            password,
            super_password,
            timezone_minutes,
            locale,
        );

        if result.is_ok() {
            crate::locale::set_code(locale);
        }

        result.map_err(convert_install_error)
    }

    fn file_size(&mut self, name: &[u8]) -> Result<u64, &'static [u8]> {
        crate::fsbridge::file_size(name)
    }

    fn read_file_range(
        &mut self,
        name: &[u8],
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, &'static [u8]> {
        crate::fsbridge::read_file_range(name, offset, out)
    }

    fn save_text_file(&mut self, path: &[u8], text: &[u8]) -> Result<usize, &'static [u8]> {
        crate::fsbridge::save_file(path, text)
    }

    fn save_binary_file(&mut self, path: &[u8], data: &[u8]) -> Result<usize, &'static [u8]> {
        crate::fsbridge::save_file(path, data)
    }

    fn load_text_file(
        &mut self,
        name: &[u8],
        out: &mut [u8],
        path: &mut [u8],
    ) -> Result<pdesk::LoadedText, &'static [u8]> {
        crate::fsbridge::load_text_file(name, out, path)
    }

    fn launch_program(&mut self, path: &[u8]) -> i32 {
        crate::exec::run_path(path).unwrap_or(-1)
    }
}

fn convert_install_error(error: crate::installer::InstallError) -> pdesk::InstallError {
    use crate::installer::InstallError as From;
    use pdesk::InstallError as To;

    match error {
        From::NoPayload => To::NoPayload,
        From::PartitionNotFound => To::PartitionNotFound,
        From::NotExt4 => To::NotExt4,
        From::NotMbr => To::NotMbr,
        From::NoGap => To::NoGap,
        From::MountFailed => To::MountFailed,
        From::KernelWriteFailed => To::KernelWriteFailed,
        From::BootWriteFailed => To::BootWriteFailed,
        From::CoreWriteFailed => To::CoreWriteFailed,
        From::GrubConfigWriteFailed => To::GrubConfigWriteFailed,
        From::MarkerWriteFailed => To::MarkerWriteFailed,
        From::AccountsWriteFailed => To::AccountsWriteFailed,
        From::SystemFilesWriteFailed => To::SystemFilesWriteFailed,
        From::InvalidCredentials => To::InvalidCredentials,
        From::FormatFailed => To::FormatFailed,
        From::MbrExists => To::MbrExists,
        From::DiskTooSmall => To::DiskTooSmall,
        From::CreateMbrFailed => To::CreateMbrFailed,
    }
}

fn finish_http_response(
    response: crate::http::Response,
    out: &mut [u8],
) -> Result<usize, &'static [u8]> {
    match response.status {
        200..=299 => {}
        401 | 403 => return Err(b"access denied (HTTP 403)"),
        404 => return Err(b"page not found (HTTP 404)"),
        500..=599 => return Err(b"server error (HTTP 5xx)"),
        _ => return Err(b"HTTP request failed"),
    }

    let start = response.body_start;
    let end = response.body_end;
    out.copy_within(start..end, 0);
    Ok(end - start)
}

fn format_clock(year: u32, month: u32, day: u32, hour: u32, minute: u32) -> [u8; 16] {
    let mut out = *b"00:00\n00.00.0000";

    out[0] = b'0' + (hour / 10) as u8;
    out[1] = b'0' + (hour % 10) as u8;
    out[3] = b'0' + (minute / 10) as u8;
    out[4] = b'0' + (minute % 10) as u8;
    out[6] = b'0' + (day / 10) as u8;
    out[7] = b'0' + (day % 10) as u8;
    out[9] = b'0' + (month / 10) as u8;
    out[10] = b'0' + (month % 10) as u8;

    for (index, digit) in [
        (year / 1000) % 10,
        (year / 100) % 10,
        (year / 10) % 10,
        year % 10,
    ]
    .iter()
    .enumerate()
    {
        out[12 + index] = b'0' + *digit as u8;
    }

    out
}

/// Запускает pdesk. Возвращает ошибку, если графика недоступна.
pub fn run() -> Result<(), &'static [u8]> {
    if !gfx::available() {
        return Err(b"gui: no framebuffer (VGA text mode)");
    }

    // Теневой кадр: промежуточные перерисовки не видны, поэтому
    // перетаскивание окон не мерцает (как в i386 0.2.5/0.3.0).
    let bytes = gfx::framebuffer_bytes();

    if let Some(address) = crate::memory::arena_alloc(bytes, 16) {
        let buffer = unsafe {
            core::slice::from_raw_parts_mut(address as *mut u8, bytes)
        };

        gfx::begin_shadow(buffer);
    }

    crate::kprintln!("gui: mouse init");
    mouse::init(gfx::width(), gfx::height());


    // Вывод SDK-программ в stdout не рисуем поверх рабочего стола.
    crate::console::set_suppressed(true);
    let mut platform = Platform;
    let _ = pdesk::run(&mut platform);
    crate::console::set_suppressed(false);
    gfx::end_shadow();

    // После выхода из pdesk возвращаем текстовую консоль.
    console::clear();
    Ok(())
}
