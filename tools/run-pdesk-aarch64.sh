#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Интерактивный запуск PDesk на aarch64 с интернетом (QEMU user networking).
set -euo pipefail

cd "$(dirname "$0")/.."

[ -f build/perfix-aarch64.img ] || bash tools/build-aarch64.sh
[ -f build/ext4-a64.img ] || {
    echo "нет build/ext4-a64.img" >&2
    exit 1
}

exec qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 256M \
    -kernel build/perfix-aarch64.img \
    -device ramfb \
    -device virtio-keyboard-device \
    -device virtio-tablet-device \
    -drive if=none,id=d0,file=build/ext4-a64.img,format=raw \
    -device virtio-blk-device,drive=d0 \
    -netdev user,id=n0 \
    -device virtio-net-device,netdev=n0 \
    -display gtk -serial mon:stdio
