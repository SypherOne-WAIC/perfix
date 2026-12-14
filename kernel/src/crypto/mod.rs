// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Криптографические примитивы для TLS 1.3 (no_std, без аллокатора).
//!
//! Каждый модуль проверяется тест-векторами на хосте:
//! `cargo run --manifest-path tools/crypto-check/Cargo.toml`.

pub mod aes;
pub mod bignum;
pub mod gcm;
pub mod p256;
pub mod p384;
pub mod rsa;
pub mod sha256;
pub mod sha384;
pub mod x25519;

pub use gcm::Aes128Gcm;
pub use sha256::{hkdf_expand_label, hkdf_extract, hmac_sha256, sha256, Sha256};
pub use x25519::x25519;
