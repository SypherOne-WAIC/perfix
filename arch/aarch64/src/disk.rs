//! Совместимость с i386 `disk` для `tedit`.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FsKind {
    Exfat,
    Ext4,
    Other,
}

pub fn selected_kind() -> FsKind {
    FsKind::Ext4
}

pub fn selected_lba() -> u32 {
    2048
}

pub fn selected_sectors() -> u32 {
    120_000
}

pub fn selected_device() -> usize {
    0
}
