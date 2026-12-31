// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC


use core::arch::asm;

use crate::vga;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdtEntry {
    offset_low: u16,
    selector: u16,
    zero: u8,
    flags: u8,
    offset_high: u16,
}

impl IdtEntry {
    const fn missing() -> Self {
        Self {
            offset_low: 0,
            selector: 0,
            zero: 0,
            flags: 0,
            offset_high: 0,
        }
    }

    fn new(handler: u32) -> Self {
        Self::with_flags(handler, 0x8E)
    }

    /// Interrupt gate, доступная из ring 3 (DPL=3).
    fn new_user(handler: u32) -> Self {
        Self::with_flags(handler, 0xEE)
    }

    fn with_flags(handler: u32, flags: u8) -> Self {
        Self {
            offset_low: handler as u16,
            selector: 0x08,
            zero: 0,
            flags,
            offset_high: (handler >> 16) as u16,
        }
    }
}

#[repr(C, packed)]
struct IdtPointer {
    limit: u16,
    base: u32,
}

static mut IDT: [IdtEntry; 256] = [IdtEntry::missing(); 256];

unsafe extern "C" {
    static isr_stub_table: [u32; 32];
    fn isr128();
}

pub unsafe fn init() {
    let idt = core::ptr::addr_of_mut!(IDT).cast::<IdtEntry>();
    let stubs = core::ptr::addr_of!(isr_stub_table).cast::<u32>();

    for i in 0..32 {
        let handler = unsafe { stubs.add(i).read() };

        unsafe {
            idt.add(i).write(IdtEntry::new(handler));
        }
    }

    // Системный вызов для запущенных ELF-программ. DPL=3 нужен, чтобы
    // `int 0x80` работал из user mode.
    unsafe {
        idt.add(0x80)
            .write(IdtEntry::new_user(isr128 as *const () as usize as u32));
    }

    let pointer = IdtPointer {
        limit: (core::mem::size_of::<[IdtEntry; 256]>() - 1) as u16,
        base: core::ptr::addr_of!(IDT) as u32,
    };

    unsafe {
        asm!(
            "lidt [{}]",
            in(reg) &pointer,
            options(nostack, preserves_flags)
        );
    }
}

/// Обработчик `int 0x80`.
///
/// `frame` указывает на сохранённые `pusha` регистры; запись в `frame[7]`
/// (EAX) задаёт значение, которое получит программа после `iret`.
#[unsafe(no_mangle)]
pub extern "C" fn syscall_handler(frame: *mut u32) {
    if frame.is_null() {
        return;
    }

    let mut user_gs: u32 = 0x23;
    unsafe {
        core::arch::asm!(
            "mov {0:e}, gs",
            out(reg) user_gs,
            options(nomem, nostack, preserves_flags)
        );
    }
    crate::process::set_current_user_gs(user_gs);

    let registers = unsafe { &mut *(frame as *mut [u32; 8]) };
    let number = registers[7];

    // Учитываем время, проведённое процессом в user mode, до входа в ядро.
    crate::process::account_syscall_enter();

    // Истёкший alarm становится ожидающим SIGALRM до выполнения вызова.
    crate::signals::check_alarm();

    // Номера вызовов совпадают с Linux i386: так сторонние статические
    // программы, собранные под Linux, работают без пересборки.
    match number {
        // exit / exit_group
        0 | 1 | 252 => crate::exec::exit_program(registers[4]),
        // fork: родитель получает PID ребёнка, ребёнок — 0.
        2 => {
            registers[7] = crate::exec::fork_user(frame) as u32;
        }
        // chdir(path): меняет текущий каталог процесса.
        12 => {
            let mut path = [0u8; 512];
            let result = match crate::usercopy::copy_c_string(
                &mut path,
                registers[4],
            ) {
                Some(length) if length > 0 => {
                    crate::exec::chdir_user(&path[..length])
                }
                _ => -crate::errno::EFAULT,
            };
            registers[7] = result as u32;
        }
        // getcwd(buf, size): копирует абсолютный путь текущего каталога.
        183 => {
            registers[7] = crate::exec::getcwd_user(
                registers[4],
                registers[6],
            ) as u32;
        }
        // fchdir(fd): меняет текущий каталог на открытый каталог.
        133 => {
            registers[7] = crate::sysfile::fchdir(registers[4]) as u32;
        }
        // execve(path, argv, envp): заменяет образ текущего процесса.
        // При успехе не возвращается.
        11 => {
            let mut path = [0u8; 512];
            let result = match crate::usercopy::copy_c_string(
                &mut path,
                registers[4],
            ) {
                Some(length) if length > 0 => crate::exec::execve_user(
                    &path[..length],
                    registers[6],
                    registers[5],
                ),
                _ => -crate::errno::EFAULT,
            };
            registers[7] = result as u32;
        }
        // read(fd, buf, count)
        3 => {
            registers[7] =
                crate::sysfile::read(registers[4], registers[6], registers[5]) as u32;
        }
        // write(fd, buf, count)
        4 => {
            registers[7] =
                crate::sysfile::write(registers[4], registers[6], registers[5]) as u32;
        }
        // open(path, flags, mode)
        5 => {
            registers[7] = crate::sysfile::open(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // creat(path, mode)
        8 => {
            registers[7] = crate::sysfile::creat(
                registers[4],
                registers[6],
            ) as u32;
        }
        // truncate(path, length)
        92 => {
            registers[7] =
                crate::sysfile::truncate(registers[4], registers[6]) as u32;
        }
        // ftruncate(fd, length)
        93 => {
            registers[7] =
                crate::sysfile::ftruncate(registers[4], registers[6]) as u32;
        }
        // truncate64(path, length_low, length_high)
        193 => {
            registers[7] = crate::sysfile::truncate64(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // ftruncate64(fd, length_low, length_high)
        194 => {
            registers[7] = crate::sysfile::ftruncate64(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // access(path, mode)
        33 => {
            registers[7] = crate::sysfile::access(registers[4], registers[6]) as u32;
        }
        // link(oldpath, newpath)
        9 => {
            registers[7] =
                crate::sysfile::link(registers[4], registers[6]) as u32;
        }
        // unlink(path)
        10 => {
            registers[7] = crate::sysfile::unlink(registers[4]) as u32;
        }
        // rename(oldpath, newpath)
        38 => {
            registers[7] =
                crate::sysfile::rename(registers[4], registers[6]) as u32;
        }
        // symlink(target, linkpath)
        83 => {
            registers[7] =
                crate::sysfile::symlink(registers[4], registers[6]) as u32;
        }
        // readlink(path, buf, bufsiz)
        85 => {
            registers[7] = crate::sysfile::readlink(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // chmod(path, mode)
        15 => {
            registers[7] = crate::sysfile::chmod(registers[4], registers[6]) as u32;
        }
        // fchmod(fd, mode)
        94 => {
            registers[7] = crate::sysfile::fchmod(registers[4], registers[6]) as u32;
        }
        // chown(path, owner, group) / chown32
        182 | 212 => {
            registers[7] = crate::sysfile::chown(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // fchown(fd, owner, group) / fchown32
        95 | 207 => {
            registers[7] = crate::sysfile::fchown(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // lchown(path, owner, group) / lchown32: не следует по ссылке.
        16 | 198 => {
            registers[7] = crate::sysfile::lchown(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // utime(path, const struct utimbuf *)
        30 => {
            registers[7] = crate::sysfile::utime(
                registers[4],
                registers[6],
            ) as u32;
        }
        // utimes(path, const struct timeval[2])
        271 => {
            registers[7] = crate::sysfile::utimes(
                registers[4],
                registers[6],
            ) as u32;
        }
        // futimesat(dirfd, path, const struct timeval[2])
        299 => {
            registers[7] = crate::sysfile::futimesat(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // utimensat(dirfd, path, const struct timespec[2], flags)
        320 => {
            registers[7] = crate::sysfile::utimensat(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // mkdir(path, mode)
        39 => {
            registers[7] = crate::sysfile::mkdir(registers[4], registers[6]) as u32;
        }
        // rmdir(path)
        40 => {
            registers[7] = crate::sysfile::rmdir(registers[4]) as u32;
        }
        // close(fd)
        6 => {
            registers[7] = crate::sysfile::close(registers[4]) as u32;
        }
        // dup(oldfd)
        41 => {
            registers[7] = crate::sysfile::dup(registers[4]) as u32;
        }
        // pipe(int fds[2])
        42 => {
            registers[7] = crate::sysfile::pipe(registers[4]) as u32;
        }
        // ioctl(fd, request, arg)
        54 => {
            registers[7] = crate::sysfile::ioctl(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // fcntl(fd, cmd, arg)
        55 => {
            registers[7] = crate::sysfile::fcntl(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // dup2(oldfd, newfd)
        63 => {
            registers[7] = crate::sysfile::dup2(
                registers[4],
                registers[6],
            ) as u32;
        }
        // sync(): сбрасывает все изменённые файлы на диск.
        36 => {
            registers[7] = crate::sysfile::sync() as u32;
        }
        // fsync(fd): сбрасывает данные и метаданные файла.
        118 => {
            registers[7] = crate::sysfile::fsync(registers[4]) as u32;
        }
        // fdatasync(fd): сбрасывает данные файла.
        148 => {
            registers[7] = crate::sysfile::fdatasync(registers[4]) as u32;
        }
        // lseek(fd, offset, whence)
        19 => {
            registers[7] =
                crate::sysfile::lseek(registers[4], registers[6] as i32, registers[5]) as u32;
        }
        // statfs(path, struct statfs *) / fstatfs(fd, struct statfs *)
        99 => {
            registers[7] = crate::sysfile::statfs(registers[4], registers[6]) as u32;
        }
        100 => {
            registers[7] = crate::sysfile::fstatfs(registers[4], registers[6]) as u32;
        }
        // sysinfo(struct sysinfo *)
        116 => {
            registers[7] = crate::sysfile::sysinfo(registers[4]) as u32;
        }
        // stat(path, struct stat *)
        106 => {
            registers[7] = crate::sysfile::stat(registers[4], registers[6]) as u32;
        }
        // lstat(path, struct stat *)
        107 => {
            registers[7] = crate::sysfile::lstat(registers[4], registers[6]) as u32;
        }
        // fstat(fd, struct stat *)
        108 => {
            registers[7] = crate::sysfile::fstat(registers[4], registers[6]) as u32;
        }
        // stat64(path, struct stat64 *)
        195 => {
            registers[7] = crate::sysfile::stat64(registers[4], registers[6]) as u32;
        }
        // lstat64(path, struct stat64 *)
        196 => {
            registers[7] = crate::sysfile::lstat64(registers[4], registers[6]) as u32;
        }
        // fstat64(fd, struct stat64 *)
        197 => {
            registers[7] = crate::sysfile::fstat64(registers[4], registers[6]) as u32;
        }
        // statfs64(path, size, buf) / fstatfs64(fd, size, buf)
        268 => {
            registers[7] = crate::sysfile::statfs64(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        269 => {
            registers[7] = crate::sysfile::fstatfs64(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // getdents(fd, dirp, count) — старый формат linux_dirent.
        141 => {
            registers[7] = crate::sysfile::getdents(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // getdents64(fd, dirp, count)
        220 => {
            registers[7] = crate::sysfile::getdents64(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // openat(dirfd, path, flags, mode)
        295 => {
            registers[7] = crate::sysfile::openat(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // mkdirat(dirfd, path, mode)
        296 => {
            registers[7] = crate::sysfile::mkdirat(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // fchownat(dirfd, path, owner, group, flags)
        298 => {
            registers[7] = crate::sysfile::fchownat(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
                registers[0],
            ) as u32;
        }
        // fstatat64(dirfd, path, struct stat64 *, flags)
        300 => {
            registers[7] = crate::sysfile::fstatat64(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // unlinkat(dirfd, path, flags)
        301 => {
            registers[7] = crate::sysfile::unlinkat(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // renameat(olddirfd, oldpath, newdirfd, newpath)
        302 => {
            registers[7] = crate::sysfile::renameat(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // linkat(olddirfd, oldpath, newdirfd, newpath, flags)
        303 => {
            registers[7] = crate::sysfile::linkat(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
                registers[0],
            ) as u32;
        }
        // symlinkat(target, newdirfd, linkpath)
        304 => {
            registers[7] = crate::sysfile::symlinkat(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // readlinkat(dirfd, path, buf, bufsiz)
        305 => {
            registers[7] = crate::sysfile::readlinkat(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // fchmodat(dirfd, path, mode)
        306 => {
            registers[7] = crate::sysfile::fchmodat(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // faccessat(dirfd, path, mode)
        307 => {
            registers[7] = crate::sysfile::faccessat(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // statx(dirfd, path, flags, mask, struct statx *)
        383 => {
            registers[7] = crate::sysfile::statx(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
                registers[0],
            ) as u32;
        }
        // faccessat2(dirfd, path, mode, flags)
        439 => {
            registers[7] = crate::sysfile::faccessat2(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // fchmodat2(dirfd, path, mode, flags)
        452 => {
            registers[7] = crate::sysfile::fchmodat2(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // writev(fd, iovec *, iovcnt): через таблицу дескрипторов.
        146 => {
            registers[7] = crate::sysfile::writev(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // uname(struct utsname *)
        122 => {
            registers[7] = crate::exec::uname_output(registers[4]) as u32;
        }
        // mprotect(addr, len, prot)
        125 => {
            registers[7] = crate::exec::mprotect_user(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // getpid
        20 => {
            registers[7] = crate::process::current_pid();
        }
        // getppid
        64 => {
            registers[7] = crate::process::current_parent();
        }
        // getpgrp
        65 => {
            registers[7] = crate::process::getpgrp() as u32;
        }
        // setsid
        66 => {
            registers[7] = crate::process::setsid() as u32;
        }
        // setpgid(pid, pgid)
        57 => {
            registers[7] = crate::process::setpgid(
                registers[4] as i32,
                registers[6] as i32,
            ) as u32;
        }
        // getpgid(pid)
        132 => {
            registers[7] =
                crate::process::getpgid(registers[4] as i32) as u32;
        }
        // getsid(pid)
        147 => {
            registers[7] =
                crate::process::getsid(registers[4] as i32) as u32;
        }
        // kill(pid, sig)
        37 => {
            registers[7] = crate::signals::kill(
                registers[4] as i32,
                registers[6] as i32,
            ) as u32;
        }
        // signal(sig, handler) — старый Linux-вызов.
        48 => {
            registers[7] = crate::signals::signal_syscall(
                registers[4] as i32,
                registers[6],
            ) as u32;
        }
        // sigaction(sig, act, oldact) — старый Linux-вызов.
        67 => {
            registers[7] = crate::signals::sigaction(
                registers[4] as i32,
                registers[6],
                registers[5],
            ) as u32;
        }
        // sgetmask / ssetmask
        68 => {
            registers[7] = crate::signals::sigmask_get() as u32;
        }
        69 => {
            registers[7] = crate::signals::sigmask_set(registers[4]) as u32;
        }
        // pause()
        29 => {
            registers[7] = crate::signals::pause_syscall() as u32;
        }
        // sigsuspend(history0, history1, mask) — старый Linux-вызов.
        72 => {
            registers[7] = crate::signals::sigsuspend_syscall(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // alarm(seconds)
        27 => {
            registers[7] = crate::signals::alarm(registers[4]) as u32;
        }
        // sigpending(set)
        73 => {
            registers[7] = crate::signals::sigpending(registers[4]) as u32;
        }
        // sigreturn(): восстанавливает кадр, изменяя его напрямую.
        119 => {
            let result = crate::signals::sigreturn(frame);
            if result < 0 {
                registers[7] = result as u32;
            }
        }
        // sigprocmask(how, set, oldset) — старый Linux-вызов.
        126 => {
            registers[7] = crate::signals::sigprocmask(
                registers[4] as i32,
                registers[6],
                registers[5],
            ) as u32;
        }
        // nanosleep(req, rem)
        162 => {
            registers[7] = crate::signals::nanosleep(
                registers[4],
                registers[6],
            ) as u32;
        }
        // wait4(pid, status, options, rusage) / waitpid
        7 | 114 => {
            registers[7] = crate::process::wait_child(
                registers[4] as i32,
                registers[6],
                registers[5],
            ) as u32;
        }
        // sched_yield
        158 => {
            crate::process::yield_now();
            registers[7] = 0;
        }
        // getuid / getuid32
        24 | 199 => {
            registers[7] = crate::process::current_credentials().uid;
        }
        // getgid / getgid32
        47 | 200 => {
            registers[7] = crate::process::current_credentials().gid;
        }
        // geteuid / geteuid32
        49 | 201 => {
            registers[7] = crate::process::current_credentials().euid;
        }
        // getegid / getegid32
        50 | 202 => {
            registers[7] = crate::process::current_credentials().egid;
        }
        // setuid / setuid32
        23 | 213 => {
            registers[7] = match crate::process::set_current_uid(registers[4]) {
                Ok(()) => 0,
                Err(error) => (-error) as u32,
            };
        }
        // setgid / setgid32
        46 | 214 => {
            registers[7] = match crate::process::set_current_gid(registers[4]) {
                Ok(()) => 0,
                Err(error) => (-error) as u32,
            };
        }
        // setreuid / setreuid32
        70 | 203 => {
            registers[7] = match crate::process::set_current_reuid(
                registers[4],
                registers[6],
            ) {
                Ok(()) => 0,
                Err(error) => (-error) as u32,
            };
        }
        // setregid / setregid32
        71 | 204 => {
            registers[7] = match crate::process::set_current_regid(
                registers[4],
                registers[6],
            ) {
                Ok(()) => 0,
                Err(error) => (-error) as u32,
            };
        }
        // setresuid / setresuid32
        164 | 208 => {
            registers[7] = match crate::process::set_current_resuid(
                registers[4],
                registers[6],
                registers[5],
            ) {
                Ok(()) => 0,
                Err(error) => (-error) as u32,
            };
        }
        // getresuid / getresuid32
        165 | 209 => {
            registers[7] = crate::process::getresuid(
                registers[4] as *mut u32,
                registers[6] as *mut u32,
                registers[5] as *mut u32,
            ) as u32;
        }
        // setresgid / setresgid32
        170 | 210 => {
            registers[7] = match crate::process::set_current_resgid(
                registers[4],
                registers[6],
                registers[5],
            ) {
                Ok(()) => 0,
                Err(error) => (-error) as u32,
            };
        }
        // getresgid / getresgid32
        171 | 211 => {
            registers[7] = crate::process::getresgid(
                registers[4] as *mut u32,
                registers[6] as *mut u32,
                registers[5] as *mut u32,
            ) as u32;
        }
        // getgroups / getgroups32
        80 | 205 => {
            registers[7] = crate::process::getgroups(
                registers[4],
                registers[6],
            ) as u32;
        }
        // setgroups / setgroups32
        81 | 206 => {
            registers[7] = crate::process::setgroups(
                registers[4],
                registers[6],
            ) as u32;
        }
        // setfsuid / setfsuid32: возвращает предыдущий fsuid.
        138 | 215 => {
            registers[7] =
                crate::process::set_current_fsuid(registers[4]);
        }
        // setfsgid / setfsgid32: возвращает предыдущий fsgid.
        139 | 216 => {
            registers[7] =
                crate::process::set_current_fsgid(registers[4]);
        }
        // umask(mask)
        60 => {
            registers[7] = crate::process::set_current_umask(registers[4]);
        }
        // brk(addr)
        45 => {
            registers[7] = crate::exec::set_break(registers[4]);
        }
        // time(time_t *): секунды Unix по RTC.
        13 => {
            let seconds = crate::rtc::unix_now();
            if registers[4] != 0
                && !crate::usercopy::write_u32(registers[4], seconds)
            {
                registers[7] = (-crate::errno::EFAULT) as u32;
            } else {
                registers[7] = seconds;
            }
        }
        // times(struct tms *)
        43 => {
            registers[7] = crate::process::times(registers[4]) as u32;
        }
        // getrusage(who, struct rusage *)
        77 => {
            registers[7] = crate::process::getrusage(
                registers[4] as i32,
                registers[6],
            ) as u32;
        }
        // gettimeofday: plibc передаёт два отдельных указателя — на
        // секунды и на микросекунды, чтобы структура оставалась
        // определённой только в C-части.
        78 => {
            // Второй аргумент Linux-вызова лежит в ECX (frame[6]).
            registers[7] = crate::exec::write_timeval(
                registers[4],
                registers[6],
            ) as u32;
        }
        // set_thread_area(user_desc *)
        243 => {
            registers[7] = crate::gdt::set_thread_area(registers[4]) as u32;
        }
        // Графический вызов SDK сторонних приложений PDesk.
        // EBX указывает на структуру pdesk::sdk::Call.
        0x500 => {
            registers[7] = unsafe {
                pdesk::sdk::dispatch(registers[4] as *mut pdesk::sdk::Call)
            } as u32;
        }
        // pdesk_spawn(path, argv, envp, flags, &exit_code):
        // EBX — путь (NUL-строка), ECX — argv, EDX — envp,
        // ESI — flags, EDI — указатель на код возврата.
        0x501 => {
            let mut path = [0u8; 512];
            let length = crate::usercopy::copy_c_string(
                &mut path,
                registers[4],
            )
            .unwrap_or(0);

            let flags = registers[1];
            let exit_pointer = registers[0] as *mut i32;
            let result = if flags != 0 || length == 0 {
                -22
            } else {
                crate::exec::spawn(&path[..length], exit_pointer)
            };
            registers[7] = result as u32;
        }
        // pdesk_spawn_async(path):
        // EBX — путь (NUL-строка). Возвращает PID ребёнка; родитель
        // продолжает работу и может дождаться ребёнка через wait4.
        0x503 => {
            let mut path = [0u8; 512];
            let length = crate::usercopy::copy_c_string(
                &mut path,
                registers[4],
            )
            .unwrap_or(0);

            registers[7] = crate::exec::spawn_async(&path[..length]) as u32;
        }
        // Выполнение команды консольной оболочки из ring-3 программы:
        // EBX — команда (NUL-строка), ECX — пароль (NUL-строка или NULL),
        // EDX — буфер вывода, ESI — его ёмкость, EDI — необязательный
        // указатель на код возврата. Возвращает длину вывода или
        // отрицательный errno (-EACCES, если elev требует пароль).
        0x504 => {
            let result = (|| -> i32 {
                let mut command = [0u8; 1024];
                let Some(command_len) = crate::usercopy::copy_c_string(
                    &mut command,
                    registers[4],
                ) else {
                    return -crate::errno::EFAULT;
                };

                if command_len == 0 {
                    return -crate::errno::EINVAL;
                }

                let mut password = [0u8; 128];
                let password_slice = if registers[6] == 0 {
                    None
                } else {
                    let Some(password_len) = crate::usercopy::copy_c_string(
                        &mut password,
                        registers[6],
                    ) else {
                        return -crate::errno::EFAULT;
                    };

                    Some(&password[..password_len])
                };

                let output_pointer = registers[5];
                let capacity = (registers[1] as usize).min(4096);

                if capacity > 0
                    && (output_pointer == 0
                        || !crate::usercopy::access(
                            output_pointer,
                            capacity,
                            true,
                        ))
                {
                    return -crate::errno::EFAULT;
                }

                let mut output = [0u8; 4096];

                match crate::pterm::run_kernel_command(
                    &command[..command_len],
                    password_slice,
                    &mut output[..capacity],
                ) {
                    Ok((length, status)) => {
                        if length > 0
                            && !crate::usercopy::copy_to_user(
                                output_pointer,
                                &output[..length],
                            )
                        {
                            return -crate::errno::EFAULT;
                        }

                        if registers[0] != 0
                            && !crate::usercopy::write_u32(
                                registers[0],
                                status as u32,
                            )
                        {
                            return -crate::errno::EFAULT;
                        }

                        length as i32
                    }
                    Err(error) => {
                        if registers[0] != 0 {
                            let _ = crate::usercopy::write_u32(
                                registers[0],
                                1,
                            );
                        }

                        error
                    }
                }
            })();

            registers[7] = result as u32;
        }
        // Хост-вызовы ring-3 программам: EBX — операция, ECX — аргумент.
        // 0 — проверка elevation, 1 — HTTP-загрузка (см. host.rs).
        0x505 => {
            registers[7] = crate::host::syscall(
                registers[4] as usize,
                registers[6] as usize,
                registers[5] as usize,
                registers[1] as usize,
                registers[0] as usize,
            ) as u32;
        }
        // Хост-вызовы пользовательского pdesk: EBX — указатель на
        // pdesk::hostabi::HostCall.
        0x510 => {
            registers[7] = crate::pdesk_host::syscall(registers[4]) as u32;
        }
        // PCM-вывод: EBX — буфер с чередующимися i16, ECX — размер.
        // EBX = 0 останавливает поток. Вызов неблокирующий.
        0x502 => {
            registers[7] = crate::drivers::audio::write(
                registers[4],
                registers[6],
            ) as u32;
        }
        // readv(fd, iovec *, iovcnt)
        145 => {
            registers[7] = crate::sysfile::readv(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // mmap(addr, len, prot, flags, fd, offset байт)
        90 => {
            let offset = registers[2];
            if offset & (crate::exec::PAGE_SIZE_PUBLIC - 1) != 0 {
                registers[7] = (-crate::errno::EINVAL) as u32;
            } else {
                registers[7] = crate::exec::mmap_user(
                    registers[4],
                    registers[6],
                    registers[5],
                    registers[1],
                    registers[0],
                    offset / crate::exec::PAGE_SIZE_PUBLIC,
                ) as u32;
            }
        }
        // mmap2(addr, len, prot, flags, fd, offset в страницах)
        192 => {
            registers[7] = crate::exec::mmap_user(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
                registers[0],
                registers[2],
            ) as u32;
        }
        // munmap(addr, len)
        91 => {
            registers[7] = crate::exec::munmap_user(
                registers[4],
                registers[6],
            ) as u32;
        }
        // mremap(old, old_len, new_len, flags, new_addr)
        163 => {
            registers[7] = crate::exec::mremap_user(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
                registers[0],
            ) as u32;
        }
        // poll(fds, nfds, timeout)
        168 => {
            registers[7] = crate::poll::poll(
                registers[4],
                registers[6],
                registers[5] as i32,
            ) as u32;
        }
        // ppoll(fds, nfds, timeout, sigmask, sigsetsize)
        309 => {
            registers[7] = crate::poll::ppoll(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
                registers[0],
            ) as u32;
        }
        // ppoll_time64
        414 => {
            registers[7] = crate::poll::ppoll64(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
                registers[0],
            ) as u32;
        }
        // _newselect(n, rfds, wfds, efds, timeout)
        142 => {
            registers[7] = crate::poll::select(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
                registers[0],
            ) as u32;
        }
        // rt_sigreturn — тот же кадр, что и старый sigreturn.
        173 => {
            let result = crate::signals::sigreturn(frame);
            if result < 0 {
                registers[7] = result as u32;
            }
        }
        // rt_sigaction(sig, act, oldact, sigsetsize)
        174 => {
            registers[7] = crate::signals::rt_sigaction(
                registers[4] as i32,
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // rt_sigprocmask(how, set, oldset, sigsetsize)
        175 => {
            registers[7] = crate::signals::rt_sigprocmask(
                registers[4] as i32,
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // rt_sigpending(set, sigsetsize)
        176 => {
            registers[7] = crate::signals::rt_sigpending(
                registers[4],
                registers[6],
            ) as u32;
        }
        // rt_sigsuspend(mask, sigsetsize)
        179 => {
            registers[7] = crate::signals::rt_sigsuspend(
                registers[4],
                registers[6],
            ) as u32;
        }
        // sigaltstack(ss, old_ss)
        186 => {
            registers[7] = crate::signals::sigaltstack(
                registers[4],
                registers[6],
            ) as u32;
        }
        // gettid
        224 => {
            registers[7] = crate::process::current_pid();
        }
        // set_tid_address(tidptr)
        258 => {
            registers[7] = crate::process::current_pid();
        }
        // tkill(tid, sig)
        238 => {
            let tid = registers[4] as i32;
            if tid != crate::process::current_pid() as i32 {
                registers[7] = (-crate::errno::ESRCH) as u32;
            } else {
                registers[7] = crate::signals::kill(
                    tid,
                    registers[6] as i32,
                ) as u32;
            }
        }
        // tgkill(tgid, tid, sig)
        270 => {
            let tgid = registers[4] as i32;
            let tid = registers[6] as i32;
            if tgid != crate::process::current_pid() as i32
                || tid != crate::process::current_pid() as i32
            {
                registers[7] = (-crate::errno::ESRCH) as u32;
            } else {
                registers[7] = crate::signals::kill(
                    tid,
                    registers[5] as i32,
                ) as u32;
            }
        }
        // futex / futex_time64
        240 | 422 => {
            registers[7] = crate::futex::futex(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
                registers[0],
                registers[2],
                number == 422,
            ) as u32;
        }
        // set_robust_list(head, len)
        311 => {
            registers[7] = 0;
        }
        // fcntl64(fd, cmd, arg)
        221 => {
            registers[7] = crate::sysfile::fcntl(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // dup3(oldfd, newfd, flags)
        330 => {
            registers[7] = crate::sysfile::dup3(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // pipe2(fds, flags)
        331 => {
            registers[7] = crate::sysfile::pipe2(
                registers[4],
                registers[6],
            ) as u32;
        }
        // clock_gettime / clock_gettime64
        265 => {
            registers[7] = crate::exec::clock_gettime(
                registers[4],
                registers[6],
            ) as u32;
        }
        403 => {
            registers[7] = crate::exec::clock_gettime64(
                registers[4],
                registers[6],
            ) as u32;
        }
        // clock_getres / clock_getres_time64
        266 => {
            registers[7] = crate::exec::clock_getres(
                registers[4],
                registers[6],
            ) as u32;
        }
        406 => {
            registers[7] = crate::exec::clock_getres64(
                registers[4],
                registers[6],
            ) as u32;
        }
        // clock_nanosleep / clock_nanosleep_time64
        267 => {
            registers[7] = crate::exec::clock_nanosleep(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        407 => {
            registers[7] = crate::exec::clock_nanosleep64(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // getrandom(buf, len, flags)
        355 => {
            registers[7] = crate::exec::getrandom_user(
                registers[4],
                registers[6],
                registers[5],
            ) as u32;
        }
        // prlimit64(pid, resource, new_limit, old_limit)
        340 => {
            registers[7] = crate::exec::prlimit64(
                registers[4],
                registers[6],
                registers[5],
                registers[1],
            ) as u32;
        }
        // getrlimit / ugetrlimit
        76 | 191 => {
            registers[7] = crate::exec::ugetrlimit(
                registers[4],
                registers[6],
            ) as u32;
        }
        // madvise(addr, len, advice): подсказки не требуются.
        219 => {
            registers[7] = 0;
        }
        _ => {
            registers[7] = u32::MAX;
        }
    }

    // Учитываем время работы системного вызова и возвращаемся к учёту
    // user-времени до доставки сигнала.
    crate::process::account_syscall_leave();

    // Доставка ожидающего сигнала на возврате в user mode. Для PID 1 и
    // legacy-режима функция ничего не делает.
    crate::signals::on_syscall_return(frame);

    // Восстанавливаем GS процесса, который покидает ядро: при кооперативном
    // переключении селектор мог принадлежать другому процессу.
    let restore_gs = crate::process::current_user_gs();
    unsafe {
        core::arch::asm!(
            "mov gs, {0:e}",
            in(reg) restore_gs,
            options(nomem, nostack, preserves_flags)
        );
    }
}

fn exception_name(vector: u32) -> &'static [u8] {
    match vector {
        0 => b"Divide Error",
        1 => b"Debug",
        2 => b"Non-Maskable Interrupt",
        3 => b"Breakpoint",
        4 => b"Overflow",
        5 => b"Bound Range Exceeded",
        6 => b"Invalid Opcode",
        7 => b"Device Not Available",
        8 => b"Double Fault",
        9 => b"Coprocessor Segment Overrun",
        10 => b"Invalid TSS",
        11 => b"Segment Not Present",
        12 => b"Stack-Segment Fault",
        13 => b"General Protection Fault",
        14 => b"Page Fault",
        16 => b"x87 Floating-Point Exception",
        17 => b"Alignment Check",
        18 => b"Machine Check",
        19 => b"SIMD Floating-Point Exception",
        20 => b"Virtualization Exception",
        21 => b"Control Protection Exception",
        29 => b"VMM Communication Exception",
        30 => b"Security Exception",
        _ => b"Reserved CPU Exception",
    }
}

fn print_hex(row: usize, col: usize, value: u32) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    for i in 0..8 {
        let shift = 28 - i * 4;
        let digit = HEX[((value >> shift) & 0xF) as usize];
        vga::print_at(row, col + i, &[digit]);
    }
}


#[unsafe(no_mangle)]
pub extern "C" fn idt_exception_handler(
    vector: u32,
    error: u32,
    eip: u32,
) -> ! {
    // Ошибку загруженной программы не показываем как панику ядра:
    // сообщаем и возвращаем управление оболочке.
    if crate::exec::active() {
        crate::exec::handle_exception(vector, error, eip);
    }

    vga::clear_screen();

    vga::print_at(0, 0, b"Perfix - CPU Exception");
    vga::print_at(2, 0, b"Exception:");
    vga::print_at(2, 11, exception_name(vector));

    vga::print_at(4, 0, b"Vector: 0x");
    print_hex(4, 10, vector);

    vga::print_at(5, 0, b"Error:  0x");
    print_hex(5, 10, error);

    vga::print_at(6, 0, b"EIP:    0x");
    print_hex(6, 10, eip);

    if vector == 14 {
        let cr2: u32;

        unsafe {
            asm!(
                "mov {0:e}, cr2",
                out(reg) cr2,
                options(nomem, nostack, preserves_flags)
            );
        }

        vga::print_at(7, 0, b"CR2:    0x");
        print_hex(7, 10, cr2);
    }

    vga::print_at(9, 0, b"System halted.");

    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}

pub fn test_divzero() -> ! {
    unsafe {
        asm!(
            "xor edx, edx",
            "mov eax, 1",
            "xor ecx, ecx",
            "div ecx",
            options(noreturn)
        );
    }
}