// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Процессы, `exec*` и окружение (`unistd.h`, `stdlib.h`).

use core::ffi::{c_char, c_int};

use crate::alloc::{malloc, realloc};
use crate::errno::{
    fail, from_syscall, EACCES, EINVAL, ELOOP, ENOENT, ENOEXEC, ENOMEM, ENOTDIR,
    EOVERFLOW,
};
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
use crate::errno::ENOSYS;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
use crate::syscall::{syscall2, syscall3};

unsafe extern "C" {
    static mut environ: *mut *mut c_char;
    fn getenv(name: *const c_char) -> *const c_char;
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_FORK: u32 = 2;
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
const SYS_EXECVE: u32 = 11;

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fork() -> c_int {
    let result = unsafe { syscall2(SYS_FORK, 0, 0) };

    if result < 0 {
        return from_syscall(result) as c_int;
    }

    result as c_int
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fork() -> c_int {
    fail(ENOSYS)
}

/// `execve(path, argv, envp)`: заменяет текущий образ программы.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn execve(
    path: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let result = unsafe {
            syscall3(
                SYS_EXECVE,
                path as usize,
                argv as usize,
                envp as usize,
            )
        };

        if result < 0 {
            return from_syscall(result) as c_int;
        }

        0
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (path, argv, envp);
        fail(ENOSYS)
    }
}

/// `execv(path, argv)`: запускает файл с текущим окружением.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn execv(
    path: *const c_char,
    argv: *const *const c_char,
) -> c_int {
    let envp = unsafe { environ as *const *const c_char };
    unsafe { execve(path, argv, envp) }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe fn c_length(pointer: *const c_char) -> usize {
    let mut length = 0usize;

    if pointer.is_null() {
        return 0;
    }

    unsafe {
        while *pointer.add(length) != 0 {
            length += 1;
        }
    }

    length
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe fn join_path(
    directory: &[u8],
    file: &[u8],
    output: &mut [u8],
) -> Option<usize> {
    let mut length = 0usize;

    if !directory.is_empty() {
        for &byte in directory {
            if length >= output.len() {
                return None;
            }
            output[length] = byte;
            length += 1;
        }

        if output[length - 1] != b'/' {
            if length >= output.len() {
                return None;
            }
            output[length] = b'/';
            length += 1;
        }
    }

    for &byte in file {
        if length >= output.len() {
            return None;
        }
        output[length] = byte;
        length += 1;
    }

    if length >= output.len() {
        return None;
    }

    output[length] = 0;
    Some(length)
}

/// `execvp(file, argv)`: ищет файл в `PATH`, если в имени нет `/`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn execvp(
    file: *const c_char,
    argv: *const *const c_char,
) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        if file.is_null() {
            return fail(EINVAL);
        }

        let file_len = unsafe { c_length(file) };
        let file_bytes = unsafe {
            core::slice::from_raw_parts(file as *const u8, file_len)
        };

        if file_bytes.contains(&b'/') {
            return unsafe { execv(file, argv) };
        }

        let path_pointer = unsafe { getenv(b"PATH\0".as_ptr() as *const c_char) };
        let path_bytes: &[u8] = if path_pointer.is_null() {
            b"/bin:/usr/bin"
        } else {
            let length = unsafe { c_length(path_pointer) };
            unsafe { core::slice::from_raw_parts(path_pointer as *const u8, length) }
        };

        let envp = unsafe { environ as *const *const c_char };
        let mut buffer = [0u8; 512];
        let mut saw_eacces = false;
        let mut saved_errno = ENOENT;

        for component in path_bytes.split(|&byte| byte == b':') {
            if unsafe { join_path(component, file_bytes, &mut buffer) }.is_none() {
                saved_errno = crate::errno::ENAMETOOLONG;
                continue;
            }

            let result = unsafe {
                execve(
                    buffer.as_ptr() as *const c_char,
                    argv,
                    envp,
                )
            };
            if result == 0 {
                return 0;
            }

            let code = unsafe { crate::errno::errno };
            match code {
                ENOENT | ENOTDIR | ELOOP | EOVERFLOW => {
                    if saved_errno == ENOENT {
                        saved_errno = code;
                    }
                }
                ENOEXEC => {
                    // Файл найден, но не является исполняемым ELF.
                    return -1;
                }
                EACCES => {
                    saw_eacces = true;
                }
                _ => {
                    return -1;
                }
            }
        }

        unsafe {
            crate::errno::errno = if saw_eacces { EACCES } else { saved_errno };
        }
        -1
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (file, argv);
        fail(ENOSYS)
    }
}

/// Собственное хранилище массива `environ` после его изменения.
static mut OWNED_ENV: *mut *mut c_char = core::ptr::null_mut();
static mut ENV_CAPACITY: usize = 0;

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe fn count_env(array: *mut *mut c_char) -> usize {
    if array.is_null() {
        return 0;
    }

    let mut count = 0usize;

    unsafe {
        while !(*array.add(count)).is_null() {
            count += 1;
        }
    }

    count
}

/// Делает `environ` редактируемым массивом с запасом `extra` слотов.
#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe fn ensure_owned_env(extra: usize) -> bool {
    let current = unsafe { environ };
    let owned = unsafe { OWNED_ENV };

    if owned.is_null() || current != owned {
        // Массив мог быть заменён пользователем: копируем его заново.
        let count = unsafe { count_env(current) };
        let capacity = (count + extra + 1).max(8);
        let pointer = unsafe {
            malloc(capacity * core::mem::size_of::<*mut c_char>())
                as *mut *mut c_char
        };
        if pointer.is_null() {
            unsafe { crate::errno::errno = ENOMEM };
            return false;
        }

        if count > 0 {
            unsafe {
                for index in 0..count {
                    *pointer.add(index) = *current.add(index);
                }
            }
        }
        unsafe {
            *pointer.add(count) = core::ptr::null_mut();
            OWNED_ENV = pointer;
            ENV_CAPACITY = capacity;
            environ = pointer;
        }
        return true;
    }

    let count = unsafe { count_env(current) };
    let needed = count + extra + 1;

    if needed <= unsafe { ENV_CAPACITY } {
        return true;
    }

    let capacity = (needed + 8).max(unsafe { ENV_CAPACITY } * 2);
    let pointer = unsafe {
        realloc(
            owned as *mut u8,
            capacity * core::mem::size_of::<*mut c_char>(),
        ) as *mut *mut c_char
    };
    if pointer.is_null() {
        unsafe { crate::errno::errno = ENOMEM };
        return false;
    }

    unsafe {
        OWNED_ENV = pointer;
        ENV_CAPACITY = capacity;
        environ = pointer;
    }
    true
}

/// Сравнивает имя переменной с записью вида `NAME=...`.
unsafe fn entry_matches(entry: *const c_char, name: &[u8]) -> bool {
    if entry.is_null() {
        return false;
    }

    unsafe {
        for (index, &byte) in name.iter().enumerate() {
            if *entry.add(index) as u8 != byte {
                return false;
            }
        }
        *entry.add(name.len()) as u8 == b'='
    }
}

#[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
unsafe fn find_env_index(name: &[u8]) -> Option<usize> {
    let array = unsafe { environ };
    if array.is_null() {
        return None;
    }

    let mut index = 0usize;
    loop {
        let entry = unsafe { *array.add(index) };
        if entry.is_null() {
            return None;
        }
        if unsafe { entry_matches(entry, name) } {
            return Some(index);
        }
        index += 1;
    }
}

/// Проверяет имя переменной окружения и возвращает его длину.
unsafe fn validate_env_name(name: *const c_char, length: &mut usize) -> bool {
    if name.is_null() {
        unsafe { crate::errno::errno = EINVAL };
        return false;
    }

    let mut len = 0usize;
    loop {
        let byte = unsafe { *name.add(len) as u8 };
        if byte == 0 {
            break;
        }
        if byte == b'=' {
            unsafe { crate::errno::errno = EINVAL };
            return false;
        }
        len += 1;
    }

    if len == 0 {
        unsafe { crate::errno::errno = EINVAL };
        return false;
    }

    *length = len;
    true
}

/// `setenv(name, value, overwrite)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setenv(
    name: *const c_char,
    value: *const c_char,
    overwrite: c_int,
) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let mut name_len = 0usize;
        if !unsafe { validate_env_name(name, &mut name_len) } {
            return -1;
        }
        if value.is_null() {
            return fail(EINVAL);
        }

        let value_len = unsafe { c_length(value) };
        let name_bytes = unsafe {
            core::slice::from_raw_parts(name as *const u8, name_len)
        };

        if let Some(index) = unsafe { find_env_index(name_bytes) } {
            if overwrite == 0 {
                return 0;
            }

            let total = match name_len
                .checked_add(1)
                .and_then(|v| v.checked_add(value_len))
                .and_then(|v| v.checked_add(1))
            {
                Some(total) => total,
                None => return fail(ENOMEM),
            };
            let entry = unsafe { malloc(total) };
            if entry.is_null() {
                return fail(ENOMEM);
            }
            unsafe {
                core::ptr::copy_nonoverlapping(name as *const u8, entry, name_len);
                *entry.add(name_len) = b'=';
                core::ptr::copy_nonoverlapping(
                    value as *const u8,
                    entry.add(name_len + 1),
                    value_len,
                );
                *entry.add(name_len + 1 + value_len) = 0;
                // Замена существующей записи не меняет длину массива,
                // поэтому можно писать прямо в текущий `environ`.
                let array = environ;
                *array.add(index) = entry as *mut c_char;
            }
            return 0;
        }

        if !unsafe { ensure_owned_env(1) } {
            return -1;
        }

        let total = match name_len
            .checked_add(1)
            .and_then(|v| v.checked_add(value_len))
            .and_then(|v| v.checked_add(1))
        {
            Some(total) => total,
            None => return fail(ENOMEM),
        };
        let entry = unsafe { malloc(total) };
        if entry.is_null() {
            return fail(ENOMEM);
        }

        unsafe {
            core::ptr::copy_nonoverlapping(name as *const u8, entry, name_len);
            *entry.add(name_len) = b'=';
            core::ptr::copy_nonoverlapping(
                value as *const u8,
                entry.add(name_len + 1),
                value_len,
            );
            *entry.add(name_len + 1 + value_len) = 0;

            let array = OWNED_ENV;
            let count = count_env(array);
            *array.add(count) = entry as *mut c_char;
            *array.add(count + 1) = core::ptr::null_mut();
        }
        0
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = (name, value, overwrite);
        fail(ENOSYS)
    }
}

/// `unsetenv(name)`: удаляет все записи с указанным именем.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn unsetenv(name: *const c_char) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        let mut name_len = 0usize;
        if !unsafe { validate_env_name(name, &mut name_len) } {
            return -1;
        }
        let name_bytes = unsafe {
            core::slice::from_raw_parts(name as *const u8, name_len)
        };

        let array = unsafe { environ };
        if array.is_null() {
            return 0;
        }

        let mut read = 0usize;
        let mut write = 0usize;
        unsafe {
            loop {
                let entry = *array.add(read);
                if entry.is_null() {
                    break;
                }
                if !entry_matches(entry, name_bytes) {
                    *array.add(write) = entry;
                    write += 1;
                }
                read += 1;
            }
            *array.add(write) = core::ptr::null_mut();
        }
        0
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = name;
        fail(ENOSYS)
    }
}

/// `putenv(string)`: добавляет строку `NAME=value` без копирования.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn putenv(string: *mut c_char) -> c_int {
    #[cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]
    {
        if string.is_null() {
            return fail(EINVAL);
        }

        let mut name_len = 0usize;
        loop {
            let byte = unsafe { *string.add(name_len) as u8 };
            if byte == 0 || byte == b'=' {
                break;
            }
            name_len += 1;
        }

        if name_len == 0 || unsafe { *string.add(name_len) as u8 } != b'=' {
            return fail(EINVAL);
        }

        let name_bytes = unsafe {
            core::slice::from_raw_parts(string as *const u8, name_len)
        };

        if let Some(index) = unsafe { find_env_index(name_bytes) } {
            let array = unsafe { environ };
            unsafe {
                *array.add(index) = string;
            }
            return 0;
        }

        if !unsafe { ensure_owned_env(1) } {
            return -1;
        }

        unsafe {
            let array = OWNED_ENV;
            let count = count_env(array);
            *array.add(count) = string;
            *array.add(count + 1) = core::ptr::null_mut();
        }
        0
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let _ = string;
        fail(ENOSYS)
    }
}
