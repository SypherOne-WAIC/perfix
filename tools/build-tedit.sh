#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка полноэкранного редактора /bin/tedit для ring 3.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd)"
BUILD="$ROOT/build"
BIN_DIR="$BUILD/bin"
OBJECT="$BUILD/tedit.o"
PROGRAM="$BIN_DIR/tedit.elf"
LIBRARY="$ROOT/plibc/target/i686-perfix/release/libplibc.a"
mkdir -p "$BIN_DIR"
if [ "${SKIP_PLIBC:-0}" != "1" ]; then
    bash "$ROOT/tools/build-plibc.sh"
fi
echo "[1/2] Компиляция userspace/tedit/tedit.c"
gcc -m32 -ffreestanding -fno-builtin -fno-stack-protector -fno-pic \
    -nostdlib -Wall -Wextra -I"$ROOT/plibc/include" \
    -c "$ROOT/userspace/tedit/tedit.c" -o "$OBJECT"
echo "[2/2] Компоновка"
ld -m elf_i386 -static -e _start "$OBJECT" "$LIBRARY" -o "$PROGRAM"
echo "Готово: $PROGRAM"
