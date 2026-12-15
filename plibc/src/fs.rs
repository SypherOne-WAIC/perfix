// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Файловые и каталоговые вызовы POSIX поверх Linux i386 ABI.

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
use core::ffi::{c_char, c_int, c_void};

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
use crate::errno::{fail, from_syscall, EINVAL, ENOMEM, ERANGE};
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
use crate::syscall::{syscall1, syscall3};

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_UNLINK: u32 = 10;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_CHDIR: u32 = 12;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_CHMOD: u32 = 15;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_MKDIR: u32 = 39;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_RMDIR: u32 = 40;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETCWD: u32 = 183;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_STAT64: u32 = 195;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_LSTAT64: u32 = 196;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FSTAT64: u32 = 197;

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe extern "C" {
    fn malloc(size: usize) -> *mut u8;
    fn free(pointer: *mut u8);
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe fn path_call(number: u32, path: *const c_char, argument: usize) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe { syscall3(number, path as usize, argument, 0) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stat(
    path: *const c_char,
    buffer: *mut c_void,
) -> c_int {
    if path.is_null() || buffer.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_STAT64, path as usize, buffer as usize, 0)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lstat(
    path: *const c_char,
    buffer: *mut c_void,
) -> c_int {
    if path.is_null() || buffer.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_LSTAT64, path as usize, buffer as usize, 0)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fstat(fd: c_int, buffer: *mut c_void) -> c_int {
    if buffer.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_FSTAT64, fd as usize, buffer as usize, 0)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn chmod(path: *const c_char, mode: u32) -> c_int {
    unsafe { path_call(SYS_CHMOD, path, mode as usize) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mkdir(path: *const c_char, mode: u32) -> c_int {
    unsafe { path_call(SYS_MKDIR, path, mode as usize) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn unlink(path: *const c_char) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe { syscall1(SYS_UNLINK, path as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rmdir(path: *const c_char) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe { syscall1(SYS_RMDIR, path as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn chdir(path: *const c_char) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe { syscall1(SYS_CHDIR, path as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getcwd(
    mut buffer: *mut c_char,
    size: usize,
) -> *mut c_char {
    let allocated = buffer.is_null();

    if allocated {
        buffer = unsafe { malloc(size.max(2)) } as *mut c_char;

        if buffer.is_null() {
            unsafe {
                crate::errno::errno = ENOMEM;
            }
            return core::ptr::null_mut();
        }
    }

    if size < 1 {
        if allocated {
            unsafe { free(buffer as *mut u8) };
        }
        unsafe {
            crate::errno::errno = ERANGE;
        }
        return core::ptr::null_mut();
    }

    let result = unsafe {
        syscall3(SYS_GETCWD, buffer as usize, size, 0)
    };

    // Адрес буфера в user space может иметь установленный старший бит,
    // поэтому ошибкой считаем только диапазон -4095..-1.
    if result < 0 && result >= -4095 {
        from_syscall(result);
        if allocated {
            unsafe { free(buffer as *mut u8) };
        }
        return core::ptr::null_mut();
    }

    buffer
}
