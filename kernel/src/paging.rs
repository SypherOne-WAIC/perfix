// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC


use core::arch::asm;

const PAGE_SIZE: u32 = 4096;
const PAGE_PRESENT_WRITABLE: u32 = 0x003;
const PAGE_USER: u32 = 0x004;
const PAGE_LARGE: u32 = 0x083; // Present | Writable | Page Size (4 MiB)
const PAGE_SIZE_FLAG: u32 = 0x080; // бит PSE в PDE/PTE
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

/// Сколько отдельных 4 MiB областей может занять одна программа.
///
/// Для каждого такого диапазона в адресном пространстве создаётся своя
/// таблица страниц.
const ADDRESS_SPACE_TABLES: usize = 64;

/// Сколько адресных пространств можно держать одновременно.
///
/// Каждое пространство — это каталог и до 16 таблиц страниц, поэтому пул
/// статический: динамическое выделение под сами таблицы потребовало бы
/// отображать страницы ядра в пользовательский каталог.
pub const MAX_ADDRESS_SPACES: usize = 8;

const NO_SPACE: usize = usize::MAX;

const EMPTY_TABLE: PageTable = PageTable {
    entries: [0; PAGE_COUNT],
};

#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct AddressSpace {
    directory: PageTable,
    tables: [PageTable; ADDRESS_SPACE_TABLES],
    dir_index: [u32; ADDRESS_SPACE_TABLES],
    table_count: usize,
    /// Пространство, активно до входа в это; нужно для возврата из
    /// вложенного запуска.
    previous: usize,
}

static mut ADDRESS_SPACES: [AddressSpace; MAX_ADDRESS_SPACES] =
    [AddressSpace {
        directory: EMPTY_TABLE,
        tables: [EMPTY_TABLE; ADDRESS_SPACE_TABLES],
        dir_index: [0; ADDRESS_SPACE_TABLES],
        table_count: 0,
        previous: NO_SPACE,
    }; MAX_ADDRESS_SPACES];

static mut ADDRESS_SPACE_USED: [bool; MAX_ADDRESS_SPACES] =
    [false; MAX_ADDRESS_SPACES];

/// Индекс активного адресного пространства или [`NO_SPACE`], когда
/// работает само ядро.
static mut ACTIVE_SPACE: usize = NO_SPACE;

/// Создаёт новое адресное пространство и сразу активирует его.
///
/// Каталог копируется из каталога ядра, поэтому тождественное отображение
/// RAM, видеопамяти и MMIO доступно и в user mode. Программные страницы
/// добавляются поверх него через [`map_program_page`].
pub fn create_address_space() -> Option<usize> {
    unsafe {
        let mut slot = None;

        for index in 0..MAX_ADDRESS_SPACES {
            if !ADDRESS_SPACE_USED[index] {
                slot = Some(index);
                break;
            }
        }

        let index = slot?;
        let space = core::ptr::addr_of_mut!(ADDRESS_SPACES[index]);
        let source = core::ptr::addr_of!(PAGE_DIRECTORY) as *const u32;
        let destination = core::ptr::addr_of_mut!((*space).directory) as *mut u32;

        for entry in 0..PAGE_COUNT {
            destination
                .add(entry)
                .write_volatile(source.add(entry).read_volatile());
        }

        (*space).table_count = 0;
        (*space).previous = ACTIVE_SPACE;

        ADDRESS_SPACE_USED[index] = true;
        ACTIVE_SPACE = index;

        load_cr3(destination as u32);
        Some(index)
    }
}

/// Уничтожает адресное пространство и возвращает активным предыдущее.
pub fn destroy_address_space(index: usize) {
    unsafe {
        if index >= MAX_ADDRESS_SPACES || !ADDRESS_SPACE_USED[index] {
            return;
        }

        let previous = ADDRESS_SPACES[index].previous;

        ADDRESS_SPACE_USED[index] = false;
        ADDRESS_SPACES[index].table_count = 0;

        if ACTIVE_SPACE != index {
            return;
        }

        if previous == NO_SPACE
            || previous >= MAX_ADDRESS_SPACES
            || !ADDRESS_SPACE_USED[previous]
        {
            activate_kernel_space();
        } else {
            ACTIVE_SPACE = previous;
            load_cr3(
                core::ptr::addr_of_mut!(ADDRESS_SPACES[previous].directory)
                    as *mut u32 as u32,
            );
        }
    }
}

/// Копирует пользовательские страницы в новое адресное пространство.
///
/// Ядерные отображения новое пространство получает из каталога ядра само.
/// Для каждой user-страницы исходного пространства выделяется кадр через
/// `allocate` и копируется побайтно. `release` вызывается, если копирование
/// не удалось, чтобы вернуть уже выделенные кадры.
pub fn clone_address_space(
    source: usize,
    allocate: fn() -> Option<u32>,
    release: fn(usize),
) -> Option<usize> {
    unsafe {
        if source >= MAX_ADDRESS_SPACES || !ADDRESS_SPACE_USED[source] {
            return None;
        }

        let source_directory =
            core::ptr::addr_of!((*core::ptr::addr_of!(ADDRESS_SPACES[source])).directory)
                as *const u32;
        let space = create_address_space()?;

        for dir_index in 1..PAGE_COUNT {
            let pde = source_directory.add(dir_index).read_volatile();

            // Копируются только обычные user-страницы: большие страницы
            // принадлежат тождественному отображению ядра и драйверов.
            if pde & PAGE_PRESENT_WRITABLE != PAGE_PRESENT_WRITABLE
                || pde & PAGE_USER == 0
                || pde & PAGE_SIZE_FLAG != 0
            {
                continue;
            }

            let table = (pde & !(PAGE_SIZE - 1)) as *const u32;

            for pte_index in 0..PAGE_COUNT {
                let pte = table.add(pte_index).read_volatile();

                if pte & PAGE_PRESENT_WRITABLE != PAGE_PRESENT_WRITABLE
                    || pte & PAGE_USER == 0
                {
                    continue;
                }

                let frame = match allocate() {
                    Some(frame) => frame,
                    None => {
                        release(space);
                        return None;
                    }
                };

                let source_frame = (pte & !(PAGE_SIZE - 1)) as *const u8;
                let target_frame = frame as *mut u8;

                for byte in 0..PAGE_SIZE as usize {
                    target_frame
                        .add(byte)
                        .write_volatile(source_frame.add(byte).read_volatile());
                }

                let virt = ((dir_index as u32) << 22)
                    | ((pte_index as u32) << 12);

                if !map_program_page(virt, frame) {
                    release(space);
                    return None;
                }
            }
        }

        Some(space)
    }
}

/// Переносит ссылку на прежнее пространство со старого индекса на новый.
///
/// Нужен `execve`: новое пространство занимает место старого, и при его
/// освобождении нужно вернуться туда же, куда вернулось бы старое.
pub fn inherit_previous(space: usize, from: usize) {
    unsafe {
        if space < MAX_ADDRESS_SPACES
            && from < MAX_ADDRESS_SPACES
            && ADDRESS_SPACE_USED[space]
        {
            ADDRESS_SPACES[space].previous = ADDRESS_SPACES[from].previous;
        }
    }
}

/// Активирует уже существующее адресное пространство.
///
/// Нужен планировщику: при переключении на приостановленный процесс его
/// каталог страниц должен снова стать текущим.
pub fn activate_space(index: usize) {
    unsafe {
        if index >= MAX_ADDRESS_SPACES || !ADDRESS_SPACE_USED[index] {
            activate_kernel_space();
            return;
        }

        ACTIVE_SPACE = index;
        load_cr3(
            core::ptr::addr_of_mut!(ADDRESS_SPACES[index].directory)
                as *mut u32 as u32,
        );
    }
}

/// Возвращает управление каталогу ядра.
pub fn activate_kernel_space() {
    unsafe {
        ACTIVE_SPACE = NO_SPACE;
        load_cr3(core::ptr::addr_of!(PAGE_DIRECTORY) as u32);
    }
}

/// Индекс активного адресного пространства, если сейчас работает программа.
pub fn active_space() -> Option<usize> {
    unsafe {
        if ACTIVE_SPACE == NO_SPACE {
            None
        } else {
            Some(ACTIVE_SPACE)
        }
    }
}

fn active_directory() -> *mut u32 {
    unsafe {
        if ACTIVE_SPACE == NO_SPACE {
            core::ptr::addr_of_mut!(PAGE_DIRECTORY) as *mut u32
        } else {
            core::ptr::addr_of_mut!(ADDRESS_SPACES[ACTIVE_SPACE].directory)
                as *mut u32
        }
    }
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
    load_cr3(active_directory() as u32);
}

fn load_cr3(directory: u32) {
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
/// Пишет в активное адресное пространство. Если активного пространства
/// нет, отображение невозможно: программа всегда должна выполняться под
/// своим каталогом, иначе её страницы попали бы в каталог ядра.
pub fn map_program_page(virt: u32, phys: u32) -> bool {
    let dir_index = (virt >> 22) as usize;

    // Нулевая запись каталога занята таблицей первых 4 MiB ядра.
    if dir_index == 0 {
        return false;
    }

    unsafe {
        if ACTIVE_SPACE == NO_SPACE {
            return false;
        }

        let space = core::ptr::addr_of_mut!(ADDRESS_SPACES[ACTIVE_SPACE]);
        let directory =
            core::ptr::addr_of_mut!((*space).directory) as *mut u32;
        let mut slot = None;

        for index in 0..(*space).table_count {
            if (*space).dir_index[index] as usize == dir_index {
                slot = Some(index);
                break;
            }
        }

        let slot = match slot {
            Some(slot) => slot,
            None => {
                if (*space).table_count >= ADDRESS_SPACE_TABLES {
                    return false;
                }

                let slot = (*space).table_count;
                (*space).dir_index[slot] = dir_index as u32;

                let table = core::ptr::addr_of_mut!((*space).tables[slot])
                    .cast::<u8>();

                for byte in 0..PAGE_SIZE as usize {
                    table.add(byte).write_volatile(0);
                }

                directory.add(dir_index).write_volatile(
                    (table as u32) | PAGE_PRESENT_WRITABLE | PAGE_USER,
                );

                (*space).table_count += 1;
                slot
            }
        };

        let table = core::ptr::addr_of_mut!((*space).tables[slot])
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


/// Снимает отображение одной 4 KiB user-страницы и возвращает её кадр.
///
/// Используется `munmap`/`mremap`: ядро должно не только убрать запись
/// из таблицы, но и вернуть физический кадр в общий пул.
pub fn unmap_program_page(virt: u32) -> Option<u32> {
    let dir_index = (virt >> 22) as usize;

    if dir_index == 0 {
        return None;
    }

    unsafe {
        if ACTIVE_SPACE == NO_SPACE {
            return None;
        }

        let space = core::ptr::addr_of_mut!(ADDRESS_SPACES[ACTIVE_SPACE]);
        let directory = core::ptr::addr_of_mut!((*space).directory) as *mut u32;
        let pde = directory.add(dir_index).read_volatile();

        if pde & PAGE_PRESENT_WRITABLE != PAGE_PRESENT_WRITABLE
            || pde & PAGE_USER == 0
            || pde & PAGE_SIZE_FLAG != 0
        {
            return None;
        }

        let table = (pde & !(PAGE_SIZE - 1)) as *mut u32;
        let pte_index = ((virt >> 12) & 0x3FF) as usize;
        let pte = table.add(pte_index).read_volatile();

        if pte & PAGE_PRESENT_WRITABLE != PAGE_PRESENT_WRITABLE
            || pte & PAGE_USER == 0
        {
            return None;
        }

        table.add(pte_index).write_volatile(0);
        flush_tlb_page(virt);
        Some(pte & !(PAGE_SIZE - 1))
    }
}

/// Отображена ли конкретная user-страница (4 KiB).
pub fn user_page_mapped(virt: u32) -> bool {
    user_page_ok(virt, false)
}

/// Ищет непрерывный диапазон свободных user-страниц.
///
/// Сканирование идёт по таблицам текущего адресного пространства, поэтому
/// уже занятые ELF-сегменты, куча, стек и прежние `mmap` автоматически
/// пропускаются. Диапазон [`start`, `limit`) задаётся вызывающим кодом.
pub fn find_free_user_range(
    page_count: u32,
    start: u32,
    limit: u32,
) -> Option<u32> {
    if page_count == 0 {
        return None;
    }

    let start = start & !(PAGE_SIZE - 1);
    let limit = limit & !(PAGE_SIZE - 1);
    let bytes = (page_count as u64) * PAGE_SIZE as u64;

    if start >= limit || start as u64 + bytes > limit as u64 {
        return None;
    }

    let mut candidate = start;

    while (candidate as u64) + bytes <= limit as u64 {
        let mut page = candidate;
        let mut free = true;

        for _ in 0..page_count {
            if user_page_mapped(page) {
                free = false;
                break;
            }

            page = page.wrapping_add(PAGE_SIZE);
        }

        if free {
            return Some(candidate);
        }

        candidate = candidate.wrapping_add(PAGE_SIZE);
    }

    None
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
        let directory = active_directory();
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
