// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Таблица процессов и кооперативный планировщик.
//!
//! PID 1 закреплён за ядром и встроенной оболочкой. Программы бывают
//! двух видов:
//!
//! * синхронные (`Sync`) — запускаются из оболочки или через `spawn` и
//!   выполняются до завершения, как раньше;
//! * планируемые (`Scheduled`) — создаются асинхронным запуском, имеют
//!   собственный контекст ядра и переключаются только в системных вызовах
//!   (блокирующий `wait4`, `sched_yield`, завершение).
//!
//! Аппаратных прерываний в ring 3 пока нет, поэтому планировщик
//! кооперативный: процесс отдаёт процессор только сам.

use crate::errno;

/// Максимальное число одновременно живущих процессов.
pub const MAX_PROCESSES: usize = 16;

/// PID ядра и встроенной оболочки.
pub const KERNEL_PID: u32 = 1;

/// Специальный PID для `wait`: любой дочерний процесс.
pub const ANY_PID: i32 = -1;

/// Максимальная длина текущего каталога процесса (с завершающим NUL).
pub const CWD_MAX: usize = 512;

/// Максимальное число дополнительных групп процесса.
pub const MAX_GROUPS: usize = 32;

#[derive(Clone, Copy, PartialEq)]
pub enum State {
    Free,
    Ready,
    Running,
    Blocked,
    Stopped,
    Zombie,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Style {
    Kernel,
    Sync,
    Scheduled,
}

#[derive(Clone, Copy)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub state: State,
    pub style: Style,
    pub exit_code: i32,
    /// Вершина стека ring 0 (для TSS `esp0`).
    pub stack_top: u32,
    /// Сохранённый ESP контекста переключения.
    pub kernel_esp: u32,
    /// Индекс адресного пространства или -1, если его ещё нет.
    pub space: i32,
    /// Селектор GS пользовательского TLS-дескриптора.
    pub user_gs: u32,
    /// Точка входа ELF для первого запуска планируемого процесса.
    pub entry: u32,
    /// Вершина user-стека для первого запуска.
    pub user_stack: u32,
    /// Текущая граница `brk` и до какого адреса куча уже отображена.
    pub program_break: u32,
    pub heap_mapped_end: u32,
    /// Текущий каталог процесса (абсолютный путь).
    pub cwd: [u8; CWD_MAX],
    pub cwd_len: usize,
    /// Идентификаторы пользователя и группы (real/effective/saved).
    pub uid: u32,
    pub euid: u32,
    pub suid: u32,
    pub gid: u32,
    pub egid: u32,
    pub sgid: u32,
    /// Идентификаторы, используемые при проверке прав на файлы.
    pub fsuid: u32,
    pub fsgid: u32,
    /// Дополнительные группы процесса (без effective gid).
    pub groups: [u32; MAX_GROUPS],
    pub group_count: usize,
    /// Маска прав, снимаемых при создании файлов и каталогов.
    pub umask: u32,
    /// Группа процессов и сессия.
    pub pgrp: u32,
    pub session: u32,
    /// Был ли успешный `execve` после `fork` (для `setpgid`).
    pub did_exec: bool,
    /// Была ли группа процессов осиротевшей при последней проверке.
    pub group_orphaned: bool,
    /// Состояние сигналов процесса.
    pub signals: crate::signals::SignalState,
    /// Абсолютный срок `alarm` в тактах TSC; 0 — таймер не запущен.
    pub alarm_deadline: u64,
    /// Сигнал, которым процесс был завершён (0 — обычный exit).
    pub term_signal: u32,
    /// Сигнал, остановивший процесс (0 — не остановлен).
    pub stop_signal: u32,
    /// Родитель ещё не забрал событие остановки через `wait4`.
    pub stop_event: bool,
    /// Родитель ещё не забрал событие продолжения через `wait4`.
    pub continue_event: bool,
    /// Маска, которую нужно восстановить после обработчика `sigsuspend`.
    pub signal_restore_mask: u32,
    /// Активна ли отложенная маска `sigsuspend`.
    pub signal_restore_active: bool,
    /// Время в user mode и в ядре, накопленное процессом (в тактах TSC).
    pub utime_tsc: u64,
    pub stime_tsc: u64,
    /// Время, накопленное дождавшимися дочерними процессами.
    pub cutime_tsc: u64,
    pub cstime_tsc: u64,
    /// Начало текущего интервала учёта; 0 — процесс не выполняется.
    pub last_tsc: u64,
    /// Выполняется ли сейчас системный вызов процесса.
    pub in_syscall: bool,
    /// Короткое имя процесса (`/proc/<pid>/comm`).
    pub comm: [u8; 16],
    pub comm_len: usize,
    /// Аргументы командной строки через NUL (`/proc/<pid>/cmdline`).
    pub cmdline: [u8; 256],
    pub cmdline_len: usize,
    /// Путь к исполняемому файлу (`/proc/<pid>/exe`).
    pub exe: [u8; 256],
    pub exe_len: usize,
    /// Момент создания в тактах `CLK_TCK` после загрузки.
    pub start_time: u64,
}

const EMPTY: Process = Process {
    pid: 0,
    parent: 0,
    state: State::Free,
    style: Style::Kernel,
    exit_code: 0,
    stack_top: 0,
    kernel_esp: 0,
    space: -1,
    user_gs: 0x23,
    entry: 0,
    user_stack: 0,
    program_break: 0,
    heap_mapped_end: 0,
    cwd: [0; CWD_MAX],
    cwd_len: 0,
    uid: 0,
    euid: 0,
    suid: 0,
    gid: 0,
    egid: 0,
    sgid: 0,
    fsuid: 0,
    fsgid: 0,
    groups: [0; MAX_GROUPS],
    group_count: 0,
    umask: 0,
    pgrp: 0,
    session: 0,
    did_exec: false,
    group_orphaned: false,
    signals: crate::signals::SignalState::new(),
    alarm_deadline: 0,
    term_signal: 0,
    stop_signal: 0,
    stop_event: false,
    continue_event: false,
    signal_restore_mask: 0,
    signal_restore_active: false,
    utime_tsc: 0,
    stime_tsc: 0,
    cutime_tsc: 0,
    cstime_tsc: 0,
    last_tsc: 0,
    in_syscall: false,
    comm: [0; 16],
    comm_len: 0,
    cmdline: [0; 256],
    cmdline_len: 0,
    exe: [0; 256],
    exe_len: 0,
    start_time: 0,
};

static mut TABLE: [Process; MAX_PROCESSES] = [EMPTY; MAX_PROCESSES];
static mut NEXT_PID: u32 = KERNEL_PID + 1;
static mut CURRENT: u32 = 0;
static mut KERNEL_ESP_SCRATCH: u32 = 0;

unsafe extern "C" {
    /// Сохраняет контекст и переключается на другой стек ядра.
    fn context_switch(old_esp: *mut u32, new_esp: u32);
    /// Восстанавливает сохранённые регистры и возвращается в ring 3.
    fn fork_child_restore();
}

fn slot(index: usize) -> *mut Process {
    unsafe { (core::ptr::addr_of_mut!(TABLE) as *mut Process).add(index) }
}

fn find(pid: u32) -> Option<usize> {
    unsafe {
        for index in 0..MAX_PROCESSES {
            let entry = slot(index);

            if (*entry).pid == pid && (*entry).state != State::Free {
                return Some(index);
            }
        }

        None
    }
}

/// Указатель на живую запись по индексу таблицы (для модуля сигналов).
pub(crate) fn process_at(index: usize) -> Option<*mut Process> {
    if index >= MAX_PROCESSES {
        return None;
    }

    unsafe {
        let entry = slot(index);

        if (*entry).state == State::Free {
            None
        } else {
            Some(entry)
        }
    }
}

/// Указатель на запись текущего процесса.
pub(crate) fn current_process_mut() -> Option<*mut Process> {
    unsafe {
        let index = find(CURRENT)?;
        Some(slot(index))
    }
}

fn root_cwd() -> [u8; CWD_MAX] {
    let mut cwd = [0u8; CWD_MAX];
    cwd[0] = b'/';
    cwd
}

/// Создаёт PID 1 и делает его текущим.
pub fn init() {
    unsafe {
        *slot(0) = Process {
            pid: KERNEL_PID,
            parent: 0,
            state: State::Running,
            style: Style::Kernel,
            exit_code: 0,
            stack_top: 0,
            kernel_esp: 0,
            space: -1,
            user_gs: 0x23,
            entry: 0,
            user_stack: 0,
            program_break: 0,
            heap_mapped_end: 0,
            cwd: root_cwd(),
            cwd_len: 1,
            uid: 0,
            euid: 0,
            suid: 0,
            gid: 0,
            egid: 0,
            sgid: 0,
            fsuid: 0,
            fsgid: 0,
            groups: [0; MAX_GROUPS],
            group_count: 0,
            umask: 0,
            pgrp: KERNEL_PID,
            session: KERNEL_PID,
            did_exec: false,
            group_orphaned: false,
            signals: crate::signals::SignalState::new(),
            alarm_deadline: 0,
            term_signal: 0,
            stop_signal: 0,
            stop_event: false,
            continue_event: false,
            signal_restore_mask: 0,
            signal_restore_active: false,
            utime_tsc: 0,
            stime_tsc: 0,
            cutime_tsc: 0,
            cstime_tsc: 0,
            last_tsc: 0,
            in_syscall: false,
            comm: [0; 16],
            comm_len: 0,
            cmdline: [0; 256],
            cmdline_len: 0,
            exe: [0; 256],
            exe_len: 0,
            start_time: 0,
        };

        NEXT_PID = KERNEL_PID + 1;
        CURRENT = KERNEL_PID;
    }

    set_identity(KERNEL_PID, b"/bin/sh", &[b"sh"]);
    crate::sysfile::initialize_process(KERNEL_PID, None);
}

/// PID текущего процесса.
pub fn current_pid() -> u32 {
    unsafe { CURRENT }
}

/// Обновляет имя, командную строку и путь исполняемого файла процесса.
pub fn set_identity(pid: u32, exe_path: &[u8], argv: &[&[u8]]) {
    let Some(index) = find(pid) else {
        return;
    };

    unsafe {
        let entry = slot(index);

        let exe_len = exe_path.len().min((*entry).exe.len());
        core::ptr::copy_nonoverlapping(exe_path.as_ptr(), (*entry).exe.as_mut_ptr(), exe_len);
        (*entry).exe_len = exe_len;

        let base_start = exe_path
            .iter()
            .rposition(|&byte| byte == b'/')
            .map(|position| position + 1)
            .unwrap_or(0);
        let base = &exe_path[base_start..];
        let comm_len = base.len().min(15).min((*entry).comm.len());
        core::ptr::copy_nonoverlapping(base.as_ptr(), (*entry).comm.as_mut_ptr(), comm_len);
        (*entry).comm_len = comm_len;

        let mut used = 0usize;
        for argument in argv {
            let take = argument
                .len()
                .min((*entry).cmdline.len().saturating_sub(used + 1));
            if take > 0 {
                core::ptr::copy_nonoverlapping(
                    argument.as_ptr(),
                    (*entry).cmdline.as_mut_ptr().add(used),
                    take,
                );
                used += take;
            }
            if used < (*entry).cmdline.len() {
                (*entry).cmdline[used] = 0;
                used += 1;
            }
        }
        if argv.is_empty() && !exe_path.is_empty() {
            let take = exe_path.len().min((*entry).cmdline.len() - 1);
            core::ptr::copy_nonoverlapping(exe_path.as_ptr(), (*entry).cmdline.as_mut_ptr(), take);
            (*entry).cmdline[take] = 0;
            used = take + 1;
        }
        (*entry).cmdline_len = used;
    }
}

/// Устанавливает POSIX-идентификаторы нового процесса, запущенного из
/// пользовательского сеанса. Используется только для верхнеуровневого
/// запуска из оболочки/`pterm`, пока процесс ещё не начал исполнение.
pub fn set_process_credentials(pid: u32, uid: u32, gid: u32) {
    let Some(index) = find(pid) else {
        return;
    };

    unsafe {
        let process = slot(index);
        (*process).uid = uid;
        (*process).euid = uid;
        (*process).suid = uid;
        (*process).gid = gid;
        (*process).egid = gid;
        (*process).sgid = gid;
        (*process).fsuid = uid;
        (*process).fsgid = gid;
        (*process).groups = [0; MAX_GROUPS];
        (*process).groups[0] = gid;
        (*process).group_count = 1;
    }
}

/// Процессорное время процесса в тактах `CLK_TCK` и время создания.
pub fn process_times(pid: u32) -> Option<(u32, u32, u32, u32, u64)> {
    let index = find(pid)?;
    unsafe {
        let entry = slot(index);
        Some((
            tsc_to_clock((*entry).utime_tsc),
            tsc_to_clock((*entry).stime_tsc),
            tsc_to_clock((*entry).cutime_tsc),
            tsc_to_clock((*entry).cstime_tsc),
            (*entry).start_time,
        ))
    }
}

/// Число активных (не Free) записей таблицы процессов.
pub fn active_count() -> u32 {
    let mut count = 0u32;
    unsafe {
        for index in 0..MAX_PROCESSES {
            if (*slot(index)).state != State::Free {
                count += 1;
            }
        }
    }
    count
}

/// Индекс текущего процесса в таблице.
pub fn current_index() -> Option<usize> {
    unsafe { find(CURRENT) }
}

/// Индекс процесса по PID.
pub fn index_of(pid: u32) -> Option<usize> {
    find(pid)
}

/// Текущий каталог процесса.
pub fn cwd_of(pid: u32) -> &'static [u8] {
    unsafe {
        match find(pid) {
            Some(index) => {
                let process = slot(index);
                core::slice::from_raw_parts(
                    (*process).cwd.as_ptr(),
                    (*process).cwd_len,
                )
            }
            None => b"/",
        }
    }
}

/// Текущий каталог активного процесса.
pub fn current_cwd() -> &'static [u8] {
    cwd_of(current_pid())
}

/// Меняет текущий каталог процесса. Путь должен быть абсолютным.
pub fn set_current_cwd(path: &[u8]) -> bool {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return false;
        };

        if path.is_empty() || path.len() >= CWD_MAX || path[0] != b'/' {
            return false;
        }

        let process = slot(index);
        (&mut (*process).cwd)[..path.len()].copy_from_slice(path);
        (*process).cwd_len = path.len();
        true
    }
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

/// Группа процессов текущего процесса.
pub fn current_pgrp() -> i32 {
    unsafe {
        match find(CURRENT) {
            Some(index) => (*slot(index)).pgrp as i32,
            None => 0,
        }
    }
}

/// `getpgrp()` (номер Linux i386 65).
pub fn getpgrp() -> i32 {
    current_pgrp()
}

/// `getpgid(pid)` (номер Linux i386 132): `pid == 0` — текущий процесс.
pub fn getpgid(pid: i32) -> i32 {
    if pid < 0 {
        return -errno::ESRCH;
    }

    let target = if pid == 0 { current_pid() } else { pid as u32 };

    unsafe {
        match find(target) {
            Some(index) => (*slot(index)).pgrp as i32,
            None => -errno::ESRCH,
        }
    }
}

/// `getsid(pid)` (номер Linux i386 147): `pid == 0` — текущий процесс.
pub fn getsid(pid: i32) -> i32 {
    if pid < 0 {
        return -errno::ESRCH;
    }

    let target = if pid == 0 { current_pid() } else { pid as u32 };

    unsafe {
        match find(target) {
            Some(index) => (*slot(index)).session as i32,
            None => -errno::ESRCH,
        }
    }
}

/// `setsid()` (номер Linux i386 66): создаёт новую сессию и группу.
pub fn setsid() -> i32 {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return -errno::ESRCH;
        };
        let process = slot(index);

        // Лидер группы процессов (в том числе лидер сессии) не может
        // создать новую сессию.
        if (*process).pgrp == CURRENT {
            return -errno::EPERM;
        }

        (*process).session = CURRENT;
        (*process).pgrp = CURRENT;
        (*process).group_orphaned = false;
    }

    refresh_orphaned_groups();

    unsafe { CURRENT as i32 }
}

/// Выделяет процессу собственную группу процессов (`pgrp = pid`).
///
/// Нужно для интерактивных программ, запущенных из пользовательского
/// pdesk: они не должны делить группу с оболочкой, иначе Ctrl+C через
/// терминал завершит и саму оболочку.
pub fn create_process_group(pid: u32) -> bool {
    unsafe {
        let Some(index) = find(pid) else {
            return false;
        };
        let process = slot(index);

        if matches!((*process).state, State::Free | State::Zombie) {
            return false;
        }

        (*process).pgrp = pid;
        (*process).group_orphaned = false;
    }

    refresh_orphaned_groups();
    true
}

/// `setpgid(pid, pgid)` (номер Linux i386 57).
pub fn setpgid(pid: i32, pgid: i32) -> i32 {
    if pgid < 0 {
        return -errno::EINVAL;
    }
    if pid < 0 {
        return -errno::ESRCH;
    }

    let caller = current_pid();
    let target_pid = if pid == 0 { caller } else { pid as u32 };

    unsafe {
        let Some(target_index) = find(target_pid) else {
            return -errno::ESRCH;
        };
        let target = slot(target_index);

        // Зомби уже завершился и не может менять группу.
        if (*target).state == State::Zombie {
            return -errno::ESRCH;
        }

        if target_pid != caller {
            if (*target).parent != caller {
                return -errno::ESRCH;
            }

            let Some(caller_index) = find(caller) else {
                return -errno::ESRCH;
            };

            // Ребёнок должен оставаться в той же сессии, что и родитель.
            if (*target).session != (*slot(caller_index)).session {
                return -errno::EPERM;
            }

            // После execve родитель уже не может менять группу ребёнка.
            if (*target).did_exec {
                return -errno::EACCES;
            }
        }

        // Лидер сессии не может менять группу процессов.
        if (*target).session == target_pid {
            return -errno::EPERM;
        }

        let new_pgid = if pgid == 0 { target_pid } else { pgid as u32 };
        let session = (*target).session;

        // Переход в существующую группу разрешён только в пределах той же
        // сессии; новая группа создаётся, когда pgid совпадает с pid.
        if new_pgid != target_pid && new_pgid != (*target).pgrp {
            let mut exists = false;

            for index in 0..MAX_PROCESSES {
                let entry = slot(index);

                if (*entry).state != State::Free
                    && (*entry).pgrp == new_pgid
                    && (*entry).session == session
                {
                    exists = true;
                    break;
                }
            }

            if !exists {
                return -errno::EPERM;
            }
        }

        if (*target).pgrp != new_pgid {
            (*target).pgrp = new_pgid;
            (*target).group_orphaned = false;
        }
    }

    refresh_orphaned_groups();
    0
}

/// Возвращает группу и сессию живого родителя (зомби считается
/// завершившимся).
fn live_parent_group(parent_pid: u32) -> Option<(u32, u32)> {
    unsafe {
        let index = find(parent_pid)?;
        let parent = slot(index);

        if matches!((*parent).state, State::Free | State::Zombie) {
            return None;
        }

        Some(((*parent).pgrp, (*parent).session))
    }
}

/// Пересчитывает осиротевшие группы процессов.
///
/// Группа осиротела, если у каждого её члена либо нет живого родителя,
/// либо родитель находится в той же группе, либо родитель принадлежит
/// другой сессии. Если группа только что стала осиротевшей и в ней есть
/// остановленные процессы, им посылаются `SIGHUP`, затем `SIGCONT`.
fn refresh_orphaned_groups() {
    unsafe {
        let mut visited = [false; MAX_PROCESSES];

        for index in 0..MAX_PROCESSES {
            if visited[index] {
                continue;
            }

            let entry = slot(index);

            if matches!((*entry).state, State::Free | State::Zombie) {
                visited[index] = true;
                continue;
            }

            let pgrp = (*entry).pgrp;
            let session = (*entry).session;
            let mut members = [false; MAX_PROCESSES];
            let mut was_orphaned = false;
            let mut is_orphaned = true;
            let mut has_stopped = false;

            for other in 0..MAX_PROCESSES {
                if visited[other] {
                    continue;
                }

                let candidate = slot(other);

                if matches!((*candidate).state, State::Free | State::Zombie)
                    || (*candidate).pgrp != pgrp
                    || (*candidate).session != session
                {
                    continue;
                }

                members[other] = true;
                was_orphaned |= (*candidate).group_orphaned;

                if (*candidate).state == State::Stopped {
                    has_stopped = true;
                }

                if let Some((parent_pgrp, parent_session)) =
                    live_parent_group((*candidate).parent)
                {
                    if parent_session == session && parent_pgrp != pgrp {
                        is_orphaned = false;
                    }
                }
            }

            for other in 0..MAX_PROCESSES {
                if members[other] {
                    visited[other] = true;
                    (*slot(other)).group_orphaned = is_orphaned;
                }
            }

            if !was_orphaned && is_orphaned && has_stopped {
                crate::signals::send_group_signal(pgrp, crate::signals::SIGHUP);
                crate::signals::send_group_signal(pgrp, crate::signals::SIGCONT);
            }
        }
    }
}

/// Уведомляет терминал о завершении лидера сессии.
fn release_controlling_terminal(pid: u32, session: u32) {
    if pid == session {
        crate::tty::on_session_leader_exit(session);
    }
}

/// Отмечает успешный `execve` текущего процесса.
pub fn mark_current_executed() {
    unsafe {
        if let Some(index) = find(CURRENT) {
            (*slot(index)).did_exec = true;
        }
    }
}

/// Отмечает, что процесс уже заменил образ через `execve`/`spawn`.
pub fn mark_executed(pid: u32) {
    unsafe {
        if let Some(index) = find(pid) {
            (*slot(index)).did_exec = true;
        }
    }
}

/// Идентификаторы текущего процесса.
#[derive(Clone, Copy)]
pub struct Credentials {
    pub uid: u32,
    pub euid: u32,
    pub suid: u32,
    pub gid: u32,
    pub egid: u32,
    pub sgid: u32,
    pub fsuid: u32,
    pub fsgid: u32,
    pub groups: [u32; MAX_GROUPS],
    pub group_count: usize,
}

impl Credentials {
    /// Список дополнительных групп без хвостовых нулей.
    pub fn group_list(&self) -> &[u32] {
        &self.groups[..self.group_count]
    }
}

/// Значение `-1` для аргументов `setreuid`/`setresuid` и их групп-аналогов:
/// соответствующий идентификатор не меняется.
pub const UID_UNCHANGED: u32 = u32::MAX;

fn credentials_of_index(index: usize) -> Credentials {
    unsafe {
        let process = slot(index);
        Credentials {
            uid: (*process).uid,
            euid: (*process).euid,
            suid: (*process).suid,
            gid: (*process).gid,
            egid: (*process).egid,
            sgid: (*process).sgid,
            fsuid: (*process).fsuid,
            fsgid: (*process).fsgid,
            groups: (*process).groups,
            group_count: (*process).group_count,
        }
    }
}

pub fn current_credentials() -> Credentials {
    unsafe {
        match find(CURRENT) {
            Some(index) => credentials_of_index(index),
            None => Credentials {
                uid: 0,
                euid: 0,
                suid: 0,
                gid: 0,
                egid: 0,
                sgid: 0,
                fsuid: 0,
                fsgid: 0,
                groups: [0; MAX_GROUPS],
                group_count: 0,
            },
        }
    }
}

pub fn current_umask() -> u32 {
    unsafe {
        match find(CURRENT) {
            Some(index) => (*slot(index)).umask,
            None => 0,
        }
    }
}

/// Устанавливает `umask` текущего процесса и возвращает предыдущую маску.
pub fn set_current_umask(mask: u32) -> u32 {
    unsafe {
        match find(CURRENT) {
            Some(index) => {
                let process = slot(index);
                let old = (*process).umask;
                (*process).umask = mask & 0o777;
                old
            }
            None => 0,
        }
    }
}

/// `setuid`: root меняет все три идентификатора, остальные — только
/// эффективный (на real или saved).
pub fn set_current_uid(uid: u32) -> Result<(), i32> {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return Err(errno::EPERM);
        };
        let process = slot(index);

        if (*process).euid == 0 {
            (*process).uid = uid;
            (*process).euid = uid;
            (*process).suid = uid;
            (*process).fsuid = uid;
            Ok(())
        } else if uid == (*process).uid || uid == (*process).suid {
            (*process).euid = uid;
            (*process).fsuid = uid;
            Ok(())
        } else {
            Err(errno::EPERM)
        }
    }
}

/// `setgid`: аналог `setuid` для группы.
pub fn set_current_gid(gid: u32) -> Result<(), i32> {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return Err(errno::EPERM);
        };
        let process = slot(index);

        if (*process).euid == 0 {
            (*process).gid = gid;
            (*process).egid = gid;
            (*process).sgid = gid;
            (*process).fsgid = gid;
            Ok(())
        } else if gid == (*process).gid || gid == (*process).sgid {
            (*process).egid = gid;
            (*process).fsgid = gid;
            Ok(())
        } else {
            Err(errno::EPERM)
        }
    }
}

/// `setreuid(ruid, euid)`: привилегированный процесс меняет real/effective
/// свободно, остальные — в пределах real/effective/saved. Если меняется
/// real или effective (не на прежний real), saved становится новым
/// effective. `UID_UNCHANGED` оставляет аргумент без изменений.
pub fn set_current_reuid(ruid: u32, euid: u32) -> Result<(), i32> {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return Err(errno::EPERM);
        };
        let process = slot(index);
        let old_uid = (*process).uid;
        let old_euid = (*process).euid;
        let old_suid = (*process).suid;

        if old_euid != 0 {
            if ruid != UID_UNCHANGED && ruid != old_uid && ruid != old_euid {
                return Err(errno::EPERM);
            }
            if euid != UID_UNCHANGED
                && euid != old_uid
                && euid != old_euid
                && euid != old_suid
            {
                return Err(errno::EPERM);
            }
        }

        let new_uid = if ruid == UID_UNCHANGED { old_uid } else { ruid };
        let new_euid = if euid == UID_UNCHANGED { old_euid } else { euid };
        let new_suid = if ruid != UID_UNCHANGED
            || (euid != UID_UNCHANGED && euid != old_uid)
        {
            new_euid
        } else {
            old_suid
        };

        (*process).uid = new_uid;
        (*process).euid = new_euid;
        (*process).suid = new_suid;
        (*process).fsuid = new_euid;
        Ok(())
    }
}

/// `setregid(rgid, egid)` — аналог `setreuid` для группы.
pub fn set_current_regid(rgid: u32, egid: u32) -> Result<(), i32> {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return Err(errno::EPERM);
        };
        let process = slot(index);
        let old_gid = (*process).gid;
        let old_egid = (*process).egid;
        let old_sgid = (*process).sgid;

        if (*process).euid != 0 {
            if rgid != UID_UNCHANGED && rgid != old_gid && rgid != old_egid {
                return Err(errno::EPERM);
            }
            if egid != UID_UNCHANGED
                && egid != old_gid
                && egid != old_egid
                && egid != old_sgid
            {
                return Err(errno::EPERM);
            }
        }

        let new_gid = if rgid == UID_UNCHANGED { old_gid } else { rgid };
        let new_egid = if egid == UID_UNCHANGED { old_egid } else { egid };
        let new_sgid = if rgid != UID_UNCHANGED
            || (egid != UID_UNCHANGED && egid != old_gid)
        {
            new_egid
        } else {
            old_sgid
        };

        (*process).gid = new_gid;
        (*process).egid = new_egid;
        (*process).sgid = new_sgid;
        (*process).fsgid = new_egid;
        Ok(())
    }
}

/// `setresuid(ruid, euid, suid)`: привилегированный процесс задаёт любые
/// значения, остальные — только из текущих real/effective/saved. `-1`
/// оставляет соответствующее поле без изменений.
pub fn set_current_resuid(ruid: u32, euid: u32, suid: u32) -> Result<(), i32> {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return Err(errno::EPERM);
        };
        let process = slot(index);
        let old_uid = (*process).uid;
        let old_euid = (*process).euid;
        let old_suid = (*process).suid;

        if old_euid != 0 {
            let allowed = |value: u32| {
                value == UID_UNCHANGED
                    || value == old_uid
                    || value == old_euid
                    || value == old_suid
            };
            if !allowed(ruid) || !allowed(euid) || !allowed(suid) {
                return Err(errno::EPERM);
            }
        }

        if ruid != UID_UNCHANGED {
            (*process).uid = ruid;
        }
        if euid != UID_UNCHANGED {
            (*process).euid = euid;
        }
        if suid != UID_UNCHANGED {
            (*process).suid = suid;
        }
        (*process).fsuid = (*process).euid;
        Ok(())
    }
}

/// `setresgid(rgid, egid, sgid)` — аналог `setresuid` для группы.
pub fn set_current_resgid(rgid: u32, egid: u32, sgid: u32) -> Result<(), i32> {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return Err(errno::EPERM);
        };
        let process = slot(index);
        let old_gid = (*process).gid;
        let old_egid = (*process).egid;
        let old_sgid = (*process).sgid;

        if (*process).euid != 0 {
            let allowed = |value: u32| {
                value == UID_UNCHANGED
                    || value == old_gid
                    || value == old_egid
                    || value == old_sgid
            };
            if !allowed(rgid) || !allowed(egid) || !allowed(sgid) {
                return Err(errno::EPERM);
            }
        }

        if rgid != UID_UNCHANGED {
            (*process).gid = rgid;
        }
        if egid != UID_UNCHANGED {
            (*process).egid = egid;
        }
        if sgid != UID_UNCHANGED {
            (*process).sgid = sgid;
        }
        (*process).fsgid = (*process).egid;
        Ok(())
    }
}

/// Применяет действие set-user-ID/set-group-ID битов при успешном
/// `execve`: setuid меняет effective uid на владельца файла; setgid
/// меняет effective gid, если вместе с ним выставлен бит группового
/// исполнения (как в Linux). После этого effective-идентификаторы
/// копируются в saved set-user-ID/set-group-ID, а real-идентификаторы
/// остаются прежними.
pub fn apply_exec_credentials(mode: u32, file_uid: u32, file_gid: u32) {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return;
        };
        let process = slot(index);

        if mode & 0o4000 != 0 {
            (*process).euid = file_uid;
        }
        if mode & 0o2000 != 0 && mode & 0o0010 != 0 {
            (*process).egid = file_gid;
        }

        (*process).suid = (*process).euid;
        (*process).sgid = (*process).egid;
        (*process).fsuid = (*process).euid;
        (*process).fsgid = (*process).egid;
    }
}

/// `setfsuid(uid)`: Linux-специфичный идентификатор для проверки прав
/// на файлы. Возвращает предыдущее значение даже при отказе.
pub fn set_current_fsuid(fsuid: u32) -> u32 {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return 0;
        };
        let process = slot(index);
        let old = (*process).fsuid;

        if (*process).euid == 0
            || fsuid == (*process).uid
            || fsuid == (*process).euid
            || fsuid == (*process).suid
            || fsuid == old
        {
            (*process).fsuid = fsuid;
        }

        old
    }
}

/// `setfsgid(gid)`: аналог `setfsuid` для группы файлов.
pub fn set_current_fsgid(fsgid: u32) -> u32 {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return 0;
        };
        let process = slot(index);
        let old = (*process).fsgid;

        if (*process).euid == 0
            || fsgid == (*process).gid
            || fsgid == (*process).egid
            || fsgid == (*process).sgid
            || fsgid == old
        {
            (*process).fsgid = fsgid;
        }

        old
    }
}

/// `getgroups(size, list)` (номера Linux i386 80/205).
pub fn getgroups(size: u32, list_pointer: u32) -> i32 {
    let credentials = current_credentials();
    let count = credentials.group_count;

    if size == 0 {
        return count as i32;
    }

    if (size as usize) < count {
        return -errno::EINVAL;
    }

    if count > 0
        && !crate::usercopy::access(list_pointer, count * 4, true)
    {
        return -errno::EFAULT;
    }

    for (index, group) in credentials.groups[..count].iter().enumerate() {
        let Some(address) =
            list_pointer.checked_add((index * 4) as u32)
        else {
            return -errno::EFAULT;
        };

        if !crate::usercopy::write_u32(address, *group) {
            return -errno::EFAULT;
        }
    }

    count as i32
}

/// `setgroups(size, list)` (номера Linux i386 81/206).
pub fn setgroups(size: u32, list_pointer: u32) -> i32 {
    let credentials = current_credentials();

    if credentials.euid != 0 {
        return -errno::EPERM;
    }

    if size as usize > MAX_GROUPS {
        return -errno::EINVAL;
    }

    let count = size as usize;

    if count > 0
        && !crate::usercopy::access(list_pointer, count * 4, false)
    {
        return -errno::EFAULT;
    }

    let mut groups = [0u32; MAX_GROUPS];

    for index in 0..count {
        let Some(address) =
            list_pointer.checked_add((index * 4) as u32)
        else {
            return -errno::EFAULT;
        };
        let Some(group) = crate::usercopy::read_u32(address) else {
            return -errno::EFAULT;
        };
        groups[index] = group;
    }

    unsafe {
        let Some(index) = find(CURRENT) else {
            return -errno::EPERM;
        };
        let process = slot(index);
        (*process).groups = groups;
        (*process).group_count = count;
    }

    0
}

/// `seteuid(euid)` — это `setreuid(-1, euid)`.
pub fn set_current_euid(euid: u32) -> Result<(), i32> {
    set_current_reuid(UID_UNCHANGED, euid)
}

/// `setegid(egid)` — это `setregid(-1, egid)`.
pub fn set_current_egid(egid: u32) -> Result<(), i32> {
    set_current_regid(UID_UNCHANGED, egid)
}

/// Значения `getresuid`: `(ruid, euid, suid)`.
pub fn current_resuid() -> (u32, u32, u32) {
    let credentials = current_credentials();
    (credentials.uid, credentials.euid, credentials.suid)
}

/// Значения `getresgid`: `(rgid, egid, sgid)`.
pub fn current_resgid() -> (u32, u32, u32) {
    let credentials = current_credentials();
    (credentials.gid, credentials.egid, credentials.sgid)
}

fn write_ids_to_user(
    first: *mut u32,
    second: *mut u32,
    third: *mut u32,
    values: (u32, u32, u32),
) -> i32 {
    let first_pointer = first as u32;
    let second_pointer = second as u32;
    let third_pointer = third as u32;

    if !crate::usercopy::access(first_pointer, 4, true)
        || !crate::usercopy::access(second_pointer, 4, true)
        || !crate::usercopy::access(third_pointer, 4, true)
    {
        return -errno::EFAULT;
    }

    let first_bytes = values.0.to_le_bytes();
    let second_bytes = values.1.to_le_bytes();
    let third_bytes = values.2.to_le_bytes();

    if crate::usercopy::copy_to_user(first_pointer, &first_bytes)
        && crate::usercopy::copy_to_user(second_pointer, &second_bytes)
        && crate::usercopy::copy_to_user(third_pointer, &third_bytes)
    {
        0
    } else {
        -errno::EFAULT
    }
}

/// `getresuid(ruid *, euid *, suid *)` (номера 165/209).
pub fn getresuid(
    ruid: *mut u32,
    euid: *mut u32,
    suid: *mut u32,
) -> i32 {
    write_ids_to_user(ruid, euid, suid, current_resuid())
}

/// `getresgid(rgid *, egid *, sgid *)` (номера 171/211).
pub fn getresgid(
    rgid: *mut u32,
    egid: *mut u32,
    sgid: *mut u32,
) -> i32 {
    write_ids_to_user(rgid, egid, sgid, current_resgid())
}

/// Стиль текущего процесса.
pub fn current_style() -> Style {
    unsafe {
        match find(CURRENT) {
            Some(index) => (*slot(index)).style,
            None => Style::Kernel,
        }
    }
}

/// Делает процесс текущим.
pub fn set_current(pid: u32) {
    unsafe {
        CURRENT = pid;
    }
}

/// Частота `times(2)` в POSIX/Linux i386.
pub const CLK_TCK: u64 = 100;

/// Переводит такты TSC в единицы `CLK_TCK` без переполнения.
fn tsc_to_clock(ticks: u64) -> u32 {
    let frequency = crate::timer::frequency();
    let whole = ticks / frequency;
    let remainder = ticks % frequency;
    let value = whole
        .saturating_mul(CLK_TCK)
        .saturating_add(remainder.saturating_mul(CLK_TCK) / frequency);

    value.min(u32::MAX as u64) as u32
}

/// Переводит такты TSC в секунды и микросекунды для `getrusage`.
fn tsc_to_timeval(ticks: u64) -> (u32, u32) {
    let frequency = crate::timer::frequency();
    let seconds = (ticks / frequency).min(u32::MAX as u64) as u32;
    let remainder = ticks % frequency;
    let micros = remainder.saturating_mul(1_000_000) / frequency;

    (seconds, micros as u32)
}

/// Добавляет текущему интервалу процесса время до момента `now`.
fn account_process_time(index: usize, now: u64) {
    unsafe {
        let entry = slot(index);

        if (*entry).last_tsc == 0 {
            (*entry).last_tsc = now;
            return;
        }

        let delta = now.wrapping_sub((*entry).last_tsc);

        if (*entry).in_syscall {
            (*entry).stime_tsc = (*entry).stime_tsc.saturating_add(delta);
        } else {
            (*entry).utime_tsc = (*entry).utime_tsc.saturating_add(delta);
        }

        (*entry).last_tsc = now;
    }
}

/// Отмечает вход процесса в системный вызов.
pub fn account_syscall_enter() {
    let now = crate::timer::rdtsc();

    unsafe {
        if let Some(index) = find(CURRENT) {
            account_process_time(index, now);
            let entry = slot(index);
            (*entry).in_syscall = true;
            (*entry).last_tsc = now;
        }
    }
}

/// Отмечает возврат из системного вызова в user mode.
pub fn account_syscall_leave() {
    let now = crate::timer::rdtsc();

    unsafe {
        if let Some(index) = find(CURRENT) {
            account_process_time(index, now);
            let entry = slot(index);
            (*entry).in_syscall = false;
            (*entry).last_tsc = now;
        }
    }
}

/// Начинает учёт времени синхронного процесса перед входом в ring 3.
pub fn begin_user_execution() {
    unsafe {
        if let Some(index) = find(CURRENT) {
            let entry = slot(index);
            (*entry).in_syscall = false;
            (*entry).last_tsc = crate::timer::rdtsc();
        }
    }
}

/// Переносит время завершившегося ребёнка в счётчики родителя.
fn accumulate_child_times(parent: u32, child: *const Process) {
    unsafe {
        let Some(parent_index) = find(parent) else {
            return;
        };

        let parent_entry = slot(parent_index);
        (*parent_entry).cutime_tsc = (*parent_entry)
            .cutime_tsc
            .saturating_add((*child).utime_tsc)
            .saturating_add((*child).cutime_tsc);
        (*parent_entry).cstime_tsc = (*parent_entry)
            .cstime_tsc
            .saturating_add((*child).stime_tsc)
            .saturating_add((*child).cstime_tsc);
    }
}

/// `times(struct tms *)` (номер Linux i386 43).
pub fn times(pointer: u32) -> i32 {
    let (utime, stime, cutime, cstime) = unsafe {
        match find(CURRENT) {
            Some(index) => {
                let entry = slot(index);
                (
                    (*entry).utime_tsc,
                    (*entry).stime_tsc,
                    (*entry).cutime_tsc,
                    (*entry).cstime_tsc,
                )
            }
            None => (0, 0, 0, 0),
        }
    };

    if pointer != 0 {
        let values = [
            tsc_to_clock(utime),
            tsc_to_clock(stime),
            tsc_to_clock(cutime),
            tsc_to_clock(cstime),
        ];

        for (offset, value) in values.iter().enumerate() {
            if !crate::usercopy::write_u32(
                pointer.wrapping_add((offset * 4) as u32),
                *value,
            ) {
                return -errno::EFAULT;
            }
        }
    }

    crate::timer::elapsed_ticks(CLK_TCK).min(i32::MAX as u64) as i32
}

/// `getrusage(who, struct rusage *)` (номер Linux i386 77).
pub fn getrusage(who: i32, pointer: u32) -> i32 {
    if pointer == 0 {
        return -errno::EFAULT;
    }

    let (user_ticks, system_ticks) = unsafe {
        match find(CURRENT) {
            Some(index) => {
                let entry = slot(index);

                match who {
                    0 | 1 => ((*entry).utime_tsc, (*entry).stime_tsc),
                    -1 => ((*entry).cutime_tsc, (*entry).cstime_tsc),
                    _ => return -errno::EINVAL,
                }
            }
            None => (0, 0),
        }
    };

    let mut usage = [0u8; 72];
    let (utime_sec, utime_usec) = tsc_to_timeval(user_ticks);
    let (stime_sec, stime_usec) = tsc_to_timeval(system_ticks);

    usage[0..4].copy_from_slice(&utime_sec.to_le_bytes());
    usage[4..8].copy_from_slice(&utime_usec.to_le_bytes());
    usage[8..12].copy_from_slice(&stime_sec.to_le_bytes());
    usage[12..16].copy_from_slice(&stime_usec.to_le_bytes());

    if !crate::usercopy::copy_to_user(pointer, &usage) {
        return -errno::EFAULT;
    }

    0
}

/// Выделяет процесс с указанным родителем./// Выделяет процесс с указанным родителем.
///
/// Планируемый процесс создаётся готовым (`Ready`), синхронный — сразу
/// текущим (`Running`), потому что его запускает тот же вызов.
pub fn create(parent: u32, style: Style) -> Option<u32> {
    reap_kernel_orphans();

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

            let mut cwd = root_cwd();
            let mut cwd_len = 1;
            let mut user_gs = 0x23u32;
            let mut credentials = (0u32, 0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
            let mut fsuid = 0u32;
            let mut fsgid = 0u32;
            let mut groups = [0u32; MAX_GROUPS];
            let mut group_count = 0usize;
            let mut pgrp = pid;
            let mut session = pid;
            let mut group_orphaned = false;
            let mut signals = crate::signals::SignalState::new();
            let mut comm = [0u8; 16];
            let mut comm_len = 0usize;
            let mut cmdline = [0u8; 256];
            let mut cmdline_len = 0usize;
            let mut exe = [0u8; 256];
            let mut exe_len = 0usize;

            if let Some(parent_index) = find(parent) {
                let parent_process = slot(parent_index);
                cwd = (*parent_process).cwd;
                comm = (*parent_process).comm;
                comm_len = (*parent_process).comm_len;
                cmdline = (*parent_process).cmdline;
                cmdline_len = (*parent_process).cmdline_len;
                exe = (*parent_process).exe;
                exe_len = (*parent_process).exe_len;
                user_gs = (*parent_process).user_gs;
                cwd_len = (*parent_process).cwd_len;
                credentials = (
                    (*parent_process).uid,
                    (*parent_process).euid,
                    (*parent_process).suid,
                    (*parent_process).gid,
                    (*parent_process).egid,
                    (*parent_process).sgid,
                    (*parent_process).umask,
                );
                fsuid = (*parent_process).fsuid;
                fsgid = (*parent_process).fsgid;
                groups = (*parent_process).groups;
                group_count = (*parent_process).group_count;
                pgrp = (*parent_process).pgrp;
                session = (*parent_process).session;
                group_orphaned = (*parent_process).group_orphaned;
                // Обработчики и маска наследуются при fork; ожидающие
                // сигналы и alarm ребёнку не передаются.
                signals = (*parent_process).signals;
                signals.pending = 0;
            }

            *entry = Process {
                pid,
                parent,
                state: if style == Style::Scheduled {
                    State::Ready
                } else {
                    State::Running
                },
                style,
                exit_code: 0,
                stack_top: 0,
                kernel_esp: 0,
                space: -1,
                user_gs,
                entry: 0,
                user_stack: 0,
                program_break: 0,
                heap_mapped_end: 0,
                cwd,
                cwd_len,
                uid: credentials.0,
                euid: credentials.1,
                suid: credentials.2,
                gid: credentials.3,
                egid: credentials.4,
                sgid: credentials.5,
                fsuid,
                fsgid,
                groups,
                group_count,
                umask: credentials.6,
                pgrp,
                session,
                did_exec: false,
                group_orphaned,
                signals,
                alarm_deadline: 0,
                term_signal: 0,
                stop_signal: 0,
                stop_event: false,
                continue_event: false,
                signal_restore_mask: 0,
                signal_restore_active: false,
                utime_tsc: 0,
                stime_tsc: 0,
                cutime_tsc: 0,
                cstime_tsc: 0,
                last_tsc: 0,
                in_syscall: false,
                comm,
                comm_len,
                cmdline,
                cmdline_len,
                exe,
                exe_len,
                start_time: crate::timer::elapsed_ticks(CLK_TCK),
            };

            return Some(pid);
        }

        None
    }
}

pub fn set_stack(pid: u32, top: u32) {
    unsafe {
        if let Some(index) = find(pid) {
            (*slot(index)).stack_top = top;
        }
    }
}

pub fn set_space(pid: u32, space: i32) {
    unsafe {
        if let Some(index) = find(pid) {
            (*slot(index)).space = space;
        }
    }
}

pub fn take_space(pid: u32) -> i32 {
    unsafe {
        match find(pid) {
            Some(index) => {
                let entry = slot(index);
                let space = (*entry).space;
                (*entry).space = -1;
                space
            }
            None => -1,
        }
    }
}

/// Возвращает индекс адресного пространства процесса или -1.
pub fn space_of(pid: u32) -> i32 {
    unsafe {
        match find(pid) {
            Some(index) => (*slot(index)).space,
            None => -1,
        }
    }
}

/// Запоминает точку входа и вершину user-стека.
pub fn set_entry(pid: u32, entry: u32, user_stack: u32) {
    unsafe {
        if let Some(index) = find(pid) {
            let process = slot(index);
            (*process).entry = entry;
            (*process).user_stack = user_stack;
        }
    }
}

/// Точка входа и user-стек текущего процесса.
pub fn current_entry_and_stack() -> (u32, u32) {
    unsafe {
        match find(CURRENT) {
            Some(index) => {
                let process = slot(index);
                ((*process).entry, (*process).user_stack)
            }
            None => (0, 0),
        }
    }
}

/// Начальное состояние кучи после загрузки ELF.
pub fn set_heap_state(pid: u32, program_break: u32, mapped_end: u32) {
    unsafe {
        if let Some(index) = find(pid) {
            let process = slot(index);
            (*process).program_break = program_break;
            (*process).heap_mapped_end = mapped_end;
        }
    }
}

/// Накопленное процессорное время текущего процесса в тактах TSC.
pub fn current_cpu_ticks() -> u64 {
    unsafe {
        let Some(index) = find(CURRENT) else {
            return 0;
        };
        let process = slot(index);
        let mut total = (*process).utime_tsc.saturating_add((*process).stime_tsc);
        if (*process).last_tsc != 0 {
            let now = crate::timer::rdtsc();
            total = total.saturating_add(now.wrapping_sub((*process).last_tsc));
        }
        total
    }
}

pub fn heap_state_of(pid: u32) -> (u32, u32) {
    unsafe {
        match find(pid) {
            Some(index) => {
                let process = slot(index);
                ((*process).program_break, (*process).heap_mapped_end)
            }
            None => (0, 0),
        }
    }
}

pub fn current_heap_state() -> (u32, u32) {
    unsafe {
        match find(CURRENT) {
            Some(index) => {
                let process = slot(index);
                ((*process).program_break, (*process).heap_mapped_end)
            }
            None => (0, 0),
        }
    }
}

/// Селектор GS текущего пользовательского процесса.
pub fn current_user_gs() -> u32 {
    unsafe {
        match find(CURRENT) {
            Some(index) => (*slot(index)).user_gs,
            None => 0x23,
        }
    }
}

/// Запоминает фактический селектор GS на входе в системный вызов.
pub fn set_current_user_gs(selector: u32) {
    unsafe {
        if let Some(index) = find(CURRENT) {
            (*slot(index)).user_gs = selector;
        }
    }
}

/// Сбрасывает TLS-селектор конкретного процесса (новый образ ELF).
pub fn reset_user_gs(pid: u32) {
    unsafe {
        if let Some(index) = find(pid) {
            (*slot(index)).user_gs = 0x23;
        }
    }
}

/// Сбрасывает TLS-селектор для нового образа после `execve`.
pub fn reset_current_user_gs() {
    unsafe {
        if let Some(index) = find(CURRENT) {
            let old = (*slot(index)).user_gs;
            crate::gdt::release_selector(old);
            (*slot(index)).user_gs = 0x23;
        }
    }
}

pub fn set_current_break(program_break: u32) {
    unsafe {
        if let Some(index) = find(CURRENT) {
            (*slot(index)).program_break = program_break;
        }
    }
}

pub fn set_current_heap_mapped(mapped_end: u32) {
    unsafe {
        if let Some(index) = find(CURRENT) {
            (*slot(index)).heap_mapped_end = mapped_end;
        }
    }
}

/// Готовит контекст ребёнка `fork`.
///
/// `saved` — регистры пользователя в порядке
/// `EDI, ESI, EBP, EBX, EDX, ECX, EIP, CS, EFLAGS, user ESP, SS`.
/// Ребёнок попадёт в ту же точку программы, что и родитель, но с `EAX=0`.
pub fn prepare_forked(pid: u32, saved: [u32; 11]) -> bool {
    unsafe {
        let Some(index) = find(pid) else {
            return false;
        };

        let process = slot(index);
        let stack_top = (*process).stack_top;

        if stack_top == 0 {
            return false;
        }

        // 4 регистра для context_switch + адрес возврата + 6 регистров
        // пользователя + сохранённый селектор GS + 5 слов iret = 17 слов.
        let esp = stack_top - 68;
        let frame = esp as *mut u32;

        frame.add(0).write_volatile(0);
        frame.add(1).write_volatile(0);
        frame.add(2).write_volatile(0);
        frame.add(3).write_volatile(0);
        frame
            .add(4)
            .write_volatile(fork_child_restore as *const () as u32);

        for offset in 0..6usize {
            frame.add(5 + offset).write_volatile(saved[offset]);
        }
        frame.add(11).write_volatile((*process).user_gs);
        for offset in 6..11usize {
            frame.add(12 + offset - 6).write_volatile(saved[offset]);
        }

        (*process).kernel_esp = esp;
        (*process).state = State::Ready;
        true
    }
}

extern "C" fn scheduled_entry() -> ! {
    crate::exec::enter_scheduled_current();
}

/// Готовит стек переключения для первого запуска планируемого процесса.
///
/// [`context_switch`] снимает со стека четыре калибр-регистра и адрес
/// возврата. Вместо возврата в прерванный вызов там лежит
/// [`scheduled_entry`], который входит в ring 3.
pub fn prepare_scheduled(pid: u32) -> bool {
    unsafe {
        let Some(index) = find(pid) else {
            return false;
        };

        let process = slot(index);
        let stack_top = (*process).stack_top;

        if stack_top == 0 {
            return false;
        }

        // Выравнивание как у обычного вызова: после `ret` ESP % 16 == 12.
        let esp = stack_top - 24;
        let frame = esp as *mut u32;
        frame.add(0).write_volatile(0); // edi
        frame.add(1).write_volatile(0); // esi
        frame.add(2).write_volatile(0); // ebx
        frame.add(3).write_volatile(0); // ebp
        frame
            .add(4)
            .write_volatile(scheduled_entry as *const () as u32);

        (*process).kernel_esp = esp;
        (*process).state = State::Ready;
        true
    }
}

pub fn state_of(pid: u32) -> State {
    unsafe {
        match find(pid) {
            Some(index) => (*slot(index)).state,
            None => State::Free,
        }
    }
}

pub fn set_state(pid: u32, state: State) {
    unsafe {
        if let Some(index) = find(pid) {
            (*slot(index)).state = state;
        }
    }
}

/// Будит процесс, ожидающий в блокирующем вызове.
pub fn wake_pid(pid: u32) {
    unsafe {
        if let Some(index) = find(pid) {
            let entry = slot(index);

            if (*entry).state == State::Blocked {
                (*entry).state = State::Ready;
            }
        }
    }
}

/// Переводит текущий процесс в остановленное состояние и ждёт `SIGCONT`
/// или `SIGKILL`, отдавая процессор другим готовым процессам.
pub fn stop_current(signal: u32) {
    let pid = current_pid();
    let parent;

    unsafe {
        let Some(index) = find(pid) else {
            return;
        };

        let entry = slot(index);
        (*entry).state = State::Stopped;
        (*entry).stop_signal = signal;
        (*entry).stop_event = true;
        (*entry).continue_event = false;
        parent = (*entry).parent;
    }

    wake_pid(parent);
    crate::signals::notify_child_stop(parent);

    while state_of(pid) == State::Stopped {
        schedule();
    }
}

/// Переназначает детей завершившегося процесса на PID 1.
fn reparent_children(pid: u32) {
    unsafe {
        for index in 0..MAX_PROCESSES {
            let entry = slot(index);

            if (*entry).state == State::Free || (*entry).parent != pid {
                continue;
            }

            (*entry).parent = KERNEL_PID;
        }
    }
}

/// Забирает зомби-процессы, чьим родителем стал PID 1 (ядро).
///
/// Их адресные пространства уже освобождены при завершении; здесь
/// возвращаются только слот таблицы процессов и стек ядра. Текущий
/// процесс не трогаем: его стек ещё используется до переключения.
fn reap_kernel_orphans() {
    unsafe {
        for index in 0..MAX_PROCESSES {
            let entry = slot(index);

            if (*entry).state != State::Zombie
                || (*entry).parent != KERNEL_PID
                || (*entry).style != Style::Scheduled
            {
                continue;
            }

            let pid = (*entry).pid;

            if pid == CURRENT {
                continue;
            }

            let stack_top = (*entry).stack_top;

            crate::sysfile::close_process(pid);

            if stack_top != 0 {
                crate::gdt::release_kernel_stack(stack_top);
            }

            *entry = EMPTY;
        }
    }
}

fn finish_process(code: i32, term_signal: u32) {
    let pid = current_pid();
    unsafe {
        if let Some(index) = find(pid) {
            account_process_time(index, crate::timer::rdtsc());
            (*slot(index)).last_tsc = 0;
        }
    }
    let session = unsafe {
        match find(pid) {
            Some(index) => (*slot(index)).session,
            None => 0,
        }
    };
    crate::sysfile::close_process(pid);

    unsafe {
        if let Some(index) = find(pid) {
            let entry = slot(index);
            (*entry).state = State::Zombie;
            (*entry).exit_code = code;
            (*entry).term_signal = term_signal;
            (*entry).alarm_deadline = 0;
            (*entry).stop_signal = 0;
            (*entry).stop_event = false;
            (*entry).continue_event = false;

            let parent = (*entry).parent;

            if let Some(parent_index) = find(parent) {
                let parent_entry = slot(parent_index);

                if (*parent_entry).state == State::Blocked {
                    (*parent_entry).state = State::Ready;
                }
            }

            crate::signals::notify_child_exit(parent, pid, code, term_signal);
        }
    }

    reparent_children(pid);
    release_controlling_terminal(pid, session);
    refresh_orphaned_groups();
}

/// Завершает текущий процесс, оставляя его зомби до `wait`.
pub fn exit_current(code: i32) {
    finish_process(code, 0);
}

/// Завершает текущий процесс по сигналу (для `wait` статус будет
/// содержать номер сигнала в младших семи битах).
pub fn exit_current_signal(signal: i32) {
    finish_process(0, signal.max(1) as u32);
}

/// Есть ли у процесса хотя бы один живой или зомби-ребёнок.
fn has_children(parent: u32, target: i32) -> bool {
    unsafe {
        for index in 0..MAX_PROCESSES {
            let entry = slot(index);

            if (*entry).state == State::Free || (*entry).parent != parent {
                continue;
            }

            if target == ANY_PID || (*entry).pid == target as u32 {
                return true;
            }
        }

        false
    }
}

/// Забирает зомби-ребёнка и возвращает его PID и код возврата.
pub fn reap_child(parent: u32, target: i32) -> Option<(u32, i32, u32)> {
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
            let term_signal = (*entry).term_signal;
            let style = (*entry).style;
            let stack_top = (*entry).stack_top;

            accumulate_child_times(parent, entry);
            crate::sysfile::close_process(pid);
            crate::gdt::release_selector((*entry).user_gs);

            if style == Style::Scheduled && stack_top != 0 {
                crate::gdt::release_kernel_stack(stack_top);
            }

            *entry = EMPTY;
            return Some((pid, code, term_signal));
        }

        None
    }
}

/// Уничтожает запись процесса по PID.
pub fn reap(pid: u32) {
    crate::sysfile::close_process(pid);

    unsafe {
        if let Some(index) = find(pid) {
            let entry = slot(index);

            if (*entry).state == State::Zombie && (*entry).parent != 0 {
                accumulate_child_times((*entry).parent, entry);
            }

            crate::gdt::release_selector((*entry).user_gs);
            *entry = EMPTY;
        }
    }
}

/// Блокирует текущий процесс до повторного планирования.
fn block_current() {
    unsafe {
        if let Some(index) = find(CURRENT) {
            let entry = slot(index);

            if (*entry).state == State::Running {
                (*entry).state = State::Blocked;
            }
        }
    }
}

/// Выбирает следующий готовый процесс по кругу после текущего.
fn pick_ready(current: u32) -> Option<u32> {
    unsafe {
        let start = match find(current) {
            Some(index) => index + 1,
            None => 0,
        };

        for offset in 0..MAX_PROCESSES {
            let index = (start + offset) % MAX_PROCESSES;
            let entry = slot(index);

            if (*entry).state == State::Ready {
                return Some((*entry).pid);
            }
        }

        None
    }
}

fn switch_to(from: u32, to: u32) {
    unsafe {
        let to_index = match find(to) {
            Some(index) => index,
            None => return,
        };

        let now = crate::timer::rdtsc();

        if let Some(from_index) = find(from) {
            account_process_time(from_index, now);
            (*slot(from_index)).last_tsc = 0;
        }

        let to_entry = slot(to_index);
        (*to_entry).last_tsc = now;
        let to_esp = (*to_entry).kernel_esp;
        let to_stack = (*to_entry).stack_top;
        let to_space = (*to_entry).space;

        set_state(to, State::Running);
        set_current(to);
        crate::gdt::set_kernel_stack(to_stack);

        if to_space >= 0 {
            crate::paging::activate_space(to_space as usize);
        } else {
            crate::paging::activate_kernel_space();
        }

        let old_slot = match find(from) {
            Some(index) => {
                let entry = slot(index);
                core::ptr::addr_of_mut!((*entry).kernel_esp)
            }
            None => core::ptr::addr_of_mut!(KERNEL_ESP_SCRATCH),
        };

        context_switch(old_slot, to_esp);
    }
}

fn idle() -> ! {
    loop {
        unsafe {
            core::arch::asm!("sti", "hlt", options(nomem, nostack));
        }
    }
}

/// Кооперативное переключение на следующий готовый процесс.
pub fn schedule() {
    reap_kernel_orphans();

    let current = current_pid();

    let next = match pick_ready(current) {
        Some(pid) => pid,
        None => {
            if state_of(current) == State::Running {
                return;
            }

            idle();
        }
    };

    if next == current {
        set_state(current, State::Running);
        return;
    }

    switch_to(current, next);
}

/// Отдаёт процессор другим готовым процессам.
pub fn yield_now() {
    let current = current_pid();

    if state_of(current) == State::Running {
        set_state(current, State::Ready);
    }

    schedule();
}

/// Завершает текущий планируемый процесс и больше в него не возвращается.
pub fn finish_current() -> ! {
    let current = current_pid();

    if state_of(current) != State::Zombie {
        exit_current(0);
    }

    let next = match pick_ready(current) {
        Some(pid) => pid,
        None => idle(),
    };

    switch_to(current, next);
    idle()
}

/// Опции `wait4` (Linux i386).
pub const WNOHANG: u32 = 1;
pub const WUNTRACED: u32 = 2;
pub const WCONTINUED: u32 = 8;

/// Забирает ожидающее событие остановки или продолжения ребёнка.
fn reap_child_event(
    parent: u32,
    target: i32,
    options: u32,
    status: u32,
) -> Result<Option<i32>, i32> {
    unsafe {
        for index in 0..MAX_PROCESSES {
            let entry = slot(index);

            if (*entry).state == State::Free
                || (*entry).state == State::Zombie
                || (*entry).parent != parent
            {
                continue;
            }

            if target != ANY_PID && (*entry).pid != target as u32 {
                continue;
            }

            let pid = (*entry).pid;
            let mut wait_status = None;

            if options & WUNTRACED != 0
                && (*entry).state == State::Stopped
                && (*entry).stop_event
            {
                (*entry).stop_event = false;
                wait_status = Some(((*entry).stop_signal << 8) | 0x7f);
            } else if options & WCONTINUED != 0 && (*entry).continue_event {
                (*entry).continue_event = false;
                wait_status = Some(0xffff);
            }

            if let Some(value) = wait_status {
                if status != 0 && !crate::usercopy::write_u32(status, value) {
                    return Err(-errno::EFAULT);
                }

                return Ok(Some(pid as i32));
            }
        }
    }

    Ok(None)
}

/// `wait4`/`waitpid`: забирает зомби-ребёнка, событие остановки/продолжения
/// или блокируется до следующего события.
pub fn wait_child(target: i32, status: u32, options: u32) -> i32 {
    let parent = current_pid();

    loop {
        if let Some((pid, code, term_signal)) = reap_child(parent, target) {
            let wait_status = if term_signal != 0 {
                term_signal
            } else {
                (code as u32) << 8
            };

            if status != 0 && !crate::usercopy::write_u32(status, wait_status) {
                return -errno::EFAULT;
            }

            return pid as i32;
        }

        match reap_child_event(parent, target, options, status) {
            Ok(Some(pid)) => return pid,
            Ok(None) => {}
            Err(error) => return error,
        }

        if !has_children(parent, target) {
            return -errno::ECHILD;
        }

        if options & WNOHANG != 0 {
            return 0;
        }

        if crate::signals::interrupted() {
            return -errno::EINTR;
        }

        block_current();
        schedule();
    }
}
