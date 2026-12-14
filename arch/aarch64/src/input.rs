// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Virtio-input: клавиатура и планшет для pdesk.

const QUEUE_SIZE: u16 = 64;
const EVENT_SIZE: usize = 8;
const CONFIG_BASE: usize = 0x100;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;

const CFG_ABS_INFO: u8 = 0x02;
const CFG_EV_BITS: u8 = 0x05;

#[derive(Clone, Copy)]
struct Device {
    ready: bool,
    tablet: bool,
    base: usize,
    desc: u64,
    avail: u64,
    used: u64,
    buffers: u64,
    number: u16,
    avail_index: u16,
    used_index: u16,
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
    x: i32,
    y: i32,
    buttons: u8,
}

impl Device {
    const EMPTY: Device = Device {
        ready: false,
        tablet: false,
        base: 0,
        desc: 0,
        avail: 0,
        used: 0,
        buffers: 0,
        number: 0,
        avail_index: 0,
        used_index: 0,
        min_x: 0,
        max_x: 0x7fff,
        min_y: 0,
        max_y: 0x7fff,
        x: 512,
        y: 384,
        buttons: 0,
    };
}

static mut DEVICES: [Device; 2] = [Device::EMPTY; 2];
static mut DEVICE_COUNT: usize = 0;

static mut KEY_QUEUE: [u16; 16] = [0; 16];
static mut KEY_HEAD: usize = 0;
static mut KEY_COUNT: usize = 0;
static mut SHIFT: bool = false;
static mut ALT: bool = false;
static mut COMBO_ACTIVE: bool = false;
static mut LAYOUT_RU: bool = false;

fn config_byte(base: usize, offset: usize) -> u8 {
    unsafe { core::ptr::read_volatile((base + CONFIG_BASE + offset) as *const u8) }
}

fn config_i32(base: usize, offset: usize) -> i32 {
    unsafe { core::ptr::read_volatile((base + CONFIG_BASE + offset) as *const i32) }
}

fn config_select(base: usize, select: u8, subsel: u8) {
    // Config space тоже требует 32-битной записи (как и status):
    // байты [select, subsel, size, reserved].
    crate::mmio_write(base + CONFIG_BASE, (select as u32) | ((subsel as u32) << 8));
}

fn read_abs_info(base: usize, axis: u8) -> (i32, i32) {
    config_select(base, CFG_ABS_INFO, axis);

    (config_i32(base, 8), config_i32(base, 12))
}

fn has_ev_abs(base: usize) -> bool {
    config_select(base, CFG_EV_BITS, EV_ABS as u8);

    let size = config_byte(base, 2) as usize;
    let bits = size.min(32);
    let mut found = false;

    for index in 0..bits {
        if config_byte(base, 8 + index) != 0 {
            found = true;
            break;
        }
    }

    found
}

fn init_device(base: usize) -> Option<Device> {
    let version = crate::mmio_read(base + 0x004);
    let _ = version;

    // 32-битные записи статуса: QEMU игнорирует 8-битные для virtio-input.
    crate::mmio_write(base + 0x070, 0);

    for _ in 0..1000 {
        core::hint::spin_loop();
    }

    crate::mmio_write(base + 0x070, 1);
    crate::mmio_write(base + 0x070, 1 | 2);
    crate::mmio_write(base + 0x014, 0);
    crate::mmio_write(base + 0x024, 0);
    crate::mmio_write(base + 0x020, 0);

    crate::mmio_write(base + 0x030, 0);
    let maximum = crate::mmio_read(base + 0x034) as u16;
    let number = QUEUE_SIZE.min(maximum).max(2);
    crate::mmio_write(base + 0x038, number as u32);
    crate::mmio_write(base + 0x03c, 4096);
    crate::mmio_write(base + 0x028, 4096);

    let queue = crate::allocate(16384, 4096)?;
    let buffers = crate::allocate(number as u64 * EVENT_SIZE as u64, 8)?;

    unsafe {
        core::ptr::write_bytes(queue as *mut u8, 0, 16384);
        core::ptr::write_bytes(buffers as *mut u8, 0, number as usize * EVENT_SIZE);
    }

    let descriptor = queue as *mut u8;

    for index in 0..number as usize {
        unsafe {
            let entry = descriptor.add(index * 16);
            (entry as *mut u64).write_volatile(buffers + (index * EVENT_SIZE) as u64);
            (entry.add(8) as *mut u32).write_volatile(EVENT_SIZE as u32);
            (entry.add(12) as *mut u16).write_volatile(2);
            (entry.add(14) as *mut u16).write_volatile(0);
        }
    }

    let available = (queue + number as u64 * 16) as *mut u8;
    unsafe {
        (available as *mut u16).write_volatile(0);
        (available.add(2) as *mut u16).write_volatile(number);

        for index in 0..number as usize {
            (available.add(4 + index * 2) as *mut u16).write_volatile(index as u16);
        }
    }

    crate::mmio_write(base + 0x040, (queue / 4096) as u32);
    crate::mmio_write(base + 0x070, 1 | 2 | 4);
    crate::mmio_write(base + 0x050, 0);

    let mut tablet = has_ev_abs(base);
    let (mut min_x, mut max_x) = if tablet { read_abs_info(base, ABS_X as u8) } else { (0, 0x7fff) };
    let (mut min_y, mut max_y) = if tablet { read_abs_info(base, ABS_Y as u8) } else { (0, 0x7fff) };

    if max_x <= min_x {
        min_x = 0;
        max_x = 0x7fff;
    }

    if max_y <= min_y {
        min_y = 0;
        max_y = 0x7fff;
    }

    if !tablet {
        // Планшет определим по первому EV_ABS, если config-пространство
        // не отдаёт EV_BITS (QEMU virtio-mmio).
        tablet = false;
    }

    Some(Device {
        ready: true,
        tablet,
        base,
        desc: queue,
        avail: available as u64,
        used: queue + 4096,
        buffers,
        number,
        avail_index: number,
        used_index: 0,
        min_x,
        max_x,
        min_y,
        max_y,
        x: 512,
        y: 384,
        buttons: 0,
    })
}

pub fn init() -> usize {
    unsafe {
        if DEVICE_COUNT > 0 {
            return DEVICE_COUNT;
        }
    }

    let mut count = 0usize;

    for slot in 0..crate::VIRTIO_MMIO_SLOTS {
        let base = crate::VIRTIO_MMIO_BASE + slot * crate::VIRTIO_MMIO_STRIDE;

        if crate::mmio_read(base) == 0x7472_6976 && crate::mmio_read(base + 0x008) == 18 {
            if let Some(device) = init_device(base) {
                unsafe {
                    DEVICES[count] = device;
                }
                count += 1;

                if count == 2 {
                    break;
                }
            }
        }
    }

    unsafe {
        DEVICE_COUNT = count;
    }

    count
}

fn push_key(code: u16) {
    unsafe {
        if KEY_COUNT >= 16 {
            return;
        }

        let index = (KEY_HEAD + KEY_COUNT) % 16;
        KEY_QUEUE[index] = code;
        KEY_COUNT += 1;
    }
}

pub fn shift_down() -> bool {
    unsafe { SHIFT }
}

pub fn take_key() -> Option<u16> {
    unsafe {
        if KEY_COUNT == 0 {
            return None;
        }

        let code = KEY_QUEUE[KEY_HEAD];
        KEY_HEAD = (KEY_HEAD + 1) % 16;
        KEY_COUNT -= 1;
        Some(code)
    }
}

pub fn mouse() -> (i32, i32, u8) {
    unsafe {
        for device in 0..DEVICE_COUNT {
            if DEVICES[device].tablet {
                return (DEVICES[device].x, DEVICES[device].y, DEVICES[device].buttons);
            }
        }
    }

    (512, 384, 0)
}

pub fn tablet_available() -> bool {
    unsafe { (0..DEVICE_COUNT).any(|index| DEVICES[index].tablet) }
}

pub(crate) fn toggle_layout() {
    unsafe {
        LAYOUT_RU = !LAYOUT_RU;
    }
}

fn update_combo() -> bool {
    unsafe {
        let active = ALT && SHIFT;

        if active && !COMBO_ACTIVE {
            COMBO_ACTIVE = true;
            toggle_layout();
            return true;
        }

        if !active {
            COMBO_ACTIVE = false;
        }

        false
    }
}

pub fn layout_russian() -> bool {
    unsafe { LAYOUT_RU }
}

fn handle_event(device_index: usize, event_type: u16, code: u16, value: u32) {
    unsafe {
        let device = &mut *core::ptr::addr_of_mut!(DEVICES[device_index]);

        if event_type == EV_ABS {
            device.tablet = true;
        }

        if device.tablet {
            match (event_type, code) {
                (EV_ABS, ABS_X) => {
                    let range = (device.max_x - device.min_x).max(1) as i64;
                    let scaled = (value as i32 - device.min_x) as i64 * 1023 / range;
                    device.x = scaled.clamp(0, 1023) as i32;
                }
                (EV_ABS, ABS_Y) => {
                    let range = (device.max_y - device.min_y).max(1) as i64;
                    let scaled = (value as i32 - device.min_y) as i64 * 767 / range;
                    device.y = scaled.clamp(0, 767) as i32;
                }
                (EV_KEY, BTN_LEFT) => {
                    if value != 0 {
                        device.buttons |= 1;
                    } else {
                        device.buttons &= !1;
                    }
                }
                (EV_KEY, BTN_RIGHT) => {
                    if value != 0 {
                        device.buttons |= 2;
                    } else {
                        device.buttons &= !2;
                    }
                }
                _ => {}
            }
        } else if event_type == EV_KEY && (code == 42 || code == 54) {
            SHIFT = value != 0;
            update_combo();
        } else if event_type == EV_KEY && (code == 56 || code == 100) {
            ALT = value != 0;
            update_combo();
        } else if event_type == EV_KEY && code == 97 {
            // Правый Ctrl переключает раскладку, как в i386.
            if value == 1 {
                toggle_layout();
            }
        } else if event_type == EV_KEY && value == 1 && code < 0x100 {
            push_key(code);
        }
    }
}

fn poll_device(index: usize, report: bool) -> usize {
    let mut count = 0usize;

    loop {
        let (used, last, available, avail_index, buffers, number, base) = unsafe {
            let device = &mut *core::ptr::addr_of_mut!(DEVICES[index]);
            (
                device.used,
                device.used_index,
                device.avail,
                device.avail_index,
                device.buffers,
                device.number,
                device.base,
            )
        };

        let used_index = unsafe { ((used + 2) as *const u16).read_volatile() };

        if used_index == last {
            break;
        }

        let slot = last as usize % number as usize;
        let entry = used + 4 + (slot * 8) as u64;
        let descriptor_index = unsafe { (entry as *const u32).read_volatile() } as usize;
        let descriptor_length = unsafe { ((entry + 4) as *const u32).read_volatile() } as usize;
        let buffer = buffers + (descriptor_index * EVENT_SIZE) as u64;

        for event_index in 0..(descriptor_length / EVENT_SIZE).min(32) {
            let address = buffer + (event_index * EVENT_SIZE) as u64;
            let event_type = unsafe { (address as *const u16).read_volatile() };
            let code = unsafe { ((address + 2) as *const u16).read_volatile() };
            let value = unsafe { ((address + 4) as *const u32).read_volatile() };

            if report {
                crate::uart_write(b"input: type=");
                crate::print_u64(event_type as u64);
                crate::uart_write(b" code=");
                crate::print_u64(code as u64);
                crate::uart_write(b" value=");
                crate::print_u64(value as u64);
                crate::uart_write(b"\n");
            }

            handle_event(index, event_type, code, value);
            count += 1;
        }

        unsafe {
            let device = &mut *core::ptr::addr_of_mut!(DEVICES[index]);
            (available as *mut u8).add(2).cast::<u16>().write_volatile(avail_index.wrapping_add(1));
            ((available + 4) as *mut u8)
                .add((avail_index as usize % number as usize) * 2)
                .cast::<u16>()
                .write_volatile(descriptor_index as u16);
            device.avail_index = avail_index.wrapping_add(1);
            device.used_index = last.wrapping_add(1);
        }

        crate::mmio_write(base + 0x050, 0);
    }

    count
}

pub fn pump() -> usize {
    let count = init();

    if count == 0 {
        return 0;
    }

    let mut events = 0usize;

    for index in 0..count {
        events += poll_device(index, false);
    }

    events
}

pub fn demo(seconds: u64) {
    let count = init();

    if count == 0 {
        crate::uart_write(b"virtio-input: not found\n");
        return;
    }

    crate::uart_write(b"virtio-input: ready, waiting\n");

    let start = crate::timer::now();
    let frequency = crate::timer::frequency();
    let mut events = 0usize;

    loop {
        for index in 0..count {
            events += poll_device(index, true);
        }

        if crate::timer::now().wrapping_sub(start) > frequency * seconds {
            break;
        }
    }

    crate::uart_write(b"virtio-input: events=");
    crate::print_u64(events as u64);
    crate::uart_write(b"\n");
}
