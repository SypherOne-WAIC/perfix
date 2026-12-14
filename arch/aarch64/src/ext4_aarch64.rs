// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! ext4-драйвер и mkfs, переиспользуемые из 32-битного ядра.
//!
//! `fs.rs` и `mkfs.rs` лежат рядом в kernel/src/fs/ext4, поэтому их
//! относительные `super::fs` работают при подключении через этот файл.

#[path = "../../../kernel/src/fs/ext4/fs.rs"]
pub mod fs;

#[path = "../../../kernel/src/fs/ext4/mkfs.rs"]
pub mod mkfs;

pub use fs::*;
pub use mkfs::format as format_ext4;
