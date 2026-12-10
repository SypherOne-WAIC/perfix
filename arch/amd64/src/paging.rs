//! Совместимость с `kernel/src/paging.rs`.
//!
//! Трамплин уже отобразил первые 4 ГиБ крупными страницами, поэтому
//! отдельное отображение нужно только для адресов за этой границей.
//! Пока такие адреса не поддерживаются.

pub const LARGE_PAGE_SIZE: u32 = 0x0040_0000;

/// Проверка обработчика page fault (команда `pagefault`).
pub fn test_page_fault() {
    // Адрес за пределами тождественного отображения: ядро напечатает
    // диагностику исключения и остановится.
    unsafe {
        (0xe000_0000 as *mut u8).write_volatile(1);
    }
}

pub fn map_identity_large(address: u32) -> bool {
    (address as u64) < crate::memory::IDENTITY_LIMIT
}
