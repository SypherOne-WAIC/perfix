// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! RAM framebuffer QEMU (`-device ramfb`) через fw_cfg.

pub const WIDTH: usize = 1024;
pub const HEIGHT: usize = 768;
pub const BYTES_PER_PIXEL: usize = 4;

const FW_CFG_BASE: usize = 0x0902_0000;
const FW_CFG_DATA: usize = 0x00;
const FW_CFG_SELECTOR: usize = 0x08;
const FW_CFG_DMA: usize = 0x10;
const FW_CFG_FILE_DIR: u16 = 0x19;

#[repr(C, packed)]
struct DmaAccess {
    control: u32,
    length: u32,
    address: u64,
}

#[repr(C, packed)]
struct RamfbConfig {
    address: u64,
    fourcc: u32,
    flags: u32,
    width: u32,
    height: u32,
    stride: u32,
}

fn write16(address: usize, value: u16) {
    unsafe {
        core::ptr::write_volatile(address as *mut u16, value);
    }
}

fn read16(address: usize) -> u16 {
    unsafe { core::ptr::read_volatile(address as *const u16) }
}

fn write64(address: usize, value: u64) {
    unsafe {
        core::ptr::write_volatile(address as *mut u64, value);
    }
}

fn select(selector: u16) {
    // Селектор fw_cfg — big-endian.
    write16(FW_CFG_BASE + FW_CFG_SELECTOR, selector.swap_bytes());
}

/// Читает 8 байт из data-порта (big-endian).
fn read_data() -> [u8; 8] {
    let value = unsafe { core::ptr::read_volatile((FW_CFG_BASE + FW_CFG_DATA) as *const u64) };
    value.to_le_bytes()
}

/// Ищет файл fw_cfg по имени, возвращает selector.
fn find_file(_allocate: impl Fn(u64, u64) -> Option<u64>) -> Option<u16> {
    select(FW_CFG_FILE_DIR);

    let mut buffer = [0u8; 4096];
    let first = read_data();
    buffer[..8].copy_from_slice(&first);
    let count = u32::from_be_bytes([first[0], first[1], first[2], first[3]]) as usize;

    if count == 0 || count > 60 {
        return None;
    }

    let total = 4 + count * 64;
    let mut length = 8;

    while length < total {
        let data = read_data();
        buffer[length..length + 8].copy_from_slice(&data);
        length += 8;
    }

    for index in 0..count {
        let entry = &buffer[4 + index * 64..4 + index * 64 + 64];
        let select_value = u16::from_be_bytes([entry[4], entry[5]]);
        let name = &entry[8..64];
        let end = name.iter().position(|&byte| byte == 0).unwrap_or(56);

        if &name[..end] == b"etc/ramfb" {
            return Some(select_value);
        }
    }

    None
}

fn dma_select(selector: u16, scratch: u64) -> bool {
    unsafe {
        let access = scratch as *mut DmaAccess;
        let storage = (scratch + 16) as *mut u16;
        storage.write_volatile(selector.to_be());
        (*access).control = 0x08u32.to_be(); // SELECT
        (*access).length = 2u32.to_be();
        (*access).address = (storage as u64).to_be();
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        write64(FW_CFG_BASE + FW_CFG_DMA, scratch.to_be());
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        let control = u32::from_be(core::ptr::read_volatile(core::ptr::addr_of!((*access).control)));
        control & 1 == 0
    }
}

fn dma_read(selector: u16, buffer: u64, length: u32, scratch: u64) -> bool {
    select(selector);

    unsafe {
        let access = scratch as *mut DmaAccess;
        (*access).control = 0x02u32.to_be();
        (*access).length = length.to_be();
        (*access).address = buffer.to_be();
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        write64(FW_CFG_BASE + FW_CFG_DMA, scratch.to_be());
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        let control = u32::from_be(core::ptr::read_volatile(core::ptr::addr_of!((*access).control)));
        control & 1 == 0
    }
}

fn dma_write(selector: u16, buffer: u64, length: u32, scratch: u64) -> bool {
    select(selector);

    unsafe {
        let access = scratch as *mut DmaAccess;
        (*access).control = 0x10u32.to_be();
        (*access).length = length.to_be();
        (*access).address = buffer.to_be();
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        write64(FW_CFG_BASE + FW_CFG_DMA, scratch.to_be());
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        let control = u32::from_be(core::ptr::read_volatile(core::ptr::addr_of!((*access).control)));
        control & 1 == 0
    }
}

/// Сырое 64-битное значение из data-порта для селектора.
pub fn raw_read(selector: u16) -> u64 {
    select(selector);
    unsafe { core::ptr::read_volatile((FW_CFG_BASE + FW_CFG_DATA) as *const u64) }
}

pub fn raw_read_le(selector: u16) -> u64 {
    write16(FW_CFG_BASE + FW_CFG_SELECTOR, selector);
    unsafe { core::ptr::read_volatile((FW_CFG_BASE + FW_CFG_DATA) as *const u64) }
}

/// Диагностика: сырые значения при разных порядках байт.
pub fn probe() -> (u32, u32, u32, u32) {
    write16(FW_CFG_BASE + FW_CFG_SELECTOR, 0x0019);
    let a = unsafe { core::ptr::read_volatile((FW_CFG_BASE + FW_CFG_DATA) as *const u64) };
    write16(FW_CFG_BASE + FW_CFG_SELECTOR, 0x1900);
    let b = unsafe { core::ptr::read_volatile((FW_CFG_BASE + FW_CFG_DATA) as *const u64) };

    let ab = a.to_be_bytes();
    let al = a.to_le_bytes();
    let bb = b.to_be_bytes();
    let bl = b.to_le_bytes();

    (
        u32::from_be_bytes([ab[0], ab[1], ab[2], ab[3]]),
        u32::from_le_bytes([al[0], al[1], al[2], al[3]]),
        u32::from_be_bytes([bb[0], bb[1], bb[2], bb[3]]),
        u32::from_le_bytes([bl[0], bl[1], bl[2], bl[3]]),
    )
}

/// Для диагностики: количество файлов и имя первого.
pub fn directory_info() -> (u32, [u8; 56]) {
    select(FW_CFG_FILE_DIR);
    let header = read_data();
    let count = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);

    let mut name = [0u8; 56];

    if count > 0 {
        let mut entry = [0u8; 64];

        for chunk in 0..8 {
            let data = read_data();
            entry[chunk * 8..chunk * 8 + 8].copy_from_slice(&data);
        }

        name.copy_from_slice(&entry[8..64]);
    }

    (count, name)
}

/// Настраивает ramfb; возвращает адрес framebuffer.
pub fn init(
    allocate: impl Fn(u64, u64) -> Option<u64>,
) -> Result<(u64, usize, usize), &'static str> {
    let selector = find_file(&allocate).ok_or("ramfb file not found")?;
    let framebuffer = allocate(
        (WIDTH * HEIGHT * BYTES_PER_PIXEL) as u64,
        4096,
    ).ok_or("no memory for framebuffer")?;
    let config = allocate(core::mem::size_of::<RamfbConfig>() as u64, 8)
        .ok_or("no memory for config")?;
    let scratch = allocate(core::mem::size_of::<DmaAccess>() as u64 + 8, 8)
        .ok_or("no memory for dma")?;

    unsafe {
        core::ptr::write_bytes(framebuffer as *mut u8, 0, WIDTH * HEIGHT * BYTES_PER_PIXEL);
        let cfg = config as *mut RamfbConfig;
        // QEMU читает поля ramfb как big-endian.
        (*cfg).address = framebuffer.to_be();
        (*cfg).fourcc = 0x3432_5258u32.to_be(); // DRM_FORMAT_XRGB8888
        (*cfg).flags = 0;
        (*cfg).width = (WIDTH as u32).to_be();
        (*cfg).height = (HEIGHT as u32).to_be();
        (*cfg).stride = ((WIDTH * BYTES_PER_PIXEL) as u32).to_be();
    }

    if !dma_write(selector, config, 28, scratch) {
        return Err("fw_cfg dma write failed");
    }

    Ok((framebuffer, WIDTH, HEIGHT))
}

fn mmio_write_data(selector: u16, data: &[u8]) -> bool {
    select(selector);

    let mut offset = 0usize;

    while offset < data.len() {
        let mut chunk = [0u8; 8];
        let take = (data.len() - offset).min(8);
        chunk[..take].copy_from_slice(&data[offset..offset + take]);
        let value = u64::from_le_bytes(chunk);
        unsafe {
            core::ptr::write_volatile((FW_CFG_BASE + FW_CFG_DATA) as *mut u64, value);
        }
        offset += 8;
    }

    true
}

static mut ACTIVE_BASE: u64 = 0;
static mut ACTIVE_STRIDE: usize = 0;

pub fn set_active(framebuffer: u64) {
    unsafe {
        ACTIVE_BASE = framebuffer;
        ACTIVE_STRIDE = WIDTH * BYTES_PER_PIXEL;
    }
}

pub fn active() -> bool {
    unsafe { ACTIVE_BASE != 0 }
}

pub fn put_pixel(x: usize, y: usize, color: u32) {
    unsafe {
        if ACTIVE_BASE == 0 || x >= WIDTH || y >= HEIGHT {
            return;
        }

        let pointer = (ACTIVE_BASE as usize + y * ACTIVE_STRIDE + x * BYTES_PER_PIXEL) as *mut u32;
        core::ptr::write_volatile(pointer, color & 0x00ff_ffff);
    }
}

pub fn fill_rect(x: usize, y: usize, width: usize, height: usize, color: u32) {
    for row in y..y.saturating_add(height) {
        for column in x..x.saturating_add(width) {
            put_pixel(column, row, color);
        }
    }
}

pub fn draw_rect(x: usize, y: usize, width: usize, height: usize, color: u32) {
    for column in x..x.saturating_add(width) {
        put_pixel(column, y, color);
        put_pixel(column, y + height.saturating_sub(1), color);
    }

    for row in y..y.saturating_add(height) {
        put_pixel(x, row, color);
        put_pixel(x + width.saturating_sub(1), row, color);
    }
}

pub fn pixel(x: usize, y: usize) -> u32 {
    unsafe {
        if ACTIVE_BASE == 0 || x >= WIDTH || y >= HEIGHT {
            return 0;
        }

        let pointer = (ACTIVE_BASE as usize + y * ACTIVE_STRIDE + x * BYTES_PER_PIXEL) as *const u32;
        core::ptr::read_volatile(pointer) & 0x00ff_ffff
    }
}

pub fn clear_screen(color: u32) {
    fill(unsafe { ACTIVE_BASE }, color);
}

pub fn framebuffer() -> (u64, usize, usize) {
    (unsafe { ACTIVE_BASE }, WIDTH, HEIGHT)
}

pub fn fill(framebuffer: u64, color: u32) {
    let pixels = WIDTH * HEIGHT;
    let base = framebuffer as *mut u32;

    for index in 0..pixels {
        unsafe {
            base.add(index).write_volatile(color);
        }
    }
}
