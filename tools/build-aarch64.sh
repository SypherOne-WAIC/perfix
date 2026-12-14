#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка минимального aarch64-ядра Perfix.
#
# Результат: build/perfix-aarch64.elf, запуск:
#   qemu-system-aarch64 -M virt -cpu cortex-a57 -m 256M \
#       -kernel build/perfix-aarch64.elf -nographic
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
ARCH_DIR="$ROOT/arch/aarch64"
BUILD_DIR="$ROOT/build"
TARGET="aarch64-unknown-none"
TARGET_DIR="$ARCH_DIR/target"
ELF="$TARGET_DIR/$TARGET/release/perfix-aarch64"

for tool in cargo rustc; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "error: не найден '$tool'" >&2
        exit 1
    }
done

if ! rustup component list --toolchain nightly --installed 2>/dev/null | grep -q '^rust-src'; then
    echo "error: нет компонента rust-src" >&2
    exit 1
fi

mkdir -p "$BUILD_DIR"

if [ ! -f "$ROOT/build/bootaa64.efi" ]; then
    bash tools/build-efi-aarch64.sh
fi

echo "[1/2] Сборка aarch64-ядра"
export RUSTFLAGS="-C relocation-model=static \
-C link-arg=-T$ARCH_DIR/linker.ld \
-C link-arg=-static \
-C link-arg=--no-pie"

cargo +nightly build --release \
    --manifest-path "$ARCH_DIR/Cargo.toml" \
    --target "$TARGET" \
    -Z build-std=core

echo "[2/2] Копирование"
cp "$ELF" "$BUILD_DIR/perfix-aarch64.elf"

# Плоский Linux arm64 Image: QEMU -kernel грузит его по text_offset и
# передаёт DTB в x0 (для ELF DTB не передаётся).
python3 - "$ELF" "$BUILD_DIR/perfix-aarch64.img" <<'PY'
import struct, sys

source, target = sys.argv[1], sys.argv[2]
data = open(source, "rb").read()

assert data[:4] == b"\x7fELF" and data[4] == 2, "not an ELF64"
phoff = struct.unpack_from("<Q", data, 0x20)[0]
phentsize = struct.unpack_from("<H", data, 0x36)[0]
phnum = struct.unpack_from("<H", data, 0x38)[0]

segments = []
base = None

for index in range(phnum):
    offset = phoff + index * phentsize
    p_type, p_flags, p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, _ = struct.unpack_from(
        "<IIQQQQQQ", data, offset
    )
    if p_type != 1:
        continue
    segments.append((p_offset, p_vaddr, p_filesz, p_memsz))
    base = p_vaddr if base is None else min(base, p_vaddr)

assert base is not None, "no loadable segments"

end = max(vaddr + memsz for _, vaddr, _, memsz in segments)
image = bytearray(end - base)

for offset, vaddr, filesz, memsz in segments:
    start = vaddr - base
    image[start:start + filesz] = data[offset:offset + filesz]

open(target, "wb").write(image)
print(f"Image: {len(image)} байт, база 0x{base:x}")
PY

echo "Готово: $BUILD_DIR/perfix-aarch64.elf, $BUILD_DIR/perfix-aarch64.img"
