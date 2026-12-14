#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Добавляет C-часть в libplibc.a и собирает crt-объекты.
#
# Вызывается после `cargo build`, потому что cargo каждый раз заново
# создаёт staticlib и теряет объекты, добавленные через ar.
#
# Запуск (из любого каталога):
#     bash tools/build-plibc-csrc.sh
#
# Результат:
#     plibc/target/i686-perfix/release/libplibc.a
#     build/plibc-csrc/*.o
#     build/plibc-crt/*.o
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

LIBRARY="$ROOT/plibc/target/i686-perfix/release/libplibc.a"
CSRC_DIR="$ROOT/plibc/csrc"
CSRC_BUILD="$ROOT/build/plibc-csrc"
CRT_DIR="$ROOT/plibc/crt"
CRT_BUILD="$ROOT/build/plibc-crt"

if [ ! -f "$LIBRARY" ]; then
    echo "error: сначала соберите libplibc.a (cargo build)" >&2
    exit 1
fi

mkdir -p "$CSRC_BUILD" "$CRT_BUILD"

echo "[plibc] C-часть: stdio, setjmp, числа"
C_OBJECTS=()

for source in "$CSRC_DIR"/*.c; do
    [ -e "$source" ] || continue
    object="$CSRC_BUILD/$(basename "${source%.c}").o"
    gcc -m32 -ffreestanding -fno-builtin -fno-stack-protector \
        -fno-pic -fno-pie -fno-common -Os -std=gnu99 \
        -I"$ROOT/plibc/include" -c "$source" -o "$object"
    C_OBJECTS+=("$object")
done

for source in "$CSRC_DIR"/*.S; do
    [ -e "$source" ] || continue
    object="$CSRC_BUILD/$(basename "${source%.S}").o"
    gcc -m32 -ffreestanding -fno-pic -c "$source" -o "$object"
    C_OBJECTS+=("$object")
done

if [ "${#C_OBJECTS[@]}" -gt 0 ]; then
    ar rcs "$LIBRARY" "${C_OBJECTS[@]}"
fi

echo "[plibc] crt-объекты для статической компоновки"
for source in "$CRT_DIR"/*.S; do
    [ -e "$source" ] || continue
    object="$CRT_BUILD/$(basename "${source%.S}").o"
    gcc -m32 -ffreestanding -fno-pic -c "$source" -o "$object"
done
