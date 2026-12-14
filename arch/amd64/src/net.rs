// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Сетевой стек 32-битного ядра.
//!
//! Тело модуля генерируется `build.rs` из `kernel/src/net.rs` (без
//! объявлений подмодулей и doc-комментариев), а подмодули объявляются
//! здесь с явными путями — так код остаётся единым для i386 и amd64.

#[path = "../../../kernel/src/net/dhcp.rs"]
pub(crate) mod dhcp;
#[path = "../../../kernel/src/net/dns.rs"]
pub(crate) mod dns;
#[path = "../../../kernel/src/net/sntp.rs"]
pub(crate) mod sntp;
#[path = "../../../kernel/src/net/tcp.rs"]
pub(crate) mod tcp;
#[path = "../../../kernel/src/net/udp.rs"]
pub(crate) mod udp;

include!(concat!(env!("OUT_DIR"), "/net_body.rs"));
