// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Таблица процессов.
//!
//! Пока программы выполняются синхронно, таблица хранит идентичность и
//! код возврата, а не контексты для переключения. Она — основа для
//! будущих `fork`/`wait4`: когда появятся планировщик и отдельные
//! контексты, сюда добавятся сохранённые регистры и адресное
//! пространство.
//!
//! PID 1 закреплён за ядром и встроенной оболочкой. Каждая запущенная
//! программа получает следующий свободный PID.

use crate::errno;

/// Максимальное число одновременно живущих процессов.
pub const MAX_PROCESSES: usize = 16;

/// PID ядра и встроенной оболочки.
pub const KERNEL_PID: u32 = 1;

/// Специальный PID для `wait`: любой дочерний процесс.
pub const ANY_PID: i32 = -1;

#[derive(Clone, Copy, PartialEq)]
pub enum State {
    Free,
    Running,
    Zombie,
}

#[derive(Clone, Copy)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub state: State,
    pub exit_code: i32,
}

const FREE: Process = Process {
    pid: 0,
    parent: 0,
    state: State::Free,
    exit_code: 0,
};

static mut TABLE: [Process; MAX_PROCESSES] = [FREE; MAX_PROCESSES];
static mut NEXT_PID: u32 = KERNEL_PID + 1;
static mut CURRENT: u32 = 0;

fn slot(index: usize) -> *mut Process {
    unsafe {
        (core::ptr::addr_of_mut!(TABLE) as *mut Process).add(index)
    }
}

fn find(pid: u32) -> Option<usize> {
    unsafe {
        for index in 0..MAX_PROCESSES {
            if (*slot(index)).pid == pid && (*slot(index)).state != State::Free {
                return Some(index);
            }
        }

        None
    }
}

/// Создаёт PID 1 и делает его текущим.
pub fn init() {
    unsafe {
        *slot(0) = Process {
            pid: KERNEL_PID,
            parent: 0,
            state: State::Running,
            exit_code: 0,
        };

        NEXT_PID = KERNEL_PID + 1;
        CURRENT = KERNEL_PID;
    }
}

/// PID текущего процесса.
pub fn current_pid() -> u32 {
    unsafe { CURRENT }
}

/// Родитель текущего процесса.
pub fn current_parent() -> u32 {
    unsafe {
        match find(CURRENT) {
            Some(index) => (*slot(index)).parent,
            None => 0,
        }
    }
}

/// Делает процесс текущим.
pub fn set_current(pid: u32) {
    unsafe {
        CURRENT = pid;
    }
}

/// Выделяет процесс с указанным родителем.
pub fn create(parent: u32) -> Option<u32> {
    unsafe {
        for index in 0..MAX_PROCESSES {
            let entry = slot(index);

            if (*entry).state != State::Free {
                continue;
            }

            let mut pid = NEXT_PID;

            if pid == 0 || pid == KERNEL_PID {
                pid = KERNEL_PID + 1;
            }

            NEXT_PID = pid + 1;

            *entry = Process {
                pid,
                parent,
                state: State::Running,
                exit_code: 0,
            };

            return Some(pid);
        }

        None
    }
}

/// Завершает текущий процесс, оставляя его зомби до `wait`.
pub fn exit_current(code: i32) {
    unsafe {
        if let Some(index) = find(CURRENT) {
            let entry = slot(index);
            (*entry).state = State::Zombie;
            (*entry).exit_code = code;
        }
    }
}

/// Забирает зомби-ребёнка и возвращает его PID и код возврата.
///
/// `target` — конкретный PID или [`ANY_PID`]. Возвращает `None`, если
/// подходящего зомби нет.
pub fn reap_child(parent: u32, target: i32) -> Option<(u32, i32)> {
    unsafe {
        for index in 0..MAX_PROCESSES {
            let entry = slot(index);

            if (*entry).state != State::Zombie || (*entry).parent != parent {
                continue;
            }

            if target != ANY_PID && (*entry).pid != target as u32 {
                continue;
            }

            let pid = (*entry).pid;
            let code = (*entry).exit_code;
            *entry = FREE;

            return Some((pid, code));
        }

        None
    }
}

/// Уничтожает запись процесса по PID.
pub fn reap(pid: u32) {
    unsafe {
        if let Some(index) = find(pid) {
            *slot(index) = FREE;
        }
    }
}

/// `wait4`-подобная операция: забирает зомби-ребёнка текущего процесса.
///
/// `status` — адрес в user mode, куда записывается статус в кодировке
/// Linux (`exit_code << 8`). Возвращает PID ребёнка или `-ECHILD`.
pub fn wait_child(target: i32, status: u32) -> i32 {
    let parent = current_pid();

    let Some((pid, code)) = reap_child(parent, target) else {
        return -errno::ECHILD;
    };

    if status != 0 && !crate::usercopy::write_u32(status, (code as u32) << 8) {
        return -errno::EFAULT;
    }

    pid as i32
}
