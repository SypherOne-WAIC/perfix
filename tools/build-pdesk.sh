#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка пользовательской графической оболочки /bin/pdesk (ring 3).
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd)"
BUILD="$ROOT/build"
BIN_DIR="$BUILD/bin"
PROGRAM="$BIN_DIR/pdesk.elf"
TARGET="$ROOT/kernel/i686-perfix.json"
LIBRARY="$ROOT/plibc/target/i686-perfix/release/libplibc.a"

mkdir -p "$BIN_DIR"

if [ "${SKIP_PLIBC:-0}" != "1" ]; then
    bash "$ROOT/tools/build-plibc.sh"
fi

echo "[1/2] Сборка libpdesk_user.a"
BUILD_OUTPUT="$(cargo +nightly build --release \
    -Z build-std=core \
    --target "$TARGET" \
    --manifest-path "$ROOT/userspace/pdesk/Cargo.toml" \
    --target-dir "$ROOT/build/pdesk-target" 2>&1)" || {
    printf '%s\n' "$BUILD_OUTPUT"
    cargo +nightly build --release \
        -Z build-std=core -Z json-target-spec \
        --target "$TARGET" \
        --manifest-path "$ROOT/userspace/pdesk/Cargo.toml" \
        --target-dir "$ROOT/build/pdesk-target"
}

RUSTLIB="$ROOT/build/pdesk-target/i686-perfix/release/libpdesk_user.a"
if [ ! -f "$RUSTLIB" ]; then
    echo "error: не найден $RUSTLIB" >&2
    exit 1
fi

echo "[2/2] Компоновка"
ld -m elf_i386 -static -e _start -u _start --allow-multiple-definition --start-group "$RUSTLIB" "$LIBRARY" --end-group -o "$PROGRAM"
echo "Готово: $PROGRAM"
