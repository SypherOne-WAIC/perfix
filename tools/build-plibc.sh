#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка plibc и тестовой C-программы.
#
# Запуск (из любого каталога):
#     bash tools/build-plibc.sh
#
# Результат:
#     plibc/target/i686-perfix/release/libplibc.a
#     build/plibc_test.elf
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

LIBRARY="$ROOT/plibc/target/i686-perfix/release/libplibc.a"
OBJECT="$ROOT/build/plibc_test.o"
PROGRAM="$ROOT/build/plibc_test.elf"

mkdir -p "$ROOT/build"

if ! rustc +nightly --version >/dev/null 2>&1; then
    echo "error: нет toolchain nightly" >&2
    exit 1
fi

if ! command -v gcc >/dev/null 2>&1 || ! command -v ld >/dev/null 2>&1; then
    echo "error: нужны gcc и ld с поддержкой i386" >&2
    exit 1
fi

echo "[1/4] Сборка libplibc.a"
cargo +nightly build --release -Z build-std=core -Z json-target-spec \
    --target "$ROOT/kernel/i686-perfix.json" \
    --manifest-path "$ROOT/plibc/Cargo.toml"

echo "[2/4] C-часть libplibc"
bash "$ROOT/tools/build-plibc-csrc.sh"

echo "[3/4] Компиляция тестовой программы"
gcc -m32 -ffreestanding -fno-builtin -fno-stack-protector -fno-pic \
    -nostdlib -I"$ROOT/plibc/include" \
    -c "$ROOT/plibc/tests/plibc_test.c" -o "$OBJECT"

echo "[4/4] Компоновка"
ld -m elf_i386 -static -e _start "$OBJECT" "$LIBRARY" -o "$PROGRAM"

echo "Готово: $PROGRAM"
