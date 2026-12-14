// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! DHCP-клиент: автоматическое получение адреса, шлюза и DNS.
//!
//! Клиент работает по упрощённой схеме DISCOVER → OFFER → REQUEST → ACK
//! и не требует предварительно настроенного IP: запросы уходят
//! широковещательным кадром с адреса `0.0.0.0`. Если сервер не ответил,
//! вызывающая сторона оставляет статическую конфигурацию — это сохраняет
//! совместимость с сетями без DHCP.

use super::put_u16;
use crate::drivers::net;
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

/// Этап неблокирующего обмена с DHCP-сервером.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Offer,
    Ack,
    Done,
}

static mut PHASE: Phase = Phase::Idle;
static mut RETRIES: u8 = 0;
static mut ELAPSED: u32 = 0;
static mut LAST_SECOND: u32 = 0;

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
    let mac = net::mac();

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
    if data[28..34] != net::mac() {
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

/// Запускает обмен с DHCP-сервером, не дожидаясь ответа.
///
/// Раньше клиент блокировал загрузку до получения адреса. У e1000 в
/// QEMU первый кадр после включения приёма задерживается примерно на
/// секунду (таймер сброса очереди), поэтому загрузка заметно
/// замедлялась. Теперь обмен продвигается из [`poll`](self::poll),
/// который вызывается в простое оболочки.
pub fn start() {
    unsafe {
        ACTIVE = true;
        CONFIGURED = false;
        PHASE = Phase::Offer;
        EXPECTED = DHCPOFFER;
        RECEIVED = false;
        RETRIES = 0;
        ELAPSED = 0;
        LAST_SECOND = rtc::second();
    }

    // Неудачная отправка не фатальна: повтор будет по тайм-ауту.
    let _ = send(DHCPDISCOVER, None, None);
}

fn tick() {
    let now = rtc::second();

    unsafe {
        if now != LAST_SECOND {
            LAST_SECOND = now;
            ELAPSED = ELAPSED.saturating_add(1);
        }
    }
}

fn resend() {
    let phase = unsafe { PHASE };

    match phase {
        Phase::Offer => {
            let _ = send(DHCPDISCOVER, None, None);
        }
        Phase::Ack => {
            let offer = unsafe { OFFER };
            let _ = send(
                DHCPREQUEST,
                Some(offer.address),
                Some(offer.server),
            );
        }
        _ => {}
    }
}

/// Продвигает обмен с DHCP-сервером. Возвращает готовую конфигурацию,
/// когда получен ACK.
pub fn poll() -> Option<Config> {
    if matches!(unsafe { PHASE }, Phase::Idle | Phase::Done) {
        return None;
    }

    tick();

    if unsafe { RECEIVED } {
        match unsafe { PHASE } {
            Phase::Offer => {
                let offer = unsafe { OFFER };

                if send(
                    DHCPREQUEST,
                    Some(offer.address),
                    Some(offer.server),
                ) {
                    unsafe {
                        PHASE = Phase::Ack;
                        EXPECTED = DHCPACK;
                        RECEIVED = false;
                        RETRIES = 0;
                        ELAPSED = 0;
                    }
                } else {
                    unsafe {
                        RECEIVED = false;
                    }
                }
            }
            Phase::Ack => {
                unsafe {
                    ACTIVE = false;
                    CONFIGURED = true;
                    PHASE = Phase::Done;
                    RECEIVED = false;
                }

                return Some(unsafe { OFFER });
            }
            _ => {
                unsafe {
                    RECEIVED = false;
                }
            }
        }
    }

    let timeout = match unsafe { PHASE } {
        Phase::Offer => 1,
        Phase::Ack => 2,
        _ => 0,
    };

    if timeout == 0 || unsafe { ELAPSED } < timeout {
        return None;
    }

    let retry = unsafe {
        if RETRIES + 1 < 2 {
            RETRIES += 1;
            ELAPSED = 0;
            RECEIVED = false;
            true
        } else {
            ACTIVE = false;
            PHASE = Phase::Done;
            false
        }
    };

    if retry {
        resend();
    }

    None
}

/// Число единичных бит в маске — для записи вида `/24`.
pub fn mask_bits(mask: [u8; 4]) -> u32 {
    let mut bits = 0u32;

    for byte in mask {
        bits += byte.count_ones();
    }

    bits
}
