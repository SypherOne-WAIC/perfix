//! Низкоуровневые системные вызовы Perfix (`int 0x80`).
//!
//! Соглашение об именах и номерах совпадает с Linux i386.

use core::ffi::c_int;

/// `exit` / `exit_group`.
pub const SYS_EXIT: u32 = 1;
/// `read`.
pub const SYS_READ: u32 = 3;
/// `write`.
pub const SYS_WRITE: u32 = 4;
/// `open`.
pub const SYS_OPEN: u32 = 5;
/// `close`.
pub const SYS_CLOSE: u32 = 6;
/// `lseek`.
pub const SYS_LSEEK: u32 = 19;
/// `brk`.
pub const SYS_BRK: u32 = 45;
/// `gettimeofday` (в Perfix — монотонное время с момента загрузки).
pub const SYS_GETTIMEOFDAY: u32 = 78;
/// Графический вызов SDK PDesk.
pub const SYS_PDESK: u32 = 0x500;
/// Неблокирующий вывод PCM-звука.
pub const SYS_AUDIO: u32 = 0x501;

/// Универсальный вызов с тремя аргументами.
#[inline(always)]
pub unsafe fn syscall3(number: u32, a: u32, b: u32, c: u32) -> c_int {
    let result: c_int;

    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("eax") number as i32 => result,
            in("ebx") a,
            in("ecx") b,
            in("edx") c,
        );
    }

    result
}

/// Вызов без аргументов.
#[inline(always)]
pub unsafe fn syscall0(number: u32) -> c_int {
    unsafe { syscall3(number, 0, 0, 0) }
}

/// Вызов с одним аргументом.
#[inline(always)]
pub unsafe fn syscall1(number: u32, a: u32) -> c_int {
    unsafe { syscall3(number, a, 0, 0) }
}

/// Вызов с двумя аргументами.
#[inline(always)]
pub unsafe fn syscall2(number: u32, a: u32, b: u32) -> c_int {
    unsafe { syscall3(number, a, b, 0) }
}

/// `brk`: возвращает текущую границу кучи.
pub unsafe fn brk(address: usize) -> usize {
    unsafe { syscall1(SYS_BRK, address as u32) as usize }
}
