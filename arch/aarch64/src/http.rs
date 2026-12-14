// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! HTTP-клиент для pfpak поверх нашего TCP-стека.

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

fn header_value<'a>(headers: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut start = headers.iter().position(|&byte| byte == b'\n')? + 1;

    while start < headers.len() {
        let end = headers[start..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map(|position| start + position)
            .unwrap_or(headers.len());
        let line = &headers[start..end];

        if line.len() > name.len()
            && line[..name.len()].eq_ignore_ascii_case(name)
            && line[name.len()] == b':'
        {
            let mut value = &line[name.len() + 1..];

            while value.first() == Some(&b' ') {
                value = &value[1..];
            }

            let end = value
                .iter()
                .position(|&byte| byte == b'\r' || byte == b'\n')
                .unwrap_or(value.len());

            return Some(&value[..end]);
        }

        start = end + 1;
    }

    None
}

fn parse(out: &[u8], length: usize) -> Result<Response, &'static [u8]> {
    let end = out[..length]
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or(&b"bad response"[..])?;

    let status_start = out[..end]
        .iter()
        .position(|&byte| byte == b' ')
        .map(|position| position + 1)
        .ok_or(&b"bad status"[..])?;

    let status_end = out[status_start..end]
        .iter()
        .position(|&byte| byte == b' ')
        .map(|position| status_start + position)
        .unwrap_or(end);

    if status_end <= status_start || status_end - status_start > 3 {
        return Err(&b"bad status"[..]);
    }

    let mut status = 0u16;

    for &byte in &out[status_start..status_end] {
        if !byte.is_ascii_digit() {
            return Err(&b"bad status"[..]);
        }
        status = status * 10 + (byte - b'0') as u16;
    }

    Ok(Response {
        status,
        status_start,
        status_end,
        body_start: end + 4,
        body_end: length,
    })
}

pub fn fetch(
    argument: &[u8],
    out: &mut [u8],
    _allow_truncate: bool,
    _timeout_seconds: u32,
) -> Result<Response, &'static [u8]> {
    let length = crate::net_http_raw(argument, out)?;
    let response = parse(out, length)?;

    if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
        let headers = &out[..response.body_start];
        let location = header_value(headers, b"Location").ok_or(&b"redirect without location"[..])?;

        let mut url = [0u8; 512];
        let mut url_length = 0usize;

        if location.starts_with(b"http://") {
            let copy = location.len().min(url.len());
            url[..copy].copy_from_slice(&location[..copy]);
            url_length = copy;
        } else {
            let (host, _path) = match argument.strip_prefix(b"http://") {
                Some(rest) => match rest.iter().position(|&byte| byte == b'/') {
                    Some(position) => (&rest[..position], &rest[position..]),
                    None => (rest, &b"/"[..]),
                },
                None => return Err(&b"bad redirect"[..]),
            };

            for &byte in b"http://" {
                url[url_length] = byte;
                url_length += 1;
            }
            for &byte in host {
                if url_length < url.len() {
                    url[url_length] = byte;
                    url_length += 1;
                }
            }

            if location.first() != Some(&b'/') {
                url[url_length] = b'/';
                url_length += 1;
            }

            for &byte in location {
                if url_length < url.len() {
                    url[url_length] = byte;
                    url_length += 1;
                }
            }
        }

        let length = crate::net_http_raw(&url[..url_length], out)?;
        return parse(out, length);
    }

    Ok(response)
}

pub fn fetch_post(
    _argument: &[u8],
    _body: &[u8],
    _out: &mut [u8],
    _allow_truncate: bool,
    _timeout_seconds: u32,
) -> Result<Response, &'static [u8]> {
    Err(&b"POST not supported"[..])
}
