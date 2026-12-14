// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Совместимость с `kernel/src/paging.rs` и динамическое отображение
//! физических адресов выше 4 ГиБ (MMIO современных контроллеров).

use core::arch::asm;

pub const LARGE_PAGE_SIZE: u32 = 0x0040_0000;

const PAGE_MASK: u64 = 0x000f_ffff_ffff_f000;

/// Проверка обработчика page fault (команда `pagefault`).
pub fn test_page_fault() {
    unsafe {
        (0xe000_0000 as *mut u8).write_volatile(1);
    }
}

fn read_cr3() -> u64 {
    let value: u64;
    unsafe {
        asm!("mov {}, cr3", out(reg) value, options(nomem, nostack, preserves_flags));
    }
    value
}

fn write_cr3(value: u64) {
    unsafe {
        asm!("mov cr3, {}", in(reg) value, options(nomem, nostack, preserves_flags));
    }
}

/// Отображает 2-МиБ страницу по тому же физическому адресу.
///
/// Трамплин уже отобразил первые 4 ГиБ; для старших адресов при
/// необходимости создаются PD-таблицы в низкой памяти (она тождественно
/// отображена) и прописываются в существующий PML4[0].
pub fn map_identity_large(address: u32) -> bool {
    map_identity_64(address as u64)
}

/// То же для 64-битного физического адреса (MMIO выше 4 ГиБ).
pub fn map_identity_64(address: u64) -> bool {
    if address < crate::memory::IDENTITY_LIMIT {
        return true;
    }

    if address >= (1u64 << 39) {
        return false;
    }

    let aligned = address & !(LARGE_PAGE_SIZE as u64 - 1);
    let pml4 = (read_cr3() & PAGE_MASK) as *mut u64;

    unsafe {
        let entry = pml4.read_volatile();

        if entry & 1 == 0 {
            return false;
        }

        let pdpt = (entry & PAGE_MASK) as *mut u64;
        let pdpt_index = ((aligned >> 30) & 0x1ff) as usize;
        let mut pd_entry = pdpt.add(pdpt_index).read_volatile();

        if pd_entry & 1 == 0 {
            let Some(pd_address) = crate::memory::arena_alloc(4096, 4096) else {
                return false;
            };

            let pd = pd_address as *mut u64;
            core::ptr::write_bytes(pd as *mut u8, 0, 4096);
            pd_entry = pd_address | 0x03; // present | write
            pdpt.add(pdpt_index).write_volatile(pd_entry);
        }

        let pd = (pd_entry & PAGE_MASK) as *mut u64;
        let pd_index = ((aligned >> 21) & 0x1ff) as usize;
        let current = pd.add(pd_index).read_volatile();

        if current & 1 == 0 {
            // present | write | large page.
            pd.add(pd_index).write_volatile(aligned | 0x83);
        }
    }

    write_cr3(read_cr3());
    true
}

/// Проверяет, что диапазон находится в тождественно отображённой
/// низкой памяти, доступной 32-битным программам.
///
/// Полноценного ring 3 на amd64 пока нет, поэтому права страниц не
/// проверяются; важно не дать общему `usercopy` выйти за 4 ГиБ и
/// переполнить 32-битный адрес.
pub fn user_access_ok(address: u32, length: usize, _write: bool) -> bool {
    if length == 0 {
        return true;
    }

    match (address as u64).checked_add(length as u64) {
        Some(end) => end <= crate::memory::IDENTITY_LIMIT,
        None => false,
    }
}
