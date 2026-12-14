// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Разбор Multiboot 2 information structure.
//!
//! Формат: заголовок `total_size` + `reserved`, затем теги, выровненные
//! по 8 байт. Каждый тег начинается с `type` и `size` (размер включает
//! сам заголовок тега). Разбираются только нужные на этапе загрузки
//! теги: имя загрузчика, память, карта памяти, модули и framebuffer.

use core::str;

const TAG_END: u32 = 0;
const TAG_BOOTLOADER: u32 = 2;
const TAG_MODULE: u32 = 3;
const TAG_BASIC_MEMINFO: u32 = 4;
const TAG_MMAP: u32 = 6;
const TAG_FRAMEBUFFER: u32 = 8;
const TAG_ACPI_OLD: u32 = 14;
const TAG_ACPI_NEW: u32 = 15;
const TAG_EFI64: u32 = 11;

/// Линейный framebuffer, выбранный загрузчиком.
#[derive(Clone, Copy)]
pub struct Framebuffer {
    pub address: u64,
    pub pitch: u32,
    pub width: u32,
    pub height: u32,
    pub bpp: u8,
    pub kind: u8,
    pub red_position: u8,
    pub red_size: u8,
    pub green_position: u8,
    pub green_size: u8,
    pub blue_position: u8,
    pub blue_size: u8,
}

/// Сведения, собранные из тегов Multiboot 2.
pub struct Info {
    pub total_ram_kb: u64,
    pub bootloader: Option<&'static str>,
    pub framebuffer: Option<Framebuffer>,
    pub modules: usize,
    /// ACPI root table (XSDT/RSDT) и размер её записи.
    pub acpi_root: Option<(u64, usize)>,
    /// Таблица EFI System Table (только при UEFI-загрузке).
    pub efi_system_table: Option<u64>,
}

fn read_u32(base: *const u8, offset: usize) -> u32 {
    unsafe { (base.add(offset) as *const u32).read_unaligned() }
}

fn read_u64(base: *const u8, offset: usize) -> u64 {
    unsafe { (base.add(offset) as *const u64).read_unaligned() }
}

fn string_at(base: *const u8, offset: usize, length: usize) -> Option<&'static str> {
    let bytes = unsafe { core::slice::from_raw_parts(base.add(offset), length) };
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());

    str::from_utf8(&bytes[..end]).ok()
}

/// Разбирает структуру по физическому адресу.
pub fn parse(address: u64) -> Option<Info> {
    if address == 0 {
        return None;
    }

    let base = address as *const u8;
    let total_size = read_u32(base, 0) as usize;

    if total_size < 16 {
        return None;
    }

    let mut info = Info {
        total_ram_kb: 0,
        bootloader: None,
        framebuffer: None,
        modules: 0,
        acpi_root: None,
        efi_system_table: None,
    };

    let mut offset = 8usize;

    while offset + 8 <= total_size {
        let kind = read_u32(base, offset);
        let size = read_u32(base, offset + 4) as usize;

        if size < 8 || offset + size > total_size {
            break;
        }

        let tag = unsafe { base.add(offset) };

        match kind {
            TAG_END => break,

            TAG_BOOTLOADER => {
                info.bootloader = string_at(tag, 8, size - 8);
            }

            TAG_MODULE => {
                info.modules += 1;
            }

            TAG_BASIC_MEMINFO => {
                if size >= 16 {
                    let lower = read_u32(tag, 8) as u64;
                    let upper = read_u32(tag, 12) as u64;

                    if info.total_ram_kb == 0 {
                        info.total_ram_kb = lower + upper;
                    }
                }
            }

            TAG_MMAP => {
                if size >= 16 {
                    let entry_size = read_u32(tag, 8) as usize;
                    let entries_end = offset + size;

                    if entry_size >= 24 {
                        let mut entry = offset + 16;
                        let mut total = 0u64;

                        while entry + entry_size <= entries_end {
                            let region_type = read_u32(base, entry + 16);

                            if region_type == 1 {
                                total = total.saturating_add(read_u64(base, entry + 8));
                            }

                            entry += entry_size;
                        }

                        // Карта памяти точнее, чем basic meminfo.
                        if total > 0 {
                            info.total_ram_kb = total / 1024;
                        }
                    }
                }
            }

            TAG_FRAMEBUFFER => {
                if size >= 32 {
                    let mut framebuffer = Framebuffer {
                        address: read_u64(tag, 8),
                        pitch: read_u32(tag, 16),
                        width: read_u32(tag, 20),
                        height: read_u32(tag, 24),
                        bpp: unsafe { tag.add(28).read() },
                        kind: unsafe { tag.add(29).read() },
                        // По умолчанию — обычный 32-битный RGB.
                        red_position: 16,
                        red_size: 8,
                        green_position: 8,
                        green_size: 8,
                        blue_position: 0,
                        blue_size: 8,
                    };

                    // Для type 1 (RGB) за смещением 32 идут позиции и
                    // размеры цветовых полей.
                    if size >= 38 && framebuffer.kind == 1 {
                        framebuffer.red_position = unsafe { tag.add(32).read() };
                        framebuffer.red_size = unsafe { tag.add(33).read() };
                        framebuffer.green_position = unsafe { tag.add(34).read() };
                        framebuffer.green_size = unsafe { tag.add(35).read() };
                        framebuffer.blue_position = unsafe { tag.add(36).read() };
                        framebuffer.blue_size = unsafe { tag.add(37).read() };
                    }

                    info.framebuffer = Some(framebuffer);
                }
            }

            TAG_EFI64 => {
                if size >= 16 {
                    info.efi_system_table = Some(read_u32(tag, 8) as u64);
                }
            }

            TAG_ACPI_NEW => {
                // Тег содержит копию RSDP 2.0 (36 байт) после заголовка.
                if size >= 44 && unsafe { core::slice::from_raw_parts(tag.add(8), 8) } == b"RSD PTR " {
                    let revision = unsafe { tag.add(8 + 15).read() };

                    if revision >= 2 {
                        let root = read_u64(tag, 8 + 24);
                        info.acpi_root = Some((root, 8));
                    }
                }
            }

            TAG_ACPI_OLD => {
                if size >= 28 && unsafe { core::slice::from_raw_parts(tag.add(8), 8) } == b"RSD PTR " {
                    let root = read_u32(tag, 8 + 16) as u64;
                    info.acpi_root = Some((root, 4));
                }
            }

            _ => {}
        }

        offset = (offset + size + 7) & !7;
    }

    Some(info)
}
