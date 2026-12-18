// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Минимальный `futex` для однопоточных статических программ musl.
//!
//! В ядре пока нет потоков, поэтому строгая очередь ожидающих не нужна:
//! `WAIT` проверяет значение слова и кооперативно ждёт его изменения,
//! таймаута или сигнала; `WAKE`/`REQUEUE` завершаются успешно. Этого
//! достаточно для внутренних блокировок musl без создания потоков.

use crate::errno;
use crate::process;
use crate::signals;
use crate::timer;
use crate::usercopy;

const FUTEX_WAIT: u32 = 0;
const FUTEX_WAKE: u32 = 1;
const FUTEX_REQUEUE: u32 = 3;
const FUTEX_WAIT_BITSET: u32 = 9;
const FUTEX_WAKE_BITSET: u32 = 10;
const FUTEX_PRIVATE_FLAG: u32 = 128;
const FUTEX_CLOCK_REALTIME: u32 = 256;

/// `futex(uaddr, op, val, timeout, uaddr2, val3)` (240/422).
pub fn futex(
    uaddr: u32,
    op: u32,
    val: u32,
    timeout: u32,
    uaddr2: u32,
    val3: u32,
    time64: bool,
) -> i32 {
    let command = op & 0x7f;

    match command {
        FUTEX_WAIT | FUTEX_WAIT_BITSET => {
            if uaddr == 0 || uaddr & 3 != 0 {
                return -errno::EINVAL;
            }

            let Some(current) = usercopy::read_u32(uaddr) else {
                return -errno::EFAULT;
            };

            if current != val {
                return -errno::EAGAIN;
            }

            if command == FUTEX_WAIT_BITSET && val3 == 0 {
                return -errno::EINVAL;
            }

            let deadline = if timeout == 0 {
                0
            } else {
                match read_timeout(timeout, time64) {
                    Some(value) => value,
                    None => return -errno::EINVAL,
                }
            };

            loop {
                let Some(now_value) = usercopy::read_u32(uaddr) else {
                    return -errno::EFAULT;
                };

                if now_value != val {
                    return 0;
                }

                if timeout != 0 && deadline == 0 {
                    return -errno::ETIMEDOUT;
                }

                if deadline != 0 && timer::expired(deadline) {
                    return -errno::ETIMEDOUT;
                }

                if signals::interrupted() {
                    return -errno::EINTR;
                }

                process::yield_now();
            }
        }
        FUTEX_WAKE | FUTEX_WAKE_BITSET => {
            if uaddr == 0 || uaddr & 3 != 0 {
                return -errno::EINVAL;
            }
            if command == FUTEX_WAKE_BITSET && val3 == 0 {
                return -errno::EINVAL;
            }
            0
        }
        FUTEX_REQUEUE => {
            if uaddr == 0 || uaddr2 == 0 {
                return -errno::EINVAL;
            }
            0
        }
        _ => {
            let _ = (FUTEX_PRIVATE_FLAG, FUTEX_CLOCK_REALTIME);
            -errno::ENOSYS
        }
    }
}

fn read_timeout(pointer: u32, time64: bool) -> Option<u64> {
    if time64 {
        let sec_low = usercopy::read_u32(pointer)? as u64;
        let sec_high = usercopy::read_u32(pointer.wrapping_add(4))? as u64;
        let nsec_low = usercopy::read_u32(pointer.wrapping_add(8))? as u64;
        let nsec_high = usercopy::read_u32(pointer.wrapping_add(12))? as u64;
        let seconds = sec_low | (sec_high << 32);
        let nanos = nsec_low | (nsec_high << 32);

        if nanos >= 1_000_000_000 {
            return None;
        }

        Some(timer::deadline_nanos(seconds, nanos as u32))
    } else {
        let seconds = usercopy::read_u32(pointer)? as u64;
        let nanos = usercopy::read_u32(pointer.wrapping_add(4))? as u64;

        if nanos >= 1_000_000_000 {
            return None;
        }

        Some(timer::deadline_nanos(seconds, nanos as u32))
    }
}
