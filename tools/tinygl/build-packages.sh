#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Собирает пакеты tinygl и gears-tinygl для репозитория pfpak.
#
# Запуск:
#     bash tools/tinygl/build-packages.sh
#
# Переменные окружения:
#     TINYGL_SRC  — исходники TinyGL (по умолчанию ~/pfpak-repo/source-code/tinygl)
#     PFPAK_REPO  — репозиторий pfpak (по умолчанию ~/pfpak-repo)
#
# Результат:
#     build/tinygl/libtinygl.a
#     build/tinygl/Gears.elf
#     $PFPAK_REPO/pfpak/fatcat/tinygl/tinygl-0.4.1.tar.gz (+ MANIFEST)
#     $PFPAK_REPO/pfpak/fatcat/gears-tinygl/gears-tinygl-1.0.0.tar.gz (+ MANIFEST)
#     обновлённый $PFPAK_REPO/pfpak/fatcat/INDEX
set -euo pipefail

cd "$(dirname "$0")/../.."
ROOT="$(pwd)"

TINYGL_SRC="${TINYGL_SRC:-$HOME/pfpak-repo/source-code/tinygl}"
PFPAK_REPO="${PFPAK_REPO:-$HOME/pfpak-repo}"
PLIBC="$ROOT/plibc/target/i686-perfix/release/libplibc.a"
BUILD="$ROOT/build/tinygl"
OBJ="$BUILD/obj"
LIBMATH="$ROOT/plibc/csrc/math.c"

TINYGL_VERSION="0.4.1"
GEARS_VERSION="1.0.0"

if [ ! -d "$TINYGL_SRC" ]; then
    echo "error: не найден каталог TinyGL: $TINYGL_SRC" >&2
    exit 1
fi

if [ ! -f "$PLIBC" ]; then
    echo "error: сначала соберите libplibc.a (bash tools/build-iso.sh)" >&2
    exit 1
fi

for tool in gcc ar ld strip tar python3; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "error: не найден '$tool'" >&2
        exit 1
    fi
done

SOURCES="api list vertex init matrix texture misc clear light clip select get error
    zbuffer zline zdither ztriangle zmath image_util msghandling arrays specbuf memory"

CFLAGS=(
    -m32 -ffreestanding -fno-builtin -fno-stack-protector
    -fno-pic -fno-pie -fno-common -Os -std=gnu99
    -I"$TINYGL_SRC/src" -I"$TINYGL_SRC/include" -I"$ROOT/plibc/include"
)

mkdir -p "$OBJ" "$BUILD/packages"

echo "[1/5] Сборка TinyGL"
OBJECTS=()

for source in $SOURCES; do
    object="$OBJ/tinygl-$source.o"
    gcc "${CFLAGS[@]}" -c "$TINYGL_SRC/src/$source.c" -o "$object"
    OBJECTS+=("$object")
done

echo "[2/5] Обёртка PDesk и математика"
gcc "${CFLAGS[@]}" -I"$ROOT/tools/tinygl" \
    -c "$ROOT/tools/tinygl/tgl_perfix.c" -o "$OBJ/tgl_perfix.o"
gcc "${CFLAGS[@]}" -c "$LIBMATH" -o "$OBJ/math.o"
OBJECTS+=("$OBJ/tgl_perfix.o" "$OBJ/math.o")

rm -f "$BUILD/libtinygl.a"
ar rcs "$BUILD/libtinygl.a" "${OBJECTS[@]}"

echo "[3/5] Сборка gears"
gcc "${CFLAGS[@]}" -I"$ROOT/tools/tinygl" \
    -c "$ROOT/tools/tinygl/gears_pdesk.c" -o "$OBJ/gears.o"
ld -m elf_i386 -static -e _start -o "$BUILD/Gears.elf" \
    "$OBJ/gears.o" --start-group "$BUILD/libtinygl.a" "$PLIBC" --end-group
strip "$BUILD/Gears.elf"
python3 "$ROOT/tools/tinygl/make-icon.py" "$BUILD/icon.bmp"

echo "[4/5] Подготовка каталогов пакетов"
STAGE_TINYGL="$BUILD/packages/tinygl"
STAGE_GEARS="$BUILD/packages/gears-tinygl"

rm -rf "$STAGE_TINYGL" "$STAGE_GEARS"
mkdir -p "$STAGE_TINYGL/usr/include/GL" \
         "$STAGE_TINYGL/usr/lib" \
         "$STAGE_TINYGL/usr/share/doc/tinygl" \
         "$STAGE_GEARS/apps/gears"

cp "$TINYGL_SRC/include/GL/gl.h" "$STAGE_TINYGL/usr/include/GL/gl.h"
cp "$ROOT/tools/tinygl/tinygl.h" "$STAGE_TINYGL/usr/include/tinygl.h"
cp "$BUILD/libtinygl.a" "$STAGE_TINYGL/usr/lib/libtinygl.a"
cp "$TINYGL_SRC/LICENSE" "$STAGE_TINYGL/usr/share/doc/tinygl/LICENSE"
cp "$ROOT/tools/tinygl/README.tinygl" "$STAGE_TINYGL/usr/share/doc/tinygl/README"

cp "$ROOT/tools/tinygl/APP.MANIFEST" "$STAGE_GEARS/apps/gears/APP.MANIFEST"
cp "$BUILD/Gears.elf" "$STAGE_GEARS/apps/gears/Gears.elf"
cp "$BUILD/icon.bmp" "$STAGE_GEARS/apps/gears/icon.bmp"

echo "[5/5] Упаковка pfpak"
PACKAGE_ROOT="$PFPAK_REPO/pfpak/fatcat"
TINYGL_DIR="$PACKAGE_ROOT/tinygl"
GEARS_DIR="$PACKAGE_ROOT/gears-tinygl"

mkdir -p "$TINYGL_DIR" "$GEARS_DIR"

TINYGL_TAR="$TINYGL_DIR/tinygl-$TINYGL_VERSION.tar.gz"
GEARS_TAR="$GEARS_DIR/gears-tinygl-$GEARS_VERSION.tar.gz"

tar -C "$STAGE_TINYGL" -czf "$TINYGL_TAR" .
tar -C "$STAGE_GEARS" -czf "$GEARS_TAR" .

TINYGL_SIZE="$(stat -c%s "$TINYGL_TAR")"
GEARS_SIZE="$(stat -c%s "$GEARS_TAR")"

cat > "$TINYGL_DIR/MANIFEST" <<EOF
name: tinygl
version: $TINYGL_VERSION
maintainer: Densikasrv
description: TinyGL 0.4.1 software OpenGL subset for Perfix
size: $TINYGL_SIZE
depends:
files:
/usr/include/GL/gl.h
/usr/include/tinygl.h
/usr/lib/libtinygl.a
/usr/share/doc/tinygl/LICENSE
/usr/share/doc/tinygl/README
EOF

cat > "$GEARS_DIR/MANIFEST" <<EOF
name: gears-tinygl
version: $GEARS_VERSION
maintainer: Densikasrv
description: Gears 3D demo using TinyGL for Perfix
size: $GEARS_SIZE
depends: tinygl
files:
/apps/gears/APP.MANIFEST
/apps/gears/Gears.elf
/apps/gears/icon.bmp
EOF

python3 - "$PACKAGE_ROOT/INDEX" "$TINYGL_VERSION" "$GEARS_VERSION" <<'PY'
import sys

path, tinygl_version, gears_version = sys.argv[1], sys.argv[2], sys.argv[3]
try:
    with open(path, "r", encoding="utf-8") as handle:
        lines = [line.rstrip("\n") for line in handle]
except FileNotFoundError:
    lines = []

def update(name, version):
    result = []
    found = False
    for line in lines:
        parts = line.split()
        if parts and parts[0] == name:
            if not found:
                result.append(f"{name} {version}")
                found = True
            continue
        result.append(line)
    if not found:
        result.append(f"{name} {version}")
    return result

lines = update("tinygl", tinygl_version)
lines = update("gears-tinygl", gears_version)

with open(path, "w", encoding="utf-8") as handle:
    handle.write("\n".join(lines) + "\n")
PY

echo
echo "Готово:"
echo "  $TINYGL_TAR ($TINYGL_SIZE байт)"
echo "  $GEARS_TAR ($GEARS_SIZE байт)"
echo "  $PACKAGE_ROOT/INDEX"
