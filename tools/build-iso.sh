#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка загрузочного ISO Perfix.
#
# Запуск (из любого каталога):
#     bash tools/build-iso.sh
#
# Требования: rustup с toolchain nightly и компонентом rust-src,
# nasm, GNU binutils, grub (grub-mkrescue), xorriso.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

KERNEL_DIR="$ROOT/kernel"
BUILD_DIR="$ROOT/build"
TARGET_SPEC="$KERNEL_DIR/i686-perfix.json"
TARGET_DIR="$KERNEL_DIR/target"
ELF="$TARGET_DIR/i686-perfix/debug/perfix"
ISO="$BUILD_DIR/perfix-min.iso"
GRUB_DIR="/usr/lib/grub/i386-pc"
BOOT_IMG="$GRUB_DIR/boot.img"

for tool in nasm cargo rustc grub-mkrescue grub-mkimage xorriso gzip; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "error: не найден '$tool'" >&2
        exit 1
    fi
done

if [ ! -f "$BOOT_IMG" ]; then
    echo "error: не найден $BOOT_IMG (нужен пакет grub i386-pc)" >&2
    exit 1
fi

if ! rustc +nightly --version >/dev/null 2>&1; then
    echo "error: нет toolchain nightly (rustup toolchain install nightly)" >&2
    exit 1
fi

if ! rustup component list --toolchain nightly --installed 2>/dev/null | grep -q '^rust-src'; then
    echo "error: нет компонента rust-src (rustup component add rust-src --toolchain nightly)" >&2
    exit 1
fi

mkdir -p "$TARGET_DIR" "$BUILD_DIR/iso/boot/grub"

echo "[1/6] Объектные файлы загрузчика"
nasm -f elf32 "$ROOT/boot/boot.asm" -o "$TARGET_DIR/boot.o"
nasm -f elf32 "$ROOT/boot/gdt.asm" -o "$TARGET_DIR/boot-gdt.o"
nasm -f elf32 "$ROOT/boot/idt.asm" -o "$TARGET_DIR/boot-idt.o"
nasm -f elf32 "$ROOT/boot/exec.asm" -o "$TARGET_DIR/boot-exec.o"

echo "[2/6] Сборка ядра"
export RUSTFLAGS="-C link-arg=-T$KERNEL_DIR/linker.ld \
-C link-arg=-m -C link-arg=elf_i386 \
-C link-arg=$TARGET_DIR/boot.o \
-C link-arg=$TARGET_DIR/boot-gdt.o \
-C link-arg=$TARGET_DIR/boot-idt.o \
-C link-arg=$TARGET_DIR/boot-exec.o"

# boot.o и другие ассемблерные объекты не отслеживаются cargo,
# поэтому принудительно обновляем метку времени исходника ядра.
touch "$KERNEL_DIR/src/main.rs"

# Набор флагов зависит от версии cargo: в одних nightly json-спека цели
# требует -Z json-target-spec, в других флаг уже удалён. Поэтому сборка
# сначала идёт без флага и повторяется с ним только при явной ошибке.
build_kernel() {
    if [ -n "${KERNEL_FEATURES:-}" ]; then
        cargo +nightly build \
            --manifest-path "$KERNEL_DIR/Cargo.toml" \
            --features "$KERNEL_FEATURES" \
            "$@" \
            --target "$TARGET_SPEC"
    else
        cargo +nightly build \
            --manifest-path "$KERNEL_DIR/Cargo.toml" \
            "$@" \
            --target "$TARGET_SPEC"
    fi
}

set +e
BUILD_OUTPUT="$(build_kernel -Z build-std=core -Z json-target-spec 2>&1)"
BUILD_STATUS=$?
set -e

printf '%s\n' "$BUILD_OUTPUT"

if [ "$BUILD_STATUS" -ne 0 ]; then
    if printf '%s' "$BUILD_OUTPUT" | grep -q 'json-target-spec'; then
        echo "[2/6] Повторная сборка с -Z json-target-spec"
        build_kernel -Z build-std=core -Z json-target-spec
    else
        exit "$BUILD_STATUS"
    fi
fi

if [ ! -f "$ELF" ]; then
    echo "error: не найден $ELF" >&2
    exit 1
fi

echo "[3/6] Сборка plibc"

PLIBC_LIB="$ROOT/plibc/target/i686-perfix/release/libplibc.a"

build_plibc() {
    cargo +nightly build \
        --release \
        --manifest-path "$ROOT/plibc/Cargo.toml" \
        "$@" \
        --target "$TARGET_SPEC"
}

# Как и для ядра, версии cargo различаются поддержкой -Z json-target-spec.
set +e
PLIBC_OUTPUT="$(build_plibc -Z build-std=core -Z json-target-spec 2>&1)"
PLIBC_STATUS=$?
set -e

printf '%s\n' "$PLIBC_OUTPUT"

if [ "$PLIBC_STATUS" -ne 0 ]; then
    if printf '%s' "$PLIBC_OUTPUT" | grep -q 'json-target-spec'; then
        echo "[3/6] Повторная сборка plibc без -Z json-target-spec"
        build_plibc -Z build-std=core
    else
        exit "$PLIBC_STATUS"
    fi
fi

if [ ! -f "$PLIBC_LIB" ]; then
    echo "error: не найден $PLIBC_LIB" >&2
    exit 1
fi

# cargo пересоздаёт staticlib, поэтому C-часть добавляем после сборки.
bash "$ROOT/tools/build-plibc-csrc.sh"

# Пользовательская оболочка /bin/sh: установщик получит её отдельным
# Multiboot-модулем и положит в /bin/sh устанавливаемой системы.
SKIP_PLIBC=1 bash "$ROOT/tools/build-sh.sh"
SKIP_PLIBC=1 bash "$ROOT/tools/build-tedit.sh"
SKIP_PLIBC=1 bash "$ROOT/tools/build-pfpak.sh"
SKIP_PLIBC=1 bash "$ROOT/tools/build-pdesk.sh"

echo "[4/6] Подготовка каталога ISO и установщика"
cp "$ELF" "$BUILD_DIR/iso/boot/perfix.elf"

# Multiboot-модуль загружается в RAM целиком, поэтому отладочные секции
# (несколько МиБ) только зря расходуют память. Сам ELF для GRUB остаётся
# рабочим: для загрузки таблица символов не нужна.
strip "$BUILD_DIR/iso/boot/perfix.elf"

cp "$BOOT_IMG" "$BUILD_DIR/iso/boot/boot.img"
cp "$BUILD_DIR/bin/sh.elf" "$BUILD_DIR/iso/boot/sh.elf"
{ printf 'PERFTED1'; cat "$BUILD_DIR/bin/tedit.elf"; } > "$BUILD_DIR/iso/boot/tedit.elf"
{ printf 'PERFPFK1'; cat "$BUILD_DIR/bin/pfpak.elf"; } > "$BUILD_DIR/iso/boot/pfpak.elf"
{ printf 'PERFDSK1'; cat "$BUILD_DIR/bin/pdesk.elf"; } > "$BUILD_DIR/iso/boot/pdesk.elf"

# Полезная нагрузка установщика: toybox (сжатый gzip) и статический
# тулчейн musl (include + lib в tar.gz). Маркеры позволяют ядру
# отличить модули от /bin/sh и друг от друга.
TOYBOX_ASSET="$ROOT/assets/toybox-i386"
MUSL_ASSET="$ROOT/assets/musl-i386.tar.gz"

for payload in "$TOYBOX_ASSET" "$MUSL_ASSET"; do
    if [ ! -f "$payload" ]; then
        echo "error: не найден $payload" >&2
        exit 1
    fi
done

{ printf 'PERFTOY1'; gzip -n -c "$TOYBOX_ASSET"; } > "$BUILD_DIR/iso/boot/toybox.gz"
{ printf 'PERFMUS1'; cat "$MUSL_ASSET"; } > "$BUILD_DIR/iso/boot/musl.tar.gz"

# core.img ищет установленное ядро на любом разделе по файлу /perfix.elf,
# поэтому номер раздела не зашивается в загрузчик.
echo "[5/6] Генерация core.img"
# Установленное ядро грузится этим core.img. По умолчанию выбирается
# режим 1024x768: его понимают старые VBE-адаптеры (например, ATI Rage
# Pro на Dell Optiplex GX1) и ЭЛТ-мониторы. Если монитор не поддерживает
# и его, в меню можно выбрать 800x600 или текстовый режим.
cat > "$BUILD_DIR/early.cfg" <<'EOF'
search --no-floppy --file --set=root /perfix.elf
configfile /boot/grub/grub.cfg
multiboot /perfix.elf
set gfxpayload=1024x768x32,1024x768x24,1024x768x16,800x600x32,800x600x24,800x600x16
boot
EOF

grub-mkimage \
    -O i386-pc \
    -o "$BUILD_DIR/iso/boot/core.img" \
    -p '(hd0)/' \
    -c "$BUILD_DIR/early.cfg" \
    biosdisk part_msdos part_gpt ext2 search search_fs_file \
    search_fs_uuid multiboot normal configfile echo test boot all_video

cat > "$BUILD_DIR/iso/boot/grub/grub.cfg" <<'EOF'
set timeout=3
set default=0

menuentry "Perfix" {
    insmod all_video
    multiboot /boot/perfix.elf
    set gfxpayload=1024x768x32,1024x768x24,1024x768x16,800x600x32,800x600x24,800x600x16
    module /boot/perfix.elf
    module /boot/boot.img
    module /boot/core.img
    module /boot/sh.elf
    module /boot/toybox.gz
    module /boot/musl.tar.gz
    module /boot/tedit.elf
    module /boot/pfpak.elf
    module /boot/pdesk.elf
    boot
}

menuentry "Perfix (1920x1080)" {
    insmod all_video
    multiboot /boot/perfix.elf
    set gfxpayload=1920x1080x32
    module /boot/perfix.elf
    module /boot/boot.img
    module /boot/core.img
    module /boot/sh.elf
    module /boot/toybox.gz
    module /boot/musl.tar.gz
    module /boot/tedit.elf
    module /boot/pfpak.elf
    module /boot/pdesk.elf
    boot
}

menuentry "Perfix (800x600)" {
    insmod all_video
    multiboot /boot/perfix.elf
    set gfxpayload=800x600x32,800x600x24,800x600x16
    module /boot/perfix.elf
    module /boot/boot.img
    module /boot/core.img
    module /boot/sh.elf
    module /boot/toybox.gz
    module /boot/musl.tar.gz
    module /boot/tedit.elf
    module /boot/pfpak.elf
    module /boot/pdesk.elf
    boot
}

menuentry "Perfix (1024x768, 16-bit)" {
    insmod all_video
    multiboot /boot/perfix.elf
    set gfxpayload=1024x768x16
    module /boot/perfix.elf
    module /boot/boot.img
    module /boot/core.img
    module /boot/sh.elf
    module /boot/toybox.gz
    module /boot/musl.tar.gz
    module /boot/tedit.elf
    module /boot/pfpak.elf
    module /boot/pdesk.elf
    boot
}

menuentry "Perfix (1024x768, 24-bit)" {
    insmod all_video
    multiboot /boot/perfix.elf
    set gfxpayload=1024x768x24
    module /boot/perfix.elf
    module /boot/boot.img
    module /boot/core.img
    module /boot/sh.elf
    module /boot/toybox.gz
    module /boot/musl.tar.gz
    module /boot/tedit.elf
    module /boot/pfpak.elf
    module /boot/pdesk.elf
    boot
}

menuentry "Perfix (800x600, 16-bit)" {
    insmod all_video
    multiboot /boot/perfix.elf
    set gfxpayload=800x600x16
    module /boot/perfix.elf
    module /boot/boot.img
    module /boot/core.img
    module /boot/sh.elf
    module /boot/toybox.gz
    module /boot/musl.tar.gz
    module /boot/tedit.elf
    module /boot/pfpak.elf
    module /boot/pdesk.elf
    boot
}

menuentry "Perfix (VGA text mode)" {
    insmod all_video
    multiboot /boot/perfix.elf
    set gfxpayload=text
    module /boot/perfix.elf
    module /boot/boot.img
    module /boot/core.img
    module /boot/sh.elf
    module /boot/toybox.gz
    module /boot/musl.tar.gz
    module /boot/tedit.elf
    module /boot/pfpak.elf
    module /boot/pdesk.elf
    boot
}
EOF

echo "[6/6] grub-mkrescue"
grub-mkrescue \
    --modules="multiboot" \
    --fonts="" \
    --locales="" \
    --themes="" \
    -o "$ISO" \
    -d "$GRUB_DIR" \
    "$BUILD_DIR/iso"

echo
echo "Готово: $ISO"
echo
echo "Запуск в QEMU:"
echo "  qemu-system-i386 -cdrom build/perfix-min.iso -m 128M"
echo
echo "С тестовым диском exFAT (создать пустой образ при необходимости):"
echo "  truncate -s 64M build/perfix-disk.img"
echo "  qemu-system-i386 -drive file=build/perfix-disk.img,format=raw,if=ide,index=0 \\"
echo "                   -cdrom build/perfix-min.iso -boot order=d -m 128M"
