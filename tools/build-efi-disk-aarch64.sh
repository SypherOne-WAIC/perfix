#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# GPT+ESP диск с EFI-стабом Perfix (aarch64), без GRUB.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
BUILD="$ROOT/build"

bash tools/build-efi-aarch64.sh
bash tools/build-aarch64.sh

rm -rf "$BUILD/esp-efi"
mkdir -p "$BUILD/esp-efi/EFI/BOOT"
cp "$BUILD/bootaa64.efi" "$BUILD/esp-efi/EFI/BOOT/BOOTAA64.EFI"
cp "$BUILD/perfix-aarch64.img" "$BUILD/esp-efi/PERFIX.IMG"

truncate -s 32M "$BUILD/esp-efi.img"
mkfs.vfat -F 16 -n PERFIX "$BUILD/esp-efi.img" >/dev/null
mcopy -s -i "$BUILD/esp-efi.img" "$BUILD/esp-efi/EFI" "$BUILD/esp-efi/PERFIX.IMG" ::/

truncate -s 64M "$BUILD/perfix-aarch64-efi-disk.img"
printf 'label: gpt\nstart=2048, size=65536, type=U\n' |
    sfdisk -q "$BUILD/perfix-aarch64-efi-disk.img" >/dev/null
dd if="$BUILD/esp-efi.img" of="$BUILD/perfix-aarch64-efi-disk.img" \
    bs=1M seek=1 conv=notrunc status=none

echo "Готово: $BUILD/perfix-aarch64-efi-disk.img"
echo "  qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 512M \\"
echo "    -bios /usr/share/edk2/aarch64/QEMU_EFI.fd \\"
echo "    -drive file=$BUILD/perfix-aarch64-efi-disk.img,format=raw,if=none,id=hd0 \\"
echo "    -device virtio-blk-pci,drive=hd0 -nographic"
