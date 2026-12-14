// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Память: карта Multiboot 2, арена и кадры страниц.
//!
//! Тождественно отображены первые 4 ГиБ, поэтому и арена, и кадры живут
//! ниже этой границы. Арена растёт вверх от конца образа ядра, кадры —
//! вниз от верхней границы доступной памяти; так они движутся навстречу
//! друг другу, как в 32-битном ядре.

const PAGE_SIZE: u64 = 4096;
/// Ниже 1 МиБ лежат BIOS, VGA и загрузочные структуры.
const LOW_LIMIT: u64 = 0x10_0000;
/// Граница тождественного отображения из `boot/boot64.asm`.
pub const IDENTITY_LIMIT: u64 = 0x1_0000_0000;

pub const MAX_REGIONS: usize = 64;

#[derive(Clone, Copy)]
pub struct Region {
    pub base: u64,
    pub length: u64,
    pub kind: u32,
}

impl Region {
    const EMPTY: Self = Self {
        base: 0,
        length: 0,
        kind: 0,
    };

    pub fn end(&self) -> u64 {
        self.base.saturating_add(self.length)
    }

    pub fn type_name(&self) -> &'static str {
        match self.kind {
            1 => "usable",
            2 => "reserved",
            3 => "ACPI reclaimable",
            4 => "ACPI NVS",
            5 => "bad memory",
            _ => "unknown",
        }
    }
}

static mut REGIONS: [Region; MAX_REGIONS] = [Region::EMPTY; MAX_REGIONS];
static mut REGION_COUNT: usize = 0;
static mut MODULES_END: u64 = 0;

static mut ARENA_NEXT: u64 = 0;
static mut FRAME_REGION: usize = usize::MAX;
static mut FRAME_CURSOR: u64 = 0;

fn read_u32(base: *const u8, offset: usize) -> u32 {
    unsafe { (base.add(offset) as *const u32).read_unaligned() }
}

fn read_u64(base: *const u8, offset: usize) -> u64 {
    unsafe { (base.add(offset) as *const u64).read_unaligned() }
}

/// Разбирает карту памяти и теги модулей из Multiboot 2.
pub fn init(multiboot_info: u64) {
    if multiboot_info == 0 {
        return;
    }

    let base = multiboot_info as *const u8;
    let total_size = read_u32(base, 0) as usize;

    if total_size < 16 {
        return;
    }

    let mut offset = 8usize;
    let mut count = 0usize;

    while offset + 8 <= total_size {
        let kind = read_u32(base, offset);
        let size = read_u32(base, offset + 4) as usize;

        if size < 8 || offset + size > total_size {
            break;
        }

        let tag = unsafe { base.add(offset) };

        match kind {
            // Тег модуля: mod_start/mod_end — 32-битные адреса.
            3 => {
                if size >= 16 {
                    let end = read_u32(tag, 12) as u64;

                    if end > unsafe { MODULES_END } {
                        unsafe {
                            MODULES_END = end;
                        }
                    }
                }
            }

            6 => {
                let entry_size = read_u32(tag, 8) as usize;
                let entries_end = offset + size;

                if entry_size >= 24 {
                    let mut entry = offset + 16;

                    while entry + entry_size <= entries_end && count < MAX_REGIONS {
                        let region = Region {
                            base: read_u64(base, entry),
                            length: read_u64(base, entry + 8),
                            kind: read_u32(base, entry + 16),
                        };

                        unsafe {
                            REGIONS[count] = region;
                        }

                        count += 1;
                        entry += entry_size;
                    }
                }
            }

            _ => {}
        }

        offset = (offset + size + 7) & !7;
    }

    unsafe {
        REGION_COUNT = count;
    }

    reset_frames();
}

/// Инициализирует арену сразу за образом ядра и модулями загрузчика.
pub fn init_arena(kernel_end: u64) {
    let base = kernel_end.max(unsafe { MODULES_END });

    unsafe {
        ARENA_NEXT = align_up(base, 16);
    }
}

fn regions() -> &'static [Region] {
    unsafe { &REGIONS[..REGION_COUNT] }
}

fn align_up(value: u64, alignment: u64) -> u64 {
    (value + alignment - 1) & !(alignment - 1)
}

fn align_down(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}

fn usable_containing(address: u64, length: u64) -> Option<Region> {
    regions().iter().copied().find(|region| {
        region.kind == 1
            && address >= region.base
            && address
                .checked_add(length)
                .map(|end| end <= region.end())
                .unwrap_or(false)
    })
}

fn next_usable_start(above: u64) -> Option<u64> {
    regions()
        .iter()
        .copied()
        .filter(|region| region.kind == 1 && region.end() > above)
        .map(|region| region.base.max(above))
        .min()
}

/// Выделяет память из арены (растёт вверх).
pub fn arena_alloc(size: usize, alignment: usize) -> Option<u64> {
    if size == 0 {
        return None;
    }

    let alignment = alignment.max(1) as u64;
    let mut candidate = align_up(unsafe { ARENA_NEXT }, alignment);

    loop {
        if candidate >= IDENTITY_LIMIT {
            return None;
        }

        let end = candidate.checked_add(size as u64)?;

        if end > IDENTITY_LIMIT {
            return None;
        }

        if usable_containing(candidate, size as u64).is_some() {
            unsafe {
                ARENA_NEXT = end;
            }

            return Some(candidate);
        }

        let next = next_usable_start(candidate)?;

        if next <= candidate && candidate == align_up(next, alignment) {
            return None;
        }

        candidate = align_up(next, alignment);
    }
}

fn reset_frames() {
    unsafe {
        FRAME_REGION = usize::MAX;
        FRAME_CURSOR = 0;
    }

    for index in (0..unsafe { REGION_COUNT }).rev() {
        let region = regions()[index];

        if region.kind != 1 {
            continue;
        }

        let end = region.end().min(IDENTITY_LIMIT);

        if end <= LOW_LIMIT {
            continue;
        }

        unsafe {
            FRAME_REGION = index;
            FRAME_CURSOR = align_down(end, PAGE_SIZE);
        }
        break;
    }
}

/// Выделяет физический кадр 4 КиБ (растёт вниз).
pub fn alloc_frame() -> Option<u64> {
    loop {
        let index = unsafe { FRAME_REGION };

        if index == usize::MAX {
            return None;
        }

        let region = regions()[index];
        let low = region.base.max(LOW_LIMIT);

        let mut candidate = align_down(unsafe { FRAME_CURSOR }, PAGE_SIZE);

        if candidate >= low + PAGE_SIZE {
            candidate -= PAGE_SIZE;
            unsafe {
                FRAME_CURSOR = candidate;
            }

            return Some(candidate);
        }

        // Регион исчерпан — переходим к предыдущему доступному.
        let mut previous = index;

        loop {
            if previous == 0 {
                unsafe {
                    FRAME_REGION = usize::MAX;
                }

                return None;
            }

            previous -= 1;

            if regions()[previous].kind == 1
                && regions()[previous].end() > LOW_LIMIT
            {
                break;
            }
        }

        unsafe {
            FRAME_REGION = previous;
            FRAME_CURSOR = align_down(regions()[previous].end().min(IDENTITY_LIMIT), PAGE_SIZE);
        }
    }
}

/// Свободна ли область: попадает в регион type 1 и не пересекает ядро.
pub fn is_usable(address: u64, length: u64) -> bool {
    if address < LOW_LIMIT {
        return false;
    }

    usable_containing(address, length).is_some()
}

/// Суммарный объём установленной памяти (все пригодные регионы).
pub fn installed_bytes() -> u64 {
    regions()
        .iter()
        .copied()
        .filter(|region| region.kind == 1)
        .map(|region| region.length)
        .sum()
}

/// Суммарный объём доступной памяти ниже 4 ГиБ.
pub fn usable_bytes() -> u64 {
    regions()
        .iter()
        .copied()
        .filter(|region| region.kind == 1)
        .map(|region| region.end().min(IDENTITY_LIMIT).saturating_sub(region.base))
        .sum()
}

pub fn region_count() -> usize {
    unsafe { REGION_COUNT }
}

pub fn region(index: usize) -> Option<Region> {
    regions().get(index).copied()
}

pub fn arena_next() -> u64 {
    unsafe { ARENA_NEXT }
}

/// Возвращает границу арены назад (для `arena::release`).
pub fn arena_reset(next: u64) {
    unsafe {
        if next >= ARENA_NEXT.min(next) {
            ARENA_NEXT = next;
        }
    }
}

pub fn frame_cursor() -> u64 {
    unsafe { FRAME_CURSOR }
}

pub fn modules_end() -> u64 {
    unsafe { MODULES_END }
}
