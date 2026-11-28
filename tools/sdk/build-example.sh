#!/usr/bin/env bash
# Сборка демонстрационного стороннего приложения Perfix.
#
# Запуск из любого каталога:
#     bash tools/sdk/build-example.sh
#
# Результат:
#     build/sdk-example/example/ExampleApp.elf
#     build/sdk-example/example/APP.MANIFEST
#     build/sdk-example/example/icon.bmp
set -euo pipefail

cd "$(dirname "$0")/../.."
ROOT="$(pwd)"

LIBRARY="$ROOT/plibc/target/i686-perfix/release/libplibc.a"
OUT="$ROOT/build/sdk-example/example"
OBJECT="$ROOT/build/sdk-example/ExampleApp.o"
SOURCE="$ROOT/tools/sdk/apps/example/ExampleApp.c"

if [ ! -f "$LIBRARY" ]; then
    echo "[1/3] Сборка libplibc.a"
    bash "$ROOT/tools/build-plibc.sh"
else
    echo "[1/3] libplibc.a уже собрана"
fi

mkdir -p "$OUT"

echo "[2/3] Компиляция ExampleApp.c"
gcc -m32 -ffreestanding -fno-builtin -fno-stack-protector -fno-pic \
    -nostdlib -I"$ROOT/plibc/include" \
    -c "$SOURCE" -o "$OBJECT"

echo "[3/3] Компоновка и подготовка каталога /apps/example"
ld -m elf_i386 -static -e _start "$OBJECT" "$LIBRARY" -o "$OUT/ExampleApp.elf"
cp "$ROOT/tools/sdk/apps/example/APP.MANIFEST" "$OUT/APP.MANIFEST"
cp "$ROOT/tools/sdk/apps/example/icon.bmp" "$OUT/icon.bmp"

echo "Готово: $OUT"
