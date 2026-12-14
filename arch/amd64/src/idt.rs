// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Таблица прерываний x86-64 и обработчик исключений.
//!
//! Аппаратные прерывания, как и в 32-битном Perfix, не используются:
//! контроллер прерываний не программируется, все драйверы опрашиваются.
//! IDT нужна для диагностики ошибок: вместо тройного сбоя ядро печатает
//! вектор, код ошибки и RIP.

use core::arch::asm;

use crate::kprintln;

/// Кадр, который собирают заглушки `boot/isr64.asm`.
#[repr(C)]
pub struct InterruptFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdtEntry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    flags: u8,
    offset_mid: u16,
    offset_high: u32,
    reserved: u32,
}

impl IdtEntry {
    const fn missing() -> Self {
        Self {
            offset_low: 0,
            selector: 0,
            ist: 0,
            flags: 0,
            offset_mid: 0,
            offset_high: 0,
            reserved: 0,
        }
    }

    fn handler(address: u64) -> Self {
        Self {
            offset_low: address as u16,
            selector: 0x08,
            ist: 0,
            // Present, DPL=0, 64-битный interrupt gate.
            flags: 0x8e,
            offset_mid: (address >> 16) as u16,
            offset_high: (address >> 32) as u32,
            reserved: 0,
        }
    }
}

#[repr(C, packed)]
struct IdtPointer {
    limit: u16,
    base: u64,
}

static mut IDT: [IdtEntry; 256] = [IdtEntry::missing(); 256];

unsafe extern "C" {
    static isr_stub_table: [u64; 32];
    fn isr128();
}

/// Загружает IDT. Вызывается один раз при старте ядра.
pub unsafe fn init() {
    let table = core::ptr::addr_of_mut!(IDT).cast::<IdtEntry>();
    let stubs = unsafe { core::ptr::addr_of!(isr_stub_table).cast::<u64>() };

    for vector in 0..32 {
        let address = unsafe { stubs.add(vector).read() };

        unsafe {
            table.add(vector).write(IdtEntry::handler(address));
        }
    }

    // Системный вызов int 0x80 для ELF64-программ.
    unsafe {
        table
            .add(0x80)
            .write(IdtEntry::handler(isr128 as *const () as usize as u64));
    }

    let pointer = IdtPointer {
        limit: (core::mem::size_of::<[IdtEntry; 256]>() - 1) as u16,
        base: table as u64,
    };

    unsafe {
        asm!("lidt [{}]", in(reg) &pointer, options(readonly, nostack));
    }
}

fn exception_name(vector: u64) -> &'static str {
    match vector {
        0 => "Divide Error",
        1 => "Debug",
        2 => "Non-Maskable Interrupt",
        3 => "Breakpoint",
        4 => "Overflow",
        5 => "Bound Range Exceeded",
        6 => "Invalid Opcode",
        7 => "Device Not Available",
        8 => "Double Fault",
        9 => "Coprocessor Segment Overrun",
        10 => "Invalid TSS",
        11 => "Segment Not Present",
        12 => "Stack-Segment Fault",
        13 => "General Protection Fault",
        14 => "Page Fault",
        16 => "x87 Floating-Point Exception",
        17 => "Alignment Check",
        18 => "Machine Check",
        19 => "SIMD Floating-Point Exception",
        20 => "Virtualization Exception",
        21 => "Control Protection Exception",
        28 => "Hypervisor Injection Exception",
        29 => "VMM Communication Exception",
        30 => "Security Exception",
        _ => "Unknown Exception",
    }
}

/// Общий обработчик всех исключений. Не возвращается.
#[unsafe(no_mangle)]
pub extern "C" fn exception_handler(frame: *const InterruptFrame) -> ! {
    let frame = unsafe { &*frame };

    kprintln!();
    kprintln!("*** CPU exception {}: {} ***", frame.vector, exception_name(frame.vector));
    kprintln!("error: {:#x}", frame.error);
    kprintln!("rip:   {:#x}  cs: {:#x}", frame.rip, frame.cs);
    kprintln!("rflags:{:#x}  rsp: {:#x}  ss: {:#x}", frame.rflags, frame.rsp, frame.ss);
    kprintln!(
        "rax: {:#x}  rbx: {:#x}  rcx: {:#x}  rdx: {:#x}",
        frame.rax,
        frame.rbx,
        frame.rcx,
        frame.rdx
    );
    kprintln!(
        "rsi: {:#x}  rdi: {:#x}  rbp: {:#x}",
        frame.rsi,
        frame.rdi,
        frame.rbp
    );

    if frame.vector == 14 {
        let cr2: u64;

        unsafe {
            asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack, preserves_flags));
        }

        kprintln!("cr2: {:#x}", cr2);
    }

    // Падение пользовательской программы (в т.ч. старого i386-пакета под
    // exec32) не должно вешать всю систему: убиваем программу и
    // возвращаемся в pdesk/оболочку.
    if crate::exec32::active() {
        kprintln!("program fault (32-bit), killed");
        crate::exec32::force_exit(139);
    }

    if crate::exec64::active() {
        kprintln!("program fault (64-bit), killed");
        crate::exec64::force_exit(139);
    }

    kprintln!("System halted.");

    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}

/// Проверка обработчика исключений из оболочки.
pub fn raise_breakpoint() {
    unsafe {
        asm!("int3", options(nomem, nostack));
    }
}

/// Совместимость с `kernel/src/idt.rs` для оболочки.
pub fn test_divzero() {
    raise_divide_error();
}

/// Деление на ноль — проверка вектора 0.
pub fn raise_divide_error() {
    let zero = 0u64;

    unsafe {
        asm!(
            "xor edx, edx",
            "mov eax, 1",
            "div rcx",
            in("rcx") zero,
            options(nomem, nostack)
        );
    }
}
