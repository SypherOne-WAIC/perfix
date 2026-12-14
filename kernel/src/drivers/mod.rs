// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Драйверы устройств.
//!
//! Драйверы разложены по подкаталогам: сетевые — в `net`, остальные
//! появятся рядом по мере добавления.

pub mod audio;
pub mod net;
pub mod sata;
pub mod usb;
