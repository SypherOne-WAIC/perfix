// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! GDT и TSS.
//!
//! Трамплин загружает минимальную GDT в ассемблере; здесь она
//! перестраивается из Rust и дополняется TSS, чтобы архитектурный слой
//! соответствовал 32-битному ядру и был готов к переходам ring3.

#[repr(C, packed)]
struct DescriptorPointer {
    limit: u16,
    base: u64,
}

/// Минимальный 64-битный TSS (104 байта).
#[repr(C, packed)]
struct Tss {
    reserved0: u32,
    rsp0: u64,
    rsp1: u64,
    rsp2: u64,
    reserved1: u64,
    ist: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    iomap_base: u16,
}

static mut TSS: Tss = Tss {
    reserved0: 0,
    rsp0: 0,
    rsp1: 0,
    rsp2: 0,
    reserved1: 0,
    ist: [0; 7],
    reserved2: 0,
    reserved3: 0,
    iomap_base: core::mem::size_of::<Tss>() as u16,
};

static mut GDT: [u64; 6] = [0; 6];

fn tss_descriptor(base: u64, limit: u32) -> (u64, u64) {
    let mut low = 0u64;
    low |= (limit as u64) & 0xffff;
    low |= (base & 0x00ff_ffff) << 16;
    low |= 0x89u64 << 40; // present, type 9 (available 64-bit TSS)
    low |= ((limit as u64 >> 16) & 0x0f) << 48;
    low |= ((base >> 24) & 0xff) << 56;

    let high = base >> 32;
    (low, high)
}

/// Загружает GDT с TSS. Дескрипторы кода и данных совпадают с теми,
/// что загрузил `boot64.asm`, поэтому CS перезагружать не нужно.
pub unsafe fn init() {
    let code: u64 = 0x00af_9a00_0000_ffff;
    let data: u64 = 0x00cf_9200_0000_ffff;
    // 32-битный сегмент кода (L=0, D=1) для режима совместимости.
    let code32: u64 = 0x00cf_9a00_0000_ffff;

    let tss_base = core::ptr::addr_of!(TSS) as u64;
    let tss_limit = (core::mem::size_of::<Tss>() - 1) as u32;
    let (tss_low, tss_high) = tss_descriptor(tss_base, tss_limit);

    let table = core::ptr::addr_of_mut!(GDT).cast::<u64>();

    unsafe {
        table.add(0).write(0);
        table.add(1).write(code);
        table.add(2).write(data);
        table.add(3).write(code32);
        table.add(4).write(tss_low);
        table.add(5).write(tss_high);
    }

    let pointer = DescriptorPointer {
        limit: (core::mem::size_of::<[u64; 6]>() - 1) as u16,
        base: table as u64,
    };

    unsafe {
        core::arch::asm!("lgdt [{}]", in(reg) &pointer, options(readonly, nostack));
        core::arch::asm!("ltr ax", in("ax") 0x20u16, options(nostack));
    }
}
