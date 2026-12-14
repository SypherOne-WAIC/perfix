#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка plibc и тестовой C-программы под aarch64.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
TARGET="aarch64-unknown-none"
LIBRARY="$ROOT/plibc/target/$TARGET/release/libplibc.a"
CSRC_BUILD="$ROOT/build/plibc-csrc-aarch64"
OBJECT="$ROOT/build/plibc_test_aarch64.o"
PROGRAM="$ROOT/build/plibc_test_aarch64.elf"

echo "[1/4] Rust libplibc.a (aarch64)"
CARGO_HOME="$ROOT/build/cargo-home" cargo +nightly build --release -Z build-std=core \
    --target "$TARGET" --manifest-path "$ROOT/plibc/Cargo.toml"

echo "[2/4] C-часть libplibc.a"
mkdir -p "$CSRC_BUILD"
C_OBJECTS=()

for source in "$ROOT/plibc/csrc"/*.c; do
    object="$CSRC_BUILD/$(basename "${source%.c}").o"
    aarch64-linux-gnu-gcc -ffreestanding -fno-builtin -fno-stack-protector \
        -fno-pic -fno-pie -fno-common -Os -std=gnu99 \
        -I"$ROOT/plibc/include" -c "$source" -o "$object"
    C_OBJECTS+=("$object")
done

ar rcs "$LIBRARY" "${C_OBJECTS[@]}"

echo "[3/4] Компиляция C-теста"
aarch64-linux-gnu-gcc -ffreestanding -fno-builtin -fno-stack-protector \
    -fno-pic -fno-pie -nostdlib -I"$ROOT/plibc/include" \
    -c "$ROOT/plibc/tests/plibc_test_amd64.c" -o "$OBJECT"

echo "[4/4] Компоновка на 0x44000000"
aarch64-linux-gnu-ld -static -e _start -u _start -Ttext=0x44000000 \
    "$OBJECT" "$LIBRARY" -o "$PROGRAM"
aarch64-linux-gnu-strip "$PROGRAM"

echo "Готово: $PROGRAM"
