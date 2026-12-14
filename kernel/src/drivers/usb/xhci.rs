// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Драйвер контроллера xHCI (USB 3.x).
//!
//! xHCI — единый контроллер для устройств всех скоростей. В отличие от
//! UHCI/OHCI/EHCI, здесь нет списков кадров и qTD: обмен идёт через
//! кольца TRB (Transfer Request Block), командное кольцо и кольцо событий.
//! Драйвер опросный: прерывания не включаются, завершённые события
//! забираются из event ring в `poll`, как и в остальных USB-драйверах
//! Perfix.
//!
//! Поддерживаются USB-клавиатуры и мыши в HID boot protocol, а также
//! перечисление устройств до состояния Configured. Это закрывает
//! машины и QEMU, где USB-клавиатура и мышь подключены к xHCI, а не
//! к companion-контроллеру USB 2.0.
//!
//! Все структуры DMA лежат в `.bss`. Страницы ядра отображены
//! тождественно, поэтому адрес статической структуры совпадает с
//! физическим адресом, который читает контроллер.

use core::sync::atomic::{fence, Ordering};

use crate::{paging, pci, timer};

use super::device::{self, Identity, Kind};
use super::hid;

const XHCI_CLASS: u8 = 0x0c;
const XHCI_SUBCLASS: u8 = 0x03;
const XHCI_PROG_IF: u8 = 0x30;

// Capability registers.
const CAPLENGTH: u32 = 0x00;
const HCSPARAMS1: u32 = 0x04;
const HCSPARAMS2: u32 = 0x08;
const HCCPARAMS1: u32 = 0x10;
const DBOFF: u32 = 0x14;
const RTSOFF: u32 = 0x18;

// Operational registers.
const USBCMD: u32 = 0x00;
const USBSTS: u32 = 0x04;
const CRCR: u32 = 0x18;
const DCBAAP: u32 = 0x30;
const CONFIG: u32 = 0x38;
const PORT_BASE: u32 = 0x400;
const PORT_STRIDE: u32 = 0x10;

const USBCMD_RUN: u32 = 1 << 0;
const USBCMD_RESET: u32 = 1 << 1;

const USBSTS_HALT: u32 = 1 << 0;
const USBSTS_CNR: u32 = 1 << 11;

// Interrupter 0 registers (начинаются с RTSOFF + 0x20).
const IR_BASE: u32 = 0x20;
const IR_IMAN: u32 = 0x00;
const IR_ERSTSZ: u32 = 0x08;
const IR_ERSTBA: u32 = 0x10;
const IR_ERDP: u32 = 0x18;

// PORTSC.
const PORT_CCS: u32 = 1 << 0;
const PORT_PED: u32 = 1 << 1;
const PORT_PR: u32 = 1 << 4;
const PORT_PLS_MASK: u32 = 0xf << 5;
const PORT_PLS_U0: u32 = 0;
const PORT_PP: u32 = 1 << 9;
const PORT_SPEED_MASK: u32 = 0xf << 10;
const PORT_CSC: u32 = 1 << 17;
const PORT_PEC: u32 = 1 << 18;
const PORT_WRC: u32 = 1 << 19;
const PORT_OCC: u32 = 1 << 20;
const PORT_PRC: u32 = 1 << 21;
const PORT_PLC: u32 = 1 << 22;
const PORT_CEC: u32 = 1 << 23;
const PORT_CAS: u32 = 1 << 24;
const PORT_WR: u32 = 1 << 31;
const PORT_CHANGE: u32 =
    PORT_CSC | PORT_PEC | PORT_WRC | PORT_OCC | PORT_PRC | PORT_PLC | PORT_CEC;

const SPEED_LOW: u8 = 2;
const SPEED_SUPER: u8 = 4;

// TRB types.
const TRB_NORMAL: u32 = 1;
const TRB_SETUP: u32 = 2;
const TRB_DATA: u32 = 3;
const TRB_STATUS: u32 = 4;
const TRB_LINK: u32 = 6;
const TRB_ENABLE_SLOT: u32 = 9;
const TRB_DISABLE_SLOT: u32 = 10;
const TRB_ADDR_DEV: u32 = 11;
const TRB_CONFIG_EP: u32 = 12;
const TRB_TRANSFER_EVENT: u32 = 32;
const TRB_COMMAND_COMPLETION: u32 = 33;
const TRB_PORT_STATUS: u32 = 34;

// TRB control bits.
const TRB_CYCLE: u32 = 1 << 0;
const TRB_TC: u32 = 1 << 1;
const TRB_ISP: u32 = 1 << 2;
const TRB_CHAIN: u32 = 1 << 4;
const TRB_IOC: u32 = 1 << 5;
const TRB_IDT: u32 = 1 << 6;
const TRB_DIR_IN: u32 = 1 << 16;
const TRB_TX_TYPE_SHIFT: u32 = 16;
const TRB_TYPE_SHIFT: u32 = 10;
const TRB_TYPE_MASK: u32 = 0x3f << TRB_TYPE_SHIFT;

// Completion codes.
const COMP_SUCCESS: u8 = 1;
const COMP_SHORT_PACKET: u8 = 13;

// Endpoint context types.
const EP_TYPE_CTRL: u32 = 4;
const EP_TYPE_BULK_OUT: u32 = 2;
const EP_TYPE_BULK_IN: u32 = 6;
const EP_TYPE_INT_IN: u32 = 7;

const MAX_SLOTS: usize = 32;
const MAX_PORTS: usize = 32;
const RING_TRBS: usize = 64;
const CONTEXT_WORDS: usize = 264;
const MAX_SCRATCHPAD: usize = 16;

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Trb {
    d0: u32,
    d1: u32,
    d2: u32,
    d3: u32,
}

impl Trb {
    const EMPTY: Self = Self {
        d0: 0,
        d1: 0,
        d2: 0,
        d3: 0,
    };
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct TrbArray {
    trbs: [Trb; RING_TRBS],
}

impl TrbArray {
    const EMPTY: Self = Self {
        trbs: [Trb::EMPTY; RING_TRBS],
    };
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct ContextMemory {
    words: [u32; CONTEXT_WORDS],
}

impl ContextMemory {
    const EMPTY: Self = Self {
        words: [0; CONTEXT_WORDS],
    };
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct ErstEntry {
    address: u64,
    size: u32,
    reserved: u32,
}

impl ErstEntry {
    const EMPTY: Self = Self {
        address: 0,
        size: 0,
        reserved: 0,
    };
}

#[repr(C, align(64))]
struct AlignedBuffer {
    bytes: [u8; 512],
}

static mut CONTROL_BUFFER: AlignedBuffer = AlignedBuffer { bytes: [0; 512] };

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct ReportBuffer {
    bytes: [u8; hid::MAX_REPORT],
}

impl ReportBuffer {
    const EMPTY: Self = Self {
        bytes: [0; hid::MAX_REPORT],
    };
}

#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct ScratchpadPage {
    bytes: [u8; 4096],
}

impl ScratchpadPage {
    const EMPTY: Self = Self { bytes: [0; 4096] };
}

#[derive(Clone, Copy)]
struct RingState {
    index: usize,
    cycle: u32,
}

const RING_STATE_EMPTY: RingState = RingState { index: 0, cycle: 1 };

#[derive(Clone, Copy)]
struct Device {
    present: bool,
    kind: Kind,
    slot: u8,
    port: u8,
    speed: u8,
    ep_id: u8,
    /// Bulk-эндпоинты mass-storage: номера DCI и максимальные пакеты.
    bulk_in_id: u8,
    bulk_out_id: u8,
    bulk_in_max: u16,
    bulk_out_max: u16,
    identity: Identity,
    previous_modifiers: u8,
    previous_keys: [u8; 6],
    retry_at: u64,
}

impl Device {
    const EMPTY: Self = Self {
        present: false,
        kind: Kind::None,
        slot: 0,
        port: 0,
        speed: 0,
        ep_id: 0,
        bulk_in_id: 0,
        bulk_out_id: 0,
        bulk_in_max: 0,
        bulk_out_max: 0,
        identity: Identity::EMPTY,
        previous_modifiers: 0,
        previous_keys: [0; 6],
        retry_at: 0,
    };
}

static mut DCBAA: [u64; MAX_SLOTS + 1] = [0; MAX_SLOTS + 1];
static mut CMD_RING: TrbArray = TrbArray::EMPTY;
static mut EVENT_RING: TrbArray = TrbArray::EMPTY;
static mut ERST: [ErstEntry; 1] = [ErstEntry::EMPTY; 1];
static mut INPUT_CONTEXT: [ContextMemory; MAX_SLOTS + 1] =
    [ContextMemory::EMPTY; MAX_SLOTS + 1];
static mut OUTPUT_CONTEXT: [ContextMemory; MAX_SLOTS + 1] =
    [ContextMemory::EMPTY; MAX_SLOTS + 1];
static mut EP0_RINGS: [TrbArray; MAX_SLOTS + 1] =
    [TrbArray::EMPTY; MAX_SLOTS + 1];
static mut INTR_RINGS: [TrbArray; MAX_SLOTS + 1] =
    [TrbArray::EMPTY; MAX_SLOTS + 1];
static mut BULK_IN_RINGS: [TrbArray; MAX_SLOTS + 1] =
    [TrbArray::EMPTY; MAX_SLOTS + 1];
static mut BULK_OUT_RINGS: [TrbArray; MAX_SLOTS + 1] =
    [TrbArray::EMPTY; MAX_SLOTS + 1];
static mut REPORT_BUFFERS: [ReportBuffer; MAX_SLOTS + 1] =
    [ReportBuffer::EMPTY; MAX_SLOTS + 1];
static mut SCRATCHPAD_ARRAY: [u64; MAX_SCRATCHPAD] = [0; MAX_SCRATCHPAD];
static mut SCRATCHPAD_PAGES: [ScratchpadPage; MAX_SCRATCHPAD] =
    [ScratchpadPage::EMPTY; MAX_SCRATCHPAD];

static mut CMD_STATE: RingState = RING_STATE_EMPTY;
static mut EVENT_INDEX: usize = 0;
static mut EVENT_CYCLE: u32 = 1;
static mut EP0_STATES: [RingState; MAX_SLOTS + 1] =
    [RING_STATE_EMPTY; MAX_SLOTS + 1];
static mut INTR_STATES: [RingState; MAX_SLOTS + 1] =
    [RING_STATE_EMPTY; MAX_SLOTS + 1];
static mut BULK_IN_STATES: [RingState; MAX_SLOTS + 1] =
    [RING_STATE_EMPTY; MAX_SLOTS + 1];
static mut BULK_OUT_STATES: [RingState; MAX_SLOTS + 1] =
    [RING_STATE_EMPTY; MAX_SLOTS + 1];

#[derive(Clone, Copy)]
struct Completion {
    valid: bool,
    slot: u8,
    endpoint: u8,
    code: u8,
    length: usize,
}

const COMPLETION_EMPTY: Completion = Completion {
    valid: false,
    slot: 0,
    endpoint: 0,
    code: 0,
    length: 0,
};

static mut LAST_COMPLETION: Completion = COMPLETION_EMPTY;
static mut DEVICES: [Device; MAX_SLOTS + 1] =
    [Device::EMPTY; MAX_SLOTS + 1];

static mut MMIO_BASE: usize = 0;
static mut OP_BASE: usize = 0;
static mut DB_BASE: usize = 0;
static mut RT_BASE: usize = 0;
static mut PORTS: usize = 0;
static mut SLOTS: usize = 0;
static mut READY: bool = false;
static mut FOUND: bool = false;
static mut NEXT_SCAN: u64 = 0;
static mut SCAN_PENDING: bool = false;

unsafe fn read32(address: usize) -> u32 {
    unsafe { core::ptr::read_volatile(address as *const u32) }
}

unsafe fn write32(address: usize, value: u32) {
    unsafe { core::ptr::write_volatile(address as *mut u32, value) };
}

unsafe fn write64(address: usize, value: u64) {
    unsafe {
        core::ptr::write_volatile(address as *mut u32, value as u32);
        core::ptr::write_volatile((address + 4) as *mut u32, (value >> 32) as u32);
    }
}

fn op(offset: u32) -> usize {
    unsafe { OP_BASE + offset as usize }
}

unsafe fn read_op(offset: u32) -> u32 {
    unsafe { read32(op(offset)) }
}

unsafe fn write_op(offset: u32, value: u32) {
    unsafe { write32(op(offset), value) };
}

fn port_register(port: usize) -> usize {
    op(PORT_BASE + (port as u32 - 1) * PORT_STRIDE)
}

fn ready() -> bool {
    unsafe { READY }
}

/// Был ли найден контроллер xHCI (даже если сейчас не готов).
pub fn found() -> bool {
    unsafe { FOUND }
}

fn delay_millis(millis: u32) {
    let deadline = timer::deadline_millis(millis);

    while !timer::expired(deadline) {
        core::hint::spin_loop();
    }
}

unsafe fn read_trb(pointer: *const Trb) -> Trb {
    unsafe {
        let base = pointer as *const u32;

        Trb {
            d0: core::ptr::read_volatile(base),
            d1: core::ptr::read_volatile(base.add(1)),
            d2: core::ptr::read_volatile(base.add(2)),
            d3: core::ptr::read_volatile(base.add(3)),
        }
    }
}

unsafe fn write_trb(pointer: *mut Trb, trb: Trb) {
    unsafe {
        let base = pointer as *mut u32;

        core::ptr::write_volatile(base, trb.d0);
        core::ptr::write_volatile(base.add(1), trb.d1);
        core::ptr::write_volatile(base.add(2), trb.d2);
        fence(Ordering::SeqCst);
        core::ptr::write_volatile(base.add(3), trb.d3);
    }
}

fn trb_type(kind: u32) -> u32 {
    (kind << TRB_TYPE_SHIFT) & TRB_TYPE_MASK
}

fn trb_type_of(trb: &Trb) -> u32 {
    (trb.d3 & TRB_TYPE_MASK) >> TRB_TYPE_SHIFT
}

fn command_completion_code(trb: &Trb) -> u8 {
    (trb.d2 >> 24) as u8
}

fn event_slot(trb: &Trb) -> usize {
    ((trb.d3 >> 24) & 0xff) as usize
}

fn event_endpoint(trb: &Trb) -> u8 {
    ((trb.d3 >> 16) & 0x1f) as u8
}

fn completion_code(trb: &Trb) -> u8 {
    (trb.d2 >> 24) as u8
}

fn transfer_length(trb: &Trb) -> usize {
    (trb.d2 & 0x00ff_ffff) as usize
}

fn ring_state(pointer: *mut RingState) -> RingState {
    unsafe { core::ptr::read_volatile(pointer) }
}

fn set_ring_state(pointer: *mut RingState, state: RingState) {
    unsafe { core::ptr::write_volatile(pointer, state) };
}

/// Записывает Link TRB в последний слот кольца.
unsafe fn write_link(ring: *mut Trb, cycle: u32) {
    unsafe {
        let base = ring as u32;
        let link = Trb {
            d0: base,
            d1: 0,
            d2: 0,
            d3: trb_type(TRB_LINK) | TRB_TC | cycle,
        };

        write_trb(ring.add(RING_TRBS - 1), link);
    }
}

/// Освобождает место под `count` TRB, при необходимости переходя по Link.
unsafe fn reserve(ring: *mut Trb, state_pointer: *mut RingState, count: usize) {
    unsafe {
        let mut state = ring_state(state_pointer);

        if state.index + count > RING_TRBS - 1 {
            // Link TRB должен нести цикл завершающегося прохода, иначе
            // контроллер не увидит его и кольцо встанет на границе.
            write_link(ring, state.cycle);
            state.index = 0;
            state.cycle ^= 1;
        }

        set_ring_state(state_pointer, state);
    }
}

/// Кладёт TRB в кольцо и возвращает его физический адрес.
unsafe fn push_trb(
    ring: *mut Trb,
    state_pointer: *mut RingState,
    mut trb: Trb,
) -> u32 {
    unsafe {
        let mut state = ring_state(state_pointer);
        trb.d3 = (trb.d3 & !TRB_CYCLE) | state.cycle;
        let pointer = ring.add(state.index);

        write_trb(pointer, trb);
        state.index += 1;
        set_ring_state(state_pointer, state);

        pointer as u32
    }
}

fn ring_doorbell(slot: usize, target: u8) {
    unsafe {
        write32(DB_BASE + slot as usize * 4, target as u32);
    }
}

unsafe fn command_ring_pointer() -> *mut Trb {
    unsafe { core::ptr::addr_of_mut!(CMD_RING.trbs) as *mut Trb }
}

unsafe fn event_ring_pointer() -> *mut Trb {
    unsafe { core::ptr::addr_of_mut!(EVENT_RING.trbs) as *mut Trb }
}

unsafe fn event_ring_address() -> u32 {
    unsafe { core::ptr::addr_of_mut!(EVENT_RING.trbs) as u32 }
}

unsafe fn ep0_ring_pointer(slot: usize) -> *mut Trb {
    unsafe { core::ptr::addr_of_mut!(EP0_RINGS[slot].trbs) as *mut Trb }
}

unsafe fn intr_ring_pointer(slot: usize) -> *mut Trb {
    unsafe { core::ptr::addr_of_mut!(INTR_RINGS[slot].trbs) as *mut Trb }
}

unsafe fn bulk_in_ring_pointer(slot: usize) -> *mut Trb {
    unsafe { core::ptr::addr_of_mut!(BULK_IN_RINGS[slot].trbs) as *mut Trb }
}

unsafe fn bulk_out_ring_pointer(slot: usize) -> *mut Trb {
    unsafe { core::ptr::addr_of_mut!(BULK_OUT_RINGS[slot].trbs) as *mut Trb }
}

unsafe fn ep0_state_pointer(slot: usize) -> *mut RingState {
    unsafe { core::ptr::addr_of_mut!(EP0_STATES[slot]) }
}

unsafe fn intr_state_pointer(slot: usize) -> *mut RingState {
    unsafe { core::ptr::addr_of_mut!(INTR_STATES[slot]) }
}

unsafe fn bulk_in_state_pointer(slot: usize) -> *mut RingState {
    unsafe { core::ptr::addr_of_mut!(BULK_IN_STATES[slot]) }
}

unsafe fn bulk_out_state_pointer(slot: usize) -> *mut RingState {
    unsafe { core::ptr::addr_of_mut!(BULK_OUT_STATES[slot]) }
}

unsafe fn input_context_pointer(slot: usize) -> *mut u32 {
    unsafe {
        core::ptr::addr_of_mut!(INPUT_CONTEXT[slot].words) as *mut u32
    }
}

unsafe fn output_context_pointer(slot: usize) -> *mut u32 {
    unsafe {
        core::ptr::addr_of_mut!(OUTPUT_CONTEXT[slot].words) as *mut u32
    }
}

unsafe fn report_buffer_pointer(slot: usize) -> *mut u8 {
    unsafe {
        core::ptr::addr_of_mut!(REPORT_BUFFERS[slot].bytes) as *mut u8
    }
}

unsafe fn control_buffer_pointer() -> *mut u8 {
    unsafe { core::ptr::addr_of_mut!(CONTROL_BUFFER.bytes) as *mut u8 }
}

/// Возвращает следующий завершённый TRB из event ring.
unsafe fn next_event() -> Option<Trb> {
    unsafe {
        let ring = event_ring_pointer();
        let trb = read_trb(ring.add(EVENT_INDEX));

        if trb.d3 & TRB_CYCLE != EVENT_CYCLE {
            return None;
        }

        EVENT_INDEX += 1;

        if EVENT_INDEX >= RING_TRBS {
            EVENT_INDEX = 0;
            EVENT_CYCLE ^= 1;
        }

        // Сообщаем контроллеру, что событие обработано.
        let address = event_ring_address() + EVENT_INDEX as u32 * 16;
        write64(RT_BASE + IR_BASE as usize + IR_ERDP as usize, (address | 8) as u64);

        Some(trb)
    }
}

struct CommandResult {
    code: u8,
    slot: usize,
}

/// Выполняет одну команду через командное кольцо.
unsafe fn command(trb: Trb) -> Option<CommandResult> {
    unsafe {
        let ring = command_ring_pointer();
        let state_pointer = core::ptr::addr_of_mut!(CMD_STATE);

        reserve(ring, state_pointer, 1);
        push_trb(ring, state_pointer, trb);
        fence(Ordering::SeqCst);
        ring_doorbell(0, 0);

        let deadline = timer::deadline_millis(1000);

        loop {
            while let Some(event) = next_event() {
                match trb_type_of(&event) {
                    TRB_COMMAND_COMPLETION => {
                        return Some(CommandResult {
                            code: command_completion_code(&event),
                            slot: event_slot(&event),
                        });
                    }
                    TRB_TRANSFER_EVENT => handle_transfer(&event),
                    TRB_PORT_STATUS => SCAN_PENDING = true,
                    _ => {}
                }
            }

            if timer::expired(deadline) {
                return None;
            }

            core::hint::spin_loop();
        }
    }
}

fn clear_context(slot: usize) {
    unsafe {
        let words = input_context_pointer(slot);

        for index in 0..CONTEXT_WORDS {
            core::ptr::write_volatile(words.add(index), 0);
        }
    }
}

fn write_context_word(slot: usize, index: usize, value: u32) {
    unsafe {
        core::ptr::write_volatile(input_context_pointer(slot).add(index), value);
    }
}

/// Заполняет slot context во входном контексте.
fn fill_slot_context(slot: usize, port: u8, speed: u8, entries: u32) {
    let info = ((speed as u32) & 0xf) << 20 | (entries << 27);
    let info2 = (port as u32) << 16;

    write_context_word(slot, 8, info);
    write_context_word(slot, 9, info2);
    write_context_word(slot, 10, 0);
    write_context_word(slot, 11, 0);
}

fn ep_context_word(_slot: usize, endpoint_id: u32) -> usize {
    8 * (endpoint_id as usize + 1)
}

fn set_add_flags(slot: usize, flags: u32) {
    write_context_word(slot, 1, flags);
}

/// EP0: control endpoint, max packet 8 для low speed и 64 для остальных.
fn fill_ep0_context(slot: usize, max_packet: u16) {
    let ep = ep_context_word(slot, 1);
    let ring = unsafe { ep0_ring_pointer(slot) } as u32;

    // ep_info: interval = 0.
    write_context_word(slot, ep, 0);
    // ep_info2: тип control, CErr = 3, максимальный пакет.
    write_context_word(
        slot,
        ep + 1,
        (EP_TYPE_CTRL << 3) | (3 << 1) | ((max_packet as u32) << 16),
    );
    // dequeue pointer + DCS.
    write_context_word(slot, ep + 2, ring | 1);
    write_context_word(slot, ep + 3, 0);
    // tx_info: средняя длина TRB.
    write_context_word(slot, ep + 4, 8);
}

fn speed_max_packet(speed: u8) -> u16 {
    match speed {
        SPEED_LOW => 8,
        _ => 64,
    }
}

fn address_device(slot: usize, port: u8, speed: u8) -> bool {
    clear_context(slot);
    set_add_flags(slot, 0x3);

    fill_slot_context(slot, port, speed, 1);
    fill_ep0_context(slot, speed_max_packet(speed));

    fence(Ordering::SeqCst);

    let input = unsafe { input_context_pointer(slot) } as u32;
    let trb = Trb {
        d0: input,
        d1: 0,
        d2: 0,
        d3: trb_type(TRB_ADDR_DEV) | ((slot as u32) << 24),
    };

    match unsafe { command(trb) } {
        Some(result) => result.code == COMP_SUCCESS,
        None => false,
    }
}

fn configure_endpoint(
    slot: usize,
    port: u8,
    speed: u8,
    endpoint: u8,
    max_packet: u16,
) -> bool {
    let endpoint_id = ((endpoint as u32 & 0x0f) << 1) | 1;
    let dci = endpoint_id;

    clear_context(slot);
    set_add_flags(slot, 0x1 | (1 << dci));

    fill_slot_context(slot, port, speed, dci as u32);

    let ep = ep_context_word(slot, dci);
    let ring = unsafe { intr_ring_pointer(slot) } as u32;

    // ep_info: интервал 3 (8 микрофреймов), mult = 0.
    write_context_word(slot, ep, 3 << 16);
    // ep_info2: interrupt IN, CErr = 3, max packet, max burst = 0.
    write_context_word(
        slot,
        ep + 1,
        (EP_TYPE_INT_IN << 3) | (3 << 1) | ((max_packet as u32) << 16),
    );
    write_context_word(slot, ep + 2, ring | 1);
    write_context_word(slot, ep + 3, 0);
    // tx_info: ESIT payload и средняя длина TRB.
    write_context_word(slot, ep + 4, ((max_packet as u32) << 16) | 8);

    fence(Ordering::SeqCst);

    let input = unsafe { input_context_pointer(slot) } as u32;
    let trb = Trb {
        d0: input,
        d1: 0,
        d2: 0,
        d3: trb_type(TRB_CONFIG_EP) | ((slot as u32) << 24),
    };

    match unsafe { command(trb) } {
        Some(result) => result.code == COMP_SUCCESS,
        None => false,
    }
}

/// Настраивает bulk-эндпоинт (IN или OUT) и возвращает его DCI.
fn configure_bulk_endpoint(
    slot: usize,
    port: u8,
    speed: u8,
    endpoint: u8,
    max_packet: u16,
    direction_in: bool,
) -> Option<u8> {
    let number = endpoint & 0x0f;
    let dci = (number << 1) | if direction_in { 1 } else { 0 };

    if dci == 0 || dci > 15 {
        return None;
    }

    clear_context(slot);
    set_add_flags(slot, 0x1 | (1 << dci));
    fill_slot_context(slot, port, speed, dci as u32);

    let ep = ep_context_word(slot, dci as u32);
    let ring = if direction_in {
        unsafe { bulk_in_ring_pointer(slot) }
    } else {
        unsafe { bulk_out_ring_pointer(slot) }
    } as u32;

    // Bulk: interval = 0, max burst = 0.
    write_context_word(slot, ep, 0);
    let ep_type = if direction_in {
        EP_TYPE_BULK_IN
    } else {
        EP_TYPE_BULK_OUT
    };
    write_context_word(
        slot,
        ep + 1,
        (ep_type << 3) | (3 << 1) | ((max_packet as u32) << 16),
    );
    write_context_word(slot, ep + 2, ring | 1);
    write_context_word(slot, ep + 3, 0);
    write_context_word(slot, ep + 4, (max_packet as u32) << 16);

    fence(Ordering::SeqCst);

    let input = unsafe { input_context_pointer(slot) } as u32;
    let trb = Trb {
        d0: input,
        d1: 0,
        d2: 0,
        d3: trb_type(TRB_CONFIG_EP) | ((slot as u32) << 24),
    };

    match unsafe { command(trb) } {
        Some(result) if result.code == COMP_SUCCESS => Some(dci),
        _ => None,
    }
}

/// Одна bulk-передача (до 64 КиБ) через указанный DCI.
pub(crate) fn bulk_transfer(
    slot: usize,
    dci: u8,
    buffer: &mut [u8],
    direction_in: bool,
) -> bool {
    if slot == 0 || slot > MAX_SLOTS || dci == 0 || buffer.len() > 0xffff {
        return false;
    }

    unsafe {
        let (ring, state) = if direction_in {
            (bulk_in_ring_pointer(slot), bulk_in_state_pointer(slot))
        } else {
            (bulk_out_ring_pointer(slot), bulk_out_state_pointer(slot))
        };

        reserve(ring, state, 1);
        LAST_COMPLETION = COMPLETION_EMPTY;

        let trb = Trb {
            d0: buffer.as_mut_ptr() as u32,
            d1: 0,
            d2: buffer.len() as u32,
            d3: trb_type(TRB_NORMAL)
                | TRB_IOC
                | if direction_in { TRB_ISP | TRB_DIR_IN } else { 0 },
        };

        push_trb(ring, state, trb);
        fence(Ordering::SeqCst);
        ring_doorbell(slot, dci);

        let deadline = timer::deadline_millis(3000);

        loop {
            drain_events();

            let completion = LAST_COMPLETION;

            if completion.valid && completion.slot as usize == slot && completion.endpoint == dci {
                return completion.code == COMP_SUCCESS || completion.code == COMP_SHORT_PACKET;
            }

            if timer::expired(deadline) {
                return false;
            }

            core::hint::spin_loop();
        }
    }
}


// --- USB mass-storage (BOT/SCSI) на xHCI ---

const MAX_STORAGE: usize = 4;
const SECTOR: usize = 512;

#[derive(Clone, Copy)]
struct StorageDevice {
    present: bool,
    slot: usize,
    in_id: u8,
    out_id: u8,
    sectors: u32,
    block_size: u16,
}

impl StorageDevice {
    const EMPTY: Self = Self {
        present: false,
        slot: 0,
        in_id: 0,
        out_id: 0,
        sectors: 0,
        block_size: 0,
    };
}

#[repr(C, align(64))]
struct AlignedBytes<const N: usize> {
    bytes: [u8; N],
}

static mut STORAGE_DEVICES: [StorageDevice; MAX_STORAGE] = [StorageDevice::EMPTY; MAX_STORAGE];
static mut STORAGE_COUNT: usize = 0;
static mut STORAGE_TAG: u32 = 1;
static mut BOT_CBW: AlignedBytes<64> = AlignedBytes { bytes: [0; 64] };
static mut BOT_CSW: AlignedBytes<64> = AlignedBytes { bytes: [0; 64] };
static mut BOT_DATA: AlignedBytes<4096> = AlignedBytes { bytes: [0; 4096] };

/// Выполняет BOT-команду: CBW -> (данные) -> CSW.
///
/// `cdb` — SCSI CDB (до 16 байт), `direction_in` задаёт направление
/// стадии данных, `data_length` — её длину (не больше 4096).
unsafe fn bot_command(
    storage: StorageDevice,
    cdb: &[u8],
    data_length: u32,
    direction_in: bool,
) -> Option<&'static [u8]> {
    unsafe {
        let cbw = core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(BOT_CBW.bytes) as *mut u8,
            64,
        );
        for byte in cbw.iter_mut() {
            *byte = 0;
        }

        let tag = STORAGE_TAG;
        STORAGE_TAG = STORAGE_TAG.wrapping_add(1).max(1);

        cbw[0..4].copy_from_slice(&0x4342_5355u32.to_le_bytes());
        cbw[4..8].copy_from_slice(&tag.to_le_bytes());
        cbw[8..12].copy_from_slice(&data_length.to_le_bytes());
        cbw[12] = if direction_in { 0x80 } else { 0x00 };
        cbw[13] = 0; // LUN
        cbw[14] = cdb.len().min(16) as u8;
        let length = (cdb.len() as usize).min(16);
        cbw[15..15 + length].copy_from_slice(&cdb[..length]);

        if !bulk_transfer(storage.slot, storage.out_id, &mut cbw[..31], false) {
            return None;
        }

        if data_length > 0 {
            let data = core::slice::from_raw_parts_mut(
                core::ptr::addr_of_mut!(BOT_DATA.bytes) as *mut u8,
                data_length as usize,
            );

            if !bulk_transfer(storage.slot, if direction_in { storage.in_id } else { storage.out_id }, data, direction_in) {
                return None;
            }
        }

        let csw = core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(BOT_CSW.bytes) as *mut u8,
            64,
        );

        if !bulk_transfer(storage.slot, storage.in_id, &mut csw[..13], true) {
            return None;
        }

        if &csw[0..4] != b"USBS" {
            return None;
        }

        if csw[12] != 0 {
            return None;
        }

        let data = core::slice::from_raw_parts(
            core::ptr::addr_of!(BOT_DATA.bytes) as *const u8,
            data_length as usize,
        );
        Some(data)
    }
}

fn storage_read_capacity(slot: usize) -> Option<(u32, u16)> {
    let storage = unsafe {
        let mut found = None;

        for index in 0..STORAGE_COUNT {
            if STORAGE_DEVICES[index].present && STORAGE_DEVICES[index].slot == slot {
                found = Some(STORAGE_DEVICES[index]);
            }
        }

        found?
    };

    let cdb = [0x25u8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let data = unsafe { bot_command(storage, &cdb, 8, true)? };

    if data.len() < 8 {
        return None;
    }

    let last_lba = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let block = u16::from_be_bytes([data[6], data[7]]);

    Some((last_lba.saturating_add(1), block))
}

/// Определяет подключённые mass-storage устройства и их размеры.
pub(crate) fn storage_probe() {
    unsafe {
        for slot in 1..=MAX_SLOTS {
            let device = DEVICES[slot];

            if !device.present || device.kind != Kind::Storage || device.bulk_in_id == 0 {
                continue;
            }

            if STORAGE_DEVICES[..STORAGE_COUNT]
                .iter()
                .any(|storage| storage.present && storage.slot == slot)
            {
                continue;
            }

            if STORAGE_COUNT >= MAX_STORAGE {
                break;
            }

            let mut storage = StorageDevice {
                present: true,
                slot,
                in_id: device.bulk_in_id,
                out_id: device.bulk_out_id,
                sectors: 0,
                block_size: SECTOR as u16,
            };

            STORAGE_DEVICES[STORAGE_COUNT] = storage;
            STORAGE_COUNT += 1;

            // INQUIRY проверяет, что устройство отвечает на BOT.
            let inquiry = [0x12u8, 0, 0, 0, 36, 0];
            let _ = bot_command(storage, &inquiry, 36, true);

            if let Some((sectors, block)) = storage_read_capacity(slot) {
                if block == SECTOR as u16 && sectors > 0 {
                    storage.sectors = sectors;
                    storage.block_size = block;
                    STORAGE_DEVICES[STORAGE_COUNT - 1] = storage;
                }
            }
        }
    }
}

/// Сколько USB mass-storage устройств найдено.
pub(crate) fn storage_count() -> usize {
    unsafe { STORAGE_COUNT }
}

/// Размер USB-накопителя в секторах 512 байт.
pub(crate) fn storage_sectors(index: usize) -> u32 {
    unsafe {
        if index < STORAGE_COUNT {
            STORAGE_DEVICES[index].sectors
        } else {
            0
        }
    }
}

/// Читает сектор 512 байт с USB-накопителя.
pub(crate) fn storage_read(index: usize, lba: u32, buffer: &mut [u8; SECTOR]) -> bool {
    unsafe {
        if index >= STORAGE_COUNT || !STORAGE_DEVICES[index].present {
            return false;
        }

        let storage = STORAGE_DEVICES[index];

        if lba >= storage.sectors {
            return false;
        }

        let cdb = [
            0x28u8,
            0,
            (lba >> 24) as u8,
            (lba >> 16) as u8,
            (lba >> 8) as u8,
            lba as u8,
            0,
            0,
            1,
            0,
        ];

        let Some(data) = bot_command(storage, &cdb, SECTOR as u32, true) else {
            return false;
        };

        if data.len() < SECTOR {
            return false;
        }

        buffer.copy_from_slice(&data[..SECTOR]);
        true
    }
}

/// Записывает сектор 512 байт на USB-накопитель.
pub(crate) fn storage_write(index: usize, lba: u32, buffer: &[u8; SECTOR]) -> bool {
    unsafe {
        if index >= STORAGE_COUNT || !STORAGE_DEVICES[index].present {
            return false;
        }

        let storage = STORAGE_DEVICES[index];

        if lba >= storage.sectors {
            return false;
        }

        let data = core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(BOT_DATA.bytes) as *mut u8,
            SECTOR,
        );
        data.copy_from_slice(&buffer[..SECTOR]);

        let cdb = [
            0x2Au8,
            0,
            (lba >> 24) as u8,
            (lba >> 16) as u8,
            (lba >> 8) as u8,
            lba as u8,
            0,
            0,
            1,
            0,
        ];

        bot_command(storage, &cdb, SECTOR as u32, false).is_some()
    }
}
/// Управляющая передача на EP0 указанного слота.
fn control_transfer(
    slot: usize,
    setup: &[u8; 8],
    data_length: usize,
    data_in: bool,
) -> Option<usize> {
    if data_length > 512 {
        return None;
    }

    unsafe {
        let ring = ep0_ring_pointer(slot);
        let state = ep0_state_pointer(slot);
        let count = if data_length > 0 { 3 } else { 2 };

        reserve(ring, state, count);

        let transfer_type = if data_length == 0 {
            0
        } else if data_in {
            3
        } else {
            2
        };

        let setup_trb = Trb {
            d0: u32::from_le_bytes([setup[0], setup[1], setup[2], setup[3]]),
            d1: u32::from_le_bytes([setup[4], setup[5], setup[6], setup[7]]),
            d2: 8,
            d3: trb_type(TRB_SETUP)
                | TRB_IDT
                | TRB_CHAIN
                | (transfer_type << TRB_TX_TYPE_SHIFT),
        };

        push_trb(ring, state, setup_trb);

        if data_length > 0 {
            let buffer = control_buffer_pointer() as u32;
            let data_trb = Trb {
                d0: buffer,
                d1: 0,
                d2: data_length as u32,
                d3: trb_type(TRB_DATA)
                    | TRB_CHAIN
                    | if data_in { TRB_ISP | TRB_DIR_IN } else { 0 },
            };

            push_trb(ring, state, data_trb);
        }

        // Для IN-передачи status stage идёт в OUT, для OUT — в IN.
        let status_in = !(data_length > 0 && data_in);
        let status_trb = Trb {
            d0: 0,
            d1: 0,
            d2: 0,
            d3: trb_type(TRB_STATUS)
                | TRB_IOC
                | if status_in { TRB_DIR_IN } else { 0 },
        };

        push_trb(ring, state, status_trb);
        fence(Ordering::SeqCst);
        ring_doorbell(slot, 1);

        let deadline = timer::deadline_millis(1000);

        loop {
            while let Some(event) = next_event() {
                match trb_type_of(&event) {
                    TRB_TRANSFER_EVENT => {
                        let event_slot_id = event_slot(&event);
                        let event_endpoint_id = event_endpoint(&event);

                        if event_slot_id == slot && event_endpoint_id == 1 {
                            let code = completion_code(&event);

                            if code == COMP_SUCCESS || code == COMP_SHORT_PACKET {
                                return Some(data_length);
                            }

                            return None;
                        }

                        handle_transfer(&event);
                    }
                    TRB_PORT_STATUS => SCAN_PENDING = true,
                    _ => {}
                }
            }

            if timer::expired(deadline) {
                return None;
            }

            core::hint::spin_loop();
        }
    }
}

fn control_read(
    slot: usize,
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: usize,
) -> Option<usize> {
    let fast = length.min(u16::MAX as usize) as u16;
    let setup = [
        request_type,
        request,
        value as u8,
        (value >> 8) as u8,
        index as u8,
        (index >> 8) as u8,
        fast as u8,
        (fast >> 8) as u8,
    ];

    control_transfer(slot, &setup, length, true)
}

fn control_write(
    slot: usize,
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    data: &[u8],
) -> Option<usize> {
    unsafe {
        let buffer = control_buffer_pointer();

        for (offset, &byte) in data.iter().enumerate() {
            core::ptr::write_volatile(buffer.add(offset), byte);
        }
    }

    let setup = [
        request_type,
        request,
        value as u8,
        (value >> 8) as u8,
        index as u8,
        (index >> 8) as u8,
        data.len() as u8,
        (data.len() >> 8) as u8,
    ];

    control_transfer(slot, &setup, data.len(), false)
}

/// Читает первые `length` байт в статический буфер и копирует их в `out`.
fn read_descriptor(
    slot: usize,
    descriptor_type: u8,
    index: u8,
    length: usize,
    out: &mut [u8],
) -> Option<usize> {
    const HEADER: usize = 8;

    let mut header = [0u8; HEADER];
    let header_length = length.min(HEADER);

    if header_length > 0 {
        control_read(slot, 0x80, 6, (descriptor_type as u16) << 8, index as u16, header_length)?;

        unsafe {
            let buffer = control_buffer_pointer();

            for (offset, byte) in header.iter_mut().take(header_length).enumerate() {
                *byte = core::ptr::read_volatile(buffer.add(offset));
            }
        }
    }

    let total = if length >= HEADER && descriptor_type == 0x02 {
        u16::from_le_bytes([header[2], header[3]]) as usize
    } else {
        header
            .get(0)
            .copied()
            .unwrap_or(header_length as u8) as usize
    };

    let total = total.min(length).max(header_length);

    if total == 0 {
        return Some(0);
    }

    control_read(slot, 0x80, 6, (descriptor_type as u16) << 8, index as u16, total)?;

    let copy = total.min(out.len());

    unsafe {
        let buffer = control_buffer_pointer();

        for offset in 0..copy {
            out[offset] = core::ptr::read_volatile(buffer.add(offset));
        }
    }

    Some(copy)
}

fn arm_interrupt(slot: usize, endpoint_id: u8) {
    unsafe {
        let ring = intr_ring_pointer(slot);
        let state = intr_state_pointer(slot);

        reserve(ring, state, 1);

        let buffer = report_buffer_pointer(slot) as u32;
        let trb = Trb {
            d0: buffer,
            d1: 0,
            d2: hid::MAX_REPORT as u32,
            d3: trb_type(TRB_NORMAL) | TRB_IOC | TRB_ISP,
        };

        push_trb(ring, state, trb);
        fence(Ordering::SeqCst);
        ring_doorbell(slot, endpoint_id);
    }
}

fn handle_report(slot: usize, data: &[u8]) {
    unsafe {
        let device = &mut DEVICES[slot];

        if data.is_empty() {
            return;
        }

        match device.kind {
            Kind::Keyboard => {
                hid::keyboard_report(
                    &mut device.previous_modifiers,
                    &mut device.previous_keys,
                    data,
                );
            }
            Kind::Mouse => hid::mouse_report(data),
            _ => {}
        }
    }
}

fn handle_transfer(event: &Trb) {
    let slot = event_slot(event);

    if slot == 0 || slot >= MAX_SLOTS {
        return;
    }

    let endpoint = event_endpoint(event);
    let code = completion_code(event);

    unsafe {
        LAST_COMPLETION = Completion {
            valid: true,
            slot: slot as u8,
            endpoint,
            code,
            length: transfer_length(event),
        };
    }

    unsafe {
        if !DEVICES[slot].present || DEVICES[slot].ep_id != endpoint {
            return;
        }

        let length = transfer_length(event).min(hid::MAX_REPORT);
        let buffer = report_buffer_pointer(slot);
        let mut report = [0u8; hid::MAX_REPORT];

        for (offset, byte) in report.iter_mut().take(length).enumerate() {
            *byte = core::ptr::read_volatile(buffer.add(offset));
        }

        if code == COMP_SUCCESS || code == COMP_SHORT_PACKET {
            handle_report(slot, &report[..length]);
        }

        let kind = DEVICES[slot].kind;
        let endpoint_id = DEVICES[slot].ep_id;

        if (kind == Kind::Keyboard || kind == Kind::Mouse)
            && endpoint_id != 0
        {
            arm_interrupt(slot, endpoint_id);
        }
    }
}

fn find_slot_by_port(port: usize) -> Option<usize> {
    unsafe {
        for slot in 1..=MAX_SLOTS {
            if DEVICES[slot].present && DEVICES[slot].port as usize == port {
                return Some(slot);
            }
        }
    }

    None
}

fn disable_slot(slot: usize) {
    unsafe {
        let trb = Trb {
            d0: 0,
            d1: 0,
            d2: 0,
            d3: trb_type(TRB_DISABLE_SLOT) | ((slot as u32) << 24),
        };

        let _ = command(trb);

        DCBAA[slot] = 0;
        DEVICES[slot] = Device::EMPTY;
        DEVICES[slot].retry_at = timer::deadline_millis(500);
        EP0_STATES[slot] = RING_STATE_EMPTY;
        INTR_STATES[slot] = RING_STATE_EMPTY;
        BULK_IN_STATES[slot] = RING_STATE_EMPTY;
        BULK_OUT_STATES[slot] = RING_STATE_EMPTY;
    }
}

fn enable_slot() -> Option<usize> {
    let trb = Trb {
        d0: 0,
        d1: 0,
        d2: 0,
        d3: trb_type(TRB_ENABLE_SLOT),
    };

    let result = unsafe { command(trb) }?;

    if result.code != COMP_SUCCESS || result.slot == 0 || result.slot > MAX_SLOTS {
        return None;
    }

    Some(result.slot)
}

fn reset_port(port: usize) -> Option<u8> {
    let register = port_register(port);

    unsafe {
        let mut status = read32(register);

        if status & PORT_CCS == 0 {
            return None;
        }

        // Сбрасываем накопленные change-биты.
        write32(register, status);
        status = read32(register);

        // Питание порта.
        if status & PORT_PP == 0 {
            write32(register, (status & !PORT_CHANGE) | PORT_PP);
            delay_millis(20);
            status = read32(register);
        }

        let speed = ((status & PORT_SPEED_MASK) >> 10) as u8;

        if speed >= SPEED_SUPER {
            // SuperSpeed: обычно порт уже в U0 после link training.
            let deadline = timer::deadline_millis(500);

            loop {
                let current = read32(register);
                let pls = (current & PORT_PLS_MASK) >> 5;

                if current & PORT_PED != 0 && pls == PORT_PLS_U0 {
                    write32(register, current);
                    return Some(((current & PORT_SPEED_MASK) >> 10) as u8);
                }

                if timer::expired(deadline) {
                    break;
                }

                core::hint::spin_loop();
            }

            // Cold attach или застрявший порт: warm reset.
            let current = read32(register);

            if current & PORT_CAS != 0 {
                write32(register, (current & !PORT_CHANGE) | PORT_WR);

                let deadline = timer::deadline_millis(500);

                while !timer::expired(deadline) {
                    let value = read32(register);

                    if value & PORT_WRC != 0 {
                        write32(register, value);
                        break;
                    }

                    core::hint::spin_loop();
                }

                let value = read32(register);
                let speed = ((value & PORT_SPEED_MASK) >> 10) as u8;

                if speed != 0 {
                    return Some(speed);
                }
            }

            return None;
        }

        // USB 2.0: выставляем Port Reset и ждём Port Reset Change.
        write32(register, (status & !PORT_CHANGE) | PORT_PR);

        let deadline = timer::deadline_millis(500);

        loop {
            let current = read32(register);

            if current & PORT_PRC != 0 || current & PORT_PR == 0 {
                break;
            }

            if timer::expired(deadline) {
                break;
            }

            core::hint::spin_loop();
        }

        delay_millis(10);

        let current = read32(register);
        write32(register, current);

        let speed = ((current & PORT_SPEED_MASK) >> 10) as u8;

        if current & PORT_CCS == 0 || speed == 0 {
            return None;
        }

        Some(speed)
    }
}

fn enumerate(slot: usize, port: usize, speed: u8) -> bool {
    unsafe {
        let mut device_descriptor = [0u8; 18];

        let Some(length) = read_descriptor(slot, 0x01, 0, 18, &mut device_descriptor)
        else {
            return false;
        };

        if length < 12 {
            return false;
        }

        let identity = device::identity(&device_descriptor);

        let mut configuration_header = [0u8; 9];

        let Some(header_length) =
            read_descriptor(slot, 0x02, 0, 9, &mut configuration_header)
        else {
            return false;
        };

        if header_length < 9 {
            return false;
        }

        let total_length =
            u16::from_le_bytes([configuration_header[2], configuration_header[3]])
                as usize;

        if total_length < 9 {
            return false;
        }

        let total_length = total_length.min(512);
        let mut configuration = [0u8; 512];

        let Some(configuration_length) =
            read_descriptor(slot, 0x02, 0, total_length, &mut configuration)
        else {
            return false;
        };

        let endpoint = hid::find(&configuration[..configuration_length]);
        let storage = device::find_storage(&configuration[..configuration_length]);

        // SET_CONFIGURATION нужен даже неподдерживаемому устройству.
        if control_write(slot, 0x00, 9, 1, 0, &[]).is_none() {
            return false;
        }

        if let Some(storage) = storage {
            let in_id = configure_bulk_endpoint(
                slot,
                port as u8,
                speed,
                storage.bulk_in.address,
                storage.bulk_in.max_packet,
                true,
            );
            let out_id = configure_bulk_endpoint(
                slot,
                port as u8,
                speed,
                storage.bulk_out.address,
                storage.bulk_out.max_packet,
                false,
            );

            if let (Some(in_id), Some(out_id)) = (in_id, out_id) {
                DEVICES[slot] = Device {
                    present: true,
                    kind: Kind::Storage,
                    slot: slot as u8,
                    port: port as u8,
                    speed,
                    ep_id: 0,
                    bulk_in_id: in_id,
                    bulk_out_id: out_id,
                    bulk_in_max: storage.bulk_in.max_packet,
                    bulk_out_max: storage.bulk_out.max_packet,
                    identity,
                    previous_modifiers: 0,
                    previous_keys: [0; 6],
                    retry_at: 0,
                };

                return true;
            }
        }

        let Some(endpoint) = endpoint else {
            DEVICES[slot] = Device {
                present: true,
                kind: Kind::Unsupported,
                slot: slot as u8,
                port: port as u8,
                speed,
                ep_id: 0,
                bulk_in_id: 0,
                bulk_out_id: 0,
                bulk_in_max: 0,
                bulk_out_max: 0,
                identity,
                previous_modifiers: 0,
                previous_keys: [0; 6],
                retry_at: 0,
            };

            return true;
        };

        // Boot protocol и отсутствие периодических пустых отчётов.
        if control_write(
            slot,
            0x21,
            0x0b,
            0,
            endpoint.interface as u16,
            &[],
        )
        .is_none()
        {
            return false;
        }

        if control_write(
            slot,
            0x21,
            0x0a,
            0,
            endpoint.interface as u16,
            &[],
        )
        .is_none()
        {
            return false;
        }

        if !configure_endpoint(
            slot,
            port as u8,
            speed,
            endpoint.endpoint,
            endpoint.max_packet,
        ) {
            return false;
        }

        let endpoint_id = ((endpoint.endpoint & 0x0f) << 1) | 1;

        DEVICES[slot] = Device {
            present: true,
            kind: endpoint.kind,
            slot: slot as u8,
            port: port as u8,
            speed,
            ep_id: endpoint_id,
            bulk_in_id: 0,
            bulk_out_id: 0,
            bulk_in_max: 0,
            bulk_out_max: 0,
            identity,
            previous_modifiers: 0,
            previous_keys: [0; 6],
            retry_at: 0,
        };

        arm_interrupt(slot, endpoint_id);

        true
    }
}

fn scan_ports() {
    if !ready() {
        return;
    }

    let ports = unsafe { PORTS };

    for port in 1..=ports {
        let register = port_register(port);

        unsafe {
            let status = read32(register);

            if status == 0xffff_ffff {
                continue;
            }

            if status & PORT_CHANGE != 0 {
                write32(register, status);
            }

            let connected = status & PORT_CCS != 0;
            let existing = find_slot_by_port(port);

            if !connected {
                if let Some(slot) = existing {
                    disable_slot(slot);
                }

                continue;
            }

            if let Some(slot) = existing {
                let device = DEVICES[slot];

                // Порт отключился по питанию или устройство сброшено.
                if status & PORT_PED == 0 && device.present {
                    disable_slot(slot);
                }

                continue;
            }

            // Недавняя неудача: не долбим порт каждые 100 мс.
            let mut blocked = false;

            for slot in 1..=MAX_SLOTS {
                if !DEVICES[slot].present
                    && DEVICES[slot].port as usize == port
                    && DEVICES[slot].retry_at != 0
                    && !timer::expired(DEVICES[slot].retry_at)
                {
                    blocked = true;
                }
            }

            if blocked {
                continue;
            }

            let Some(speed) = reset_port(port) else {
                continue;
            };

            let Some(slot) = enable_slot() else {
                continue;
            };

            DCBAA[slot] = output_context_pointer(slot) as u64;
            EP0_STATES[slot] = RING_STATE_EMPTY;
            INTR_STATES[slot] = RING_STATE_EMPTY;
            write_link(ep0_ring_pointer(slot), 1);
            write_link(intr_ring_pointer(slot), 1);
            write_link(bulk_in_ring_pointer(slot), 1);
            write_link(bulk_out_ring_pointer(slot), 1);

            if !address_device(slot, port as u8, speed)
                || !enumerate(slot, port, speed)
            {
                DEVICES[slot] = Device::EMPTY;
                DEVICES[slot].port = port as u8;
                DEVICES[slot].retry_at = timer::deadline_millis(1000);
                DCBAA[slot] = 0;

                let trb = Trb {
                    d0: 0,
                    d1: 0,
                    d2: 0,
                    d3: trb_type(TRB_DISABLE_SLOT) | ((slot as u32) << 24),
                };

                let _ = command(trb);
            }
        }
    }
}

fn drain_events() {
    loop {
        let event = unsafe { next_event() };

        let Some(event) = event else {
            break;
        };

        match trb_type_of(&event) {
            TRB_TRANSFER_EVENT => handle_transfer(&event),
            TRB_PORT_STATUS => unsafe {
                SCAN_PENDING = true;
            },
            _ => {}
        }
    }
}

/// Инициализирует первый контроллер xHCI.
pub fn init() -> bool {
    let Some(device) = find_controller() else {
        return false;
    };

    unsafe {
        FOUND = true;
        READY = false;
        MMIO_BASE = 0;
        OP_BASE = 0;
        DB_BASE = 0;
        RT_BASE = 0;
        PORTS = 0;
        SLOTS = 0;
    }

    let bar = (device.bar[0] as u64) | ((device.bar[1] as u64) << 32);

    if bar & 1 != 0 || bar == 0 {
        return false;
    }

    #[cfg(target_pointer_width = "32")]
    if device.bar[1] != 0 {
        // 32-битное ядро не адресует MMIO выше 4 ГиБ.
        return false;
    }

    let base_address = bar & !0x0f_u64;

    if base_address == 0 {
        return false;
    }

    #[cfg(target_pointer_width = "64")]
    if !paging::map_identity_64(base_address) {
        return false;
    }

    #[cfg(target_pointer_width = "32")]
    if !paging::map_identity_large(base_address as u32) {
        return false;
    }

    #[cfg(target_pointer_width = "64")]
    let _ = paging::map_identity_64(base_address.wrapping_add(0x10000));

    #[cfg(target_pointer_width = "32")]
    let _ = paging::map_identity_large((base_address as u32).wrapping_add(0x10000));

    let base = base_address as usize;

    let command = pci::read_u16(device.bus, device.slot, device.func, 0x04);
    pci::write_u16(
        device.bus,
        device.slot,
        device.func,
        0x04,
        command | 0x0006,
    );

    unsafe {
        MMIO_BASE = base;

        let cap_length = read32(base + CAPLENGTH as usize) & 0xff;
        let hcs1 = read32(base + HCSPARAMS1 as usize);
        let hcc1 = read32(base + HCCPARAMS1 as usize);
        let dboff = read32(base + DBOFF as usize);
        let rtsoff = read32(base + RTSOFF as usize);

        if cap_length == 0 || cap_length > 0x40 {
            return false;
        }

        OP_BASE = base + cap_length as usize;
        DB_BASE = base + (dboff & !3) as usize;
        RT_BASE = base + (rtsoff & !0x1f) as usize;

        let max_slots = (hcs1 & 0xff) as usize;
        let max_ports = ((hcs1 >> 24) & 0xff) as usize;

        SLOTS = max_slots.min(MAX_SLOTS);
        PORTS = max_ports.min(MAX_PORTS);

        if SLOTS == 0 || PORTS == 0 {
            return false;
        }

        bios_handoff(base, hcc1);
    }

    reset_controller();

    unsafe {
        READY = true;
    }

    scan_ports();
    storage_probe();

    true
}

fn find_controller() -> Option<pci::Device> {
    for index in 0..pci::count() {
        let Some(device) = pci::device(index) else {
            continue;
        };

        if device.class == XHCI_CLASS
            && device.subclass == XHCI_SUBCLASS
            && device.prog_if == XHCI_PROG_IF
        {
            return Some(*device);
        }
    }

    None
}

/// Забирает управление у BIOS через extended capability USB Legacy Support.
fn bios_handoff(base: usize, hcc_params: u32) {
    let mut offset = ((hcc_params & 0xffff) as usize) << 2;

    for _ in 0..16 {
        if offset == 0 {
            return;
        }

        let capability = unsafe { read32(base + offset) };
        let id = capability & 0xff;
        let next = ((capability >> 8) & 0xff) as usize;

        // USB Legacy Support.
        if id == 2 && capability & (1 << 16) != 0 {
            unsafe {
                write32(base + offset, capability | (1 << 24));
            }

            let deadline = timer::deadline_millis(1000);

            loop {
                let value = unsafe { read32(base + offset) };

                if value & (1 << 16) == 0 {
                    break;
                }

                if timer::expired(deadline) {
                    break;
                }

                delay_millis(10);
            }

            return;
        }

        if next == 0 {
            return;
        }

        offset += next << 2;
    }
}

fn reset_controller() {
    unsafe {
        // Останавливаем контроллер.
        write_op(USBCMD, 0);

        let deadline = timer::deadline_millis(100);

        while read_op(USBSTS) & USBSTS_HALT == 0 {
            if timer::expired(deadline) {
                break;
            }

            core::hint::spin_loop();
        }

        // Полный сброс.
        write_op(USBCMD, USBCMD_RESET);
        delay_millis(20);

        let deadline = timer::deadline_millis(500);

        while read_op(USBCMD) & USBCMD_RESET != 0 {
            if timer::expired(deadline) {
                break;
            }

            core::hint::spin_loop();
        }

        let deadline = timer::deadline_millis(500);

        while read_op(USBSTS) & USBSTS_CNR != 0 {
            if timer::expired(deadline) {
                break;
            }

            core::hint::spin_loop();
        }

        write_op(USBSTS, 0xffff_ffff);
        write_op(CONFIG, SLOTS as u32);

        // Command ring.
        CMD_STATE = RING_STATE_EMPTY;

        for index in 0..RING_TRBS {
            write_trb(command_ring_pointer().add(index), Trb::EMPTY);
        }

        write_link(command_ring_pointer(), 1);
        write64(op(CRCR), (command_ring_pointer() as u32 | 1) as u64);

        // Event ring.
        EVENT_INDEX = 0;
        EVENT_CYCLE = 1;

        for index in 0..RING_TRBS {
            write_trb(event_ring_pointer().add(index), Trb::EMPTY);
        }

        ERST[0] = ErstEntry {
            address: event_ring_address() as u64,
            size: RING_TRBS as u32,
            reserved: 0,
        };

        write32(RT_BASE + IR_BASE as usize + IR_ERSTSZ as usize, 1);
        write64(RT_BASE + IR_BASE as usize + IR_ERSTBA as usize, core::ptr::addr_of!(ERST) as u32 as u64);
        write64(RT_BASE + IR_BASE as usize + IR_ERDP as usize, (event_ring_address() | 8) as u64);
        write32(RT_BASE + IR_BASE as usize + IR_IMAN as usize, 0);

        // DCBAA.
        for index in 0..=MAX_SLOTS {
            core::ptr::write_volatile(
                core::ptr::addr_of_mut!(DCBAA[index]),
                0,
            );
        }

        let hcs2 = read32(MMIO_BASE + HCSPARAMS2 as usize);
        let scratchpad = (((hcs2 >> 21) & 0x1f) | (((hcs2 >> 27) & 0x1f) << 5))
            as usize;

        if scratchpad > 0 && scratchpad <= MAX_SCRATCHPAD {
            DCBAA[0] = core::ptr::addr_of!(SCRATCHPAD_ARRAY) as u32 as u64;

            for index in 0..scratchpad {
                SCRATCHPAD_ARRAY[index] = core::ptr::addr_of!(
                    SCRATCHPAD_PAGES[index].bytes
                ) as u32 as u64;
            }
        }

        write64(op(DCBAAP), core::ptr::addr_of!(DCBAA) as u32 as u64);

        fence(Ordering::SeqCst);

        // Запуск.
        write_op(USBCMD, USBCMD_RUN);

        let deadline = timer::deadline_millis(500);

        while read_op(USBSTS) & USBSTS_HALT != 0 {
            if timer::expired(deadline) {
                break;
            }

            core::hint::spin_loop();
        }

        // Питание всех корневых портов.
        for port in 1..=PORTS {
            let register = port_register(port);
            let status = read32(register);

            if status == 0xffff_ffff {
                continue;
            }

            if status & PORT_PP == 0 {
                write32(register, (status & !PORT_CHANGE) | PORT_PP);
            }
        }
    }

    delay_millis(50);
}

/// Опрашивает event ring и корневые порты.
pub fn poll() {
    if !ready() {
        return;
    }

    drain_events();
    storage_probe();

    let pending = unsafe { SCAN_PENDING };

    if pending || timer::expired(unsafe { NEXT_SCAN }) {
        unsafe {
            NEXT_SCAN = timer::deadline_millis(100);
            SCAN_PENDING = false;
        }

        scan_ports();
    }
}

/// Число подключённых устройств на контроллере xHCI.
pub(crate) fn device_count() -> usize {
    unsafe {
        let mut count = 0;

        for slot in 1..=MAX_SLOTS {
            if DEVICES[slot].present {
                count += 1;
            }
        }

        count
    }
}

/// Сведения об устройстве по его порядковому номеру среди подключённых.
pub(crate) fn device(index: usize) -> Option<super::DeviceInfo> {
    unsafe {
        let mut seen = 0;

        for slot in 1..=MAX_SLOTS {
            let device = &DEVICES[slot];

            if !device.present {
                continue;
            }

            if seen == index {
                return Some(super::DeviceInfo {
                    kind: device.kind,
                    vendor: device.identity.vendor,
                    product: device.identity.product,
                    address: slot as u8,
                    bulk_in: None,
                    bulk_out: None,
                    low_speed: device.speed == SPEED_LOW,
                });
            }

            seen += 1;
        }

        None
    }
}

/// Bulk-передачи на xHCI пока не используются.
#[allow(dead_code)]
pub(crate) fn bulk(
    _index: usize,
    _data_in: bool,
    _buffer: &mut [u8],
) -> Option<usize> {
    None
}

fn push_bytes(out: &mut [u8; 80], len: &mut usize, text: &[u8]) {
    for &byte in text {
        if *len >= out.len() {
            return;
        }

        out[*len] = byte;
        *len += 1;
    }
}

fn push_decimal(out: &mut [u8; 80], len: &mut usize, value: usize) {
    let mut digits = [0u8; 10];
    let mut count = 0usize;
    let mut value = value;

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
        push_bytes(out, len, &[digits[count]]);
    }
}

fn push_hex(out: &mut [u8; 80], len: &mut usize, value: u32) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    push_bytes(out, len, b"0x");

    for shift in [28, 24, 20, 16, 12, 8, 4, 0] {
        push_bytes(out, len, &[HEX[((value >> shift) & 0xf) as usize]]);
    }
}

fn push_hex16(out: &mut [u8; 80], len: &mut usize, value: u16) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    for shift in [12, 8, 4, 0] {
        push_bytes(out, len, &[HEX[((value >> shift) & 0xf) as usize]]);
    }
}

/// Печатает состояние контроллера и корневых портов.
pub fn print_info(start_row: usize) -> usize {
    let mut row = start_row;

    if !ready() {
        return 0;
    }

    crate::vga::print_at(row, 0, b"USB xHCI controller: running");
    row += 1;

    let ports = unsafe { PORTS };

    for port in 1..=ports {
        let status = unsafe { read32(port_register(port)) };
        let device = find_slot_by_port(port)
            .map(|slot| unsafe { DEVICES[slot] })
            .unwrap_or(Device::EMPTY);
        let mut line = [b' '; 80];
        let mut len = 0usize;

        push_bytes(&mut line, &mut len, b"xHCI port ");
        push_decimal(&mut line, &mut len, port);
        push_bytes(&mut line, &mut len, b": ");

        if !device.present {
            if status & PORT_CCS != 0 {
                push_bytes(&mut line, &mut len, b"connected, not configured");
            } else {
                push_bytes(&mut line, &mut len, b"empty");
            }
        } else {
            match device.kind {
                Kind::Keyboard => push_bytes(&mut line, &mut len, b"keyboard"),
                Kind::Mouse => push_bytes(&mut line, &mut len, b"mouse"),
                Kind::Wifi => push_bytes(&mut line, &mut len, b"Wi-Fi adapter"),
                Kind::Storage => push_bytes(&mut line, &mut len, b"mass storage"),
                Kind::Unsupported => {
                    push_bytes(&mut line, &mut len, b"unsupported device")
                }
                Kind::None => push_bytes(&mut line, &mut len, b"unknown"),
            }

            push_bytes(&mut line, &mut len, b", address ");
            push_decimal(&mut line, &mut len, device.slot as usize);

            if device.identity.vendor != 0 || device.identity.product != 0 {
                push_bytes(&mut line, &mut len, b", ");
                push_hex16(&mut line, &mut len, device.identity.vendor);
                push_bytes(&mut line, &mut len, b":");
                push_hex16(&mut line, &mut len, device.identity.product);
            }

            push_bytes(&mut line, &mut len, b", speed ");
            push_decimal(&mut line, &mut len, device.speed as usize);
        }

        push_bytes(&mut line, &mut len, b" status ");
        push_hex(&mut line, &mut len, status);

        crate::vga::print_at(row, 0, &line[..len]);
        row += 1;
    }

    row - start_row
}
