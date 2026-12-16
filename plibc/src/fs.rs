// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Файловые и каталоговые вызовы POSIX поверх Linux i386 ABI.

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
use core::ffi::{c_char, c_int, c_void};

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
use crate::errno::{fail, from_syscall, EINVAL, ENOMEM, ERANGE};
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
use crate::syscall::{syscall1, syscall3, syscall5};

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
const SYS_GETPID: u32 = 20;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETPPID: u32 = 64;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETPGRP: u32 = 65;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETSID: u32 = 66;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETPGID: u32 = 57;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETPGID: u32 = 132;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETSID: u32 = 147;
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
const SYS_SETREUID: u32 = 70;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETREGID: u32 = 71;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETRESUID: u32 = 164;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETRESUID: u32 = 165;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETRESGID: u32 = 170;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETRESGID: u32 = 171;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_GETGROUPS: u32 = 205;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETGROUPS: u32 = 206;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETFSUID: u32 = 215;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SETFSGID: u32 = 216;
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
const SYS_MKDIRAT: u32 = 296;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FCHOWNAT: u32 = 298;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FSTATAT64: u32 = 300;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_UNLINKAT: u32 = 301;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_RENAMEAT: u32 = 302;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_LINKAT: u32 = 303;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_SYMLINKAT: u32 = 304;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_READLINKAT: u32 = 305;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_STATX: u32 = 383;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FACCESSAT2: u32 = 439;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FCHMODAT2: u32 = 452;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_TRUNCATE: u32 = 92;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FTRUNCATE: u32 = 93;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FCHDIR: u32 = 133;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_LCHOWN: u32 = 198;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_UTIME: u32 = 30;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_UTIMES: u32 = 271;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FUTIMESAT: u32 = 299;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_UTIMENSAT: u32 = 320;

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
pub unsafe extern "C" fn getpid() -> c_int {
    unsafe { syscall1(SYS_GETPID, 0) as c_int }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getppid() -> c_int {
    unsafe { syscall1(SYS_GETPPID, 0) as c_int }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getpgrp() -> c_int {
    unsafe { syscall1(SYS_GETPGRP, 0) as c_int }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getpgid(pid: c_int) -> c_int {
    let result = unsafe { syscall1(SYS_GETPGID, pid as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    result as c_int
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getsid(pid: c_int) -> c_int {
    let result = unsafe { syscall1(SYS_GETSID, pid as usize) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    result as c_int
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setpgid(pid: c_int, pgid: c_int) -> c_int {
    let result = unsafe {
        syscall3(SYS_SETPGID, pid as usize, pgid as usize, 0)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setsid() -> c_int {
    let result = unsafe { syscall1(SYS_SETSID, 0) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    result as c_int
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setpgrp() -> c_int {
    unsafe { setpgid(0, 0) }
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
pub unsafe extern "C" fn setreuid(ruid: u32, euid: u32) -> c_int {
    let result = unsafe {
        syscall3(SYS_SETREUID, ruid as usize, euid as usize, 0)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setregid(rgid: u32, egid: u32) -> c_int {
    let result = unsafe {
        syscall3(SYS_SETREGID, rgid as usize, egid as usize, 0)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn seteuid(euid: u32) -> c_int {
    unsafe { setreuid(u32::MAX, euid) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setegid(egid: u32) -> c_int {
    unsafe { setregid(u32::MAX, egid) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setresuid(ruid: u32, euid: u32, suid: u32) -> c_int {
    let result = unsafe {
        syscall3(
            SYS_SETRESUID,
            ruid as usize,
            euid as usize,
            suid as usize,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setresgid(rgid: u32, egid: u32, sgid: u32) -> c_int {
    let result = unsafe {
        syscall3(
            SYS_SETRESGID,
            rgid as usize,
            egid as usize,
            sgid as usize,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getresuid(
    ruid: *mut u32,
    euid: *mut u32,
    suid: *mut u32,
) -> c_int {
    let result = unsafe {
        syscall3(
            SYS_GETRESUID,
            ruid as usize,
            euid as usize,
            suid as usize,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getresgid(
    rgid: *mut u32,
    egid: *mut u32,
    sgid: *mut u32,
) -> c_int {
    let result = unsafe {
        syscall3(
            SYS_GETRESGID,
            rgid as usize,
            egid as usize,
            sgid as usize,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getgroups(size: c_int, list: *mut u32) -> c_int {
    if size < 0 {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_GETGROUPS, size as usize, list as usize, 0)
    };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    result as c_int
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setgroups(size: usize, list: *const u32) -> c_int {
    let result = unsafe {
        syscall3(SYS_SETGROUPS, size, list as usize, 0)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setfsuid(fsuid: u32) -> u32 {
    unsafe { syscall1(SYS_SETFSUID, fsuid as usize) as u32 }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setfsgid(fsgid: u32) -> u32 {
    unsafe { syscall1(SYS_SETFSGID, fsgid as usize) as u32 }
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

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
fn at_dirfd(dirfd: c_int) -> usize {
    dirfd as isize as usize
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe fn at_result_int(result: isize) -> c_int {
    if result < 0 {
        from_syscall(result) as c_int
    } else {
        0
    }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fstatat(
    dirfd: c_int,
    path: *const c_char,
    buffer: *mut c_void,
    flags: c_int,
) -> c_int {
    if path.is_null() || buffer.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall5(
            SYS_FSTATAT64,
            at_dirfd(dirfd),
            path as usize,
            buffer as usize,
            flags as usize,
            0,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn statx(
    dirfd: c_int,
    path: *const c_char,
    flags: c_int,
    mask: u32,
    buffer: *mut c_void,
) -> c_int {
    if path.is_null() || buffer.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall5(
            SYS_STATX,
            at_dirfd(dirfd),
            path as usize,
            flags as usize,
            mask as usize,
            buffer as usize,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fchmodat(
    dirfd: c_int,
    path: *const c_char,
    mode: u32,
    flags: c_int,
) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall5(
            SYS_FCHMODAT2,
            at_dirfd(dirfd),
            path as usize,
            mode as usize,
            flags as usize,
            0,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mkdirat(
    dirfd: c_int,
    path: *const c_char,
    mode: u32,
) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_MKDIRAT, at_dirfd(dirfd), path as usize, mode as usize)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fchownat(
    dirfd: c_int,
    path: *const c_char,
    owner: u32,
    group: u32,
    flags: c_int,
) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall5(
            SYS_FCHOWNAT,
            at_dirfd(dirfd),
            path as usize,
            owner as usize,
            group as usize,
            flags as usize,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn unlinkat(
    dirfd: c_int,
    path: *const c_char,
    flags: c_int,
) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_UNLINKAT, at_dirfd(dirfd), path as usize, flags as usize)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn renameat(
    old_dirfd: c_int,
    old_path: *const c_char,
    new_dirfd: c_int,
    new_path: *const c_char,
) -> c_int {
    if old_path.is_null() || new_path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall5(
            SYS_RENAMEAT,
            at_dirfd(old_dirfd),
            old_path as usize,
            at_dirfd(new_dirfd),
            new_path as usize,
            0,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn linkat(
    old_dirfd: c_int,
    old_path: *const c_char,
    new_dirfd: c_int,
    new_path: *const c_char,
    flags: c_int,
) -> c_int {
    if old_path.is_null() || new_path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall5(
            SYS_LINKAT,
            at_dirfd(old_dirfd),
            old_path as usize,
            at_dirfd(new_dirfd),
            new_path as usize,
            flags as usize,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn symlinkat(
    target: *const c_char,
    dirfd: c_int,
    path: *const c_char,
) -> c_int {
    if target.is_null() || path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_SYMLINKAT, target as usize, at_dirfd(dirfd), path as usize)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn readlinkat(
    dirfd: c_int,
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
        syscall5(
            SYS_READLINKAT,
            at_dirfd(dirfd),
            path as usize,
            buffer as usize,
            size,
            0,
        )
    };

    if result < 0 && result >= -4095 {
        from_syscall(result)
    } else {
        result
    }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn faccessat(
    dirfd: c_int,
    path: *const c_char,
    mode: c_int,
    flags: c_int,
) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall5(
            SYS_FACCESSAT2,
            at_dirfd(dirfd),
            path as usize,
            mode as usize,
            flags as usize,
            0,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn truncate(
    path: *const c_char,
    length: core::ffi::c_long,
) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }
    if length < 0 {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_TRUNCATE, path as usize, length as usize, 0)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ftruncate(
    fd: c_int,
    length: core::ffi::c_long,
) -> c_int {
    if length < 0 {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_FTRUNCATE, fd as usize, length as usize, 0)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fchdir(fd: c_int) -> c_int {
    let result = unsafe { syscall3(SYS_FCHDIR, fd as usize, 0, 0) };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lchown(
    path: *const c_char,
    owner: u32,
    group: u32,
) -> c_int {
    unsafe { owner_call(SYS_LCHOWN, path, owner, group) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn utime(
    path: *const c_char,
    times: *const c_void,
) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_UTIME, path as usize, times as usize, 0)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn utimes(
    path: *const c_char,
    times: *const c_void,
) -> c_int {
    if path.is_null() {
        return fail(EINVAL);
    }

    let result = unsafe {
        syscall3(SYS_UTIMES, path as usize, times as usize, 0)
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn futimesat(
    dirfd: c_int,
    path: *const c_char,
    times: *const c_void,
) -> c_int {
    let result = unsafe {
        syscall5(
            SYS_FUTIMESAT,
            at_dirfd(dirfd),
            path as usize,
            times as usize,
            0,
            0,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn utimensat(
    dirfd: c_int,
    path: *const c_char,
    times: *const c_void,
    flags: c_int,
) -> c_int {
    let result = unsafe {
        syscall5(
            SYS_UTIMENSAT,
            at_dirfd(dirfd),
            path as usize,
            times as usize,
            flags as usize,
            0,
        )
    };
    unsafe { at_result_int(result) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn futimens(
    fd: c_int,
    times: *const c_void,
) -> c_int {
    let result = unsafe {
        syscall5(
            SYS_UTIMENSAT,
            fd as isize as usize,
            0,
            times as usize,
            0,
            0,
        )
    };
    unsafe { at_result_int(result) }
}
