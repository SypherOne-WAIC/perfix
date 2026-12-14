// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Драйвер сетевой карты Intel e1000 (82540EM и совместимые).
//!
//! Карта работает через MMIO: BAR0 отображается в память, приём и
//! передача идут через кольца DMA-дескрипторов. Прерывания не
//! используются — драйвер опрашивает регистры из основного цикла, как
//! и RTL8139. Дескрипторы и буферы лежат в `.bss`, которая отображается
//! тождественно, поэтому виртуальный адрес совпадает с физическим.

use core::sync::atomic::{compiler_fence, Ordering};

use crate::{paging, pci};

const VENDOR_INTEL: u16 = 0x8086;

/// Поддерживаемые модели: 82540EM, 82545EM, 82574L и I217-LM.
const DEVICES: [u16; 4] = [0x100E, 0x100F, 0x10D3, 0x153A];

// Регистры.
const CTRL: u32 = 0x00000;
const STATUS: u32 = 0x00008;
const EERD: u32 = 0x00014;
const ICR: u32 = 0x000C0;
const IMC: u32 = 0x000D8;
const RCTL: u32 = 0x00100;
const TCTL: u32 = 0x00400;
const RDBAL: u32 = 0x02800;
const RDBAH: u32 = 0x02804;
const RDLEN: u32 = 0x02808;
const RDH: u32 = 0x02810;
const RDT: u32 = 0x02818;
const TDBAL: u32 = 0x03800;
const TDBAH: u32 = 0x03804;
const TDLEN: u32 = 0x03808;
const TDH: u32 = 0x03810;
const TDT: u32 = 0x03818;
const MTA: u32 = 0x05200;
const RAL0: u32 = 0x05400;
const RAH0: u32 = 0x05404;

// Control Register.
const CTRL_RST: u32 = 1 << 26;
const CTRL_SLU: u32 = 1 << 6;

// Status Register.
const STATUS_LU: u32 = 1 << 1;
const STATUS_SPEED_MASK: u32 = 3 << 6;
const STATUS_SPEED_100: u32 = 1 << 6;
const STATUS_SPEED_1000: u32 = 2 << 6;

// EEPROM Read Register.
const EERD_START: u32 = 1;
const EERD_DONE: u32 = 1 << 4;
const EERD_ADDR_SHIFT: u32 = 8;
const EERD_DATA_SHIFT: u32 = 16;

// Receive Control Register.
const RCTL_EN: u32 = 1 << 1;
const RCTL_BAM: u32 = 1 << 15;
const RCTL_SECRC: u32 = 1 << 26;

// Transmit Control Register.
const TCTL_EN: u32 = 1 << 1;
const TCTL_PSP: u32 = 1 << 3;
const TCTL_CT: u32 = 0x10 << 4;
const TCTL_COLD: u32 = 0x40 << 12;

// Receive Descriptor status.
const RXD_STAT_DD: u8 = 1 << 0;
const RXD_STAT_EOP: u8 = 1 << 1;

// Transmit Descriptor command and status.
const TXD_CMD_EOP: u8 = 1 << 0;
const TXD_CMD_IFCS: u8 = 1 << 1;
const TXD_CMD_RS: u8 = 1 << 3;
const TXD_STAT_DD: u8 = 1 << 0;

/// Address Valid в RAH0: разрешает приём на этот MAC.
const RAH_AV: u32 = 1 << 31;

// e1000 требует, чтобы размер кольца (число дескрипторов × 16) был
// кратен 128 байтам, иначе младшие 7 бит RDLEN/TDLEN обрезаются.
const RX_DESC_COUNT: usize = 16;
const TX_DESC_COUNT: usize = 8;
const RX_BUFFER_SIZE: usize = 2048;
const TX_BUFFER_SIZE: usize = 2048;

/// Legacy-дескриптор приёма e1000: 16 байт.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct RxDesc {
    buffer: u64,
    length: u16,
    checksum: u16,
    status: u8,
    errors: u8,
    special: u16,
}

impl RxDesc {
    const ZERO: Self = Self {
        buffer: 0,
        length: 0,
        checksum: 0,
        status: 0,
        errors: 0,
        special: 0,
    };
}

/// Legacy-дескриптор передачи e1000: 16 байт.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct TxDesc {
    buffer: u64,
    length: u16,
    cso: u8,
    cmd: u8,
    status: u8,
    css: u8,
    special: u16,
}

impl TxDesc {
    const FREE: Self = Self {
        buffer: 0,
        length: 0,
        cso: 0,
        cmd: 0,
        status: TXD_STAT_DD,
        css: 0,
        special: 0,
    };
}

#[repr(align(128))]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct RxBuffer([u8; RX_BUFFER_SIZE]);

const RX_BUFFER_ZERO: RxBuffer = RxBuffer([0; RX_BUFFER_SIZE]);

#[repr(align(128))]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct TxBuffer([u8; TX_BUFFER_SIZE]);

const TX_BUFFER_ZERO: TxBuffer = TxBuffer([0; TX_BUFFER_SIZE]);

static mut RX_DESCS: [RxDesc; RX_DESC_COUNT] = [RxDesc::ZERO; RX_DESC_COUNT];
static mut TX_DESCS: [TxDesc; TX_DESC_COUNT] = [TxDesc::FREE; TX_DESC_COUNT];
static mut RX_BUFFERS: [RxBuffer; RX_DESC_COUNT] =
    [RX_BUFFER_ZERO; RX_DESC_COUNT];
static mut TX_BUFFERS: [TxBuffer; TX_DESC_COUNT] =
    [TX_BUFFER_ZERO; TX_DESC_COUNT];

static mut MMIO_BASE: u32 = 0;
static mut MAC: [u8; 6] = [0; 6];
static mut RX_NEXT: usize = 0;
static mut TX_NEXT: usize = 0;
static mut READY: bool = false;

static mut RX_OK: u32 = 0;
static mut RX_BAD: u32 = 0;
static mut TX_OK: u32 = 0;
static mut TX_FAIL: u32 = 0;

fn ready() -> bool {
    unsafe { READY }
}

fn read32(offset: u32) -> u32 {
    unsafe {
        let address = MMIO_BASE + offset;
        core::ptr::read_volatile(address as *const u32)
    }
}

fn write32(offset: u32, value: u32) {
    unsafe {
        let address = MMIO_BASE + offset;
        core::ptr::write_volatile(address as *mut u32, value);
    }
}

fn delay(iterations: u32) {
    for _ in 0..iterations {
        core::hint::spin_loop();
    }
}

fn rx_desc(index: usize) -> *mut RxDesc {
    unsafe {
        core::ptr::addr_of_mut!(RX_DESCS)
            .cast::<RxDesc>()
            .add(index)
    }
}

fn tx_desc(index: usize) -> *mut TxDesc {
    unsafe {
        core::ptr::addr_of_mut!(TX_DESCS)
            .cast::<TxDesc>()
            .add(index)
    }
}

fn rx_buffer_address(index: usize) -> u32 {
    unsafe {
        core::ptr::addr_of_mut!(RX_BUFFERS)
            .cast::<RxBuffer>()
            .add(index) as u32
    }
}

fn tx_buffer_address(index: usize) -> u32 {
    unsafe {
        core::ptr::addr_of_mut!(TX_BUFFERS)
            .cast::<TxBuffer>()
            .add(index) as u32
    }
}

fn reset() -> bool {
    write32(CTRL, read32(CTRL) | CTRL_RST);

    let mut timeout = 1_000_000u32;

    while read32(CTRL) & CTRL_RST != 0 {
        if timeout == 0 {
            return false;
        }

        timeout -= 1;
        core::hint::spin_loop();
    }

    // После сброса карте нужно время на автозагрузку EEPROM.
    delay(100_000);
    true
}

fn eeprom_read(address: u8) -> Option<u16> {
    let request = ((address as u32) << EERD_ADDR_SHIFT) | EERD_START;
    write32(EERD, request);

    let mut timeout = 1_000_000u32;

    loop {
        let value = read32(EERD);

        if value & EERD_DONE != 0 {
            return Some((value >> EERD_DATA_SHIFT) as u16);
        }

        if timeout == 0 {
            return None;
        }

        timeout -= 1;
        core::hint::spin_loop();
    }
}

fn load_mac() -> [u8; 6] {
    let mut timeout = 1_000_000u32;

    // Обычно RAL0/RAH0 уже заполнены из EEPROM после сброса.
    loop {
        let low = read32(RAL0);
        let high = read32(RAH0);
        let mac = [
            low as u8,
            (low >> 8) as u8,
            (low >> 16) as u8,
            (low >> 24) as u8,
            high as u8,
            (high >> 8) as u8,
        ];

        if mac != [0; 6] && mac != [0xFF; 6] {
            return mac;
        }

        if timeout == 0 {
            break;
        }

        timeout -= 1;
        core::hint::spin_loop();
    }

    // Запасной путь — прочитать первые три слова EEPROM напрямую.
    let mut mac = [0u8; 6];

    for index in 0..3usize {
        let Some(word) = eeprom_read(index as u8) else {
            return [0; 6];
        };

        mac[index * 2] = word as u8;
        mac[index * 2 + 1] = (word >> 8) as u8;
    }

    mac
}

fn program_mac(mac: [u8; 6]) {
    let low = (mac[0] as u32)
        | ((mac[1] as u32) << 8)
        | ((mac[2] as u32) << 16)
        | ((mac[3] as u32) << 24);
    let high = (mac[4] as u32) | ((mac[5] as u32) << 8) | RAH_AV;

    write32(RAL0, low);
    write32(RAH0, high);
}

/// Находит первую поддерживаемую карту Intel.
fn find_device() -> Option<&'static pci::Device> {
    for index in 0..pci::count() {
        let Some(device) = pci::device(index) else {
            continue;
        };

        if device.vendor == VENDOR_INTEL && DEVICES.contains(&device.device) {
            return Some(device);
        }
    }

    None
}

/// Инициализирует первую найденную карту e1000.
pub fn init() -> bool {
    let Some(device) = find_device() else {
        return false;
    };

    // Включаем доступ к памяти и bus mastering.
    let command = pci::read_u16(device.bus, device.slot, device.func, 0x04);
    pci::write_u16(
        device.bus,
        device.slot,
        device.func,
        0x04,
        command | 0x0006,
    );

    let bar = device.bar[0];

    // BAR0 — MMIO, а не порты ввода-вывода.
    if bar & 1 != 0 {
        return false;
    }

    // 64-битный BAR с адресом выше 4 ГиБ не поддерживаем: ядро
    // работает в 32-битном режиме и отображает память тождественно.
    if bar & 0x6 == 0x4 && device.bar[1] != 0 {
        return false;
    }

    let base = bar & !0xF;

    if base == 0 || !paging::map_identity_large(base) {
        return false;
    }

    unsafe {
        MMIO_BASE = base;
        READY = false;
        RX_NEXT = 0;
        TX_NEXT = 0;
    }

    if !reset() {
        return false;
    }

    // Прерывания не нужны: драйвер опрашивает регистры сам.
    write32(IMC, 0xFFFF_FFFF);
    read32(ICR);

    // Таблица multicast-адресов.
    for index in 0..128u32 {
        write32(MTA + index * 4, 0);
    }

    let mac = load_mac();

    if mac == [0; 6] || mac == [0xFF; 6] {
        return false;
    }

    program_mac(mac);

    for index in 0..RX_DESC_COUNT {
        let descriptor = RxDesc {
            buffer: rx_buffer_address(index) as u64,
            ..RxDesc::ZERO
        };
        unsafe {
            core::ptr::write_volatile(rx_desc(index), descriptor);
        }
    }

    for index in 0..TX_DESC_COUNT {
        let descriptor = TxDesc {
            buffer: tx_buffer_address(index) as u64,
            ..TxDesc::FREE
        };
        unsafe {
            core::ptr::write_volatile(tx_desc(index), descriptor);
        }
    }

    let rx_base = core::ptr::addr_of_mut!(RX_DESCS).cast::<RxDesc>() as u32;
    let tx_base = core::ptr::addr_of_mut!(TX_DESCS).cast::<TxDesc>() as u32;

    write32(RDBAL, rx_base);
    write32(RDBAH, 0);
    write32(RDLEN, (RX_DESC_COUNT * core::mem::size_of::<RxDesc>()) as u32);
    write32(RDH, 0);
    write32(RDT, (RX_DESC_COUNT - 1) as u32);

    write32(TDBAL, tx_base);
    write32(TDBAH, 0);
    write32(TDLEN, (TX_DESC_COUNT * core::mem::size_of::<TxDesc>()) as u32);
    write32(TDH, 0);
    write32(TDT, 0);

    compiler_fence(Ordering::SeqCst);

    // Кольцо 2 КиБ, принимаем адресованные и широковещательные кадры,
    // CRC отбрасывает сама карта.
    write32(RCTL, RCTL_EN | RCTL_BAM | RCTL_SECRC);
    write32(TCTL, TCTL_EN | TCTL_PSP | TCTL_CT | TCTL_COLD);

    // Форсируем линк: QEMU и большинство карт поднимают его сразу.
    write32(CTRL, read32(CTRL) | CTRL_SLU);

    unsafe {
        MAC = mac;
        RX_NEXT = 0;
        TX_NEXT = 0;
        READY = true;
    }

    true
}

/// MAC-адрес, прочитанный из карты.
pub fn mac() -> [u8; 6] {
    unsafe { MAC }
}

/// Счётчики принятых/переданных кадров и ошибок.
pub fn stats() -> (u32, u32, u32, u32) {
    unsafe { (RX_OK, RX_BAD, TX_OK, TX_FAIL) }
}

/// Есть ли линк.
pub fn link_up() -> bool {
    ready() && read32(STATUS) & STATUS_LU != 0
}

/// Скорость линка в Мбит/с (0, если линк не поднят).
pub fn link_speed_mbps() -> u16 {
    if !ready() {
        return 0;
    }

    match read32(STATUS) & STATUS_SPEED_MASK {
        STATUS_SPEED_100 => 100,
        STATUS_SPEED_1000 => 1000,
        _ => 10,
    }
}

/// Принимает один кадр. Возвращает его длину.
pub fn recv(out: &mut [u8]) -> Option<usize> {
    if !ready() {
        return None;
    }

    for _ in 0..8 {
        let index = unsafe { RX_NEXT };
        let descriptor = rx_desc(index);

        let status =
            unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*descriptor).status)) };

        if status & RXD_STAT_DD == 0 {
            return None;
        }

        let length = unsafe {
            core::ptr::read_volatile(core::ptr::addr_of!((*descriptor).length))
        } as usize;
        let errors = unsafe {
            core::ptr::read_volatile(core::ptr::addr_of!((*descriptor).errors))
        };

        let mut copied = 0usize;

        if errors == 0
            && status & RXD_STAT_EOP != 0
            && length > 0
            && length <= RX_BUFFER_SIZE
        {
            copied = length.min(out.len());

            unsafe {
                let source = rx_buffer_address(index) as *const u8;
                core::ptr::copy_nonoverlapping(source, out.as_mut_ptr(), copied);
                RX_OK += 1;
            }
        } else {
            unsafe {
                RX_BAD += 1;
            }
        }

        // Возвращаем дескриптор карте: очищаем статус и сдвигаем RDT.
        unsafe {
            core::ptr::write_volatile(
                core::ptr::addr_of_mut!((*descriptor).status),
                0,
            );
            core::ptr::write_volatile(
                core::ptr::addr_of_mut!((*descriptor).length),
                0,
            );
            RX_NEXT = (index + 1) % RX_DESC_COUNT;
        }

        compiler_fence(Ordering::SeqCst);
        write32(RDT, index as u32);

        if copied > 0 {
            return Some(copied);
        }
    }

    None
}

/// Передаёт Ethernet-кадр. Карта сама добавляет CRC.
pub fn send(frame: &[u8]) -> bool {
    if !ready() || frame.len() > TX_BUFFER_SIZE {
        return false;
    }

    let mut length = frame.len();

    // Минимальный размер кадра Ethernet без CRC — 60 байт.
    if length < 60 {
        length = 60;
    }

    let index = unsafe { TX_NEXT };
    let descriptor = tx_desc(index);

    // Ждём, пока этот дескриптор освободится после прошлой передачи.
    let mut timeout = 20_000_000u32;

    loop {
        let status =
            unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*descriptor).status)) };

        if status & TXD_STAT_DD != 0 {
            break;
        }

        if timeout == 0 {
            unsafe {
                TX_FAIL += 1;
            }
            return false;
        }

        timeout -= 1;
        core::hint::spin_loop();
    }

    unsafe {
        let buffer = tx_buffer_address(index) as *mut u8;
        core::ptr::copy_nonoverlapping(frame.as_ptr(), buffer, frame.len());
        core::ptr::write_bytes(buffer.add(frame.len()), 0, length - frame.len());

        core::ptr::write_volatile(
            core::ptr::addr_of_mut!((*descriptor).buffer),
            buffer as u64,
        );
        core::ptr::write_volatile(
            core::ptr::addr_of_mut!((*descriptor).length),
            length as u16,
        );
        core::ptr::write_volatile(core::ptr::addr_of_mut!((*descriptor).cso), 0);
        core::ptr::write_volatile(
            core::ptr::addr_of_mut!((*descriptor).cmd),
            TXD_CMD_EOP | TXD_CMD_IFCS | TXD_CMD_RS,
        );
        core::ptr::write_volatile(
            core::ptr::addr_of_mut!((*descriptor).status),
            0,
        );
        core::ptr::write_volatile(core::ptr::addr_of_mut!((*descriptor).css), 0);
        core::ptr::write_volatile(
            core::ptr::addr_of_mut!((*descriptor).special),
            0,
        );
        TX_NEXT = (index + 1) % TX_DESC_COUNT;
    }

    compiler_fence(Ordering::SeqCst);

    // Хвост указывает на следующий свободный дескриптор.
    write32(TDT, unsafe { TX_NEXT as u32 });

    timeout = 20_000_000u32;

    loop {
        let status =
            unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*descriptor).status)) };

        if status & TXD_STAT_DD != 0 {
            unsafe {
                TX_OK += 1;
            }
            return true;
        }

        if timeout == 0 {
            unsafe {
                TX_FAIL += 1;
            }
            return false;
        }

        timeout -= 1;
        core::hint::spin_loop();
    }
}
