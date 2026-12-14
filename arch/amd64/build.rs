// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

//! Генерация тела сетевого модуля из 32-битного ядра.
//!
//! `kernel/src/net.rs` нельзя подключить напрямую: его подмодули
//! (`dhcp`, `dns`, `sntp`, `tcp`, `udp`) компилятор ищет относительно
//! самого файла. Поэтому здесь убираются объявления этих модулей и
//! внутренние doc-комментарии, а сами модули объявляются в `src/net.rs`
//! с явными `#[path]`. Исходник остаётся единственным источником кода.

use std::env;
use std::fs;
use std::path::Path;

fn main() {
    let manifest = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let source = Path::new(&manifest).join("../../kernel/src/net.rs");

    println!("cargo:rerun-if-changed={}", source.display());

    let text = fs::read_to_string(&source).expect("read kernel/src/net.rs");
    let mut body = String::new();

    for line in text.lines() {
        let trimmed = line.trim_start();

        if trimmed.starts_with("//!") {
            continue;
        }

        let is_submodule = ["dhcp", "dns", "sntp", "tcp", "udp"].iter().any(|name| {
            trimmed == format!("mod {name};")
                || trimmed == format!("pub mod {name};")
                || trimmed == format!("pub(crate) mod {name};")
        });

        if is_submodule {
            continue;
        }

        body.push_str(line);
        body.push('\n');
    }

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    fs::write(Path::new(&out_dir).join("net_body.rs"), body).expect("write net_body.rs");
}
