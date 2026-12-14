// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Минимальный разбор плоского дерева устройств (FDT/DTB).

fn be32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_string<'a>(data: &'a [u8], offset: usize) -> Option<&'a [u8]> {
    let tail = data.get(offset..)?;
    let end = tail.iter().position(|&byte| byte == 0)?;
    Some(&tail[..end])
}

fn align4(value: usize) -> usize {
    value.wrapping_add(3) & !3
}

/// Полный размер DTB в байтах (заголовок FDT).
pub fn total_size(data: &[u8]) -> Option<usize> {
    if be32(data, 0)? != 0xd00d_feed {
        return None;
    }

    Some(be32(data, 4)? as usize)
}

/// Возвращает (base, size) первого узла `memory`.
pub fn memory(data: &[u8]) -> Option<(u64, u64)> {
    if be32(data, 0)? != 0xd00d_feed {
        return None;
    }

    let struct_offset = be32(data, 8)? as usize;
    let strings_offset = be32(data, 12)? as usize;
    let struct_size = be32(data, 36)? as usize;
    let end = struct_offset.checked_add(struct_size)?;
    let mut position = struct_offset;
    let mut depth = 0usize;
    let mut is_memory = false;

    while position + 4 <= end && position + 4 <= data.len() {
        let token = be32(data, position)?;
        position += 4;

        match token {
            1 => {
                // FDT_BEGIN_NODE: имя выровнено на 4 байта.
                let name = read_string(data, position)?;
                let length = align4(name.len() + 1);
                position = position.checked_add(length)?;
                depth += 1;

                if name == b"memory" || name.starts_with(b"memory@") {
                    is_memory = true;
                }
            }
            2 => {
                // FDT_END_NODE
                if depth == 0 {
                    return None;
                }

                depth -= 1;
                is_memory = false;
            }
            3 => {
                // FDT_PROP
                let length = be32(data, position)? as usize;
                let name_offset = be32(data, position + 4)? as usize;
                position += 8;
                let name = read_string(data, strings_offset + name_offset)?;
                let value = data.get(position..position + length)?;
                position = position.checked_add(align4(length))?;

                if is_memory && name == b"reg" {
                    // ARM virt: #address-cells = 2, #size-cells = 2.
                    // Две 32-битные ячейки big-endian образуют u64.
                    if length >= 16 {
                        let base = u64::from_be_bytes([
                            value[0], value[1], value[2], value[3],
                            value[4], value[5], value[6], value[7],
                        ]);
                        let size = u64::from_be_bytes([
                            value[8], value[9], value[10], value[11],
                            value[12], value[13], value[14], value[15],
                        ]);
                        return Some((base, size));
                    }

                    if length >= 8 {
                        let base = u32::from_be_bytes([value[0], value[1], value[2], value[3]]) as u64;
                        let size = u32::from_be_bytes([value[4], value[5], value[6], value[7]]) as u64;
                        return Some((base, size));
                    }
                }
            }
            4 => {}
            9 => return None,
            _ => return None,
        }
    }

    None
}

/// Возвращает модель платы из корневого узла `/model`.
pub fn model(data: &[u8]) -> Option<&[u8]> {
    if be32(data, 0)? != 0xd00d_feed {
        return None;
    }

    let struct_offset = be32(data, 8)? as usize;
    let strings_offset = be32(data, 12)? as usize;
    let struct_size = be32(data, 36)? as usize;
    let end = struct_offset.checked_add(struct_size)?;
    let mut position = struct_offset;
    let mut depth = 0usize;

    while position + 4 <= end && position + 4 <= data.len() {
        let token = be32(data, position)?;
        position += 4;

        match token {
            1 => {
                let name = read_string(data, position)?;
                position = position.checked_add(align4(name.len() + 1))?;
                depth += 1;
            }
            2 => {
                depth = depth.checked_sub(1)?;
            }
            3 => {
                let length = be32(data, position)? as usize;
                let name_offset = be32(data, position + 4)? as usize;
                position += 8;
                let name = read_string(data, strings_offset + name_offset)?;
                let value = data.get(position..position + length)?;
                position = position.checked_add(align4(length))?;

                if depth == 1 && name == b"model" {
                    return Some(value.split(|&byte| byte == 0).next().unwrap_or(value));
                }
            }
            4 => {}
            9 => return None,
            _ => return None,
        }
    }

    None
}
