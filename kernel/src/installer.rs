// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Установщик Perfix на раздел ext4.
//!
//! Установочный ISO загружает в память три Multiboot-модуля:
//! ядро (`perfix.elf`), первый сектор GRUB (`boot.img`) и сгенерированный
//! `core.img`. Установщик копирует ядро в корень выбранного ext4-раздела
//! как `/perfix.elf`, а затем ставит GRUB в MBR и в промежуток после него.
//!
//! Поддерживаются только MBR-диски: таблица разделов и сигнатура диска
//! сохраняются, поэтому существующая разметка не меняется.

use crate::disk::{self, DiskPartition, FsKind};
use crate::fs::ext4::{AtaDevice, Ext4};

/// Сколько Multiboot-модулей запоминаем.
const MAX_MODULES: usize = 16;
/// Маркер сжатого Multiboot-модуля `/bin/toybox`.
const TOYBOX_MAGIC: &[u8] = b"PERFTOY1";
/// Маркеры пользовательских ELF-модулей установщика.
const TEDIT_MAGIC: &[u8] = b"PERFTED1";
const PFPAK_MAGIC: &[u8] = b"PERFPFK1";
const PDESK_MAGIC: &[u8] = b"PERFDSK1";
/// Маркер сжатого tar-архива musl (`/usr/include` и `/usr/lib`).
const MUSL_MAGIC: &[u8] = b"PERFMUS1";
/// Предел размера файла при распаковке встроенного musl: `libc.a`
/// статической i386-сборки занимает около 2,3 МиБ.
const MUSL_MAX_FILE_SIZE: usize = 4 * 1024 * 1024;
/// Список апплетов встроенного Toybox 0.8.15 для создания ссылок
/// `/bin/<апплет> -> toybox`. Сгенерирован из `toybox --long`.
const TOYBOX_APPLETS: &[u8] = b"[\nacpi\narch\nascii\nbase32\nbase64\nbasename\nblkdiscard\nblkid\nblockdev\nbunzip2\nbzcat\ncal\ncat\nchattr\nchgrp\nchmod\nchown\nchroot\nchrt\nchvt\ncksum\nclear\ncmp\ncomm\ncount\ncp\ncpio\ncrc32\ncut\ndate\ndd\ndeallocvt\ndevmem\ndf\ndirname\ndmesg\ndnsdomainname\ndos2unix\ndu\necho\negrep\neject\nenv\nexpand\nfactor\nfallocate\nfalse\nfgrep\nfile\nfind\nflock\nfmt\nfold\nfree\nfreeramdisk\nfsfreeze\nfstype\nfsync\nftpget\nftpput\ngetconf\ngetopt\ngpiodetect\ngpiofind\ngpioget\ngpioinfo\ngpioset\ngrep\ngroups\ngunzip\nhalt\nhd\nhead\nhelp\nhexedit\nhost\nhostname\nhttpd\nhwclock\ni2cdetect\ni2cdump\ni2cget\ni2cset\ni2ctransfer\niconv\nid\nifconfig\ninotifyd\ninsmod\ninstall\nionice\niorenice\niotop\nkill\nkillall\nkillall5\nlink\nlinux32\nln\nlogger\nlogin\nlogname\nlosetup\nls\nlsattr\nlsmod\nlspci\nlsusb\nmakedevs\nmcookie\nmd5sum\nmemeater\nmicrocom\nmix\nmkdir\nmkfifo\nmknod\nmkpasswd\nmkswap\nmktemp\nmodinfo\nmount\nmountpoint\nmv\nnbd-client\nnbd-server\nnc\nnetcat\nnetstat\nnice\nnl\nnohup\nnologin\nnproc\nnsenter\nod\noneit\nopenvt\npartprobe\npaste\npatch\npgrep\npidof\nping\nping6\npivot_root\npkill\npmap\npoweroff\nprintenv\nprintf\nprlimit\nps\npwd\npwdx\npwgen\nreadahead\nreadelf\nreadlink\nrealpath\nreboot\nrenice\nreset\nrev\nrfkill\nrm\nrmdir\nrmmod\nrtcwake\nsed\nseq\nsetfattr\nsetsid\nsha1sum\nsha224sum\nsha256sum\nsha384sum\nsha3sum\nsha512sum\nshred\nshuf\nsleep\nsntp\nsort\nsplit\nstat\nstrings\nsu\nswapoff\nswapon\nswitch_root\nsync\nsysctl\ntac\ntail\ntar\ntaskset\ntee\ntest\ntime\ntimeout\ntop\ntouch\ntrue\ntruncate\nts\ntsort\ntty\ntunctl\nuclampset\nucsicontrol\nulimit\numount\nuname\nunicode\nuniq\nunix2dos\nunlink\nunshare\nuptime\nusleep\nuudecode\nuuencode\nuuidgen\nvconfig\nvmstat\nw\nwatch\nwatchdog\nwc\nwget\nwhich\nwho\nwhoami\nxargs\nxxd\nyes\nzcat\n";
/// Сколько ext4-разделов показываем как цели установки.
const MAX_TARGETS: usize = 8;
/// Меню GRUB установленной системы.
///
/// `gfxpayload` задаётся после `multiboot`: при разборе заголовка GRUB
/// перезаписывает его значением из Multiboot-заголовка.
#[cfg(target_arch = "x86_64")]
const INSTALLED_GRUB_CONFIG: &[u8] = b"\
set timeout=3
set default=0

menuentry \"Perfix amd64\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot2 /perfix.elf
    set gfxpayload=1024x768x32,1024x768x24,800x600x32
    boot
}

menuentry \"Perfix amd64 (1920x1080)\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot2 /perfix.elf
    set gfxpayload=1920x1080x32
    boot
}

menuentry \"Perfix amd64 (800x600)\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot2 /perfix.elf
    set gfxpayload=800x600x32,800x600x24,800x600x16
    boot
}

menuentry \"Perfix amd64 (VGA text mode)\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot2 /perfix.elf
    set gfxpayload=text
    boot
}
";

#[cfg(not(target_arch = "x86_64"))]
const INSTALLED_GRUB_CONFIG: &[u8] = b"\
set timeout=3
set default=0

menuentry \"Perfix\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot /perfix.elf
    set gfxpayload=1024x768x32,1024x768x24,1024x768x16,800x600x32,800x600x24,800x600x16
    boot
}

menuentry \"Perfix (1920x1080)\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot /perfix.elf
    set gfxpayload=1920x1080x32
    boot
}

menuentry \"Perfix (800x600)\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot /perfix.elf
    set gfxpayload=800x600x32,800x600x24,800x600x16
    boot
}

menuentry \"Perfix (1024x768, 16-bit)\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot /perfix.elf
    set gfxpayload=1024x768x16
    boot
}

menuentry \"Perfix (1024x768, 24-bit)\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot /perfix.elf
    set gfxpayload=1024x768x24
    boot
}

menuentry \"Perfix (800x600, 16-bit)\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot /perfix.elf
    set gfxpayload=800x600x16
    boot
}

menuentry \"Perfix (VGA text mode)\" {
    search --no-floppy --file --set=root /perfix.elf
    multiboot /perfix.elf
    set gfxpayload=text
    boot
}
";

/// Имя установленного ядра.
#[cfg(target_arch = "x86_64")]
pub const KERNEL_PATH: &[u8] = b"/perfix.elf";
#[cfg(not(target_arch = "x86_64"))]
pub const KERNEL_PATH: &[u8] = b"/perfix.elf";

/// Начальный LBA для `core.img` (сразу после MBR).
const CORE_IMAGE_LBA: u32 = 1;
/// Смещение поля core image LBA в `boot.img`.
const BOOT_IMAGE_CORE_LBA_OFFSET: usize = 0x5c;
/// Смещение байта загрузочного диска в `boot.img`.
const BOOT_IMAGE_DRIVE_OFFSET: usize = 0x64;

/// Раздел, доступный для установки.
#[derive(Clone, Copy)]
pub struct InstallTarget {
    pub number: usize,
    pub sectors: u32,
    pub ext4: bool,
    /// Индекс блочного устройства.
    pub device: usize,
    /// Диск целиком без таблицы разделов: сначала нужно создать MBR.
    pub needs_mbr: bool,
}

impl InstallTarget {
    pub const EMPTY: Self = Self {
        number: 0,
        sectors: 0,
        ext4: false,
        device: 0,
        needs_mbr: false,
    };
}

/// Причина, по которой установка не удалась.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    NoPayload,
    PartitionNotFound,
    NotExt4,
    NotMbr,
    NoGap,
    MountFailed,
    KernelWriteFailed,
    BootWriteFailed,
    CoreWriteFailed,
    GrubConfigWriteFailed,
    MarkerWriteFailed,
    AccountsWriteFailed,
    SystemFilesWriteFailed,
    InvalidCredentials,
    FormatFailed,
    MbrExists,
    DiskTooSmall,
    CreateMbrFailed,
}

impl InstallError {
    pub fn message(self) -> &'static [u8] {
        match self {
            InstallError::NoPayload => b"installer payload is missing (boot as ISO)",
            InstallError::PartitionNotFound => b"partition not found",
            InstallError::NotExt4 => b"only ext4 partitions are supported",
            InstallError::NotMbr => b"only MBR disks are supported",
            InstallError::NoGap => b"not enough space after MBR for core.img",
            InstallError::MountFailed => b"could not mount ext4 partition for writing",
            InstallError::KernelWriteFailed => b"could not write /perfix.elf",
            InstallError::BootWriteFailed => b"could not write boot.img to MBR",
            InstallError::CoreWriteFailed => b"could not write core.img after MBR",
            InstallError::GrubConfigWriteFailed => {
                b"could not write /boot/grub/grub.cfg"
            }
            InstallError::MarkerWriteFailed => b"could not write /etc/InstallSuccess",
            InstallError::AccountsWriteFailed => {
                b"could not create /etc/users or /home/<user>"
            }
            InstallError::SystemFilesWriteFailed => {
                b"could not write /etc/pfpak/repo.list or CA certificates"
            }
            InstallError::InvalidCredentials => {
                b"invalid user name or empty password"
            }
            InstallError::FormatFailed => b"could not format partition as ext4",
            InstallError::MbrExists => b"disk already has a partition table",
            InstallError::DiskTooSmall => b"disk is too small for a partition",
            InstallError::CreateMbrFailed => {
                b"could not create the MBR partition table"
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Module {
    start: u32,
    end: u32,
}

static mut MODULES: [Module; MAX_MODULES] = [
    Module {
        start: 0,
        end: 0,
    };
    MAX_MODULES
];
static mut MODULE_COUNT: usize = 0;
/// Признак того, что Perfix уже установлен на диск.
static mut INSTALLED: bool = false;

/// Путь к маркеру успешной установки в корне ext4-раздела.
const SUCCESS_MARKER: &[u8] = b"/etc/InstallSuccess";
/// Содержимое маркера установки.
const SUCCESS_TEXT: &[u8] = b"Perfix installation completed\n";
/// Список репозиториев pfpak, создаваемый на установленной системе.
const REPO_LIST_PATH: &[u8] = b"/etc/pfpak/repo.list";
/// Архитектура pfpak на установленной системе.
const REPO_ARCH_PATH: &[u8] = b"/etc/pfpak/arch";
#[cfg(target_arch = "x86_64")]
const REPO_ARCH_CONTENT: &[u8] = b"amd64\n";
#[cfg(not(target_arch = "x86_64"))]
const REPO_ARCH_CONTENT: &[u8] = b"i386\n";
/// Репозиторий pfpak по умолчанию.
///
/// GitHub отдаёт содержимое репозитория по адресу `/tree/<ветка>/<путь>`;
/// pfpak распознаёт такую форму и сам переводит её в raw-адрес.
const REPO_LIST_CONTENT: &[u8] =
    b"https://raw.githubusercontent.com/Densikasrv/pfpak-repo/tree/main/pfpak RELEASE:archupd\n";
/// Обычный PEM-набор корневых сертификатов для программ на диске.
const CA_BUNDLE_PATH: &[u8] = b"/etc/ssl/certs/ca-certificates.crt";
/// Каталог установленного пакета perfix.
const PERFIX_PACKAGE_DIR: &[u8] = b"/etc/pfpak/InstalledPaks/perfix";
/// Манифест установленного пакета perfix.
const PERFIX_MANIFEST_PATH: &[u8] = b"/etc/pfpak/InstalledPaks/perfix/MANIFEST";
/// Манифест базового пакета perfix: единственный файл — системное ядро.
///
/// Благодаря этой записи `pfpak list` на свежеустановленной системе сразу
/// показывает perfix, а `pfpak info perfix` — версию, мейнтейнера и файл
/// `/perfix.elf`. Версия должна совпадать с версией собираемого образа.
#[cfg(target_arch = "x86_64")]
const PERFIX_MANIFEST: &[u8] = b"name: perfix\n\
version: 0.4.2\n\
maintainer: Densikasrv\n\
description: Perfix operating system kernel and boot files\n\
size: 0\n\
depends:\n\
files:\n\
/perfix.elf\n";

#[cfg(not(target_arch = "x86_64"))]
const PERFIX_MANIFEST: &[u8] = b"name: perfix\n\
version: 0.4.2\n\
maintainer: Densikasrv\n\
description: Perfix operating system kernel and boot files\n\
size: 0\n\
depends:\n\
files:\n\
/perfix.elf\n";

fn mbi_u32(multiboot_info: u32, offset: usize) -> u32 {
    unsafe {
        (multiboot_info as *const u8)
            .add(offset)
            .cast::<u32>()
            .read_unaligned()
    }
}

/// Запоминает Multiboot-модули, переданные загрузчиком.
///
/// Вызывается после включения страничной адресации: модули могут быть
/// загружены выше первых 4 МиБ, но identity mapping покрывает их.
///
/// Имена модулей в Multiboot 1 содержат только командную строку, а не имя
/// файла, поэтому модули различаются по содержимому и размеру.
pub fn init(multiboot_info: u32) {
    if multiboot_info == 0 {
        return;
    }

    const FLAG_MODULES: u32 = 1 << 3;

    if mbi_u32(multiboot_info, 0) & FLAG_MODULES == 0 {
        return;
    }

    let count = mbi_u32(multiboot_info, 20) as usize;
    let address = mbi_u32(multiboot_info, 24);
    let stored = count.min(MAX_MODULES);

    for index in 0..stored {
        let entry = address.wrapping_add((index * 16) as u32);

        unsafe {
            MODULES[index] = Module {
                start: mbi_u32(entry, 0),
                end: mbi_u32(entry, 4),
            };
        }
    }

    unsafe {
        MODULE_COUNT = stored;
    }
}

fn module_bytes(index: usize) -> &'static [u8] {
    unsafe {
        let module = MODULES[index];
        let length = module.end.saturating_sub(module.start) as usize;

        core::slice::from_raw_parts(module.start as *const u8, length)
    }
}

fn find_module<F>(predicate: F) -> Option<&'static [u8]>
where
    F: Fn(&[u8]) -> bool,
{
    let count = unsafe { MODULE_COUNT };

    for index in 0..count {
        let bytes = module_bytes(index);

        if predicate(bytes) {
            return Some(bytes);
        }
    }

    None
}

fn is_elf(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[..4] == b"\x7fELF"
}

/// Есть ли в начале ELF заголовок Multiboot 1 или Multiboot 2.
///
/// По нему ядро отличается от пользовательских ELF-модулей установщика
/// (например, `/bin/sh`), которые тоже начинаются с `\x7fELF`.
fn has_multiboot_header(bytes: &[u8]) -> bool {
    let prefix = &bytes[..bytes.len().min(8192)];

    prefix
        .windows(4)
        .any(|window| window == b"\x02\xb0\xad\x1b" || window == b"\xd6\x50\x52\xe8")
}

fn kernel_payload() -> Option<&'static [u8]> {
    find_module(|bytes| is_elf(bytes) && has_multiboot_header(bytes))
}

fn shell_payload() -> Option<&'static [u8]> {
    find_module(|bytes| is_elf(bytes) && !has_multiboot_header(bytes))
}

fn payload_after_magic<'a>(magic: &[u8], data: &'a [u8]) -> Option<&'a [u8]> {
    if data.len() > magic.len() && data.starts_with(magic) {
        Some(&data[magic.len()..])
    } else {
        None
    }
}

fn toybox_payload() -> Option<&'static [u8]> {
    find_module(|bytes| payload_after_magic(TOYBOX_MAGIC, bytes).is_some())
        .and_then(|bytes| payload_after_magic(TOYBOX_MAGIC, bytes))
}

fn musl_payload() -> Option<&'static [u8]> {
    find_module(|bytes| payload_after_magic(MUSL_MAGIC, bytes).is_some())
        .and_then(|bytes| payload_after_magic(MUSL_MAGIC, bytes))
}

fn marked_payload(magic: &[u8]) -> Option<&'static [u8]> {
    find_module(|bytes| payload_after_magic(magic, bytes).is_some())
        .and_then(|bytes| payload_after_magic(magic, bytes))
}

fn boot_image_payload() -> Option<&'static [u8]> {
    find_module(|bytes| bytes.len() == 512)
}

fn core_image_payload() -> Option<&'static [u8]> {
    find_module(|bytes| bytes.len() > 512 && !is_elf(bytes))
}

fn has_payload() -> bool {
    kernel_payload().is_some()
        && boot_image_payload().is_some()
        && core_image_payload().is_some()
}

/// Загружены ли мы с установочного носителя.
///
/// На живом носителе вход в систему не запрашивается: установщик должен
/// работать от имени root, даже если на диске уже есть чужая установка.
pub fn is_live_media() -> bool {
    has_payload()
}

/// Установлен ли Perfix на диск.
pub fn is_installed() -> bool {
    unsafe { INSTALLED }
}

/// Доступен ли установщик: на установленной системе его нет.
pub fn available() -> bool {
    !is_installed()
}

/// Проверяет маркер успешной установки при загрузке с диска.
///
/// ISO тоже загружается с диска, поэтому сначала проверяется наличие
/// установочных модулей: если они есть, это установочный носитель и
/// установщик должен оставаться доступным.
pub fn detect_installed() {
    if has_payload() {
        return;
    }

    let mut partitions = [DiskPartition::EMPTY; MAX_TARGETS];
    let count = disk::read_partitions(&mut partitions);

    for partition in partitions[..count].iter() {
        if partition.kind != FsKind::Ext4 {
            continue;
        }

        let device = AtaDevice::new(partition.device);
        let Ok(filesystem) =
            Ext4::mount(&device, partition.start_lba, partition.sectors)
        else {
            continue;
        };

        if filesystem.path_exists(SUCCESS_MARKER).unwrap_or(false) {
            unsafe {
                INSTALLED = true;
            }
            return;
        }
    }
}

fn read_ext4_partitions(out: &mut [DiskPartition]) -> usize {
    disk::read_partitions(out)
}

/// Список разделов, доступных для установки.
///
/// ext4 можно ставить сразу; остальные разделы доступны только с
/// явным форматированием.
pub fn targets(out: &mut [InstallTarget]) -> usize {
    let mut partitions = [DiskPartition::EMPTY; MAX_TARGETS];
    let count = read_ext4_partitions(&mut partitions);
    let mut found = 0usize;
    let mut used = [false; crate::block::MAX_DEVICES];

    for partition in partitions[..count].iter() {
        if partition.device < used.len() {
            used[partition.device] = true;
        }

        if found >= out.len() {
            break;
        }

        if is_extended_type(partition.partition_type) {
            continue;
        }

        out[found] = InstallTarget {
            number: partition.number,
            sectors: partition.sectors,
            ext4: partition.kind == FsKind::Ext4,
            device: partition.device,
            needs_mbr: false,
        };
        found += 1;
    }

    // Диски без таблицы разделов: их можно подготовить прямо в установщике.
    // Если на диске уже есть MBR (даже пустая), кнопка создания не нужна.
    for device in 0..crate::block::count() {
        if found >= out.len() {
            break;
        }

        if used[device] || crate::disk::has_partition_table(device) {
            continue;
        }

        let Some(info) = crate::block::device(device) else {
            continue;
        };

        out[found] = InstallTarget {
            number: 0,
            sectors: info.sectors,
            ext4: false,
            device,
            needs_mbr: true,
        };
        found += 1;
    }

    found
}

/// Типы MBR, которые обозначают контейнер расширенных разделов.
fn is_extended_type(partition_type: u8) -> bool {
    partition_type == 0x05 || partition_type == 0x0F || partition_type == 0x85
}

/// Первый сектор создаваемого раздела: 1 МиБ, как у современных
/// инструментов разметки. Оставляет место для `core.img` после MBR.
const NEW_PARTITION_START: u32 = 2048;
/// Минимальный размер создаваемого раздела в секторах (1 МиБ).
const NEW_PARTITION_MIN_SECTORS: u32 = 2048;

/// Создаёт на диске таблицу MBR с одним разделом ext4 на весь диск.
///
/// Раздел начинается с [`NEW_PARTITION_START`], поэтому `core.img`
/// помещается в промежуток после MBR. Первые 446 байт загрузочного
/// сектора сохраняются: установщик всё равно заменит их на `boot.img`.
pub fn create_mbr(device: usize) -> Result<(), InstallError> {
    let info = crate::block::device(device).ok_or(InstallError::PartitionNotFound)?;

    if crate::disk::has_partition_table(device) {
        return Err(InstallError::MbrExists);
    }

    let sectors = info
        .sectors
        .checked_sub(NEW_PARTITION_START)
        .filter(|sectors| *sectors >= NEW_PARTITION_MIN_SECTORS)
        .ok_or(InstallError::DiskTooSmall)?;

    let mut mbr = [0u8; 512];
    crate::block::read_sector(device, 0, &mut mbr)
        .map_err(|_| InstallError::CreateMbrFailed)?;

    for byte in &mut mbr[446..512] {
        *byte = 0;
    }

    let entry = 446;
    // CHS-поля заполнены максимальными значениями: современные
    // загрузчики используют LBA из полей 8..16.
    mbr[entry + 1] = 0xFE;
    mbr[entry + 2] = 0xFF;
    mbr[entry + 3] = 0xFF;
    mbr[entry + 4] = 0x83;
    mbr[entry + 5] = 0xFE;
    mbr[entry + 6] = 0xFF;
    mbr[entry + 7] = 0xFF;
    mbr[entry + 8..entry + 12].copy_from_slice(&NEW_PARTITION_START.to_le_bytes());
    mbr[entry + 12..entry + 16].copy_from_slice(&sectors.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;

    crate::block::write_sector(device, 0, &mbr)
        .map_err(|_| InstallError::CreateMbrFailed)?;
    let _ = crate::block::flush(device);

    Ok(())
}

/// Ищет раздел по номеру. При `require_ext4` проверяет файловую систему.
fn find_partition(
    number: usize,
    require_ext4: bool,
) -> Result<DiskPartition, InstallError> {
    let mut partitions = [DiskPartition::EMPTY; MAX_TARGETS];
    let count = read_ext4_partitions(&mut partitions);

    let partition = partitions[..count]
        .iter()
        .find(|partition| partition.number == number)
        .copied()
        .ok_or(InstallError::PartitionNotFound)?;

    if require_ext4 && partition.kind != FsKind::Ext4 {
        return Err(InstallError::NotExt4);
    }

    Ok(partition)
}

/// Форматирует раздел в ext4.
///
/// Форматировать можно только обычный раздел MBR; контейнер расширенных
/// разделов и GPT отклоняются.
pub fn format_partition(number: usize) -> Result<(), InstallError> {
    let partition = find_partition(number, false)?;

    if partition.partition_type == 0xEE || is_extended_type(partition.partition_type) {
        return Err(InstallError::NotMbr);
    }

    let mut mbr = [0u8; 512];
    crate::block::read_sector(partition.device, 0, &mut mbr)
        .map_err(|_| InstallError::NotMbr)?;

    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return Err(InstallError::NotMbr);
    }

    if mbr[446 + 4] == 0xEE {
        return Err(InstallError::NotMbr);
    }

    // Раздел должен быть записан в MBR как обычный (не расширенный).
    let mut found = false;

    for index in 0..4 {
        let entry = 446 + index * 16;
        let partition_type = mbr[entry + 4];
        let start_lba = read_u32(&mbr, entry + 8);
        let sectors = read_u32(&mbr, entry + 12);

        if partition_type == 0
            || sectors == 0
            || is_extended_type(partition_type)
            || partition_type == 0xEE
        {
            continue;
        }

        if start_lba == partition.start_lba && sectors == partition.sectors {
            found = true;
            break;
        }
    }

    if !found {
        return Err(InstallError::PartitionNotFound);
    }

    let device = AtaDevice::new(partition.device);

    crate::fs::ext4::format_ext4(
        &device,
        partition.start_lba,
        partition.sectors,
    )
    .map_err(|_| InstallError::FormatFailed)?;
    let _ = crate::block::flush(partition.device);

    Ok(())
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

/// Проверяет, что MBR не защитный (GPT) и что `core.img` помещается
/// в промежуток после MBR, не задевая существующие разделы.
fn validate_mbr_gap(mbr: &[u8; 512], core_end: u32) -> Result<(), InstallError> {
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return Err(InstallError::NotMbr);
    }

    for index in 0..4 {
        let offset = 446 + index * 16;
        let partition_type = mbr[offset + 4];
        let start_lba = read_u32(mbr, offset + 8);
        let sectors = read_u32(mbr, offset + 12);

        if partition_type == 0 || sectors == 0 {
            continue;
        }

        if partition_type == 0xEE {
            return Err(InstallError::NotMbr);
        }

        if start_lba < core_end {
            return Err(InstallError::NoGap);
        }
    }

    Ok(())
}

fn write_core_image(device: usize, core: &[u8]) -> Result<(), InstallError> {
    let sectors = (core.len() + 511) / 512;
    let mut offset = 0usize;

    for index in 0..sectors {
        let mut buffer = [0u8; 512];
        let remaining = core.len() - offset;
        let take = remaining.min(buffer.len());
        buffer[..take].copy_from_slice(&core[offset..offset + take]);

        crate::block::write_sector(
            device,
            CORE_IMAGE_LBA + index as u32,
            &buffer,
        )
        .map_err(|_| InstallError::CoreWriteFailed)?;

        offset += take;
    }

    Ok(())
}

struct BufferSink<'a> {
    buffer: &'a mut [u8],
    length: usize,
}

impl crate::pfpak::inflate::Sink for BufferSink<'_> {
    fn write(&mut self, data: &[u8]) -> Result<(), &'static [u8]> {
        let end = self
            .length
            .checked_add(data.len())
            .ok_or(b"gzip output is too large" as &'static [u8])?;

        if end > self.buffer.len() {
            return Err(b"gzip output is too large");
        }

        self.buffer[self.length..end].copy_from_slice(data);
        self.length = end;
        Ok(())
    }
}

fn gzip_output_size(data: &[u8]) -> Option<usize> {
    if data.len() < 18 || data[..2] != [0x1F, 0x8B] {
        return None;
    }

    let tail = &data[data.len() - 4..];
    Some(u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]) as usize)
}

fn install_toybox_applets(filesystem: &Ext4<'_, AtaDevice>) -> Result<(), ()> {
    for name in TOYBOX_APPLETS.split(|&byte| byte == b'\n') {
        if name.is_empty() {
            continue;
        }

        let mut path = [0u8; 32];
        let prefix = b"/bin/";
        let end = prefix.len() + name.len();

        if end > path.len() {
            return Err(());
        }

        path[..prefix.len()].copy_from_slice(prefix);
        path[prefix.len()..end].copy_from_slice(name);
        let path = &path[..end];

        match filesystem.path_exists(path) {
            Ok(true) => continue,
            Ok(false) => {}
            Err(_) => return Err(()),
        }

        filesystem
            .symlink_path(b"toybox", path)
            .map_err(|_| ())?;
    }

    Ok(())
}

fn install_toybox(
    filesystem: &Ext4<'_, AtaDevice>,
    compressed: &[u8],
) -> Result<(), ()> {
    let size = gzip_output_size(compressed).ok_or(())?;
    let mark = crate::arena::mark();

    let result = (|| -> Result<(), ()> {
        let Some(buffer) = crate::arena::allocate(size, 16) else {
            return Err(());
        };
        let mut sink = BufferSink {
            buffer,
            length: 0,
        };

        crate::pfpak::inflate::gunzip(compressed, &mut sink).map_err(|_| ())?;

        if sink.length != size {
            return Err(());
        }

        filesystem
            .ensure_directory_path(b"/bin")
            .map_err(|_| ())?;
        filesystem
            .write_file_path(b"/bin/toybox", &sink.buffer[..sink.length])
            .map_err(|_| ())?;
        filesystem
            .set_mode_path(b"/bin/toybox", 0o755)
            .map_err(|_| ())?;
        install_toybox_applets(filesystem)?;
        Ok(())
    })();

    crate::arena::release(mark);
    result
}

struct MuslTarget<'a, 'b> {
    filesystem: &'a Ext4<'b, AtaDevice>,
}

fn musl_directory_path(path: &[u8]) -> bool {
    path == b"/usr"
        || path == b"/usr/include"
        || path == b"/usr/lib"
        || path.starts_with(b"/usr/include/")
        || path.starts_with(b"/usr/lib/")
}

fn musl_file_path(path: &[u8]) -> bool {
    path.starts_with(b"/usr/include/")
        || path.starts_with(b"/usr/lib/")
}

impl crate::pfpak::tar::Target for MuslTarget<'_, '_> {
    fn directory(&mut self, path: &[u8]) -> Result<(), &'static [u8]> {
        if !musl_directory_path(path) {
            return Err(b"unexpected musl archive directory");
        }

        self.filesystem
            .ensure_directory_path(path)
            .map(|_| ())
            .map_err(|_| b"could not create musl directory" as &'static [u8])
    }

    fn file(&mut self, path: &[u8], data: &[u8]) -> Result<(), &'static [u8]> {
        if !musl_file_path(path) {
            return Err(b"unexpected musl archive file");
        }

        self.filesystem
            .write_file_path(path, data)
            .map_err(|_| b"could not write musl file" as &'static [u8])?;
        self.filesystem
            .set_mode_path(path, 0o644)
            .map_err(|_| b"could not set musl file mode" as &'static [u8])?;
        Ok(())
    }
}

fn install_musl(
    filesystem: &Ext4<'_, AtaDevice>,
    archive: &[u8],
) -> Result<(), ()> {
    let mark = crate::arena::mark();

    let result = (|| -> Result<(), ()> {
        let mut target = MuslTarget { filesystem };
        let mut extractor = crate::pfpak::tar::Extractor::with_limits(
            &mut target,
            false,
            MUSL_MAX_FILE_SIZE,
        );
        let result = crate::pfpak::inflate::gunzip(archive, &mut extractor)
            .map_err(|_| ());
        extractor.finish();
        result
    })();

    crate::arena::release(mark);
    result
}

/// Сверяет содержимое установленного файла с исходными данными.
fn verify_file_contents(
    filesystem: &Ext4<'_, AtaDevice>,
    path: &[u8],
    expected: &[u8],
) -> bool {
    let inode = match filesystem.find_inode_path(path) {
        Ok(Some(inode)) => inode,
        _ => return false,
    };
    let mut buffer = [0u8; 4096];
    let mut offset = 0usize;

    while offset < expected.len() {
        let count = core::cmp::min(buffer.len(), expected.len() - offset);
        match filesystem.read_file(inode, offset as u64, &mut buffer[..count]) {
            Ok(read) if read == count => {
                if buffer[..count] != expected[offset..offset + count] {
                    return false;
                }
            }
            _ => return false,
        }
        offset += count;
    }

    true
}

/// Устанавливает Perfix, при необходимости сначала форматируя раздел.
///
/// Имя пользователя и пароли записываются в `/etc/users`, а домашний
/// каталог создаётся как `/home/<username>`.
pub fn install_with_format(
    partition_number: usize,
    format: bool,
    username: &[u8],
    password: &[u8],
    super_password: &[u8],
    timezone_minutes: i32,
    locale: &[u8],
) -> Result<(), InstallError> {
    let kernel = kernel_payload().ok_or(InstallError::NoPayload)?;
    let boot_image = boot_image_payload().ok_or(InstallError::NoPayload)?;
    let core_image = core_image_payload().ok_or(InstallError::NoPayload)?;
    let shell = shell_payload();
    let toybox = toybox_payload();
    let musl = musl_payload();
    let tedit = marked_payload(TEDIT_MAGIC);
    let pfpak = marked_payload(PFPAK_MAGIC);
    let pdesk = marked_payload(PDESK_MAGIC);

    if boot_image.len() < 512 {
        return Err(InstallError::NoPayload);
    }

    let partition = find_partition(partition_number, !format)?;

    if partition.partition_type == 0xEE
        || is_extended_type(partition.partition_type)
    {
        return Err(InstallError::PartitionNotFound);
    }
    let core_sectors = ((core_image.len() + 511) / 512) as u32;
    let core_end = CORE_IMAGE_LBA
        .checked_add(core_sectors)
        .ok_or(InstallError::NoGap)?;

    // Читаем текущий MBR заранее: установка на GPT-диск или диск без
    // достаточного промежутка после MBR должна быть отклонена до записи.
    let mut mbr = [0u8; 512];
    crate::block::read_sector(partition.device, 0, &mut mbr)
        .map_err(|_| InstallError::NotMbr)?;
    validate_mbr_gap(&mbr, core_end)?;

    if core_end > partition.start_lba {
        return Err(InstallError::NoGap);
    }

    // Разрушительное форматирование выполняется только после всех
    // проверок, чтобы ошибка установки не уничтожила файловую систему.
    let disk_device = AtaDevice::new(partition.device);

    if format {
        crate::fs::ext4::format_ext4(
            &disk_device,
            partition.start_lba,
            partition.sectors,
        )
        .map_err(|_| InstallError::FormatFailed)?;
    }

    // Сначала ядро: если запись не удалась, загрузчик не тронут.
    let filesystem = Ext4::mount_read_write(
        &disk_device,
        partition.start_lba,
        partition.sectors,
    )
    .map_err(|_| InstallError::MountFailed)?;

    filesystem
        .write_file_path(KERNEL_PATH, kernel)
        .map_err(|_| InstallError::KernelWriteFailed)?;

    // Проверяем, что ядро действительно читается из установленной ФС:
    // повреждённый старый inode не должен дать молча неверный файл,
    // который GRUB потом откажется загружать.
    if !verify_file_contents(&filesystem, KERNEL_PATH, kernel) {
        return Err(InstallError::KernelWriteFailed);
    }

    // Меню установленной системы. Раньше режим задавался только
    // заголовком Multiboot, и на старых видеокартах нельзя было выбрать
    // безопасное разрешение. Теперь core.img загружает этот конфиг.
    filesystem
        .ensure_directory_path(b"/boot/grub")
        .map_err(|_| InstallError::GrubConfigWriteFailed)?;
    filesystem
        .write_file_path(b"/boot/grub/grub.cfg", INSTALLED_GRUB_CONFIG)
        .map_err(|_| InstallError::GrubConfigWriteFailed)?;

    let mut boot_sector = [0u8; 512];
    boot_sector.copy_from_slice(&boot_image[..512]);

    // Сохраняем disk signature, зарезервированные байты и таблицу разделов.
    boot_sector[440..512].copy_from_slice(&mbr[440..512]);
    boot_sector[510] = 0x55;
    boot_sector[511] = 0xAA;

    // core.img лежит сразу после MBR; загрузка идёт с текущего диска.
    boot_sector[BOOT_IMAGE_CORE_LBA_OFFSET..BOOT_IMAGE_CORE_LBA_OFFSET + 8]
        .copy_from_slice(&(CORE_IMAGE_LBA as u64).to_le_bytes());
    boot_sector[BOOT_IMAGE_DRIVE_OFFSET] = 0xff;

    crate::block::write_sector(partition.device, 0, &boot_sector)
        .map_err(|_| InstallError::BootWriteFailed)?;

    write_core_image(partition.device, core_image)?;

    // Учётные записи и домашний каталог. Без них установленная система
    // загрузилась бы в режиме root без входа.
    filesystem
        .ensure_directory_path(b"/etc")
        .map_err(|_| InstallError::AccountsWriteFailed)?;

    if !crate::auth::valid_username(username) {
        return Err(InstallError::InvalidCredentials);
    }

    let mut accounts = [0u8; 512];
    let accounts_len = crate::auth::build_accounts(
        username,
        password,
        super_password,
        &mut accounts,
    )
    .ok_or(InstallError::InvalidCredentials)?;

    filesystem
        .write_file_path(b"/etc/users", &accounts[..accounts_len])
        .map_err(|_| InstallError::AccountsWriteFailed)?;

    let mut passwd = [0u8; 256];
    let passwd_len = crate::auth::build_passwd(username, &mut passwd)
        .ok_or(InstallError::InvalidCredentials)?;
    filesystem
        .write_file_path(b"/etc/passwd", &passwd[..passwd_len])
        .map_err(|_| InstallError::AccountsWriteFailed)?;

    let mut group = [0u8; 128];
    let group_len = crate::auth::build_group(username, &mut group)
        .ok_or(InstallError::InvalidCredentials)?;
    filesystem
        .write_file_path(b"/etc/group", &group[..group_len])
        .map_err(|_| InstallError::AccountsWriteFailed)?;

    // Пользовательская POSIX-оболочка /bin/sh, если она передана
    // установочным носителем отдельным Multiboot-модулем.
    if let Some(shell) = shell {
        filesystem
            .ensure_directory_path(b"/bin")
            .map_err(|_| InstallError::SystemFilesWriteFailed)?;
        filesystem
            .write_file_path(b"/bin/sh", shell)
            .map_err(|_| InstallError::SystemFilesWriteFailed)?;
        filesystem
            .set_mode_path(b"/bin/sh", 0o755)
            .map_err(|_| InstallError::SystemFilesWriteFailed)?;
    }

    // Toybox и статический тулчейн musl из Multiboot-модулей ISO.
    if let Some(toybox) = toybox {
        install_toybox(&filesystem, toybox)
            .map_err(|_| InstallError::SystemFilesWriteFailed)?;
    }
    if let Some(musl) = musl {
        install_musl(&filesystem, musl)
            .map_err(|_| InstallError::SystemFilesWriteFailed)?;
    }

    // Пользовательские программы Perfix: tedit, pfpak и pdesk.
    for (path, data) in [
        (&b"/bin/tedit"[..], tedit),
        (&b"/bin/pfpak"[..], pfpak),
        (&b"/bin/pdesk"[..], pdesk),
    ] {
        if let Some(data) = data {
            filesystem
                .ensure_directory_path(b"/bin")
                .map_err(|_| InstallError::SystemFilesWriteFailed)?;
            filesystem
                .write_file_path(path, data)
                .map_err(|_| InstallError::SystemFilesWriteFailed)?;
            filesystem
                .set_mode_path(path, 0o755)
                .map_err(|_| InstallError::SystemFilesWriteFailed)?;
        }
    }

    // Часовой пояс, выбранный при установке. Ядро читает его при
    // следующей загрузке, поэтому часы сразу показывают местное время.
    let mut timezone = [0u8; 16];
    let mut timezone_len = crate::rtc::format_timezone(timezone_minutes, &mut timezone);
    timezone[timezone_len] = b'\n';
    timezone_len += 1;

    filesystem
        .write_file_path(b"/etc/timezone", &timezone[..timezone_len])
        .map_err(|_| InstallError::SystemFilesWriteFailed)?;
    crate::rtc::set_timezone_minutes(timezone_minutes);

    // Язык интерфейса. Неизвестный код не пишем: при загрузке он всё
    // равно означал бы английский, а так файл остаётся корректным.
    if crate::locale::valid(locale) {
        let mut locale_file = [0u8; 3];
        locale_file[..2].copy_from_slice(&locale[..2]);
        locale_file[2] = b'\n';
        filesystem
            .write_file_path(crate::locale::PATH, &locale_file)
            .map_err(|_| InstallError::SystemFilesWriteFailed)?;
    }

    filesystem
        .ensure_directory_path(b"/home")
        .map_err(|_| InstallError::AccountsWriteFailed)?;

    let mut home = [0u8; 64];
    let mut home_len = 0usize;

    for &byte in b"/home/" {
        home[home_len] = byte;
        home_len += 1;
    }

    for &byte in username {
        home[home_len] = byte;
        home_len += 1;
    }

    filesystem
        .ensure_directory_path(&home[..home_len])
        .map_err(|_| InstallError::AccountsWriteFailed)?;
    filesystem
        .set_owner_path(&home[..home_len], 1000, 1000)
        .map_err(|_| InstallError::AccountsWriteFailed)?;

    // Репозиторий pfpak по умолчанию. Без этого файла установленная
    // система не знает, откуда ставить пакеты, хотя ISO его и не требует.
    filesystem
        .ensure_directory_path(b"/etc/pfpak")
        .map_err(|_| InstallError::SystemFilesWriteFailed)?;

    filesystem
        .write_file_path(REPO_LIST_PATH, REPO_LIST_CONTENT)
        .map_err(|_| InstallError::SystemFilesWriteFailed)?;

    filesystem
        .write_file_path(REPO_ARCH_PATH, REPO_ARCH_CONTENT)
        .map_err(|_| InstallError::SystemFilesWriteFailed)?;

    // Базовый пакет perfix: установленная система сразу знает, что ядро
    // /perfix.elf принадлежит пакету perfix 0.4.2 от Densikasrv.
    filesystem
        .ensure_directory_path(PERFIX_PACKAGE_DIR)
        .map_err(|_| InstallError::SystemFilesWriteFailed)?;

    filesystem
        .write_file_path(PERFIX_MANIFEST_PATH, PERFIX_MANIFEST)
        .map_err(|_| InstallError::SystemFilesWriteFailed)?;

    // Корневые сертификаты: ядро доверяет встроенному набору, а этот
    // PEM-бандл нужен остальным программам на установленной системе.
    filesystem
        .ensure_directory_path(b"/etc/ssl/certs")
        .map_err(|_| InstallError::SystemFilesWriteFailed)?;

    let bundle_size = crate::tls::ca_bundle_size();
    if bundle_size == 0 {
        return Err(InstallError::SystemFilesWriteFailed);
    }

    let mark = crate::arena::mark();
    let bundle = match crate::arena::allocate(bundle_size, 16) {
        Some(bundle) => bundle,
        None => {
            crate::arena::release(mark);
            return Err(InstallError::SystemFilesWriteFailed);
        }
    };

    let bundle_len = match crate::tls::write_ca_bundle(bundle) {
        Some(length) => length,
        None => {
            crate::arena::release(mark);
            return Err(InstallError::SystemFilesWriteFailed);
        }
    };

    let result = filesystem.write_file_path(CA_BUNDLE_PATH, &bundle[..bundle_len]);
    crate::arena::release(mark);
    result.map_err(|_| InstallError::SystemFilesWriteFailed)?;

    // Маркер успешной установки: при загрузке с диска система увидит его
    // и уберёт установщик из CLI и GUI.
    filesystem
        .write_file_path(SUCCESS_MARKER, SUCCESS_TEXT)
        .map_err(|_| InstallError::MarkerWriteFailed)?;

    let _ = crate::block::flush(partition.device);

    Ok(())
}

fn push_decimal(out: &mut [u8; 80], length: &mut usize, value: usize) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;
    let mut value = value;

    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 && count < digits.len() {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
    }

    while count > 0 {
        count -= 1;

        if *length < out.len() {
            out[*length] = digits[count];
            *length += 1;
        }
    }
}

fn push_text(out: &mut [u8; 80], length: &mut usize, text: &[u8]) {
    for &byte in text {
        if *length >= out.len() {
            return;
        }

        out[*length] = byte;
        *length += 1;
    }
}

fn parse_number(input: &[u8]) -> Option<usize> {
    if input.is_empty() {
        return None;
    }

    let mut value = 0usize;

    for &byte in input {
        if !byte.is_ascii_digit() {
            return None;
        }

        value = value
            .checked_mul(10)?
            .checked_add((byte - b'0') as usize)?;
    }

    Some(value)
}

fn print_targets(row: usize) -> usize {
    let mut list = [InstallTarget::EMPTY; MAX_TARGETS];
    let count = targets(&mut list);

    let payload_ready = kernel_payload().is_some()
        && boot_image_payload().is_some()
        && core_image_payload().is_some();

    crate::vga::print_at(
        row,
        0,
        if payload_ready {
            b"Installer payload: ready"
        } else {
            b"Installer payload: missing (boot from ISO)"
        },
    );
    crate::vga::print_at(row + 1, 0, b"Install targets (format option erases data):");

    if count == 0 {
        crate::vga::print_at(row + 2, 0, b"No partitions found");
        return 3;
    }

    for (index, target) in list[..count].iter().enumerate() {
        let mut line = [b' '; 80];
        let mut length = 0usize;

        push_text(&mut line, &mut length, b"Partition ");
        push_decimal(&mut line, &mut length, target.number);
        push_text(
            &mut line,
            &mut length,
            if target.ext4 { b"  ext4   " } else { b"  other  " },
        );
        push_decimal(&mut line, &mut length, (target.sectors / 2048) as usize);
        push_text(&mut line, &mut length, b" MiB");

        crate::vga::print_at(row + 2 + index, 0, &line[..length]);
    }

    count + 2
}

/// Команда оболочки `mkfs.ext4 <номер>`.
pub fn mkfs_shell_command(argument: &[u8], row: usize) -> usize {
    let Some(number) = parse_number(argument) else {
        crate::vga::print_at(row, 0, b"Usage: mkfs.ext4 <partition number>");
        return 1;
    };

    if !crate::auth::is_elevated() {
        crate::vga::print_at(row, 0, b"Permission denied. Use elev mkfs.ext4.");
        return 1;
    }

    crate::vga::print_at(row, 0, b"Formatting partition as ext4...");

    match format_partition(number) {
        Ok(()) => {
            crate::vga::print_at(row + 1, 0, b"Format complete: ext4 filesystem created");
            2
        }
        Err(error) => {
            crate::vga::print_at(row + 1, 0, b"Format failed: ");
            crate::vga::print_at(row + 1, 15, error.message());
            2
        }
    }
}

/// Команда оболочки `install [номер]` и `setup [номер]`.
pub fn shell_command(argument: &[u8], row: usize) -> usize {
    if argument.is_empty() {
        return print_targets(row);
    }

    let mut tokens = argument
        .split(|&byte| byte == b' ' || byte == b'\t')
        .filter(|token| !token.is_empty());

    let number = match tokens.next().and_then(parse_number) {
        Some(number) => number,
        None => {
            crate::vga::print_at(
                row,
                0,
                b"Usage: install <partition number> [format]",
            );
            return 1;
        }
    };

    let mut format = false;

    for token in tokens {
        if token.eq_ignore_ascii_case(b"format") {
            format = true;
        } else {
            crate::vga::print_at(
                row,
                0,
                b"Usage: install <partition number> [format]",
            );
            return 1;
        }
    }

    if !crate::auth::is_elevated() {
        crate::vga::print_at(row, 0, b"Permission denied. Use elev install.");
        return 1;
    }

    let Some(credentials) = crate::auth::prompt_new_credentials(row) else {
        crate::vga::print_at(
            row,
            0,
            b"install: enter credentials in the console or use the GUI installer",
        );
        return 1;
    };

    let mut base = row + credentials.rows;

    // Часовой пояс: Enter оставляет текущий, иначе GMT+3 / GMT+3:30.
    let mut zone_prompt = [b' '; 80];
    let mut prompt_len = 0usize;

    for &byte in b"Time zone [" {
        zone_prompt[prompt_len] = byte;
        prompt_len += 1;
    }

    prompt_len += crate::rtc::format_timezone(
        crate::rtc::timezone_minutes(),
        &mut zone_prompt[prompt_len..],
    );

    for &byte in b"] (Enter for current): " {
        zone_prompt[prompt_len] = byte;
        prompt_len += 1;
    }

    let timezone_minutes;

    loop {
        let mut zone_text = [0u8; 24];
        let zone_len = crate::auth::read_line(
            &zone_prompt[..prompt_len],
            false,
            &mut zone_text,
            &mut base,
        );

        if zone_len == 0 {
            timezone_minutes = crate::rtc::timezone_minutes();
            break;
        }

        if let Some(minutes) = crate::rtc::parse_timezone(&zone_text[..zone_len]) {
            timezone_minutes = minutes;
            break;
        }

        crate::vga::print_at(base, 0, b"Use GMT+3 or GMT+3:30.");
        base += 1;
    }

    if format {
        crate::vga::print_at(base, 0, b"Formatting partition and installing Perfix...");
    } else {
        crate::vga::print_at(base, 0, b"Installing Perfix to ext4 partition...");
    }

    match install_with_format(
        number,
        format,
        &credentials.username[..credentials.username_len],
        &credentials.password[..credentials.password_len],
        &credentials.super_password[..credentials.super_password_len],
        timezone_minutes,
        crate::locale::code(),
    ) {
        Ok(()) => {
            crate::vga::print_at(
                base + 1,
                0,
                if format {
                    b"Installation complete: ext4 formatted, kernel and GRUB written"
                } else {
                    b"Installation complete: /perfix.elf and GRUB are written"
                },
            );
            crate::vga::print_at(base + 2, 0, b"Reboot the computer to start Perfix");
            base.saturating_sub(row) + 3
        }
        Err(error) => {
            crate::vga::print_at(base + 1, 0, b"Install failed: ");
            crate::vga::print_at(base + 1, 15, error.message());
            base.saturating_sub(row) + 2
        }
    }
}
