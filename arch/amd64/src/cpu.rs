// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! CPUID-обёртки, которые ожидают `fetch` и `mtrr`.

pub fn cpuid(leaf: u32) -> (u32, u32, u32, u32) {
    let result = core::arch::x86_64::__cpuid(leaf);
    (result.eax, result.ebx, result.ecx, result.edx)
}

fn copy_trimmed(raw: &[u8], out: &mut [u8]) -> usize {
    let mut length = 0;

    for &byte in raw {
        if byte == 0 || length >= out.len() {
            break;
        }

        out[length] = byte;
        length += 1;
    }

    length
}

pub fn vendor(out: &mut [u8]) -> usize {
    let (_, ebx, ecx, edx) = cpuid(0);
    let mut raw = [0u8; 12];

    raw[0..4].copy_from_slice(&ebx.to_le_bytes());
    raw[4..8].copy_from_slice(&edx.to_le_bytes());
    raw[8..12].copy_from_slice(&ecx.to_le_bytes());

    copy_trimmed(&raw, out)
}

pub fn brand(out: &mut [u8]) -> usize {
    let (max_leaf, _, _, _) = cpuid(0x8000_0000);

    if max_leaf < 0x8000_0004 {
        return vendor(out);
    }

    let mut raw = [0u8; 48];

    for (index, leaf) in (0x8000_0002u32..=0x8000_0004).enumerate() {
        let (eax, ebx, ecx, edx) = cpuid(leaf);
        let offset = index * 16;
        raw[offset..offset + 4].copy_from_slice(&eax.to_le_bytes());
        raw[offset + 4..offset + 8].copy_from_slice(&ebx.to_le_bytes());
        raw[offset + 8..offset + 12].copy_from_slice(&ecx.to_le_bytes());
        raw[offset + 12..offset + 16].copy_from_slice(&edx.to_le_bytes());
    }

    // Убираем ведущие пробелы.
    let start = raw.iter().position(|&b| b != b' ' && b != 0).unwrap_or(0);

    copy_trimmed(&raw[start..], out)
}
