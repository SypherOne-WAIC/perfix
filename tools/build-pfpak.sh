#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка пользовательского пакетного менеджера /bin/pfpak (ring 3).
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd)"
BUILD="$ROOT/build"
BIN_DIR="$BUILD/bin"
PROGRAM="$BIN_DIR/pfpak.elf"
TARGET="$ROOT/kernel/i686-perfix.json"
LIBRARY="$ROOT/plibc/target/i686-perfix/release/libplibc.a"

mkdir -p "$BIN_DIR"

if [ "${SKIP_PLIBC:-0}" != "1" ]; then
    bash "$ROOT/tools/build-plibc.sh"
fi

echo "[1/2] Сборка libpfpak.a"
BUILD_OUTPUT="$(cargo +nightly build --release \
    -Z build-std=core \
    --target "$TARGET" \
    --manifest-path "$ROOT/userspace/pfpak/Cargo.toml" \
    --target-dir "$ROOT/build/pfpak-target" 2>&1)" || {
    printf '%s\n' "$BUILD_OUTPUT"
    # Некоторые версии cargo требуют явный json target spec.
    cargo +nightly build --release \
        -Z build-std=core -Z json-target-spec \
        --target "$TARGET" \
        --manifest-path "$ROOT/userspace/pfpak/Cargo.toml" \
        --target-dir "$ROOT/build/pfpak-target"
}

RUSTLIB="$ROOT/build/pfpak-target/i686-perfix/release/libpfpak.a"
if [ ! -f "$RUSTLIB" ]; then
    echo "error: не найден $RUSTLIB" >&2
    exit 1
fi

echo "[2/2] Компоновка"
ld -m elf_i386 -static -e _start -u _start --allow-multiple-definition --start-group "$RUSTLIB" "$LIBRARY" --end-group -o "$PROGRAM"
echo "Готово: $PROGRAM"
