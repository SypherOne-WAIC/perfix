// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Хост-вызовы для пользовательских программ Perfix (syscall `0x505`).
//!
//! Сетевой стек и состояние аутентификации живут в ядре. Ring-3
//! программам (например, pfpak) нужен ограниченный доступ к ним:
//!
//! * `op = 0` — проверка временного повышения прав (`is_elevated`);
//! * `op = 1` — HTTP-запрос через штатный клиент ядра с проверкой TLS;
//! * `op = 2` — вывод строки в текущий поток (не требуется, stdout есть).

use crate::errno;
use crate::usercopy;

/// Запрос HTTP-загрузки. Раскладка совпадает с `userspace/pfpak`.
#[repr(C)]
#[derive(Clone, Copy)]
struct HostHttp {
    url_ptr: u32,
    url_len: u32,
    body_ptr: u32,
    body_len: u32,
    out_ptr: u32,
    out_cap: u32,
    timeout: u32,
    allow_truncate: u32,
    status: i32,
    out_len: u32,
}

const MAX_URL: usize = 512;
const MAX_BODY: usize = 8192;
const MAX_RESPONSE: usize = 8 * 1024 * 1024;

/// Обрабатывает syscall `0x505`.
pub fn syscall(op: usize, arg: usize, _b: usize, _c: usize, _d: usize) -> isize {
    match op {
        0 => crate::auth::is_elevated() as isize,
        1 => http_request(arg as u32) as isize,
        _ => -errno::EINVAL as isize,
    }
}

fn http_request(pointer: u32) -> i32 {
    let mut raw = [0u8; core::mem::size_of::<HostHttp>()];

    if pointer == 0 || !usercopy::copy_from_user(&mut raw, pointer) {
        return -errno::EFAULT;
    }

    let mut request = unsafe { core::ptr::read_unaligned(raw.as_ptr() as *const HostHttp) };

    if request.url_len == 0 || request.url_len as usize > MAX_URL {
        return -errno::EINVAL;
    }

    if request.body_len as usize > MAX_BODY || request.out_cap as usize > MAX_RESPONSE {
        return -errno::EINVAL;
    }

    let mut url = [0u8; MAX_URL];

    if !usercopy::copy_from_user(&mut url[..request.url_len as usize], request.url_ptr) {
        return -errno::EFAULT;
    }

    let mut body_storage = [0u8; MAX_BODY];

    if request.body_len > 0
        && !usercopy::copy_from_user(
            &mut body_storage[..request.body_len as usize],
            request.body_ptr,
        )
    {
        return -errno::EFAULT;
    }

    let out_cap = request.out_cap as usize;

    if out_cap > 0
        && (request.out_ptr == 0 || !usercopy::access(request.out_ptr, out_cap, true))
    {
        return -errno::EFAULT;
    }

    let mark = crate::arena::mark();
    let output = if out_cap == 0 {
        &mut [][..]
    } else {
        match crate::arena::allocate(out_cap, 16) {
            Some(buffer) => buffer,
            None => return -errno::ENOMEM,
        }
    };

    let timeout = request.timeout.clamp(1, 600);
    let result = if request.body_len > 0 {
        crate::http::fetch_post(
            &url[..request.url_len as usize],
            &body_storage[..request.body_len as usize],
            output,
            request.allow_truncate != 0,
            timeout,
        )
    } else {
        crate::http::fetch(
            &url[..request.url_len as usize],
            output,
            request.allow_truncate != 0,
            timeout,
        )
    };

    let status_code = match result {
        Ok(response) => {
            let start = response.body_start;
            let end = response.body_end;

            if start > end || end > output.len() {
                crate::arena::release(mark);
                return -errno::EIO;
            }

            let length = end - start;

            if length > 0
                && !usercopy::copy_to_user(request.out_ptr, &output[start..end])
            {
                crate::arena::release(mark);
                return -errno::EFAULT;
            }

            request.status = response.status as i32;
            request.out_len = length as u32;
            // Сбрасываем поле тела: клиенту оно уже не нужно.
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    &request as *const HostHttp as *const u8,
                    core::mem::size_of::<HostHttp>(),
                )
            };

            if !usercopy::copy_to_user(pointer, bytes) {
                crate::arena::release(mark);
                return -errno::EFAULT;
            }

            0
        }
        Err(message) => {
            if message == b"response is too large".as_slice() {
                -errno::ENOSPC
            } else if message == b"not enough memory".as_slice() {
                -errno::ENOMEM
            } else {
                -errno::EIO
            }
        }
    };

    crate::arena::release(mark);
    status_code
}
