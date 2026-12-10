//! Права доступа для `tedit`: в aarch64-оболочке всё разрешено.

pub fn can_write(_path: &[u8]) -> bool {
    true
}

pub fn is_elevated() -> bool {
    true
}
