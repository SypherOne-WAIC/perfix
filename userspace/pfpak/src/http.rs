// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! HTTP-загрузка через сетевой стек ядра (хост-вызов 0x505, операция 1).

use crate::sys::{syscall3, syscall5};

const SYS_HOST: u32 = 0x505;
const OP_HTTP: usize = 1;

#[repr(C)]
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

#[derive(Clone, Copy)]
pub struct Response {
    pub status: u16,
    pub body_start: usize,
    pub body_end: usize,
}

pub fn fetch(
    url: &[u8],
    output: &mut [u8],
    allow_truncate: bool,
    timeout: u32,
) -> Result<Response, &'static [u8]> {
    let mut request = HostHttp {
        url_ptr: url.as_ptr() as u32,
        url_len: url.len() as u32,
        body_ptr: 0,
        body_len: 0,
        out_ptr: if output.is_empty() { 0 } else { output.as_mut_ptr() as u32 },
        out_cap: output.len() as u32,
        timeout,
        allow_truncate: allow_truncate as u32,
        status: 0,
        out_len: 0,
    };

    let result = unsafe {
        syscall5(
            SYS_HOST,
            OP_HTTP,
            &mut request as *mut HostHttp as usize,
            0,
            0,
            0,
        )
    };

    if result < 0 {
        return Err(match -result {
            12 => b"not enough memory",
            28 => b"response is too large",
            _ => b"HTTP request failed",
        });
    }

    Ok(Response {
        status: request.status as u16,
        body_start: 0,
        body_end: request.out_len as usize,
    })
}

#[allow(dead_code)]
pub fn ping_host() -> isize {
    unsafe { syscall3(SYS_HOST, 0, 0, 0) }
}
