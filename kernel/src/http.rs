// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Минимальный HTTP/1.0-клиент для Perfbrowse и pfpak.
//!
//! Поддерживаются `http://`, `https://`, имена без схемы, DNS A-записи и
//! порты, отличные от 80/443. Ответ читается до закрытия соединения; при
//! `Transfer-Encoding: chunked` тело декодируется на месте.
//!
//! Для `https://` после TCP-соединения выполняется рукопожатие TLS 1.3
//! (модуль [`crate::tls`]) с проверкой цепочки сертификатов до встроенных
//! корневых CA; прикладные данные читаются и пишутся через TLS.

use crate::net;
use crate::net::{dns, tcp};

const DEFAULT_PORT_HTTP: u16 = 80;
const DEFAULT_PORT_HTTPS: u16 = 443;
const DEFAULT_TIMEOUT: u32 = 10;

/// Разобранный URL HTTP-запроса.
struct Url {
    host: [u8; 64],
    host_len: usize,
    port: u16,
    /// Схема `https://`: загрузка идёт по TLS 1.3 с проверкой сертификатов.
    secure: bool,
    path: [u8; 384],
    path_len: usize,
}

impl Url {
    /// Порт по умолчанию для схемы URL.
    fn default_port(&self) -> u16 {
        if self.secure {
            DEFAULT_PORT_HTTPS
        } else {
            DEFAULT_PORT_HTTP
        }
    }
}

/// Успешный ответ сервера.
///
/// `status_start..status_end` — строка состояния в буфере ответа,
/// `body_start..body_end` — тело после заголовков. Для ответов не 2xx
/// тело не декодируется: вызывающая сторона обычно показывает статус.
pub struct Response {
    pub status: u16,
    pub status_start: usize,
    pub status_end: usize,
    pub body_start: usize,
    pub body_end: usize,
}

impl Response {
    pub fn status_line<'a>(&self, buffer: &'a [u8]) -> &'a [u8] {
        &buffer[self.status_start..self.status_end]
    }

    pub fn body<'a>(&self, buffer: &'a [u8]) -> &'a [u8] {
        &buffer[self.body_start..self.body_end]
    }
}

fn push<const N: usize>(out: &mut [u8; N], length: &mut usize, bytes: &[u8]) {
    for &byte in bytes {
        if *length >= out.len() {
            return;
        }

        out[*length] = byte;
        *length += 1;
    }
}

fn push_dec<const N: usize>(out: &mut [u8; N], length: &mut usize, mut value: u32) {
    let mut digits = [0u8; 10];
    let mut count = 0usize;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
    }

    while count > 0 {
        count -= 1;
        push(out, length, &[digits[count]]);
    }
}

/// Отделяет схему URL (регистр не важен) и сообщает, защищённая ли она.
fn strip_scheme(text: &[u8]) -> (&[u8], bool) {
    for (prefix, secure) in [
        (b"https://".as_slice(), true),
        (b"http://".as_slice(), false),
    ] {
        if text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix) {
            return (&text[prefix.len()..], secure);
        }
    }

    (text, false)
}

fn parse_url(text: &[u8]) -> Option<Url> {
    let (rest, secure) = strip_scheme(text);

    if rest.is_empty() {
        return None;
    }

    let host_end = rest
        .iter()
        .position(|&byte| byte == b'/' || byte == b':')
        .unwrap_or(rest.len());
    let host = &rest[..host_end];

    if host.is_empty() || host.len() > 63 {
        return None;
    }

    let mut url = Url {
        host: [0; 64],
        host_len: host.len(),
        port: if secure { DEFAULT_PORT_HTTPS } else { DEFAULT_PORT_HTTP },
        secure,
        path: [0; 384],
        path_len: 1,
    };

    url.host[..host.len()].copy_from_slice(host);
    url.path[0] = b'/';

    let mut index = host_end;

    if rest.get(index) == Some(&b':') {
        index += 1;
        let mut port = 0u32;
        let start = index;

        while index < rest.len() && rest[index].is_ascii_digit() {
            port = port * 10 + (rest[index] - b'0') as u32;
            index += 1;
        }

        if index == start || port == 0 || port > 65535 {
            return None;
        }

        url.port = port as u16;
    }

    if rest.get(index) == Some(&b'/') {
        let path = &rest[index..];
        let count = path.len().min(url.path.len());
        url.path[..count].copy_from_slice(&path[..count]);
        url.path_len = count;
    }

    Some(url)
}

fn build_request(url: &Url, body: Option<&[u8]>) -> ([u8; 2048], usize) {
    let mut request = [0u8; 2048];
    let mut length = 0usize;

    if body.is_some() {
        push(&mut request, &mut length, b"POST ");
    } else {
        push(&mut request, &mut length, b"GET ");
    }

    push(&mut request, &mut length, &url.path[..url.path_len]);
    push(&mut request, &mut length, b" HTTP/1.0\r\nHost: ");
    push(&mut request, &mut length, &url.host[..url.host_len]);

    if url.port != url.default_port() {
        push(&mut request, &mut length, b":");
        push_dec(&mut request, &mut length, url.port as u32);
    }

    push(
        &mut request,
        &mut length,
        b"\r\nUser-Agent: Perfix/0.4.2\r\nConnection: close\r\n",
    );

    if let Some(body) = body {
        push(
            &mut request,
            &mut length,
            b"Content-Type: application/x-www-form-urlencoded\r\nContent-Length: ",
        );
        push_dec(&mut request, &mut length, body.len() as u32);
        push(&mut request, &mut length, b"\r\n\r\n");

        let room = request.len().saturating_sub(length);
        let copy = body.len().min(room);
        request[length..length + copy].copy_from_slice(&body[..copy]);
        length += copy;
    } else {
        push(&mut request, &mut length, b"\r\n");
    }

    (request, length)
}

fn find_ignore_case(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() || from >= haystack.len() {
        return None;
    }

    let last = haystack.len() - needle.len();

    for index in from..=last {
        if haystack[index..index + needle.len()].eq_ignore_ascii_case(needle) {
            return Some(index);
        }
    }

    None
}

/// Разбирает значение Content-Length.
fn parse_content_length(value: &[u8]) -> Option<usize> {
    let mut start = 0usize;

    while start < value.len() && matches!(value[start], b' ' | b'\t') {
        start += 1;
    }

    let mut total = 0usize;
    let mut digits = 0usize;

    while start < value.len() && value[start].is_ascii_digit() {
        total = total.checked_mul(10)?.checked_add((value[start] - b'0') as usize)?;
        digits += 1;
        start += 1;
    }

    (digits > 0).then_some(total)
}

fn find_header_end(body: &[u8]) -> Option<usize> {
    body.windows(4).position(|window| window == b"\r\n\r\n")
}

fn parse_status_line(body: &[u8], header_end: usize) -> (usize, usize, u16) {
    let status_line_end = body[..header_end]
        .iter()
        .position(|&byte| byte == b'\r')
        .unwrap_or(header_end);

    let mut status = 0u16;
    let mut spaces = 0usize;

    for &byte in &body[..status_line_end] {
        if byte == b' ' {
            spaces += 1;

            if spaces == 2 {
                let mut index = body[..status_line_end]
                    .iter()
                    .position(|&b| b == b' ')
                    .map(|position| position + 1)
                    .unwrap_or(0);

                while index < status_line_end && body[index].is_ascii_digit() {
                    status = status
                        .saturating_mul(10)
                        .saturating_add((body[index] - b'0') as u16);
                    index += 1;
                }

                break;
            }
        }
    }

    (0, status_line_end, status)
}

fn has_chunked(headers: &[u8]) -> bool {
    let Some(position) = find_ignore_case(headers, 0, b"transfer-encoding:") else {
        return false;
    };

    let start = position + b"transfer-encoding:".len();
    let end = headers[start..]
        .iter()
        .position(|&byte| byte == b'\r' || byte == b'\n')
        .map(|offset| start + offset)
        .unwrap_or(headers.len());

    find_ignore_case(&headers[start..end], 0, b"chunked").is_some()
}

fn hex_value(byte: u8) -> Option<usize> {
    match byte {
        b'0'..=b'9' => Some((byte - b'0') as usize),
        b'a'..=b'f' => Some((byte - b'a' + 10) as usize),
        b'A'..=b'F' => Some((byte - b'A' + 10) as usize),
        _ => None,
    }
}

/// Декодирует `Transfer-Encoding: chunked` прямо в буфере ответа.
///
/// Если `allow_truncate` включён, неполный последний чанк (ответ не поместился
/// в буфер) отдаётся как есть, а не считается ошибкой.
fn decode_chunked(
    body: &mut [u8],
    start: usize,
    end: usize,
    allow_truncate: bool,
) -> Option<usize> {
    let mut source = start;
    let mut destination = start;

    loop {
        if source >= end {
            return if allow_truncate { Some(destination) } else { None };
        }

        let mut size = 0usize;
        let mut digits = 0usize;

        while source < end {
            if body[source] == b'\r' || body[source] == b'\n' {
                break;
            }

            let digit = match body[source] {
                b';' => break,
                byte => hex_value(byte)?,
            };

            size = size.checked_mul(16)?.checked_add(digit)?;
            digits += 1;
            source += 1;
        }

        if digits == 0 {
            return if allow_truncate { Some(destination) } else { None };
        }

        while source < end && body[source] != b'\n' {
            source += 1;
        }

        if source < end {
            source += 1;
        }

        if size == 0 {
            return Some(destination);
        }

        if source + size > end {
            if allow_truncate {
                let available = end - source;
                body.copy_within(source..end, destination);
                return Some(destination + available);
            }

            return None;
        }

        body.copy_within(source..source + size, destination);
        destination += size;
        source += size;

        while source < end && (body[source] == b'\r' || body[source] == b'\n') {
            source += 1;
        }
    }
}

/// Загружает HTTP-ресурс в `out`.
///
/// Если `allow_truncate` равно `false`, переполнение буфера считается
/// ошибкой: так pfpak не примет обрезанный архив за целый. Таймаут
/// задаётся в секундах; `0` означает значение по умолчанию.
pub fn fetch(
    argument: &[u8],
    out: &mut [u8],
    allow_truncate: bool,
    timeout_seconds: u32,
) -> Result<Response, &'static [u8]> {
    fetch_request(argument, None, out, allow_truncate, timeout_seconds)
}

/// Загружает HTTP-ресурс методом POST с телом формы.
pub fn fetch_post(
    argument: &[u8],
    body: &[u8],
    out: &mut [u8],
    allow_truncate: bool,
    timeout_seconds: u32,
) -> Result<Response, &'static [u8]> {
    fetch_request(argument, Some(body), out, allow_truncate, timeout_seconds)
}

/// Сколько перенаправлений разрешено пройти автоматически.
const MAX_REDIRECTS: usize = 5;

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

fn header_value<'a>(headers: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut start = headers.iter().position(|&byte| byte == b'\n')? + 1;

    while start < headers.len() {
        let end = headers[start..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map(|offset| start + offset)
            .unwrap_or(headers.len());
        let line = &headers[start..end];
        let line = if line.ends_with(b"\r") {
            &line[..line.len() - 1]
        } else {
            line
        };

        if line.len() > name.len()
            && line[..name.len()].eq_ignore_ascii_case(name)
            && line[name.len()] == b':'
        {
            let mut value = &line[name.len() + 1..];

            while value.first() == Some(&b' ') || value.first() == Some(&b'\t') {
                value = &value[1..];
            }

            while value.last() == Some(&b' ') || value.last() == Some(&b'\t') {
                value = &value[..value.len() - 1];
            }

            return Some(value);
        }

        start = end + 1;
    }

    None
}

fn append(out: &mut [u8], length: &mut usize, bytes: &[u8]) -> bool {
    if *length + bytes.len() > out.len() {
        return false;
    }

    out[*length..*length + bytes.len()].copy_from_slice(bytes);
    *length += bytes.len();
    true
}

/// Превращает заголовок Location (абсолютный или относительный) в URL.
fn resolve_location(base: &[u8], location: &[u8], out: &mut [u8]) -> Option<usize> {
    if location.is_empty()
        || location
            .iter()
            .any(|&byte| byte <= b' ' || byte == 0x7F)
    {
        return None;
    }

    for scheme in [b"https://".as_slice(), b"http://".as_slice()] {
        if location.len() >= scheme.len()
            && location[..scheme.len()].eq_ignore_ascii_case(scheme)
        {
            if location.len() > out.len() {
                return None;
            }

            out[..location.len()].copy_from_slice(location);
            return Some(location.len());
        }
    }

    let url = parse_url(base)?;
    let mut length = 0usize;

    if !append(out, &mut length, if url.secure { b"https://" } else { b"http://" }) {
        return None;
    }

    if !append(out, &mut length, &url.host[..url.host_len]) {
        return None;
    }

    if url.port != url.default_port() {
        if !append(out, &mut length, b":") {
            return None;
        }

        let mut digits = [0u8; 5];
        let mut count = 0usize;
        let mut value = url.port as u32;

        while value > 0 {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }

        while count > 0 {
            count -= 1;
            if !append(out, &mut length, &[digits[count]]) {
                return None;
            }
        }
    }

    if location[0] == b'/' {
        if !append(out, &mut length, location) {
            return None;
        }
    } else {
        let path = &url.path[..url.path_len];
        let slash = path.iter().rposition(|&byte| byte == b'/')?;

        if !append(out, &mut length, &path[..=slash]) {
            return None;
        }

        if !append(out, &mut length, location) {
            return None;
        }
    }

    Some(length)
}

fn fetch_request(
    argument: &[u8],
    body: Option<&[u8]>,
    out: &mut [u8],
    allow_truncate: bool,
    timeout_seconds: u32,
) -> Result<Response, &'static [u8]> {
    let mut current = [0u8; 512];

    if argument.len() > current.len() {
        return Err(b"URL is too long");
    }

    current[..argument.len()].copy_from_slice(argument);
    let mut current_length = argument.len();
    let mut current_body = body;

    for hop in 0..=MAX_REDIRECTS {
        let response = fetch_once(
            &current[..current_length],
            current_body,
            out,
            allow_truncate,
            timeout_seconds,
        )?;

        if !is_redirect(response.status) {
            return Ok(response);
        }

        if hop == MAX_REDIRECTS {
            return Err(b"too many redirects");
        }

        let header_end = find_header_end(&out[..response.body_end])
            .ok_or(b"malformed HTTP response" as &'static [u8])?;
        let location = header_value(&out[..header_end], b"location")
            .ok_or(b"redirect without Location" as &'static [u8])?;
        let mut next = [0u8; 512];
        let next_length = resolve_location(
            &current[..current_length],
            location,
            &mut next,
        )
        .ok_or(b"invalid redirect URL" as &'static [u8])?;

        // 303 всегда переводит запрос в GET; 301/302 делают это для POST.
        if response.status == 303
            || (current_body.is_some() && (response.status == 301 || response.status == 302))
        {
            current_body = None;
        }

        current[..next_length].copy_from_slice(&next[..next_length]);
        current_length = next_length;
    }

    Err(b"too many redirects")
}

fn fetch_once(
    argument: &[u8],
    body: Option<&[u8]>,
    out: &mut [u8],
    allow_truncate: bool,
    timeout_seconds: u32,
) -> Result<Response, &'static [u8]> {
    if !net::ready() {
        return Err(b"no network device");
    }

    if argument.is_empty() {
        return Err(b"empty URL");
    }

    let Some(url) = parse_url(argument) else {
        return Err(b"invalid URL");
    };

    let address = if let Some(address) = net::parse_ipv4(&url.host[..url.host_len]) {
        address
    } else {
        match dns::resolve(&url.host[..url.host_len]) {
            Some(address) => address,
            None => return Err(b"cannot resolve host"),
        }
    };

    if !tcp::connect(address, url.port) {
        return Err(b"cannot connect");
    }

    // Для https:// после TCP-соединения выполняется рукопожатие TLS 1.3
    // с проверкой цепочки сертификатов до встроенного корня.
    if url.secure {
        if let Err(message) = crate::tls::connect(&url.host[..url.host_len]) {
            crate::tls::close();
            return Err(message);
        }
    }

    let (request, request_length) = build_request(&url, body);

    if url.secure {
        if !crate::tls::send(&request[..request_length]) {
            crate::tls::close();
            return Err(b"send failed");
        }
    } else if !tcp::send(&request[..request_length]) {
        tcp::close();
        return Err(b"send failed");
    }

    let mut body_length = 0usize;
    let timeout = if timeout_seconds == 0 {
        DEFAULT_TIMEOUT
    } else {
        timeout_seconds
    };
    let deadline = crate::timer::deadline(timeout);
    let mut closed_by_peer = false;
    // Если сервер прислал Content-Length, заканчиваем чтение по нему:
    // ожидание FIN на больших файлах приводило к ложному таймауту.
    let mut expected_end: Option<usize> = None;

    loop {
        net::poll();

        let count = if url.secure {
            crate::tls::read(&mut out[body_length..])
        } else {
            tcp::read(&mut out[body_length..])
        };

        body_length += count;

        if expected_end.is_none() {
            if let Some(header_end) = find_header_end(&out[..body_length]) {
                let chunked = header_value(&out[..header_end], b"transfer-encoding")
                    .map(|value| value.windows(7).any(|window| window.eq_ignore_ascii_case(b"chunked")))
                    .unwrap_or(false);

                if !chunked {
                    if let Some(value) = header_value(&out[..header_end], b"content-length") {
                        if let Some(total) = parse_content_length(value) {
                            expected_end = Some(header_end + 4 + total);
                        }
                    }
                }
            }
        }

        if let Some(end) = expected_end {
            if body_length >= end {
                closed_by_peer = true;
                break;
            }
        }

        // Признак FIN сам по себе ещё не значит, что все данные прочитаны:
        // последние сегменты могут лежать в приёмном буфере. Завершаем
        // чтение только когда очередная попытка не дала ни байта.
        if count == 0 {
            let closed = if url.secure {
                crate::tls::peer_closed() || tcp::peer_closed()
            } else {
                tcp::peer_closed()
            };

            if closed {
                closed_by_peer = true;
                break;
            }
        }

        if body_length >= out.len() {
            if allow_truncate {
                break;
            }

            if url.secure {
                crate::tls::close();
            } else {
                tcp::close();
            }

            return Err(b"response is too large");
        }

        if crate::timer::expired(deadline) {
            break;
        }

        for _ in 0..2000 {
            core::hint::spin_loop();
        }
    }

    if url.secure {
        crate::tls::close();
    } else {
        tcp::close();
    }

    if !closed_by_peer && !allow_truncate {
        return Err(b"response timed out");
    }

    if body_length == 0 {
        return Err(b"empty response");
    }

    let Some(header_end) = find_header_end(&out[..body_length]) else {
        return Err(b"malformed HTTP response");
    };

    let (status_start, status_end, status) = parse_status_line(&out[..body_length], header_end);
    let mut response = Response {
        status,
        status_start,
        status_end,
        body_start: header_end + 4,
        body_end: body_length,
    };

    if !(200..300).contains(&status) {
        return Ok(response);
    }

    if has_chunked(&out[..header_end]) {
        response.body_end = decode_chunked(out, response.body_start, body_length, allow_truncate)
            .ok_or(b"malformed chunked response" as &'static [u8])?;
    }

    Ok(response)
}
