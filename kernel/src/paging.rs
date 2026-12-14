// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC


use core::arch::asm;

const PAGE_SIZE: u32 = 4096;
const PAGE_PRESENT_WRITABLE: u32 = 0x003;
const PAGE_USER: u32 = 0x004;
const PAGE_LARGE: u32 = 0x083; // Present | Writable | Page Size (4 MiB)
const LARGE_PAGE_SIZE: u32 = 0x0040_0000;
const PAGE_COUNT: usize = 1024;

#[derive(Clone, Copy)]
#[repr(C, align(4096))]
struct PageTable {
    entries: [u32; PAGE_COUNT],
}

static mut PAGE_DIRECTORY: PageTable = PageTable {
    entries: [0; PAGE_COUNT],
};

static mut PAGE_TABLE: PageTable = PageTable {
    entries: [0; PAGE_COUNT],
};

pub unsafe fn init(fb_address: u64, fb_size: u64) {
    let directory =
        core::ptr::addr_of_mut!(PAGE_DIRECTORY).cast::<u32>();
    let table =
        core::ptr::addr_of_mut!(PAGE_TABLE).cast::<u32>();

    // Identity-map the first 4 MiB: virtual address = physical address.
    for i in 0..PAGE_COUNT {
        let address = (i as u32) * PAGE_SIZE;

        unsafe {
            table.add(i).write_volatile(
                address | PAGE_PRESENT_WRITABLE,
            );
            directory.add(i).write_volatile(0);
        }
    }

    // The first directory entry points to our page table.
    unsafe {
        directory.write_volatile(
            (table as u32) | PAGE_PRESENT_WRITABLE,
        );
    }

    // Identity-map the next 252 MiB with 4 MiB pages. Multiboot modules
    // (the installer payloads and a copy of the kernel) are loaded by GRUB
    // above the kernel image, so the first 4 MiB covered by 4 KiB pages is
    // not enough. Modules stay well below this limit.
    const IDENTITY_LARGE_PAGES: u32 = 64;

    for index in 1..IDENTITY_LARGE_PAGES {
        let address = index * LARGE_PAGE_SIZE;

        unsafe {
            directory
                .add(index as usize)
                .write_volatile(address | PAGE_LARGE);
        }
    }

    // Map the linear framebuffer with 4 MiB pages (requires PSE).
    if fb_address != 0 && fb_size != 0 && fb_address <= u32::MAX as u64 {
        let start = (fb_address & !(LARGE_PAGE_SIZE as u64 - 1)) as u32;
        let end_address = fb_address
            .saturating_add(fb_size)
            .min(u32::MAX as u64);
        let end = (end_address
            .saturating_add(LARGE_PAGE_SIZE as u64 - 1)
            & !(LARGE_PAGE_SIZE as u64 - 1)) as u32;

        let mut address = start;

        while address < end {
            let index = (address >> 22) as usize;

            // Entry 0 already points to the 4 KiB page table.
            if index > 0 && index < PAGE_COUNT {
                unsafe {
                    directory
                        .add(index)
                        .write_volatile(address | PAGE_LARGE);
                }
            }

            match address.checked_add(LARGE_PAGE_SIZE) {
                Some(next) => address = next,
                None => break,
            }
        }
    }

    // Enable Page Size Extensions before turning paging on.
    unsafe {
        let cr4: u32;
        asm!("mov {0:e}, cr4", out(reg) cr4, options(nostack, preserves_flags));
        asm!("mov cr4, {0:e}", in(reg) cr4 | 0x10, options(nostack, preserves_flags));
    }

    // Tell the CPU where the page directory is.
    unsafe {
        asm!(
            "mov cr3, {0:e}",
            in(reg) directory as u32,
            options(nostack, preserves_flags)
        );
    }

    // Enable paging by setting CR0.PG (bit 31).
    let cr0: u32;

    unsafe {
        asm!(
            "mov {0:e}, cr0",
            out(reg) cr0,
            options(nostack, preserves_flags)
        );

        asm!(
            "mov cr0, {0:e}",
            in(reg) cr0 | 0x8000_0000,
            options(nostack, preserves_flags)
        );
    }
}

/// Сколько отдельных 4 MiB областей может занять загруженная программа.
///
/// Для каждого такого диапазона создаётся своя таблица страниц. Статические
/// таблицы лежат в `.bss` ядра и адресуются по тождественному отображению.
const PROGRAM_TABLE_LIMIT: usize = 16;

static mut PROGRAM_TABLES: [PageTable; PROGRAM_TABLE_LIMIT] =
    [PageTable {
        entries: [0; PAGE_COUNT],
    }; PROGRAM_TABLE_LIMIT];
static mut PROGRAM_DIR_INDEX: [u32; PROGRAM_TABLE_LIMIT] =
    [0; PROGRAM_TABLE_LIMIT];
static mut PROGRAM_SAVED_PDE: [u32; PROGRAM_TABLE_LIMIT] =
    [0; PROGRAM_TABLE_LIMIT];
static mut PROGRAM_TABLE_COUNT: usize = 0;

/// Сколько уровней вложенного запуска ELF можно восстановить.
const PROGRAM_SNAPSHOT_LEVELS: usize = 8;
const PROGRAM_TABLE_SLOTS: usize = PROGRAM_TABLE_LIMIT * PAGE_COUNT;

#[derive(Clone, Copy)]
struct ProgramSnapshot {
    count: usize,
    dir_index: [u32; PROGRAM_TABLE_LIMIT],
    saved_pde: [u32; PROGRAM_TABLE_LIMIT],
    tables: [u32; PROGRAM_TABLE_SLOTS],
    directory: [u32; PAGE_COUNT],
}

impl ProgramSnapshot {
    const EMPTY: Self = Self {
        count: 0,
        dir_index: [0; PROGRAM_TABLE_LIMIT],
        saved_pde: [0; PROGRAM_TABLE_LIMIT],
        tables: [0; PROGRAM_TABLE_SLOTS],
        directory: [0; PAGE_COUNT],
    };
}

static mut PROGRAM_SNAPSHOTS: [ProgramSnapshot; PROGRAM_SNAPSHOT_LEVELS] =
    [ProgramSnapshot::EMPTY; PROGRAM_SNAPSHOT_LEVELS];

/// Сохраняет текущее отображение страниц программы для вложенного запуска.
pub fn snapshot_program(level: usize) {
    if level >= PROGRAM_SNAPSHOT_LEVELS {
        return;
    }

    unsafe {
        let snapshot = core::ptr::addr_of_mut!(PROGRAM_SNAPSHOTS[level]);

        core::ptr::write(
            core::ptr::addr_of_mut!((*snapshot).count),
            PROGRAM_TABLE_COUNT,
        );
        core::ptr::copy_nonoverlapping(
            core::ptr::addr_of!(PROGRAM_DIR_INDEX) as *const u32,
            core::ptr::addr_of_mut!((*snapshot).dir_index) as *mut u32,
            PROGRAM_TABLE_LIMIT,
        );
        core::ptr::copy_nonoverlapping(
            core::ptr::addr_of!(PROGRAM_SAVED_PDE) as *const u32,
            core::ptr::addr_of_mut!((*snapshot).saved_pde) as *mut u32,
            PROGRAM_TABLE_LIMIT,
        );
        core::ptr::copy_nonoverlapping(
            core::ptr::addr_of!(PROGRAM_TABLES) as *const u32,
            core::ptr::addr_of_mut!((*snapshot).tables) as *mut u32,
            PROGRAM_TABLE_SLOTS,
        );
        core::ptr::copy_nonoverlapping(
            core::ptr::addr_of!(PAGE_DIRECTORY) as *const u32,
            core::ptr::addr_of_mut!((*snapshot).directory) as *mut u32,
            PAGE_COUNT,
        );
    }
}

/// Восстанавливает отображение страниц родительской программы.
pub fn restore_program(level: usize) {
    if level >= PROGRAM_SNAPSHOT_LEVELS {
        return;
    }

    unsafe {
        let snapshot = core::ptr::addr_of!(PROGRAM_SNAPSHOTS[level]);

        PROGRAM_TABLE_COUNT = core::ptr::read(core::ptr::addr_of!((*snapshot).count));
        core::ptr::copy_nonoverlapping(
            core::ptr::addr_of!((*snapshot).dir_index) as *const u32,
            core::ptr::addr_of_mut!(PROGRAM_DIR_INDEX) as *mut u32,
            PROGRAM_TABLE_LIMIT,
        );
        core::ptr::copy_nonoverlapping(
            core::ptr::addr_of!((*snapshot).saved_pde) as *const u32,
            core::ptr::addr_of_mut!(PROGRAM_SAVED_PDE) as *mut u32,
            PROGRAM_TABLE_LIMIT,
        );
        core::ptr::copy_nonoverlapping(
            core::ptr::addr_of!((*snapshot).tables) as *const u32,
            core::ptr::addr_of_mut!(PROGRAM_TABLES) as *mut u32,
            PROGRAM_TABLE_SLOTS,
        );
        core::ptr::copy_nonoverlapping(
            core::ptr::addr_of!((*snapshot).directory) as *const u32,
            core::ptr::addr_of_mut!(PAGE_DIRECTORY) as *mut u32,
            PAGE_COUNT,
        );
    }

    reload_cr3();
}

/// Добавляет тождественное отображение 4 MiB-страницы, содержащей адрес.
///
/// Нужно драйверам MMIO (например, AHCI): BAR может находиться выше
/// обычного диапазона RAM, который ядро отображает при старте.
pub fn map_identity_large(address: u32) -> bool {
    let aligned = address & !(LARGE_PAGE_SIZE - 1);
    let index = (aligned >> 22) as usize;

    if index == 0 || index >= PAGE_COUNT {
        return false;
    }

    unsafe {
        let directory =
            core::ptr::addr_of_mut!(PAGE_DIRECTORY).cast::<u32>();

        // Если страница уже отображена (например, это RAM), ничего не меняем.
        let entry = directory.add(index).read_volatile();

        if entry & 1 == 0 {
            directory
                .add(index)
                .write_volatile(aligned | PAGE_LARGE);
        }
    }

    reload_cr3();
    true
}

fn flush_tlb_page(address: u32) {
    unsafe {
        asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags));
    }
}

fn reload_cr3() {
    let directory =
        core::ptr::addr_of_mut!(PAGE_DIRECTORY) as u32;

    unsafe {
        asm!(
            "mov cr3, {0:e}",
            in(reg) directory,
            options(nostack, preserves_flags)
        );
    }
}

/// Отображает одну 4 KiB user-страницу программы на физический кадр.
///
/// Тождественное отображение в этом диапазоне заменяется таблицей страниц;
/// исходные записи каталога запоминаются и восстанавливаются в
/// [`restore_program_pages`]. Страницы помечаются как доступные из ring 3,
/// но не дают доступа к остальной памяти ядра. Возвращает `false`, если
/// закончились таблицы.
pub fn map_program_page(virt: u32, phys: u32) -> bool {
    let dir_index = (virt >> 22) as usize;

    // Нулевая запись каталога занята таблицей первых 4 MiB ядра.
    if dir_index == 0 {
        return false;
    }

    unsafe {
        let directory =
            core::ptr::addr_of_mut!(PAGE_DIRECTORY).cast::<u32>();
        let mut slot = None;

        for index in 0..PROGRAM_TABLE_COUNT {
            let saved_dir = PROGRAM_DIR_INDEX[index] as usize;

            if saved_dir == dir_index {
                slot = Some(index);
                break;
            }
        }

        let slot = match slot {
            Some(slot) => slot,
            None => {
                if PROGRAM_TABLE_COUNT >= PROGRAM_TABLE_LIMIT {
                    return false;
                }

                let slot = PROGRAM_TABLE_COUNT;
                PROGRAM_DIR_INDEX[slot] = dir_index as u32;
                PROGRAM_SAVED_PDE[slot] =
                    directory.add(dir_index).read_volatile();

                let table = core::ptr::addr_of_mut!(
                    PROGRAM_TABLES[slot]
                )
                .cast::<u8>();

                for byte in 0..PAGE_SIZE as usize {
                    table.add(byte).write_volatile(0);
                }

                directory.add(dir_index).write_volatile(
                    (table as u32) | PAGE_PRESENT_WRITABLE | PAGE_USER,
                );

                PROGRAM_TABLE_COUNT += 1;
                slot
            }
        };

        let table = core::ptr::addr_of_mut!(PROGRAM_TABLES[slot])
            .cast::<u32>();
        let pte_index = ((virt >> 12) & 0x3FF) as usize;

        table.add(pte_index).write_volatile(
            (phys & !(PAGE_SIZE - 1))
                | PAGE_PRESENT_WRITABLE
                | PAGE_USER,
        );
    }

    flush_tlb_page(virt);
    true
}

/// Проверяет, что диапазон памяти принадлежит user mode.
///
/// Нужен системным вызовам до копирования: ядро не должно читать или
/// писать произвольные адреса, которые передала программа. Проверка идёт
/// по текущим таблицам страниц; гонок с изменением отображения пока нет,
/// потому что программы выполняются синхронно.
pub fn user_access_ok(address: u32, length: usize, write: bool) -> bool {
    if length == 0 {
        return true;
    }

    let end = match (address as u64).checked_add(length as u64) {
        Some(end) if end <= 0x1_0000_0000 => end,
        _ => return false,
    };

    let last_page = ((end - 1) as u32) & !(PAGE_SIZE - 1);
    let mut page = address & !(PAGE_SIZE - 1);

    loop {
        if !user_page_ok(page, write) {
            return false;
        }

        if page == last_page {
            return true;
        }

        page = page.wrapping_add(PAGE_SIZE);

        if page == 0 {
            return false;
        }
    }
}

fn user_page_ok(virt: u32, write: bool) -> bool {
    let dir_index = (virt >> 22) as usize;

    if dir_index >= PAGE_COUNT {
        return false;
    }

    unsafe {
        let directory =
            core::ptr::addr_of_mut!(PAGE_DIRECTORY).cast::<u32>();
        let pde = directory.add(dir_index).read_volatile();

        if pde & PAGE_PRESENT_WRITABLE == 0 || pde & PAGE_USER == 0 {
            return false;
        }

        if write && pde & 0x002 == 0 {
            return false;
        }

        // 4 MiB-страница (PSE): отдельной таблицы нет.
        if pde & 0x080 != 0 {
            return true;
        }

        let table = (pde & !(PAGE_SIZE - 1)) as *const u32;
        let pte_index = ((virt >> 12) & 0x3FF) as usize;
        let pte = table.add(pte_index).read_volatile();

        pte & PAGE_PRESENT_WRITABLE != 0
            && pte & PAGE_USER != 0
            && (!write || pte & 0x002 != 0)
    }
}

/// Восстанавливает исходное тождественное отображение после программы.
pub fn restore_program_pages() {
    unsafe {
        let directory =
            core::ptr::addr_of_mut!(PAGE_DIRECTORY).cast::<u32>();

        for index in 0..PROGRAM_TABLE_COUNT {
            let dir_index = PROGRAM_DIR_INDEX[index] as usize;

            directory
                .add(dir_index)
                .write_volatile(PROGRAM_SAVED_PDE[index]);
        }

        PROGRAM_TABLE_COUNT = 0;
    }

    // Полностью сбрасываем TLB: старые записи могли кэшировать как
    // тождественное отображение, так и отображение программы.
    reload_cr3();
}

pub fn test_page_fault() -> ! {
    unsafe {
        core::ptr::read_volatile(0x0040_0000 as *const u32);
    }

    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
