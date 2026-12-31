// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

use core::arch::asm;

#[repr(C, packed)]
struct GdtPointer {
    limit: u16,
    base: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct GdtEntry {
    limit_low: u16,
    base_low: u16,
    base_middle: u8,
    access: u8,
    granularity: u8,
    base_high: u8,
}

impl GdtEntry {
    const fn new(
        base: u32,
        limit: u32,
        access: u8,
        granularity: u8,
    ) -> Self {
        Self {
            limit_low: limit as u16,
            base_low: base as u16,
            base_middle: (base >> 16) as u8,
            access,
            granularity: ((limit >> 16) as u8 & 0x0F)
                | (granularity & 0xF0),
            base_high: (base >> 24) as u8,
        }
    }

    const fn null() -> Self {
        Self::new(0, 0, 0, 0)
    }
}

/// Селекторы, которые использует ядро и user mode.
pub const KERNEL_CODE: u16 = 0x08;
pub const KERNEL_DATA: u16 = 0x10;
pub const USER_CODE: u16 = 0x18;
pub const USER_DATA: u16 = 0x20;
pub const TSS: u16 = 0x28;

/// Индексы записей GDT.
///
/// 0 — null, 1 — код ядра, 2 — данные ядра, 3 — код user mode,
/// 4 — данные user mode, 5 — TSS. Остальные записи отдаются под TLS
/// через `set_thread_area`.
const GDT_ENTRIES: usize = 64;
const TSS_ENTRY_INDEX: usize = 5;
const FIRST_TLS_ENTRY: usize = 6;

#[repr(C, align(8))]
struct Gdt {
    entries: [GdtEntry; GDT_ENTRIES],
}

static mut GDT: Gdt = Gdt {
    entries: [
        GdtEntry::null(),
        GdtEntry::new(0, 0xFFFFF, 0x9A, 0xCF),
        GdtEntry::new(0, 0xFFFFF, 0x92, 0xCF),
        GdtEntry::new(0, 0xFFFFF, 0xFA, 0xCF),
        GdtEntry::new(0, 0xFFFFF, 0xF2, 0xCF),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
        GdtEntry::null(),
    ],
};

/// Сколько живых процессов используют каждую TLS-запись GDT.
///
/// `fork` увеличивает счётчик (ребёнок наследует селектор GS), `execve`
/// и завершение процесса уменьшают. Запись с нулём можно выдать заново,
/// поэтому длинная серия запусков статических musl-программ не исчерпает
/// таблицу.
static mut TLS_REFS: [u32; GDT_ENTRIES] = [0; GDT_ENTRIES];

/// 32-битный TSS. На i386 его дескриптор занимает одну запись GDT.
#[repr(C, packed)]
struct Tss {
    prev_tss: u32,
    esp0: u32,
    ss0: u32,
    esp1: u32,
    ss1: u32,
    esp2: u32,
    ss2: u32,
    cr3: u32,
    eip: u32,
    eflags: u32,
    eax: u32,
    ecx: u32,
    edx: u32,
    ebx: u32,
    esp: u32,
    ebp: u32,
    esi: u32,
    edi: u32,
    es: u32,
    cs: u32,
    ss: u32,
    ds: u32,
    fs: u32,
    gs: u32,
    ldt: u32,
    trap: u16,
    iomap_base: u16,
}

/// Стек, на который процессор переключается при входе из ring 3 в ring 0.
///
/// Каждой запущенной программе выдаётся собственный стек. Это важно для
/// вложенных вызовов: пока родитель ждёт дочерний процесс внутри своего
/// системного вызова, дочерний не должен затирать кадр `iret` родителя,
/// лежащий на вершине стека.
const KERNEL_STACK_SIZE: usize = 128 * 1024;

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct KernelStack {
    bytes: [u8; KERNEL_STACK_SIZE],
}

/// Основной стек ядра, используемый до запуска первой программы.
static mut TSS_STACK: KernelStack = KernelStack {
    bytes: [0; KERNEL_STACK_SIZE],
};

/// Пул стеков для запущенных программ.
const PROCESS_STACK_COUNT: usize = 8;

static mut PROCESS_STACKS: [KernelStack; PROCESS_STACK_COUNT] =
    [KernelStack {
        bytes: [0; KERNEL_STACK_SIZE],
    }; PROCESS_STACK_COUNT];
static mut PROCESS_STACK_USED: [bool; PROCESS_STACK_COUNT] =
    [false; PROCESS_STACK_COUNT];

/// Выдаёт стек для программы и возвращает его вершину.
pub fn allocate_kernel_stack() -> Option<u32> {
    unsafe {
        for index in 0..PROCESS_STACK_COUNT {
            if !PROCESS_STACK_USED[index] {
                PROCESS_STACK_USED[index] = true;
                let base =
                    core::ptr::addr_of_mut!(PROCESS_STACKS[index]) as *mut u8;
                return Some(base.add(KERNEL_STACK_SIZE) as u32);
            }
        }

        None
    }
}

/// Освобождает стек по его вершине.
pub fn release_kernel_stack(top: u32) {
    unsafe {
        let stacks = core::ptr::addr_of_mut!(PROCESS_STACKS) as *mut u8;

        for index in 0..PROCESS_STACK_COUNT {
            let start = stacks.add(index * KERNEL_STACK_SIZE) as u32;

            if top == start + KERNEL_STACK_SIZE as u32 {
                PROCESS_STACK_USED[index] = false;
                return;
            }
        }
    }
}

/// Меняет `esp0` в TSS и возвращает прежнее значение.
pub fn set_kernel_stack(top: u32) -> u32 {
    unsafe {
        let tss = core::ptr::addr_of_mut!(TSS_STRUCT);
        let previous = (*tss).esp0;
        (*tss).esp0 = top;
        previous
    }
}

static mut TSS_STRUCT: Tss = Tss {
    prev_tss: 0,
    esp0: 0,
    ss0: 0,
    esp1: 0,
    ss1: 0,
    esp2: 0,
    ss2: 0,
    cr3: 0,
    eip: 0,
    eflags: 0,
    eax: 0,
    ecx: 0,
    edx: 0,
    ebx: 0,
    esp: 0,
    ebp: 0,
    esi: 0,
    edi: 0,
    es: 0,
    cs: 0,
    ss: 0,
    ds: 0,
    fs: 0,
    gs: 0,
    ldt: 0,
    trap: 0,
    iomap_base: 0,
};

unsafe extern "C" {
    fn gdt_flush(pointer: *const GdtPointer);
}

pub unsafe fn init() {
    let pointer = GdtPointer {
        limit: (core::mem::size_of::<Gdt>() - 1) as u16,
        base: core::ptr::addr_of!(GDT) as u32,
    };

    unsafe {
        gdt_flush(&pointer);
    }

    // Готовим TSS: стек ring 0 и селектор SS0. I/O bitmap отключён:
    // iomap_base указывает за предел TSS.
    unsafe {
        let tss = core::ptr::addr_of_mut!(TSS_STRUCT);
        core::ptr::write_bytes(tss as *mut u8, 0, core::mem::size_of::<Tss>());
        (*tss).ss0 = KERNEL_DATA as u32;
        (*tss).esp0 = core::ptr::addr_of_mut!(TSS_STACK)
            .cast::<u8>()
            .add(KERNEL_STACK_SIZE) as u32;
        (*tss).iomap_base = core::mem::size_of::<Tss>() as u16;

        let gdt = core::ptr::addr_of_mut!(GDT).cast::<GdtEntry>();
        gdt.add(TSS_ENTRY_INDEX).write(GdtEntry::new(
            tss as u32,
            (core::mem::size_of::<Tss>() - 1) as u32,
            0x89, // present, DPL=0, 32-bit TSS (available)
            0x00,
        ));

        asm!("ltr ax", in("ax") TSS, options(nostack, preserves_flags));
    }

    // Ensure the compiler does not move memory operations across setup.
    unsafe {
        asm!("", options(nostack, preserves_flags));
    }
}

/// Реализация Linux-вызова `set_thread_area` (i386, номер 243).
///
/// Статические glibc-программы используют её, чтобы получить запись GDT
/// под TLS и загрузить в GS сегмент с базой блока TLS.
pub fn set_thread_area(pointer: u32) -> i32 {
    let Some(requested) = crate::usercopy::read_u32(pointer) else {
        return -crate::errno::EFAULT;
    };
    let Some(base) = crate::usercopy::read_u32(pointer.wrapping_add(4)) else {
        return -crate::errno::EFAULT;
    };
    let Some(limit) = crate::usercopy::read_u32(pointer.wrapping_add(8)) else {
        return -crate::errno::EFAULT;
    };
    let Some(flags) = crate::usercopy::read_u32(pointer.wrapping_add(12)) else {
        return -crate::errno::EFAULT;
    };

    let index = if requested == u32::MAX {
        // Сначала освобождаем прежнюю TLS-запись этого процесса (если
        // программа переинициализирует TLS), затем ищем свободную.
        let old_gs = crate::process::current_user_gs();
        release_selector(old_gs);

        let mut found = None;

        unsafe {
            for slot in FIRST_TLS_ENTRY..GDT_ENTRIES {
                if TLS_REFS[slot] == 0 {
                    found = Some(slot);
                    break;
                }
            }
        }

        let Some(index) = found else {
            return -crate::errno::EINVAL;
        };

        unsafe {
            TLS_REFS[index] = 1;
        }

        index
    } else {
        let index = requested as usize;

        if index < FIRST_TLS_ENTRY || index >= GDT_ENTRIES {
            return -crate::errno::EINVAL;
        }

        unsafe {
            if TLS_REFS[index] == 0 {
                TLS_REFS[index] = 1;
            }
        }

        index
    };

    let limit = limit & 0x000F_FFFF;
    let seg_32bit = flags & 1 != 0;
    let limit_in_pages = flags & (1 << 4) != 0;
    let not_present = flags & (1 << 5) != 0;

    // Present | DPL=3 | S=1 | тип «данные, чтение/запись».
    let access = if not_present { 0xF2 & !0x80 } else { 0xF2 };
    let granularity = ((if limit_in_pages { 0x8 } else { 0 })
        | (if seg_32bit { 0x4 } else { 0 }))
        << 4;

    unsafe {
        let gdt = core::ptr::addr_of_mut!(GDT).cast::<GdtEntry>();
        gdt.add(index)
            .write(GdtEntry::new(base, limit, access, granularity));
    }

    if !crate::usercopy::write_u32(pointer, index as u32) {
        return -crate::errno::EFAULT;
    }

    0
}

/// Увеличивает счётчик использований TLS-записи (наследование при `fork`).
pub fn retain_selector(selector: u32) {
    let index = (selector >> 3) as usize;

    if (FIRST_TLS_ENTRY..GDT_ENTRIES).contains(&index) {
        unsafe {
            TLS_REFS[index] = TLS_REFS[index].saturating_add(1);
        }
    }
}

/// Уменьшает счётчик использований TLS-записи и освобождает её при нуле.
pub fn release_selector(selector: u32) {
    let index = (selector >> 3) as usize;

    if (FIRST_TLS_ENTRY..GDT_ENTRIES).contains(&index) {
        unsafe {
            if TLS_REFS[index] > 0 {
                TLS_REFS[index] -= 1;
            }
            if TLS_REFS[index] == 0 {
                let gdt = core::ptr::addr_of_mut!(GDT).cast::<GdtEntry>();
                gdt.add(index).write(GdtEntry::null());
            }
        }
    }
}