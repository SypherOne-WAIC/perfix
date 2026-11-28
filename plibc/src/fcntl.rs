//! `open` и флаги `fcntl.h`.

use core::ffi::{c_char, c_int};

use crate::errno::{fail, EBADF, EIO};
use crate::syscall::{syscall3, SYS_OPEN};

pub const O_RDONLY: c_int = 0o0;
pub const O_WRONLY: c_int = 0o1;
pub const O_RDWR: c_int = 0o2;
pub const O_CREAT: c_int = 0o100;
pub const O_EXCL: c_int = 0o200;
pub const O_TRUNC: c_int = 0o1000;
pub const O_APPEND: c_int = 0o2000;

/// Открывает файл по пути.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn open(
    path: *const c_char,
    flags: c_int,
    _mode: ...,
) -> c_int {
    let result = unsafe {
        syscall3(SYS_OPEN, path as u32, flags as u32, 0)
    };

    if result < 0 {
        return fail(if path.is_null() { EBADF } else { EIO });
    }

    result
}
