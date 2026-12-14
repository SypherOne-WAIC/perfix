// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Минимальное ядро Perfix для aarch64 (QEMU virt).
//!
//! Первый этап: загрузка ELF через `-kernel`, PL011 UART, очистка BSS,
//! собственный стек и остановка в `wfe`. Дальше — исключения, таймер,
//! DTB, память, консоль и остальные подсистемы.

#![no_std]
#![no_main]

mod fdt;
mod fbconsole;
mod pdesk_platform;
mod installer;
mod ramfb;

mod ext4_aarch64;
use ext4_aarch64 as ext4;

mod arena;
mod auth;
mod block;
mod disk;
mod exfat;
mod fs;
mod input;
mod keyboard;
mod net;
mod rtc;
mod timer;

#[path = "../../../kernel/src/crypto/mod.rs"]
mod crypto;
#[path = "../../../kernel/src/tls/mod.rs"]
mod tls;
#[path = "../../../kernel/src/http.rs"]
mod http;
mod shell;
#[path = "../../../kernel/src/man.rs"]
mod man;
mod vga;

#[path = "../../../kernel/src/pfpak/mod.rs"]
mod pfpak;

#[path = "../../../kernel/src/browser.rs"]
mod browser;

#[path = "../../../kernel/src/utf8.rs"]
mod utf8;
#[path = "../../../kernel/src/tedit.rs"]
mod tedit;

use core::panic::PanicInfo;

core::arch::global_asm!(include_str!("../boot/boot.S"));

/// PL011 UART на QEMU virt.
const KERNEL_BASE: usize = 0x4008_0000;
const UART_BASE: usize = 0x0900_0000;

fn uart_put(byte: u8) {
    // Ждём, пока в TX FIFO есть место (FR bit5 = TXFF).
    while mmio_read(UART_BASE + 0x18) & (1 << 5) != 0 {
        core::hint::spin_loop();
    }

    if capture_active() {
        capture_byte(byte);
        return;
    }

    unsafe {
        core::ptr::write_volatile(UART_BASE as *mut u8, byte);
    }

    if fbconsole::active() {
        fbconsole::write(&[byte]);
    }
}

static mut MEMORY_BASE_GLOBAL: u64 = 0;
static mut MEMORY_SIZE_GLOBAL: u64 = 0;
static mut HEAP_START_GLOBAL: u64 = 0;

static mut CAPTURE_PTR: *mut u8 = core::ptr::null_mut();
static mut CAPTURE_CAP: usize = 0;
static mut CAPTURE_LEN: usize = 0;

fn capture_begin(buffer: &mut [u8]) {
    unsafe {
        CAPTURE_PTR = buffer.as_mut_ptr();
        CAPTURE_CAP = buffer.len();
        CAPTURE_LEN = 0;
    }
}

fn capture_end() -> usize {
    let length = unsafe { CAPTURE_LEN };

    unsafe {
        CAPTURE_PTR = core::ptr::null_mut();
        CAPTURE_CAP = 0;
        CAPTURE_LEN = 0;
    }

    length
}

fn capture_active() -> bool {
    unsafe { !CAPTURE_PTR.is_null() }
}

fn capture_byte(byte: u8) {
    if byte == b'\r' {
        return;
    }

    unsafe {
        if CAPTURE_LEN < CAPTURE_CAP {
            CAPTURE_PTR.add(CAPTURE_LEN).write(byte);
            CAPTURE_LEN += 1;
        }
    }
}

fn uart_try_read_byte() -> Option<u8> {
    if mmio_read(UART_BASE + 0x18) & (1 << 4) != 0 {
        None
    } else {
        Some(unsafe { core::ptr::read_volatile(UART_BASE as *const u8) })
    }
}

fn uart_write(bytes: &[u8]) {
    for &byte in bytes {
        if byte == b'\n' {
            uart_put(b'\r');
        }

        uart_put(byte);
    }

}

fn halt() -> ! {
    loop {
        unsafe {
            core::arch::asm!("wfe", options(nomem, nostack));
        }
    }
}

/// Ищет FDT по магии `0xd00dfeed` в первых 256 МиБ RAM QEMU virt.
fn find_fdt() -> Option<usize> {
    const RAM_START: usize = 0x4000_0000;
    const RAM_END: usize = 0x5000_0000;

    let mut address = RAM_START;

    while address < RAM_END {
        let magic = unsafe { core::ptr::read_volatile(address as *const u32) };

        if magic == 0xd00d_feed {
            return Some(address);
        }

        address += 8;
    }

    None
}

fn uart_number(mut value: usize) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;

    if value == 0 {
        uart_put(b'0');
        return;
    }

    while value > 0 {
        digits[count] = b'0' + (value % 16) as u8;
        if digits[count] > b'9' {
            digits[count] += b'a' - b'9' - 1;
        }
        value /= 16;
        count += 1;
    }

    uart_write(b"0x");

    while count > 0 {
        count -= 1;
        uart_put(digits[count]);
    }
}

unsafe extern "C" {
    static exception_vectors: u8;
}

/// GICv3 на QEMU virt: дистрибьютор и redistributor CPU0.
const GICD_BASE: usize = 0x0800_0000;
const GICR_BASE: usize = 0x080A_0000;
const GICR_SGI: usize = GICR_BASE + 0x1_0000;
const TIMER_IRQ: u32 = 30;

static mut TICKS: u64 = 0;

/// Куча: свободный диапазон после ядра (до DTB).
static mut HEAP_NEXT: u64 = 0;
static mut HEAP_END: u64 = 0;

unsafe extern "C" {
    static __kernel_end: u8;
}

fn align_up(value: u64, alignment: u64) -> u64 {
    if alignment <= 1 {
        return value;
    }

    (value + alignment - 1) & !(alignment - 1)
}

fn init_heap(base: u64, size: u64, dtb: Option<usize>) -> (u64, u64) {
    let kernel_end = core::ptr::addr_of!(__kernel_end) as u64;
    let mut start = align_up(kernel_end.max(base), 4096);
    let mut end = align_up(base + size, 4096);

    if let Some(address) = dtb {
        if let Some(total) = fdt::total_size(unsafe {
            core::slice::from_raw_parts(address as *const u8, 8)
        }) {
            let dtb_start = (address as u64) & !0xfff;
            let dtb_end = align_up(address as u64 + total as u64, 4096);

            if dtb_start > start && dtb_start < end {
                end = dtb_start;
            }

            let _ = dtb_end;
        }
    }

    if start >= end {
        start = kernel_end;
        end = kernel_end;
    }

    unsafe {
        HEAP_NEXT = start;
        HEAP_END = end;
    }

    (start, end)
}

fn allocate(size: u64, alignment: u64) -> Option<u64> {
    unsafe {
        let aligned = align_up(HEAP_NEXT, alignment.max(8));
        let next = aligned.checked_add(align_up(size, 8))?;

        if next > HEAP_END {
            return None;
        }

        HEAP_NEXT = next;
        Some(aligned)
    }
}

fn mmio_write(address: usize, value: u32) {
    unsafe {
        core::ptr::write_volatile(address as *mut u32, value);
    }
}

fn mmio_read(address: usize) -> u32 {
    unsafe { core::ptr::read_volatile(address as *const u32) }
}

fn init_gic() {
    // ARE_NS (bit 4) + EnableGrp1NS (bit 1).
    mmio_write(GICD_BASE, 0);
    mmio_write(GICD_BASE, 0x12);

    // Будим redistributor CPU0.
    let mut waker = mmio_read(GICR_BASE + 0x14);
    waker &= !2;
    mmio_write(GICR_BASE + 0x14, waker);

    while mmio_read(GICR_BASE + 0x14) & 4 != 0 {}

    let bit = 1u32 << (TIMER_IRQ % 32);
    mmio_write(GICR_SGI + 0x0080, bit); // IGROUPR0: group1
    mmio_write(GICR_SGI + 0x0100, bit); // ISENABLER0

    unsafe {
        core::ptr::write_volatile((GICR_SGI + 0x400 + TIMER_IRQ as usize) as *mut u8, 0xa0);
        core::arch::asm!("msr icc_sre_el1, {value}", value = in(reg) 1u64);
        core::arch::asm!("isb");
        core::arch::asm!("msr icc_pmr_el1, {value}", value = in(reg) 0xffu64);
        core::arch::asm!("msr icc_igrpen1_el1, {value}", value = in(reg) 1u64);
        core::arch::asm!("isb");
    }
}

fn init_timer() {
    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency);
    }

    let interval = (frequency / 100).max(1);

    unsafe {
        core::arch::asm!("msr cntp_ctl_el0, {zero}", zero = in(reg) 0u64);
        core::arch::asm!("msr cntp_tval_el0, {value}", value = in(reg) interval);
        core::arch::asm!("msr cntp_ctl_el0, {one}", one = in(reg) 1u64);
        core::arch::asm!("isb");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn irq_handler() {
    let acknowledge: u64;
    unsafe {
        core::arch::asm!("mrs {}, icc_iar1_el1", out(reg) acknowledge);
    }

    let irq = (acknowledge & 0x00ff_ffff) as u32;

    if irq == TIMER_IRQ {
        unsafe {
            TICKS += 1;
        }

        let frequency: u64;
        unsafe {
            core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency);
        }
        let interval = (frequency / 100).max(1);
        unsafe {
            core::arch::asm!("msr cntp_tval_el0, {value}", value = in(reg) interval);
        }
    }

    if irq < 1020 {
        unsafe {
            core::arch::asm!("msr icc_eoir1_el1, {value}", value = in(reg) acknowledge);
        }
    }
}

fn install_exceptions() {
    unsafe {
        core::arch::asm!(
            "msr vbar_el1, {vectors}",
            "isb",
            vectors = in(reg) core::ptr::addr_of!(exception_vectors) as usize,
            options(nostack)
        );
    }
}

static mut EXIT_CODE: i32 = 0;
static mut EXPECT_FAULT: bool = false;

#[derive(Clone, Copy)]
struct FileDescriptor {
    inode: u32,
    offset: u64,
    used: bool,
}

const FD_COUNT: usize = 8;

static mut FILES: [FileDescriptor; FD_COUNT] = [FileDescriptor {
    inode: 0,
    offset: 0,
    used: false,
}; FD_COUNT];

fn fd_allocate(inode: u32) -> i64 {
    for index in 0..FD_COUNT {
        unsafe {
            if !FILES[index].used {
                FILES[index] = FileDescriptor { inode, offset: 0, used: true };
                return (index + 3) as i64;
            }
        }
    }

    -1
}

fn fd_index(fd: u64) -> Option<usize> {
    if fd < 3 || fd >= (FD_COUNT + 3) as u64 {
        return None;
    }

    let index = (fd - 3) as usize;

    unsafe {
        if FILES[index].used {
            Some(index)
        } else {
            None
        }
    }
}

fn copy_user_path(pointer: u64) -> Option<[u8; 256]> {
    if pointer == 0 {
        return None;
    }

    let mut path = [0u8; 256];

    for index in 0..path.len() {
        let byte = unsafe { core::ptr::read_volatile((pointer as usize + index) as *const u8) };

        if byte == 0 {
            return Some(path);
        }

        path[index] = byte;
    }

    None
}

unsafe extern "C" {
    fn exec_enter(entry: u64, stack: u64);
    fn exec_exit();
}

#[unsafe(no_mangle)]
pub extern "C" fn sync_handler(esr: u64, elr: u64, frame: *mut u64) {
    let ec = (esr >> 26) & 0x3f;

    if ec == 0x15 {
        // SVC64: Linux arm64 ABI, номер в x8.
        let registers = unsafe { core::slice::from_raw_parts_mut(frame, 31) };
        let number = registers[8];

        match number {
            56 => {
                // openat(dirfd, path, flags, mode)
                let pointer = registers[1];
                let Some(path) = copy_user_path(pointer) else {
                    registers[0] = u64::MAX;
                    return;
                };

                let length = path.iter().position(|&byte| byte == 0).unwrap_or(0);
                let relative = path[..length].strip_prefix(b"/").unwrap_or(&path[..length]);

                if !mount_filesystem() {
                    registers[0] = u64::MAX;
                    return;
                }

                let filesystem = unsafe {
                    (*core::ptr::addr_of!(FILESYSTEM)).as_ref().unwrap()
                };

                match filesystem.find_inode_path(relative) {
                    Ok(Some(inode)) => {
                        let fd = fd_allocate(inode);
                        registers[0] = if fd < 0 { u64::MAX } else { fd as u64 };
                    }
                    _ => registers[0] = u64::MAX,
                }
            }
            63 => {
                // read(fd, buf, count)
                let fd = registers[0];
                let pointer = registers[1];
                let count = registers[2] as usize;

                let result = match fd_index(fd) {
                    Some(index) => {
                        let filesystem = unsafe {
                            (*core::ptr::addr_of!(FILESYSTEM)).as_ref().unwrap()
                        };
                        let offset = unsafe { FILES[index].offset };
                        let inode = unsafe { FILES[index].inode };

                        if count == 0 || pointer == 0 {
                            u64::MAX
                        } else {
                            let buffer = unsafe {
                                core::slice::from_raw_parts_mut(pointer as *mut u8, count)
                            };

                            match filesystem.read_file(inode, offset, buffer) {
                                Ok(length) => {
                                    unsafe {
                                        FILES[index].offset += length as u64;
                                    }
                                    length as u64
                                }
                                Err(_) => u64::MAX,
                            }
                        }
                    }
                    None => u64::MAX,
                };

                registers[0] = result;
            }
            57 => {
                if let Some(index) = fd_index(registers[0]) {
                    unsafe {
                        FILES[index].used = false;
                    }
                    registers[0] = 0;
                } else {
                    registers[0] = u64::MAX;
                }
            }
            62 => {
                // lseek(fd, offset, whence)
                let fd = registers[0];
                let offset = registers[1] as i64;
                let whence = registers[2];

                if let Some(index) = fd_index(fd) {
                    let filesystem = unsafe {
                        (*core::ptr::addr_of!(FILESYSTEM)).as_ref().unwrap()
                    };
                    let inode = unsafe { FILES[index].inode };
                    let size = filesystem.read_inode(inode).map(|info| info.size as i64).unwrap_or(0);

                    let base = match whence {
                        1 => unsafe { FILES[index].offset as i64 },
                        2 => size,
                        _ => 0,
                    };

                    let result = (base + offset).max(0);

                    unsafe {
                        FILES[index].offset = result as u64;
                    }

                    registers[0] = result as u64;
                } else {
                    registers[0] = u64::MAX;
                }
            }
            169 => {
                // gettimeofday(tv, tz)
                let pointer = registers[0];

                if pointer != 0 {
                    let frequency: u64;
                    let ticks: u64;
                    unsafe {
                        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency);
                        core::arch::asm!("mrs {}, cntpct_el0", out(reg) ticks);
                    }
                    let frequency = frequency.max(1);
                    let seconds = ticks / frequency;
                    let micros = (ticks % frequency) * 1_000_000 / frequency;

                    unsafe {
                        (pointer as *mut u64).write_volatile(seconds);
                        ((pointer + 8) as *mut u64).write_volatile(micros);
                    }
                }

                registers[0] = 0;
            }
            172 => {
                registers[0] = 1;
            }
            214 => {
                // brk для plibc malloc: отдельная область 1 МиБ.
                static mut PROGRAM_HEAP: u64 = 0;
                static mut PROGRAM_BREAK: u64 = 0;

                unsafe {
                    if PROGRAM_HEAP == 0 {
                        if let Some(memory) = allocate(1024 * 1024, 4096) {
                            PROGRAM_HEAP = memory;
                            PROGRAM_BREAK = memory;
                        } else {
                            registers[0] = u64::MAX;
                            return;
                        }
                    }

                    let address = registers[0];

                    if address == 0 {
                        registers[0] = PROGRAM_BREAK;
                    } else if address >= PROGRAM_HEAP && address <= PROGRAM_HEAP + 1024 * 1024 {
                        PROGRAM_BREAK = address;
                        registers[0] = address;
                    } else {
                        registers[0] = PROGRAM_BREAK;
                    }
                }
            }
            64 => {
                let fd = registers[0];
                let pointer = registers[1];
                let length = registers[2];

                if (fd == 1 || fd == 2) && pointer != 0 && length < 1 << 20 {
                    let bytes = unsafe {
                        core::slice::from_raw_parts(pointer as *const u8, length as usize)
                    };
                    uart_write(bytes);
                    registers[0] = length;
                } else {
                    registers[0] = u64::MAX;
                }
            }
            93 => {
                let code = registers[0] as i32;
                unsafe {
                    EXIT_CODE = code;
                    exec_exit();
                }
            }
            _ => {
                registers[0] = u64::MAX;
            }
        }

        return;
    }

    if ec == 0x25 && unsafe { EXPECT_FAULT } {
        let far: u64;
        unsafe {
            core::arch::asm!("mrs {}, far_el1", out(reg) far);
            EXPECT_FAULT = false;
            core::arch::asm!("msr elr_el1, {}", in(reg) elr + 4);
        }

        uart_write(b"pagefault: caught data abort at 0x");
        print_u64(far);
        uart_write(b", recovered\n");
        return;
    }

    exception_handler(esr, elr, 0, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn exception_handler(esr: u64, elr: u64, far: u64, index: u64) -> ! {
    uart_write(b"\nEXCEPTION vector ");
    uart_number(index as usize);
    uart_write(b"\n  ESR=");
    uart_number(esr as usize);
    uart_write(b" ELR=");
    uart_number(elr as usize);
    uart_write(b" FAR=");
    uart_number(far as usize);
    let sp: u64;
    unsafe {
        core::arch::asm!("mov {}, sp", out(reg) sp);
    }
    uart_write(b" SP=");
    uart_number(sp as usize);
    uart_write(b"\n");
    halt()
}

fn print_u64(mut value: u64) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;

    if value == 0 {
        uart_put(b'0');
        return;
    }

    while value > 0 {
        digits[count] = b'0' + (value % 10) as u8;
        value /= 10;
        count += 1;
    }

    while count > 0 {
        count -= 1;
        uart_put(digits[count]);
    }
}

const VIRTIO_MMIO_BASE: usize = 0x0a00_0000;
const VIRTIO_MMIO_STRIDE: usize = 0x200;
const VIRTIO_MMIO_SLOTS: usize = 32;

fn virtio_scan() {
    for slot in 0..VIRTIO_MMIO_SLOTS {
        let base = VIRTIO_MMIO_BASE + slot * VIRTIO_MMIO_STRIDE;
        let magic = mmio_read(base + 0x000);
        let version = mmio_read(base + 0x004);
        let device = mmio_read(base + 0x008);
        let vendor = mmio_read(base + 0x00c);

        if magic != 0x7472_6976 {
            continue;
        }

        uart_write(b"virtio slot ");
        print_u64(slot as u64);
        uart_write(b": version=");
        print_u64(version as u64);
        uart_write(b" device=");
        print_u64(device as u64);
        uart_write(b" vendor=");
        uart_number(vendor as usize);
        uart_write(b"\n");
    }
}

static mut BLK_BASE: usize = 0;
static mut BLK_QUEUE: u64 = 0;
static mut BLK_NUM: u16 = 0;
static mut BLK_USED_OFFSET: usize = 0;
static mut BLK_REQUEST: u64 = 0;
static mut BLK_AVAIL_INDEX: u16 = 0;
static mut BLK_USED_INDEX: u16 = 0;
static mut BLK_READY: bool = false;

fn mmio_write8(address: usize, value: u8) {
    unsafe {
        core::ptr::write_volatile(address as *mut u8, value);
    }
}

fn blk_status(value: u8) {
    unsafe {
        mmio_write8(BLK_BASE + 0x070, value);
    }
}

fn virtio_blk_init() -> bool {
    if unsafe { BLK_READY && BLK_BASE != 0 } {
        return true;
    }

    unsafe {
        BLK_READY = false;
    }

    let mut base = 0usize;

    for slot in 0..VIRTIO_MMIO_SLOTS {
        let candidate = VIRTIO_MMIO_BASE + slot * VIRTIO_MMIO_STRIDE;

        if mmio_read(candidate) == 0x7472_6976
            && mmio_read(candidate + 0x008) == 2
        {
            base = candidate;
            break;
        }
    }

    if base == 0 {
        return false;
    }

    unsafe {
        BLK_BASE = base;
    }

    // Сброс и инициализация драйвера.
    blk_status(0);
    for _ in 0..1000 {
        core::hint::spin_loop();
    }

    blk_status(1); // ACKNOWLEDGE
    blk_status(1 | 2); // ACKNOWLEDGE | DRIVER

    mmio_write(base + 0x014, 0);
    let _host_features = mmio_read(base + 0x010);
    mmio_write(base + 0x024, 0);
    mmio_write(base + 0x020, 0); // guest features = 0

    mmio_write(base + 0x030, 0); // queue 0
    let maximum = mmio_read(base + 0x034) as u16;
    let number = maximum.min(8).max(2);

    mmio_write(base + 0x038, number as u32);
    mmio_write(base + 0x03c, 4096); // QueueAlign
    mmio_write(base + 0x028, 4096); // GuestPageSize

    let Some(queue) = allocate(16384, 4096) else {
        return false;
    };

    unsafe {
        core::ptr::write_bytes(queue as *mut u8, 0, 16384);
    }

    let descriptors = number as usize * 16;
    let available = 6 + 2 * number as usize;
    let used_offset = align_up((descriptors + available) as u64, 4096) as usize;

    mmio_write(base + 0x040, (queue / 4096) as u32); // QueuePFN
    blk_status(1 | 2 | 4); // DRIVER_OK

    unsafe {
        BLK_QUEUE = queue;
        BLK_NUM = number;
        BLK_USED_OFFSET = used_offset;
        BLK_AVAIL_INDEX = 0;
        BLK_USED_INDEX = 0;
    }

    // Буфер запроса: заголовок (16) + сектор (512) + статус (1).
    match allocate(4096, 4096) {
        Some(request) => unsafe {
            BLK_REQUEST = request;
            core::ptr::write_bytes(request as *mut u8, 0, 4096);
            BLK_READY = true;
            true
        },
        None => false,
    }
}

#[derive(Clone, Copy)]
struct SavedBlk {
    base: usize,
    queue: u64,
    number: u16,
    used_offset: usize,
    avail_index: u16,
    used_index: u16,
    request: u64,
}

static mut SAVED_BLK: Option<SavedBlk> = None;

fn virtio_blk_set_globals(base: usize, queue: u64, number: u16, request: u64, used_offset: usize) {
    unsafe {
        BLK_BASE = base;
        BLK_QUEUE = queue;
        BLK_NUM = number;
        BLK_USED_OFFSET = used_offset;
        BLK_AVAIL_INDEX = 0;
        BLK_USED_INDEX = 0;
        BLK_REQUEST = request;
        BLK_READY = true;
    }
}

/// Переключает драйвер на второй virtio-blk (для установщика).
fn virtio_blk_swap_saved() {
    unsafe {
        if let Some(saved) = core::ptr::read(core::ptr::addr_of!(SAVED_BLK)) {
            let current = SavedBlk {
                base: BLK_BASE,
                queue: BLK_QUEUE,
                number: BLK_NUM,
                used_offset: BLK_USED_OFFSET,
                avail_index: BLK_AVAIL_INDEX,
                used_index: BLK_USED_INDEX,
                request: BLK_REQUEST,
            };

            BLK_BASE = saved.base;
            BLK_QUEUE = saved.queue;
            BLK_NUM = saved.number;
            BLK_USED_OFFSET = saved.used_offset;
            BLK_AVAIL_INDEX = saved.avail_index;
            BLK_USED_INDEX = saved.used_index;
            BLK_REQUEST = saved.request;
            BLK_READY = true;
            SAVED_BLK = Some(current);
        }
    }
}

fn virtio_blk_use_second() -> bool {
    if unsafe { core::ptr::read(core::ptr::addr_of!(SAVED_BLK)).is_some() } {
        virtio_blk_swap_saved();
        return true;
    }

    let first = unsafe { BLK_BASE };
    let mut base = 0usize;

    for slot in 0..VIRTIO_MMIO_SLOTS {
        let candidate = VIRTIO_MMIO_BASE + slot * VIRTIO_MMIO_STRIDE;

        if mmio_read(candidate) == 0x7472_6976
            && mmio_read(candidate + 0x008) == 2
            && candidate != first
        {
            base = candidate;
            break;
        }
    }

    if base == 0 {
        return false;
    }

    unsafe {
        SAVED_BLK = Some(SavedBlk {
            base: BLK_BASE,
            queue: BLK_QUEUE,
            number: BLK_NUM,
            used_offset: BLK_USED_OFFSET,
            avail_index: BLK_AVAIL_INDEX,
            used_index: BLK_USED_INDEX,
            request: BLK_REQUEST,
        });
    }

    mmio_write8(base + 0x070, 0);
    for _ in 0..1000 {
        core::hint::spin_loop();
    }
    mmio_write8(base + 0x070, 1);
    mmio_write8(base + 0x070, 1 | 2);
    mmio_write(base + 0x014, 0);
    mmio_write(base + 0x024, 0);
    mmio_write(base + 0x020, 0);

    mmio_write(base + 0x030, 0);
    let maximum = mmio_read(base + 0x034) as u16;
    let number = maximum.min(8).max(2);
    mmio_write(base + 0x038, number as u32);
    mmio_write(base + 0x03c, 4096);
    mmio_write(base + 0x028, 4096);

    let Some(queue) = allocate(16384, 4096) else {
        return false;
    };
    let Some(request) = allocate(4096, 4096) else {
        return false;
    };
    unsafe {
        core::ptr::write_bytes(queue as *mut u8, 0, 16384);
        core::ptr::write_bytes(request as *mut u8, 0, 4096);
    }

    mmio_write(base + 0x040, (queue / 4096) as u32);
    mmio_write8(base + 0x070, 1 | 2 | 4);

    virtio_blk_set_globals(base, queue, number, request, 4096);
    true
}

fn virtio_blk_restore_first() {
    unsafe {
        if let Some(saved) = core::ptr::read(core::ptr::addr_of!(SAVED_BLK)) {
            virtio_blk_set_globals(
                saved.base,
                saved.queue,
                saved.number,
                saved.request,
                saved.used_offset,
            );
            BLK_AVAIL_INDEX = saved.avail_index;
            BLK_USED_INDEX = saved.used_index;
            SAVED_BLK = None;
        }
    }
}

fn virtio_blk_capacity() -> u64 {
    if unsafe { BLK_BASE } == 0 {
        return 0;
    }

    let low = mmio_read(unsafe { BLK_BASE } + 0x100) as u64;
    let high = mmio_read(unsafe { BLK_BASE } + 0x104) as u64;
    (high << 32) | low
}

/// Выполняет запрос virtio-blk (0 — чтение, 1 — запись).
fn virtio_blk_request(write: bool, lba: u64, buffer: &mut [u8; 512]) -> bool {
    if !virtio_blk_init() {
        return false;
    }

    let queue = unsafe { BLK_QUEUE };
    let number = unsafe { BLK_NUM };
    let request = unsafe { BLK_REQUEST };
    let status_address = request + 16 + 512;

    unsafe {
        core::ptr::write_bytes(request as *mut u8, 0, 16);

        if write {
            core::ptr::copy_nonoverlapping(buffer.as_ptr(), (request + 16) as *mut u8, 512);
        }

        ((request) as *mut u32).write_volatile(if write { 1 } else { 0 });
        ((request + 8) as *mut u64).write_volatile(lba);
        (status_address as *mut u8).write_volatile(0xff);
    }

    let descriptor = queue as *mut u8;

    unsafe {
        (descriptor as *mut u64).write_volatile(request);
        (descriptor.add(8) as *mut u32).write_volatile(16);
        (descriptor.add(12) as *mut u16).write_volatile(1); // NEXT
        (descriptor.add(14) as *mut u16).write_volatile(1);

        let data = descriptor.add(16);
        (data as *mut u64).write_volatile(request + 16);
        (data.add(8) as *mut u32).write_volatile(512);
        (data.add(12) as *mut u16).write_volatile(if write { 1 } else { 3 }); // NEXT [+WRITE]
        (data.add(14) as *mut u16).write_volatile(2);

        let status = descriptor.add(32);
        (status as *mut u64).write_volatile(status_address);
        (status.add(8) as *mut u32).write_volatile(1);
        (status.add(12) as *mut u16).write_volatile(2); // WRITE
        (status.add(14) as *mut u16).write_volatile(0);
    }

    let available = (queue + number as u64 * 16) as *mut u8;
    let available_index = unsafe { BLK_AVAIL_INDEX };
    let ring = (available_index % number) as usize;

    unsafe {
        (available.add(2) as *mut u16)
            .write_volatile(available_index.wrapping_add(1));
        (available.add(4 + ring * 2) as *mut u16).write_volatile(0);
        BLK_AVAIL_INDEX = available_index.wrapping_add(1);
    }

    mmio_write(unsafe { BLK_BASE } + 0x050, 0);

    let used = (queue + unsafe { BLK_USED_OFFSET } as u64) as *mut u8;
    let last = unsafe { BLK_USED_INDEX };
    let start: u64;

    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
    }

    loop {
        let index = unsafe { (used.add(2) as *const u16).read_volatile() };

        if index != last {
            unsafe {
                BLK_USED_INDEX = index;
            }
            break;
        }

        let now: u64;
        unsafe {
            core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
        }

        if now.wrapping_sub(start) > 1_000_000_000 {
            return false;
        }

        core::hint::spin_loop();
    }

    let status = unsafe { (status_address as *const u8).read_volatile() };

    if !write {
        unsafe {
            core::ptr::copy_nonoverlapping(
                (request + 16) as *const u8,
                buffer.as_mut_ptr(),
                512,
            );
        }
    }

    status == 0
}

fn virtio_blk_read(lba: u64, out: &mut [u8; 512]) -> bool {
    virtio_blk_request(false, lba, out)
}

fn virtio_blk_write(lba: u64, data: &mut [u8; 512]) -> bool {
    virtio_blk_request(true, lba, data)
}

const VIRTIO_NET_RX_QUEUE: usize = 0;
const VIRTIO_NET_TX_QUEUE: usize = 1;
const NET_QUEUE_SIZE: u16 = 4;
const NET_BUFFER_SIZE: usize = 2048;

static mut NET_BASE: usize = 0;
static mut NET_MAC: [u8; 6] = [0; 6];
static mut NET_READY: bool = false;
static mut NET_RX_QUEUE: u64 = 0;
static mut NET_TX_QUEUE: u64 = 0;
static mut NET_RX_BUFFERS: u64 = 0;
static mut NET_TX_BUFFER: u64 = 0;
static mut NET_RX_AVAIL: u16 = NET_QUEUE_SIZE;
static mut NET_RX_USED: u16 = 0;
static mut NET_TX_AVAIL: u16 = 0;

static mut NET_MODERN: bool = false;
static mut NET_NUM: u16 = NET_QUEUE_SIZE;
static mut NET_RX_DESC: u64 = 0;
static mut NET_RX_AVAIL_PTR: u64 = 0;
static mut NET_RX_USED_PTR: u64 = 0;
static mut NET_TX_DESC: u64 = 0;
static mut NET_TX_AVAIL_PTR: u64 = 0;
static mut NET_TX_USED_PTR: u64 = 0;

/// Настраивает очередь: modern (QueueReady + split-адреса) или legacy
/// (QueuePFN + непрерывная область).
fn net_queue_setup(queue: usize, number: u16) -> Option<(u64, u64, u64)> {
    let base = unsafe { NET_BASE };
    mmio_write(base + 0x030, queue as u32);

    if unsafe { NET_MODERN } {
        let maximum = mmio_read(base + 0x034) as u16;
        let count = number.min(maximum).max(2);
        mmio_write(base + 0x038, count as u32);

        let desc = allocate(count as u64 * 16, 16)?;
        let avail = allocate(6 + 2 * count as u64, 2)?;
        let used = allocate(6 + 8 * count as u64, 4)?;

        unsafe {
            core::ptr::write_bytes(desc as *mut u8, 0, count as usize * 16);
            core::ptr::write_bytes(avail as *mut u8, 0, 6 + 2 * count as usize);
            core::ptr::write_bytes(used as *mut u8, 0, 6 + 8 * count as usize);
        }

        mmio_write(base + 0x080, desc as u32);
        mmio_write(base + 0x084, (desc >> 32) as u32);
        mmio_write(base + 0x090, avail as u32);
        mmio_write(base + 0x094, (avail >> 32) as u32);
        mmio_write(base + 0x0a0, used as u32);
        mmio_write(base + 0x0a4, (used >> 32) as u32);
        mmio_write(base + 0x044, 1); // QueueReady

        unsafe {
            NET_NUM = count;
        }

        return Some((desc, avail, used));
    }

    mmio_write(base + 0x038, number as u32);
    mmio_write(base + 0x03c, 4096);
    mmio_write(base + 0x028, 4096);

    let memory = allocate(16384, 4096)?;
    unsafe {
        core::ptr::write_bytes(memory as *mut u8, 0, 16384);
    }

    mmio_write(base + 0x040, (memory / 4096) as u32);

    let desc = memory;
    let avail = memory + number as u64 * 16;
    let used = memory + 4096;

    unsafe {
        NET_NUM = number;
    }

    Some((desc, avail, used))
}

fn virtio_net_init() -> bool {
    if unsafe { NET_READY } {
        return true;
    }

    let mut base = 0usize;

    for slot in 0..VIRTIO_MMIO_SLOTS {
        let candidate = VIRTIO_MMIO_BASE + slot * VIRTIO_MMIO_STRIDE;

        if mmio_read(candidate) == 0x7472_6976 && mmio_read(candidate + 0x008) == 1 {
            base = candidate;
            break;
        }
    }

    if base == 0 {
        return false;
    }

    unsafe {
        NET_BASE = base;
    }

    let version = mmio_read(base + 0x004);
    unsafe {
        NET_MODERN = version == 2;
    }

    mmio_write(base + 0x070, 0);
    for _ in 0..1000 {
        core::hint::spin_loop();
    }

    mmio_write(base + 0x070, 1);
    mmio_write(base + 0x070, 1 | 2);

    mmio_write(base + 0x014, 0);
    let host_low = mmio_read(base + 0x010);
    let guest_low = host_low & (1 << 5); // VIRTIO_NET_F_MAC

    if unsafe { NET_MODERN } {
        mmio_write(base + 0x024, 0);
        mmio_write(base + 0x020, guest_low);
        mmio_write(base + 0x024, 1);
        mmio_write(base + 0x020, 1); // VIRTIO_F_VERSION_1
        mmio_write(base + 0x070, 1 | 2 | 8);
    } else {
        mmio_write(base + 0x024, 0);
        mmio_write(base + 0x020, 0);
    }

    for index in 0..6 {
        unsafe {
            NET_MAC[index] = core::ptr::read_volatile((base + 0x100 + index) as *const u8);
        }
    }

    let Some((rx_desc, rx_avail, rx_used)) = net_queue_setup(VIRTIO_NET_RX_QUEUE, NET_QUEUE_SIZE) else {
        return false;
    };
    let Some(rx_buffers) = allocate((NET_QUEUE_SIZE as u64) * (NET_BUFFER_SIZE as u64), 16) else {
        return false;
    };
    unsafe {
        core::ptr::write_bytes(rx_buffers as *mut u8, 0, NET_QUEUE_SIZE as usize * NET_BUFFER_SIZE);
    }

    for index in 0..NET_QUEUE_SIZE as usize {
        unsafe {
            let entry = (rx_desc + (index * 16) as u64) as *mut u8;
            (entry as *mut u64).write_volatile(rx_buffers + (index * NET_BUFFER_SIZE) as u64);
            (entry.add(8) as *mut u32).write_volatile(NET_BUFFER_SIZE as u32);
            (entry.add(12) as *mut u16).write_volatile(2); // WRITE
            (entry.add(14) as *mut u16).write_volatile(0);
        }
    }

    unsafe {
        (rx_avail as *mut u16).write_volatile(0);
        ((rx_avail + 2) as *mut u16).write_volatile(NET_QUEUE_SIZE);

        for index in 0..NET_QUEUE_SIZE as usize {
            ((rx_avail + 4 + (index * 2) as u64) as *mut u16).write_volatile(index as u16);
        }
    }

    let Some((tx_desc, tx_avail, tx_used)) = net_queue_setup(VIRTIO_NET_TX_QUEUE, NET_QUEUE_SIZE) else {
        return false;
    };
    let Some(tx_buffer) = allocate(NET_BUFFER_SIZE as u64, 16) else {
        return false;
    };
    unsafe {
        core::ptr::write_bytes(tx_buffer as *mut u8, 0, NET_BUFFER_SIZE);
    }

    mmio_write(base + 0x070, 1 | 2 | 8 | 4);
    unsafe {
        core::arch::asm!("dsb sy");
    }
    mmio_write(base + 0x050, VIRTIO_NET_RX_QUEUE as u32);

    unsafe {
        NET_RX_DESC = rx_desc;
        NET_RX_AVAIL_PTR = rx_avail;
        NET_RX_USED_PTR = rx_used;
        NET_TX_DESC = tx_desc;
        NET_TX_AVAIL_PTR = tx_avail;
        NET_TX_USED_PTR = tx_used;
        NET_RX_BUFFERS = rx_buffers;
        NET_TX_BUFFER = tx_buffer;
        NET_RX_AVAIL = NET_QUEUE_SIZE;
        NET_RX_USED = 0;
        NET_TX_AVAIL = 0;
        NET_READY = true;
    }

    true
}

fn net_send_frame(frame: &[u8]) {
    const HEADER: usize = 10;

    unsafe {
        core::ptr::write_bytes(NET_TX_BUFFER as *mut u8, 0, HEADER);
        core::ptr::copy_nonoverlapping(
            frame.as_ptr(),
            (NET_TX_BUFFER + HEADER as u64) as *mut u8,
            frame.len().min(NET_BUFFER_SIZE - HEADER),
        );
    }

    let descriptor = unsafe { NET_TX_DESC } as *mut u8;

    unsafe {
        (descriptor as *mut u64).write_volatile(NET_TX_BUFFER);
        (descriptor.add(8) as *mut u32).write_volatile((frame.len() + HEADER) as u32);
        (descriptor.add(12) as *mut u16).write_volatile(0);
        (descriptor.add(14) as *mut u16).write_volatile(0);
    }

    let available = unsafe { NET_TX_AVAIL_PTR } as *mut u8;
    let index = unsafe { NET_TX_AVAIL };

    unsafe {
        (available.add(2) as *mut u16).write_volatile(index.wrapping_add(1));
        (available.add(4 + (index as usize % NET_QUEUE_SIZE as usize) * 2) as *mut u16)
            .write_volatile(0);
        NET_TX_AVAIL = index.wrapping_add(1);
        core::arch::asm!("dsb sy");
    }

    mmio_write(unsafe { NET_BASE } + 0x050, VIRTIO_NET_TX_QUEUE as u32);
}

fn net_diag() {
    if !virtio_net_init() {
        uart_write(b"netdiag: init failed\n");
        return;
    }

    let base = unsafe { NET_BASE };
    uart_write(b"netdiag: version=");
    print_u64(mmio_read(base + 0x004) as u64);
    uart_write(b" modern=");
    print_u64(unsafe { NET_MODERN } as u64);
    uart_write(b" tx_used_addr=");
    uart_number(unsafe { NET_TX_USED_PTR } as usize);
    uart_write(b"\n");

    net_send_arp();

    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency);
    }

    let start: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
    }

    loop {
        let now: u64;
        unsafe {
            core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
        }

        if now.wrapping_sub(start) > frequency / 10 {
            break;
        }
    }

    let tx_used = unsafe {
        (NET_TX_USED_PTR as *const u8 as *const u16).add(1).read_volatile()
    };

    uart_write(b"netdiag: tx used idx=");
    print_u64(tx_used as u64);
    uart_write(b" avail=");
    print_u64(unsafe { NET_TX_AVAIL } as u64);
    uart_write(b"\n");
}

fn net_send_arp() {
    let mac = unsafe { core::ptr::read(core::ptr::addr_of!(NET_MAC)) };
    let mut frame = [0u8; 60];
    frame[0..6].copy_from_slice(&[0xff; 6]);
    frame[6..12].copy_from_slice(&mac);
    frame[12] = 0x08;
    frame[13] = 0x06;
    frame[14] = 0x00;
    frame[15] = 0x01;
    frame[16] = 0x08;
    frame[17] = 0x00;
    frame[18] = 6;
    frame[19] = 4;
    frame[20] = 0;
    frame[21] = 1;
    frame[22..28].copy_from_slice(&mac);
    frame[28..32].copy_from_slice(&[10, 0, 2, 15]);
    frame[32..38].copy_from_slice(&[0; 6]);
    frame[38..42].copy_from_slice(&[10, 0, 2, 2]);

    net_send_frame(&frame);
}

fn net_receive() -> Option<(u64, u64)> {
    let used = unsafe { NET_RX_USED_PTR } as *mut u8;
    let used_index = unsafe { (used.add(2) as *const u16).read_volatile() };

    if used_index == unsafe { NET_RX_USED } {
        return None;
    }

    let last = unsafe { NET_RX_USED };
    let slot = last as usize % NET_QUEUE_SIZE as usize;
    let entry = unsafe { used.add(4 + slot * 8) };
    let descriptor_index = unsafe { (entry as *const u32).read_volatile() } as usize;
    let length = unsafe { (entry.add(4) as *const u32).read_volatile() } as usize;
    let buffer = unsafe { NET_RX_BUFFERS } + (descriptor_index * NET_BUFFER_SIZE) as u64;

    let available = unsafe { NET_RX_AVAIL_PTR } as *mut u8;
    let index = unsafe { NET_RX_AVAIL };

    unsafe {
        (available.add(2) as *mut u16).write_volatile(index.wrapping_add(1));
        (available.add(4 + (index as usize % NET_QUEUE_SIZE as usize) * 2) as *mut u16)
            .write_volatile(descriptor_index as u16);
        NET_RX_AVAIL = index.wrapping_add(1);
        NET_RX_USED = last.wrapping_add(1);
    }

    mmio_write(unsafe { NET_BASE } + 0x050, VIRTIO_NET_RX_QUEUE as u32);
    Some((buffer, length as u64))
}

fn net_poll() -> bool {
    let Some((buffer, length)) = net_receive() else {
        return false;
    };

    let length = length as usize;
    let raw = unsafe { core::slice::from_raw_parts(buffer as *const u8, length.min(NET_BUFFER_SIZE)) };
    let data = if raw.len() > 10 { &raw[10..] } else { &[][..] };

    uart_write(b"frame: len=");
    print_u64(length as u64);
    uart_write(b" type=");
    uart_number(((data.get(12).copied().unwrap_or(0) as usize) << 8)
        | data.get(13).copied().unwrap_or(0) as usize);

    if data.len() >= 42 && data[12] == 0x08 && data[13] == 0x06 {
        uart_write(b" ARP reply from ");
        for index in 0..4 {
            print_u64(data[28 + index] as u64);
            if index < 3 {
                uart_put(b'.');
            }
        }
        uart_write(b" mac ");
        for index in 0..6 {
            uart_number(data[22 + index] as usize);
            uart_put(b' ');
        }
    }

    uart_write(b"\n");
    true
}

struct VirtioBlock;

impl ext4::BlockDevice for VirtioBlock {
    fn read_sector(
        &self,
        lba: u32,
        buffer: &mut [u8; ext4::SECTOR_SIZE],
    ) -> Result<(), ext4::Ext4Error> {
        if virtio_blk_read(lba as u64, buffer) {
            Ok(())
        } else {
            Err(ext4::Ext4Error::Io)
        }
    }

    fn write_sector(
        &self,
        lba: u32,
        buffer: &[u8; ext4::SECTOR_SIZE],
    ) -> Result<(), ext4::Ext4Error> {
        let mut copy = *buffer;

        if virtio_blk_write(lba as u64, &mut copy) {
            Ok(())
        } else {
            Err(ext4::Ext4Error::Io)
        }
    }
}

static BLOCK_DEVICE: VirtioBlock = VirtioBlock;
static mut FILESYSTEM: Option<ext4::Ext4<'static, VirtioBlock>> = None;

/// Читает файл с ext4-раздела в буфер (для auth и системных настроек).
pub(crate) fn read_system_file(path: &[u8], out: &mut [u8]) -> Option<usize> {
    if !mount_filesystem() {
        return None;
    }

    let filesystem = unsafe { (*core::ptr::addr_of!(FILESYSTEM)).as_ref()? };
    let inode = filesystem.find_inode_path(path).ok()??;
    let info = filesystem.read_inode(inode).ok()?;

    if info.is_directory {
        return None;
    }

    let mut offset = 0u64;

    while (offset as usize) < out.len() {
        match filesystem.read_file(inode, offset, &mut out[offset as usize..]) {
            Ok(0) => break,
            Ok(count) => offset += count as u64,
            Err(_) => return None,
        }
    }

    Some(offset as usize)
}

fn mount_filesystem() -> bool {
    if unsafe { core::ptr::addr_of!(FILESYSTEM).as_ref() }
        .map(|fs| fs.is_some())
        .unwrap_or(false)
    {
        return true;
    }

    let device: &'static VirtioBlock = &BLOCK_DEVICE;

    if unsafe { !SELECTED_VALID } {
        scan_partitions();
    }

    if unsafe { !SELECTED_VALID } {
        uart_write(b"ext4: no ext4 partition found\n");
        return false;
    }

    let (index, start, sectors) = unsafe {
        (SELECTED_DEVICE as usize, SELECTED_START, SELECTED_SECTORS)
    };

    if !blk_activate(index) {
        uart_write(b"ext4: mount failed: no block device\n");
        return false;
    }

    match ext4::Ext4::mount_read_write(device, start, sectors) {
        Ok(filesystem) => {
            unsafe {
                FILESYSTEM = Some(filesystem);
            }
            true
        }
        Err(_) => {
            uart_write(b"ext4: mount failed: invalid superblock\n");
            false
        }
    }
}

fn ext4_list() {
    if !mount_filesystem() {
        return;
    }

    let filesystem = unsafe {
        (*core::ptr::addr_of!(FILESYSTEM)).as_ref().unwrap()
    };

    uart_write(b"ext4: block size=");
    print_u64(filesystem.block_size() as u64);
    uart_write(b", blocks=");
    print_u64(filesystem.blocks_count());
    uart_write(b", inodes=");
    print_u64(filesystem.inodes_count() as u64);
    uart_write(b"\n");

    let result = filesystem.for_each_directory_entry(2, |_inode, name, file_type| {
        uart_write(if file_type == 2 { b"DIR  " } else { b"FILE " });
        uart_write(name);
        uart_write(b"\n");
        true
    });

    if result.is_err() {
        uart_write(b"ext4: directory read failed\n");
    }
}

fn ext4_cat(name: &[u8]) {
    if !mount_filesystem() {
        return;
    }

    let name = name.strip_prefix(b"/").unwrap_or(name);

    let filesystem = unsafe {
        (*core::ptr::addr_of!(FILESYSTEM)).as_ref().unwrap()
    };

    let inode = match filesystem.find_directory_entry(2, name) {
        Ok(Some(inode)) => inode,
        Ok(None) => {
            uart_write(b"cat: file not found\n");
            return;
        }
        Err(_) => {
            uart_write(b"cat: lookup failed\n");
            return;
        }
    };

    let Some(buffer_address) = allocate(64 * 1024, 16) else {
        uart_write(b"cat: out of memory\n");
        return;
    };

    let buffer = unsafe {
        core::slice::from_raw_parts_mut(buffer_address as *mut u8, 64 * 1024)
    };

    match filesystem.read_file(inode, 0, buffer) {
        Ok(length) => {
            uart_write(buffer[..length.min(4096)].as_ref());
            uart_write(b"\n");
        }
        Err(_) => uart_write(b"cat: read failed\n"),
    }
}

fn ext4_write_file(argument: &[u8]) {
    let argument = argument.strip_prefix(b"/").unwrap_or(argument);
    if !mount_filesystem() {
        return;
    }

    let filesystem = unsafe {
        (*core::ptr::addr_of!(FILESYSTEM)).as_ref().unwrap()
    };

    let Some(split) = argument.iter().position(|&byte| byte == b' ') else {
        uart_write(b"usage: writefile <name> <text>\n");
        return;
    };

    let name = &argument[..split];
    let text = &argument[split + 1..];

    match filesystem.write_file_path(name, text) {
        Ok(inode) => {
            uart_write(b"written inode=");
            print_u64(inode as u64);
            uart_write(b" bytes=");
            print_u64(text.len() as u64);
            uart_write(b"\n");
        }
        Err(error) => {
            uart_write(b"write failed: ");
            print_u64(error as u64);
            uart_write(b"\n");
        }
    }
}

fn ext4_mkdir(name: &[u8]) {
    let name = name.strip_prefix(b"/").unwrap_or(name);
    if !mount_filesystem() {
        return;
    }

    let filesystem = unsafe {
        (*core::ptr::addr_of!(FILESYSTEM)).as_ref().unwrap()
    };

    match filesystem.mkdir_path(name) {
        Ok(inode) => {
            uart_write(b"mkdir inode=");
            print_u64(inode as u64);
            uart_write(b"\n");
        }
        Err(error) => {
            uart_write(b"mkdir failed: ");
            print_u64(error as u64);
            uart_write(b"\n");
        }
    }
}

const PCI_ECAM_BASE: usize = 0x40_1000_0000;

fn pci_read32(bus: usize, device: usize, function: usize, offset: usize) -> u32 {
    let address = PCI_ECAM_BASE
        | (bus << 20)
        | (device << 15)
        | (function << 12)
        | (offset & 0xffc);

    unsafe { core::ptr::read_volatile(address as *const u32) }
}

fn pci_scan() {
    let mut found = 0usize;

    for bus in 0..2 {
        for device in 0..32 {
            let vendor = pci_read32(bus, device, 0, 0) & 0xffff;

            if vendor == 0xffff {
                continue;
            }

            let id = pci_read32(bus, device, 0, 0);
            let class = pci_read32(bus, device, 0, 0x08);
            found += 1;

            uart_write(b"pci ");
            print_u64(bus as u64);
            uart_put(b':');
            print_u64(device as u64);
            uart_write(b" vendor=");
            uart_number((id & 0xffff) as usize);
            uart_write(b" device=");
            uart_number((id >> 16) as usize);
            uart_write(b" class=");
            uart_number((class >> 24) as usize);
            uart_write(b" subclass=");
            uart_number(((class >> 16) & 0xff) as usize);
            uart_write(b"\n");
        }
    }

    if found == 0 {
        uart_write(b"pci: no devices\n");
    }
}

// ---- virtio-pci (modern) для сети ----

static mut PNET_COMMON: u64 = 0;
static mut PNET_NOTIFY: u64 = 0;
static mut PNET_DEVICE: u64 = 0;
static mut PNET_MAC: [u8; 6] = [0; 6];
static mut PNET_READY: bool = false;
static mut PNET_NUM: u16 = 0;
static mut PNET_RX_DESC: u64 = 0;
static mut PNET_RX_AVAIL: u64 = 0;
static mut PNET_RX_USED: u64 = 0;
static mut PNET_TX_DESC: u64 = 0;
static mut PNET_TX_AVAIL: u64 = 0;
static mut PNET_TX_USED: u64 = 0;
static mut PNET_RX_BUFFERS: u64 = 0;
static mut PNET_TX_BUFFER: u64 = 0;
static mut PNET_RX_AVAIL_IDX: u16 = 0;
static mut PNET_RX_USED_IDX: u16 = 0;
static mut PNET_TX_AVAIL_IDX: u16 = 0;
static mut PNET_TX_NOTIFY: u16 = 0;
static mut PNET_RX_NOTIFY: u16 = 0;

fn pci_config_read(bus: usize, device: usize, function: usize, offset: usize) -> u32 {
    pci_read32(bus, device, function, offset)
}

fn pci_config_write(bus: usize, device: usize, function: usize, offset: usize, value: u32) {
    let address = PCI_ECAM_BASE
        | (bus << 20)
        | (device << 15)
        | (function << 12)
        | (offset & 0xffc);

    unsafe {
        core::ptr::write_volatile(address as *mut u32, value);
    }
}

fn pci_bar(bus: usize, device: usize, function: usize, index: usize) -> u64 {
    let offset = 0x10 + index * 4;
    let low = pci_config_read(bus, device, function, offset);

    if low & 1 != 0 {
        return 0; // I/O BAR
    }

    let mut base = (low & !0xf) as u64;

    if (low >> 1) & 3 == 2 {
        let high = pci_config_read(bus, device, function, offset + 4);
        base |= (high as u64) << 32;
    }

    base
}

fn pci_assign_bar(bus: usize, device: usize, function: usize, index: usize, address: u64) -> u64 {
    let offset = 0x10 + index * 4;
    let original = pci_config_read(bus, device, function, offset);
    let is_64 = (original >> 1) & 3 == 2;

    pci_config_write(bus, device, function, offset, (address as u32 & !0xf) | (original & 0xf));

    if is_64 {
        pci_config_write(bus, device, function, offset + 4, (address >> 32) as u32);
    }

    address
}

fn virtio_pci_cap(bus: usize, device: usize, function: usize) -> Option<(u64, u64, u64)> {
    let status = (pci_config_read(bus, device, function, 0x04) >> 16) as u16;
    if status & (1 << 4) == 0 {
        return None;
    }

    let mut pointer = (pci_config_read(bus, device, function, 0x34) & 0xff) as usize;
    let mut common = 0u64;
    let mut notify = 0u64;
    let mut device_cfg = 0u64;

    for _ in 0..48 {
        if pointer < 0x40 {
            break;
        }

        let header = pci_config_read(bus, device, function, pointer);
        let cap_id = header & 0xff;
        let next = ((header >> 8) & 0xff) as usize;

        if cap_id == 0x09 {
            let cfg_type = ((header >> 24) & 0xff) as u8;
            let bar = (pci_config_read(bus, device, function, pointer + 4) & 0xff) as usize;
            let offset = pci_config_read(bus, device, function, pointer + 8) as u64;
            let _length = pci_config_read(bus, device, function, pointer + 12) as u64;
            let mut base = pci_bar(bus, device, function, bar);

            if base == 0 {
                base = pci_assign_bar(bus, device, function, bar, 0x1000_0000);
            }

            match cfg_type {
                1 => common = base + offset,
                2 => notify = base + offset,
                4 => device_cfg = base + offset,
                _ => {}
            }
        }

        if next == 0 || next == pointer {
            break;
        }

        pointer = next;
    }

    if common == 0 || notify == 0 {
        return None;
    }

    Some((common, notify, device_cfg))
}

fn common_u32(offset: usize) -> u32 {
    unsafe { core::ptr::read_volatile((PNET_COMMON as usize + offset) as *const u32) }
}

fn common_write32(offset: usize, value: u32) {
    unsafe {
        core::ptr::write_volatile((PNET_COMMON as usize + offset) as *mut u32, value);
    }
}

fn common_u16(offset: usize) -> u16 {
    unsafe { core::ptr::read_volatile((PNET_COMMON as usize + offset) as *const u16) }
}

fn common_write16(offset: usize, value: u16) {
    unsafe {
        core::ptr::write_volatile((PNET_COMMON as usize + offset) as *mut u16, value);
    }
}

fn common_u8(offset: usize) -> u8 {
    unsafe { core::ptr::read_volatile((PNET_COMMON as usize + offset) as *const u8) }
}

fn common_write8(offset: usize, value: u8) {
    unsafe {
        core::ptr::write_volatile((PNET_COMMON as usize + offset) as *mut u8, value);
    }
}

fn pci_net_queue(select: u16, number: u16) -> Option<(u64, u64, u64, u16)> {
    common_write16(22, select);
    let maximum = common_u16(24).max(2);
    let count = number.min(maximum).max(2);
    common_write16(24, count);
    common_write16(16, 0xffff); // msix_config = NO_VECTOR
    common_write16(26, 0xffff); // queue_msix_vector = NO_VECTOR

    let desc = allocate(count as u64 * 16, 16)?;
    let avail = allocate(6 + 2 * count as u64, 2)?;
    let used = allocate(6 + 8 * count as u64, 4)?;

    unsafe {
        core::ptr::write_bytes(desc as *mut u8, 0, count as usize * 16);
        core::ptr::write_bytes(avail as *mut u8, 0, 6 + 2 * count as usize);
        core::ptr::write_bytes(used as *mut u8, 0, 6 + 8 * count as usize);
    }

    unsafe {
        core::ptr::write_volatile((PNET_COMMON as usize + 32) as *mut u64, desc);
        core::ptr::write_volatile((PNET_COMMON as usize + 40) as *mut u64, avail);
        core::ptr::write_volatile((PNET_COMMON as usize + 48) as *mut u64, used);
    }

    common_write16(28, 1); // queue_enable
    let notify_offset = common_u16(30);
    Some((desc, avail, used, notify_offset))
}

fn virtio_pci_net_init() -> bool {
    if unsafe { PNET_READY } {
        return true;
    }

    let mut address = None;

    for bus in 0..2 {
        for device in 0..32 {
            let id = pci_config_read(bus, device, 0, 0);
            let vendor = id & 0xffff;
            let product = id >> 16;

            if vendor == 0x1af4 && (product == 0x1041 || product == 0x1000) {
                address = Some((bus, device));
            }
        }
    }

    let Some((bus, device)) = address else {
        uart_write(b"pnet: device not found\n");
        return false;
    };


    // Включаем memory space и bus master.
    let command = pci_config_read(bus, device, 0, 0x04);
    pci_config_write(bus, device, 0, 0x04, command | (1 << 1) | (1 << 2));

    let Some((common, notify, device_cfg)) = virtio_pci_cap(bus, device, 0) else {
        return false;
    };

    unsafe {
        PNET_COMMON = common;
        PNET_NOTIFY = notify;
        PNET_DEVICE = device_cfg;
    }

    common_write8(20, 0); // reset
    common_write8(20, 1); // ACK
    common_write8(20, 1 | 2); // DRIVER

    // features: VERSION_1
    common_write32(8, 1);
    common_write32(12, 1);
    common_write8(20, 1 | 2 | 8); // FEATURES_OK

    let Some((rx_desc, rx_avail, rx_used, rx_notify)) = pci_net_queue(0, NET_QUEUE_SIZE) else {
        return false;
    };
    let Some(rx_buffers) = allocate(NET_QUEUE_SIZE as u64 * NET_BUFFER_SIZE as u64, 16) else {
        return false;
    };
    unsafe {
        core::ptr::write_bytes(rx_buffers as *mut u8, 0, NET_QUEUE_SIZE as usize * NET_BUFFER_SIZE);
    }

    for index in 0..NET_QUEUE_SIZE as usize {
        unsafe {
            let entry = (rx_desc + (index * 16) as u64) as *mut u8;
            (entry as *mut u64).write_volatile(rx_buffers + (index * NET_BUFFER_SIZE) as u64);
            (entry.add(8) as *mut u32).write_volatile(NET_BUFFER_SIZE as u32);
            (entry.add(12) as *mut u16).write_volatile(2);
            (entry.add(14) as *mut u16).write_volatile(0);
        }
    }

    unsafe {
        (rx_avail as *mut u16).write_volatile(0);
        ((rx_avail + 2) as *mut u16).write_volatile(NET_QUEUE_SIZE);
        for index in 0..NET_QUEUE_SIZE as usize {
            ((rx_avail + 4 + (index * 2) as u64) as *mut u16).write_volatile(index as u16);
        }
    }

    let Some((tx_desc, tx_avail, tx_used, tx_notify)) = pci_net_queue(1, NET_QUEUE_SIZE) else {
        return false;
    };
    let Some(tx_buffer) = allocate(NET_BUFFER_SIZE as u64, 16) else {
        return false;
    };
    unsafe {
        core::ptr::write_bytes(tx_buffer as *mut u8, 0, NET_BUFFER_SIZE);
    }

    common_write8(20, 1 | 2 | 8 | 4);

    // MAC из device config (если есть).
    if unsafe { PNET_DEVICE } != 0 {
        for index in 0..6 {
            unsafe {
                PNET_MAC[index] = core::ptr::read_volatile((PNET_DEVICE as usize + index) as *const u8);
            }
        }
    }

    // Сообщаем устройству, что RX-буферы готовы.
    unsafe {
        core::ptr::write_volatile((notify + rx_notify as u64 * 2) as *mut u16, 0);
    }

    unsafe {
        PNET_NUM = NET_QUEUE_SIZE;
        PNET_RX_DESC = rx_desc;
        PNET_RX_AVAIL = rx_avail;
        PNET_RX_USED = rx_used;
        PNET_TX_DESC = tx_desc;
        PNET_TX_AVAIL = tx_avail;
        PNET_TX_USED = tx_used;
        PNET_RX_BUFFERS = rx_buffers;
        PNET_TX_BUFFER = tx_buffer;
        PNET_RX_NOTIFY = rx_notify;
        PNET_TX_NOTIFY = tx_notify;
        PNET_RX_AVAIL_IDX = NET_QUEUE_SIZE;
        PNET_RX_USED_IDX = 0;
        PNET_TX_AVAIL_IDX = 0;
        PNET_READY = true;
    }

    true
}

fn pnet_send(frame: &[u8]) {
    const HEADER: usize = 10;
    let buffer = unsafe { PNET_TX_BUFFER };

    unsafe {
        core::ptr::write_bytes(buffer as *mut u8, 0, HEADER);
        core::ptr::copy_nonoverlapping(
            frame.as_ptr(),
            (buffer + HEADER as u64) as *mut u8,
            frame.len().min(NET_BUFFER_SIZE - HEADER),
        );

        let descriptor = PNET_TX_DESC as *mut u8;
        (descriptor as *mut u64).write_volatile(buffer);
        (descriptor.add(8) as *mut u32).write_volatile((frame.len() + HEADER) as u32);
        (descriptor.add(12) as *mut u16).write_volatile(0);
        (descriptor.add(14) as *mut u16).write_volatile(0);

        let available = PNET_TX_AVAIL as *mut u8;
        let index = PNET_TX_AVAIL_IDX;
        (available.add(2) as *mut u16).write_volatile(index.wrapping_add(1));
        (available.add(4 + (index as usize % NET_QUEUE_SIZE as usize) * 2) as *mut u16)
            .write_volatile(0);
        PNET_TX_AVAIL_IDX = index.wrapping_add(1);
        core::arch::asm!("dsb sy");

        let notify = (PNET_NOTIFY + PNET_TX_NOTIFY as u64 * 2) as *mut u16;
        core::ptr::write_volatile(notify, 1);
    }
}

fn pnet_arp() {
    let mac = unsafe { core::ptr::read(core::ptr::addr_of!(PNET_MAC)) };
    let mut frame = [0u8; 60];
    frame[0..6].copy_from_slice(&[0xff; 6]);
    frame[6..12].copy_from_slice(&mac);
    frame[12] = 0x08;
    frame[13] = 0x06;
    frame[14] = 0x00;
    frame[15] = 0x01;
    frame[16] = 0x08;
    frame[17] = 0x00;
    frame[18] = 6;
    frame[19] = 4;
    frame[20] = 0;
    frame[21] = 1;
    frame[22..28].copy_from_slice(&mac);
    frame[28..32].copy_from_slice(&[10, 0, 2, 15]);
    frame[32..38].copy_from_slice(&[0; 6]);
    frame[38..42].copy_from_slice(&[10, 0, 2, 2]);
    pnet_send(&frame);
}

fn pnet_poll() -> bool {
    let used = unsafe { PNET_RX_USED } as *mut u8;
    let index = unsafe { (used.add(2) as *const u16).read_volatile() };

    if index == unsafe { PNET_RX_USED_IDX } {
        return false;
    }

    let last = unsafe { PNET_RX_USED_IDX };
    let slot = last as usize % NET_QUEUE_SIZE as usize;
    let entry = unsafe { used.add(4 + slot * 8) };
    let descriptor_index = unsafe { (entry as *const u32).read_volatile() } as usize;
    let length = unsafe { (entry.add(4) as *const u32).read_volatile() } as usize;
    let buffer = (unsafe { PNET_RX_BUFFERS } + (descriptor_index * NET_BUFFER_SIZE) as u64) as *const u8;
    let raw = unsafe { core::slice::from_raw_parts(buffer, length.min(NET_BUFFER_SIZE)) };
    let data = if raw.len() > 10 { &raw[10..] } else { &[][..] };

    uart_write(b"pnet: len=");
    print_u64(length as u64);

    if data.len() >= 42 && data[12] == 0x08 && data[13] == 0x06 {
        uart_write(b" ARP ");
        for index in 0..4 {
            print_u64(data[28 + index] as u64);
            if index < 3 {
                uart_put(b'.');
            }
        }
        uart_write(b" mac ");
        for index in 0..6 {
            uart_number(data[22 + index] as usize);
            uart_put(b' ');
        }
    }

    uart_write(b"\n");

    let available = unsafe { PNET_RX_AVAIL } as *mut u8;
    let available_index = unsafe { PNET_RX_AVAIL_IDX };

    unsafe {
        (available.add(2) as *mut u16).write_volatile(available_index.wrapping_add(1));
        (available.add(4 + (available_index as usize % NET_QUEUE_SIZE as usize) * 2) as *mut u16)
            .write_volatile(descriptor_index as u16);
        PNET_RX_AVAIL_IDX = available_index.wrapping_add(1);
        PNET_RX_USED_IDX = last.wrapping_add(1);
        core::arch::asm!("dsb sy");
        core::ptr::write_volatile((PNET_NOTIFY + PNET_RX_NOTIFY as u64 * 2) as *mut u16, 0);
    }

    true
}

fn gui_demo() {
    if !ramfb::active() {
        uart_write(b"gui: run 'ramfb' first\n");
        return;
    }

    let (_, width, height) = ramfb::framebuffer();
    ramfb::clear_screen(0x0014_2030);
    ramfb::fill_rect(0, 0, width, 28, 0x0020_3850);
    fbconsole::draw_text_at(12, 6, b"Perfix aarch64", 0x00e0_e0e0, 0x0020_3850);

    let x = 120usize;
    let y = 120usize;
    let w = 640usize;
    let h = 380usize;
    ramfb::fill_rect(x, y, w, h, 0x0010_1a24);
    ramfb::fill_rect(x, y, w, 28, 0x002c_5a7c);
    ramfb::draw_rect(x, y, w, h, 0x0055_88aa);
    fbconsole::draw_text_at(x + 10, y + 6, b"Perfix window", 0x00f0_f0f0, 0x002c_5a7c);

    fbconsole::draw_text_at(
        x + 20,
        y + 60,
        b"ramfb framebuffer: 1024x768 XRGB8888",
        0x00d0_d0d0,
        0x0010_1a24,
    );
    fbconsole::draw_text_at(
        x + 20,
        y + 90,
        b"fonts 8x16, GICv3, ext4, PCIe, virtio-blk",
        0x00d0_d0d0,
        0x0010_1a24,
    );
    fbconsole::draw_text_at(
        x + 20,
        y + 120,
        b"This is the base for PDesk.",
        0x0090_c0e0,
        0x0010_1a24,
    );

    fbconsole::draw_text_at(20, height - 24, b"gui demo", 0x00a0_a0a0, 0x0014_2030);
}

fn window_demo() {
    if !ramfb::active() {
        uart_write(b"wndemo: run 'ramfb' first\n");
        return;
    }

    let (_, width, height) = ramfb::framebuffer();
    let mut cursor_x = (width / 2) as i32;
    let mut cursor_y = (height / 2) as i32;
    let mut escape = [0u8; 2];
    let mut escape_count = 0usize;

    uart_write(b"wndemo: arrows move cursor, q quits\n");

    let redraw = |cursor_x: i32, cursor_y: i32| {
        gui_demo();
        ramfb::fill_rect(
            (cursor_x - 4).max(0) as usize,
            (cursor_y - 4).max(0) as usize,
            8,
            8,
            0x00ff_ffff,
        );
    };

    redraw(cursor_x, cursor_y);

    loop {
        while mmio_read(UART_BASE + 0x18) & (1 << 4) != 0 {
            core::hint::spin_loop();
        }

        let byte = unsafe { core::ptr::read_volatile(UART_BASE as *const u8) };

        if escape_count > 0 {
            escape[escape_count - 1] = byte;
            escape_count += 1;

            if escape_count == 3 {
                match escape {
                    [b'[', b'A'] => cursor_y -= 24,
                    [b'[', b'B'] => cursor_y += 24,
                    [b'[', b'C'] => cursor_x += 24,
                    [b'[', b'D'] => cursor_x -= 24,
                    _ => {}
                }

                cursor_x = cursor_x.clamp(8, width as i32 - 8);
                cursor_y = cursor_y.clamp(8, height as i32 - 8);
                escape_count = 0;
                redraw(cursor_x, cursor_y);
            }

            continue;
        }

        match byte {
            0x1b => {
                escape_count = 1;
            }
            b'q' => break,
            _ => {}
        }
    }

    uart_write(b"wndemo: done\n");
}

fn ramfb_test() {
    match ramfb::init(allocate) {
        Ok((framebuffer, width, height)) => {
            uart_write(b"ramfb: ");
            print_u64(width as u64);
            uart_put(b'x');
            print_u64(height as u64);
            uart_write(b" at ");
            uart_number(framebuffer as usize);
            uart_write(b"\n");

            ramfb::fill(framebuffer, 0x0020_5080);
            ramfb::set_active(framebuffer);
            fbconsole::init();
            uart_write(b"framebuffer console: ready\n");
        }
        Err(reason) => {
            uart_write(b"ramfb: ");
            uart_write(reason.as_bytes());
            uart_write(b"\n");
        }
    }
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(data: &[u8], offset: usize) -> Option<u64> {
    let bytes = data.get(offset..offset + 8)?;
    let mut value = [0u8; 8];
    value.copy_from_slice(bytes);
    Some(u64::from_le_bytes(value))
}

fn exec_elf(path: &[u8]) {
    if !mount_filesystem() {
        return;
    }

    let filesystem = unsafe {
        (*core::ptr::addr_of!(FILESYSTEM)).as_ref().unwrap()
    };

    let relative = path.strip_prefix(b"/").unwrap_or(path);
    let inode = match filesystem.find_inode_path(relative) {
        Ok(Some(inode)) => inode,
        Ok(None) => {
            uart_write(b"exec: file not found\n");
            return;
        }
        Err(_) => {
            uart_write(b"exec: lookup failed\n");
            return;
        }
    };

    let info = match filesystem.read_inode(inode) {
        Ok(info) => info,
        Err(_) => {
            uart_write(b"exec: inode failed\n");
            return;
        }
    };

    if info.size == 0 || info.size > 4 * 1024 * 1024 {
        uart_write(b"exec: bad size\n");
        return;
    }

    let Some(buffer_address) = allocate(info.size, 16) else {
        uart_write(b"exec: out of memory\n");
        return;
    };

    let image = unsafe {
        core::slice::from_raw_parts_mut(buffer_address as *mut u8, info.size as usize)
    };

    let length = match filesystem.read_file(inode, 0, image) {
        Ok(length) => length,
        Err(_) => {
            uart_write(b"exec: read failed\n");
            return;
        }
    };

    let image = &image[..length];

    if image.get(0..4) != Some(&[0x7f, b'E', b'L', b'F']) || image[4] != 2 {
        uart_write(b"exec: not an ELF64\n");
        return;
    }

    if read_u16(image, 16) != Some(2) || read_u16(image, 18) != Some(183) {
        uart_write(b"exec: not aarch64 executable\n");
        return;
    }

    let entry = read_u64(image, 24).unwrap_or(0);
    let phoff = read_u64(image, 32).unwrap_or(0) as usize;
    let phentsize = read_u16(image, 54).unwrap_or(0) as usize;
    let phnum = read_u16(image, 56).unwrap_or(0) as usize;

    if entry == 0 || phentsize < 56 || phnum == 0 || phnum > 32 {
        uart_write(b"exec: bad ELF header\n");
        return;
    }

    for index in 0..phnum {
        let header = phoff + index * phentsize;
        let kind = read_u32(image, header).unwrap_or(0);

        if kind != 1 {
            continue;
        }

        let offset = read_u64(image, header + 8).unwrap_or(0) as usize;
        let vaddr = read_u64(image, header + 16).unwrap_or(0);
        let filesz = read_u64(image, header + 32).unwrap_or(0) as usize;
        let memsz = read_u64(image, header + 40).unwrap_or(0) as usize;

        if offset + filesz > image.len() || vaddr < 0x4100_0000 || vaddr + memsz as u64 > 0x4f00_0000 {
            uart_write(b"exec: segment out of range\n");
            return;
        }

        unsafe {
            core::ptr::copy_nonoverlapping(
                image.as_ptr().add(offset),
                vaddr as *mut u8,
                filesz,
            );
            core::ptr::write_bytes(
                (vaddr as *mut u8).add(filesz),
                0,
                memsz - filesz,
            );
        }
    }

    let stack_size = 64 * 1024;
    let Some(stack) = allocate(stack_size as u64, 16) else {
        uart_write(b"exec: no stack memory\n");
        return;
    };

    // Начальный стек: argc, argv[0]=NULL, envp[0]=NULL.
    let mut stack_top = (stack + stack_size as u64) & !15;
    unsafe {
        let pointer = (stack_top - 24) as *mut u64;
        pointer.write_volatile(0); // argc
        pointer.add(1).write_volatile(0); // argv[0]
        pointer.add(2).write_volatile(0); // envp[0]
        stack_top = (stack_top - 24) & !15;
    }

    uart_write(b"exec: entry=");
    uart_number(entry as usize);
    uart_write(b"\n");

    unsafe {
        EXIT_CODE = 0;
        exec_enter(entry, stack_top);
    }

    uart_write(b"exec: exit code=");
    print_u64(unsafe { EXIT_CODE as u64 });
    uart_write(b"\n");
}

// ---- virtio-input (мышь/планшет) ----

const INPUT_QUEUE_SIZE: u16 = 64;
const INPUT_EVENT_SIZE: usize = 8;

static mut INPUT_BASE: usize = 0;
static mut INPUT_DESC: u64 = 0;
static mut INPUT_AVAIL: u64 = 0;
static mut INPUT_USED: u64 = 0;
static mut INPUT_BUFFERS: u64 = 0;
static mut INPUT_AVAIL_IDX: u16 = 0;
static mut INPUT_USED_IDX: u16 = 0;
static mut INPUT_READY: bool = false;

fn virtio_input_init() -> bool {
    if unsafe { INPUT_READY } {
        return true;
    }

    let mut base = 0usize;

    for slot in 0..VIRTIO_MMIO_SLOTS {
        let candidate = VIRTIO_MMIO_BASE + slot * VIRTIO_MMIO_STRIDE;

        if mmio_read(candidate) == 0x7472_6976 && mmio_read(candidate + 0x008) == 18 {
            base = candidate;
            break;
        }
    }

    if base == 0 {
        return false;
    }

    unsafe {
        INPUT_BASE = base;
    }

    mmio_write(base + 0x070, 0);
    for _ in 0..1000 {
        core::hint::spin_loop();
    }
    mmio_write(base + 0x070, 1);
    mmio_write(base + 0x070, 1 | 2);
    mmio_write(base + 0x014, 0);
    mmio_write(base + 0x024, 0);
    mmio_write(base + 0x020, 0);

    mmio_write(base + 0x030, 0); // eventq
    let maximum = mmio_read(base + 0x034) as u16;

    let count = INPUT_QUEUE_SIZE.min(maximum).max(2);
    mmio_write(base + 0x038, count as u32);
    mmio_write(base + 0x03c, 4096);
    mmio_write(base + 0x028, 4096);

    let Some(queue) = allocate(16384, 4096) else {
        return false;
    };
    let Some(buffers) = allocate(count as u64 * INPUT_EVENT_SIZE as u64, 8) else {
        return false;
    };

    unsafe {
        core::ptr::write_bytes(queue as *mut u8, 0, 16384);
        core::ptr::write_bytes(buffers as *mut u8, 0, count as usize * INPUT_EVENT_SIZE);
    }

    let descriptor = queue as *mut u8;

    for index in 0..count as usize {
        unsafe {
            let entry = descriptor.add(index * 16);
            (entry as *mut u64).write_volatile(buffers + (index * INPUT_EVENT_SIZE) as u64);
            (entry.add(8) as *mut u32).write_volatile(INPUT_EVENT_SIZE as u32);
            (entry.add(12) as *mut u16).write_volatile(2); // WRITE
            (entry.add(14) as *mut u16).write_volatile(0);
        }
    }

    let available = (queue + count as u64 * 16) as *mut u8;
    unsafe {
        (available as *mut u16).write_volatile(0);
        (available.add(2) as *mut u16).write_volatile(count);

        for index in 0..count as usize {
            (available.add(4 + index * 2) as *mut u16).write_volatile(index as u16);
        }
    }

    mmio_write(base + 0x040, (queue / 4096) as u32);
    mmio_write(base + 0x070, 1 | 2 | 4);
    mmio_write(base + 0x050, 0);

    unsafe {
        INPUT_DESC = queue;
        INPUT_AVAIL = available as u64;
        INPUT_USED = queue + 4096;
        INPUT_BUFFERS = buffers;
        INPUT_AVAIL_IDX = count;
        INPUT_USED_IDX = 0;
        INPUT_READY = true;
    }

    true
}

fn input_poll() -> bool {
    let used = unsafe { INPUT_USED } as *mut u8;
    let index = unsafe { (used.add(2) as *const u16).read_volatile() };

    if index == unsafe { INPUT_USED_IDX } {
        return false;
    }

    let last = unsafe { INPUT_USED_IDX };
    let slot = last as usize % INPUT_QUEUE_SIZE as usize;
    let entry = unsafe { used.add(4 + slot * 8) };
    let descriptor_index = unsafe { (entry as *const u32).read_volatile() } as usize;
    let _length = unsafe { (entry.add(4) as *const u32).read_volatile() };
    let buffer = (unsafe { INPUT_BUFFERS } + (descriptor_index * INPUT_EVENT_SIZE) as u64) as *const u8;

    let event_type = unsafe { (buffer as *const u16).read_volatile() };
    let code = unsafe { (buffer.add(2) as *const u16).read_volatile() };
    let value = unsafe { (buffer.add(4) as *const u32).read_volatile() };

    uart_write(b"input: type=");
    print_u64(event_type as u64);
    uart_write(b" code=");
    print_u64(code as u64);
    uart_write(b" value=");
    print_u64(value as u64);
    uart_write(b"\n");

    let available = unsafe { INPUT_AVAIL } as *mut u8;
    let available_index = unsafe { INPUT_AVAIL_IDX };

    unsafe {
        (available.add(2) as *mut u16).write_volatile(available_index.wrapping_add(1));
        (available.add(4 + (available_index as usize % INPUT_QUEUE_SIZE as usize) * 2) as *mut u16)
            .write_volatile(descriptor_index as u16);
        INPUT_AVAIL_IDX = available_index.wrapping_add(1);
        INPUT_USED_IDX = last.wrapping_add(1);
    }

    mmio_write(unsafe { INPUT_BASE } + 0x050, 0);
    true
}

fn raw_uart_byte(byte: u8) {
    while mmio_read(UART_BASE + 0x18) & (1 << 5) != 0 {
        core::hint::spin_loop();
    }

    unsafe {
        core::ptr::write_volatile(UART_BASE as *mut u8, byte);
    }
}

fn dump_framebuffer() {
    if !ramfb::active() {
        uart_write(b"fbdump: no framebuffer\n");
        return;
    }

    let (base, width, height) = ramfb::framebuffer();
    let header = b"P6\n1024 768\n255\n";

    for &byte in header {
        raw_uart_byte(byte);
    }

    for y in 0..height {
        for x in 0..width {
            let offset = y * width * ramfb::BYTES_PER_PIXEL + x * ramfb::BYTES_PER_PIXEL;
            let pixel = unsafe {
                core::ptr::read_volatile((base as usize + offset) as *const u32)
            };
            raw_uart_byte((pixel >> 16) as u8);
            raw_uart_byte((pixel >> 8) as u8);
            raw_uart_byte(pixel as u8);
        }
    }

    raw_uart_byte(b'\n');
}

fn checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    let mut index = 0;

    while index + 1 < data.len() {
        sum += u16::from_be_bytes([data[index], data[index + 1]]) as u32;
        index += 2;
    }

    if index < data.len() {
        sum += (data[index] as u32) << 8;
    }

    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }

    !(sum as u16)
}

const GATEWAY_MAC: [u8; 6] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x02];
const GATEWAY_IP: [u8; 4] = [10, 0, 2, 2];
const OUR_IP: [u8; 4] = [10, 0, 2, 15];

fn net_send_udp(destination: [u8; 4], source_port: u16, destination_port: u16, payload: &[u8]) {
    let mut frame = [0u8; 1600];
    let mac = unsafe { core::ptr::read(core::ptr::addr_of!(NET_MAC)) };
    let length = 14 + 20 + 8 + payload.len();

    frame[0..6].copy_from_slice(&GATEWAY_MAC);
    frame[6..12].copy_from_slice(&mac);
    frame[12] = 0x08;
    frame[13] = 0x00;

    frame[14] = 0x45;
    let ip_total = (20 + 8 + payload.len()) as u16;
    frame[16..18].copy_from_slice(&ip_total.to_be_bytes());
    frame[18..20].copy_from_slice(&1u16.to_be_bytes());
    frame[22] = 64;
    frame[23] = 17;
    frame[26..30].copy_from_slice(&OUR_IP);
    frame[30..34].copy_from_slice(&destination);

    let ip_sum = checksum(&frame[14..34]);
    frame[24..26].copy_from_slice(&ip_sum.to_be_bytes());

    frame[34..36].copy_from_slice(&source_port.to_be_bytes());
    frame[36..38].copy_from_slice(&destination_port.to_be_bytes());
    frame[38..40].copy_from_slice(&((8 + payload.len()) as u16).to_be_bytes());
    frame[42..42 + payload.len()].copy_from_slice(payload);

    net_send_frame(&frame[..length]);
}

fn net_receive_udp(port: u16) -> Option<([u8; 4], u16, [u8; 1500], usize)> {
    let (buffer, length) = net_receive()?;
    let length = length as usize;
    let raw = unsafe { core::slice::from_raw_parts(buffer as *const u8, length.min(NET_BUFFER_SIZE)) };

    if raw.len() < 10 + 14 + 20 + 8 {
        return None;
    }

    let data = &raw[10..];

    if data[12] != 0x08 || data[13] != 0x00 || data[23] != 17 {
        return None;
    }

    let source_port = u16::from_be_bytes([data[34], data[35]]);
    let destination_port = u16::from_be_bytes([data[36], data[37]]);

    if destination_port != port {
        return None;
    }

    let mut source = [0u8; 4];
    source.copy_from_slice(&data[26..30]);

    let udp_length = u16::from_be_bytes([data[38], data[39]]) as usize;
    let payload_length = udp_length.saturating_sub(8);
    let mut payload = [0u8; 1500];
    let take = payload_length.min(1500).min(data.len() - 42);
    payload[..take].copy_from_slice(&data[42..42 + take]);

    Some((source, source_port, payload, take))
}

fn net_resolve(name: &[u8]) -> Option<[u8; 4]> {
    if !virtio_net_init() {
        return None;
    }

    let mut query = [0u8; 512];
    query[0] = 0x12;
    query[1] = 0x34;
    query[2] = 0x01;
    query[5] = 1;

    let mut offset = 12usize;

    for label in name.split(|&byte| byte == b'.') {
        if label.is_empty() || label.len() > 63 || offset + label.len() + 1 >= query.len() {
            return None;
        }

        query[offset] = label.len() as u8;
        offset += 1;
        query[offset..offset + label.len()].copy_from_slice(label);
        offset += label.len();
    }

    query[offset] = 0;
    offset += 1;
    query[offset..offset + 2].copy_from_slice(&1u16.to_be_bytes());
    query[offset + 2..offset + 4].copy_from_slice(&1u16.to_be_bytes());
    offset += 4;

    net_send_udp([10, 0, 2, 3], 40000, 53, &query[..offset]);

    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency);
    }
    let start: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
    }

    loop {
        while let Some((_, _, payload, length)) = net_receive_udp(40000) {
            if length < 12 || payload[0] != 0x12 || payload[1] != 0x34 {
                continue;
            }

            let answers = u16::from_be_bytes([payload[6], payload[7]]) as usize;

            if answers == 0 {
                return None;
            }

            let mut position = 12;

            while position < length && payload[position] != 0 {
                position += payload[position] as usize + 1;
            }
            position += 1 + 4;

            for _ in 0..answers {
                if position + 12 > length {
                    break;
                }

                if payload[position] == 0xc0 {
                    position += 2;
                } else {
                    while position < length && payload[position] != 0 {
                        position += payload[position] as usize + 1;
                    }
                    position += 1;
                }

                let kind = u16::from_be_bytes([payload[position], payload[position + 1]]);
                let class = u16::from_be_bytes([payload[position + 2], payload[position + 3]]);
                let data_length = u16::from_be_bytes([payload[position + 8], payload[position + 9]]) as usize;
                position += 10;

                if kind == 1 && class == 1 && data_length == 4 && position + 4 <= length {
                    let mut address = [0u8; 4];
                    address.copy_from_slice(&payload[position..position + 4]);
                    return Some(address);
                }

                position += data_length;
            }

            return None;
        }

        let now: u64;
        unsafe {
            core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
        }

        if now.wrapping_sub(start) > frequency * 2 {
            return None;
        }
    }
}

fn net_dns(name: &[u8]) {
    match net_resolve(name) {
        Some(address) => {
            uart_write(b"dns: ");
            uart_write(name);
            uart_write(b" -> ");
            for index in 0..4 {
                print_u64(address[index] as u64);
                if index < 3 {
                    uart_put(b'.');
                }
            }
            uart_write(b"\n");
        }
        None => uart_write(b"dns: timeout\n"),
    }
}

fn tcp_checksum(source: [u8; 4], destination: [u8; 4], tcp: &[u8]) -> u16 {
    let mut pseudo = [0u8; 12 + 1600];
    pseudo[0..4].copy_from_slice(&source);
    pseudo[4..8].copy_from_slice(&destination);
    pseudo[9] = 6;
    pseudo[10..12].copy_from_slice(&(tcp.len() as u16).to_be_bytes());
    pseudo[12..12 + tcp.len()].copy_from_slice(tcp);
    checksum(&pseudo[..12 + tcp.len()])
}

fn net_send_tcp(
    destination: [u8; 4],
    source_port: u16,
    destination_port: u16,
    sequence: u32,
    acknowledgment: u32,
    flags: u8,
    payload: &[u8],
) {
    let mut frame = [0u8; 1600];
    let mac = unsafe { core::ptr::read(core::ptr::addr_of!(NET_MAC)) };
    let length = 14 + 20 + 20 + payload.len();

    frame[0..6].copy_from_slice(&GATEWAY_MAC);
    frame[6..12].copy_from_slice(&mac);
    frame[12] = 0x08;
    frame[13] = 0x00;

    frame[14] = 0x45;
    let total = (20 + 20 + payload.len()) as u16;
    frame[16..18].copy_from_slice(&total.to_be_bytes());
    frame[22] = 64;
    frame[23] = 6;
    frame[26..30].copy_from_slice(&OUR_IP);
    frame[30..34].copy_from_slice(&destination);

    let ip_sum = checksum(&frame[14..34]);
    frame[24..26].copy_from_slice(&ip_sum.to_be_bytes());

    frame[34..36].copy_from_slice(&source_port.to_be_bytes());
    frame[36..38].copy_from_slice(&destination_port.to_be_bytes());
    frame[38..42].copy_from_slice(&sequence.to_be_bytes());
    frame[42..46].copy_from_slice(&acknowledgment.to_be_bytes());
    frame[46] = 5 << 4;
    frame[47] = flags;
    frame[48..50].copy_from_slice(&16384u16.to_be_bytes());
    frame[50..52].copy_from_slice(&0u16.to_be_bytes());
    frame[52..54].copy_from_slice(&0u16.to_be_bytes());
    frame[54..54 + payload.len()].copy_from_slice(payload);

    let tcp = &frame[34..54 + payload.len()];
    let sum = tcp_checksum(OUR_IP, destination, tcp);
    frame[50..52].copy_from_slice(&sum.to_be_bytes());

    net_send_frame(&frame[..length]);
}

struct TcpSegment {
    sequence: u32,
    acknowledgment: u32,
    flags: u8,
    payload: [u8; 1500],
    length: usize,
}

fn net_receive_tcp(port: u16) -> Option<TcpSegment> {
    let (buffer, length) = net_receive()?;
    let length = length as usize;
    let raw = unsafe { core::slice::from_raw_parts(buffer as *const u8, length.min(NET_BUFFER_SIZE)) };

    if raw.len() < 10 + 14 + 20 + 20 {
        return None;
    }

    let data = &raw[10..];

    if data[12] != 0x08 || data[13] != 0x00 || data[23] != 6 {
        return None;
    }

    if u16::from_be_bytes([data[36], data[37]]) != port {
        return None;
    }

    let header_length = ((data[46] >> 4) as usize) * 4;

    if header_length < 20 || 14 + 20 + header_length > data.len() {
        return None;
    }

    let ip_total = u16::from_be_bytes([data[16], data[17]]) as usize;
    let payload_offset = 14 + 20 + header_length;
    let payload_length = ip_total
        .saturating_sub(20 + header_length)
        .min(1500)
        .min(data.len().saturating_sub(payload_offset));
    let mut payload = [0u8; 1500];
    payload[..payload_length].copy_from_slice(&data[payload_offset..payload_offset + payload_length]);

    Some(TcpSegment {
        sequence: u32::from_be_bytes([data[38], data[39], data[40], data[41]]),
        acknowledgment: u32::from_be_bytes([data[42], data[43], data[44], data[45]]),
        flags: data[47],
        payload,
        length: payload_length,
    })
}

fn net_http_raw(url: &[u8], out: &mut [u8]) -> Result<usize, &'static [u8]> {
    let rest = url
        .strip_prefix(b"http://")
        .ok_or(&b"only http:// supported"[..])?;

    let (authority, path) = match rest.iter().position(|&byte| byte == b'/') {
        Some(position) => (&rest[..position], &rest[position..]),
        None => (rest, &b"/"[..]),
    };

    if authority.is_empty() {
        return Err(&b"empty host"[..]);
    }

    let (host, port) = match authority.iter().position(|&byte| byte == b':') {
        Some(position) => {
            let mut port = 0u16;

            for &byte in &authority[position + 1..] {
                if !byte.is_ascii_digit() {
                    return Err(&b"bad port"[..]);
                }
                port = port.saturating_mul(10).saturating_add((byte - b'0') as u16);
            }

            (&authority[..position], port)
        }
        None => (authority, 80u16),
    };

    if host.is_empty() {
        return Err(&b"empty host"[..]);
    }

    let Some(address) = parse_ipv4(host).or_else(|| net_resolve(host)) else {
        return Err(&b"dns failed"[..]);
    };

    if !virtio_net_init() {
        return Err(&b"no network"[..]);
    }

    static mut NEXT_SOURCE_PORT: u16 = 40001;

    let source_port = unsafe {
        NEXT_SOURCE_PORT = NEXT_SOURCE_PORT.wrapping_add(1);

        if NEXT_SOURCE_PORT < 40001 {
            NEXT_SOURCE_PORT = 40001;
        }

        NEXT_SOURCE_PORT
    };

    let mut sequence = 1000u32;
    let mut acknowledgment = 0u32;

    net_send_tcp(address, source_port, port, sequence, 0, 0x02, &[]);

    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency);
    }

    let start: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
    }

    let mut established = false;

    while !established {
        while let Some(segment) = net_receive_tcp(source_port) {
            if segment.flags & 0x12 == 0x12 && segment.acknowledgment == sequence + 1 {
                acknowledgment = segment.sequence + 1;
                sequence += 1;
                net_send_tcp(address, source_port, port, sequence, acknowledgment, 0x10, &[]);
                established = true;
                break;
            }

            if segment.flags & 0x04 != 0 {
                return Err(&b"connection refused"[..]);
            }
        }

        let now: u64;
        unsafe {
            core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
        }

        if now.wrapping_sub(start) > frequency * 3 {
            return Err(&b"connect timeout"[..]);
        }
    }

    let mut request = [0u8; 512];
    let mut offset = 0usize;

    let prefix = b"GET ";
    request[offset..offset + prefix.len()].copy_from_slice(prefix);
    offset += prefix.len();

    let path_length = path.len().min(200);
    request[offset..offset + path_length].copy_from_slice(&path[..path_length]);
    offset += path_length;

    let tail = b" HTTP/1.0\r\nHost: ";
    request[offset..offset + tail.len()].copy_from_slice(tail);
    offset += tail.len();

    let host_length = host.len().min(100);
    request[offset..offset + host_length].copy_from_slice(&host[..host_length]);
    offset += host_length;

    let finish = b"\r\nConnection: close\r\n\r\n";
    request[offset..offset + finish.len()].copy_from_slice(finish);
    offset += finish.len();

    net_send_tcp(address, source_port, port, sequence, acknowledgment, 0x18, &request[..offset]);
    sequence += offset as u32;

    let mut response_length = 0usize;
    let mut finished = false;
    let mut overflow = false;

    let start: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
    }

    while !finished {
        while let Some(segment) = net_receive_tcp(source_port) {
            if segment.length > 0 && segment.sequence == acknowledgment {
                let take = segment.length.min(out.len().saturating_sub(response_length));

                if take > 0 {
                    out[response_length..response_length + take]
                        .copy_from_slice(&segment.payload[..take]);
                    response_length += take;
                }

                if take < segment.length {
                    overflow = true;
                }

                acknowledgment += segment.length as u32;
                net_send_tcp(address, source_port, port, sequence, acknowledgment, 0x10, &[]);
            }

            if segment.flags & 0x01 != 0 {
                acknowledgment = segment.sequence + segment.length as u32 + 1;
                net_send_tcp(address, source_port, port, sequence, acknowledgment, 0x10, &[]);
                finished = true;
                break;
            }
        }

        let now: u64;
        unsafe {
            core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
        }

        if now.wrapping_sub(start) > frequency * 8 {
            break;
        }
    }

    if response_length == 0 {
        return Err(&b"no response"[..]);
    }

    if overflow {
        return Err(&b"response too large"[..]);
    }

    Ok(response_length)
}

fn net_http_get(url: &[u8], out: &mut [u8]) -> Result<usize, &'static [u8]> {
    let length = net_http_raw(url, out)?;

    let mut body_start = 0usize;

    for index in 0..length.saturating_sub(3) {
        if &out[index..index + 4] == b"\r\n\r\n" {
            body_start = index + 4;
            break;
        }
    }

    let body_length = length - body_start;
    out.copy_within(body_start..length, 0);
    Ok(body_length)
}

fn net_http(url: &[u8]) {
    let mut buffer = [0u8; 32768];

    match http::fetch(url, &mut buffer, true, 10) {
        Ok(response) => {
            uart_write(b"http: ");
            print_u64(response.status as u64);
            uart_write(b" ");
            let body = response.body(&buffer);
            print_u64(body.len() as u64);
            uart_write(b" bytes\n");
            let text = &body[..body.len().min(1200)];
            uart_write(text);
            uart_write(b"\n");
        }
        Err(reason) => {
            uart_write(b"http: ");
            uart_write(reason);
            uart_write(b"\n");
        }
    }
}

fn net_ping(destination: [u8; 4]) {
    if !virtio_net_init() {
        uart_write(b"ping: no network device\n");
        return;
    }

    let mac = unsafe { core::ptr::read(core::ptr::addr_of!(NET_MAC)) };
    let gateway_mac = [0x52u8, 0x55, 0x0a, 0x00, 0x02, 0x02];
    let mut frame = [0u8; 74];

    frame[0..6].copy_from_slice(&gateway_mac);
    frame[6..12].copy_from_slice(&mac);
    frame[12] = 0x08;
    frame[13] = 0x00;

    // IPv4
    frame[14] = 0x45;
    frame[16..18].copy_from_slice(&(60u16).to_be_bytes());
    frame[18..20].copy_from_slice(&1u16.to_be_bytes());
    frame[20..22].copy_from_slice(&0u16.to_be_bytes());
    frame[22] = 64;
    frame[23] = 1; // ICMP
    frame[26..30].copy_from_slice(&OUR_IP);
    frame[30..34].copy_from_slice(&destination);

    let ip_sum = checksum(&frame[14..34]);
    frame[24..26].copy_from_slice(&ip_sum.to_be_bytes());

    // ICMP echo request
    frame[34] = 8;
    frame[35] = 0;
    frame[38..40].copy_from_slice(&0x1234u16.to_be_bytes());
    frame[40..42].copy_from_slice(&1u16.to_be_bytes());

    for index in 0..32 {
        frame[42 + index] = index as u8;
    }

    let icmp_sum = checksum(&frame[34..74]);
    frame[36..38].copy_from_slice(&icmp_sum.to_be_bytes());

    net_send_frame(&frame);
    uart_write(b"ping: request sent\n");

    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency);
    }

    let start: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
    }

    loop {
        while let Some((buffer, length)) = net_receive() {
            let length = length as usize;
            let raw = unsafe { core::slice::from_raw_parts(buffer as *const u8, length.min(NET_BUFFER_SIZE)) };
            let frame = if raw.len() > 10 { &raw[10..] } else { &[][..] };

            if frame.len() >= 42 && frame[12] == 0x08 && frame[13] == 0x00 && frame[23] == 1 {
                if frame[34] == 0 {
                    let elapsed: u64;
                    let now: u64;
                    unsafe {
                        core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
                    }
                    elapsed = now.wrapping_sub(start) * 1_000_000 / frequency;

                    uart_write(b"ping: reply from ");
                    for index in 0..4 {
                        print_u64(destination[index] as u64);
                        if index < 3 { uart_put(b'.'); }
                    }
                    uart_write(b", ");
                    print_u64(elapsed);
                    uart_write(b" us\n");
                    return;
                }
            }
        }

        let now: u64;
        unsafe {
            core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
        }

        if now.wrapping_sub(start) > frequency * 2 {
            uart_write(b"ping: timeout\n");
            return;
        }
    }
}

fn net_selftest() {
    if !virtio_net_init() {
        return;
    }

    uart_write(b"net: virtio-net ready\n");
    net_send_arp();

    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency);
    }

    let start: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
    }

    loop {
        while net_receive().is_some() {}

        let now: u64;
        unsafe {
            core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
        }

        if now.wrapping_sub(start) > frequency / 2 {
            break;
        }
    }

    net_ping(GATEWAY_IP);
}

const RTC_BASE: usize = 0x0901_0000;

fn rtc_seconds() -> Option<u64> {
    let value = mmio_read(RTC_BASE) as u64;
    let again = mmio_read(RTC_BASE) as u64;

    if value == 0 && again == 0 {
        None
    } else {
        Some(again)
    }
}

fn rtc_set_unix(seconds: u64) -> bool {
    if rtc_seconds().is_none() {
        return false;
    }

    unsafe {
        core::ptr::write_volatile(RTC_BASE as *mut u32, seconds as u32);
    }

    rtc_seconds() == Some(seconds)
}

const NTP_UNIX_OFFSET: u64 = 2_208_988_800;
const NTP_LOCAL_PORT: u16 = 53001;

fn shell_time_sync(host: &[u8]) -> Result<[u8; 4], &'static [u8]> {
    if !virtio_net_init() {
        return Err(b"time sync: no network device");
    }

    let address = match parse_ipv4(host) {
        Some(address) => address,
        None => net_resolve(host).ok_or(&b"time sync: cannot resolve host"[..])?,
    };

    let mut request = [0u8; 48];
    request[0] = 0x1b;

    let nonce: u64 = 0x5046_5246_0000_0001;
    request[40..44].copy_from_slice(&((nonce >> 32) as u32).to_be_bytes());
    request[44..48].copy_from_slice(&(nonce as u32).to_be_bytes());

    net_send_udp(address, NTP_LOCAL_PORT, 123, &request);

    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency);
    }
    let start: u64;
    unsafe {
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
    }

    loop {
        while let Some((_, _, payload, length)) = net_receive_udp(NTP_LOCAL_PORT) {
            if length < 48 || payload[0] & 0x07 != 4 || payload[1] == 0 {
                continue;
            }

            let seconds = u32::from_be_bytes([
                payload[40], payload[41], payload[42], payload[43],
            ]) as u64;

            if seconds < NTP_UNIX_OFFSET {
                return Err(b"time sync: invalid server time");
            }

            if !rtc_set_unix(seconds - NTP_UNIX_OFFSET) {
                return Err(b"time sync: RTC write failed");
            }

            return Ok(address);
        }

        let now: u64;
        unsafe {
            core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
        }

        if now.wrapping_sub(start) > frequency * 4 {
            return Err(b"time sync: request timed out");
        }
    }
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { year + 1 } else { year };

    (year, month, day)
}

fn timestamp_parts(seconds: u64) -> (u64, u64, u64, u64, u64, u64) {
    let days = (seconds / 86_400) as i64;
    let remainder = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);

    (
        year as u64,
        month as u64,
        day as u64,
        remainder / 3600,
        (remainder / 60) % 60,
        remainder % 60,
    )
}

fn print_two(value: u64) {
    if value < 10 {
        uart_put(b'0');
    }
    print_u64(value);
}

fn print_datetime(seconds: u64, with_date: bool) {
    let (year, month, day, hour, minute, second) = timestamp_parts(seconds);

    if with_date {
        print_u64(year);
        uart_put(b'-');
        print_two(month);
        uart_put(b'-');
        print_two(day);
        uart_put(b' ');
    }

    print_two(hour);
    uart_put(b':');
    print_two(minute);
    uart_put(b':');
    print_two(second);
}

fn psci_system_off() -> ! {
    unsafe {
        core::arch::asm!(
            "movz x0, #0x0008",
            "movk x0, #0x8400, lsl #16",
            "hvc #0",
            options(noreturn)
        );
    }
}

pub(crate) fn psci_system_reset() -> ! {
    unsafe {
        core::arch::asm!(
            "movz x0, #0x0009",
            "movk x0, #0x8400, lsl #16",
            "hvc #0",
            options(noreturn)
        );
    }
}

fn filesystem() -> Option<&'static ext4::Ext4<'static, VirtioBlock>> {
    if !mount_filesystem() {
        return None;
    }

    unsafe { core::ptr::addr_of!(FILESYSTEM).as_ref().and_then(|value| value.as_ref()) }
}

fn shell_remove(path: &[u8]) {
    let Some(filesystem) = filesystem() else {
        uart_write(b"rm: no filesystem\n");
        return;
    };

    let relative = path.strip_prefix(b"/").unwrap_or(path);

    if filesystem.remove_file_path(relative).is_ok() {
        uart_write(b"rm: done\n");
    } else if filesystem.remove_directory_path(relative).is_ok() {
        uart_write(b"rm: done\n");
    } else {
        uart_write(b"rm: failed\n");
    }
}

fn shell_copy(source: &[u8], destination: &[u8], moving: bool) {
    let Some(filesystem) = filesystem() else {
        uart_write(b"cp: no filesystem\n");
        return;
    };

    let source_relative = source.strip_prefix(b"/").unwrap_or(source);

    let Some(inode) = filesystem.find_inode_path(source_relative).ok().flatten() else {
        uart_write(b"cp: source not found\n");
        return;
    };

    let Some(info) = filesystem.read_inode(inode).ok() else {
        uart_write(b"cp: read failed\n");
        return;
    };

    if info.is_directory || info.size == 0 || info.size > 8 * 1024 * 1024 {
        uart_write(b"cp: unsupported file\n");
        return;
    }

    let Some(buffer_address) = allocate(info.size, 16) else {
        uart_write(b"cp: out of memory\n");
        return;
    };

    let buffer = unsafe {
        core::slice::from_raw_parts_mut(buffer_address as *mut u8, info.size as usize)
    };

    if filesystem.read_file(inode, 0, buffer).is_err() {
        uart_write(b"cp: read failed\n");
        return;
    }

    let destination_relative = destination.strip_prefix(b"/").unwrap_or(destination);

    if filesystem.write_file_path(destination_relative, buffer).is_err() {
        uart_write(b"cp: write failed\n");
        return;
    }

    if moving && filesystem.remove_file_path(source_relative).is_err() {
        uart_write(b"mv: remove failed\n");
        return;
    }

    uart_write(if moving { b"mv: done\n" } else { b"cp: done\n" });
}

fn second_disk_sectors() -> Option<u64> {
    if !virtio_blk_init() {
        return None;
    }

    if !virtio_blk_use_second() {
        return None;
    }

    let capacity = virtio_blk_capacity();
    virtio_blk_restore_first();
    Some(capacity)
}

fn starts_with(text: &[u8], prefix: &[u8]) -> bool {
    text.len() >= prefix.len() && &text[..prefix.len()] == prefix
}

fn parse_decimal(text: &[u8]) -> Option<u64> {
    let text = text.strip_prefix(b" ").unwrap_or(text);
    let text = text.strip_prefix(b"0x").unwrap_or(text);

    if text.is_empty() {
        return None;
    }

    let mut value = 0u64;

    for &byte in text {
        if !byte.is_ascii_digit() && !(byte.is_ascii_hexdigit() && text.starts_with(b"0x")) {
            break;
        }

        let digit = if byte.is_ascii_digit() {
            (byte - b'0') as u64
        } else {
            (byte.to_ascii_lowercase() - b'a' + 10) as u64
        };

        value = value.saturating_mul(10).saturating_add(digit);
    }

    Some(value)
}

#[derive(Clone, Copy)]
struct PartitionInfo {
    device: u8,
    index: u8,
    kind: u8, // 1 = ext4, 2 = EFI System, 0 = прочее
    start: u32,
    sectors: u32,
}

static mut CURRENT_BLK: usize = 0;
static mut SELECTED_START: u32 = 0;
static mut SELECTED_SECTORS: u32 = 0;
static mut SELECTED_DEVICE: u8 = 0;
static mut SELECTED_VALID: bool = false;

pub(crate) fn selected_disk_lba() -> u32 {
    unsafe { SELECTED_START }
}

pub(crate) fn selected_disk_sectors() -> u32 {
    unsafe { SELECTED_SECTORS }
}

static mut PARTITIONS: [PartitionInfo; 16] = [PartitionInfo {
    device: 0,
    index: 0,
    kind: 0,
    start: 0,
    sectors: 0,
}; 16];
static mut PARTITION_COUNT: usize = 0;

fn blk_activate(index: usize) -> bool {
    if unsafe { BLK_BASE == 0 || !BLK_READY } {
        if !virtio_blk_init() {
            return false;
        }
    }

    if unsafe { CURRENT_BLK } == index {
        return true;
    }

    if index == 1 {
        if virtio_blk_use_second() {
            unsafe {
                CURRENT_BLK = 1;
            }
            true
        } else {
            false
        }
    } else if unsafe { core::ptr::read(core::ptr::addr_of!(SAVED_BLK)).is_some() } {
        virtio_blk_swap_saved();
        unsafe {
            CURRENT_BLK = 0;
        }
        true
    } else {
        virtio_blk_init()
    }
}

fn partition_type_ext4(device: u8, start: u32) -> bool {
    let _ = device;
    let mut sector = [0u8; 512];

    if !virtio_blk_read((start as u64) + 2, &mut sector) {
        return false;
    }

    sector[56] == 0x53 && sector[57] == 0xef
}

fn read_partition_table(index: usize, out: &mut [PartitionInfo; 16], count: &mut usize) {
    if !blk_activate(index) {
        return;
    }

    let mut sector = [0u8; 512];

    if !virtio_blk_read(0, &mut sector) {
        return;
    }

    let mbr = sector[510] == 0x55 && sector[511] == 0xaa;

    if mbr && sector[446 + 4] != 0 && sector[446 + 4] != 0xee {
        for entry in 0..4 {
            let base = 446 + entry * 16;
            let kind = sector[base + 4];

            if kind == 0 {
                continue;
            }

            let start = u32::from_le_bytes([
                sector[base + 8],
                sector[base + 9],
                sector[base + 10],
                sector[base + 11],
            ]);
            let sectors = u32::from_le_bytes([
                sector[base + 12],
                sector[base + 13],
                sector[base + 14],
                sector[base + 15],
            ]);

            if *count >= out.len() {
                return;
            }

            let ext4 = kind == 0x83 && partition_type_ext4(index as u8, start);
            out[*count] = PartitionInfo {
                device: index as u8,
                index: entry as u8 + 1,
                kind: if ext4 { 1 } else { 0 },
                start,
                sectors,
            };
            *count += 1;
        }

        return;
    }

    // GPT
    if !virtio_blk_read(1, &mut sector) || &sector[..8] != b"EFI PART" {
        return;
    }

    let entries_lba = u64::from_le_bytes(sector[72..80].try_into().unwrap());
    let entry_count = u32::from_le_bytes(sector[80..84].try_into().unwrap()).min(8);
    let entry_size = u32::from_le_bytes(sector[84..88].try_into().unwrap()) as usize;

    if entry_size < 128 || !virtio_blk_read(entries_lba, &mut sector) {
        return;
    }

    for entry in 0..entry_count as usize {
        let offset = entry * entry_size;

        if offset + 128 > sector.len() {
            break;
        }

        let mut is_zero = true;
        for &byte in &sector[offset..offset + 16] {
            if byte != 0 {
                is_zero = false;
                break;
            }
        }

        if is_zero {
            continue;
        }

        let type_guid = &sector[offset..offset + 16];
        let start = u32::from_le_bytes([
            sector[offset + 32],
            sector[offset + 33],
            sector[offset + 34],
            sector[offset + 35],
        ]);
        let last = u32::from_le_bytes([
            sector[offset + 40],
            sector[offset + 41],
            sector[offset + 42],
            sector[offset + 43],
        ]);

        let efi = type_guid[0] == 0x28 && type_guid[1] == 0x73 && type_guid[2] == 0x2a && type_guid[3] == 0xc1;
        // Linux filesystem data: 0FC63DAF-8483-4772-8E79-3D69D8477DE4.
        // В памяти GUID хранится little-endian: AF 3D C6 0F ...
        let linux = type_guid[0] == 0xaf
            && type_guid[1] == 0x3d
            && (type_guid[2] == 0xc6 || type_guid[2] == 0x63)
            && type_guid[3] == 0x0f;

        if *count >= out.len() {
            return;
        }

        out[*count] = PartitionInfo {
            device: index as u8,
            index: entry as u8 + 1,
            kind: if linux && partition_type_ext4(index as u8, start) {
                1
            } else if efi {
                2
            } else {
                0
            },
            start,
            sectors: last.saturating_sub(start) + 1,
        };
        *count += 1;
    }
}

fn scan_partitions() {
    let mut count = 0usize;
    let mut partitions = [PartitionInfo {
        device: 0,
        index: 0,
        kind: 0,
        start: 0,
        sectors: 0,
    }; 16];

    // Порядок слотов QEMU не гарантирован: читаем оба диска, затем
    // выбираем раздел с ext4 как корневой.
    read_partition_table(0, &mut partitions, &mut count);

    if blk_activate(1) {
        read_partition_table(1, &mut partitions, &mut count);
        let _ = blk_activate(0);
    }

    unsafe {
        SELECTED_VALID = false;

        for partition in partitions[..count].iter() {
            if partition.kind == 1 {
                SELECTED_START = partition.start;
                SELECTED_SECTORS = partition.sectors;
                SELECTED_DEVICE = partition.device;
                SELECTED_VALID = true;
                break;
            }
        }

        PARTITIONS = partitions;
        PARTITION_COUNT = count;
    }
}

fn shell_listpart() {
    scan_partitions();
    let count = unsafe { PARTITION_COUNT };

    if count == 0 {
        uart_write(b"No partitions found\n");
        return;
    }

    uart_write(b"Disk partitions:\n");

    for index in 0..count {
        let partition = unsafe { PARTITIONS[index] };
        let letter = b'a' + partition.device;

        uart_write(b"/dsk/");
        uart_put(letter);
        print_u64(partition.index as u64);
        uart_write(b"  (");
        print_u64(partition.index as u64);
        uart_write(b")  disk ");
        print_u64(partition.device as u64 + 1);
        uart_write(b"  ");

        match partition.kind {
            1 => uart_write(b"ext2/3/4"),
            2 => uart_write(b"EFI System"),
            _ => uart_write(b"Other"),
        }

        uart_write(b"  LBA ");
        print_u64(partition.start as u64);
        uart_write(b"  sectors ");
        print_u64(partition.sectors as u64);
        uart_write(b"\n");
    }
}

fn shell_cdpart(reference: &[u8]) {
    if reference.is_empty() {
        uart_write(b"cdpart: usage: cdpart <a1|n>\n");
        return;
    }

    scan_partitions();
    let count = unsafe { PARTITION_COUNT };
    let mut device = unsafe { CURRENT_BLK };
    let mut number = 0u32;
    let mut start_index = 0usize;

    if reference[0].is_ascii_alphabetic() {
        device = (reference[0].to_ascii_lowercase() - b'a') as usize;
        start_index = 1;
    }

    let digits = &reference[start_index..];

    if digits.is_empty() {
        uart_write(b"cdpart: usage: cdpart <a1|n>\n");
        return;
    }

    for &byte in digits {
        if !byte.is_ascii_digit() {
            uart_write(b"cdpart: invalid partition\n");
            return;
        }
        number = number.saturating_mul(10).saturating_add((byte - b'0') as u32);
    }

    let mut found = None;

    for index in 0..count {
        let partition = unsafe { PARTITIONS[index] };
        if partition.device as usize == device && partition.index as u32 == number {
            found = Some(partition);
            break;
        }
    }

    let Some(partition) = found else {
        uart_write(b"cdpart: partition not found\n");
        return;
    };

    if partition.kind != 1 {
        uart_write(b"cdpart: not an ext4 partition\n");
        return;
    }

    if !blk_activate(device) {
        uart_write(b"cdpart: block device not available\n");
        return;
    }

    unsafe {
        CURRENT_BLK = device;
        FILESYSTEM = None;
    }

    match ext4::Ext4::mount_read_write(&BLOCK_DEVICE, partition.start, partition.sectors) {
        Ok(filesystem) => {
            unsafe {
                FILESYSTEM = Some(filesystem);
            }
            uart_write(b"cdpart: selected /dsk/");
            uart_put(b'a' + device as u8);
            print_u64(number as u64);
            uart_write(b" (ext4)\n");
        }
        Err(_) => {
            uart_write(b"cdpart: mount failed\n");
        }
    }
}

static mut CWD: [u8; 256] = [b'/'; 256];
static mut CWD_LEN: usize = 1;

fn cwd_copy(out: &mut [u8; 256]) -> usize {
    let length = unsafe { CWD_LEN };

    unsafe {
        core::ptr::copy_nonoverlapping(
            core::ptr::addr_of!(CWD) as *const u8,
            out.as_mut_ptr(),
            length,
        );
    }

    length
}

fn cwd_set(path: &[u8]) {
    let length = path.len().min(256);
    unsafe {
        CWD[..length].copy_from_slice(&path[..length]);
        CWD_LEN = length;
    }
}

/// Нормализует путь относительно текущего каталога.
fn resolve_path(input: &[u8], out: &mut [u8; 256]) -> usize {
    let mut length = if input.first() == Some(&b'/') {
        out[0] = b'/';
        1
    } else {
        cwd_copy(out)
    };

    for component in input.split(|&byte| byte == b'/') {
        if component.is_empty() || component == b"." {
            continue;
        }

        if component == b".." {
            while length > 1 && out[length - 1] != b'/' {
                length -= 1;
            }
            if length > 1 {
                length -= 1;
            }
            continue;
        }

        if length > 1 && out[length - 1] != b'/' {
            if length < out.len() {
                out[length] = b'/';
                length += 1;
            }
        }

        for &byte in component {
            if length >= out.len() {
                break;
            }
            out[length] = byte;
            length += 1;
        }
    }

    length
}

fn resolve_or_copy(input: &[u8], out: &mut [u8; 256]) -> usize {
    if input.is_empty() {
        cwd_copy(out)
    } else {
        resolve_path(input, out)
    }
}

fn parse_i32(text: &[u8]) -> Option<i32> {
    if text.is_empty() {
        return None;
    }

    let mut value = 0i32;
    let mut negative = false;
    let mut start = 0;

    if text[0] == b'-' {
        negative = true;
        start = 1;
    } else if text[0] == b'+' {
        start = 1;
    }

    if start == text.len() {
        return None;
    }

    for &byte in &text[start..] {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.saturating_mul(10).saturating_add((byte - b'0') as i32);
    }

    Some(if negative { -value } else { value })
}

fn print_i32(value: i32) {
    if value < 0 {
        uart_put(b'-');
    }
    print_u64(value.unsigned_abs() as u64);
}

fn shell_about() {
    uart_write(b"Perfix\n");
    uart_write(b"Copyright (C) 2026 SypherOne WAIC\n");
    uart_write(b"\n");
    uart_write(b"This program comes with ABSOLUTELY NO WARRANTY.\n");
    uart_write(b"This is free software, and you are welcome to\n");
    uart_write(b"redistribute it under certain conditions.\n");
}

fn shell_version() {
    uart_write(b"Perfix\n");
    uart_write(b"OS version: 0.4.2\n");
    uart_write(b"Architecture: aarch64\n");
    uart_write(b"Language: ru\n");
    uart_write(b"Status: development\n");
    uart_write(b"Framebuffer: ");

    if ramfb::active() {
        uart_write(b"1024x768x32, ramfb");
    } else {
        uart_write(b"text, UART");
    }

    uart_write(b"\n");
}

fn shell_push(out: &mut [u8], length: &mut usize, data: &[u8]) {
    for &byte in data {
        if *length >= out.len() {
            return;
        }
        out[*length] = byte;
        *length += 1;
    }
}

fn shell_push_dec(out: &mut [u8], length: &mut usize, mut value: u64) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 && count < digits.len() {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
    }

    while count > 0 {
        count -= 1;
        shell_push(out, length, &[digits[count]]);
    }
}

fn shell_push_uptime(out: &mut [u8], length: &mut usize, seconds: u64) {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let secs = seconds % 60;

    if days > 0 {
        shell_push_dec(out, length, days);
        shell_push(out, length, b"d ");
        shell_push_dec(out, length, hours);
        shell_push(out, length, b"h ");
        shell_push_dec(out, length, minutes);
        shell_push(out, length, b"m");
    } else if hours > 0 {
        shell_push_dec(out, length, hours);
        shell_push(out, length, b"h ");
        shell_push_dec(out, length, minutes);
        shell_push(out, length, b"m");
    } else if minutes > 0 {
        shell_push_dec(out, length, minutes);
        shell_push(out, length, b"m ");
        shell_push_dec(out, length, secs);
        shell_push(out, length, b"s");
    } else {
        shell_push_dec(out, length, secs);
        shell_push(out, length, b"s");
    }
}

fn disk_space_bytes() -> Option<(u64, u64)> {
    let filesystem = filesystem()?;
    let superblock = &filesystem.superblock;
    let total = superblock.blocks_count * superblock.block_size as u64;
    let free = superblock.free_blocks_count * superblock.block_size as u64;
    Some((total, free))
}

fn heap_used_bytes() -> u64 {
    unsafe {
        let next = core::ptr::read_volatile(core::ptr::addr_of!(HEAP_NEXT));
        let start = core::ptr::read_volatile(core::ptr::addr_of!(HEAP_START_GLOBAL));
        next.saturating_sub(start)
    }
}

fn shell_fetch_value(row: usize, out: &mut [u8; 96]) -> usize {
    let mut length = 0usize;
    let _ = mount_filesystem();

    match row {
        0 => shell_push(out, &mut length, b"root"),
        1 => {
            shell_push(out, &mut length, b"Perfix 0.4.2");
        }
        2 => {
            shell_push(out, &mut length, b"Perfix Kernel 0.4.2");
        }
        3 => {
            let seconds = unsafe { core::ptr::read_volatile(core::ptr::addr_of!(TICKS)) } / 100;
            shell_push_uptime(out, &mut length, seconds);
        }
        4 => {
            shell_push_dec(out, &mut length, pfpak::installed_count() as u64);
            shell_push(out, &mut length, b" Paks");
        }
        5 => shell_push(out, &mut length, b"Perfix Shell/PTerm"),
        6 => shell_push(out, &mut length, b"1024x768x32"),
        7 => {
            shell_push(out, &mut length, b"PDesk ");
            shell_push(out, &mut length, pdesk::VERSION.as_bytes());
        }
        8 => shell_push(out, &mut length, b"ARMv8 (QEMU virt)"),
        9 => {
            let total = unsafe { core::ptr::read_volatile(core::ptr::addr_of!(MEMORY_SIZE_GLOBAL)) };
            let used = heap_used_bytes();
            shell_push_dec(out, &mut length, (used + 512 * 1024) / (1024 * 1024));
            shell_push(out, &mut length, b" MB / ");
            shell_push_dec(out, &mut length, (total + 512 * 1024) / (1024 * 1024));
            shell_push(out, &mut length, b" MB");
        }
        10 => {
            shell_push(out, &mut length, b"/dsk/a1");

            match disk_space_bytes() {
                Some((total, free)) => {
                    shell_push(out, &mut length, b" (");
                    shell_push_dec(out, &mut length, (total - free) / (1024 * 1024));
                    shell_push(out, &mut length, b" MB / ");
                    shell_push_dec(out, &mut length, total / (1024 * 1024));
                    shell_push(out, &mut length, b" MB)");
                }
                None => shell_push(out, &mut length, b" (unavailable)"),
            }
        }
        11 => shell_push(out, &mut length, b"virtio-net"),
        12 => shell_push(out, &mut length, b"ru"),
        _ => {}
    }

    length
}

fn shell_fetch(_memory_base: u64, _memory_size: u64) {
    const LOGO: [&[u8]; 6] = [
        b" ____   Perfix",
        b"|  _ \\  0.4.2",
        b"| |_) |",
        b"|  __/",
        b"|_|",
        b"",
    ];
    const LABELS: [&[u8]; 13] = [
        b"User",
        b"OS",
        b"Kernel",
        b"Uptime",
        b"Packages",
        b"Shell",
        b"Frame Buffer",
        b"Desktop Environment",
        b"CPU",
        b"Memory",
        b"Disk",
        b"NIC",
        b"Locale",
    ];

    let capturing = capture_active();
    let column = if capturing { 32usize } else { 22usize };

    if capturing {
        uart_write(b"\x1b[PLOGO]\n");
    }

    for row in 0..LABELS.len() {
        let mut line = [b' '; 128];
        let mut length = 0usize;

        if !capturing && row < LOGO.len() {
            shell_push(&mut line, &mut length, LOGO[row]);
        }

        while length < column {
            line[length] = b' ';
            length += 1;
        }

        shell_push(&mut line, &mut length, LABELS[row]);
        shell_push(&mut line, &mut length, b":");

        let label_end = column + 21;

        while length < label_end {
            line[length] = b' ';
            length += 1;
        }

        let mut value = [0u8; 96];
        let value_len = shell_fetch_value(row, &mut value);
        shell_push(&mut line, &mut length, &value[..value_len]);
        line[length] = b'\n';
        length += 1;
        uart_write(&line[..length]);
    }
}

pub(crate) fn fetch_summary(out: &mut [u8]) -> usize {
    let mut length = 0usize;
    let _ = mount_filesystem();

    crate::shell_push(out, &mut length, b"OS: Perfix 0.4.2\n");
    crate::shell_push(out, &mut length, b"CPU: ARMv8 (QEMU virt)\n");

    let total = unsafe { core::ptr::read_volatile(core::ptr::addr_of!(MEMORY_SIZE_GLOBAL)) };
    crate::shell_push(out, &mut length, b"RAM: ");
    crate::shell_push_dec(out, &mut length, (total + 512 * 1024) / (1024 * 1024));
    crate::shell_push(out, &mut length, b" MiB\n");

    crate::shell_push(out, &mut length, b"Space: ");

    match disk_space_bytes() {
        Some((total, free)) => {
            crate::shell_push_dec(out, &mut length, free / (1024 * 1024));
            crate::shell_push(out, &mut length, b" MB free / ");
            crate::shell_push_dec(out, &mut length, total / (1024 * 1024));
            crate::shell_push(out, &mut length, b" MB total\n");
        }
        None => crate::shell_push(out, &mut length, b"unavailable\n"),
    }

    crate::shell_push(out, &mut length, b"Display: 1024x768x32\n");
    length
}

fn shell_diskinfo() {
    if virtio_blk_init() {
        let sectors = virtio_blk_capacity();
        uart_write(b"Disk 0: virtio-blk, sectors=");
        print_u64(sectors);
        uart_write(b" (");
        print_u64(sectors / 2048);
        uart_write(b" MiB)\n");
    } else {
        uart_write(b"Disk: virtio-blk not found\n");
    }
}

fn shell_charset() {
    uart_write(b"CP866 charset:\n");

    for row in 0..16 {
        for column in 0..16 {
            let code = row * 16 + column;

            if code < 0x20 || code == 0x7f {
                uart_write(b".. ");
            } else {
                let mut bytes = [0u8; 1];
                bytes[0] = code as u8;
                uart_write(&bytes);
                uart_put(b' ');
            }
        }
        uart_write(b"\n");
    }
}

fn timezone_minutes_shell() -> i32 {
    let Some(filesystem) = filesystem() else {
        return 0;
    };

    let Some(inode) = filesystem.find_inode_path(b"etc/timezone").ok().flatten() else {
        return 0;
    };

    let Some(info) = filesystem.read_inode(inode).ok() else {
        return 0;
    };

    if info.size > 16 {
        return 0;
    }

    let mut buffer = [0u8; 16];
    let Ok(length) = filesystem.read_file(inode, 0, &mut buffer[..info.size as usize]) else {
        return 0;
    };

    let mut value = 0i32;
    let mut negative = false;
    let mut digits = 0;

    for &byte in &buffer[..length] {
        match byte {
            b'-' => negative = true,
            b'0'..=b'9' => {
                value = value.saturating_mul(10).saturating_add((byte - b'0') as i32);
                digits += 1;
            }
            _ => break,
        }
    }

    if digits == 0 { 0 } else if negative { -value } else { value }
}

fn set_timezone_shell(minutes: i32) -> bool {
    let Some(filesystem) = filesystem() else {
        return false;
    };

    let mut text = [0u8; 16];
    let mut length = 0usize;
    let mut value = minutes;

    if value < 0 {
        text[length] = b'-';
        length += 1;
        value = -value;
    }

    let mut digits = [0u8; 8];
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
        text[length] = digits[count];
        length += 1;
    }

    text[length] = b'\n';
    length += 1;

    filesystem.write_file_path(b"etc/timezone", &text[..length]).is_ok()
}

fn shell_timezone(argument: Option<&[u8]>) {
    match argument {
        None => {
            let minutes = timezone_minutes_shell();
            uart_write(b"timezone: GMT");
            if minutes >= 0 { uart_put(b'+'); }
            print_i32(minutes / 60);
            uart_write(b"\n");
        }
        Some(value) => {
            let text = value.strip_prefix(b"GMT").unwrap_or(value);
            match parse_i32(text) {
                Some(hours) if (-12..=14).contains(&hours) => {
                    let _ = set_timezone_shell(hours * 60);
                    uart_write(b"timezone set: GMT");

                    if hours >= 0 {
                        uart_put(b'+');
                    }

                    print_i32(hours);
                    uart_write(b"\n");
                }
                _ => uart_write(b"timezone: usage: timezone <GMT+N>\n"),
            }
        }
    }
}

fn shell_time(argument: Option<&[u8]>) {
    if let Some(value) = argument {
        if value == b"sync" || value.starts_with(b"sync ") {
            let host = value.strip_prefix(b"sync ").unwrap_or(b"");

            let host = if host.is_empty() {
                b"pool.ntp.org" as &[u8]
            } else {
                host
            };

            match shell_time_sync(host) {
                Ok(address) => {
                    uart_write(b"time synced: ");
                    for index in 0..4 {
                        print_u64(address[index] as u64);
                        if index < 3 {
                            uart_put(b'.');
                        }
                    }
                    uart_write(b"\n");
                }
                Err(message) => {
                    uart_write(message);
                    uart_write(b"\n");
                }
            }

            return;
        }
    }

    match rtc_seconds() {
        Some(seconds) => {
            let offset = timezone_minutes_shell() as i64 * 60;
            let local = (seconds as i64 + offset).max(0) as u64;

            uart_write(b"time: ");
            print_datetime(local, true);
            uart_write(b" GMT");
            let minutes = timezone_minutes_shell();
            if minutes >= 0 { uart_put(b'+'); }
            print_i32(minutes / 60);
            uart_write(b"\n");
        }
        None => uart_write(b"time: RTC not available\n"),
    }
}

fn browse_flush(line: &mut [u8; 80], length: &mut usize) {
    uart_write(&line[..*length]);
    uart_write(b"\n");
    *length = 0;
}

fn shell_browse(url: &[u8]) {
    let mut buffer = [0u8; 32768];

    let length = match net_http_get(url, &mut buffer) {
        Ok(length) => length,
        Err(reason) => {
            uart_write(b"browse: ");
            uart_write(reason);
            uart_write(b"\n");
            return;
        }
    };

    uart_write(b"browse: ");
    uart_write(url);
    uart_write(b"\n\n");

    let html = &buffer[..length];
    let mut line = [0u8; 80];
    let mut line_len = 0usize;
    let mut break_at = 0usize;
    let mut in_tag = false;
    let mut skip_tag = 0u8;
    let mut index = 0usize;

    while index < html.len() {
        let byte = html[index];

        if byte == b'<' {
            let rest = &html[index..];

            if rest.len() >= 7 && rest[..7].eq_ignore_ascii_case(b"<script") {
                skip_tag = 1;
            } else if rest.len() >= 8 && rest[..8].eq_ignore_ascii_case(b"</script") {
                skip_tag = 0;
            } else if rest.len() >= 6 && rest[..6].eq_ignore_ascii_case(b"<style") {
                skip_tag = 2;
            } else if rest.len() >= 7 && rest[..7].eq_ignore_ascii_case(b"</style") {
                skip_tag = 0;
            } else if (rest.len() >= 3 && rest[..3].eq_ignore_ascii_case(b"<p>"))
                || (rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(b"<br>"))
            {
                if line_len > 0 {
                    browse_flush(&mut line, &mut line_len);
                    break_at = 0;
                }
            }

            in_tag = true;
            index += 1;
            continue;
        }

        if byte == b'>' {
            in_tag = false;
            index += 1;
            continue;
        }

        if in_tag || skip_tag != 0 {
            index += 1;
            continue;
        }

        let (character, consumed) = if byte == b'&' {
            let rest = &html[index..];

            if rest.len() >= 5 && rest[..5] == *b"&amp;" {
                (b'&', 5)
            } else if rest.len() >= 4 && rest[..4] == *b"&lt;" {
                (b'<', 4)
            } else if rest.len() >= 4 && rest[..4] == *b"&gt;" {
                (b'>', 4)
            } else if rest.len() >= 6 && rest[..6] == *b"&quot;" {
                (b'"', 6)
            } else if rest.len() >= 5 && rest[..5] == *b"&#39;" {
                (b'\'', 5)
            } else if rest.len() >= 6 && rest[..6] == *b"&nbsp;" {
                (b' ', 6)
            } else {
                (b'&', 1)
            }
        } else {
            (byte, 1)
        };

        index += consumed;

        if character == b'\n' || character == b'\r' {
            if line_len > 0 {
                browse_flush(&mut line, &mut line_len);
                break_at = 0;
            }
            continue;
        }

        if character == b'\t' || character == b' ' {
            if line_len == 0 {
                continue;
            }

            if character == b' ' && line_len < line.len() {
                line[line_len] = b' ';
                line_len += 1;
                break_at = line_len - 1;
            }

            if line_len >= 78 {
                browse_flush(&mut line, &mut line_len);
                break_at = 0;
            }
            continue;
        }

        if line_len >= 78 {
            if break_at > 0 {
                let split = break_at;
                uart_write(&line[..split]);
                uart_write(b"\n");

                let carry = line_len - split - 1;
                line.copy_within(split + 1..line_len, 0);
                line_len = carry;
                break_at = 0;
            } else {
                browse_flush(&mut line, &mut line_len);
            }
        }

        if line_len < line.len() {
            line[line_len] = character;
            line_len += 1;
        }
    }

    if line_len > 0 {
        browse_flush(&mut line, &mut line_len);
    }
}

fn shell_mkfs(argument: &[u8]) {
    let number = if argument.is_empty() {
        1
    } else {
        match parse_decimal(argument) {
            Some(value) => value,
            None => {
                uart_write(b"Usage: mkfs.ext4 <partition number>\n");
                return;
            }
        }
    };

    if number != 1 {
        uart_write(b"mkfs.ext4: only volume 1 is available on aarch64\n");
        return;
    }

    if !virtio_blk_init() {
        uart_write(b"mkfs.ext4: no block device\n");
        return;
    }

    unsafe {
        FILESYSTEM = None;
    }

    uart_write(b"Formatting partition as ext4...\n");

    match ext4::format_ext4(&BLOCK_DEVICE, 2048, 120_000) {
        Ok(info) => {
            let _ = &info;
            uart_write(b"Format complete: ext4 filesystem created\n");

            if mount_filesystem() {
                uart_write(b"ext4: mounted\n");
            }
        }
        Err(error) => {
            uart_write(b"Format failed: ");
            print_u64(error as u64);
            uart_write(b"\n");
        }
    }
}

fn shell_divzero() {
    let result: u64;
    unsafe {
        core::arch::asm!(
            "sdiv {result}, {numerator}, {zero}",
            result = out(reg) result,
            numerator = in(reg) 5u64,
            zero = in(reg) 0u64,
        );
    }

    uart_write(b"divzero: sdiv 5/0 -> ");
    print_u64(result);
    uart_write(b" (AArch64 does not trap on divide by zero)\n");
}

fn shell_pagefault() {
    unsafe {
        let sctlr: u64;
        core::arch::asm!("mrs {}, sctlr_el1", out(reg) sctlr);
        EXPECT_FAULT = true;
        core::arch::asm!("msr sctlr_el1, {}", in(reg) sctlr | 2);
        core::arch::asm!("isb");

        let mut value = 0u64;
        core::arch::asm!(
            "ldr {value}, [{address}]",
            value = out(reg) value,
            address = in(reg) 0x4000_0001u64,
            options(nostack),
        );

        core::arch::asm!("msr sctlr_el1, {}", in(reg) sctlr);
        core::arch::asm!("isb");
        EXPECT_FAULT = false;
        let _ = value;
    }

    uart_write(b"pagefault: test finished\n");
}

fn shell_calc(argument: &[u8]) {
    let mut parts = [&[][..]; 3];
    let mut count = 0usize;

    for token in argument.split(|&byte| byte == b' ') {
        if token.is_empty() {
            continue;
        }
        if count < 3 {
            parts[count] = token;
            count += 1;
        }
    }

    if count != 3 {
        uart_write(b"Usage: calc <n> <+|-|*|/> <n>\n");
        return;
    }

    let Some(left) = parse_i32(parts[0]) else {
        uart_write(b"Invalid number.\n");
        return;
    };
    let Some(right) = parse_i32(parts[2]) else {
        uart_write(b"Invalid number.\n");
        return;
    };

    let result = match parts[1] {
        b"+" => left.wrapping_add(right),
        b"-" => left.wrapping_sub(right),
        b"*" => left.wrapping_mul(right),
        b"/" => {
            if right == 0 {
                uart_write(b"Division by zero.\n");
                return;
            }
            left.wrapping_div(right)
        }
        _ => {
            uart_write(b"Unknown operator. Use + - * /\n");
            return;
        }
    };

    uart_write(b"= ");
    print_i32(result);
    uart_write(b"\n");
}

fn shell_write(argument: &[u8]) {
    let Some(position) = argument.iter().position(|&byte| byte == b' ') else {
        uart_write(b"usage: write <file> <text>\n");
        return;
    };

    let name = &argument[..position];
    let text = &argument[position + 1..];
    let mut path = [0u8; 256];
    let length = resolve_path(name, &mut path);

    let mut combined = [0u8; 512];
    let mut combined_len = 0usize;

    for &byte in &path[..length] {
        if combined_len < combined.len() {
            combined[combined_len] = byte;
            combined_len += 1;
        }
    }

    combined[combined_len] = b' ';
    combined_len += 1;

    for &byte in text {
        if combined_len < combined.len() {
            combined[combined_len] = byte;
            combined_len += 1;
        }
    }

    ext4_write_file(&combined[..combined_len]);
}

fn shell_rmdir(path: &[u8]) {
    let mut resolved = [0u8; 256];
    let length = resolve_path(path, &mut resolved);
    let relative = &resolved[1..length];

    match filesystem() {
        Some(filesystem) => {
            if filesystem.remove_directory_path(relative).is_ok() {
                uart_write(b"rmdir: done\n");
            } else {
                uart_write(b"rmdir: failed\n");
            }
        }
        None => uart_write(b"rmdir: no filesystem\n"),
    }
}

pub(crate) fn shell_prompt_text(out: &mut [u8]) -> usize {
    let mut length = 0usize;
    shell_push(out, &mut length, b"perfix[");
    shell_push(
        out,
        &mut length,
        if crate::input::layout_russian() {
            b"RU"
        } else {
            b"EN"
        },
    );
    shell_push(out, &mut length, b"] ");

    let mut cwd = [0u8; 256];
    let cwd_length = cwd_copy(&mut cwd);
    let cwd = &cwd[..cwd_length];

    if cwd.len() <= 34 {
        shell_push(out, &mut length, cwd);
    } else {
        shell_push(out, &mut length, b"...");
        shell_push(out, &mut length, &cwd[cwd.len() - 31..]);
    }

    shell_push(out, &mut length, b"> ");
    length
}

fn print_prompt() {
    let mut buffer = [0u8; 80];
    let length = shell_prompt_text(&mut buffer);
    uart_write(&buffer[..length]);
}

fn shell_cd(path: &[u8]) {
    let mut resolved = [0u8; 256];
    let length = resolve_path(path, &mut resolved);

    match filesystem() {
        Some(filesystem) => {
            match filesystem.read_inode(
                match filesystem.find_inode_path(&resolved[1..length]) {
                    Ok(Some(inode)) => inode,
                    _ => {
                        uart_write(b"cd: not found\n");
                        return;
                    }
                },
            ) {
                Ok(info) if info.is_directory => {
                    cwd_set(&resolved[..length]);
                    uart_write(b"cd: ");
                    uart_write(&resolved[..length]);
                    uart_write(b"\n");
                }
                _ => uart_write(b"cd: not a directory\n"),
            }
        }
        None => uart_write(b"cd: no filesystem\n"),
    }
}

fn shell_pwd() {
    let mut path = [0u8; 256];
    let length = cwd_copy(&mut path);
    uart_write(&path[..length]);
    uart_write(b"\n");
}

fn shell_program(name: &[u8]) {
    let mut path = [0u8; 256];

    for directory in [&b"/bin/"[..], &b"/usr/bin/"[..], &b"/apps/"[..], &b"/lib/"[..]] {
        let mut buffer = [0u8; 256];
        let mut length = 0usize;

        for &byte in directory {
            buffer[length] = byte;
            length += 1;
        }
        for &byte in name {
            if length < buffer.len() {
                buffer[length] = byte;
                length += 1;
            }
        }

        if let Some(filesystem) = filesystem() {
            if filesystem.find_inode_path(&buffer[1..length]).ok().flatten().is_some() {
                exec_elf(&buffer[..length]);
                return;
            }
        }
    }

    let _ = path;
    uart_write(b"program: not found\n");
}

fn parse_ipv4(text: &[u8]) -> Option<[u8; 4]> {
    let mut address = [0u8; 4];
    let mut index = 0usize;
    let mut value = 0u32;
    let mut digits = 0usize;

    for &byte in text {
        if byte.is_ascii_digit() {
            value = value * 10 + (byte - b'0') as u32;
            digits += 1;

            if value > 255 || digits > 3 {
                return None;
            }
        } else if byte == b'.' {
            if index >= 3 || digits == 0 {
                return None;
            }
            address[index] = value as u8;
            index += 1;
            value = 0;
            digits = 0;
        } else {
            return None;
        }
    }

    if index != 3 || digits == 0 {
        return None;
    }

    address[3] = value as u8;
    Some(address)
}

fn print_man(argument: &[u8]) {
    let text = if argument.is_empty() {
        crate::man::INDEX
    } else {
        match crate::man::page(argument) {
            Some(page) => page,
            None => {
                uart_write(b"man: no page for this command\n");
                uart_write(b"Try 'man' without arguments.\n");
                print_prompt();
                return;
            }
        }
    };

    for line in text.split(|&byte| byte == b'\n') {
        uart_write(line);
        uart_write(b"\r\n");
    }
}

fn shell_help() {
    uart_write(b"Available commands:\n");
    uart_write(b"help      - show commands\n");
    uart_write(b"man <cmd> - manual page for a command\n");
    uart_write(b"about     - about Perfix\n");
    uart_write(b"version   - OS information\n");
    uart_write(b"clear     - clear the screen\n");
    uart_write(b"divzero   - test CPU exception\n");
    uart_write(b"pagefault - test page fault\n");
    uart_write(b"diskinfo  - read boot sector\n");
    uart_write(b"mount     - show volume info\n");
    uart_write(b"ls [path] - list directory contents\n");
    uart_write(b"cat <file>- print file contents\n");
    uart_write(b"charset   - show CP866 glyphs\n");
    uart_write(b"write <f> <text> - create/overwrite file\n");
    uart_write(b"tedit <file> - nano-like text editor\n");
    uart_write(b"rm <file> - delete file\n");
    uart_write(b"mkdir <dir> - create directory\n");
    uart_write(b"rmdir <dir> - remove empty directory\n");
    uart_write(b"cd <dir>  - change directory\n");
    uart_write(b"pwd       - print working directory\n");
    uart_write(b"Up/Down   - command history\n");
    uart_write(b"listpart  - list partitions\n");
    uart_write(b"cdpart <a1|n> - select partition\n");
    uart_write(b"fetch     - system information\n");
    uart_write(b"halt      - turn off the computer\n");
    uart_write(b"reboot    - restart the computer\n");
    uart_write(b"calc      - simple calculator\n");
    uart_write(b"cp <src> <dst> - copy file\n");
    uart_write(b"mv <src> <dst> - move file\n");
    uart_write(b"mouse     - PS/2 mouse demo\n");
    uart_write(b"guinit    - start pdesk (GUI)\n");
    uart_write(b"timezone <GMT+N> - set time zone\n");
    uart_write(b"time [sync [host]] - set clock via SNTP\n");
    uart_write(b"mkfs.ext4 <n> - format partition as ext4\n");
    uart_write(b"elev <cmd> - run one command as superuser\n");
    uart_write(b"exec <file> - run a static ELF program\n");
    uart_write(b"lspci     - list PCI devices\n");
    uart_write(b"net       - network interface info\n");
    uart_write(b"ping <ip> - send ICMP echo requests\n");
    uart_write(b"browse <url> - simple HTML browser\n");
    uart_write(b"pfpak     - package manager (pfpak for help)\n");
    uart_write(b"usb       - USB controller and devices\n");
    uart_write(b"mtrr      - memory type ranges\n");
    uart_write(b"program   - run from /bin,/usr/bin,/lib,/apps\n");
    uart_write(b"sound [test|info|volume|tone] - AC'97 audio\n");
    if second_disk_sectors().is_some() {
        uart_write(b"install [n] [format] - install Perfix\n");
        uart_write(b"setup [n] [format]   - alias for install\n");
    }
}

fn ext4_list_path(path: &[u8]) {
    if !mount_filesystem() {
        return;
    }

    let filesystem = unsafe {
        (*core::ptr::addr_of!(FILESYSTEM)).as_ref().unwrap()
    };

    let relative = path.strip_prefix(b"/").unwrap_or(path);
    let inode = if relative.is_empty() {
        2
    } else {
        match filesystem.find_inode_path(relative) {
            Ok(Some(inode)) => inode,
            _ => {
                uart_write(b"ls: not found\n");
                return;
            }
        }
    };

    uart_write(b"ext4: block size=");
    print_u64(filesystem.block_size() as u64);
    uart_write(b", blocks=");
    print_u64(filesystem.blocks_count());
    uart_write(b", inodes=");
    print_u64(filesystem.inodes_count() as u64);
    uart_write(b"\n");

    let result = filesystem.for_each_directory_entry(inode, |_entry, name, file_type| {
        uart_write(if file_type == 2 { b"DIR  " } else { b"FILE " });
        uart_write(name);
        uart_write(b"\n");
        true
    });

    if result.is_err() {
        uart_write(b"ext4: directory read failed\n");
    }
}

fn split_two_arguments(input: &[u8]) -> Option<(&[u8], &[u8])> {
    let position = input.iter().position(|&byte| byte == b' ')?;
    let first = &input[..position];
    let mut start = position + 1;

    while start < input.len() && input[start] == b' ' {
        start += 1;
    }

    Some((first, &input[start..]))
}

fn run_command(line: &[u8], memory_base: u64, memory_size: u64) {
    let mut ls_path = [0u8; 256];

    if line.is_empty() {
        return;
    }

    // Канонические команды i386-оболочки.
    if line == b"help" {
        shell_help();
        return;
    } else if line == b"man" || line.starts_with(b"man ") {
        let argument = line.strip_prefix(b"man ").unwrap_or(b"");
        print_man(argument);
        return;
    } else if line == b"about" {
        shell_about();
        return;
    } else if line == b"layout" {
        input::toggle_layout();
        uart_write(b"layout: ");
        uart_write(if input::layout_russian() { b"RU" } else { b"EN" });
        uart_write(b"\n");
        return;
    } else if line == b"version" {
        shell_version();
        return;
    } else if line == b"clear" {
        if fbconsole::active() {
            fbconsole::init();
        }
        uart_write(b"\x1b[2J\x1b[H");
        return;
    } else if line == b"fetch" {
        shell_fetch(memory_base, memory_size);
        return;
    } else if line == b"diskinfo" {
        shell_diskinfo();
        return;
    } else if line == b"sata" {
        uart_write(b"SATA: AHCI controller not found\n");
        return;
    } else if line == b"charset" {
        shell_charset();
        return;
    } else if line == b"listpart" {
        shell_listpart();
        return;
    } else if line == b"rootdir" || line == b"ls" {
        let length = cwd_copy(&mut ls_path);
        ext4_list_path(&ls_path[..length]);
        return;
    } else if let Some(path) = line.strip_prefix(b"ls ") {
        let length = resolve_path(path, &mut ls_path);
        ext4_list_path(&ls_path[..length]);
        return;
    } else if line == b"pwd" {
        shell_pwd();
        return;
    } else if let Some(path) = line.strip_prefix(b"cd ") {
        shell_cd(path);
        return;
    } else if let Some(reference) = line.strip_prefix(b"cdpart ") {
        shell_cdpart(reference);
        return;
    } else if line == b"ping" {
        net_ping(GATEWAY_IP);
        return;
    } else if let Some(argument) = line.strip_prefix(b"ping ") {
        match parse_ipv4(argument) {
            Some(destination) => net_ping(destination),
            None => uart_write(b"ping: usage: ping <ip>\n"),
        }
        return;
    } else if line == b"halt" {
        uart_write(b"halt: power off\n");
        psci_system_off();
    } else if line == b"time" {
        shell_time(None);
        return;
    } else if let Some(argument) = line.strip_prefix(b"time ") {
        shell_time(Some(argument));
        return;
    } else if line == b"timezone" {
        shell_timezone(None);
        return;
    } else if let Some(argument) = line.strip_prefix(b"timezone ") {
        shell_timezone(Some(argument));
        return;
    } else if let Some(argument) = line.strip_prefix(b"calc ") {
        shell_calc(argument);
        return;
    } else if let Some(argument) = line.strip_prefix(b"write ") {
        shell_write(argument);
        return;
    } else if let Some(path) = line.strip_prefix(b"rmdir ") {
        shell_rmdir(path);
        return;
    } else if line == b"guinit" {
        if pdesk_platform::run() {
            uart_write(b"guinit: pdesk exited\n");
        } else {
            uart_write(b"guinit: framebuffer unavailable\n");
        }
        return;
    } else if line == b"mouse" {
        window_demo();
        return;
    } else if line == b"lspci" {
        run_command(b"pci", memory_base, memory_size);
        return;
    } else if let Some(argument) = line.strip_prefix(b"browse ") {
        let _ = browser::browse(argument, 1);
        uart_write(b"\n");
        return;
    } else if let Some(argument) = line.strip_prefix(b"run ") {
        shell_program(argument);
        return;
    } else if let Some(argument) = line.strip_prefix(b"program ") {
        shell_program(argument);
        return;
    } else if let Some(argument) = line.strip_prefix(b"exec ") {
        let mut path = [0u8; 256];
        let length = resolve_path(argument, &mut path);
        exec_elf(&path[..length]);
        return;
    } else if line == b"install" || line == b"setup" {
        installer::install();
        return;
    } else if let Some(_argument) = line.strip_prefix(b"install ") {
        installer::install();
        return;
    } else if let Some(_argument) = line.strip_prefix(b"setup ") {
        installer::install();
        return;
    } else if let Some(argument) = line.strip_prefix(b"elev ") {
        run_command(argument, memory_base, memory_size);
        return;
    } else if let Some(argument) = line.strip_prefix(b"mkfs.ext4 ") {
        shell_mkfs(argument);
        return;
    } else if line == b"mkfs.ext4" {
        shell_mkfs(b"");
        return;
    } else if let Some(name) = line.strip_prefix(b"tedit ") {
        match tedit::run(name) {
            Ok(outcome) => {
                if outcome.saved {
                    uart_write(b"tedit: saved\n");
                } else {
                    uart_write(b"tedit: closed\n");
                }
            }
            Err(error) => {
                uart_write(b"tedit: ");
                uart_write(error.message());
                uart_write(b"\n");
            }
        }
        return;
    } else if line == b"pfpak" || line.starts_with(b"pfpak ") {
        let argument = line.strip_prefix(b"pfpak ").unwrap_or(b"");
        let row = vga::height().saturating_sub(2);
        let _ = pfpak::run(argument, row);
        uart_write(b"\n");
        return;
    } else if line == b"usb" {
        uart_write(b"USB: controller not found\n");
        return;
    } else if line == b"mtrr" {
        uart_write(b"MTRR: not applicable on aarch64 (normal memory)\n");
        return;
    } else if line == b"sound" || line.starts_with(b"sound ") {
        uart_write(b"sound: audio not available on aarch64\n");
        return;
    } else if line == b"speaker" || line.starts_with(b"speaker ") {
        uart_write(b"speaker: no PC speaker on aarch64\n");
        return;
    } else if line == b"divzero" {
        shell_divzero();
        return;
    } else if line == b"pagefault" {
        shell_pagefault();
        return;
    } else if let Some(argument) = line.strip_prefix(b"perfbrowse ") {
        let _ = browser::browse(argument, 1);
        uart_write(b"\n");
        return;
    } else if line == b"perfbrowse" {
        uart_write(b"perfbrowse: usage: perfbrowse <url>\n");
        return;
    }

    // Дополнительные команды порта aarch64.
    if line == b"uptime" {
        uart_write(b"uptime: ");
        print_u64(unsafe { TICKS } / 100);
        uart_write(b" s\n");
    } else if line == b"mem" {
        uart_write(b"memory: base=");
        uart_number(memory_base as usize);
        uart_write(b" size=");
        print_u64(memory_size / (1024 * 1024));
        uart_write(b" MiB\n");

        unsafe {
            uart_write(b"heap:   ");
            uart_number(HEAP_NEXT as usize);
            uart_write(b" .. ");
            uart_number(HEAP_END as usize);
            uart_write(b"\n");
        }
    } else if let Some(argument) = line.strip_prefix(b"alloc ") {
        match parse_decimal(argument) {
            Some(size) => match allocate(size, 8) {
                Some(address) => {
                    uart_write(b"allocated ");
                    uart_number(address as usize);
                    uart_write(b"\n");
                }
                None => uart_write(b"out of memory\n"),
            },
            None => uart_write(b"usage: alloc <bytes>\n"),
        }
    } else if line == b"virtio" {
        virtio_scan();
    } else if line == b"fw" {
        uart_write(b"fw id swap=");
        uart_number(ramfb::raw_read(1) as usize);
        uart_write(b" le=");
        uart_number(ramfb::raw_read_le(1) as usize);
        uart_write(b" dir_swap=");
        uart_number(ramfb::raw_read(0x19) as usize);
        uart_write(b" dir_le=");
        uart_number(ramfb::raw_read_le(0x19) as usize);
        uart_write(b"\n");
    } else if line == b"fbdump" {
        dump_framebuffer();
    } else if line == b"fbcheck" {
        uart_write(b"fb: ");
        print_u64(ramfb::pixel(0, 0) as u64);
        uart_put(b' ');
        print_u64(ramfb::pixel(500, 400) as u64);
        uart_put(b' ');
        print_u64(ramfb::pixel(200, 10) as u64);
        uart_write(b"\n");
    } else if line == b"pdesk" {
        if pdesk_platform::run() {
            uart_write(b"pdesk: exited\n");
        } else {
            uart_write(b"pdesk: framebuffer unavailable\n");
        }
    } else if line == b"wndemo" {
        window_demo();
    } else if line == b"input" {
        input::demo(5);
    } else if line == b"gui" {
        gui_demo();
    } else if line == b"ramfb" {
        ramfb_test();
    } else if line == b"pci" {
        pci_scan();
    } else if line == b"install" {
        installer::install();
    } else if let Some(path) = line.strip_prefix(b"rm ") {
        let mut resolved = [0u8; 256];
        let length = resolve_path(path, &mut resolved);
        shell_remove(&resolved[..length]);
    } else if let Some(rest) = line.strip_prefix(b"cp ") {
        match split_two_arguments(rest) {
            Some((source, destination)) => {
                let mut source_path = [0u8; 256];
                let mut destination_path = [0u8; 256];
                let source_length = resolve_path(source, &mut source_path);
                let destination_length = resolve_path(destination, &mut destination_path);
                shell_copy(
                    &source_path[..source_length],
                    &destination_path[..destination_length],
                    false,
                );
            }
            None => uart_write(b"usage: cp <src> <dst>\n"),
        }
    } else if let Some(rest) = line.strip_prefix(b"mv ") {
        match split_two_arguments(rest) {
            Some((source, destination)) => {
                let mut source_path = [0u8; 256];
                let mut destination_path = [0u8; 256];
                let source_length = resolve_path(source, &mut source_path);
                let destination_length = resolve_path(destination, &mut destination_path);
                shell_copy(
                    &source_path[..source_length],
                    &destination_path[..destination_length],
                    true,
                );
            }
            None => uart_write(b"usage: mv <src> <dst>\n"),
        }
    } else if line == b"df" {
        match filesystem() {
            Some(filesystem) => {
                let blocks = filesystem.blocks_count();
                let size = filesystem.block_size() as u64;
                uart_write(b"df: ");
                print_u64(blocks);
                uart_write(b" blocks x ");
                print_u64(size);
                uart_write(b" = ");
                print_u64(blocks * size / 1024);
                uart_write(b" KiB\n");
            }
            None => uart_write(b"df: no filesystem\n"),
        }
    } else if line == b"free" {
        let used = unsafe { HEAP_NEXT } - KERNEL_BASE as u64;
        let total = unsafe { HEAP_END } - KERNEL_BASE as u64;
        uart_write(b"free: heap ");
        print_u64(total / 1024);
        uart_write(b" KiB, used ");
        print_u64(used / 1024);
        uart_write(b" KiB\n");
    } else if line == b"date" {
        match rtc_seconds() {
            Some(seconds) => {
                uart_write(b"date: ");
                print_datetime(seconds, true);
                uart_write(b" UTC\n");
            }
            None => uart_write(b"date: RTC not available\n"),
        }
    } else if line == b"shutdown" {
        uart_write(b"shutdown: power off\n");
        psci_system_off();
    } else if line == b"reboot" {
        uart_write(b"reboot: restart\n");
        psci_system_reset();
    } else if let Some(url) = line.strip_prefix(b"http ") {
        net_http(url);
    } else if let Some(name) = line.strip_prefix(b"dns ") {
        net_dns(name);
    } else if line == b"ping" {
        net_ping(GATEWAY_IP);
    } else if line == b"netdiag" {
        net_diag();
    } else if line == b"pnet" {
        if virtio_pci_net_init() {
            uart_write(b"virtio-pci-net: mac ");
            let mac = unsafe { core::ptr::read(core::ptr::addr_of!(PNET_MAC)) };
            for byte in mac {
                uart_number(byte as usize);
                uart_put(b' ');
            }
            uart_write(b"\n");
        } else {
            uart_write(b"virtio-pci-net: not found\n");
        }
    } else if line == b"parp" {
        if virtio_pci_net_init() {
            pnet_arp();
            let start: u64;
            unsafe {
                core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
            }

            loop {
                if pnet_poll() {
                    break;
                }

                let now: u64;
                unsafe {
                    core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
                }

                if now.wrapping_sub(start) > 2_000_000_000 {
                    uart_write(b"parp: no reply\n");
                    break;
                }
            }
        }
    } else if line == b"net" {
        if virtio_net_init() {
            uart_write(b"virtio-net: base=");
            uart_number(unsafe { NET_BASE } as usize);
            uart_write(b" version=");
            print_u64(mmio_read(unsafe { NET_BASE } + 0x004) as u64);
            uart_write(b" mac ");
            let mac = unsafe { core::ptr::read(core::ptr::addr_of!(NET_MAC)) };
            for byte in mac {
                uart_number(byte as usize);
                uart_put(b' ');
            }
            uart_write(b"\n");
        } else {
            uart_write(b"virtio-net: not found\n");
        }
    } else if line == b"arp" {
        if virtio_net_init() {
            net_send_arp();
            let start: u64;
            unsafe {
                core::arch::asm!("mrs {}, cntpct_el0", out(reg) start);
            }

            loop {
                if net_poll() {
                    break;
                }

                let now: u64;
                unsafe {
                    core::arch::asm!("mrs {}, cntpct_el0", out(reg) now);
                }

                if now.wrapping_sub(start) > 2_000_000_000 {
                    uart_write(b"arp: no reply\n");
                    break;
                }
            }
        }
    } else if line == b"mount" {
        if mount_filesystem() {
            if let Some(filesystem) = filesystem() {
                uart_write(b"Volume ext4: block size=");
                print_u64(filesystem.block_size() as u64);
                uart_write(b", blocks=");
                print_u64(filesystem.blocks_count());
                uart_write(b", inodes=");
                print_u64(filesystem.inodes_count() as u64);
                uart_write(b"\n");
            }
        }
    } else if line == b"ls" {
        ext4_list();
    } else if let Some(name) = line.strip_prefix(b"cat ") {
        let mut path = [0u8; 256];
        let length = resolve_path(name, &mut path);
        ext4_cat(&path[..length]);
    } else if let Some(path) = line.strip_prefix(b"exec ") {
        exec_elf(path);
    } else if let Some(argument) = line.strip_prefix(b"writefile ") {
        ext4_write_file(argument);
    } else if let Some(name) = line.strip_prefix(b"mkdir ") {
        let mut path = [0u8; 256];
        let length = resolve_path(name, &mut path);
        ext4_mkdir(&path[..length]);
    } else if line == b"blkstat" {
        if virtio_blk_init() {
            let base = unsafe { BLK_BASE };
            uart_write(b"blk status8=");
            print_u64(unsafe { core::ptr::read_volatile((base + 0x070) as *const u8) } as u64);
            uart_write(b" u32=");
            print_u64(mmio_read(base + 0x070) as u64);
            uart_write(b" base=");
            uart_number(base);
            uart_write(b"\n");
        } else {
            uart_write(b"blk: not found\n");
        }
    } else if line == b"blkinfo" {
        if virtio_blk_init() {
            let sectors = virtio_blk_capacity();
            uart_write(b"virtio-blk: sectors=");
            print_u64(sectors);
            uart_write(b" (");
            print_u64(sectors / 2048);
            uart_write(b" MiB)\n");
        } else {
            uart_write(b"virtio-blk: not found\n");
        }
    } else if let Some(argument) = line.strip_prefix(b"readsec ") {
        match parse_decimal(argument) {
            Some(lba) => {
                let mut sector = [0u8; 512];

                if virtio_blk_read(lba, &mut sector) {
                    uart_write(b"sector ");
                    print_u64(lba);
                    uart_write(b": ");

                    for &byte in &sector[..32] {
                        uart_number(byte as usize);
                        uart_put(b' ');
                    }

                    uart_write(b"\n");
                } else {
                    uart_write(b"read failed\n");
                }
            }
            None => uart_write(b"usage: readsec <lba>\n"),
        }
    } else if let Some(text) = line.strip_prefix(b"echo ") {
        uart_write(text);
        uart_write(b"\n");
    } else {
        uart_write(b"unknown command: ");
        uart_write(line);
        uart_write(b"\n");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn kmain(dtb: usize) -> ! {
    uart_write(b"\nPerfix 0.4.2 (aarch64, 64-bit)\n");
    uart_write(b"boot: QEMU virt, PL011 UART ready\n");

    let dtb = if dtb != 0 { Some(dtb) } else { find_fdt() };

    match dtb {
        Some(address) => {
            uart_write(b"dtb: found at ");
            uart_number(address);
            uart_write(b"\n");
        }
        None => uart_write(b"dtb: not found\n"),
    }

    install_exceptions();
    uart_write(b"exceptions: vectors installed\n");

    let current_el: u64;
    unsafe {
        core::arch::asm!("mrs {}, currentel", out(reg) current_el);
    }
    uart_write(b"cpu: CurrentEL=");
    uart_number((current_el >> 2) as usize);
    uart_write(b"\n");

    let counter_frequency: u64;
    let counter: u64;

    unsafe {
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) counter_frequency);
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) counter);
    }

    uart_write(b"timer: CNTFRQ=");
    print_u64(counter_frequency);
    uart_write(b" Hz, CNTPCT=");
    print_u64(counter);

    if counter_frequency > 0 {
        uart_write(b" (");
        print_u64(counter / counter_frequency);
        uart_write(b".");

        let fraction = (counter % counter_frequency) * 1000 / counter_frequency;
        if fraction < 100 {
            uart_put(b'0');
        }
        if fraction < 10 {
            uart_put(b'0');
        }
        print_u64(fraction);
        uart_write(b" s)");
    }

    uart_write(b"\n");

    let mut memory_base = 0u64;
    let mut memory_size = 0u64;


    if let Some(address) = dtb {
        let image = unsafe {
            core::slice::from_raw_parts(address as *const u8, 1024 * 1024)
        };

        if let Some(model) = fdt::model(image) {
            uart_write(b"dtb: model = ");
            uart_write(model);
            uart_write(b"\n");
        }

        match fdt::memory(image) {
            Some((base, size)) => {
                memory_base = base;
                memory_size = size;
                uart_write(b"dtb: memory ");
                uart_number(base as usize);
                uart_write(b" + ");
                print_u64(size / (1024 * 1024));
                uart_write(b" MiB\n");
            }
            None => uart_write(b"dtb: memory node not found\n"),
        }
    }

    let (heap_start, heap_end) = init_heap(memory_base, memory_size, dtb);

    unsafe {
        MEMORY_BASE_GLOBAL = memory_base;
        MEMORY_SIZE_GLOBAL = memory_size;
        HEAP_START_GLOBAL = heap_start;
    }
    uart_write(b"heap: ");
    uart_number(heap_start as usize);
    uart_write(b" .. ");
    uart_number(heap_end as usize);
    uart_write(b"\n");

    init_gic();
    init_timer();
    uart_write(b"gic: GICv3 ready, timer IRQ ");
    print_u64(TIMER_IRQ as u64);
    uart_write(b" every 10 ms\n");

    unsafe {
        core::arch::asm!("msr daifclr, #2");
    }

    let mut input = [0u8; 128];
    let mut length = 0usize;
    let mut printed = 0u64;

    net_selftest();

    // Учётные записи читаются до GUI: если есть /etc/users, pdesk
    // покажет экран входа, как на i386/amd64.
    auth::init();

    // Как в i386: если есть графика, pdesk запускается автоматически.
    // При выходе (Ctrl+Q) остаётся текстовая консоль.
    let _ = pdesk_platform::run();

    print_prompt();

    let _ = printed;

    loop {
        while mmio_read(UART_BASE + 0x18) & (1 << 4) == 0 {
            let byte = unsafe {
                core::ptr::read_volatile(UART_BASE as *const u8)
            };

            match byte {
                b'\r' | b'\n' => {
                    uart_write(b"\r\n");
                    run_command(&input[..length], memory_base, memory_size);
                    length = 0;
                    print_prompt();
                }
                0x7f | 0x08 => {
                    if length > 0 {
                        length -= 1;
                        uart_write(b"\x08 \x08");
                    }
                }
                0x20..=0x7e => {
                    if length < input.len() {
                        input[length] = byte;
                        length += 1;
                        uart_write(&[byte]);
                    }
                }
                _ => {}
            }
        }

        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack));
        }
    }

    uart_write(b"halt: timer not calibrated\n");
    halt()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    uart_write(b"PANIC: ");

    if let Some(location) = info.location() {
        uart_write(location.file().as_bytes());
        uart_put(b':');
        print_u64(location.line() as u64);
    }

    uart_write(b"\n");
    halt()
}
