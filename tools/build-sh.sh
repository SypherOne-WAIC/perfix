#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка пользовательской оболочки /bin/sh для ring 3.
#
# Запуск (из любого каталога):
#     bash tools/build-sh.sh
#
# Результат:
#     build/bin/sh.elf
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

BUILD="$ROOT/build"
BIN_DIR="$BUILD/bin"
OBJECT="$BUILD/sh.o"
PROGRAM="$BIN_DIR/sh.elf"
LIBRARY="$ROOT/plibc/target/i686-perfix/release/libplibc.a"

mkdir -p "$BIN_DIR"

if ! command -v gcc >/dev/null 2>&1 || ! command -v ld >/dev/null 2>&1; then
    echo "error: нужны gcc и ld с поддержкой i386" >&2
    exit 1
fi

if [ "${SKIP_PLIBC:-0}" != "1" ]; then
    bash "$ROOT/tools/build-plibc.sh"
fi

echo "[1/2] Компиляция userspace/sh/sh.c"
gcc -m32 -ffreestanding -fno-builtin -fno-stack-protector -fno-pic \
    -nostdlib -Wall -Wextra -I"$ROOT/plibc/include" \
    -c "$ROOT/userspace/sh/sh.c" -o "$OBJECT"

echo "[2/2] Компоновка"
ld -m elf_i386 -static -e _start "$OBJECT" "$LIBRARY" -o "$PROGRAM"

echo "Готово: $PROGRAM"
