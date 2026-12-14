// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! SATA/AHCI: используется модулем `block` из 32-битного ядра.

#[path = "../../../../../kernel/src/drivers/sata/ahci.rs"]
pub mod ahci;

pub use ahci::SataError;
