#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка стороннего приложения Perfix из каталога SDK.
#
# Запуск из любого каталога:
#     bash tools/sdk/build-example.sh [каталог-приложения] [каталог-вывода]
#
# По умолчанию собирается tools/sdk/apps/example в
# build/sdk-example/example. Каталог приложения должен содержать
# APP.MANIFEST и хотя бы один .c; имя ELF берётся из поля Executable
# манифеста, иконка — из поля Icon.
#
# Результат (для примера):
#     build/sdk-example/example/ExampleApp.elf
#     build/sdk-example/example/APP.MANIFEST
#     build/sdk-example/example/icon.bmp
set -euo pipefail

cd "$(dirname "$0")/../.."
ROOT="$(pwd)"

APP_ARG="${1:-$ROOT/tools/sdk/apps/example}"
APP_SRC="$(cd "$APP_ARG" && pwd)"

if [ ! -f "$APP_SRC/APP.MANIFEST" ]; then
    echo "error: в $APP_SRC нет APP.MANIFEST" >&2
    exit 1
fi

manifest_value() {
    sed -n "s/^[[:space:]]*$1[[:space:]]*:[[:space:]]*//p" "$APP_SRC/APP.MANIFEST" \
        | head -n 1 | tr -d '\r'
}

EXECUTABLE="$(manifest_value Executable)"

if [ -z "$EXECUTABLE" ]; then
    echo "error: в $APP_SRC/APP.MANIFEST нет поля Executable" >&2
    exit 1
fi

ELF_NAME="$(basename "$EXECUTABLE")"
APP_NAME="$(basename "$(dirname "$EXECUTABLE")")"

if [ "$APP_NAME" = "." ] || [ "$APP_NAME" = "/" ] || [ -z "$APP_NAME" ]; then
    APP_NAME="$(basename "$APP_SRC")"
fi

OUT="${2:-$ROOT/build/sdk-example/$APP_NAME}"
LIBRARY="$ROOT/plibc/target/i686-perfix/release/libplibc.a"
OBJECTS_DIR="$ROOT/build/sdk-example/.obj/$APP_NAME"

if [ ! -f "$LIBRARY" ]; then
    echo "[1/4] Сборка libplibc.a"
    bash "$ROOT/tools/build-plibc.sh"
else
    echo "[1/4] libplibc.a уже собрана"
fi

SOURCES=()
while IFS= read -r source; do
    SOURCES+=("$source")
done < <(find "$APP_SRC" -maxdepth 1 -name '*.c' -type f | sort)

if [ "${#SOURCES[@]}" -eq 0 ]; then
    echo "error: в $APP_SRC нет исходников .c" >&2
    exit 1
fi

mkdir -p "$OUT" "$OBJECTS_DIR"
rm -f "$OBJECTS_DIR"/*.o

echo "[2/4] Компиляция (${#SOURCES[@]} файл(ов))"
OBJECTS=()

for source in "${SOURCES[@]}"; do
    object="$OBJECTS_DIR/$(basename "${source%.c}").o"
    gcc -m32 -ffreestanding -fno-builtin -fno-stack-protector -fno-pic \
        -nostdlib -I"$ROOT/plibc/include" \
        -c "$source" -o "$object"
    OBJECTS+=("$object")
done

echo "[3/4] Компоновка $ELF_NAME"
ld -m elf_i386 -static -e _start "${OBJECTS[@]}" "$LIBRARY" -o "$OUT/$ELF_NAME"
strip "$OUT/$ELF_NAME" 2>/dev/null || true

echo "[4/4] Подготовка каталога /apps/$APP_NAME"
cp "$APP_SRC/APP.MANIFEST" "$OUT/APP.MANIFEST"

ICON="$(manifest_value Icon)"

if [ -n "$ICON" ]; then
    if [ -f "$APP_SRC/$(basename "$ICON")" ]; then
        cp "$APP_SRC/$(basename "$ICON")" "$OUT/$(basename "$ICON")"
    else
        echo "warning: иконка $(basename "$ICON") не найдена в $APP_SRC" >&2
    fi
fi

echo "Готово: $OUT"
