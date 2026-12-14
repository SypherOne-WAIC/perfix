// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Сетевые драйверы и выбор активной карты.

pub mod e1000;
pub mod rtl8139;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Driver {
    None,
    Rtl8139,
    E1000,
}

static mut DRIVER: Driver = Driver::None;

fn active() -> Driver {
    unsafe { DRIVER }
}

/// Инициализирует первую найденную поддерживаемую сетевую карту.
pub fn init() -> bool {
    let driver = if rtl8139::init() {
        Driver::Rtl8139
    } else if e1000::init() {
        Driver::E1000
    } else {
        Driver::None
    };

    unsafe {
        DRIVER = driver;
    }

    driver != Driver::None
}

/// Название активного драйвера.
pub fn name() -> &'static str {
    match active() {
        Driver::Rtl8139 => "RTL8139",
        Driver::E1000 => "e1000",
        Driver::None => "none",
    }
}

/// MAC-адрес активной карты.
pub fn mac() -> [u8; 6] {
    match active() {
        Driver::Rtl8139 => rtl8139::mac(),
        Driver::E1000 => e1000::mac(),
        Driver::None => [0; 6],
    }
}

/// Счётчики принятых/переданных кадров и ошибок.
pub fn stats() -> (u32, u32, u32, u32) {
    match active() {
        Driver::Rtl8139 => rtl8139::stats(),
        Driver::E1000 => e1000::stats(),
        Driver::None => (0, 0, 0, 0),
    }
}

/// Есть ли линк.
pub fn link_up() -> bool {
    match active() {
        Driver::Rtl8139 => rtl8139::link_up(),
        Driver::E1000 => e1000::link_up(),
        Driver::None => false,
    }
}

/// Скорость линка в Мбит/с.
pub fn link_speed_mbps() -> u16 {
    match active() {
        Driver::Rtl8139 => rtl8139::link_speed_mbps(),
        Driver::E1000 => e1000::link_speed_mbps(),
        Driver::None => 0,
    }
}

/// Принимает один кадр.
pub fn recv(out: &mut [u8]) -> Option<usize> {
    match active() {
        Driver::Rtl8139 => rtl8139::recv(out),
        Driver::E1000 => e1000::recv(out),
        Driver::None => None,
    }
}

/// Передаёт Ethernet-кадр.
pub fn send(frame: &[u8]) -> bool {
    match active() {
        Driver::Rtl8139 => rtl8139::send(frame),
        Driver::E1000 => e1000::send(frame),
        Driver::None => false,
    }
}
