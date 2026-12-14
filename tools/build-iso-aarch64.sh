#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# UEFI-ISO для aarch64: El Torito с ESP (BOOTAA64.EFI + PERFIX.IMG).
set -euo pipefail

cd "$(dirname "$0")/.."
BUILD="$(pwd)/build"

bash tools/build-efi-aarch64.sh
bash tools/build-aarch64.sh

rm -rf "$BUILD/esp-iso"
mkdir -p "$BUILD/esp-iso/EFI/BOOT"
cp "$BUILD/bootaa64.efi" "$BUILD/esp-iso/EFI/BOOT/BOOTAA64.EFI"
cp "$BUILD/perfix-aarch64.img" "$BUILD/esp-iso/PERFIX.IMG"

rm -f "$BUILD/efiboot.img"
truncate -s 32M "$BUILD/efiboot.img"
mkfs.vfat -F 16 -n PERFIX "$BUILD/efiboot.img" >/dev/null
mcopy -s -i "$BUILD/efiboot.img" "$BUILD/esp-iso/EFI" "$BUILD/esp-iso/PERFIX.IMG" ::/

rm -rf "$BUILD/iso-root"
mkdir -p "$BUILD/iso-root"
cp "$BUILD/efiboot.img" "$BUILD/iso-root/efiboot.img"

xorriso -as mkisofs \
    -R -J -V PERFIX \
    -e efiboot.img -no-emul-boot \
    -isohybrid-gpt-basdat \
    -o "$BUILD/perfix-aarch64.iso" \
    "$BUILD/iso-root" >/dev/null

echo "Готово: $BUILD/perfix-aarch64.iso"
echo "  qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 256M \\"
echo "    -bios /usr/share/edk2/aarch64/QEMU_EFI.fd \\"
echo "    -cdrom $BUILD/perfix-aarch64.iso -display none -serial mon:stdio"
