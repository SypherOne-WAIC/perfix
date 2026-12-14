#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка plibc под x86-64 и тестовой C-программы.
#
# Запуск: bash tools/build-plibc-amd64.sh
# Результат:
#   plibc/target/x86_64-unknown-none/release/libplibc.a
#   build/plibc_test_amd64.elf
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

TARGET="x86_64-unknown-none"
LIBRARY="$ROOT/plibc/target/$TARGET/release/libplibc.a"
CSRC="$ROOT/plibc/csrc"
CSRC_BUILD="$ROOT/build/plibc-csrc-amd64"
OBJECT="$ROOT/build/plibc_test_amd64.o"
PROGRAM="$ROOT/build/plibc_test_amd64.elf"

echo "[1/4] Rust-часть libplibc.a (x86_64)"
cargo +nightly build --release -Z build-std=core \
    --target "$TARGET" \
    --manifest-path "$ROOT/plibc/Cargo.toml"

echo "[2/4] C-часть libplibc.a (printf, malloc, числа)"
mkdir -p "$CSRC_BUILD"
C_OBJECTS=()

for source in "$CSRC"/*.c; do
    [ -e "$source" ] || continue
    object="$CSRC_BUILD/$(basename "${source%.c}").o"
    gcc -m64 -ffreestanding -fno-builtin -fno-stack-protector \
        -fno-pic -fno-pie -fno-common -Os -std=gnu99 \
        -I"$ROOT/plibc/include" -c "$source" -o "$object"
    C_OBJECTS+=("$object")
done

# setjmp.S пока 32-битный; на amd64 он не нужен для printf/malloc.
ar rcs "$LIBRARY" "${C_OBJECTS[@]}"

echo "[3/4] Компиляция C-теста"
gcc -m64 -ffreestanding -fno-builtin -fno-stack-protector -fno-pic \
    -fno-pie -nostdlib -I"$ROOT/plibc/include" \
    -c "$ROOT/plibc/tests/plibc_test_amd64.c" -o "$OBJECT"

echo "[4/4] Компоновка на 0x1000000"
ld -m elf_x86_64 -static -e _start -u _start -Ttext=0x1000000 \
    "$OBJECT" "$LIBRARY" -o "$PROGRAM"

echo "Готово: $PROGRAM"
