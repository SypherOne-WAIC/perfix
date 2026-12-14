#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка EFI-стаба Perfix для aarch64 (aarch64-unknown-uefi).
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
export CARGO_HOME="$ROOT/build/cargo-home"
ARCH_DIR="$ROOT/arch/aarch64-efi"
TARGET="aarch64-unknown-uefi"
ELF="$ARCH_DIR/target/$TARGET/release/perfix-aarch64-efi.efi"

# DTB для встроенного ядра (QEMU virt, 256 МиБ).
if command -v qemu-system-aarch64 >/dev/null 2>&1; then
    qemu-system-aarch64 -M virt,gic-version=3,dumpdtb="$ROOT/build/virt-a64.dtb" \
        -m 256M -display none 2>/dev/null || true
fi

cargo +nightly build --release \
    --manifest-path "$ARCH_DIR/Cargo.toml" \
    --target "$TARGET" \
    -Z build-std=core

mkdir -p build
cp "$ELF" build/bootaa64.efi
echo "Готово: build/bootaa64.efi ($(stat -c%s build/bootaa64.efi) байт)"
