// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Сигналы POSIX: состояния процесса, доставка на возврате из `int 0x80`,
//! `kill`/`signal`/`sigaction`/`sigprocmask`/`sigpending`, `alarm`, `pause`
//! и `nanosleep`.
//!
//! Доставка кооперативная: аппаратных прерываний в ring 3 пока нет,
//! поэтому ожидающий сигнал проверяется на возврате из системного вызова
//! (а также в циклах `pause`/`nanosleep`/`wait4`). Обработчик получает
//! один аргумент `int sig`; `SA_SIGINFO` и альтернативный стек не
//! поддерживаются.

use crate::errno;
use crate::process::{self, Style, MAX_PROCESSES};
use crate::timer;
use crate::usercopy;

pub const NSIG: usize = 32;

pub const SIGHUP: u32 = 1;
pub const SIGINT: u32 = 2;
pub const SIGQUIT: u32 = 3;
pub const SIGILL: u32 = 4;
pub const SIGTRAP: u32 = 5;
pub const SIGABRT: u32 = 6;
pub const SIGBUS: u32 = 7;
pub const SIGFPE: u32 = 8;
pub const SIGKILL: u32 = 9;
pub const SIGUSR1: u32 = 10;
pub const SIGSEGV: u32 = 11;
pub const SIGUSR2: u32 = 12;
pub const SIGPIPE: u32 = 13;
pub const SIGALRM: u32 = 14;
pub const SIGTERM: u32 = 15;
pub const SIGCHLD: u32 = 17;
pub const SIGCONT: u32 = 18;
pub const SIGSTOP: u32 = 19;
pub const SIGTSTP: u32 = 20;
pub const SIGTTIN: u32 = 21;
pub const SIGTTOU: u32 = 22;
pub const SIGWINCH: u32 = 28;

pub const SIG_DFL: u32 = 0;
pub const SIG_IGN: u32 = 1;

pub const SA_NOCLDSTOP: u32 = 0x0000_0001;
pub const SA_NOCLDWAIT: u32 = 0x0000_0002;
pub const SA_SIGINFO: u32 = 0x0000_0004;
pub const SA_ONSTACK: u32 = 0x0800_0000;
pub const SA_RESTART: u32 = 0x1000_0000;
pub const SA_NODEFER: u32 = 0x4000_0000;
pub const SA_RESETHAND: u32 = 0x8000_0000;
pub const SA_RESTORER: u32 = 0x0400_0000;

pub const SIG_BLOCK: i32 = 0;
pub const SIG_UNBLOCK: i32 = 1;
pub const SIG_SETMASK: i32 = 2;

const SIGFRAME_MAGIC: u32 = 0x5046_5347; // "PFSG"
const SIGFRAME_MAGIC_OFFSET: usize = 80;
const SIGFRAME_SAVE_OFFSET: usize = 16;
const SIGFRAME_TRAMPOLINE_OFFSET: usize = 68;
const SIGFRAME_INFO_OFFSET: usize = 96;
const SIGFRAME_UCONTEXT_OFFSET: usize = 224;
const SIGFRAME_TOTAL: usize = 256;
/// На сколько байт user ESP после `ret` из обработчика выше начала кадра:
/// [esp] = адрес возврата (restorer), [esp+4] = аргумент `sig`.
const SIGRETURN_FRAME_BACK: u32 = 4;

/// Действие сигнала (совместимо со старым `struct sigaction` Linux i386).
#[derive(Clone, Copy)]
pub struct SignalAction {
    pub handler: u32,
    pub restorer: u32,
    pub mask: u32,
    pub flags: u32,
}

impl SignalAction {
    pub const fn default_action() -> Self {
        Self {
            handler: SIG_DFL,
            restorer: 0,
            mask: 0,
            flags: 0,
        }
    }
}

/// Состояние сигналов одного процесса.
#[derive(Clone, Copy)]
pub struct SignalState {
    pub pending: u32,
    pub blocked: u32,
    pub actions: [SignalAction; NSIG],
    /// Информация о последнем завершившемся ребёнке для `SA_SIGINFO`.
    pub child_pid: u32,
    pub child_code: i32,
    pub child_status: i32,
    pub child_uid: u32,
}

impl SignalState {
    pub const fn new() -> Self {
        Self {
            pending: 0,
            blocked: 0,
            actions: [SignalAction::default_action(); NSIG],
            child_pid: 0,
            child_code: 0,
            child_status: 0,
            child_uid: 0,
        }
    }
}

fn signal_bit(signal: u32) -> Option<u32> {
    if (1..=31).contains(&signal) {
        Some(1u32 << (signal - 1))
    } else {
        None
    }
}

fn signal_from_bit(bit: u32) -> u32 {
    bit.trailing_zeros() + 1
}

fn low_signal(mask: u32) -> Option<u32> {
    if mask == 0 {
        None
    } else {
        Some(signal_from_bit(mask & mask.wrapping_neg()))
    }
}

fn blocked_mask(mask: u32) -> u32 {
    // SIGKILL и SIGSTOP нельзя блокировать.
    mask & !signal_bit(SIGKILL).unwrap_or(0)
        & !signal_bit(SIGSTOP).unwrap_or(0)
        & 0x7fff_ffff
}

fn default_ignores(signal: u32) -> bool {
    matches!(
        signal,
        SIGCHLD | SIGCONT | 23 | 28 | 29 | 30 // SIGURG/SIGWINCH/SIGIO/SIGPWR
    )
}

fn default_is_stop(signal: u32) -> bool {
    matches!(signal, SIGSTOP | SIGTSTP | SIGTTIN | SIGTTOU)
}

fn stop_signal_bits() -> u32 {
    signal_bit(SIGSTOP).unwrap_or(0)
        | signal_bit(SIGTSTP).unwrap_or(0)
        | signal_bit(SIGTTIN).unwrap_or(0)
        | signal_bit(SIGTTOU).unwrap_or(0)
}

fn action_for(process: *mut process::Process, signal: u32) -> SignalAction {
    unsafe { (*process).signals.actions[signal as usize] }
}

fn action_is_ignored(process: *mut process::Process, signal: u32) -> bool {
    if signal == SIGKILL || signal == SIGSTOP {
        return false;
    }

    let action = action_for(process, signal);

    action.handler == SIG_IGN
        || (action.handler == SIG_DFL && default_ignores(signal))
}

fn queue_signal(process: *mut process::Process, signal: u32) -> bool {
    let Some(bit) = signal_bit(signal) else {
        return false;
    };

    if signal == SIGCONT {
        let (was_stopped, parent) = unsafe {
            // SIGCONT снимает ожидающие сигналы остановки и продолжает
            // остановленный процесс, даже если сам SIGCONT блокируется
            // или игнорируется.
            (*process).signals.pending &= !stop_signal_bits();
            let was_stopped = (*process).state == process::State::Stopped;
            let parent = (*process).parent;

            if was_stopped {
                (*process).state = process::State::Ready;
                (*process).stop_signal = 0;
                (*process).stop_event = false;
                (*process).continue_event = true;
            } else if (*process).state == process::State::Blocked {
                (*process).state = process::State::Ready;
            }

            (was_stopped, parent)
        };

        if was_stopped {
            process::wake_pid(parent);
            notify_child_stop(parent);
        }

        if action_is_ignored(process, SIGCONT) {
            return false;
        }

        unsafe {
            (*process).signals.pending |= bit;
        }

        return true;
    }

    if signal != SIGKILL && action_is_ignored(process, signal) {
        return false;
    }

    unsafe {
        if signal == SIGKILL {
            // Остановленный процесс не вернётся в user mode сам: будим
            // его, чтобы он доставил SIGKILL и завершился.
            if (*process).state == process::State::Stopped {
                (*process).state = process::State::Ready;
                (*process).stop_signal = 0;
                (*process).stop_event = false;
            } else if (*process).state == process::State::Blocked {
                (*process).state = process::State::Ready;
            }
        } else if (*process).state == process::State::Blocked {
            // Сигнал прерывает блокирующий wait4.
            (*process).state = process::State::Ready;
        }

        (*process).signals.pending |= bit;
    }

    true
}

fn queue_signal_pid(pid: u32, signal: u32) -> bool {
    let Some(index) = process::index_of(pid) else {
        return false;
    };
    let Some(process) = process::process_at(index) else {
        return false;
    };

    queue_signal(process, signal)
}

/// Ставит сигнал текущему процессу (например, синхронный `SIGPIPE`).
pub fn raise_current_signal(signal: u32) -> bool {
    let Some(caller) = process::current_process_mut() else {
        return false;
    };

    if unsafe { (*caller).style == Style::Kernel } {
        return false;
    }

    queue_signal(caller, signal)
}

/// Отправляет сигнал всем процессам группы (используется терминалом).
pub fn send_group_signal(pgrp: u32, signal: u32) -> bool {
    let mut found = false;

    for index in 0..MAX_PROCESSES {
        let Some(target) = process::process_at(index) else {
            continue;
        };

        if unsafe { (*target).pgrp == pgrp } {
            found = true;

            let state = unsafe { (*target).state };

            if unsafe { (*target).pid } != process::KERNEL_PID
                && !matches!(state, process::State::Free | process::State::Zombie)
            {
                queue_signal(target, signal);
            }
        }
    }

    found
}

/// Существует ли группа процессов в указанной сессии.
pub fn group_exists_in_session(pgrp: u32, session: u32) -> bool {
    if pgrp == 0 {
        return false;
    }

    for index in 0..MAX_PROCESSES {
        let Some(target) = process::process_at(index) else {
            continue;
        };

        if unsafe { (*target).pgrp == pgrp && (*target).session == session } {
            return true;
        }
    }

    false
}

/// Игнорируется ли сигнал текущим процессом (в том числе по умолчанию).
pub fn current_signal_ignored(signal: u32) -> bool {
    let Some(caller) = process::current_process_mut() else {
        return false;
    };

    action_is_ignored(caller, signal)
}

/// Заблокирован ли сигнал текущим процессом.
pub fn current_signal_blocked(signal: u32) -> bool {
    let Some(bit) = signal_bit(signal) else {
        return false;
    };
    let Some(caller) = process::current_process_mut() else {
        return false;
    };

    unsafe { (*caller).signals.blocked & bit != 0 }
}

/// Действие по умолчанию для сигнала текущего процесса — остановка.
pub fn current_signal_default_stop(signal: u32) -> bool {
    let Some(caller) = process::current_process_mut() else {
        return false;
    };

    let action = action_for(caller, signal);
    action.handler == SIG_DFL && default_is_stop(signal)
}

/// Уведомляет родителя о завершении ребёнка сигналом `SIGCHLD`.
pub fn notify_child_exit(parent: u32, child_pid: u32, code: i32, term_signal: u32) {
    if parent == 0 || parent == process::KERNEL_PID {
        return;
    }

    let child_code = if term_signal != 0 { 2 } else { 1 };
    let child_status = if term_signal != 0 { term_signal as i32 } else { code };
    if let Some(index) = process::index_of(parent) {
        if let Some(entry) = process::process_at(index) {
            unsafe {
                (*entry).signals.child_pid = child_pid;
                (*entry).signals.child_code = child_code;
                (*entry).signals.child_status = child_status;
                (*entry).signals.child_uid = (*entry).uid;
            }
        }
    }

    let _ = queue_signal_pid(parent, SIGCHLD);
}

/// Уведомляет родителя об остановке/продолжении ребёнка. При
/// `SA_NOCLDSTOP` на `SIGCHLD` уведомление не отправляется.
pub fn notify_child_stop(parent: u32) {
    if parent == 0 || parent == process::KERNEL_PID {
        return;
    }

    let Some(index) = process::index_of(parent) else {
        return;
    };
    let Some(entry) = process::process_at(index) else {
        return;
    };

    if action_for(entry, SIGCHLD).flags & SA_NOCLDSTOP != 0 {
        return;
    }

    let _ = queue_signal(entry, SIGCHLD);
}

/// Сбрасывает обработчики, перехваченные процессом, при успешном `execve`.
///
/// Как и в POSIX/Linux, игнорируемые сигналы и маска блокировки
/// сохраняются, а ожидающие сигналы остаются ожидающими.
pub fn reset_on_exec(pid: u32) {
    let Some(index) = process::index_of(pid) else {
        return;
    };
    let Some(process) = process::process_at(index) else {
        return;
    };

    unsafe {
        let state = &mut (*process).signals;

        for signal in 1..NSIG {
            if state.actions[signal].handler != SIG_IGN {
                state.actions[signal] = SignalAction::default_action();
            } else {
                state.actions[signal].mask = 0;
                state.actions[signal].flags = 0;
                state.actions[signal].restorer = 0;
            }
        }

        (*process).alarm_deadline = 0;
        (*process).signal_restore_active = false;
    }
}

/// То же самое для текущего процесса (`execve`).
pub fn reset_current_on_exec() {
    let pid = process::current_pid();
    reset_on_exec(pid);
}

fn can_signal(caller_euid: u32, caller_pid: u32, target: *mut process::Process) -> bool {
    if caller_euid == 0 {
        return true;
    }

    unsafe {
        caller_pid == (*target).pid
            || caller_euid == (*target).uid
            || caller_euid == (*target).euid
            || caller_euid == (*target).suid
    }
}

/// `kill(pid, sig)` (номер Linux i386 37).
pub fn kill(pid: i32, signal: i32) -> i32 {
    if signal < 0 || signal > 31 {
        return -errno::EINVAL;
    }

    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    let caller_pid = unsafe { (*caller).pid };
    let caller_pgrp = unsafe { (*caller).pgrp };
    let caller_euid = unsafe { (*caller).euid };

    let mut found = false;
    let mut permitted = false;

    for index in 0..MAX_PROCESSES {
        let Some(target) = process::process_at(index) else {
            continue;
        };

        let target_pid = unsafe { (*target).pid };

        // PID 1 — ядро и встроенная оболочка; не даём его убить или
        // остановить из пользовательской программы.
        if target_pid == process::KERNEL_PID {
            continue;
        }

        let matches = if pid > 0 {
            target_pid == pid as u32
        } else if pid == 0 {
            unsafe { (*target).pgrp == caller_pgrp }
        } else if pid == -1 {
            true
        } else {
            let group = (-pid) as u32;
            unsafe { (*target).pgrp == group }
        };

        if !matches {
            continue;
        }

        found = true;

        if !can_signal(caller_euid, caller_pid, target) {
            continue;
        }

        permitted = true;

        if signal != 0 {
            queue_signal(target, signal as u32);
        }
    }

    if permitted {
        0
    } else if found {
        -errno::EPERM
    } else {
        -errno::ESRCH
    }
}

fn read_old_action(pointer: u32) -> Option<(u32, u32, u32, u32)> {
    let handler = usercopy::read_u32(pointer)?;
    let mask = usercopy::read_u32(pointer.wrapping_add(4))?;
    let flags = usercopy::read_u32(pointer.wrapping_add(8))?;
    let restorer = usercopy::read_u32(pointer.wrapping_add(12))?;
    Some((handler, mask, flags, restorer))
}

fn write_old_action(pointer: u32, action: SignalAction) -> bool {
    usercopy::write_u32(pointer, action.handler)
        && usercopy::write_u32(pointer.wrapping_add(4), action.mask)
        && usercopy::write_u32(pointer.wrapping_add(8), action.flags)
        && usercopy::write_u32(pointer.wrapping_add(12), action.restorer)
}

/// Старый Linux-вызов `sigaction` (номер 67).
pub fn sigaction(signal: i32, act: u32, oldact: u32) -> i32 {
    if signal <= 0 || signal > 31 {
        return -errno::EINVAL;
    }

    let signal = signal as u32;
    let index = signal as usize;

    if signal == SIGKILL || signal == SIGSTOP {
        return -errno::EINVAL;
    }

    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    if oldact != 0 {
        if !usercopy::access(oldact, 16, true) {
            return -errno::EFAULT;
        }
    }

    let new_action = if act != 0 {
        let Some((handler, mask, flags, restorer)) = read_old_action(act) else {
            return -errno::EFAULT;
        };

        if flags & SA_ONSTACK != 0 {
            return -errno::EINVAL;
        }

        Some(SignalAction {
            handler,
            restorer,
            mask: blocked_mask(mask),
            flags,
        })
    } else {
        None
    };

    unsafe {
        let state = &mut (*caller).signals;
        let old_action = state.actions[index];

        if oldact != 0 && !write_old_action(oldact, old_action) {
            return -errno::EFAULT;
        }

        if let Some(action) = new_action {
            state.actions[index] = action;

            // Смена обработки на SIG_IGN отбрасывает ожидающий сигнал;
            // установка SIG_DFL не должна терять уже доставленный сигнал.
            if action.handler == SIG_IGN {
                state.pending &= !signal_bit(signal).unwrap_or(0);
            }
        }
    }

    0
}

/// Старый Linux-вызов `signal` (номер 48).
///
/// Возвращает прежний обработчик или `-errno`. Если у действия нет
/// restorer, ядро подставит небольшую заглушку на user-стеке.
pub fn signal_syscall(signal: i32, handler: u32) -> i32 {
    if signal <= 0 || signal > 31 {
        return -errno::EINVAL;
    }

    let signal_u = signal as u32;

    if signal_u == SIGKILL || signal_u == SIGSTOP {
        return -errno::EINVAL;
    }

    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    unsafe {
        let state = &mut (*caller).signals;
        let old = state.actions[signal_u as usize];
        state.actions[signal_u as usize] = SignalAction {
            handler,
            restorer: 0,
            mask: 0,
            flags: 0,
        };

        if handler == SIG_IGN {
            state.pending &= !signal_bit(signal_u).unwrap_or(0);
        }

        old.handler as i32
    }
}

/// `sigprocmask(how, set, oldset)` (старый Linux-вызов 126).
pub fn sigprocmask(how: i32, set: u32, oldset: u32) -> i32 {
    if !matches!(how, SIG_BLOCK | SIG_UNBLOCK | SIG_SETMASK) {
        return -errno::EINVAL;
    }

    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    if oldset != 0 && !usercopy::access(oldset, 4, true) {
        return -errno::EFAULT;
    }

    let new_set = if set != 0 {
        match usercopy::read_u32(set) {
            Some(value) => Some(blocked_mask(value)),
            None => return -errno::EFAULT,
        }
    } else {
        None
    };

    unsafe {
        let state = &mut (*caller).signals;
        let old_mask = state.blocked;

        if oldset != 0 && !usercopy::write_u32(oldset, old_mask) {
            return -errno::EFAULT;
        }

        if let Some(value) = new_set {
            state.blocked = match how {
                SIG_BLOCK => blocked_mask(old_mask | value),
                SIG_UNBLOCK => blocked_mask(old_mask & !value),
                SIG_SETMASK => value,
                _ => old_mask,
            };
        }
    }

    0
}


fn read_rt_action(pointer: u32) -> Option<(u32, u32, u32, u32)> {
    let handler = usercopy::read_u32(pointer)?;
    let flags = usercopy::read_u32(pointer.wrapping_add(4))?;
    let restorer = usercopy::read_u32(pointer.wrapping_add(8))?;
    let mask = usercopy::read_u32(pointer.wrapping_add(12))?;
    Some((handler, flags, restorer, mask))
}

fn write_rt_action(pointer: u32, action: SignalAction) -> bool {
    usercopy::write_u32(pointer, action.handler)
        && usercopy::write_u32(pointer.wrapping_add(4), action.flags)
        && usercopy::write_u32(pointer.wrapping_add(8), action.restorer)
        && usercopy::write_u32(pointer.wrapping_add(12), action.mask)
        && usercopy::write_u32(pointer.wrapping_add(16), 0)
}

/// `rt_sigaction(sig, act, oldact, sigsetsize)` (номер 174).
///
/// Формат `struct k_sigaction` у musl i386:
/// `{ handler, flags, restorer, mask[2] }`. Старшее слово маски пока
/// игнорируется: ядро поддерживает сигналы 1..31.
pub fn rt_sigaction(
    signal: i32,
    act: u32,
    oldact: u32,
    sigsetsize: u32,
) -> i32 {
    if sigsetsize < 8 {
        return -errno::EINVAL;
    }

    if signal <= 0 || signal > 31 {
        return -errno::EINVAL;
    }

    let signal = signal as u32;
    let index = signal as usize;

    if signal == SIGKILL || signal == SIGSTOP {
        return -errno::EINVAL;
    }

    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    if oldact != 0 && !usercopy::access(oldact, 20, true) {
        return -errno::EFAULT;
    }

    let new_action = if act != 0 {
        let Some((handler, flags, restorer, mask)) = read_rt_action(act) else {
            return -errno::EFAULT;
        };

        if flags & SA_ONSTACK != 0 {
            return -errno::EINVAL;
        }

        Some(SignalAction {
            handler,
            restorer,
            mask: blocked_mask(mask),
            flags,
        })
    } else {
        None
    };

    unsafe {
        let state = &mut (*caller).signals;
        let old_action = state.actions[index];

        if oldact != 0 && !write_rt_action(oldact, old_action) {
            return -errno::EFAULT;
        }

        if let Some(action) = new_action {
            state.actions[index] = action;

            if action.handler == SIG_IGN {
                state.pending &= !signal_bit(signal).unwrap_or(0);
            }
        }
    }

    0
}

fn read_sigset(pointer: u32) -> Option<u32> {
    usercopy::read_u32(pointer)
}

fn write_sigset(pointer: u32, mask: u32) -> bool {
    usercopy::write_u32(pointer, mask)
        && usercopy::write_u32(pointer.wrapping_add(4), 0)
}

/// `rt_sigprocmask(how, set, oldset, sigsetsize)` (номер 175).
pub fn rt_sigprocmask(
    how: i32,
    set: u32,
    oldset: u32,
    sigsetsize: u32,
) -> i32 {
    if sigsetsize < 8 {
        return -errno::EINVAL;
    }

    if !matches!(how, SIG_BLOCK | SIG_UNBLOCK | SIG_SETMASK) {
        return -errno::EINVAL;
    }

    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    if oldset != 0 && !usercopy::access(oldset, 8, true) {
        return -errno::EFAULT;
    }

    let new_set = if set != 0 {
        match read_sigset(set) {
            Some(value) => Some(blocked_mask(value)),
            None => return -errno::EFAULT,
        }
    } else {
        None
    };

    unsafe {
        let state = &mut (*caller).signals;
        let old_mask = state.blocked;

        if oldset != 0 && !write_sigset(oldset, old_mask) {
            return -errno::EFAULT;
        }

        if let Some(value) = new_set {
            state.blocked = match how {
                SIG_BLOCK => blocked_mask(old_mask | value),
                SIG_UNBLOCK => blocked_mask(old_mask & !value),
                SIG_SETMASK => value,
                _ => old_mask,
            };
        }
    }

    0
}

/// `rt_sigpending(set, sigsetsize)` (номер 176).
pub fn rt_sigpending(set: u32, sigsetsize: u32) -> i32 {
    if sigsetsize < 8 {
        return -errno::EINVAL;
    }

    if set == 0 || !usercopy::access(set, 8, true) {
        return -errno::EFAULT;
    }

    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    let value = unsafe {
        let state = &(*caller).signals;
        state.pending & state.blocked
    };

    if write_sigset(set, value) {
        0
    } else {
        -errno::EFAULT
    }
}

/// `rt_sigsuspend(mask, sigsetsize)` (номер 179).
pub fn rt_sigsuspend(mask: u32, sigsetsize: u32) -> i32 {
    if sigsetsize < 8 {
        return -errno::EINVAL;
    }

    if mask == 0 || !usercopy::access(mask, 8, false) {
        return -errno::EFAULT;
    }

    let Some(value) = read_sigset(mask) else {
        return -errno::EFAULT;
    };

    sigsuspend_syscall(0, 0, value)
}

/// `sigaltstack(ss, old_ss)` (номер 186).
///
/// Альтернативный стек пока не используется доставкой сигналов, но вызов
/// принимается: программы проверяют его на старте, а установка стека не
/// должна ломать запуск.
pub fn sigaltstack(ss: u32, old_ss: u32) -> i32 {
    if ss != 0 {
        if !usercopy::access(ss, 12, false) {
            return -errno::EFAULT;
        }

        let flags = match usercopy::read_u32(ss.wrapping_add(4)) {
            Some(flags) => flags,
            None => return -errno::EFAULT,
        };

        if flags & 0x1 != 0 {
            return -errno::EINVAL;
        }
    }

    if old_ss != 0 {
        if !usercopy::access(old_ss, 12, true) {
            return -errno::EFAULT;
        }

        let output = [0u8; 12];
        if !usercopy::copy_to_user(old_ss, &output) {
            return -errno::EFAULT;
        }
    }

    0
}

/// `sgetmask` (68).
pub fn sigmask_get() -> i32 {
    let Some(caller) = process::current_process_mut() else {
        return 0;
    };

    unsafe { (*caller).signals.blocked as i32 }
}

/// `ssetmask` (69): возвращает прежнюю маску.
pub fn sigmask_set(mask: u32) -> i32 {
    let Some(caller) = process::current_process_mut() else {
        return 0;
    };

    unsafe {
        let state = &mut (*caller).signals;
        let old = state.blocked;
        state.blocked = blocked_mask(mask);
        old as i32
    }
}

/// `sigpending` (старый Linux-вызов 73).
pub fn sigpending(set: u32) -> i32 {
    if set == 0 || !usercopy::access(set, 4, true) {
        return -errno::EFAULT;
    }

    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    let value = unsafe {
        let state = &(*caller).signals;
        state.pending & state.blocked
    };

    if usercopy::write_u32(set, value) {
        0
    } else {
        -errno::EFAULT
    }
}

/// `alarm(seconds)` (номер 27).
pub fn alarm(seconds: u32) -> i32 {
    check_alarm();

    let Some(caller) = process::current_process_mut() else {
        return 0;
    };

    let old_deadline = unsafe { (*caller).alarm_deadline };
    let old_remaining = remaining_seconds(old_deadline);

    unsafe {
        (*caller).alarm_deadline = if seconds == 0 {
            0
        } else {
            timer::deadline(seconds)
        };
    }

    old_remaining
}

fn remaining_seconds(deadline: u64) -> i32 {
    if deadline == 0 || timer::expired(deadline) {
        return 0;
    }

    let tenths = timer::remaining_tenth_millis(deadline);
    let seconds = (tenths.saturating_add(9_999)) / 10_000;
    seconds.min(i32::MAX as u64) as i32
}

/// Проверяет истёкший `alarm` текущего процесса и ставит `SIGALRM`.
pub fn check_alarm() {
    let Some(caller) = process::current_process_mut() else {
        return;
    };

    if unsafe { (*caller).style == Style::Kernel } {
        return;
    }

    let deadline = unsafe { (*caller).alarm_deadline };

    if deadline != 0 && timer::expired(deadline) {
        unsafe {
            (*caller).alarm_deadline = 0;
        }
        let _ = queue_signal(caller, SIGALRM);
    }
}

/// Есть ли ожидающий сигнал, который будет доставлен (не игнорируется).
pub fn has_deliverable_signal() -> bool {
    let Some(caller) = process::current_process_mut() else {
        return false;
    };

    if unsafe { (*caller).style == Style::Kernel } {
        return false;
    }

    let state = unsafe { &(*caller).signals };
    let mut mask = state.pending & !state.blocked;

    if let Some(kill_bit) = signal_bit(SIGKILL) {
        mask |= state.pending & kill_bit;
    }

    while let Some(signal) = low_signal(mask) {
        let bit = signal_bit(signal).unwrap_or(0);

        if !action_is_ignored(caller, signal) {
            return true;
        }

        mask &= !bit;
    }

    false
}

/// Проверка прерывания системного вызова сигналом или `alarm`.
pub fn interrupted() -> bool {
    check_alarm();
    has_deliverable_signal()
}

/// `nanosleep(req, rem)` (номер 162).
pub fn nanosleep(req: u32, rem: u32) -> i32 {
    if req == 0 || !usercopy::access(req, 8, false) {
        return -errno::EFAULT;
    }

    let Some(seconds) = usercopy::read_u32(req) else {
        return -errno::EFAULT;
    };
    let Some(nanos) = usercopy::read_u32(req.wrapping_add(4)) else {
        return -errno::EFAULT;
    };

    if seconds > i32::MAX as u32 || nanos >= 1_000_000_000 {
        return -errno::EINVAL;
    }

    if seconds == 0 && nanos == 0 {
        return 0;
    }

    let deadline = timer::deadline_nanos(seconds as u64, nanos);

    loop {
        check_alarm();

        if has_deliverable_signal() {
            if rem != 0 {
                write_remaining_timespec(rem, deadline);
            }
            return -errno::EINTR;
        }

        if timer::expired(deadline) {
            return 0;
        }

        process::yield_now();
    }
}

fn write_remaining_timespec(pointer: u32, deadline: u64) {
    let tenths = timer::remaining_tenth_millis(deadline);
    let total_nanos = tenths.saturating_mul(100_000);
    let seconds = total_nanos / 1_000_000_000;
    let nanos = total_nanos % 1_000_000_000;

    let _ = usercopy::write_u32(pointer, seconds as u32);
    let _ = usercopy::write_u32(pointer.wrapping_add(4), nanos as u32);
}

/// `pause()` (номер 29): ждёт сигнал или `alarm`.
pub fn pause_syscall() -> i32 {
    loop {
        check_alarm();

        if has_deliverable_signal() {
            return -errno::EINTR;
        }

        process::yield_now();
    }
}

fn put_word(buffer: &mut [u8; 128], index: usize, value: u32) {
    let offset = index * 4;
    buffer[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_word_bytes(buffer: &mut [u8], offset: usize, value: u32) {
    buffer[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// Строит на user-стеке кадр `sigreturn` и перенаправляет возврат в
/// обработчик.
///
/// Раскладка кадра (все адреса — от `base`):
/// - `+0`: адрес возврата обработчика (restorer или заглушка);
/// - `+4`: аргумент обработчика `sig`;
/// - `+8`: сигнатура кадра;
/// - `+12..64`: сохранённые регистры и iret-кадр;
/// - `+64..73`: заглушка `mov eax,119; int 0x80; ud2`.
///
/// ESP обработчика указывает на `base`, поэтому его `push` растут вниз и
/// не затирают кадр, лежащий выше.
fn setup_signal_frame(
    frame: *mut u32,
    process: *mut process::Process,
    signal: u32,
    old_mask: u32,
    action: SignalAction,
) -> bool {
    let old_sp = unsafe { *frame.add(11) };

    if old_sp < 320 {
        return false;
    }

    // Кадр целиком ниже старого user ESP, с выравниванием по 16.
    let base = old_sp.wrapping_sub(320) & !0x0F;

    if base < 0x1000 || base.wrapping_add(SIGFRAME_TOTAL as u32) > old_sp {
        return false;
    }

    let mut buffer = [0u8; SIGFRAME_TOTAL];

    // Заглушка sigreturn: mov eax,119; int 0x80; ud2.
    let trampoline = [
        0xB8, 0x77, 0x00, 0x00, 0x00, 0xCD, 0x80, 0x0F, 0x0B,
    ];
    buffer[SIGFRAME_TRAMPOLINE_OFFSET
        ..SIGFRAME_TRAMPOLINE_OFFSET + trampoline.len()]
        .copy_from_slice(&trampoline);

    let trampoline_address = base.wrapping_add(SIGFRAME_TRAMPOLINE_OFFSET as u32);
    let restorer = if action.restorer != 0 {
        action.restorer
    } else {
        trampoline_address
    };
    let info_address = base.wrapping_add(SIGFRAME_INFO_OFFSET as u32);
    let ucontext_address = base.wrapping_add(SIGFRAME_UCONTEXT_OFFSET as u32);

    put_word_bytes(&mut buffer, 0, restorer);
    put_word_bytes(&mut buffer, 4, signal);
    put_word_bytes(&mut buffer, 8, info_address);
    put_word_bytes(&mut buffer, 12, ucontext_address);
    put_word_bytes(&mut buffer, SIGFRAME_MAGIC_OFFSET, SIGFRAME_MAGIC);

    let save = SIGFRAME_SAVE_OFFSET;
    let mut put_saved = |index: usize, value: u32| {
        let offset = save + index * 4;
        buffer[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    };

    put_saved(0, old_mask);
    put_saved(1, unsafe { *frame.add(0) }); // EDI
    put_saved(2, unsafe { *frame.add(1) }); // ESI
    put_saved(3, unsafe { *frame.add(2) }); // EBP
    put_saved(4, unsafe { *frame.add(4) }); // EBX
    put_saved(5, unsafe { *frame.add(5) }); // EDX
    put_saved(6, unsafe { *frame.add(6) }); // ECX
    put_saved(7, unsafe { *frame.add(7) }); // EAX
    put_saved(8, unsafe { *frame.add(8) }); // EIP
    put_saved(9, unsafe { *frame.add(9) }); // CS
    put_saved(10, unsafe { *frame.add(10) }); // EFLAGS
    put_saved(11, unsafe { *frame.add(11) }); // user ESP
    put_saved(12, unsafe { *frame.add(12) }); // SS

    // i386 siginfo_t: signo, errno, code, затем pid/uid/status для SIGCHLD.
    let info = SIGFRAME_INFO_OFFSET;
    buffer[info..info + 4].copy_from_slice(&signal.to_le_bytes());
    buffer[info + 4..info + 8].copy_from_slice(&0u32.to_le_bytes());
    let (si_code, si_pid, si_uid, si_status) = unsafe {
        let state = &(*process).signals;
        if signal == SIGCHLD && state.child_code != 0 {
            (state.child_code as u32, state.child_pid, state.child_uid, state.child_status as u32)
        } else {
            (0u32, 0u32, 0u32, 0u32)
        }
    };
    buffer[info + 8..info + 12].copy_from_slice(&si_code.to_le_bytes());
    buffer[info + 12..info + 16].copy_from_slice(&si_pid.to_le_bytes());
    buffer[info + 16..info + 20].copy_from_slice(&si_uid.to_le_bytes());
    buffer[info + 20..info + 24].copy_from_slice(&si_status.to_le_bytes());

    if !usercopy::copy_to_user(base, &buffer[..SIGFRAME_TOTAL]) {
        return false;
    }

    // Обработчик получает чистые регистры и стек с аргументами `sig`
    // (а для SA_SIGINFO также `siginfo_t *` и `ucontext_t *`).
    unsafe {
        let saved_cs = *frame.add(9);
        let saved_ss = *frame.add(12);
        let saved_flags = *frame.add(10);

        *frame.add(0) = 0; // EDI
        *frame.add(1) = 0; // ESI
        *frame.add(2) = 0; // EBP
        *frame.add(4) = 0; // EBX
        *frame.add(5) = 0; // EDX
        *frame.add(6) = 0; // ECX
        *frame.add(7) = 0; // EAX
        *frame.add(8) = action.handler;
        *frame.add(9) = saved_cs;
        *frame.add(10) = (saved_flags
            & !((1 << 8) | (1 << 10) | (1 << 14) | 0x300))
            | 0x2;
        *frame.add(11) = base;
        *frame.add(12) = saved_ss;
    }

    true
}

/// Доставляет один ожидающий сигнал, изменяя кадр возврата в ring 3.
fn deliver_pending(frame: *mut u32, process: *mut process::Process) {
    loop {
        let (pending, blocked) = unsafe {
            let state = &(*process).signals;
            (state.pending, state.blocked)
        };
        let mut mask = pending & !blocked;

        if let Some(kill_bit) = signal_bit(SIGKILL) {
            mask |= pending & kill_bit;
        }

        let Some(signal) = low_signal(mask) else {
            return;
        };
        let bit = signal_bit(signal).unwrap_or(0);

        unsafe {
            (*process).signals.pending &= !bit;
        }

        // Если сигнал прервал `sigsuspend`, обработчик должен выполняться с
        // исходной маской (её же восстановит `sigreturn`), хотя сам сигнал
        // был доставлен благодаря временной маске.
        if unsafe { (*process).signal_restore_active } {
            let original = unsafe { (*process).signal_restore_mask };
            unsafe {
                (*process).signal_restore_active = false;
                (*process).signals.blocked = original;
            }
        }

        if signal == SIGKILL {
            crate::exec::terminate_program(signal as i32);
        }

        let action = action_for(process, signal);

        if action.handler == SIG_IGN
            || (action.handler == SIG_DFL && default_ignores(signal))
        {
            continue;
        }

        if action.handler == SIG_DFL && default_is_stop(signal) {
            process::stop_current(signal);
            continue;
        }

        if action.handler == SIG_DFL {
            crate::exec::terminate_program(signal as i32);
        }

        let old_mask = unsafe { (*process).signals.blocked };
        let mut new_mask = old_mask | action.mask | bit;

        if action.flags & SA_NODEFER != 0 {
            new_mask &= !bit;
        }

        new_mask = blocked_mask(new_mask);

        unsafe {
            (*process).signals.blocked = new_mask;

            if action.flags & SA_RESETHAND != 0 {
                (*process).signals.actions[signal as usize] =
                    SignalAction::default_action();
            }
        }

        if !setup_signal_frame(frame, process, signal, old_mask, action) {
            crate::exec::terminate_program(SIGSEGV as i32);
        }

        return;
    }
}

/// Вызывается в конце `syscall_handler` перед возвратом в ring 3.
pub fn on_syscall_return(frame: *mut u32) {
    if frame.is_null() {
        return;
    }

    check_alarm();

    let Some(caller) = process::current_process_mut() else {
        return;
    };

    if unsafe { (*caller).style == Style::Kernel } {
        return;
    }

    deliver_pending(frame, caller);
}

/// `sigreturn` (номер 119): восстанавливает кадр, сохранённый доставкой.
pub fn sigreturn(frame: *mut u32) -> i32 {
    if frame.is_null() {
        return -errno::EFAULT;
    }

    let user_esp = unsafe { *frame.add(11) };

    if user_esp < SIGRETURN_FRAME_BACK + 4 {
        return -errno::EFAULT;
    }

    let read_magic = |base: u32| -> Option<u32> {
        let pointer = base.wrapping_add(SIGFRAME_MAGIC_OFFSET as u32);
        usercopy::read_u32(pointer)
    };

    // plibc и `__restore_rt` оставляют ESP на 4 байта выше начала кадра
    // (после `ret` из обработчика), а старый musl `__restore` делает ещё
    // `popl %eax` и приходит с ESP на 8 байт выше. Выбираем кандидата по
    // сигнатуре кадра, чтобы поддержать оба соглашения.
    let mut base = user_esp.wrapping_sub(SIGRETURN_FRAME_BACK);

    if read_magic(base) != Some(SIGFRAME_MAGIC) {
        let alternative = user_esp.wrapping_sub(SIGRETURN_FRAME_BACK + 4);

        if read_magic(alternative) == Some(SIGFRAME_MAGIC) {
            base = alternative;
        } else {
            return -errno::EFAULT;
        }
    }

    if base < 0x1000 {
        return -errno::EFAULT;
    }

    let mut bytes = [0u8; SIGFRAME_TOTAL];

    if !usercopy::copy_from_user(&mut bytes, base) {
        return -errno::EFAULT;
    }

    let read = |index: usize| -> u32 {
        let offset = index * 4;
        u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    };

    let saved = SIGFRAME_SAVE_OFFSET / 4;

    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    unsafe {
        (*caller).signals.blocked = blocked_mask(read(saved));

        *frame.add(0) = read(saved + 1); // EDI
        *frame.add(1) = read(saved + 2); // ESI
        *frame.add(2) = read(saved + 3); // EBP
        *frame.add(4) = read(saved + 4); // EBX
        *frame.add(5) = read(saved + 5); // EDX
        *frame.add(6) = read(saved + 6); // ECX
        *frame.add(7) = read(saved + 7); // EAX
        *frame.add(8) = read(saved + 8); // EIP
        *frame.add(9) = read(saved + 9); // CS
        *frame.add(10) = read(saved + 10); // EFLAGS
        *frame.add(11) = read(saved + 11); // user ESP
        *frame.add(12) = read(saved + 12); // SS
    }

    0
}

/// `sigsuspend(mask)` (старый Linux-вызов 72).
///
/// Вызов получает три аргумента: два исторических (`history0`,
/// `history1`, игнорируются) и саму маску. На время ожидания маска
/// заменяется, а после получения сигнала восстанавливается до возврата
/// `-EINTR`; доставка обработчика происходит уже с исходной маской.
pub fn sigsuspend_syscall(_history0: u32, _history1: u32, mask: u32) -> i32 {
    let Some(caller) = process::current_process_mut() else {
        return -errno::ESRCH;
    };

    let old_mask = unsafe { (*caller).signals.blocked };
    unsafe {
        (*caller).signals.blocked = blocked_mask(mask);
    }

    loop {
        check_alarm();

        if has_deliverable_signal() {
            unsafe {
                (*caller).signal_restore_mask = old_mask;
                (*caller).signal_restore_active = true;
            }
            return -errno::EINTR;
        }

        process::yield_now();
    }
}
