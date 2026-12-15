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
const SYS_ACCESS: u32 = 33;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETUID: u32 = 23;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETGID: u32 = 46;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETUID: u32 = 24;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETGID: u32 = 47;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETEUID: u32 = 49;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETEGID: u32 = 50;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_UMASK: u32 = 60;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FCHMOD: u32 = 94;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FCHOWN: u32 = 95;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_CHOWN: u32 = 182;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_LINK: u32 = 9;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_RENAME: u32 = 38;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SYMLINK: u32 = 83;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_READLINK: u32 = 85;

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

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn access(path: *const c_char, mode: c_int) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_ACCESS, path as usize, mode as usize, 0)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fchmod(fd: c_int, mode: u32) -> c_int {
    let result = unsafe {
        syscall3(SYS_FCHMOD, fd as usize, mode as usize, 0)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn chown(
    path: *const c_char,
    owner: u32,
    group: u32,
) -> c_int {
    unsafe { owner_call(SYS_CHOWN, path, owner, group) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fchown(fd: c_int, owner: u32, group: u32) -> c_int {
    let result = unsafe {
        syscall3(SYS_FCHOWN, fd as usize, owner as usize, group as usize)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe fn owner_call(
    number: u32,
    path: *const c_char,
    owner: u32,
    group: u32,
) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(number, path as usize, owner as usize, group as usize)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn umask(mask: u32) -> u32 {
    unsafe { syscall1(SYS_UMASK, mask as usize) as u32 }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getuid() -> u32 {
    unsafe { syscall1(SYS_GETUID, 0) as u32 }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn geteuid() -> u32 {
    unsafe { syscall1(SYS_GETEUID, 0) as u32 }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getgid() -> u32 {
    unsafe { syscall1(SYS_GETGID, 0) as u32 }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getegid() -> u32 {
    unsafe { syscall1(SYS_GETEGID, 0) as u32 }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setuid(uid: u32) -> c_int {
    let result = unsafe { syscall1(SYS_SETUID, uid as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setgid(gid: u32) -> c_int {
    let result = unsafe { syscall1(SYS_SETGID, gid as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn link(
    old_path: *const c_char,
    new_path: *const c_char,
) -> c_int {
    unsafe { two_path_call(SYS_LINK, old_path, new_path) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rename(
    old_path: *const c_char,
    new_path: *const c_char,
) -> c_int {
    unsafe { two_path_call(SYS_RENAME, old_path, new_path) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn symlink(
    target: *const c_char,
    link_path: *const c_char,
) -> c_int {
    unsafe { two_path_call(SYS_SYMLINK, target, link_path) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn readlink(
    path: *const c_char,
    buffer: *mut c_char,
    size: usize,
) -> isize {
    if path.is_null() || buffer.is_null() {
        unsafe {
            crate::errno::errno = EINVAL;
        }
        return -1;
    }

    let result = unsafe {
        syscall3(SYS_READLINK, path as usize, buffer as usize, size)
    };

    if result < 0 && result >= -4095 {
        from_syscall(result)
    } else {
        result
    }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe fn two_path_call(
    number: u32,
    first: *const c_char,
    second: *const c_char,
) -> c_int {
    if first.is_null() || second.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(number, first as usize, second as usize, 0)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    0
}
