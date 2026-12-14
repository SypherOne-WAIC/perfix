// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Низкоуровневые системные вызовы Perfix (`int 0x80`).
//!
//! Соглашение об именах и номерах совпадает с Linux i386.

/// Номера вызовов совпадают с Linux для соответствующей архитектуры.
#[cfg(target_arch = "x86_64")]
mod numbers {
    pub const SYS_EXIT: u32 = 60;
    pub const SYS_READ: u32 = 0;
    pub const SYS_WRITE: u32 = 1;
    pub const SYS_OPEN: u32 = 2;
    pub const SYS_CLOSE: u32 = 3;
    pub const SYS_LSEEK: u32 = 8;
    pub const SYS_BRK: u32 = 12;
    pub const SYS_GETTIMEOFDAY: u32 = 96;
}

#[cfg(target_arch = "aarch64")]
mod numbers {
    pub const SYS_EXIT: u32 = 93;
    pub const SYS_READ: u32 = 63;
    pub const SYS_WRITE: u32 = 64;
    pub const SYS_OPEN: u32 = 56; // openat
    pub const SYS_CLOSE: u32 = 57;
    pub const SYS_LSEEK: u32 = 62;
    pub const SYS_BRK: u32 = 214;
    pub const SYS_GETTIMEOFDAY: u32 = 169;
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
mod numbers {
    pub const SYS_EXIT: u32 = 1;
    pub const SYS_READ: u32 = 3;
    pub const SYS_WRITE: u32 = 4;
    pub const SYS_OPEN: u32 = 5;
    pub const SYS_CLOSE: u32 = 6;
    pub const SYS_LSEEK: u32 = 19;
    pub const SYS_BRK: u32 = 45;
    pub const SYS_GETTIMEOFDAY: u32 = 78;
}

pub use numbers::{
    SYS_BRK, SYS_CLOSE, SYS_EXIT, SYS_GETTIMEOFDAY, SYS_LSEEK, SYS_OPEN,
    SYS_READ, SYS_WRITE,
};
/// Графический вызов SDK PDesk.
pub const SYS_PDESK: u32 = 0x500;
/// Неблокирующий вывод PCM-звука.
pub const SYS_AUDIO: u32 = 0x502;

/// Вызов с пятью аргументами (только i386): int 0x80.
///
/// ESI/EDI нельзя указывать операндами inline asm (LLVM их резервирует),
/// поэтому используется небольшая ассемблерная обёртка.
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
core::arch::global_asm!(
    ".global __perfix_syscall5",
    "__perfix_syscall5:",
    "push ebp",
    "mov ebp, esp",
    "push ebx",
    "push esi",
    "push edi",
    "mov eax, [ebp + 8]",
    "mov ebx, [ebp + 12]",
    "mov ecx, [ebp + 16]",
    "mov edx, [ebp + 20]",
    "mov esi, [ebp + 24]",
    "mov edi, [ebp + 28]",
    "int 0x80",
    "pop edi",
    "pop esi",
    "pop ebx",
    "pop ebp",
    "ret",
);

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe extern "C" {
    fn __perfix_syscall5(
        number: u32,
        a: usize,
        b: usize,
        c: usize,
        d: usize,
        e: usize,
    ) -> isize;
}

pub unsafe fn syscall5(number: u32, a: usize, b: usize, c: usize, d: usize, e: usize) -> isize {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        unsafe { __perfix_syscall5(number, a, b, c, d, e) }
    }

    #[cfg(target_arch = "x86_64")]
    {
        let result: i64;

        unsafe {
            core::arch::asm!(
                "int 0x80",
                inlateout("rax") number as i64 => result,
                in("rdi") a,
                in("rsi") b,
                in("rdx") c,
                in("r10") d,
                in("r8") e,
                options(nostack),
            );
        }

        result as isize
    }

    #[cfg(target_arch = "aarch64")]
    {
        let _ = (number, a, b, c, d, e);
        -38
    }
}

/// Универсальный вызов с тремя аргументами.
///
/// На i386 указатели 32-битные, на x86_64 — 64-битные; сигнатура общая,
/// поэтому аргументы передаются как `usize`.
#[inline(always)]
pub unsafe fn syscall3(number: u32, a: usize, b: usize, c: usize) -> isize {
    #[cfg(target_arch = "x86_64")]
    {
        let result: i64;

        unsafe {
            core::arch::asm!(
                "int 0x80",
                inlateout("rax") number as i64 => result,
                in("rdi") a,
                in("rsi") b,
                in("rdx") c,
                options(nostack),
            );
        }

        result as isize
    }

    #[cfg(target_arch = "aarch64")]
    {
        let result: i64;

        unsafe {
            core::arch::asm!(
                "svc #0",
                inlateout("x0") a as i64 => result,
                in("x1") b,
                in("x2") c,
                in("x8") number as u64,
                options(nostack),
            );
        }

        result as isize
    }

    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result: i32;

        unsafe {
            core::arch::asm!(
                "int 0x80",
                inlateout("eax") number as i32 => result,
                in("ebx") a as u32,
                in("ecx") b as u32,
                in("edx") c as u32,
            );
        }

        result as isize
    }
}

/// Открывает файл. На aarch64 это `openat(AT_FDCWD, path, flags, mode)`.
#[inline(always)]
pub unsafe fn open_call(path: usize, flags: usize, mode: usize) -> isize {
    #[cfg(target_arch = "aarch64")]
    {
        let result: i64;

        unsafe {
            core::arch::asm!(
                "svc #0",
                inlateout("x0") -100i64 => result,
                in("x1") path,
                in("x2") flags,
                in("x3") mode,
                in("x8") SYS_OPEN as u64,
                options(nostack),
            );
        }

        result as isize
    }

    #[cfg(not(target_arch = "aarch64"))]
    {
        unsafe { syscall3(SYS_OPEN, path, flags, mode) }
    }
}

/// Вызов без аргументов.
#[inline(always)]
pub unsafe fn syscall0(number: u32) -> isize {
    unsafe { syscall3(number, 0, 0, 0) }
}

/// Вызов с одним аргументом.
#[inline(always)]
pub unsafe fn syscall1(number: u32, a: usize) -> isize {
    unsafe { syscall3(number, a, 0, 0) }
}

/// Вызов с двумя аргументами.
#[inline(always)]
pub unsafe fn syscall2(number: u32, a: usize, b: usize) -> isize {
    unsafe { syscall3(number, a, b, 0) }
}

/// `brk`: возвращает текущую границу кучи.
pub unsafe fn brk(address: usize) -> usize {
    unsafe { syscall1(SYS_BRK, address) as usize }
}
