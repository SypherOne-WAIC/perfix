// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! SNTP-клиент: синхронизация часов с сервером времени.
//!
//! Использует тот же UDP-стек, что DNS: отправляет один 48-байтный
//! запрос на порт 123 и ждёт ответ, опрашивая сеть. Полученное время
//! (UTC) записывается в CMOS RTC через [`crate::rtc::set_unix_time`],
//! поэтому его сразу видят часы pdesk, `time` и метки файлов.

use crate::net;
use crate::rtc;
use crate::timer;

const NTP_PORT: u16 = 123;
const LOCAL_PORT: u16 = 53001;
const DEFAULT_SERVER: &[u8] = b"pool.ntp.org";
/// Разница между эпохой NTP (1900) и Unix (1970) в секундах.
const NTP_UNIX_OFFSET: u64 = 2_208_988_800;

static mut PENDING: u64 = 0;
static mut RESULT: Option<u32> = None;
static mut LAST_SERVER: [u8; 4] = [0; 4];

fn put_u32(buffer: &mut [u8], at: usize, value: u32) {
    buffer[at] = (value >> 24) as u8;
    buffer[at + 1] = (value >> 16) as u8;
    buffer[at + 2] = (value >> 8) as u8;
    buffer[at + 3] = value as u8;
}

fn get_u32(buffer: &[u8], at: usize) -> u32 {
    ((buffer[at] as u32) << 24)
        | ((buffer[at + 1] as u32) << 16)
        | ((buffer[at + 2] as u32) << 8)
        | buffer[at + 3] as u32
}

fn get_u64(buffer: &[u8], at: usize) -> u64 {
    ((get_u32(buffer, at) as u64) << 32) | get_u32(buffer, at + 4) as u64
}

/// Обрабатывает входящую UDP-датаграмму.
pub fn handle(source_ip: [u8; 4], source_port: u16, destination_port: u16, data: &[u8]) {
    if source_port != NTP_PORT || destination_port != LOCAL_PORT {
        return;
    }

    if data.len() < 48 {
        return;
    }

    // Режим 4 — ответ сервера; stratum 0 — Kiss-o'-Death.
    if data[0] & 0x07 != 4 || data[1] == 0 {
        return;
    }

    let sent = unsafe { PENDING };
    let originate = get_u64(data, 24);

    if sent != 0 && originate != sent {
        return;
    }

    let seconds = get_u32(data, 40);
    if seconds == 0 {
        return;
    }

    unsafe {
        RESULT = Some(seconds);
        LAST_SERVER = source_ip;
        PENDING = 0;
    }
}

/// Синхронизирует часы. Возвращает адрес сервера при успехе.
pub fn sync(host: &[u8]) -> Result<[u8; 4], &'static [u8]> {
    if !net::ready() {
        return Err(b"time sync: no network device");
    }

    let name = if host.is_empty() { DEFAULT_SERVER } else { host };

    let address = match net::parse_ipv4(name) {
        Some(address) => address,
        None => net::dns::resolve(name).ok_or(&b"time sync: cannot resolve host"[..])?,
    };

    let mut request = [0u8; 48];
    request[0] = 0x1b; // LI=0, VN=3, mode=3 (client)

    // Уникальная метка запроса: секунды RTC и счётчик.
    let nonce = unsafe {
        PENDING = PENDING.wrapping_add(1);
        let base = (rtc::second() as u64) << 32;
        base ^ PENDING ^ 0x5046_5246_0000_0001
    };
    unsafe {
        PENDING = nonce;
    }
    put_u32(&mut request, 40, (nonce >> 32) as u32);
    put_u32(&mut request, 44, nonce as u32);

    if !net::udp::send(address, LOCAL_PORT, NTP_PORT, &request) {
        return Err(b"time sync: cannot reach server");
    }

    let deadline = timer::deadline(4);

    loop {
        net::poll();

        if let Some(seconds) = unsafe { RESULT } {
            unsafe {
                RESULT = None;
            }

            let unix = seconds as u64;
            if unix < NTP_UNIX_OFFSET {
                return Err(b"time sync: invalid server time");
            }

            if !rtc::set_unix_time(unix - NTP_UNIX_OFFSET) {
                return Err(b"time sync: server time out of range");
            }

            return Ok(address);
        }

        if timer::expired(deadline) {
            unsafe {
                PENDING = 0;
            }
            return Err(b"time sync: request timed out");
        }

        for _ in 0..2000 {
            core::hint::spin_loop();
        }
    }
}

/// Последний сервер, ответивший на запрос.
pub fn last_server() -> [u8; 4] {
    unsafe { LAST_SERVER }
}
