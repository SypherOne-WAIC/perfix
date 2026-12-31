// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Запуск графической оболочки pdesk.
//!
//! pdesk собирается как отдельный crate и работает только через трейт
//! `pdesk::Platform`. Здесь этот трейт реализуется поверх VGA-фреймбуфера,
//! клавиатуры и PS/2-мыши ядра. Вход в оболочку выполняется командой
//! `guinit`; после выхода (Ctrl+Q или `exit` в pterm) управление
//! возвращается консольной оболочке Perfix.

use core::arch::asm;

use crate::{keyboard, mouse, pterm, shell, vga};

/// Реализация платформы pdesk на железе Perfix.
pub(crate) struct KernelPlatform;

impl pdesk::Platform for KernelPlatform {
    fn screen_size(&mut self) -> (i32, i32) {
        (vga::pixel_width() as i32, vga::pixel_height() as i32)
    }

    fn locale(&mut self) -> &'static [u8] {
        crate::locale::code()
    }

    fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        vga::fill_rect(x, y, width, height, color);
    }

    fn draw_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        vga::draw_rect(x, y, width, height, color);
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &[u8], foreground: u32, background: u32) {
        vga::draw_text(x, y, text, foreground, background);
    }

    fn read_pixel(&mut self, x: i32, y: i32) -> u32 {
        vga::get_pixel(x, y)
    }

    fn write_pixel(&mut self, x: i32, y: i32, color: u32) {
        vga::put_pixel(x, y, color);
    }

    fn read_rect(&mut self, x: i32, y: i32, width: i32, height: i32, out: &mut [u32]) {
        vga::read_rect(x, y, width, height, out);
    }

    fn write_rect(&mut self, x: i32, y: i32, width: i32, height: i32, data: &[u32]) {
        vga::write_rect(x, y, width, height, data);
    }

    fn present(&mut self) {
        vga::gui_present();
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
                keyboard::Key::LayoutChanged => return Some(pdesk::Key::LayoutChanged),
                keyboard::Key::PrintScreen => return Some(pdesk::Key::Screenshot),
                keyboard::Key::Control(b'q') => return Some(pdesk::Key::Quit),
                keyboard::Key::Control(ch) => return Some(pdesk::Key::Control(ch)),
            }
        }
    }

    fn mouse(&mut self) -> pdesk::Mouse {
        mouse::poll();

        let state = mouse::take_state();

        pdesk::Mouse {
            x: state.x,
            y: state.y,
            buttons: state.buttons,
        }
    }

    fn prompt(&mut self, out: &mut [u8]) -> usize {
        let mut buffer = [0u8; 80];
        let length = shell::prompt_text(&mut buffer);
        let copy = length.min(out.len());
        out[..copy].copy_from_slice(&buffer[..copy]);
        copy
    }

    fn run_command(
        &mut self,
        command: &[u8],
        output: &mut [u8],
        prompt: &mut [u8],
    ) -> pdesk::CommandResult {
        pterm::run_command(command, output, prompt)
    }

    fn is_interactive_command(&mut self, command: &[u8]) -> bool {
        shell::is_program_command(command) || shell::is_interactive_cat(command)
    }

    fn run_interactive(
        &mut self,
        command: &[u8],
        terminal: &mut pdesk::terminal::Terminal,
        area: pdesk::window::Rect,
    ) -> pdesk::CommandResult {
        pterm::run_interactive(command, terminal, area)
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

        // pdesk запускается до текстовой оболочки, поэтому домашний
        // каталог нужно задать сразу после графического входа.
        let home = crate::auth::home();

        if !home.is_empty() {
            shell::set_initial_directory(home);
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
        pterm::run_elevated_command(command, password, output, prompt)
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
            crate::net::dns::resolve(host).ok_or(b"cannot resolve host" as &'static [u8])?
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
        // Рабочий стол не крутит сетевой стек сам: забираем кадры из
        // драйвера здесь, чтобы входящие IRC-сообщения доходили до TCP.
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
            crate::net::dns::resolve(host).ok_or(b"cannot resolve host" as &'static [u8])?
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
        let mut resolved = [0u8; 512];
        let location = shell::parse_file_location(path, &mut resolved)?;
        // Список каталога может занимать десятки КиБ: держим его в арене,
        // чтобы не переполнить 32-КиБ стек ядра при вызове из ring 3.
        let mark = crate::arena::mark();
        let size = 160 * core::mem::size_of::<crate::fileops::Entry>();
        let Some(bytes) = crate::arena::allocate(size, 4) else {
            return Err(b"not enough memory");
        };
        let entries = unsafe {
            core::slice::from_raw_parts_mut(
                bytes.as_mut_ptr() as *mut crate::fileops::Entry,
                160,
            )
        };
        for entry in entries.iter_mut() {
            *entry = crate::fileops::Entry::EMPTY;
        }
        let result = crate::fileops::list(&location, entries);
        let count = match result {
            Ok(count) => count,
            Err(message) => {
                crate::arena::release(mark);
                return Err(message);
            }
        };
        let copy = count.min(out.len());

        for index in 0..copy {
            out[index] = pdesk::DirEntry::EMPTY;
            out[index].name_len = entries[index].name_len.min(pdesk::FILE_NAME_CAPACITY);
            out[index].name[..out[index].name_len]
                .copy_from_slice(&entries[index].name[..out[index].name_len]);
            out[index].is_dir = entries[index].is_dir;
            out[index].size = entries[index].size;
        }

        crate::arena::release(mark);
        Ok(copy)
    }

    fn disk_list(&mut self, out: &mut [pdesk::DiskEntry]) -> usize {
        let mut disks = [crate::fileops::Disk::EMPTY; 32];
        let count = crate::fileops::disks(&mut disks);
        let copy = count.min(out.len());

        for index in 0..copy {
            out[index] = pdesk::DiskEntry::EMPTY;
            out[index].name_len = disks[index].name_len.min(8);
            out[index].name[..out[index].name_len]
                .copy_from_slice(&disks[index].name[..out[index].name_len]);
            out[index].kind = disks[index].kind;
            out[index].sectors = disks[index].sectors;
        }

        copy
    }

    fn create_directory(&mut self, path: &[u8]) -> Result<(), &'static [u8]> {
        let mut resolved = [0u8; 512];
        let location = shell::parse_file_location(path, &mut resolved)?;
        crate::fileops::create_directory(&location)
    }

    fn remove_path(&mut self, path: &[u8]) -> Result<(), &'static [u8]> {
        let mut resolved = [0u8; 512];
        let location = shell::parse_file_location(path, &mut resolved)?;
        crate::fileops::delete(&location)
    }

    fn rename_path(
        &mut self,
        source: &[u8],
        destination: &[u8],
    ) -> Result<(), &'static [u8]> {
        let mut source_path = [0u8; 512];
        let mut destination_path = [0u8; 512];
        let source = shell::parse_file_location(source, &mut source_path)?;
        let destination =
            shell::parse_file_location(destination, &mut destination_path)?;
        crate::fileops::rename(&source, &destination)
    }

    fn copy_path(
        &mut self,
        source: &[u8],
        destination: &[u8],
        moving: bool,
    ) -> Result<(), &'static [u8]> {
        let mut source_path = [0u8; 512];
        let mut destination_path = [0u8; 512];
        let source = shell::parse_file_location(source, &mut source_path)?;
        let destination =
            shell::parse_file_location(destination, &mut destination_path)?;
        crate::fileops::copy(&source, &destination, moving).map(|_| ())
    }

    fn shutdown(&mut self) -> bool {
        crate::power::shutdown()
    }

    fn reboot(&mut self) -> bool {
        crate::power::reboot();
    }

    fn ticks(&mut self) -> u64 {
        crate::timer::ticks()
    }

    fn ticks_per_second(&mut self) -> u64 {
        ticks_per_second()
    }

    fn install_targets(&mut self, out: &mut [pdesk::InstallTarget]) -> usize {
        let mut targets =
            [crate::installer::InstallTarget::EMPTY; 8];
        let count = crate::installer::targets(&mut targets);
        let copy = count.min(out.len());

        for index in 0..copy {
            out[index] = pdesk::InstallTarget {
                number: targets[index].number as u32,
                sectors: targets[index].sectors,
                ext4: targets[index].ext4,
                device: targets[index].device as u32,
                needs_mbr: targets[index].needs_mbr,
            };
        }

        copy
    }

    fn create_mbr(&mut self, device: u32) -> Result<(), pdesk::InstallError> {
        crate::installer::create_mbr(device as usize).map_err(install_error)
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

        result.map_err(install_error)
    }

    fn installer_available(&mut self) -> bool {
        crate::installer::available()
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

    fn system_info(&mut self, out: &mut [u8]) -> usize {
        crate::fetch::summary(out)
    }

    fn speaker_tone(&mut self, hz: u32) {
        crate::speaker::set_frequency(hz);
    }

    fn home_dir(&mut self, out: &mut [u8]) -> usize {
        let home = crate::auth::home();
        // На установочном носителе сеанс может быть ещё не создан:
        // суперпользователь в этом случае работает из корня.
        let home = if home.is_empty() { b"/" as &[u8] } else { home };
        let copy = home.len().min(out.len());
        out[..copy].copy_from_slice(&home[..copy]);
        copy
    }

    fn file_size(&mut self, name: &[u8]) -> Result<u64, &'static [u8]> {
        crate::tedit::binary_size(name)
    }

    fn read_file_range(
        &mut self,
        name: &[u8],
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, &'static [u8]> {
        crate::tedit::read_binary(name, offset, out)
    }

    fn allocate_buffer(&mut self, size: usize) -> Option<&'static mut [u8]> {
        crate::arena::allocate(size, 4)
    }

    fn load_text_file(
        &mut self,
        name: &[u8],
        out: &mut [u8],
        path: &mut [u8],
    ) -> Result<pdesk::LoadedText, &'static [u8]> {
        match crate::tedit::gui_load(name, out, path) {
            Ok((length, existed, truncated, path_length)) => {
                let mut result = pdesk::LoadedText::default();
                result.length = length;
                result.existed = existed;
                result.truncated = truncated;
                result.path_length = path_length;
                Ok(result)
            }
            Err(message) => Err(message),
        }
    }

    fn save_text_file(
        &mut self,
        path: &[u8],
        text: &[u8],
    ) -> Result<usize, &'static [u8]> {
        crate::tedit::gui_save(path, text)
    }

    fn save_binary_file(
        &mut self,
        path: &[u8],
        data: &[u8],
    ) -> Result<usize, &'static [u8]> {
        crate::tedit::gui_save_binary(path, data)
    }

    fn launch_program(&mut self, path: &[u8]) -> i32 {
        crate::exec::run_path(path)
    }

    fn clock(&mut self, out: &mut [u8]) -> usize {
        let (year, month, day, hour, minute) = match crate::rtc::now() {
            Some(value) => value,
            None => return 0,
        };

        let mut buffer = [0u8; 16];
        let mut length = 0usize;

        push_two_digits(&mut buffer, &mut length, hour);
        push_byte(&mut buffer, &mut length, b':');
        push_two_digits(&mut buffer, &mut length, minute);
        push_byte(&mut buffer, &mut length, b'\n');
        push_two_digits(&mut buffer, &mut length, day);
        push_byte(&mut buffer, &mut length, b'.');
        push_two_digits(&mut buffer, &mut length, month);
        push_byte(&mut buffer, &mut length, b'.');
        push_two_digits(&mut buffer, &mut length, year / 100);
        push_two_digits(&mut buffer, &mut length, year % 100);

        let copy = length.min(out.len());
        out[..copy].copy_from_slice(&buffer[..copy]);
        copy
    }

    fn idle(&mut self) {
        // В простое оболочки продвигаем сетевой стек: так завершается
        // DHCP и обслуживаются входящие кадры без блокировки загрузки.
        crate::net::poll();

        unsafe {
            asm!("pause", options(nomem, nostack, preserves_flags));
        }
    }
}

/// Перерисовывает экран интерактивной программы в окне pterm.
///
/// pdesk вызывает [`pdesk::Platform::run_interactive`] во время работы
/// программы, поэтому обновить окно можно только через ту же платформу,
/// которой рисует рабочий стол. Перерисовка идёт через pdesk, чтобы
/// сохранить указатель мыши и актуальную геометрию окна.
pub(crate) fn repaint_interactive_session() {
    let mut platform = KernelPlatform;
    pdesk::repaint_interactive(&mut platform);
}

/// Делает кооперативный шаг рабочего стола во время интерактивной
/// программы: мышь, окна и часы продолжают работать.
pub(crate) fn pump_interactive_session() {
    if !pterm::session_active() {
        return;
    }

    let mut platform = KernelPlatform;
    pdesk::pump_interactive(&mut platform);
}

/// Должна ли клавиатура сейчас попадать в терминал, а не в рабочий стол.
pub(crate) fn interactive_terminal_focused() -> bool {
    if !pterm::session_active() {
        return true;
    }

    pdesk::interactive_terminal_focused()
}

/// Переводит ошибку установщика ядра в код, который локализует pdesk.
fn install_error(error: crate::installer::InstallError) -> pdesk::InstallError {
    use crate::installer::InstallError;
    use pdesk::InstallError as Desk;

    match error {
        InstallError::NoPayload => Desk::NoPayload,
        InstallError::PartitionNotFound => Desk::PartitionNotFound,
        InstallError::NotExt4 => Desk::NotExt4,
        InstallError::NotMbr => Desk::NotMbr,
        InstallError::NoGap => Desk::NoGap,
        InstallError::MountFailed => Desk::MountFailed,
        InstallError::KernelWriteFailed => Desk::KernelWriteFailed,
        InstallError::BootWriteFailed => Desk::BootWriteFailed,
        InstallError::CoreWriteFailed => Desk::CoreWriteFailed,
        InstallError::GrubConfigWriteFailed => Desk::GrubConfigWriteFailed,
        InstallError::MarkerWriteFailed => Desk::MarkerWriteFailed,
        InstallError::AccountsWriteFailed => Desk::AccountsWriteFailed,
        InstallError::SystemFilesWriteFailed => Desk::SystemFilesWriteFailed,
        InstallError::InvalidCredentials => Desk::InvalidCredentials,
        InstallError::FormatFailed => Desk::FormatFailed,
        InstallError::MbrExists => Desk::MbrExists,
        InstallError::DiskTooSmall => Desk::DiskTooSmall,
        InstallError::CreateMbrFailed => Desk::CreateMbrFailed,
    }
}

/// Дописывает байт в буфер, пока в нём есть место.
fn push_byte(buffer: &mut [u8; 16], length: &mut usize, byte: u8) {
    if *length < buffer.len() {
        buffer[*length] = byte;
        *length += 1;
    }
}

/// Дописывает двузначное число с ведущим нулём.
fn push_two_digits(buffer: &mut [u8; 16], length: &mut usize, value: u32) {
    push_byte(buffer, length, b'0' + ((value / 10) % 10) as u8);
    push_byte(buffer, length, b'0' + (value % 10) as u8);
}

/// Проверяет HTTP-статус и переносит тело ответа в начало буфера.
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

/// Тактов TSC в секунду.
fn ticks_per_second() -> u64 {
    crate::timer::frequency()
}

/// Запускает pdesk.
///
/// Возвращает текст ошибки, если запуск невозможен (например, GRUB не дал
/// линейный framebuffer и консоль осталась в текстовом режиме).
pub fn run() -> Result<(), &'static [u8]> {
    if !vga::is_graphics() {
        return Err(b"guinit: graphics mode is not available, your gpu is ass");
    }

    // Текстовый курсор консоли в графическом режиме рисуется самой консолью,
    // поэтому просто скрываем его.
    vga::hide_cursor();

    // Указатель мыши должен ходить по всему экрану.
    mouse::set_bounds(vga::pixel_width(), vga::pixel_height());

    let mut platform = KernelPlatform;
    // Буферы фотографий берутся из арены и освобождаются при выходе,
    // чтобы не отнимать память у программ из консольной оболочки.
    let mark = crate::arena::mark();

    // Теневой буфер кадра: pdesk рисует в память, а на экран кадр
    // попадает целиком. Без него видны промежуточные стадии отрисовки
    // окна — именно это и выглядело как мерцание. Если памяти не хватает,
    // оболочка продолжает работать с прямой отрисовкой.
    let width = vga::pixel_width();
    let height = vga::pixel_height();
    let shadow_size = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4));

    let mut shadow_active = false;

    if let Some(size) = shadow_size {
        if let Some(buffer) = crate::arena::allocate(size, 4) {
            shadow_active = vga::gui_shadow_begin(width, height, buffer);
        }
    }

    pdesk::run(&mut platform);

    if shadow_active {
        vga::gui_shadow_end();
    }

    crate::arena::release(mark);

    // Возвращаем консоль в согласованное состояние: pdesk рисовал прямо
    // во фреймбуфере, а буфер консоли об этом ничего не знает.
    vga::clear_screen();

    Ok(())
}
