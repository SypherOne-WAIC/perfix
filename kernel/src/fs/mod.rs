// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

pub mod exfat;
pub mod ext4;

pub use exfat::CAT_LINES;

use exfat::{FsError, PartitionInfo};
use crate::disk::FsKind;

/// Максимальная длина пути внутри файловой системы.
pub const FS_PATH_MAX: usize = 512;

/// Ошибка операций копирования/перемещения между разделами.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferError {
    NotFound,
    IsDirectory,
    NotFile,
    TooLarge,
    NoSpace,
    ReadOnly,
    UnsafeWrite,
    Unsupported,
    ReadFailed,
    WriteFailed,
    DeleteFailed,
    VerifyFailed,
    InvalidName,
    Io,
    NotExfat,
    UnsupportedSectorSize,
    CorruptedGeometry,
    ClusterOutOfRange,
    FatOutOfRange,
    BrokenChain,
    AlreadyExists,
    PermissionDenied,
    DirectoryNotEmpty,
    CrossDevice,
    Loop,
    NameTooLong,
    PartitionNotFound,
    UnsupportedBlockSize,
    InvalidSuperblock,
    Fs,
}

impl TransferError {
    pub fn message(self) -> &'static [u8] {
        match self {
            TransferError::NotFound => b"path not found",
            TransferError::IsDirectory => b"is a directory",
            TransferError::NotFile => b"not a regular file",
            TransferError::TooLarge => b"file is too large for copy buffer",
            TransferError::NoSpace => b"no free space",
            TransferError::ReadOnly => b"filesystem is read-only",
            TransferError::UnsafeWrite => b"write disabled: unsafe features",
            TransferError::Unsupported => b"operation not supported",
            TransferError::ReadFailed => b"read failed",
            TransferError::WriteFailed => b"write failed",
            TransferError::DeleteFailed => b"could not delete source",
            TransferError::VerifyFailed => b"copy verification failed",
            TransferError::InvalidName => b"invalid file name",
            TransferError::Io => b"I/O error",
            TransferError::NotExfat => b"not an exFAT volume",
            TransferError::UnsupportedSectorSize => {
                b"unsupported sector size (need 512 bytes)"
            }
            TransferError::CorruptedGeometry => b"corrupted exFAT geometry",
            TransferError::ClusterOutOfRange => b"exFAT cluster out of range",
            TransferError::FatOutOfRange => b"exFAT FAT entry out of range",
            TransferError::BrokenChain => b"broken exFAT cluster chain",
            TransferError::AlreadyExists => b"destination already exists",
            TransferError::PermissionDenied => b"permission denied",
            TransferError::DirectoryNotEmpty => b"directory not empty",
            TransferError::CrossDevice => b"cross-device operation not supported",
            TransferError::Loop => b"too many symbolic links",
            TransferError::NameTooLong => b"file name or path is too long",
            TransferError::PartitionNotFound => b"partition not found",
            TransferError::UnsupportedBlockSize => b"unsupported ext4 block size",
            TransferError::InvalidSuperblock => b"invalid ext4 superblock",
            TransferError::Fs => b"filesystem error",
        }
    }
}

/// Расположение файла: раздел, файловая система и путь внутри неё.
#[derive(Clone, Copy)]
pub struct FileLocation {
    pub kind: FsKind,
    pub device: usize,
    pub start_lba: u32,
    pub sectors: u32,
    path: [u8; FS_PATH_MAX],
    path_len: usize,
}

impl FileLocation {
    pub fn new(
        kind: FsKind,
        device: usize,
        start_lba: u32,
        sectors: u32,
        path: &[u8],
    ) -> Option<Self> {
        if path.is_empty() || path.len() > FS_PATH_MAX {
            return None;
        }

        let mut location = FileLocation {
            kind,
            device,
            start_lba,
            sectors,
            path: [0u8; FS_PATH_MAX],
            path_len: path.len(),
        };
        location.path[..path.len()].copy_from_slice(path);
        Some(location)
    }

    pub fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }

    /// Копия расположения с другим нормализованным путём на том же
    /// устройстве и файловой системе.
    pub fn with_path(&self, path: &[u8]) -> Option<Self> {
        if path.is_empty() || path.len() > FS_PATH_MAX || path[0] != b'/' {
            return None;
        }

        let mut location = *self;
        location.path[..path.len()].copy_from_slice(path);
        location.path_len = path.len();
        Some(location)
    }

    /// Родительский каталог для пути (`None` для корня).
    pub fn parent(&self) -> Option<Self> {
        let path = self.path();

        if path == b"/" || path.is_empty() {
            return None;
        }

        let slash = path.iter().rposition(|&byte| byte == b'/')?;

        if slash == 0 {
            self.with_path(b"/")
        } else {
            self.with_path(&path[..slash])
        }
    }

    pub fn same_file(&self, other: &FileLocation) -> bool {
        if self.kind != other.kind
            || self.device != other.device
            || self.start_lba != other.start_lba
        {
            return false;
        }

        // exFAT не различает регистр имён, поэтому `FILE` и `file`
        // указывают на один и тот же файл.
        if self.kind == FsKind::Exfat {
            self.path().eq_ignore_ascii_case(other.path())
        } else {
            self.path() == other.path()
        }
    }
}

/// Момент времени файла с секундами и наносекундами.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileTime {
    pub seconds: u32,
    pub nanoseconds: u32,
}

impl FileTime {
    pub const fn new(seconds: u32, nanoseconds: u32) -> Self {
        Self {
            seconds,
            nanoseconds,
        }
    }
}

/// Метаданные файла в терминах POSIX `struct stat`.
#[derive(Debug, Clone, Copy)]
pub struct Metadata {
    pub ino: u64,
    pub dev: u64,
    pub mode: u32,
    pub nlink: u32,
    pub uid: u32,
    pub gid: u32,
    pub size: u64,
    pub blocks: u64,
    pub atime: u32,
    pub atime_nsec: u32,
    pub mtime: u32,
    pub mtime_nsec: u32,
    pub ctime: u32,
    pub ctime_nsec: u32,
}

impl Metadata {
    pub fn is_directory(self) -> bool {
        self.mode & 0o170000 == 0o040000
    }

    pub fn is_symlink(self) -> bool {
        self.mode & 0o170000 == 0o120000
    }
}

/// Биты запроса прав в стиле `access(2)`.
pub const MAY_EXEC: u32 = 1;
pub const MAY_WRITE: u32 = 2;
pub const MAY_READ: u32 = 4;

/// Проверяет, разрешает ли режим inode запрошенные операции для
/// указанных действительных/эффективных идентификаторов.
pub fn mode_allows(
    metadata: &Metadata,
    caller_uid: u32,
    caller_gid: u32,
    caller_groups: &[u32],
    mask: u32,
) -> bool {
    if caller_uid == 0 {
        // root обходит проверки чтения/записи, но для исполнения
        // обычного файла хотя бы один бит x всё же должен быть задан.
        if mask & MAY_EXEC != 0
            && !metadata.is_directory()
            && metadata.mode & 0o111 == 0
        {
            return false;
        }
        return true;
    }

    let in_group = caller_gid == metadata.gid
        || caller_groups.contains(&metadata.gid);
    let bits = if caller_uid == metadata.uid {
        (metadata.mode >> 6) & 7
    } else if in_group {
        (metadata.mode >> 3) & 7
    } else {
        metadata.mode & 7
    };

    bits & mask == mask
}

/// Проверяет право поиска (`x`) во всех каталогах пути, кроме
/// последнего компонента.
pub fn check_traverse(
    location: &FileLocation,
    caller_uid: u32,
    caller_gid: u32,
    caller_groups: &[u32],
) -> Result<(), TransferError> {
    let path = location.path();

    if path == b"/" || path.is_empty() {
        return Ok(());
    }

    let body = &path[1..];
    let components = body
        .split(|&byte| byte == b'/')
        .filter(|component| !component.is_empty())
        .count();

    if components == 0 {
        return Ok(());
    }

    let mut prefix = [0u8; FS_PATH_MAX];
    prefix[0] = b'/';
    let mut prefix_len = 1usize;
    let mut index = 0usize;

    for component in body.split(|&byte| byte == b'/') {
        if component.is_empty() {
            continue;
        }

        let prefix_location = location
            .with_path(&prefix[..prefix_len])
            .ok_or(TransferError::InvalidName)?;
        let metadata = metadata(&prefix_location)?;

        if !metadata.is_directory() {
            return Err(TransferError::NotFile);
        }

        if !mode_allows(
            &metadata,
            caller_uid,
            caller_gid,
            caller_groups,
            MAY_EXEC,
        ) {
            return Err(TransferError::PermissionDenied);
        }

        index += 1;

        if index == components {
            break;
        }

        if prefix_len + 1 + component.len() > FS_PATH_MAX {
            return Err(TransferError::InvalidName);
        }

        prefix[prefix_len] = b'/';
        prefix_len += 1;
        prefix[prefix_len..prefix_len + component.len()]
            .copy_from_slice(component);
        prefix_len += component.len();
    }

    Ok(())
}

/// Проверяет поиск по всему пути и при необходимости право записи в
/// родительский каталог (для создания/удаления имён).
pub fn check_parent(
    location: &FileLocation,
    caller_uid: u32,
    caller_gid: u32,
    caller_groups: &[u32],
    write: bool,
) -> Result<(), TransferError> {
    check_traverse(location, caller_uid, caller_gid, caller_groups)?;

    let parent = location
        .parent()
        .ok_or(TransferError::PermissionDenied)?;
    let metadata = metadata(&parent)?;

    if !metadata.is_directory() {
        return Err(TransferError::NotFile);
    }

    let mask = MAY_EXEC | if write { MAY_WRITE } else { 0 };

    if !mode_allows(
        &metadata,
        caller_uid,
        caller_gid,
        caller_groups,
        mask,
    ) {
        return Err(TransferError::PermissionDenied);
    }

    Ok(())
}

/// Проверяет, что путь ведёт в каталог с указанными правами.
pub fn check_directory_access(
    location: &FileLocation,
    caller_uid: u32,
    caller_gid: u32,
    caller_groups: &[u32],
    mask: u32,
) -> Result<(), TransferError> {
    check_traverse(location, caller_uid, caller_gid, caller_groups)?;
    let metadata = metadata(location)?;

    if !metadata.is_directory() {
        return Err(TransferError::NotFile);
    }

    if !mode_allows(
        &metadata,
        caller_uid,
        caller_gid,
        caller_groups,
        mask,
    ) {
        return Err(TransferError::PermissionDenied);
    }

    Ok(())
}

fn pop_component(path: &mut [u8; FS_PATH_MAX], length: &mut usize) {
    while *length > 1 && path[*length - 1] == b'/' {
        *length -= 1;
    }

    let mut index = *length;
    while index > 0 {
        index -= 1;

        if path[index] == b'/' {
            *length = if index == 0 { 1 } else { index };
            return;
        }
    }

    *length = 1;
}

fn read_link_raw(
    location: &FileLocation,
    output: &mut [u8],
) -> Result<usize, TransferError> {
    match location.kind {
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_read(&device, location)?;
            filesystem
                .readlink_path(location.path(), output)
                .map_err(map_ext4_error)
        }
        FsKind::Exfat => Err(TransferError::Unsupported),
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Раскрывает символические ссылки в пути и проверяет право поиска
/// на каждом пройденном каталоге.
///
/// `follow_final` управляет последним компонентом: `stat`/`open`
/// раскрывают ссылку, а `lstat`/`unlink`/`rename`/`readlink` — нет.
/// Отсутствующий последний компонент допустим: вызывающий код сам
/// решает, создать его или вернуть `ENOENT`.
pub fn resolve_path(
    location: &FileLocation,
    follow_final: bool,
    caller_uid: u32,
    caller_gid: u32,
    caller_groups: &[u32],
) -> Result<FileLocation, TransferError> {
    if location.kind != FsKind::Ext4 {
        return Ok(*location);
    }

    const MAX_SYMLINKS: usize = 40;

    let mut current = [0u8; FS_PATH_MAX];
    current[0] = b'/';
    let mut current_len = 1usize;

    let mut pending = [0u8; FS_PATH_MAX * 2];
    let original = location.path();
    if original.len() > pending.len() {
        return Err(TransferError::NameTooLong);
    }
    pending[..original.len()].copy_from_slice(original);
    let mut pending_len = original.len();
    let mut links = 0usize;

    loop {
        let mut cursor = 0usize;
        while cursor < pending_len && pending[cursor] == b'/' {
            cursor += 1;
        }

        if cursor >= pending_len {
            return location
                .with_path(&current[..current_len])
                .ok_or(TransferError::NameTooLong);
        }

        let current_location = location
            .with_path(&current[..current_len])
            .ok_or(TransferError::NameTooLong)?;
        let current_meta = metadata(&current_location)?;

        if !current_meta.is_directory() {
            return Err(TransferError::NotFile);
        }
        if !mode_allows(
            &current_meta,
            caller_uid,
            caller_gid,
            caller_groups,
            MAY_EXEC,
        ) {
            return Err(TransferError::PermissionDenied);
        }

        let start = cursor;
        while cursor < pending_len && pending[cursor] != b'/' {
            cursor += 1;
        }
        let end = cursor;
        let component = &pending[start..end];

        let mut rest = end;
        while rest < pending_len && pending[rest] == b'/' {
            rest += 1;
        }
        let has_more = rest < pending_len;

        if component == b"." || component == b".." {
            if component == b".." {
                pop_component(&mut current, &mut current_len);
            }
            pending.copy_within(rest..pending_len, 0);
            pending_len -= rest;
            continue;
        }

        if component.len() > 255 {
            return Err(TransferError::NameTooLong);
        }

        let add_slash = current_len > 1;
        if current_len + add_slash as usize + component.len() > FS_PATH_MAX {
            return Err(TransferError::NameTooLong);
        }
        if add_slash {
            current[current_len] = b'/';
            current_len += 1;
        }
        current[current_len..current_len + component.len()]
            .copy_from_slice(component);
        current_len += component.len();

        let candidate = location
            .with_path(&current[..current_len])
            .ok_or(TransferError::NameTooLong)?;
        let candidate_meta = match metadata(&candidate) {
            Ok(meta) => meta,
            Err(TransferError::NotFound) => {
                if has_more {
                    return Err(TransferError::NotFound);
                }
                return Ok(candidate);
            }
            Err(error) => return Err(error),
        };

        if candidate_meta.is_symlink() && (has_more || follow_final) {
            if links >= MAX_SYMLINKS {
                return Err(TransferError::Loop);
            }
            links += 1;

            let mut target = [0u8; FS_PATH_MAX];
            let target_len = read_link_raw(&candidate, &mut target)?;
            if target_len == 0 {
                return Err(TransferError::NotFound);
            }

            let remaining_len = pending_len - rest;
            let mut next = [0u8; FS_PATH_MAX * 2];
            let mut next_len = 0usize;

            if target[..target_len].starts_with(b"/") {
                current[0] = b'/';
                current_len = 1;
            } else {
                pop_component(&mut current, &mut current_len);
            }

            if target_len + 1 + remaining_len > next.len() {
                return Err(TransferError::NameTooLong);
            }
            next[..target_len].copy_from_slice(&target[..target_len]);
            next_len += target_len;

            if remaining_len > 0 {
                if next[next_len - 1] != b'/' {
                    next[next_len] = b'/';
                    next_len += 1;
                }
                let tail = &pending[rest..pending_len];
                next[next_len..next_len + tail.len()].copy_from_slice(tail);
                next_len += tail.len();
            }

            pending[..next_len].copy_from_slice(&next[..next_len]);
            pending_len = next_len;
            continue;
        }

        if has_more && !candidate_meta.is_directory() {
            return Err(TransferError::NotFile);
        }

        if !has_more {
            return Ok(candidate);
        }

        pending.copy_within(rest..pending_len, 0);
        pending_len -= rest;
    }
}

/// Одна запись каталога для `getdents64`.
#[derive(Clone, Copy)]
pub struct DirectoryEntry {
    pub ino: u64,
    /// Тип в кодировке `readdir`: 4 — каталог, 8 — обычный файл,
    /// 10 — символическая ссылка, 0 — неизвестно.
    pub file_type: u8,
    pub name: [u8; 255],
    pub name_len: usize,
}

impl DirectoryEntry {
    pub const fn empty() -> Self {
        Self {
            ino: 0,
            file_type: 0,
            name: [0; 255],
            name_len: 0,
        }
    }
}

fn device_key(location: &FileLocation) -> u64 {
    ((location.device as u64) << 32) | location.start_lba as u64
}

fn exfat_inode_for_path(path: &[u8]) -> u64 {
    if path == b"/" || path.is_empty() {
        return 1;
    }

    let mut hash = HASH_OFFSET;

    for &byte in path {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(HASH_PRIME);
    }

    hash | 1
}

/// Возвращает метаданные файла или каталога.
pub fn metadata(location: &FileLocation) -> Result<Metadata, TransferError> {
    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;
            let entry = exfat::fs::resolve(
                &device,
                &volume,
                location.path(),
            )
            .map_err(map_exfat_error)?;
            let directory = entry.is_directory();
            let size = if directory { 0 } else { entry.content_length() };

            Ok(Metadata {
                ino: exfat_inode_for_path(location.path()),
                dev: device_key(location),
                mode: if directory { 0o040755 } else { 0o100644 },
                nlink: if directory { 2 } else { 1 },
                uid: 0,
                gid: 0,
                size,
                blocks: (size + 511) / 512,
                atime: 0,
                atime_nsec: 0,
                mtime: 0,
                mtime_nsec: 0,
                ctime: 0,
                ctime_nsec: 0,
            })
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_read(&device, location)?;
            let inode_number =
                ext4_inode_for_path(&filesystem, location.path())?;
            let inode = filesystem
                .read_inode(inode_number)
                .map_err(map_ext4_error)?;
            let size = if inode.is_directory { 0 } else { inode.size };

            Ok(Metadata {
                ino: inode.number as u64,
                dev: device_key(location),
                mode: inode.mode as u32,
                nlink: inode.links as u32,
                uid: inode.uid,
                gid: inode.gid,
                size,
                blocks: (inode.size + 511) / 512,
                atime: inode.atime,
                atime_nsec: inode.atime_nsec,
                mtime: inode.mtime,
                mtime_nsec: inode.mtime_nsec,
                ctime: inode.ctime,
                ctime_nsec: inode.ctime_nsec,
            })
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Читает запись каталога по индексу. Возвращает `Ok(None)`, если
/// индекс вышел за конец каталога.
pub fn read_directory_entry(
    location: &FileLocation,
    index: usize,
) -> Result<Option<DirectoryEntry>, TransferError> {
    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;
            let directory = exfat::fs::resolve(
                &device,
                &volume,
                location.path(),
            )
            .map_err(map_exfat_error)?;

            if !directory.is_directory() {
                return Err(TransferError::NotFile);
            }

            if index < 2 {
                let mut entry = DirectoryEntry::empty();
                entry.file_type = 4;
                entry.name[0] = b'.';

                if index == 0 {
                    entry.ino = exfat_inode_for_path(location.path());
                    entry.name_len = 1;
                } else {
                    entry.name_len = 2;
                    entry.name[1] = b'.';
                }

                return Ok(Some(entry));
            }

            let mut cursor = exfat::fs::DirCursor::new(
                &volume,
                &device,
                directory.first_cluster,
                directory.contiguous,
                directory.data_length,
            );
            let mut position = 2usize;

            while let Some(entry) = cursor.next_entry().map_err(map_exfat_error)? {
                if position == index {
                    let mut output = DirectoryEntry::empty();
                    let name_len = entry.name_len.min(255);
                    output.name[..name_len]
                        .copy_from_slice(&entry.name[..name_len]);
                    output.name_len = name_len;
                    output.ino = exfat_inode_for_path(&entry.name[..name_len]);
                    output.file_type =
                        if entry.is_directory() { 4 } else { 8 };
                    return Ok(Some(output));
                }

                position += 1;
            }

            Ok(None)
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_read(&device, location)?;
            let inode_number =
                ext4_inode_for_path(&filesystem, location.path())?;
            let inode = filesystem
                .read_inode(inode_number)
                .map_err(map_ext4_error)?;

            if !inode.is_directory {
                return Err(TransferError::NotFile);
            }

            let mut position = 0usize;
            let mut found = None;

            filesystem
                .for_each_directory_entry(
                    inode_number,
                    |entry_inode, name, file_type| {
                        if position == index {
                            let mut output = DirectoryEntry::empty();
                            let name_len = name.len().min(255);
                            output.name[..name_len]
                                .copy_from_slice(&name[..name_len]);
                            output.name_len = name_len;
                            output.ino = entry_inode as u64;
                            // ext4 хранит собственные типы (1/2/7), а
                            // getdents64 ожидает DT_REG/DT_DIR/DT_LNK.
                            output.file_type = match file_type {
                                1 => 8,
                                2 => 4,
                                7 => 10,
                                _ => 0,
                            };
                            found = Some(output);
                            false
                        } else {
                            position += 1;
                            true
                        }
                    },
                )
                .map_err(map_ext4_error)?;

            Ok(found)
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Создаёт каталог. Права применяются после создания на ext4.
pub fn make_directory(
    location: &FileLocation,
    mode: u32,
) -> Result<(), TransferError> {
    match metadata(location) {
        Ok(_) => return Err(TransferError::AlreadyExists),
        Err(TransferError::NotFound) => {}
        Err(error) => return Err(error),
    }

    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;
            exfat::fs::make_directory(
                &device,
                &volume,
                location.path(),
                crate::rtc::timestamp(),
            )
            .map_err(map_exfat_error)
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;
            filesystem
                .mkdir_path(location.path())
                .map_err(map_ext4_error)?;

            let permissions = (mode & 0o7777) as u16;

            if permissions != 0o755 {
                filesystem
                    .set_mode_path(location.path(), permissions)
                    .map_err(map_ext4_error)?;
            }

            let _ = crate::block::flush(location.device);
            Ok(())
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Удаляет обычный файл (`unlink`).
pub fn unlink(location: &FileLocation) -> Result<(), TransferError> {
    match metadata(location) {
        Ok(metadata) if metadata.is_directory() => {
            return Err(TransferError::IsDirectory);
        }
        Ok(_) => {}
        Err(error) => return Err(error),
    }

    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;
            exfat::fs::remove_file(&device, &volume, location.path())
                .map_err(map_exfat_error)
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;
            filesystem
                .remove_file_path(location.path())
                .map_err(map_ext4_error)?;
            let _ = crate::block::flush(location.device);
            Ok(())
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Удаляет пустой каталог (`rmdir`).
pub fn remove_directory(
    location: &FileLocation,
) -> Result<(), TransferError> {
    match metadata(location) {
        Ok(metadata) if !metadata.is_directory() => {
            return Err(TransferError::NotFile);
        }
        Ok(_) => {}
        Err(error) => return Err(error),
    }

    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;
            exfat::fs::remove_directory(&device, &volume, location.path())
                .map_err(map_exfat_error)
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;
            filesystem
                .remove_directory_path(location.path())
                .map_err(map_ext4_error)?;
            let _ = crate::block::flush(location.device);
            Ok(())
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Меняет права доступа (`chmod`). exFAT не хранит POSIX-права.
pub fn set_mode(
    location: &FileLocation,
    mode: u32,
) -> Result<(), TransferError> {
    match location.kind {
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;
            filesystem
                .set_mode_path(location.path(), (mode & 0o7777) as u16)
                .map_err(map_ext4_error)?;
            let _ = crate::block::flush(location.device);
            Ok(())
        }
        FsKind::Exfat => Err(TransferError::Unsupported),
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Меняет владельца и группу (`chown`/`fchown`). exFAT не хранит
/// POSIX-владельцев.
pub fn set_owner(
    location: &FileLocation,
    uid: u32,
    gid: u32,
) -> Result<(), TransferError> {
    match location.kind {
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;
            filesystem
                .set_owner_path(location.path(), uid, gid)
                .map_err(map_ext4_error)?;
            let _ = crate::block::flush(location.device);
            Ok(())
        }
        FsKind::Exfat => Err(TransferError::Unsupported),
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Меняет времена доступа и изменения (`utime`/`utimes`/`utimensat`).
/// exFAT пока не хранит POSIX-времена в метаданных ядра.
pub fn set_times(
    location: &FileLocation,
    atime: Option<FileTime>,
    mtime: Option<FileTime>,
    ctime: FileTime,
) -> Result<(), TransferError> {
    match location.kind {
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;
            filesystem
                .set_times_path(location.path(), atime, mtime, ctime)
                .map_err(map_ext4_error)?;
            let _ = crate::block::flush(location.device);
            Ok(())
        }
        FsKind::Exfat => Err(TransferError::Unsupported),
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Создаёт символическую ссылку (`symlink`).
pub fn make_symlink(
    target: &[u8],
    location: &FileLocation,
) -> Result<(), TransferError> {
    match location.kind {
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;
            filesystem
                .symlink_path(target, location.path())
                .map_err(map_ext4_error)?;
            let _ = crate::block::flush(location.device);
            Ok(())
        }
        FsKind::Exfat => Err(TransferError::Unsupported),
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Читает цель символической ссылки (`readlink`).
pub fn read_link(
    location: &FileLocation,
    output: &mut [u8],
) -> Result<usize, TransferError> {
    read_link_raw(location, output)
}

/// Создаёт жёсткую ссылку (`link`).
pub fn hard_link(
    existing: &FileLocation,
    new_location: &FileLocation,
) -> Result<(), TransferError> {
    if !same_filesystem(existing, new_location) {
        return Err(TransferError::CrossDevice);
    }

    match new_location.kind {
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(new_location.device);
            let filesystem = ext4_mount_write(&device, new_location)?;
            filesystem
                .link_path(existing.path(), new_location.path())
                .map_err(map_ext4_error)?;
            let _ = crate::block::flush(new_location.device);
            Ok(())
        }
        FsKind::Exfat => Err(TransferError::Unsupported),
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Переименовывает файл, каталог или ссылку (`rename`).
pub fn rename(
    old_location: &FileLocation,
    new_location: &FileLocation,
) -> Result<(), TransferError> {
    if !same_filesystem(old_location, new_location) {
        return Err(TransferError::CrossDevice);
    }

    match new_location.kind {
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(new_location.device);
            let filesystem = ext4_mount_write(&device, new_location)?;
            filesystem
                .rename_path(old_location.path(), new_location.path())
                .map_err(map_ext4_error)?;
            let _ = crate::block::flush(new_location.device);
            Ok(())
        }
        FsKind::Exfat => Err(TransferError::Unsupported),
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

fn same_filesystem(first: &FileLocation, second: &FileLocation) -> bool {
    first.kind == second.kind
        && first.device == second.device
        && first.start_lba == second.start_lba
        && first.sectors == second.sectors
}

fn map_exfat_error(error: FsError) -> TransferError {
    match error {
        FsError::PathNotFound | FsError::NotADirectory => {
            TransferError::NotFound
        }
        FsError::NotAFile => TransferError::NotFile,
        FsError::NoSpace => TransferError::NoSpace,
        FsError::InvalidName => TransferError::InvalidName,
        FsError::Io(_) => TransferError::Io,
        FsError::NotExfat => TransferError::NotExfat,
        FsError::UnsupportedSectorSize => TransferError::UnsupportedSectorSize,
        FsError::BadGeometry => TransferError::CorruptedGeometry,
        FsError::ClusterOutOfRange => TransferError::ClusterOutOfRange,
        FsError::FatOutOfRange => TransferError::FatOutOfRange,
        FsError::TruncatedChain => TransferError::BrokenChain,
        FsError::AlreadyExists => TransferError::AlreadyExists,
        FsError::DirectoryNotEmpty => TransferError::DirectoryNotEmpty,
        FsError::PartitionNotFound => TransferError::PartitionNotFound,
    }
}

fn map_ext4_error(error: crate::fs::ext4::Ext4Error) -> TransferError {
    use crate::fs::ext4::Ext4Error;

    match error {
        Ext4Error::NoSpace => TransferError::NoSpace,
        Ext4Error::ReadOnly => TransferError::ReadOnly,
        Ext4Error::UnsafeWrite => TransferError::UnsafeWrite,
        Ext4Error::UnsupportedFeature => TransferError::Unsupported,
        Ext4Error::OutOfBounds => TransferError::NotFound,
        Ext4Error::Io => TransferError::Io,
        Ext4Error::UnsupportedBlockSize => TransferError::UnsupportedBlockSize,
        Ext4Error::InvalidSuperblock => TransferError::InvalidSuperblock,
        Ext4Error::NotEmpty => TransferError::DirectoryNotEmpty,
        _ => TransferError::Fs,
    }
}

fn print_ext4_error(row: usize, error: crate::fs::ext4::Ext4Error) -> usize {
    use crate::fs::ext4::Ext4Error;

    let message: &[u8] = match error {
        Ext4Error::ReadOnly => b"filesystem is read-only",
        Ext4Error::UnsafeWrite => b"write disabled: unsafe filesystem features",
        Ext4Error::NoSpace => b"filesystem: no free space",
        Ext4Error::UnsupportedFeature => b"filesystem: operation not supported",
        Ext4Error::InvalidGeometry => b"filesystem: invalid path or inode",
        _ => b"filesystem operation failed",
    };

    crate::vga::print_at(row, 0, message);
    1
}

fn exfat_mount(location: &FileLocation) -> Result<exfat::fs::Volume, TransferError> {
    exfat::fs::mount_at(
        &exfat::AtaDevice::new(location.device),
        location.start_lba,
    )
    .map_err(map_exfat_error)
}

fn ext4_mount_read<'a>(
    device: &'a crate::fs::ext4::AtaDevice,
    location: &FileLocation,
) -> Result<crate::fs::ext4::Ext4<'a, crate::fs::ext4::AtaDevice>, TransferError> {
    crate::fs::ext4::Ext4::mount(
        device,
        location.start_lba,
        location.sectors,
    )
    .map_err(map_ext4_error)
}

fn ext4_mount_write<'a>(
    device: &'a crate::fs::ext4::AtaDevice,
    location: &FileLocation,
) -> Result<crate::fs::ext4::Ext4<'a, crate::fs::ext4::AtaDevice>, TransferError> {
    crate::fs::ext4::Ext4::mount_read_write(
        device,
        location.start_lba,
        location.sectors,
    )
    .map_err(map_ext4_error)
}

fn ext4_inode_for_path(
    filesystem: &crate::fs::ext4::Ext4<'_, crate::fs::ext4::AtaDevice>,
    path: &[u8],
) -> Result<u32, TransferError> {
    filesystem
        .find_inode_path(path)
        .map_err(map_ext4_error)?
        .ok_or(TransferError::NotFound)
}

/// Возвращает размер обычного файла и проверяет, что это не каталог.
pub fn file_size(location: &FileLocation) -> Result<u64, TransferError> {
    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;
            let entry = exfat::fs::resolve(
                &device,
                &volume,
                location.path(),
            )
            .map_err(map_exfat_error)?;

            if entry.is_directory() {
                return Err(TransferError::IsDirectory);
            }

            Ok(entry.content_length())
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_read(&device, location)?;
            let inode_number =
                ext4_inode_for_path(&filesystem, location.path())?;
            let inode = filesystem
                .read_inode(inode_number)
                .map_err(map_ext4_error)?;

            if inode.is_directory {
                return Err(TransferError::IsDirectory);
            }

            if inode.mode & 0xF000 != 0x8000 {
                return Err(TransferError::NotFile);
            }

            Ok(inode.size)
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

fn stream_file<F>(
    location: &FileLocation,
    mut sink: F,
) -> Result<u64, TransferError>
where
    F: FnMut(&[u8]) -> bool,
{
    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;
            let entry = exfat::fs::resolve(
                &device,
                &volume,
                location.path(),
            )
            .map_err(map_exfat_error)?;

            if entry.is_directory() {
                return Err(TransferError::IsDirectory);
            }

            let mut total = 0u64;

            exfat::fs::read_file(
                &device,
                &volume,
                &entry,
                |chunk| {
                    total += chunk.len() as u64;
                    sink(chunk)
                },
            )
            .map_err(map_exfat_error)?;

            Ok(total)
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_read(&device, location)?;
            let inode_number =
                ext4_inode_for_path(&filesystem, location.path())?;
            let inode = filesystem
                .read_inode(inode_number)
                .map_err(map_ext4_error)?;

            if inode.is_directory {
                return Err(TransferError::IsDirectory);
            }

            if inode.mode & 0xF000 != 0x8000 {
                return Err(TransferError::NotFile);
            }

            let mut offset = 0u64;
            let mut buffer = [0u8; 512];

            while offset < inode.size {
                let count = filesystem
                    .read_file(inode_number, offset, &mut buffer)
                    .map_err(map_ext4_error)?;

                if count == 0 {
                    break;
                }

                if !sink(&buffer[..count]) {
                    break;
                }

                offset += count as u64;
            }

            Ok(offset)
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Читает файл целиком в буфер. Если файл больше буфера — `TooLarge`.
pub fn read_file(
    location: &FileLocation,
    output: &mut [u8],
) -> Result<usize, TransferError> {
    let size = file_size(location)?;

    if size > output.len() as u64 {
        return Err(TransferError::TooLarge);
    }

    let mut written = 0usize;

    let total = stream_file(location, |chunk| {
        if written + chunk.len() > output.len() {
            return false;
        }

        output[written..written + chunk.len()].copy_from_slice(chunk);
        written += chunk.len();
        true
    })?;

    if total != size || written as u64 != size {
        return Err(TransferError::ReadFailed);
    }

    Ok(written)
}

/// Записывает файл целиком, создавая его при необходимости.
pub fn write_file(
    location: &FileLocation,
    data: &[u8],
) -> Result<(), TransferError> {
    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;

            exfat::fs::write_file(
                &device,
                &volume,
                location.path(),
                data,
                crate::rtc::timestamp(),
            )
            .map_err(map_exfat_error)
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;

            match filesystem.write_file_path(location.path(), data) {
                Ok(_) => {
                    let _ = crate::block::flush(location.device);
                    Ok(())
                }
                Err(crate::fs::ext4::Ext4Error::InvalidGeometry) => {
                    Err(TransferError::IsDirectory)
                }
                Err(error) => Err(map_ext4_error(error)),
            }
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Меняет размер файла до `size` байт.
///
/// Для ext4 размер меняется непосредственно в inode без чтения файла в
/// память; для exFAT файл перезаписывается (в пределах ограничения
/// временного буфера).
pub fn truncate_file(
    location: &FileLocation,
    size: u64,
) -> Result<(), TransferError> {
    match location.kind {
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;

            match filesystem.truncate_file_path(location.path(), size) {
                Ok(()) => {
                    let _ = crate::block::flush(location.device);
                    Ok(())
                }
                Err(crate::fs::ext4::Ext4Error::InvalidGeometry) => {
                    Err(TransferError::IsDirectory)
                }
                Err(error) => Err(map_ext4_error(error)),
            }
        }
        FsKind::Exfat => {
            const EXFAT_TRUNCATE_LIMIT: u64 = 512 * 1024;
            if size > EXFAT_TRUNCATE_LIMIT {
                return Err(TransferError::TooLarge);
            }

            let old_size = file_size(location)?;
            let mark = crate::arena::mark();
            let result = (|| {
                let size_usize = size as usize;
                let buffer: &mut [u8] = if size_usize == 0 {
                    &mut []
                } else {
                    match crate::arena::allocate(size_usize, 16) {
                        Some(buffer) => buffer,
                        None => return Err(TransferError::TooLarge),
                    }
                };

                if size_usize > 0 {
                    let read_len = core::cmp::min(old_size, size) as usize;
                    if read_len > 0 {
                        let got = read_file_at(
                            location,
                            0,
                            &mut buffer[..read_len],
                        )?;
                        if got != read_len {
                            return Err(TransferError::ReadFailed);
                        }
                    }
                    buffer[read_len..].fill(0);
                }

                let device = exfat::AtaDevice::new(location.device);
                let volume = exfat_mount(location)?;
                exfat::fs::write_file(
                    &device,
                    &volume,
                    location.path(),
                    buffer,
                    crate::rtc::timestamp(),
                )
                .map_err(map_exfat_error)
            })();
            crate::arena::release(mark);
            result
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

/// Удаляет файл (используется командой `mv`).
pub fn remove_file(location: &FileLocation) -> Result<(), TransferError> {
    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;

            exfat::fs::remove_file(
                &device,
                &volume,
                location.path(),
            )
            .map_err(map_exfat_error)
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_write(&device, location)?;

            filesystem
                .remove_file_path(location.path())
                .map_err(map_ext4_error)?;
            let _ = crate::block::flush(location.device);
            Ok(())
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}

const HASH_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const HASH_PRIME: u64 = 0x0000_0100_0000_01b3;

fn hash_update(hash: &mut u64, data: &[u8]) {
    for &byte in data {
        *hash ^= byte as u64;
        *hash = hash.wrapping_mul(HASH_PRIME);
    }
}

fn verify_destination(
    location: &FileLocation,
    expected_size: u64,
    expected_hash: u64,
) -> Result<(), TransferError> {
    if file_size(location)? != expected_size {
        return Err(TransferError::VerifyFailed);
    }

    let mut hash = HASH_OFFSET;
    let total = stream_file(location, |chunk| {
        hash_update(&mut hash, chunk);
        true
    })?;

    if total != expected_size || hash != expected_hash {
        return Err(TransferError::VerifyFailed);
    }

    Ok(())
}

/// Копирует файл между любыми поддерживаемыми файловыми системами.
///
/// После записи содержимое назначения читается заново и сверяется
/// по размеру и контрольной сумме.
pub fn copy_file(
    source: &FileLocation,
    destination: &FileLocation,
    buffer: &mut [u8],
) -> Result<u64, TransferError> {
    let size = read_file(source, buffer)?;
    let mut hash = HASH_OFFSET;
    hash_update(&mut hash, &buffer[..size]);

    write_file(destination, &buffer[..size])?;
    verify_destination(destination, size as u64, hash)?;

    Ok(size as u64)
}

/// Перемещает файл: копирование, проверка, затем удаление оригинала.
pub fn move_file(
    source: &FileLocation,
    destination: &FileLocation,
    buffer: &mut [u8],
) -> Result<u64, TransferError> {
    let size = copy_file(source, destination, buffer)?;

    if let Err(error) = remove_file(source) {
        // Копия уже проверена и существует, поэтому исходник можно
        // оставить: данные не потеряны.
        return Err(error);
    }

    Ok(size)
}


/// Общий интерфейс файловых систем Perfix.
pub trait FileSystem {
    fn space_info(&self) -> Result<(u64, u64), FsError>;

    fn print_volume_info(&self, row: usize) -> usize;
    fn print_boot_sector(&self, row: usize) -> usize;

    fn shell_list(&self, path: &[u8], row: usize) -> usize;
    fn shell_cat(&self, path: &[u8], row: usize) -> usize;
    fn shell_write(&self, path: &[u8], text: &[u8], row: usize) -> usize;
    fn shell_remove(&self, path: &[u8], row: usize) -> usize;
    fn shell_mkdir(&self, path: &[u8], row: usize) -> usize;
    fn shell_rmdir(&self, path: &[u8], row: usize) -> usize;

    fn shell_listpart(&self, row: usize) -> usize;
    fn shell_setup(&self, index: usize) -> usize;

    fn select_partition(&self, index: usize)
        -> Result<PartitionInfo, FsError>;

    fn path_is_directory(&self, path: &[u8]) -> Result<bool, FsError>;
}
/// Ошибка операций навигации по файловым системам.
pub type DirectoryError = &'static [u8];
/// Общий интерфейс для навигации и чтения каталогов.
pub trait DirectoryFileSystem {
    fn shell_list(&self, path: &[u8], row: usize) -> usize;

    fn shell_cat(&self, path: &[u8], row: usize) -> usize;

    fn shell_write(&self, path: &[u8], text: &[u8], row: usize) -> usize;

    fn shell_remove(&self, path: &[u8], row: usize) -> usize;

    fn shell_mkdir(&self, path: &[u8], row: usize) -> usize;

    fn shell_rmdir(&self, path: &[u8], row: usize) -> usize;

    fn path_is_directory(&self, path: &[u8]) -> Result<bool, DirectoryError>;
}

/// Адаптер каталогов exFAT.
pub struct ExfatDirectoryFileSystem;

impl DirectoryFileSystem for ExfatDirectoryFileSystem {
    fn shell_list(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_list(path, row)
    }
    fn path_is_directory(&self, path: &[u8]) -> Result<bool, DirectoryError> {
        exfat::path_is_directory(path).map_err(|error| error.message())
    }
    fn shell_cat(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_cat(path, row)
    }

    fn shell_write(&self, path: &[u8], text: &[u8], row: usize) -> usize {
        let _ = (path, text);
        crate::vga::print_at(row, 0, b"Use exFAT write handler");
        1
    }

    fn shell_remove(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_remove(path, row)
    }

    fn shell_mkdir(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_mkdir(path, row)
    }

    fn shell_rmdir(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_rmdir(path, row)
    }
}

/// Адаптер каталогов ext4.
pub struct Ext4DirectoryFileSystem;

impl DirectoryFileSystem for Ext4DirectoryFileSystem {
        fn shell_list(&self, path: &[u8], row: usize) -> usize {
        let default_path: &[u8] = b"/";
        let path = if path.is_empty() {
            default_path
        } else {
            path
        };

        if !matches!(
            crate::disk::selected_kind(),
            crate::disk::FsKind::Ext4
        ) {
            crate::vga::print_at(row, 0, b"Selected partition is not ext4");
            return 1;
        }

        let device = crate::fs::ext4::AtaDevice::selected();
        let ext4 = match crate::fs::ext4::Ext4::mount(
            &device,
            crate::disk::selected_lba(),
            crate::disk::selected_sectors(),
        ) {
            Ok(fs) => fs,
            Err(_) => {
                crate::vga::print_at(row, 0, b"ext4 mount failed");
                return 1;
            }
        };

        let mut current_inode = 2u32;

        for component in path.split(|&byte| byte == b'/') {
            if component.is_empty() || component == b"." {
                continue;
            }

            current_inode = match ext4.find_directory_entry(
                current_inode,
                component,
            ) {
                Ok(Some(inode)) => inode,
                Ok(None) => {
                    crate::vga::print_at(row, 0, b"Path not found");
                    return 1;
                }
                Err(_) => {
                    crate::vga::print_at(row, 0, b"ext4 path lookup failed");
                    return 1;
                }
            };
        }

        let directory = match ext4.read_inode(current_inode) {
            Ok(inode) => inode,
            Err(_) => {
                crate::vga::print_at(row, 0, b"ext4 inode read failed");
                return 1;
            }
        };

        if !directory.is_directory {
            crate::vga::print_at(row, 0, b"Not a directory");
            return 1;
        }

        let mut header = [b' '; 80];
        let prefix = b"Directory: ";
        let path_len = path.len().min(header.len() - prefix.len());

        header[..prefix.len()].copy_from_slice(prefix);
        header[prefix.len()..prefix.len() + path_len]
            .copy_from_slice(&path[..path_len]);

        crate::vga::print_at(row, 0, &header);

        let mut line = 1usize;
        let mut entries = 0usize;

        let result = ext4.for_each_directory_entry(
            current_inode,
            |inode, name, file_type| {
                if name == b"." || name == b".." {
                    return true;
                }

                if line >= 40 || row + line >= crate::vga::height() - 1 {
                    crate::vga::print_at(
                        row + line,
                        0,
                        b"More entries...",
                    );
                    line += 1;
                    return false;
                }

                let label: &[u8] = match file_type {
                    2 => b"DIR ",
                    7 => b"LINK",
                    1 => b"FILE",
                    _ => b"????",
                };

                crate::vga::print_at(row + line, 0, label);

                let name_len = name.len().min(76);
                crate::vga::print_at(row + line, 5, &name[..name_len]);

                let _ = inode;

                line += 1;
                entries += 1;
                true
            },
        );

        if result.is_err() {
            crate::vga::print_at(
                row + line,
                0,
                b"ext4 directory read failed",
            );
            line += 1;
        } else if entries == 0 {
            crate::vga::print_at(row + 1, 0, b"Empty directory");
            line = 2;
        }

        line
    }

    fn shell_cat(&self, path: &[u8], row: usize) -> usize {
        use crate::fs::ext4::{AtaDevice, Ext4};

        if path.is_empty() {
            crate::vga::print_at(row, 0, b"Usage: cat <file>");
            return 1;
        }

        let device = AtaDevice::selected();
        let ext4 = match Ext4::mount(
            &device,
            crate::disk::selected_lba(),
            crate::disk::selected_sectors(),
        ) {
            Ok(fs) => fs,
            Err(_) => {
                crate::vga::print_at(row, 0, b"ext4 mount failed");
                return 1;
            }
        };

        let mut current_inode = 2u32;

        for component in path.split(|&byte| byte == b'/') {
            if component.is_empty() || component == b"." {
                continue;
            }

            current_inode = match ext4.find_directory_entry(
                current_inode,
                component,
            ) {
                Ok(Some(inode)) => inode,
                Ok(None) => {
                    crate::vga::print_at(row, 0, b"Path not found");
                    return 1;
                }
                Err(_) => {
                    crate::vga::print_at(row, 0, b"ext4 path lookup failed");
                    return 1;
                }
            };
        }

        let inode = match ext4.read_inode(current_inode) {
            Ok(inode) => inode,
            Err(_) => {
                crate::vga::print_at(row, 0, b"ext4 inode read failed");
                return 1;
            }
        };

        if inode.is_directory {
            crate::vga::print_at(row, 0, b"Is a directory");
            return 1;
        }

        if inode.mode & 0xF000 != 0x8000 {
            crate::vga::print_at(row, 0, b"Not a regular file");
            return 1;
        }

        let mut header = [b' '; 80];
        let prefix = b"File: ";
        let path_len = path.len().min(header.len() - prefix.len() - 4);

        header[..prefix.len()].copy_from_slice(prefix);
        header[prefix.len()..prefix.len() + path_len]
            .copy_from_slice(&path[..path_len]);

        let size_start = prefix.len() + path_len;
        header[size_start] = b' ';
        header[size_start + 1] = b'(';

        let mut digits = [0u8; 20];
        let mut value = inode.size;
        let mut digits_len = 0usize;

        if value == 0 {
            digits[0] = b'0';
            digits_len = 1;
        } else {
            while value > 0 && digits_len < digits.len() {
                digits[digits_len] = b'0' + (value % 10) as u8;
                value /= 10;
                digits_len += 1;
            }
        }

        for index in 0..digits_len {
            header[size_start + 2 + index] =
                digits[digits_len - 1 - index];
        }

        let end = size_start + 2 + digits_len;
        header[end] = b' ';
        header[end + 1] = b'B';
        header[end + 2] = b')';

        crate::vga::print_at(row, 0, &header[..end + 3]);

        if inode.size == 0 {
            crate::vga::print_at(row + 1, 0, b"Empty file");
            return 2;
        }

        let last_row = row + CAT_LINES - 1;
        let mut text_row = row + 1;
        let mut col = 0usize;
        let mut truncated = false;
        let mut decoder = crate::utf8::Decoder::new();
        let mut buffer = [0u8; 512];
        let mut offset = 0u64;

        while offset < inode.size {
            let count = match ext4.read_file(
                current_inode,
                offset,
                &mut buffer,
            ) {
                Ok(count) => count,
                Err(_) => {
                    crate::vga::print_at(
                        text_row.min(last_row),
                        0,
                        b"ext4 file read failed",
                    );
                    return CAT_LINES;
                }
            };

            if count == 0 {
                break;
            }

            for &byte in &buffer[..count] {
                let mut decoded = [0u8; 4];
                let decoded_len = decoder.feed(
                    byte,
                    &mut decoded,
                    crate::fs::exfat::fs::utf16_to_cp866,
                );

                for &code in &decoded[..decoded_len] {
                    if code == b'\r' {
                        continue;
                    }

                    if code == b'\n' {
                        text_row += 1;
                        col = 0;

                        if text_row > last_row {
                            truncated = true;
                            break;
                        }

                        continue;
                    }

                    if col >= 80 {
                        text_row += 1;
                        col = 0;

                        if text_row > last_row {
                            truncated = true;
                            break;
                        }
                    }

                    let display = if code == b'\t' {
                        b' '
                    } else if code >= 0x20 && code != 0x7f {
                        code
                    } else {
                        b'.'
                    };

                    crate::vga::print_at(text_row, col, &[display]);
                    col += 1;
                }

                if truncated {
                    break;
                }
            }

            if truncated {
                break;
            }

            offset += count as u64;
        }

        if truncated {
            return CAT_LINES;
        }

        (text_row - row) + 1
    }

    fn path_is_directory(&self, path: &[u8]) -> Result<bool, DirectoryError> {
        if !matches!(crate::disk::selected_kind(), crate::disk::FsKind::Ext4) {
            return Err(b"selected partition is not ext4");
        }

        let device = crate::fs::ext4::AtaDevice::selected();
        let ext4 = crate::fs::ext4::Ext4::mount(
            &device,
            crate::disk::selected_lba(),
            crate::disk::selected_sectors(),
        )
        .map_err(|_| b"ext4 mount failed" as DirectoryError)?;

        let mut current_inode = 2u32;

        for component in path.split(|&byte| byte == b'/') {
            if component.is_empty() || component == b"." {
                continue;
            }

            current_inode = ext4
                .find_directory_entry(current_inode, component)
                .map_err(|_| b"ext4 directory read failed" as DirectoryError)?
                .ok_or(b"path not found" as DirectoryError)?;
        }

        let inode = ext4
            .read_inode(current_inode)
            .map_err(|_| b"ext4 inode read failed" as DirectoryError)?;

        Ok(inode.is_directory)
    }


    fn shell_write(&self, path: &[u8], text: &[u8], row: usize) -> usize {
        use crate::fs::ext4::{AtaDevice, Ext4, Ext4Error};

        if path.is_empty() {
            crate::vga::print_at(row, 0, b"Usage: write <file> <text>");
            return 1;
        }

        let mut utf8 = [0u8; 768];
        let text_len = crate::fs::exfat::cp866_to_utf8(text, &mut utf8);

        if text_len != text.len() {
            // UTF-8 может занимать больше места, чем CP866.
            // Проверяем, не переполнился ли буфер.
            if text_len == utf8.len() {
                crate::vga::print_at(row, 0, b"Text too long");
                return 1;
            }
        }

        let device = AtaDevice::selected();
        let ext4 = match Ext4::mount_read_write(
            &device,
            crate::disk::selected_lba(),
            crate::disk::selected_sectors(),
        ) {
            Ok(fs) => fs,
            Err(Ext4Error::UnsafeWrite) => {
                crate::vga::print_at(
                    row,
                    0,
                    b"ext4 write disabled: unsafe features",
                );
                return 1;
            }
            Err(Ext4Error::ReadOnly) => {
                crate::vga::print_at(row, 0, b"ext4 is read-only");
                return 1;
            }
            Err(_) => {
                crate::vga::print_at(row, 0, b"ext4 mount failed");
                return 1;
            }
        };

        match ext4.write_file_path(path, &utf8[..text_len]) {
            Ok(_) => {
                let _ = crate::block::flush(crate::disk::selected_device());
                crate::vga::print_at(row, 0, b"File written successfully");
                1
            }
            Err(Ext4Error::ReadOnly) => {
                crate::vga::print_at(row, 0, b"ext4 is read-only");
                1
            }
            Err(Ext4Error::NoSpace) => {
                crate::vga::print_at(row, 0, b"ext4: no free space");
                1
            }
            Err(Ext4Error::UnsupportedFeature) => {
                crate::vga::print_at(
                    row,
                    0,
                    b"ext4: operation not supported",
                );
                1
            }
            _ => {
                crate::vga::print_at(row, 0, b"ext4 write failed");
                1
            }
        }
    }

    fn shell_remove(&self, path: &[u8], row: usize) -> usize {
        use crate::fs::ext4::{AtaDevice, Ext4, Ext4Error};

        if path.is_empty() {
            crate::vga::print_at(row, 0, b"Usage: rm <file>");
            return 1;
        }

        let device = AtaDevice::selected();
        let ext4 = match Ext4::mount_read_write(
            &device,
            crate::disk::selected_lba(),
            crate::disk::selected_sectors(),
        ) {
            Ok(fs) => fs,
            Err(Ext4Error::UnsafeWrite) => {
                crate::vga::print_at(
                    row,
                    0,
                    b"ext4 write disabled: unsafe features",
                );
                return 1;
            }
            Err(Ext4Error::ReadOnly) => {
                crate::vga::print_at(row, 0, b"ext4 is read-only");
                return 1;
            }
            Err(_) => {
                crate::vga::print_at(row, 0, b"ext4 mount failed");
                return 1;
            }
        };

        match ext4.remove_file_path(path) {
            Ok(()) => {
                let _ = crate::block::flush(crate::disk::selected_device());
                crate::vga::print_at(row, 0, b"File removed successfully");
                1
            }
            Err(Ext4Error::OutOfBounds) => {
                crate::vga::print_at(row, 0, b"Path not found");
                1
            }
            Err(Ext4Error::InvalidGeometry) => {
                crate::vga::print_at(row, 0, b"Not a file");
                1
            }
            Err(error) => print_ext4_error(row, error),
        }
    }

    fn shell_mkdir(&self, path: &[u8], row: usize) -> usize {
        use crate::fs::ext4::{AtaDevice, Ext4, Ext4Error};

        if path.is_empty() {
            crate::vga::print_at(row, 0, b"Usage: mkdir <dir>");
            return 1;
        }

        let device = AtaDevice::selected();
        let ext4 = match Ext4::mount_read_write(
            &device,
            crate::disk::selected_lba(),
            crate::disk::selected_sectors(),
        ) {
            Ok(fs) => fs,
            Err(Ext4Error::UnsafeWrite) => {
                crate::vga::print_at(
                    row,
                    0,
                    b"ext4 write disabled: unsafe features",
                );
                return 1;
            }
            Err(Ext4Error::ReadOnly) => {
                crate::vga::print_at(row, 0, b"ext4 is read-only");
                return 1;
            }
            Err(_) => {
                crate::vga::print_at(row, 0, b"ext4 mount failed");
                return 1;
            }
        };

        match ext4.mkdir_path(path) {
            Ok(_) => {
                let _ = crate::block::flush(crate::disk::selected_device());
                crate::vga::print_at(row, 0, b"Directory created successfully");
                1
            }
            Err(Ext4Error::OutOfBounds) => {
                crate::vga::print_at(row, 0, b"Parent path not found");
                1
            }
            Err(Ext4Error::InvalidGeometry) => {
                crate::vga::print_at(row, 0, b"Directory already exists");
                1
            }
            Err(error) => print_ext4_error(row, error),
        }
    }

    fn shell_rmdir(&self, path: &[u8], row: usize) -> usize {
        use crate::fs::ext4::{AtaDevice, Ext4, Ext4Error};

        if path.is_empty() {
            crate::vga::print_at(row, 0, b"Usage: rmdir <dir>");
            return 1;
        }

        let device = AtaDevice::selected();
        let ext4 = match Ext4::mount_read_write(
            &device,
            crate::disk::selected_lba(),
            crate::disk::selected_sectors(),
        ) {
            Ok(fs) => fs,
            Err(Ext4Error::UnsafeWrite) => {
                crate::vga::print_at(
                    row,
                    0,
                    b"ext4 write disabled: unsafe features",
                );
                return 1;
            }
            Err(Ext4Error::ReadOnly) => {
                crate::vga::print_at(row, 0, b"ext4 is read-only");
                return 1;
            }
            Err(_) => {
                crate::vga::print_at(row, 0, b"ext4 mount failed");
                return 1;
            }
        };

        match ext4.remove_directory_path(path) {
            Ok(()) => {
                let _ = crate::block::flush(crate::disk::selected_device());
                crate::vga::print_at(row, 0, b"Directory removed successfully");
                1
            }
            Err(Ext4Error::OutOfBounds) => {
                crate::vga::print_at(row, 0, b"Path not found");
                1
            }
            Err(Ext4Error::NotEmpty) => {
                crate::vga::print_at(row, 0, b"Directory not empty");
                1
            }
            Err(Ext4Error::InvalidGeometry) => {
                crate::vga::print_at(row, 0, b"Not a directory");
                1
            }
            Err(error) => print_ext4_error(row, error),
        }
    }

}

static EXFAT_DIRECTORY: ExfatDirectoryFileSystem = ExfatDirectoryFileSystem;
static EXT4_DIRECTORY: Ext4DirectoryFileSystem = Ext4DirectoryFileSystem;

pub fn directory_filesystems() -> [&'static dyn DirectoryFileSystem; 2] {
    [&EXFAT_DIRECTORY, &EXT4_DIRECTORY]
}

/// Адаптер exFAT для общего интерфейса.
pub struct ExfatFileSystem;

impl FileSystem for ExfatFileSystem {
    fn space_info(&self) -> Result<(u64, u64), FsError> {
        exfat::space_info()
    }

    fn print_volume_info(&self, row: usize) -> usize {
        exfat::print_volume_info(row)
    }

    fn print_boot_sector(&self, row: usize) -> usize {
        exfat::print_boot_sector(row)
    }

    fn shell_list(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_list(path, row)
    }

    fn shell_cat(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_cat(path, row)
    }

    fn shell_write(&self, path: &[u8], text: &[u8], row: usize) -> usize {
        exfat::shell_write(path, text, row)
    }

    fn shell_remove(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_remove(path, row)
    }

    fn shell_mkdir(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_mkdir(path, row)
    }

    fn shell_rmdir(&self, path: &[u8], row: usize) -> usize {
        exfat::shell_rmdir(path, row)
    }

    fn shell_listpart(&self, row: usize) -> usize {
        exfat::shell_listpart(row)
    }

    fn shell_setup(&self, index: usize) -> usize {
        exfat::shell_setup(index)
    }

    fn select_partition(
        &self,
        index: usize,
    ) -> Result<PartitionInfo, FsError> {
        exfat::select_partition(index)
    }

    fn path_is_directory(&self, path: &[u8]) -> Result<bool, FsError> {
        exfat::path_is_directory(path)
    }
}

static EXFAT: ExfatFileSystem = ExfatFileSystem;

/// Зарегистрированные файловые системы.
pub fn filesystems() -> [&'static dyn FileSystem; 1] {
    [&EXFAT]
}

/// Читает часть файла по абсолютному смещению.
pub fn read_file_at(
    location: &FileLocation,
    offset: u64,
    output: &mut [u8],
) -> Result<usize, TransferError> {
    match location.kind {
        FsKind::Exfat => {
            let device = exfat::AtaDevice::new(location.device);
            let volume = exfat_mount(location)?;
            let entry = exfat::fs::resolve(
                &device,
                &volume,
                location.path(),
            )
            .map_err(map_exfat_error)?;
            exfat::fs::read_file_at(&device, &volume, &entry, offset, output)
                .map_err(map_exfat_error)
        }
        FsKind::Ext4 => {
            let device = crate::fs::ext4::AtaDevice::new(location.device);
            let filesystem = ext4_mount_read(&device, location)?;
            let inode_number =
                ext4_inode_for_path(&filesystem, location.path())?;
            filesystem
                .read_file(inode_number, offset, output)
                .map_err(map_ext4_error)
        }
        FsKind::Other => Err(TransferError::Unsupported),
    }
}
