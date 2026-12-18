// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Минимальная виртуальная файловая система `/proc`.
//!
//! Она синтезирует каталоги процессов и файлы, нужные утилитам toybox
//! (`ps`, `df`, `mount`, `pgrep`), не затрагивая ext4/exFAT. Пути `/proc`
//! перехватываются в `sysfile` и обслуживаются здесь.

use crate::errno;
use crate::fs::{DirectoryEntry, Metadata};
use crate::process;
use crate::sysinfo;
use crate::timer;

const S_IFDIR: u32 = 0o040000;
const S_IFREG: u32 = 0o100000;
const S_IFLNK: u32 = 0o120000;
const PROC_DEV: u64 = 0x0000_0013;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    NotFound,
    Root,
    SelfLink,
    PidDir(u32),
    Stat(u32),
    Status(u32),
    Statm(u32),
    Cmdline(u32),
    Comm(u32),
    Exe(u32),
    Io(u32),
    FdDir(u32),
    TaskDir(u32),
    Mounts,
    SystemStat,
    Uptime,
    Meminfo,
    Version,
    PidMax,
    Filesystems,
    TtyDrivers,
}

/// Находится ли путь в пространстве `/proc` (уже нормализованный).
pub fn is_proc_path(path: &[u8]) -> bool {
    path == b"/proc" || (path.len() > 6 && path.starts_with(b"/proc/"))
}

fn parse_pid(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || bytes.len() > 10 {
        return None;
    }
    let mut value = 0u32;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add((byte - b'0') as u32)?;
    }
    if value == 0 {
        return None;
    }
    Some(value)
}

fn current_pid() -> u32 {
    process::current_pid()
}

fn parse(path: &[u8], resolve_self: bool) -> Kind {
    if !is_proc_path(path) {
        return Kind::NotFound;
    }

    let mut parts: [&[u8]; 8] = [b""; 8];
    let mut count = 0usize;
    for part in path.split(|&byte| byte == b'/') {
        if part.is_empty() {
            continue;
        }
        if count >= parts.len() {
            return Kind::NotFound;
        }
        parts[count] = part;
        count += 1;
    }

    if count == 0 || parts[0] != b"proc" {
        return Kind::NotFound;
    }
    if count == 1 {
        return Kind::Root;
    }
    if count == 2 && parts[1] == b"self" {
        if resolve_self {
            return Kind::PidDir(current_pid());
        }
        return Kind::SelfLink;
    }
    if count == 2 && parts[1] == b"mounts" {
        return Kind::Mounts;
    }
    if count == 2 && parts[1] == b"stat" {
        return Kind::SystemStat;
    }
    if count == 2 && parts[1] == b"uptime" {
        return Kind::Uptime;
    }
    if count == 2 && parts[1] == b"meminfo" {
        return Kind::Meminfo;
    }
    if count == 2 && parts[1] == b"version" {
        return Kind::Version;
    }
    if count == 2 && parts[1] == b"filesystems" {
        return Kind::Filesystems;
    }
    if count == 4
        && parts[1] == b"sys"
        && parts[2] == b"kernel"
        && parts[3] == b"pid_max"
    {
        return Kind::PidMax;
    }
    if count == 4 && parts[1] == b"tty" && parts[2] == b"drivers" {
        return Kind::TtyDrivers;
    }

    let pid = if parts[1] == b"self" {
        current_pid()
    } else {
        match parse_pid(parts[1]) {
            Some(pid) => pid,
            None => return Kind::NotFound,
        }
    };
    if process::index_of(pid).is_none() || count == 2 {
        return if process::index_of(pid).is_some() {
            Kind::PidDir(pid)
        } else {
            Kind::NotFound
        };
    }
    if count != 3 {
        return Kind::NotFound;
    }
    match parts[2] {
        b"stat" => Kind::Stat(pid),
        b"status" => Kind::Status(pid),
        b"statm" => Kind::Statm(pid),
        b"cmdline" => Kind::Cmdline(pid),
        b"comm" => Kind::Comm(pid),
        b"exe" => Kind::Exe(pid),
        b"io" => Kind::Io(pid),
        b"mounts" => Kind::Mounts,
        b"fd" => Kind::FdDir(pid),
        b"task" => Kind::TaskDir(pid),
        _ => Kind::NotFound,
    }
}

fn process_ptr(pid: u32) -> Option<*mut process::Process> {
    let index = process::index_of(pid)?;
    process::process_at(index)
}

fn state_char(state: process::State) -> u8 {
    match state {
        process::State::Running | process::State::Ready => b'R',
        process::State::Blocked => b'S',
        process::State::Stopped => b'T',
        process::State::Zombie => b'Z',
        process::State::Free => b'X',
    }
}

fn state_text(state: process::State) -> &'static [u8] {
    match state {
        process::State::Running | process::State::Ready => b"running",
        process::State::Blocked => b"sleeping",
        process::State::Stopped => b"stopped",
        process::State::Zombie => b"zombie",
        process::State::Free => b"dead",
    }
}

fn base_metadata(mode: u32, uid: u32, gid: u32, size: u64) -> Metadata {
    let now = crate::rtc::unix_now();
    Metadata {
        ino: 0x7000_0000 | (mode as u64 & 0xffff),
        dev: PROC_DEV,
        mode,
        nlink: if mode & S_IFDIR != 0 { 2 } else { 1 },
        uid,
        gid,
        size,
        blocks: 0,
        atime: now,
        atime_nsec: 0,
        mtime: now,
        mtime_nsec: 0,
        ctime: now,
        ctime_nsec: 0,
    }
}

fn kind_metadata(kind: Kind, follow: bool) -> Result<Metadata, i32> {
    let meta = match kind {
        Kind::NotFound => return Err(-errno::ENOENT),
        Kind::Root => base_metadata(S_IFDIR | 0o555, 0, 0, 0),
        Kind::SelfLink => {
            let pid = current_pid();
            let digits = decimal_len(pid as u64);
            if follow {
                kind_metadata(Kind::PidDir(pid), true)?
            } else {
                base_metadata(S_IFLNK | 0o777, 0, 0, digits as u64)
            }
        }
        Kind::PidDir(pid) => {
            let Some(ptr) = process_ptr(pid) else {
                return Err(-errno::ENOENT);
            };
            let (uid, gid) = unsafe { ((*ptr).euid, (*ptr).egid) };
            base_metadata(S_IFDIR | 0o555, uid, gid, 0)
        }
        Kind::Stat(pid)
        | Kind::Status(pid)
        | Kind::Statm(pid)
        | Kind::Cmdline(pid)
        | Kind::Comm(pid)
        | Kind::Io(pid) => {
            let Some(ptr) = process_ptr(pid) else {
                return Err(-errno::ENOENT);
            };
            let (uid, gid) = unsafe { ((*ptr).euid, (*ptr).egid) };
            let size = match kind {
                Kind::Cmdline(_) => unsafe { (*ptr).cmdline_len as u64 },
                Kind::Comm(_) => unsafe { ((*ptr).comm_len + 1) as u64 },
                Kind::Stat(_) => 320,
                Kind::Status(_) => 512,
                Kind::Statm(_) => 64,
                _ => 160,
            };
            base_metadata(S_IFREG | 0o444, uid, gid, size)
        }
        Kind::Exe(pid) => {
            let Some(ptr) = process_ptr(pid) else {
                return Err(-errno::ENOENT);
            };
            let (uid, gid) = unsafe { ((*ptr).euid, (*ptr).egid) };
            if follow {
                base_metadata(S_IFREG | 0o555, uid, gid, 64)
            } else {
                let len = unsafe { (*ptr).exe_len };
                base_metadata(S_IFLNK | 0o777, uid, gid, len as u64)
            }
        }
        Kind::FdDir(pid) | Kind::TaskDir(pid) => {
            let Some(ptr) = process_ptr(pid) else {
                return Err(-errno::ENOENT);
            };
            let (uid, gid) = unsafe { ((*ptr).euid, (*ptr).egid) };
            base_metadata(S_IFDIR | 0o555, uid, gid, 0)
        }
        Kind::Mounts => base_metadata(S_IFREG | 0o444, 0, 0, 96),
        Kind::SystemStat => base_metadata(S_IFREG | 0o444, 0, 0, 128),
        Kind::Uptime => base_metadata(S_IFREG | 0o444, 0, 0, 32),
        Kind::Meminfo => base_metadata(S_IFREG | 0o444, 0, 0, 256),
        Kind::Version => base_metadata(S_IFREG | 0o444, 0, 0, 64),
        Kind::PidMax => base_metadata(S_IFREG | 0o444, 0, 0, 8),
        Kind::Filesystems => base_metadata(S_IFREG | 0o444, 0, 0, 32),
        Kind::TtyDrivers => base_metadata(S_IFREG | 0o444, 0, 0, 64),
    };
    Ok(meta)
}

pub fn metadata(path: &[u8], follow: bool) -> Result<Metadata, i32> {
    let kind = parse(path, follow);
    kind_metadata(kind, follow)
}

fn decimal_len(mut value: u64) -> usize {
    let mut len = 1usize;
    while value >= 10 {
        value /= 10;
        len += 1;
    }
    len
}

fn push_bytes(out: &mut [u8], pos: &mut usize, bytes: &[u8]) {
    let take = bytes.len().min(out.len().saturating_sub(*pos));
    out[*pos..*pos + take].copy_from_slice(&bytes[..take]);
    *pos += take;
}

fn push_u64(out: &mut [u8], pos: &mut usize, mut value: u64) {
    let mut tmp = [0u8; 20];
    let mut len = 0usize;
    loop {
        tmp[len] = b'0' + (value % 10) as u8;
        len += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    while len > 0 {
        len -= 1;
        push_bytes(out, pos, &tmp[len..len + 1]);
    }
}

fn push_i64(out: &mut [u8], pos: &mut usize, value: i64) {
    if value < 0 {
        push_bytes(out, pos, b"-");
        push_u64(out, pos, (-value) as u64);
    } else {
        push_u64(out, pos, value as u64);
    }
}

fn content_for_path(path: &[u8]) -> (Kind, [u8; 1024], usize) {
    let kind = parse(path, true);
    let mut out = [0u8; 1024];
    let mut pos = 0usize;
    write_content(kind, &mut out, &mut pos);
    (kind, out, pos)
}

fn write_stat(pid: u32, out: &mut [u8], pos: &mut usize) {
    let Some(ptr) = process_ptr(pid) else {
        return;
    };
    let (times, state, ppid, pgrp, session, comm, comm_len) = unsafe {
        let p = &*ptr;
        (
            process::process_times(pid).unwrap_or((0, 0, 0, 0, 0)),
            p.state,
            p.parent,
            p.pgrp,
            p.session,
            p.comm,
            p.comm_len,
        )
    };
    push_u64(out, pos, pid as u64);
    push_bytes(out, pos, b" (");
    push_bytes(out, pos, &comm[..comm_len.min(comm.len())]);
    push_bytes(out, pos, b") ");
    push_bytes(out, pos, &[state_char(state), b' ']);
    push_u64(out, pos, ppid as u64);
    push_bytes(out, pos, b" ");
    push_u64(out, pos, pgrp as u64);
    push_bytes(out, pos, b" ");
    push_u64(out, pos, session as u64);
    for value in [
        0u64, 0, 0, 0, 0, 0, 0,
        times.0 as u64,
        times.1 as u64,
        times.2 as u64,
        times.3 as u64,
        20, 0, 1, 0, times.4, 0, 0, 0xffff_ffff,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        17, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ] {
        push_bytes(out, pos, b" ");
        push_u64(out, pos, value);
    }
    push_bytes(out, pos, b"\n");
}

fn write_content(kind: Kind, out: &mut [u8], pos: &mut usize) {
    match kind {
        Kind::NotFound | Kind::Root | Kind::SelfLink | Kind::PidDir(_)
        | Kind::FdDir(_) | Kind::TaskDir(_) => {}
        Kind::Stat(pid) => write_stat(pid, out, pos),
        Kind::Status(pid) => {
            let Some(ptr) = process_ptr(pid) else { return; };
            let p = unsafe { &*ptr };
            let (utime, stime, _, _, _) = process::process_times(pid)
                .unwrap_or((0, 0, 0, 0, 0));
            push_bytes(out, pos, b"Name:\t");
            push_bytes(out, pos, &p.comm[..p.comm_len.min(p.comm.len())]);
            push_bytes(out, pos, b"\nState:\t");
            push_bytes(out, pos, &[state_char(p.state)]);
            push_bytes(out, pos, b" (");
            push_bytes(out, pos, state_text(p.state));
            push_bytes(out, pos, b")\nTgid:\t");
            push_u64(out, pos, pid as u64);
            push_bytes(out, pos, b"\nPid:\t");
            push_u64(out, pos, pid as u64);
            push_bytes(out, pos, b"\nPPid:\t");
            push_u64(out, pos, p.parent as u64);
            push_bytes(out, pos, b"\nUid:\t");
            for (i, value) in [p.uid, p.euid, p.suid, p.fsuid].iter().enumerate() {
                if i != 0 { push_bytes(out, pos, b"\t"); }
                push_u64(out, pos, *value as u64);
            }
            push_bytes(out, pos, b"\nGid:\t");
            for (i, value) in [p.gid, p.egid, p.sgid, p.fsgid].iter().enumerate() {
                if i != 0 { push_bytes(out, pos, b"\t"); }
                push_u64(out, pos, *value as u64);
            }
            push_bytes(out, pos, b"\nVmSize:\t0 kB\nVmLck:\t0 kB\nVmRSS:\t0 kB\nVmSwap:\t0 kB\nThreads:\t1\n");
            let _ = (utime, stime);
        }
        Kind::Statm(_) => push_bytes(out, pos, b"0 0 0 0 0 0 0\n"),
        Kind::Cmdline(pid) => {
            let Some(ptr) = process_ptr(pid) else { return; };
            let p = unsafe { &*ptr };
            push_bytes(out, pos, &p.cmdline[..p.cmdline_len.min(p.cmdline.len())]);
        }
        Kind::Comm(pid) => {
            let Some(ptr) = process_ptr(pid) else { return; };
            let p = unsafe { &*ptr };
            push_bytes(out, pos, &p.comm[..p.comm_len.min(p.comm.len())]);
            push_bytes(out, pos, b"\n");
        }
        Kind::Exe(_) => {
            let mut elf = [0u8; 64];
            elf[0..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
            push_bytes(out, pos, &elf);
        }
        Kind::Io(_) => {
            push_bytes(out, pos, b"rchar: 0\nwchar: 0\nsyscr: 0\nsyscw: 0\nread_bytes: 0\nwrite_bytes: 0\n");
        }
        Kind::Mounts => {
            push_bytes(out, pos, b"/dev/sda1 / ext4 rw,relatime 0 0\n");
            push_bytes(out, pos, b"proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0\n");
        }
        Kind::SystemStat => {
            let j = timer::elapsed_ticks(100);
            push_bytes(out, pos, b"cpu  ");
            push_u64(out, pos, j);
            push_bytes(out, pos, b" 0 0 ");
            push_u64(out, pos, j);
            push_bytes(out, pos, b" 0 0 0 0\nbtime ");
            let now = crate::rtc::unix_now() as u64;
            let up = timer::uptime_seconds();
            push_u64(out, pos, now.saturating_sub(up));
            push_bytes(out, pos, b"\nprocesses ");
            push_u64(out, pos, process::active_count() as u64);
            push_bytes(out, pos, b"\nprocs_running 1\nprocs_blocked 0\n");
        }
        Kind::Uptime => {
            let j = timer::elapsed_ticks(100);
            push_u64(out, pos, j / 100);
            push_bytes(out, pos, b".");
            let frac = j % 100;
            if frac < 10 { push_bytes(out, pos, b"0"); }
            push_u64(out, pos, frac);
            push_bytes(out, pos, b" ");
            let secs = timer::uptime_seconds();
            push_u64(out, pos, secs);
            push_bytes(out, pos, b".00\n");
        }
        Kind::Meminfo => {
            let total = sysinfo::ram_kb();
            let used = sysinfo::used_kb();
            let free = total.saturating_sub(used);
            push_bytes(out, pos, b"MemTotal: ");
            push_u64(out, pos, total);
            push_bytes(out, pos, b" kB\nMemFree: ");
            push_u64(out, pos, free);
            push_bytes(out, pos, b" kB\nMemAvailable: ");
            push_u64(out, pos, free);
            push_bytes(out, pos, b" kB\nBuffers: 0 kB\nCached: 0 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n");
        }
        Kind::Version => push_bytes(out, pos, b"Linux version 6.0.0-perfix (Perfix) #1\n"),
        Kind::PidMax => push_bytes(out, pos, b"32768\n"),
        Kind::Filesystems => push_bytes(out, pos, b"nodev\tproc\n\text4\n"),
        Kind::TtyDrivers => push_bytes(out, pos, b"/dev/tty\t/dev/tty\t5\t0\t0\ttty\n"),
    }
}

pub fn read(path: &[u8], offset: u64, output: &mut [u8]) -> Result<usize, i32> {
    let (kind, content, length) = content_for_path(path);
    if kind == Kind::NotFound {
        return Err(-errno::ENOENT);
    }
    if kind_metadata(kind, true).map(|m| m.is_directory()).unwrap_or(false) {
        return Err(-errno::EISDIR);
    }
    let start = offset as usize;
    if start >= length {
        return Ok(0);
    }
    let take = (length - start).min(output.len());
    output[..take].copy_from_slice(&content[start..start + take]);
    Ok(take)
}

pub fn readlink(path: &[u8], output: &mut [u8]) -> Result<usize, i32> {
    let kind = parse(path, false);
    match kind {
        Kind::SelfLink => {
            let pid = current_pid();
            let mut tmp = [0u8; 20];
            let mut pos = 0usize;
            push_u64(&mut tmp, &mut pos, pid as u64);
            let take = pos.min(output.len());
            output[..take].copy_from_slice(&tmp[..take]);
            Ok(take)
        }
        Kind::Exe(pid) => {
            let Some(ptr) = process_ptr(pid) else {
                return Err(-errno::ENOENT);
            };
            let p = unsafe { &*ptr };
            let len = p.exe_len.min(p.exe.len());
            let take = len.min(output.len());
            output[..take].copy_from_slice(&p.exe[..take]);
            Ok(take)
        }
        Kind::NotFound => Err(-errno::ENOENT),
        _ => Err(-errno::EINVAL),
    }
}

fn set_entry(entry: &mut DirectoryEntry, ino: u64, file_type: u8, name: &[u8]) {
    *entry = DirectoryEntry::empty();
    entry.ino = ino;
    entry.file_type = file_type;
    let len = name.len().min(entry.name.len());
    entry.name[..len].copy_from_slice(&name[..len]);
    entry.name_len = len;
}

pub fn dirent(path: &[u8], index: usize) -> Option<DirectoryEntry> {
    let kind = parse(path, true);
    let mut entry = DirectoryEntry::empty();
    match kind {
        Kind::Root => {
            if index == 0 {
                set_entry(&mut entry, 1, 4, b".");
                return Some(entry);
            }
            if index == 1 {
                set_entry(&mut entry, 1, 4, b"..");
                return Some(entry);
            }
            let mut position = 2usize;
            for slot in 0..process::MAX_PROCESSES {
                let Some(ptr) = process::process_at(slot) else {
                    continue;
                };
                let pid = unsafe { (*ptr).pid };
                if position == index {
                    let mut digits = [0u8; 20];
                    let mut len = 0usize;
                    push_u64(&mut digits, &mut len, pid as u64);
                    set_entry(&mut entry, 0x7100_0000 | pid as u64, 4, &digits[..len]);
                    return Some(entry);
                }
                position += 1;
            }
            let extras: [(&[u8], u8); 8] = [
                (b"self", 10),
                (b"mounts", 8),
                (b"stat", 8),
                (b"uptime", 8),
                (b"meminfo", 8),
                (b"version", 8),
                (b"filesystems", 8),
                (b"sys", 4),
            ];
            let extra_index = index.checked_sub(position)?;
            if extra_index >= extras.len() {
                return None;
            }
            let (name, file_type) = extras[extra_index];
            set_entry(&mut entry, 0x7400_0000 | extra_index as u64, file_type, name);
            Some(entry)
        }
        Kind::PidDir(pid) => {
            let names: [&[u8]; 10] = [
                b".", b"..", b"cmdline", b"comm", b"exe", b"fd",
                b"io", b"stat", b"status", b"statm",
            ];
            if index >= names.len() {
                return None;
            }
            let name = names[index];
            let file_type = if name == b"exe" { 10 } else if name == b"fd" { 4 } else if index < 2 { 4 } else { 8 };
            set_entry(&mut entry, 0x7200_0000 | pid as u64 + index as u64, file_type, name);
            Some(entry)
        }
        Kind::FdDir(_) => {
            if index == 0 {
                set_entry(&mut entry, 1, 4, b".");
                Some(entry)
            } else if index == 1 {
                set_entry(&mut entry, 1, 4, b"..");
                Some(entry)
            } else {
                None
            }
        }
        Kind::TaskDir(pid) => {
            if index == 0 {
                set_entry(&mut entry, 1, 4, b".");
                Some(entry)
            } else if index == 1 {
                set_entry(&mut entry, 1, 4, b"..");
                Some(entry)
            } else {
                let mut digits = [0u8; 20];
                let mut len = 0usize;
                push_u64(&mut digits, &mut len, pid as u64);
                set_entry(&mut entry, 0x7300_0000 | pid as u64, 4, &digits[..len]);
                Some(entry)
            }
        }
        _ => None,
    }
}
