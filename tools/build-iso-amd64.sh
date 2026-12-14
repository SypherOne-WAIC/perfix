#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка загрузочного ISO 64-битного порта Perfix (amd64).
#
# Запуск (из любого каталога):
#     bash tools/build-iso-amd64.sh
#
# Результат: build/perfix-min-amd64.iso. 32-битный build/perfix-min.iso
# этим скриптом не затрагивается.
#
# Требования: rustup nightly + rust-src, nasm, GNU binutils,
# grub-mkrescue, xorriso. Целевая тройка x86_64-unknown-none встроена
# в rustc, поэтому отдельный json-таргет не нужен.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

ARCH_DIR="$ROOT/arch/amd64"
BUILD_DIR="$ROOT/build"
TARGET="x86_64-unknown-none"
TARGET_DIR="$ARCH_DIR/target"
ELF="$TARGET_DIR/$TARGET/release/perfix-amd64"
BOOT_OBJ="$TARGET_DIR/boot64.o"
ISR_OBJ="$TARGET_DIR/isr64.o"
EXEC_OBJ="$TARGET_DIR/exec64.o"
COMPAT_OBJ="$TARGET_DIR/compat32.o"
ISO="$BUILD_DIR/perfix-min-amd64.iso"
GRUB_DIR="/usr/lib/grub/i386-pc"

for tool in nasm cargo rustc grub-mkrescue xorriso strip; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "error: не найден '$tool'" >&2
        exit 1
    fi
done

if ! rustc +nightly --version >/dev/null 2>&1; then
    echo "error: нет toolchain nightly (rustup toolchain install nightly)" >&2
    exit 1
fi

if ! rustup component list --toolchain nightly --installed 2>/dev/null | grep -q '^rust-src'; then
    echo "error: нет компонента rust-src (rustup component add rust-src --toolchain nightly)" >&2
    exit 1
fi

mkdir -p "$TARGET_DIR" "$BUILD_DIR/iso-amd64/boot/grub"

echo "[1/5] Объектные файлы загрузчика и обработчиков исключений"
nasm -f elf64 "$ARCH_DIR/boot/boot64.asm" -o "$BOOT_OBJ"
nasm -f elf64 "$ARCH_DIR/boot/isr64.asm" -o "$ISR_OBJ"
nasm -f elf64 "$ARCH_DIR/boot/exec64.asm" -o "$EXEC_OBJ"
nasm -f elf64 "$ARCH_DIR/boot/compat32.asm" -o "$COMPAT_OBJ"

echo "[2/5] Сборка 64-битного ядра"
# Отдельная GDT и таблицы страниц живут в boot64.o; линкер получает их
# первым аргументом. -static/--no-pie нужны, чтобы получился ET_EXEC:
# Multiboot 2 не грузит PIE-образы.
export RUSTFLAGS="-C relocation-model=static \
-C link-arg=-T$ARCH_DIR/linker.ld \
-C link-arg=$BOOT_OBJ \
-C link-arg=$ISR_OBJ \
-C link-arg=$EXEC_OBJ \
-C link-arg=$COMPAT_OBJ \
-C link-arg=-static \
-C link-arg=--no-pie"

# Как и в 32-битной сборке: часть nightly-версий cargo не принимает
# -Z json-target-spec, но здесь цель встроенная, флаг не нужен вовсе.
cargo +nightly build --release \
    --manifest-path "$ARCH_DIR/Cargo.toml" \
    --target "$TARGET" \
    -Z build-std=core

if [ ! -f "$ELF" ]; then
    echo "error: не найден $ELF" >&2
    exit 1
fi

echo "[3/5] Подготовка каталога ISO"
cp "$ELF" "$BUILD_DIR/iso-amd64/boot/perfix.elf"
strip "$BUILD_DIR/iso-amd64/boot/perfix.elf"

# Загрузчик установленной системы: boot.img (MBR) и core.img (LBA 1).
# Установщик получает их как Multiboot2-модули и пишет на диск.
cp "$GRUB_DIR/boot.img" "$BUILD_DIR/iso-amd64/boot/boot.img"

cat > "$BUILD_DIR/early-amd64.cfg" <<'EOF'
search --no-floppy --file --set=root /perfix.elf
configfile /boot/grub/grub.cfg
multiboot2 /perfix.elf
set gfxpayload=1024x768x32,1024x768x24,800x600x32
boot
EOF

grub-mkimage \
    -O i386-pc \
    -o "$BUILD_DIR/iso-amd64/boot/core.img" \
    -p '(hd0)/' \
    -c "$BUILD_DIR/early-amd64.cfg" \
    biosdisk part_msdos part_gpt ext2 search search_fs_file \
    search_fs_uuid multiboot2 normal configfile echo test boot all_video

echo "[4/5] Конфигурация GRUB"
cat > "$BUILD_DIR/iso-amd64/boot/grub/grub.cfg" <<'EOF'
set timeout=1
set default=0

menuentry "Perfix amd64" {
    multiboot2 /boot/perfix.elf
    module2 /boot/perfix.elf
    module2 /boot/boot.img
    module2 /boot/core.img
    set gfxpayload=1024x768x32,1024x768x24,800x600x32
    boot
}

menuentry "Perfix amd64 (VGA text mode)" {
    multiboot2 /boot/perfix.elf
    module2 /boot/perfix.elf
    module2 /boot/boot.img
    module2 /boot/core.img
    set gfxpayload=text
    boot
}
EOF

echo "[5/5] grub-mkrescue"
grub-mkrescue \
    --modules="multiboot2" \
    --fonts="" \
    --locales="" \
    --themes="" \
    -o "$ISO" \
    -d "$GRUB_DIR" \
    "$BUILD_DIR/iso-amd64"

echo
echo "Готово: $ISO"
echo
echo "Запуск в QEMU (64-битная машина, вывод в последовательный порт):"
echo "  qemu-system-x86_64 -cdrom build/perfix-min-amd64.iso -m 256M -serial stdio"
echo
echo "Без графики:"
echo "  qemu-system-x86_64 -cdrom build/perfix-min-amd64.iso -m 256M \\"
echo "                     -display none -serial stdio -no-reboot"
