// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Минимальные системные вызовы для ring-3 pfpak.

const SYS_EXIT: u32 = 1;
const SYS_WRITE: u32 = 4;
const SYS_OPEN: u32 = 5;
const SYS_CLOSE: u32 = 6;
const SYS_CHMOD: u32 = 15;
const SYS_MKDIR: u32 = 39;
const SYS_RMDIR: u32 = 40;
const SYS_UNLINK: u32 = 10;
const SYS_READ: u32 = 3;
const SYS_STAT64: u32 = 195;
const SYS_GETDENTS64: u32 = 220;

#[inline(always)]
pub unsafe fn syscall3(number: u32, a: usize, b: usize, c: usize) -> isize {
    let result: i32;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("eax") number as i32 => result,
            in("ebx") a as u32,
            in("ecx") b as u32,
            in("edx") c as u32,
            options(nostack),
        );
    }
    result as isize
}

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

#[inline(always)]
pub unsafe fn syscall5(
    number: u32,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    e: usize,
) -> isize {
    unsafe { __perfix_syscall5(number, a, b, c, d, e) }
}

pub fn write_line(text: &[u8]) -> Result<(), &'static [u8]> {
    unsafe {
        let result = syscall3(SYS_WRITE, 1, text.as_ptr() as usize, text.len());
        if result < 0 {
            return Err(b"I/O error");
        }
        if result as usize != text.len() {
            return write_line(&text[result as usize..]);
        }
        let newline = [b'\n'];
        let result = syscall3(SYS_WRITE, 1, newline.as_ptr() as usize, 1);
        let _ = result;
    }
    Ok(())
}

pub unsafe fn exit(code: i32) -> ! {
    unsafe {
        syscall3(SYS_EXIT, code as usize, 0, 0);
    }
    loop {
        unsafe { core::arch::asm!("hlt", options(nomem, nostack, preserves_flags)) }
    }
}

/// Возвращает fd или отрицательный errno.
pub fn open(path: &[u8], flags: u32, mode: u32) -> isize {
    let mut buffer = [0u8; 512];
    if path.len() + 1 > buffer.len() {
        return -36;
    }
    buffer[..path.len()].copy_from_slice(path);
    buffer[path.len()] = 0;
    unsafe { syscall3(SYS_OPEN, buffer.as_ptr() as usize, flags as usize, mode as usize) }
}

pub fn close(fd: i32) -> isize {
    unsafe { syscall3(SYS_CLOSE, fd as usize, 0, 0) }
}

pub fn read(fd: i32, buffer: &mut [u8]) -> isize {
    unsafe { syscall3(SYS_READ, fd as usize, buffer.as_ptr() as usize, buffer.len()) }
}

pub fn write(fd: i32, buffer: &[u8]) -> isize {
    unsafe { syscall3(SYS_WRITE, fd as usize, buffer.as_ptr() as usize, buffer.len()) }
}

pub fn stat64(path: &[u8], out: &mut [u8; 96]) -> isize {
    let mut buffer = [0u8; 512];
    if path.len() + 1 > buffer.len() {
        return -36;
    }
    buffer[..path.len()].copy_from_slice(path);
    buffer[path.len()] = 0;
    unsafe { syscall3(SYS_STAT64, buffer.as_ptr() as usize, out.as_mut_ptr() as usize, 0) }
}

pub fn mkdir(path: &[u8], mode: u32) -> isize {
    let mut buffer = [0u8; 512];
    if path.len() + 1 > buffer.len() {
        return -36;
    }
    buffer[..path.len()].copy_from_slice(path);
    buffer[path.len()] = 0;
    unsafe { syscall3(SYS_MKDIR, buffer.as_ptr() as usize, mode as usize, 0) }
}

pub fn rmdir(path: &[u8]) -> isize {
    let mut buffer = [0u8; 512];
    if path.len() + 1 > buffer.len() {
        return -36;
    }
    buffer[..path.len()].copy_from_slice(path);
    buffer[path.len()] = 0;
    unsafe { syscall3(SYS_RMDIR, buffer.as_ptr() as usize, 0, 0) }
}

pub fn unlink(path: &[u8]) -> isize {
    let mut buffer = [0u8; 512];
    if path.len() + 1 > buffer.len() {
        return -36;
    }
    buffer[..path.len()].copy_from_slice(path);
    buffer[path.len()] = 0;
    unsafe { syscall3(SYS_UNLINK, buffer.as_ptr() as usize, 0, 0) }
}

pub fn chmod(path: &[u8], mode: u32) -> isize {
    let mut buffer = [0u8; 512];
    if path.len() + 1 > buffer.len() {
        return -36;
    }
    buffer[..path.len()].copy_from_slice(path);
    buffer[path.len()] = 0;
    unsafe { syscall3(SYS_CHMOD, buffer.as_ptr() as usize, mode as usize, 0) }
}

pub fn getdents64(fd: i32, buffer: &mut [u8]) -> isize {
    unsafe { syscall3(SYS_GETDENTS64, fd as usize, buffer.as_mut_ptr() as usize, buffer.len()) }
}
