// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Сборка компактного MP3-декодера minimp3 (public domain) для pdesk.
//!
//! Rust-цель `i686-perfix` не имеет libc, поэтому C-файл собирается в
//! freestanding-режиме. Нужен только 32-битный gcc (`-m32`); готовый
//! объектный файл линкуется в ядро вместе с pdesk.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=c/mp3.c");
    println!("cargo:rerun-if-changed=c/minimp3.h");
    println!("cargo:rerun-if-changed=c/include/stdint.h");
    println!("cargo:rerun-if-changed=c/include/stddef.h");
    println!("cargo:rerun-if-changed=c/include/stdlib.h");
    println!("cargo:rerun-if-changed=c/include/string.h");
    println!("cargo:rerun-if-env-changed=CC");

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let object = out.join("minimp3.o");
    let archive = out.join("libminimp3.a");
    let compiler = env::var("CC").unwrap_or_else(|_| "gcc".to_string());
    let target = env::var("TARGET").unwrap_or_default();

    // amd64-порт собирает тот же C-файл под x86-64. ABI x86-64 требует
    // SSE для возврата float, поэтому SSE2 включён, а ядро настраивает
    // CR4.OSFXSR перед вызовом kernel_main.
    let compiler = if target.starts_with("aarch64") {
        "aarch64-linux-gnu-gcc".to_string()
    } else {
        compiler
    };

    let mut flags: Vec<&str> = if target.starts_with("aarch64") {
        vec![
            "-O2",
            "-ffreestanding",
            "-fno-builtin",
            "-fno-stack-protector",
            "-fno-pic",
            "-fno-pie",
            "-fno-tree-loop-distribute-patterns",
            "-fno-asynchronous-unwind-tables",
            "-fno-unwind-tables",
        ]
    } else if target.starts_with("x86_64") {
        vec![
            "-m64",
            "-march=x86-64",
            "-O2",
            "-ffreestanding",
            "-fno-builtin",
            "-fno-stack-protector",
            "-fno-pic",
            "-fno-pie",
            "-fno-tree-loop-distribute-patterns",
            "-fno-asynchronous-unwind-tables",
            "-fno-unwind-tables",
            // amd64 гарантирует SSE2; ядро включает OSFXSR при загрузке.
            "-msse2",
            "-mno-red-zone",
            "-mcmodel=kernel",
        ]
    } else {
        vec![
            "-m32",
            "-march=i686",
            "-O2",
            "-ffreestanding",
            "-fno-builtin",
            "-fno-stack-protector",
            "-fno-pic",
            "-fno-pie",
            "-fno-tree-loop-distribute-patterns",
            "-fno-asynchronous-unwind-tables",
            "-fno-unwind-tables",
            "-mno-sse",
            "-mno-mmx",
        ]
    };

    flags.extend_from_slice(&[
        "-I",
        "c/include",
        "-I",
        "c",
        "-c",
        "c/mp3.c",
        "-o",
    ]);

    let status = Command::new(&compiler)
        .args(&flags)
        .arg(object.to_str().expect("utf-8 OUT_DIR"))
        .status()
        .unwrap_or_else(|error| panic!("failed to run {compiler}: {error}"));

    if !status.success() {
        panic!("{compiler} failed to compile c/mp3.c");
    }

    let _ = std::fs::remove_file(&archive);
    let status = Command::new("ar")
        .arg("crs")
        .arg(&archive)
        .arg(&object)
        .status()
        .unwrap_or_else(|error| panic!("failed to run ar: {error}"));

    if !status.success() {
        panic!("ar failed to create libminimp3.a");
    }

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=minimp3");
}
