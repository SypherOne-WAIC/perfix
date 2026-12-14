#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Собирает GPT-диск с ESP и GRUB arm64-efi для Perfix aarch64.
#
# Модули берутся из /usr/lib/grub/arm64-efi (если установлены) или из
# build/grub-arm64/usr/lib/grub/arm64-efi (распакованный пакет ALARM
# grub-2:2.16-1-aarch64.pkg.tar.xz).
#
# Результат: build/perfix-aarch64-disk.img,
#            build/efi-aarch64/EFI/BOOT/BOOTAA64.EFI
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
BUILD="$ROOT/build"
ESP_DIR="$BUILD/efi-aarch64"

if [ ! -f "$BUILD/perfix-aarch64.img" ]; then
    bash tools/build-aarch64.sh
fi

MODULES=""
for candidate in /usr/lib/grub/arm64-efi "$BUILD/grub-arm64/usr/lib/grub/arm64-efi"; do
    if [ -f "$candidate/normal.mod" ]; then
        MODULES="$candidate"
        break
    fi
done

if [ -z "$MODULES" ]; then
    echo "error: нет модулей arm64-efi." >&2
    echo "Скачайте пакет ALARM:" >&2
    echo "  curl -L -o build/grub-arm64.pkg.tar.xz \\" >&2
    echo "    'http://mirror.archlinuxarm.org/aarch64/core/grub-2:2.16-1-aarch64.pkg.tar.xz'" >&2
    echo "  mkdir -p build/grub-arm64" >&2
    echo "  tar -xf build/grub-arm64.pkg.tar.xz -C build/grub-arm64" >&2
    exit 1
fi

rm -rf "$ESP_DIR"
mkdir -p "$ESP_DIR/EFI/BOOT" "$ESP_DIR/boot/grub"

grub-mkimage -O arm64-efi -d "$MODULES" -p /boot/grub \
    -o "$ESP_DIR/EFI/BOOT/BOOTAA64.EFI" \
    normal linux efi_gop search part_gpt part_msdos fat ext2 serial

cp "$BUILD/perfix-aarch64.img" "$ESP_DIR/boot/perfix-aarch64.img"

cat > "$ESP_DIR/boot/grub/grub.cfg" <<'CFG'
set timeout=0
set default=0

menuentry "Perfix aarch64" {
    linux /boot/perfix-aarch64.img
}
CFG

truncate -s 32M "$BUILD/esp-aarch64.img"
mkfs.vfat -F 16 -n PERFIX "$BUILD/esp-aarch64.img" >/dev/null
mcopy -s -i "$BUILD/esp-aarch64.img" "$ESP_DIR/EFI" ::/
mcopy -s -i "$BUILD/esp-aarch64.img" "$ESP_DIR/boot" ::/

truncate -s 64M "$BUILD/perfix-aarch64-disk.img"
printf 'label: gpt\nstart=2048, size=65536, type=U\n' |
    sfdisk -q "$BUILD/perfix-aarch64-disk.img" >/dev/null
dd if="$BUILD/esp-aarch64.img" of="$BUILD/perfix-aarch64-disk.img" \
    bs=1M seek=1 conv=notrunc status=none

echo "Готово: $BUILD/perfix-aarch64-disk.img"
echo "Запуск:"
echo "  qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 512M \\"
echo "    -bios /usr/share/edk2/aarch64/QEMU_EFI.fd \\"
echo "    -drive file=$BUILD/perfix-aarch64-disk.img,format=raw,if=none,id=hd0 \\"
echo "    -device virtio-blk-pci,drive=hd0 -nographic"
