// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! `poll`/`ppoll`/`select` поверх кооперативного планировщика.
//!
//! Готовность дескрипторов определяет `sysfile::poll_status`; ожидание
//! уступает процессор на каждом шаге и прерывается доставкой сигнала.

use crate::errno;
use crate::process;
use crate::signals;
use crate::sysfile;
use crate::timer;
use crate::usercopy;

const POLLIN: i16 = 0x001;
const POLLOUT: i16 = 0x004;
const POLLPRI: i16 = 0x002;

fn check_poll_fds(pointer: u32, count: u32) -> i32 {
    let mut ready = 0i32;

    for index in 0..count {
        let entry = pointer.wrapping_add(index * 8);
        let Some(fd) = usercopy::read_u32(entry) else {
            return -errno::EFAULT;
        };
        let Some(events_word) = usercopy::read_u32(entry.wrapping_add(4)) else {
            return -errno::EFAULT;
        };
        let events = events_word as u16 as i16;
        let revents = if (fd as i32) < 0 {
            0
        } else {
            sysfile::poll_status(fd as i32, events)
        };

        let updated = (events_word & 0x0000_FFFF) | ((revents as u16 as u32) << 16);

        if !usercopy::write_u32(entry.wrapping_add(4), updated) {
            return -errno::EFAULT;
        }

        if revents != 0 {
            ready += 1;
        }
    }

    ready
}

fn poll_wait(pointer: u32, count: u32, until: Option<u64>, immediate: bool) -> i32 {
    loop {
        let ready = check_poll_fds(pointer, count);
        if ready != 0 {
            return ready;
        }

        if immediate {
            return 0;
        }

        if let Some(deadline) = until {
            if timer::expired(deadline) {
                return 0;
            }
        }

        if signals::interrupted() {
            return -errno::EINTR;
        }

        process::yield_now();
    }
}

/// `poll(fds, nfds, timeout)` (номер Linux i386 168).
pub fn poll(fds: u32, nfds: u32, timeout: i32) -> i32 {
    if nfds > 1024 {
        return -errno::EINVAL;
    }

    if nfds != 0 {
        if fds == 0 || !usercopy::access(fds, nfds as usize * 8, true) {
            return -errno::EFAULT;
        }
    }

    if timeout == 0 {
        return poll_wait(fds, nfds, None, true);
    }

    let until = if timeout < 0 {
        None
    } else {
        Some(timer::deadline_millis(timeout as u32))
    };

    poll_wait(fds, nfds, until, false)
}

fn read_timespec_ns(pointer: u32, time64: bool) -> Option<(u64, bool)> {
    if pointer == 0 {
        return Some((0, true)); // бесконечное ожидание
    }

    if time64 {
        let seconds = {
            let low = usercopy::read_u32(pointer)?;
            let high = usercopy::read_u32(pointer.wrapping_add(4))?;
            ((high as u64) << 32) | low as u64
        };
        let nanos = {
            let low = usercopy::read_u32(pointer.wrapping_add(8))?;
            let high = usercopy::read_u32(pointer.wrapping_add(12))?;
            ((high as u64) << 32) | low as u64
        };

        if nanos >= 1_000_000_000 {
            return None;
        }

        Some(((seconds.saturating_mul(1_000_000_000)).saturating_add(nanos), false))
    } else {
        let seconds = usercopy::read_u32(pointer)? as u64;
        let nanos = usercopy::read_u32(pointer.wrapping_add(4))? as u64;

        if nanos >= 1_000_000_000 {
            return None;
        }

        Some(((seconds.saturating_mul(1_000_000_000)).saturating_add(nanos), false))
    }
}

fn ppoll_common(
    fds: u32,
    nfds: u32,
    timeout_pointer: u32,
    _mask: u32,
    sigsetsize: u32,
    time64: bool,
) -> i32 {
    if nfds > 1024 {
        return -errno::EINVAL;
    }

    if sigsetsize < 8 {
        return -errno::EINVAL;
    }

    if nfds != 0 {
        if fds == 0 || !usercopy::access(fds, nfds as usize * 8, true) {
            return -errno::EFAULT;
        }
    }

    if timeout_pointer == 0 {
        return poll_wait(fds, nfds, None, false);
    }

    let Some((nanos, infinite)) = read_timespec_ns(timeout_pointer, time64) else {
        return -errno::EINVAL;
    };

    if infinite {
        return poll_wait(fds, nfds, None, false);
    }

    if nanos == 0 {
        return poll_wait(fds, nfds, None, true);
    }

    let deadline = timer::deadline_nanos(
        nanos / 1_000_000_000,
        (nanos % 1_000_000_000) as u32,
    );

    poll_wait(fds, nfds, Some(deadline), false)
}

/// `ppoll` (номер Linux i386 309).
pub fn ppoll(fds: u32, nfds: u32, timeout: u32, mask: u32, sigsetsize: u32) -> i32 {
    ppoll_common(fds, nfds, timeout, mask, sigsetsize, false)
}

/// `ppoll_time64` (номер Linux i386 414).
pub fn ppoll64(fds: u32, nfds: u32, timeout: u32, mask: u32, sigsetsize: u32) -> i32 {
    ppoll_common(fds, nfds, timeout, mask, sigsetsize, true)
}

/// `_newselect` (номер Linux i386 142).
pub fn select(
    nfds: u32,
    readfds: u32,
    writefds: u32,
    exceptfds: u32,
    timeout_pointer: u32,
) -> i32 {
    if nfds > 1024 {
        return -errno::EINVAL;
    }

    let words = ((nfds + 31) / 32) as usize;
    let mut in_read = [0u32; 32];
    let mut in_write = [0u32; 32];
    let mut in_except = [0u32; 32];
    let mut out_read = [0u32; 32];
    let mut out_write = [0u32; 32];
    let mut out_except = [0u32; 32];

    for index in 0..words {
        let offset = (index * 4) as u32;
        if readfds != 0 {
            let Some(value) = usercopy::read_u32(readfds.wrapping_add(offset)) else {
                return -errno::EFAULT;
            };
            in_read[index] = value;
        }
        if writefds != 0 {
            let Some(value) = usercopy::read_u32(writefds.wrapping_add(offset)) else {
                return -errno::EFAULT;
            };
            in_write[index] = value;
        }
        if exceptfds != 0 {
            let Some(value) = usercopy::read_u32(exceptfds.wrapping_add(offset)) else {
                return -errno::EFAULT;
            };
            in_except[index] = value;
        }
    }

    let immediate = if timeout_pointer == 0 {
        false
    } else {
        if !usercopy::access(timeout_pointer, 8, false) {
            return -errno::EFAULT;
        }
        let seconds = usercopy::read_u32(timeout_pointer).unwrap_or(0);
        let micros = usercopy::read_u32(timeout_pointer.wrapping_add(4)).unwrap_or(0);
        if (seconds as i32) < 0 || (micros as i32) < 0 || micros >= 1_000_000 {
            return -errno::EINVAL;
        }
        seconds == 0 && micros == 0
    };

    let deadline = if timeout_pointer == 0 || immediate {
        None
    } else {
        let seconds = usercopy::read_u32(timeout_pointer).unwrap_or(0) as u64;
        let micros = usercopy::read_u32(timeout_pointer.wrapping_add(4)).unwrap_or(0) as u64;
        Some(timer::deadline_nanos(seconds, (micros * 1000) as u32))
    };

    loop {
        let mut ready = 0i32;

        for index in 0..words {
            out_read[index] = 0;
            out_write[index] = 0;
            out_except[index] = 0;
        }

        for fd in 0..nfds {
            let word = (fd / 32) as usize;
            let bit = 1u32 << (fd % 32);
            let want_read = in_read[word] & bit != 0;
            let want_write = in_write[word] & bit != 0;
            let want_except = in_except[word] & bit != 0;

            if !want_read && !want_write && !want_except {
                continue;
            }

            let events = (if want_read { POLLIN } else { 0 })
                | (if want_write { POLLOUT } else { 0 })
                | (if want_except { POLLPRI } else { 0 });
            let revents = sysfile::poll_status(fd as i32, events);

            if want_read && revents & (POLLIN | 0x010) != 0 {
                out_read[word] |= bit;
                ready += 1;
            }
            if want_write && revents & POLLOUT != 0 {
                out_write[word] |= bit;
                ready += 1;
            }
            if want_except && revents & (POLLPRI | 0x010) != 0 {
                out_except[word] |= bit;
                ready += 1;
            }
        }

        for index in 0..words {
            let offset = (index * 4) as u32;
            if readfds != 0
                && !usercopy::write_u32(readfds.wrapping_add(offset), out_read[index])
            {
                return -errno::EFAULT;
            }
            if writefds != 0
                && !usercopy::write_u32(writefds.wrapping_add(offset), out_write[index])
            {
                return -errno::EFAULT;
            }
            if exceptfds != 0
                && !usercopy::write_u32(exceptfds.wrapping_add(offset), out_except[index])
            {
                return -errno::EFAULT;
            }
        }

        if ready != 0 {
            return ready;
        }

        if immediate {
            return 0;
        }

        if let Some(value) = deadline {
            if timer::expired(value) {
                return 0;
            }
        }

        if signals::interrupted() {
            return -errno::EINTR;
        }

        process::yield_now();
    }
}
