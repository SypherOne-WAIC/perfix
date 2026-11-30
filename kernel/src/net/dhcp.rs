//! DHCP-клиент: автоматическое получение адреса, шлюза и DNS.
//!
//! Клиент работает по упрощённой схеме DISCOVER → OFFER → REQUEST → ACK
//! и не требует предварительно настроенного IP: запросы уходят
//! широковещательным кадром с адреса `0.0.0.0`. Если сервер не ответил,
//! вызывающая сторона оставляет статическую конфигурацию — это сохраняет
//! совместимость с сетями без DHCP.

use super::{put_u16, rtl8139};
use crate::rtc;

pub(crate) const SERVER_PORT: u16 = 67;
pub(crate) const CLIENT_PORT: u16 = 68;

const BOOTREQUEST: u8 = 1;
const BOOTREPLY: u8 = 2;

const DHCPDISCOVER: u8 = 1;
const DHCPOFFER: u8 = 2;
const DHCPREQUEST: u8 = 3;
const DHCPACK: u8 = 5;

const MAGIC_COOKIE: u32 = 0x6382_5363;
const XID: u32 = 0x5046_5844; // 'P','F','X','D'

/// Полученная конфигурация.
#[derive(Clone, Copy)]
pub struct Config {
    pub address: [u8; 4],
    pub netmask: [u8; 4],
    pub gateway: [u8; 4],
    pub dns: [u8; 4],
    pub server: [u8; 4],
}

static mut ACTIVE: bool = false;
static mut CONFIGURED: bool = false;
static mut EXPECTED: u8 = 0;
static mut RECEIVED: bool = false;
static mut OFFER: Config = Config {
    address: [0; 4],
    netmask: [255, 255, 255, 0],
    gateway: [0; 4],
    dns: [0; 4],
    server: [0; 4],
};

/// Идёт ли сейчас обмен с DHCP-сервером.
pub fn active() -> bool {
    unsafe { ACTIVE }
}

/// Была ли конфигурация получена по DHCP.
pub fn configured() -> bool {
    unsafe { CONFIGURED }
}

fn put_u32(buffer: &mut [u8], offset: usize, value: u32) {
    buffer[offset] = (value >> 24) as u8;
    buffer[offset + 1] = (value >> 16) as u8;
    buffer[offset + 2] = (value >> 8) as u8;
    buffer[offset + 3] = value as u8;
}

/// Собирает BOOTP-пакет с заголовком Ethernet/IP/UDP и отправляет его
/// широковещательно. В начале обмена источник — `0.0.0.0`.
fn send(message_type: u8, requested: Option<[u8; 4]>, server: Option<[u8; 4]>) -> bool {
    // UDP: 8 байт заголовка + BOOTP (240) + параметры.
    let mut packet = [0u8; 320];
    let mut length = 240usize;
    let mac = rtl8139::mac();

    packet[0] = BOOTREQUEST;
    packet[1] = 1; // Ethernet
    packet[2] = 6; // длина MAC
    put_u32(&mut packet, 4, XID);
    put_u16(&mut packet, 10, 0x8000); // широковещательный ответ
    packet[28..34].copy_from_slice(&mac);
    put_u32(&mut packet, 236, MAGIC_COOKIE);

    packet[length] = 53;
    packet[length + 1] = 1;
    packet[length + 2] = message_type;
    length += 3;

    if let Some(address) = requested {
        packet[length] = 50;
        packet[length + 1] = 4;
        packet[length + 2..length + 6].copy_from_slice(&address);
        length += 6;
    }

    if let Some(address) = server {
        packet[length] = 54;
        packet[length + 1] = 4;
        packet[length + 2..length + 6].copy_from_slice(&address);
        length += 6;
    }

    // Запрашиваем маску, маршрутизатор, DNS и домен.
    packet[length] = 55;
    packet[length + 1] = 4;
    packet[length + 2] = 1;
    packet[length + 3] = 3;
    packet[length + 4] = 6;
    packet[length + 5] = 15;
    length += 6;

    packet[length] = 255;
    length += 1;

    super::send_bootp(&packet[..length])
}

fn parse_options(data: &[u8], config: &mut Config) -> Option<u8> {
    let mut offset = 240usize;
    let mut message_type = None;

    while offset < data.len() {
        let code = data[offset];
        offset += 1;

        if code == 0 {
            continue;
        }

        if code == 255 {
            break;
        }

        let Some(&size) = data.get(offset) else {
            break;
        };
        offset += 1;
        let end = offset.checked_add(size as usize)?;

        if end > data.len() {
            break;
        }

        let value = &data[offset..end];

        match code {
            1 if size >= 4 => config.netmask.copy_from_slice(&value[..4]),
            3 if size >= 4 => config.gateway.copy_from_slice(&value[..4]),
            6 if size >= 4 => config.dns.copy_from_slice(&value[..4]),
            53 if size >= 1 => message_type = Some(value[0]),
            54 if size >= 4 => config.server.copy_from_slice(&value[..4]),
            _ => {}
        }

        offset = end;
    }

    message_type
}

/// Разбирает входящий DHCP-ответ.
pub fn handle(source_port: u16, destination_port: u16, data: &[u8]) {
    if !active() || source_port != SERVER_PORT || destination_port != CLIENT_PORT {
        return;
    }

    if data.len() < 244 || data[0] != BOOTREPLY {
        return;
    }

    if data[4..8] != XID.to_be_bytes() {
        return;
    }

    // Ответ должен быть адресован нашей карте.
    if data[28..34] != rtl8139::mac() {
        return;
    }

    let mut config = Config {
        address: [0; 4],
        netmask: [255, 255, 255, 0],
        gateway: [0; 4],
        dns: [0; 4],
        server: [0; 4],
    };
    config.address.copy_from_slice(&data[16..20]);

    let Some(message_type) = parse_options(data, &mut config) else {
        return;
    };

    if message_type != unsafe { EXPECTED } {
        return;
    }

    if message_type == DHCPOFFER {
        if config.address == [0; 4] {
            return;
        }

        unsafe {
            OFFER = config;
        }
    }

    unsafe {
        RECEIVED = true;
    }
}

/// Ждёт ответ заданного типа не дольше `seconds` секунд.
fn wait_for(expected: u8, seconds: u32) -> bool {
    unsafe {
        EXPECTED = expected;
        RECEIVED = false;
    }

    let mut last = rtc::second();
    let mut elapsed = 0u32;

    loop {
        super::poll();

        if unsafe { RECEIVED } {
            return true;
        }

        for _ in 0..1000 {
            core::hint::spin_loop();
        }

        let now = rtc::second();

        if now != last {
            elapsed += 1;
            last = now;
        }

        if elapsed >= seconds {
            return false;
        }
    }
}

/// Запрашивает конфигурацию у DHCP-сервера.
pub fn configure() -> Option<Config> {
    unsafe {
        ACTIVE = true;
        EXPECTED = 0;
        RECEIVED = false;
    }

    let mut offer = None;

    for _ in 0..2 {
        if !send(DHCPDISCOVER, None, None) {
            break;
        }

        if wait_for(DHCPOFFER, 1) {
            offer = Some(unsafe { OFFER });
            break;
        }
    }

    let Some(offer) = offer else {
        unsafe {
            ACTIVE = false;
        }
        return None;
    };

    let mut acknowledged = false;

    for _ in 0..2 {
        if !send(
            DHCPREQUEST,
            Some(offer.address),
            Some(offer.server),
        ) {
            break;
        }

        if wait_for(DHCPACK, 2) {
            acknowledged = true;
            break;
        }
    }

    unsafe {
        ACTIVE = false;
    }

    if !acknowledged {
        return None;
    }

    unsafe {
        CONFIGURED = true;
    }

    Some(offer)
}

/// Число единичных бит в маске — для записи вида `/24`.
pub fn mask_bits(mask: [u8; 4]) -> u32 {
    let mut bits = 0u32;

    for byte in mask {
        bits += byte.count_ones();
    }

    bits
}
