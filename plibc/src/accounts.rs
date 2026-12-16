// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Учётные записи POSIX (`pwd.h`, `grp.h`) и `getlogin`.
//!
//! Файлы `/etc/passwd` и `/etc/group` разбираются штатными средствами
//! VFS: строки вида `name:passwd:uid:gid:gecos:dir:shell` и
//! `name:passwd:gid:member,member`. Возвращаемые указатели ссылаются на
//! статическое хранилище библиотеки и действительны до следующего
//! вызова соответствующего семейства.

#![cfg(all(not(target_arch = "x86_64"), not(target_arch = "aarch64")))]

use core::ffi::{c_char, c_int};
use core::ptr;

use crate::alloc::{free, malloc, realloc};
use crate::errno::{errno, from_syscall, EINVAL, ENOMEM};
use crate::syscall::{open_call, syscall3, SYS_CLOSE, SYS_READ};

const PASSWD_PATH: &[u8] = b"/etc/passwd\0";
const GROUP_PATH: &[u8] = b"/etc/group\0";
const STORAGE_SIZE: usize = 1024;
const MAX_GROUP_MEMBERS: usize = 64;
const MAX_FILE_SIZE: usize = 64 * 1024;

#[repr(C)]
pub struct Passwd {
    pub pw_name: *mut c_char,
    pub pw_passwd: *mut c_char,
    pub pw_uid: u32,
    pub pw_gid: u32,
    pub pw_gecos: *mut c_char,
    pub pw_dir: *mut c_char,
    pub pw_shell: *mut c_char,
}

#[repr(C)]
pub struct Group {
    pub gr_name: *mut c_char,
    pub gr_passwd: *mut c_char,
    pub gr_gid: u32,
    pub gr_mem: *mut *mut c_char,
}

static mut PASSWD_ENTRY: Passwd = Passwd {
    pw_name: ptr::null_mut(),
    pw_passwd: ptr::null_mut(),
    pw_uid: 0,
    pw_gid: 0,
    pw_gecos: ptr::null_mut(),
    pw_dir: ptr::null_mut(),
    pw_shell: ptr::null_mut(),
};

static mut PASSWD_STORAGE: [u8; STORAGE_SIZE] = [0; STORAGE_SIZE];

static mut GROUP_ENTRY: Group = Group {
    gr_name: ptr::null_mut(),
    gr_passwd: ptr::null_mut(),
    gr_gid: 0,
    gr_mem: ptr::null_mut(),
};

static mut GROUP_STORAGE: [u8; STORAGE_SIZE] = [0; STORAGE_SIZE];
static mut GROUP_MEMBERS: [*mut c_char; MAX_GROUP_MEMBERS] =
    [ptr::null_mut(); MAX_GROUP_MEMBERS];

static mut PASSWD_DATA: *mut u8 = ptr::null_mut();
static mut PASSWD_LENGTH: usize = 0;
static mut PASSWD_POSITION: usize = 0;
static mut PASSWD_LOADED: bool = false;

static mut GROUP_DATA: *mut u8 = ptr::null_mut();
static mut GROUP_LENGTH: usize = 0;
static mut GROUP_POSITION: usize = 0;
static mut GROUP_LOADED: bool = false;

static mut LOGIN_NAME: [u8; 64] = [0; 64];

enum PasswdQuery<'a> {
    Name(&'a [u8]),
    Uid(u32),
}

enum GroupQuery<'a> {
    Name(&'a [u8]),
    Gid(u32),
}

/// Читает файл целиком в кучу, ограничивая размер `MAX_FILE_SIZE`.
unsafe fn read_all(path: &[u8]) -> Option<(*mut u8, usize)> {
    let result = unsafe { open_call(path.as_ptr() as usize, 0, 0) };
    if result < 0 {
        from_syscall(result);
        return None;
    }
    let fd = result as c_int;

    let mut capacity = 1024usize;
    let mut data = unsafe { malloc(capacity) };
    if data.is_null() {
        unsafe {
            let _ = syscall3(SYS_CLOSE, fd as usize, 0, 0);
        }
        return None;
    }

    let mut length = 0usize;
    loop {
        if length == capacity {
            if capacity >= MAX_FILE_SIZE {
                break;
            }
            let new_capacity = (capacity * 2).min(MAX_FILE_SIZE);
            let grown = unsafe { realloc(data, new_capacity) };
            if grown.is_null() {
                unsafe {
                    let _ = syscall3(SYS_CLOSE, fd as usize, 0, 0);
                    free(data);
                    errno = ENOMEM;
                }
                return None;
            }
            data = grown;
            capacity = new_capacity;
        }

        let want = capacity - length;
        let read = unsafe {
            syscall3(
                SYS_READ,
                fd as usize,
                data.add(length) as usize,
                want,
            )
        };
        if read < 0 {
            unsafe {
                from_syscall(read);
                let _ = syscall3(SYS_CLOSE, fd as usize, 0, 0);
                free(data);
            }
            return None;
        }
        if read == 0 {
            break;
        }
        length += read as usize;
    }

    let close = unsafe { syscall3(SYS_CLOSE, fd as usize, 0, 0) };
    if close < 0 {
        from_syscall(close);
    }

    Some((data, length))
}

/// Возвращает границы следующей строки и сдвигает позицию.
unsafe fn next_line_bounds(
    data: *const u8,
    length: usize,
    position: &mut usize,
) -> Option<(usize, usize)> {
    if *position >= length {
        return None;
    }

    let start = *position;
    let mut end = start;
    while end < length && unsafe { *data.add(end) } != b'\n' {
        end += 1;
    }
    *position = if end < length { end + 1 } else { length };

    if end > start && unsafe { *data.add(end - 1) } == b'\r' {
        end -= 1;
    }

    Some((start, end))
}

/// Разбивает строку по `:` и требует ровно `required` полей.
fn split_fields(
    line: &[u8],
    fields: &mut [(usize, usize); 8],
    required: usize,
) -> bool {
    let mut count = 0usize;
    let mut start = 0usize;

    for index in 0..=line.len() {
        if index == line.len() || line[index] == b':' {
            if count >= fields.len() {
                return false;
            }
            fields[count] = (start, index);
            count += 1;
            start = index + 1;
        }
    }

    count == required
}

fn parse_u32(input: &[u8]) -> Option<u32> {
    if input.is_empty() {
        return None;
    }

    let mut value = 0u32;
    for &byte in input {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?;
        value = value.checked_add((byte - b'0') as u32)?;
    }
    Some(value)
}

/// Копирует поле в статическое хранилище с завершающим нулём.
unsafe fn store_field(
    storage: *mut u8,
    offset: &mut usize,
    field: &[u8],
) -> Option<*mut c_char> {
    if field.len() + 1 > STORAGE_SIZE - *offset {
        return None;
    }

    let destination = unsafe { storage.add(*offset) };
    unsafe {
        ptr::copy_nonoverlapping(field.as_ptr(), destination, field.len());
        *destination.add(field.len()) = 0;
    }
    *offset += field.len() + 1;
    Some(destination as *mut c_char)
}

unsafe fn parse_passwd_line(line: &[u8]) -> bool {
    let mut fields = [(0usize, 0usize); 8];
    if !split_fields(line, &mut fields, 7) {
        return false;
    }

    let name = &line[fields[0].0..fields[0].1];
    if name.is_empty() {
        return false;
    }
    let Some(uid) = parse_u32(&line[fields[2].0..fields[2].1]) else {
        return false;
    };
    let Some(gid) = parse_u32(&line[fields[3].0..fields[3].1]) else {
        return false;
    };

    let storage = ptr::addr_of_mut!(PASSWD_STORAGE) as *mut u8;
    let mut offset = 0usize;
    let mut pointers = [ptr::null_mut::<c_char>(); 7];
    for (index, field) in fields.iter().take(7).enumerate() {
        let bytes = &line[field.0..field.1];
        let Some(pointer) = (unsafe { store_field(storage, &mut offset, bytes) })
        else {
            return false;
        };
        pointers[index] = pointer;
    }

    let entry = ptr::addr_of_mut!(PASSWD_ENTRY);
    unsafe {
        (*entry).pw_name = pointers[0];
        (*entry).pw_passwd = pointers[1];
        (*entry).pw_uid = uid;
        (*entry).pw_gid = gid;
        (*entry).pw_gecos = pointers[4];
        (*entry).pw_dir = pointers[5];
        (*entry).pw_shell = pointers[6];
    }
    true
}

unsafe fn parse_group_line(line: &[u8]) -> bool {
    let mut fields = [(0usize, 0usize); 8];
    if !split_fields(line, &mut fields, 4) {
        return false;
    }

    let name = &line[fields[0].0..fields[0].1];
    if name.is_empty() {
        return false;
    }
    let Some(gid) = parse_u32(&line[fields[2].0..fields[2].1]) else {
        return false;
    };

    let storage = ptr::addr_of_mut!(GROUP_STORAGE) as *mut u8;
    let mut offset = 0usize;
    let Some(group_name) =
        (unsafe { store_field(storage, &mut offset, name) })
    else {
        return false;
    };
    let password = &line[fields[1].0..fields[1].1];
    let Some(group_password) =
        (unsafe { store_field(storage, &mut offset, password) })
    else {
        return false;
    };

    let members = ptr::addr_of_mut!(GROUP_MEMBERS) as *mut *mut c_char;
    let member_field = &line[fields[3].0..fields[3].1];
    let mut member_count = 0usize;
    if !member_field.is_empty() {
        for part in member_field.split(|&byte| byte == b',') {
            if part.is_empty() {
                continue;
            }
            if member_count + 1 >= MAX_GROUP_MEMBERS {
                return false;
            }
            let Some(pointer) =
                (unsafe { store_field(storage, &mut offset, part) })
            else {
                return false;
            };
            unsafe {
                *members.add(member_count) = pointer;
            }
            member_count += 1;
        }
    }
    unsafe {
        *members.add(member_count) = ptr::null_mut();
    }

    let entry = ptr::addr_of_mut!(GROUP_ENTRY);
    unsafe {
        (*entry).gr_name = group_name;
        (*entry).gr_passwd = group_password;
        (*entry).gr_gid = gid;
        (*entry).gr_mem = members;
    }
    true
}

unsafe fn c_string_matches(pointer: *const c_char, expected: &[u8]) -> bool {
    if pointer.is_null() {
        return false;
    }

    let mut index = 0usize;
    loop {
        let byte = unsafe { *pointer.add(index) as u8 };
        let wanted = if index < expected.len() {
            expected[index]
        } else {
            0
        };
        if byte != wanted {
            return false;
        }
        if byte == 0 {
            return true;
        }
        index += 1;
    }
}

unsafe fn find_passwd(query: PasswdQuery<'_>) -> *mut Passwd {
    let Some((data, length)) = (unsafe { read_all(PASSWD_PATH) }) else {
        return ptr::null_mut();
    };

    let mut position = 0usize;
    let mut found = ptr::null_mut();
    loop {
        let Some((start, end)) =
            (unsafe { next_line_bounds(data, length, &mut position) })
        else {
            break;
        };
        let line = unsafe {
            core::slice::from_raw_parts(data.add(start), end - start)
        };
        if !unsafe { parse_passwd_line(line) } {
            continue;
        }

        let entry = ptr::addr_of_mut!(PASSWD_ENTRY);
        let matched = match &query {
            PasswdQuery::Name(name) => unsafe {
                c_string_matches((*entry).pw_name, name)
            },
            PasswdQuery::Uid(uid) => unsafe { (*entry).pw_uid == *uid },
        };
        if matched {
            found = entry;
            break;
        }
    }

    unsafe { free(data) };
    found
}

unsafe fn find_group(query: GroupQuery<'_>) -> *mut Group {
    let Some((data, length)) = (unsafe { read_all(GROUP_PATH) }) else {
        return ptr::null_mut();
    };

    let mut position = 0usize;
    let mut found = ptr::null_mut();
    loop {
        let Some((start, end)) =
            (unsafe { next_line_bounds(data, length, &mut position) })
        else {
            break;
        };
        let line = unsafe {
            core::slice::from_raw_parts(data.add(start), end - start)
        };
        if !unsafe { parse_group_line(line) } {
            continue;
        }

        let entry = ptr::addr_of_mut!(GROUP_ENTRY);
        let matched = match &query {
            GroupQuery::Name(name) => unsafe {
                c_string_matches((*entry).gr_name, name)
            },
            GroupQuery::Gid(gid) => unsafe { (*entry).gr_gid == *gid },
        };
        if matched {
            found = entry;
            break;
        }
    }

    unsafe { free(data) };
    found
}

/// `getpwnam(name)`: ищет запись в `/etc/passwd` по имени.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getpwnam(name: *const c_char) -> *mut Passwd {
    if name.is_null() {
        unsafe { errno = EINVAL };
        return ptr::null_mut();
    }

    let mut length = 0usize;
    while unsafe { *name.add(length) } != 0 {
        length += 1;
    }
    let bytes = unsafe {
        core::slice::from_raw_parts(name as *const u8, length)
    };
    unsafe { find_passwd(PasswdQuery::Name(bytes)) }
}

/// `getpwuid(uid)`: ищет запись в `/etc/passwd` по UID.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getpwuid(uid: u32) -> *mut Passwd {
    unsafe { find_passwd(PasswdQuery::Uid(uid)) }
}

/// `setpwent()`: перематывает перебор `/etc/passwd` в начало.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setpwent() {
    unsafe {
        let data = *ptr::addr_of!(PASSWD_DATA);
        if !data.is_null() {
            free(data);
            *ptr::addr_of_mut!(PASSWD_DATA) = ptr::null_mut();
        }
        *ptr::addr_of_mut!(PASSWD_LENGTH) = 0;
        *ptr::addr_of_mut!(PASSWD_POSITION) = 0;
        *ptr::addr_of_mut!(PASSWD_LOADED) = false;
    }
}

/// `endpwent()`: закрывает перебор `/etc/passwd`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn endpwent() {
    unsafe { setpwent() };
}

/// `getpwent()`: следующая запись `/etc/passwd` или `NULL`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getpwent() -> *mut Passwd {
    unsafe {
        if !*ptr::addr_of!(PASSWD_LOADED) {
            *ptr::addr_of_mut!(PASSWD_LOADED) = true;
            if let Some((data, length)) = read_all(PASSWD_PATH) {
                *ptr::addr_of_mut!(PASSWD_DATA) = data;
                *ptr::addr_of_mut!(PASSWD_LENGTH) = length;
                *ptr::addr_of_mut!(PASSWD_POSITION) = 0;
            }
        }

        let data = *ptr::addr_of!(PASSWD_DATA);
        if data.is_null() {
            return ptr::null_mut();
        }
        let length = *ptr::addr_of!(PASSWD_LENGTH);

        loop {
            let current = *ptr::addr_of!(PASSWD_POSITION);
            if current >= length {
                return ptr::null_mut();
            }
            let mut position = current;
            let Some((start, end)) =
                next_line_bounds(data, length, &mut position)
            else {
                return ptr::null_mut();
            };
            *ptr::addr_of_mut!(PASSWD_POSITION) = position;
            let line =
                core::slice::from_raw_parts(data.add(start), end - start);
            if parse_passwd_line(line) {
                return ptr::addr_of_mut!(PASSWD_ENTRY);
            }
        }
    }
}

/// `getgrnam(name)`: ищет запись в `/etc/group` по имени.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getgrnam(name: *const c_char) -> *mut Group {
    if name.is_null() {
        unsafe { errno = EINVAL };
        return ptr::null_mut();
    }

    let mut length = 0usize;
    while unsafe { *name.add(length) } != 0 {
        length += 1;
    }
    let bytes = unsafe {
        core::slice::from_raw_parts(name as *const u8, length)
    };
    unsafe { find_group(GroupQuery::Name(bytes)) }
}

/// `getgrgid(gid)`: ищет запись в `/etc/group` по GID.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getgrgid(gid: u32) -> *mut Group {
    unsafe { find_group(GroupQuery::Gid(gid)) }
}

/// `setgrent()`: перематывает перебор `/etc/group` в начало.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setgrent() {
    unsafe {
        let data = *ptr::addr_of!(GROUP_DATA);
        if !data.is_null() {
            free(data);
            *ptr::addr_of_mut!(GROUP_DATA) = ptr::null_mut();
        }
        *ptr::addr_of_mut!(GROUP_LENGTH) = 0;
        *ptr::addr_of_mut!(GROUP_POSITION) = 0;
        *ptr::addr_of_mut!(GROUP_LOADED) = false;
    }
}

/// `endgrent()`: закрывает перебор `/etc/group`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn endgrent() {
    unsafe { setgrent() };
}

/// `getgrent()`: следующая запись `/etc/group` или `NULL`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getgrent() -> *mut Group {
    unsafe {
        if !*ptr::addr_of!(GROUP_LOADED) {
            *ptr::addr_of_mut!(GROUP_LOADED) = true;
            if let Some((data, length)) = read_all(GROUP_PATH) {
                *ptr::addr_of_mut!(GROUP_DATA) = data;
                *ptr::addr_of_mut!(GROUP_LENGTH) = length;
                *ptr::addr_of_mut!(GROUP_POSITION) = 0;
            }
        }

        let data = *ptr::addr_of!(GROUP_DATA);
        if data.is_null() {
            return ptr::null_mut();
        }
        let length = *ptr::addr_of!(GROUP_LENGTH);

        loop {
            let current = *ptr::addr_of!(GROUP_POSITION);
            if current >= length {
                return ptr::null_mut();
            }
            let mut position = current;
            let Some((start, end)) =
                next_line_bounds(data, length, &mut position)
            else {
                return ptr::null_mut();
            };
            *ptr::addr_of_mut!(GROUP_POSITION) = position;
            let line =
                core::slice::from_raw_parts(data.add(start), end - start);
            if parse_group_line(line) {
                return ptr::addr_of_mut!(GROUP_ENTRY);
            }
        }
    }
}

/// `getlogin()`: имя пользователя текущего процесса.
///
/// Ядро пока не отдаёт имя сеанса входного экрана, поэтому берётся
/// запись `/etc/passwd` для действительного UID; для root при
/// отсутствии файла возвращается `"root"`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getlogin() -> *mut c_char {
    let uid = unsafe { crate::fs::getuid() };
    let entry = unsafe { getpwuid(uid) };

    if !entry.is_null() {
        let name = unsafe { (*entry).pw_name };
        if !name.is_null() {
            let mut length = 0usize;
            while length < 63 && unsafe { *name.add(length) } != 0 {
                length += 1;
            }
            if length > 0 && length < 63 && unsafe { *name.add(length) } == 0 {
                let destination = ptr::addr_of_mut!(LOGIN_NAME) as *mut u8;
                unsafe {
                    ptr::copy_nonoverlapping(
                        name as *const u8,
                        destination,
                        length,
                    );
                    *destination.add(length) = 0;
                }
                return destination as *mut c_char;
            }
        }
    }

    if uid == 0 {
        let fallback = b"root";
        let destination = ptr::addr_of_mut!(LOGIN_NAME) as *mut u8;
        unsafe {
            ptr::copy_nonoverlapping(
                fallback.as_ptr(),
                destination,
                fallback.len(),
            );
            *destination.add(fallback.len()) = 0;
        }
        return destination as *mut c_char;
    }

    ptr::null_mut()
}
