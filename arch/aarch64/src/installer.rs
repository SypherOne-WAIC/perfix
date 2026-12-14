// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Установщик Perfix на aarch64: GPT + ESP (FAT16) с EFI-загрузчиком
//! и образом ядра.

use super::*;

const ESP_START: u64 = 2048;
const ESP_SECTORS: u64 = 131_072; // 64 МиБ
const SECTORS_PER_CLUSTER: u32 = 8; // 4 КиБ, чтобы кластеров было >4085 (FAT16)
const RESERVED_SECTORS: u32 = 1;
const FAT_COUNT: u32 = 2;
const ROOT_ENTRIES: u32 = 512;
const ROOT_SECTORS: u32 = ROOT_ENTRIES * 32 / 512;
const SECTORS_PER_FAT: u32 = 64;
const FIRST_DATA_SECTOR: u32 = RESERVED_SECTORS + FAT_COUNT * SECTORS_PER_FAT + ROOT_SECTORS;
const CLUSTERS: u32 = (ESP_SECTORS as u32 - FIRST_DATA_SECTOR) / SECTORS_PER_CLUSTER;

static EFI_LOADER: &[u8] = include_bytes!("../../../build/bootaa64.efi");

unsafe extern "C" {
    static __kernel_end: u8;
}

fn sector_write(lba: u64, data: &[u8; 512]) -> bool {
    let mut buffer = *data;
    virtio_blk_request(true, lba, &mut buffer)
}

fn write_bytes_at(mut lba: u64, data: &[u8]) -> bool {
    let mut offset = 0usize;

    while offset < data.len() {
        let mut sector = [0u8; 512];
        let take = (data.len() - offset).min(512);
        sector[..take].copy_from_slice(&data[offset..offset + take]);

        if !sector_write(lba, &sector) {
            return false;
        }

        lba += 1;
        offset += 512;
    }

    true
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;

    for &byte in data {
        crc ^= byte as u32;

        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }

    !crc
}

fn put_guid(target: &mut [u8], data1: u32, data2: u16, data3: u16, tail: [u8; 8]) {
    target[0..4].copy_from_slice(&data1.to_le_bytes());
    target[4..6].copy_from_slice(&data2.to_le_bytes());
    target[6..8].copy_from_slice(&data3.to_le_bytes());
    target[8..16].copy_from_slice(&tail);
}

fn write_gpt(capacity: u64, ext4_start: u64) -> bool {
    let mut entries = [0u8; 128 * 128];
    put_guid(
        &mut entries[0..16],
        0xc12a_7328,
        0xf81f,
        0x11d2,
        [0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b],
    );
    put_guid(
        &mut entries[16..32],
        0x5045_5246,
        0x4958,
        0x4141,
        [0x52, 0x43, 0x48, 0x36, 0x34, 0x45, 0x46, 0x49],
    );
    entries[32..40].copy_from_slice(&ESP_START.to_le_bytes());
    entries[40..48].copy_from_slice(&(ESP_START + ESP_SECTORS - 1).to_le_bytes());

    let name = "EFI System";
    for (index, character) in name.bytes().enumerate() {
        entries[56 + index * 2] = character;
    }

    // Второй раздел: Linux filesystem (ext4) с системой.
    if ext4_start < capacity {
        let root = 128;
        put_guid(
            &mut entries[root..root + 16],
            0x0fc6_3daf,
            0x8483,
            0x4772,
            [0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47, 0x7d, 0xe4],
        );
        put_guid(
            &mut entries[root + 16..root + 32],
            0x5045_5246,
            0x5200,
            0x4f4f,
            [0x54, 0x46, 0x53, 0x30, 0x34, 0x30, 0x30, 0x31],
        );
        entries[root + 32..root + 40].copy_from_slice(&ext4_start.to_le_bytes());
        entries[root + 40..root + 48]
            .copy_from_slice(&(capacity - 34).to_le_bytes());

        let name = "Perfix Root";
        for (index, character) in name.bytes().enumerate() {
            entries[root + 56 + index * 2] = character;
        }
    }

    let mut mbr = [0u8; 512];
    mbr[446 + 4] = 0xee;
    mbr[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
    let protective = (capacity - 1).min(0xffff_ffff) as u32;
    mbr[446 + 12..446 + 16].copy_from_slice(&protective.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xaa;

    if !sector_write(0, &mbr) {
        return false;
    }

    let entries_crc = crc32(&entries);
    let last_lba = capacity - 1;

    let mut header = [0u8; 512];
    header[0..8].copy_from_slice(b"EFI PART");
    header[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    header[12..16].copy_from_slice(&92u32.to_le_bytes());
    header[24..32].copy_from_slice(&1u64.to_le_bytes());
    header[32..40].copy_from_slice(&last_lba.to_le_bytes());
    header[40..48].copy_from_slice(&34u64.to_le_bytes());
    header[48..56].copy_from_slice(&(capacity - 34).to_le_bytes());
    put_guid(
        &mut header[56..72],
        0x5045_5246,
        0x4958,
        0x4141,
        [0x52, 0x43, 0x48, 0x36, 0x34, 0x45, 0x46, 0x49],
    );
    header[72..80].copy_from_slice(&2u64.to_le_bytes());
    header[80..84].copy_from_slice(&128u32.to_le_bytes());
    header[84..88].copy_from_slice(&128u32.to_le_bytes());
    header[88..92].copy_from_slice(&entries_crc.to_le_bytes());

    let header_crc = crc32(&header[..92]);
    header[16..20].copy_from_slice(&header_crc.to_le_bytes());

    if !sector_write(1, &header) || !write_bytes_at(2, &entries) {
        return false;
    }

    let backup_entries_lba = capacity - 33;
    let backup_header_lba = capacity - 1;

    if !write_bytes_at(backup_entries_lba, &entries) {
        return false;
    }

    let mut backup = header;
    backup[24..32].copy_from_slice(&backup_header_lba.to_le_bytes());
    backup[32..40].copy_from_slice(&1u64.to_le_bytes());
    backup[72..80].copy_from_slice(&backup_entries_lba.to_le_bytes());
    backup[16..20].copy_from_slice(&0u32.to_le_bytes());
    let backup_crc = crc32(&backup[..92]);
    backup[16..20].copy_from_slice(&backup_crc.to_le_bytes());

    sector_write(backup_header_lba, &backup)
}

struct Fat {
    fat: [u8; SECTORS_PER_FAT as usize * 512],
    next_cluster: u32,
}

impl Fat {
    fn new() -> Self {
        let mut fat = [0u8; SECTORS_PER_FAT as usize * 512];
        fat[0..2].copy_from_slice(&0xfff8u16.to_le_bytes());
        fat[2..4].copy_from_slice(&0xffffu16.to_le_bytes());
        Self {
            fat,
            next_cluster: 2,
        }
    }

    fn allocate_chain(&mut self, count: u32) -> u32 {
        let first = self.next_cluster;

        for index in 0..count {
            let cluster = first + index;
            let value = if index + 1 == count {
                0xffffu16
            } else {
                (cluster + 1) as u16
            };
            let offset = cluster as usize * 2;
            self.fat[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }

        self.next_cluster += count;
        first
    }
}

fn cluster_size() -> usize {
    SECTORS_PER_CLUSTER as usize * 512
}

fn cluster_lba(cluster: u32) -> u64 {
    ESP_START + FIRST_DATA_SECTOR as u64 + (cluster as u64 - 2) * SECTORS_PER_CLUSTER as u64
}

fn write_cluster(cluster: u32, data: &[u8]) -> bool {
    let mut buffer = [0u8; SECTORS_PER_CLUSTER as usize * 512];
    let take = data.len().min(buffer.len());
    buffer[..take].copy_from_slice(&data[..take]);
    write_bytes_at(cluster_lba(cluster), &buffer)
}

fn write_file(cluster: u32, count: u32, data: &[u8]) -> bool {
    for index in 0..count {
        let offset = index as usize * cluster_size();
        let end = (offset + cluster_size()).min(data.len());
        let chunk = if offset < data.len() { &data[offset..end] } else { &[] };

        if !write_cluster(cluster + index, chunk) {
            return false;
        }
    }

    true
}

fn dir_entry(buffer: &mut [u8], slot: usize, name: &[u8], attr: u8, cluster: u32, size: u32) {
    let entry = &mut buffer[slot * 32..slot * 32 + 32];
    for (index, &byte) in name.iter().enumerate().take(11) {
        entry[index] = byte;
    }
    entry[11] = attr;
    entry[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
    entry[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
    entry[28..32].copy_from_slice(&size.to_le_bytes());
}

fn write_esp(_capacity: u64, kernel: &[u8]) -> bool {
    let mut boot = [0u8; 512];
    boot[0] = 0xeb;
    boot[1] = 0x3c;
    boot[2] = 0x90;
    boot[3..11].copy_from_slice(b"PERFIX  ");
    boot[11..13].copy_from_slice(&512u16.to_le_bytes());
    boot[13] = SECTORS_PER_CLUSTER as u8;
    boot[14..16].copy_from_slice(&(RESERVED_SECTORS as u16).to_le_bytes());
    boot[16] = FAT_COUNT as u8;
    boot[17..19].copy_from_slice(&(ROOT_ENTRIES as u16).to_le_bytes());
    boot[19..21].copy_from_slice(&0u16.to_le_bytes());
    boot[21] = 0xf8;
    boot[22..24].copy_from_slice(&(SECTORS_PER_FAT as u16).to_le_bytes());
    boot[24..26].copy_from_slice(&32u16.to_le_bytes());
    boot[26..28].copy_from_slice(&64u16.to_le_bytes());
    boot[28..32].copy_from_slice(&(ESP_START as u32).to_le_bytes());
    boot[32..36].copy_from_slice(&(ESP_SECTORS as u32).to_le_bytes());
    boot[36] = 0x80;
    boot[38] = 0x29;
    boot[39..43].copy_from_slice(&0x5045_5246u32.to_le_bytes());
    boot[43..54].copy_from_slice(b"PERFIX     ");
    boot[54..62].copy_from_slice(b"FAT16   ");
    boot[510] = 0x55;
    boot[511] = 0xaa;

    if !sector_write(ESP_START, &boot) {
        return false;
    }

    let mut fat = Fat::new();

    let efi_cluster = fat.allocate_chain(1);
    let boot_cluster = fat.allocate_chain(1);
    let loader_clusters = ((EFI_LOADER.len() + cluster_size() - 1) / cluster_size()) as u32;
    let loader_cluster = fat.allocate_chain(loader_clusters);
    let kernel_clusters = ((kernel.len() + cluster_size() - 1) / cluster_size()) as u32;
    let kernel_cluster = fat.allocate_chain(kernel_clusters);

    if kernel_clusters + loader_clusters + 2 > CLUSTERS {
        return false;
    }

    for copy in 0..FAT_COUNT {
        let lba = ESP_START + RESERVED_SECTORS as u64 + copy as u64 * SECTORS_PER_FAT as u64;
        if !write_bytes_at(lba, &fat.fat) {
            return false;
        }
    }

    let root_lba = ESP_START + RESERVED_SECTORS as u64 + FAT_COUNT as u64 * SECTORS_PER_FAT as u64;
    let mut root = [0u8; ROOT_SECTORS as usize * 512];
    root[0..11].copy_from_slice(b"PERFIX     ");
    root[11] = 0x08;
    dir_entry(&mut root, 1, b"EFI        ", 0x10, efi_cluster, 0);
    dir_entry(&mut root, 2, b"PERFIX  IMG", 0x20, kernel_cluster, kernel.len() as u32);

    if !write_bytes_at(root_lba, &root) {
        return false;
    }

    let mut efi_dir = [0u8; 32 * 1024];
    dir_entry(&mut efi_dir, 0, b".          ", 0x10, efi_cluster, 0);
    dir_entry(&mut efi_dir, 1, b"..         ", 0x10, 0, 0);
    dir_entry(&mut efi_dir, 2, b"BOOT       ", 0x10, boot_cluster, 0);

    if !write_cluster(efi_cluster, &efi_dir) {
        return false;
    }

    let mut boot_dir = [0u8; 32 * 1024];
    dir_entry(&mut boot_dir, 0, b".          ", 0x10, boot_cluster, 0);
    dir_entry(&mut boot_dir, 1, b"..         ", 0x10, efi_cluster, 0);
    dir_entry(&mut boot_dir, 2, b"BOOTAA64EFI", 0x20, loader_cluster, EFI_LOADER.len() as u32);

    if !write_cluster(boot_cluster, &boot_dir) {
        return false;
    }

    write_file(loader_cluster, loader_clusters, EFI_LOADER)
        && write_file(kernel_cluster, kernel_clusters, kernel)
}

pub fn install() -> bool {
    install_with_options(true, 0, b"en", b"", b"", b"")
}

pub fn install_with_options(
    format: bool,
    timezone_minutes: i32,
    locale: &[u8],
    username: &[u8],
    password: &[u8],
    super_password: &[u8],
) -> bool {
    if !virtio_blk_use_second() {
        uart_write(b"install: second disk not found\n");
        return false;
    }

    let mut capacity = virtio_blk_capacity();

    // Первый выбранный virtio-blk может быть не целевым: выбираем диск,
    // который достаточно велик для ESP + ext4 (если текущий мал —
    // переключаемся на второй).
    if capacity < ESP_START + ESP_SECTORS + 64 && virtio_blk_use_second() {
        let other = virtio_blk_capacity();

        if other > capacity {
            capacity = other;
        } else {
            virtio_blk_restore_first();
        }
    }

    if capacity < ESP_START + ESP_SECTORS + 64 {
        uart_write(b"install: disk too small\n");
        virtio_blk_restore_first();
        return false;
    }

    let ext4_start = ESP_START + ESP_SECTORS;
    let ext4_sectors = (capacity - 34).saturating_sub(ext4_start);

    uart_write(b"install: writing GPT...\n");

    if !write_gpt(capacity, ext4_start) {
        uart_write(b"install: GPT failed\n");
        virtio_blk_restore_first();
        return false;
    }

    uart_write(b"install: writing ESP...\n");

    let kernel_size = unsafe {
        (core::ptr::addr_of!(__kernel_end) as usize - KERNEL_BASE) as usize
    };
    let kernel = unsafe { core::slice::from_raw_parts(KERNEL_BASE as *const u8, kernel_size) };

    if !write_esp(capacity, kernel) {
        uart_write(b"install: ESP failed\n");
        virtio_blk_restore_first();
        return false;
    }

    uart_write(b"install: formatting ext4...\n");

    let device = fs::ext4::AtaDevice::new(0);

    let existing = !format
        && ext4::Ext4::mount_read_write(&device, ext4_start as u32, ext4_sectors as u32)
            .is_ok();

    if !existing
        && ext4::format_ext4(&device, ext4_start as u32, ext4_sectors as u32).is_err()
    {
        uart_write(b"install: ext4 format failed\n");
        virtio_blk_restore_first();
        return false;
    }

    let Ok(filesystem) = ext4::Ext4::mount_read_write(
        &device,
        ext4_start as u32,
        ext4_sectors as u32,
    ) else {
        uart_write(b"install: ext4 mount failed\n");
        virtio_blk_restore_first();
        return false;
    };

    if !write_root_files(
        &filesystem,
        timezone_minutes,
        locale,
        username,
        password,
        super_password,
    ) {
        uart_write(b"install: root files failed\n");
        virtio_blk_restore_first();
        return false;
    }

    virtio_blk_restore_first();
    uart_write(b"install: done\n");
    true
}

/// Обновляет ядро на ESP из `/PERFIX.IMG` в ext4.
///
/// Используется после `elev pfpak upgrade perfix` на установленной
/// aarch64-системе: pfpak обновляет файлы в ext4, а EFI-загрузчик читает
/// ядро с FAT-раздела ESP.
pub fn update_esp_from_file() -> bool {
    if !crate::mount_filesystem() {
        return false;
    }

    let Some(filesystem) = (unsafe {
        (*core::ptr::addr_of!(crate::FILESYSTEM)).as_ref()
    }) else {
        return false;
    };

    // Новый пакет кладёт сжатый образ PERFIX.IMG.gz (укладывается в лимиты
    // tar), старый — несжатый PERFIX.IMG.
    let compressed = filesystem.find_inode_path(b"PERFIX.IMG.gz").ok().flatten();
    let plain = filesystem.find_inode_path(b"PERFIX.IMG").ok().flatten();
    let Some(inode) = compressed.or(plain) else {
        return false;
    };
    let is_gzip = compressed.is_some();
    let Ok(info) = filesystem.read_inode(inode) else {
        return false;
    };

    if info.is_directory || info.size == 0 || info.size > 32 * 1024 * 1024 {
        return false;
    }

    let Some(input_buffer) = crate::allocate(info.size + 4096, 4096) else {
        return false;
    };
    let input = unsafe {
        core::slice::from_raw_parts_mut(input_buffer as *mut u8, info.size as usize)
    };
    let mut offset = 0u64;

    while (offset as usize) < input.len() {
        match filesystem.read_file(inode, offset, &mut input[offset as usize..]) {
            Ok(0) => break,
            Ok(count) => offset += count as u64,
            Err(_) => return false,
        }
    }

    let input = &input[..offset as usize];
    let mut kernel_storage = [0u8; 0];
    let mut decompressed: Option<&mut [u8]> = None;

    if is_gzip {
        struct Sink<'a> {
            data: &'a mut [u8],
            length: usize,
        }

        impl<'a> crate::pfpak::inflate::Sink for Sink<'a> {
            fn write(&mut self, data: &[u8]) -> Result<(), crate::pfpak::inflate::Error> {
                if self.length + data.len() > self.data.len() {
                    return Err(b"kernel image is too large");
                }

                self.data[self.length..self.length + data.len()].copy_from_slice(data);
                self.length += data.len();
                Ok(())
            }
        }

        let Some(output_buffer) = crate::allocate(32 * 1024 * 1024, 4096) else {
            return false;
        };
        let output = unsafe {
            core::slice::from_raw_parts_mut(output_buffer as *mut u8, 32 * 1024 * 1024)
        };
        let mut sink = Sink { data: output, length: 0 };

        if crate::pfpak::inflate::gunzip(input, &mut sink).is_err() || sink.length == 0 {
            return false;
        }

        decompressed = Some(&mut sink.data[..sink.length]);
    }

    let _ = &mut kernel_storage;

    // Находим ESP на одном из дисков.
    crate::scan_partitions();
    let count = unsafe { crate::PARTITION_COUNT };
    let mut esp = None;

    for index in 0..count {
        let partition = unsafe { crate::PARTITIONS[index] };

        if partition.kind == 2 {
            esp = Some(partition);
            break;
        }
    }

    let Some(partition) = esp else {
        return false;
    };

    if partition.start as u64 != ESP_START {
        return false;
    }

    if !crate::blk_activate(partition.device as usize) {
        return false;
    }

    let capacity = crate::virtio_blk_capacity();
    let kernel = match decompressed {
        Some(kernel) => kernel,
        None => input,
    };
    write_esp(capacity, kernel)
}

/// Создаёт минимальную систему в ext4-разделе.
fn write_root_files(
    filesystem: &ext4::Ext4<'_, fs::ext4::AtaDevice>,
    timezone_minutes: i32,
    locale: &[u8],
    username: &[u8],
    password: &[u8],
    super_password: &[u8],
) -> bool {
    for path in [&b"/etc"[..], b"/etc/pfpak", b"/etc/ssl", b"/etc/ssl/certs"] {
        let _ = filesystem.mkdir_path(path);
    }

    let repo = b"https://raw.githubusercontent.com/Densikasrv/pfpak-repo/tree/main/pfpak RELEASE:archupd\n";
    let _ = filesystem.write_file_path(b"/etc/pfpak/repo.list", repo);
    let _ = filesystem.write_file_path(b"/etc/pfpak/arch", b"aarch64\n");
    let mut locale_file = [0u8; 3];
    let locale_code = if locale.len() >= 2 { &locale[..2] } else { b"en" };
    locale_file[..locale_code.len()].copy_from_slice(locale_code);
    locale_file[locale_code.len()] = b'\n';
    let _ = filesystem.write_file_path(b"/etc/locale", &locale_file[..locale_code.len() + 1]);

    // Часовой пояс в минутах, как его читает оболочка (`/etc/timezone`).
    let mut zone = [0u8; 8];
    let mut zone_len = 0usize;
    let mut value = timezone_minutes;

    if value < 0 {
        zone[zone_len] = b'-';
        zone_len += 1;
        value = -value;
    }

    let mut digits = [0u8; 4];
    let mut count = 0usize;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 && count < digits.len() {
            digits[count] = b'0' + (value % 60) as u8;
            value /= 60;
            count += 1;
        }
    }

    while count > 0 {
        count -= 1;
        zone[zone_len] = digits[count];
        zone_len += 1;
    }

    zone[zone_len] = b'\n';
    zone_len += 1;
    let _ = filesystem.write_file_path(b"/etc/timezone", &zone[..zone_len]);

    // Учётные записи: только еслиGUI-установщик передал имя и пароли.
    if crate::auth::valid_username(username) && !password.is_empty() && !super_password.is_empty() {
        let _ = filesystem.mkdir_path(b"/home");
        let mut home = [0u8; 32];
        let mut home_len = 0usize;

        for &byte in b"/home/" {
            home[home_len] = byte;
            home_len += 1;
        }

        for &byte in username {
            if home_len < home.len() {
                home[home_len] = byte;
                home_len += 1;
            }
        }

        let _ = filesystem.mkdir_path(&home[..home_len]);

        let mut accounts = [0u8; 512];

        if let Some(length) = crate::auth::build_accounts(
            username,
            password,
            super_password,
            &mut accounts,
        ) {
            let _ = filesystem.write_file_path(b"/etc/users", &accounts[..length]);
        }
    }

    let mut bundle = [0u8; 8192];

    if let Some(length) = crate::tls::write_ca_bundle(&mut bundle) {
        let _ = filesystem.write_file_path(b"/etc/ssl/certs/ca-certificates.crt", &bundle[..length]);
    }

    let manifest = b"name: perfix\nversion: 0.4.2\nmaintainer: Densikasrv\ndescription: Perfix kernel\nsize: 0\ndepends:\nfiles:\n/PERFIX.IMG\n";
    let _ = filesystem.mkdir_path(b"/etc/pfpak/InstalledPaks");
    let _ = filesystem.mkdir_path(b"/etc/pfpak/InstalledPaks/perfix");
    let _ = filesystem.write_file_path(
        b"/etc/pfpak/InstalledPaks/perfix/MANIFEST",
        manifest,
    );

    true
}
