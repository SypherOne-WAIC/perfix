#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сборка Tiny C Compiler для Perfix.
#
# TCC собирается как i686-приложение поверх plibc:
#   * сам tcc         — статический ELF, слинкованный с libplibc.a;
#   * libtcc1.a       — рантайм TCC (__divdi3 и т.п.);
#   * runmain.o       — поддержка `tcc -run`;
#   * crt*.o          — заглушки, которые TCC ищет при статической сборке;
#   * libc.a          — копия libplibc.a для сборки программ внутри Perfix;
#   * include/        — заголовки TCC + plibc.
#
# Запуск:
#     TCC_SRC=/path/to/tcc bash tools/build-tcc.sh
#
# TCC_SRC по умолчанию — ~/pfpak-repo/source-code/tcc.
#
# Результат:
#     build/tcc/root/usr/bin/tcc
#     build/tcc/root/usr/lib/tcc/...
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

TCC_SRC="${TCC_SRC:-$HOME/pfpak-repo/source-code/tcc}"
BUILD="$ROOT/build/tcc"
GEN="$BUILD/gen"
PREFIX="$BUILD/root"
TCC_PREFIX="$PREFIX/usr/lib/tcc"
PLIBC_LIB="$ROOT/plibc/target/i686-perfix/release/libplibc.a"

if [ ! -f "$TCC_SRC/tcc.c" ]; then
    echo "error: не найден исходник TCC: $TCC_SRC" >&2
    echo "       укажите каталог через TCC_SRC=..." >&2
    exit 1
fi

if ! command -v gcc >/dev/null 2>&1 || ! command -v ld >/dev/null 2>&1; then
    echo "error: нужны gcc и ld с поддержкой i386" >&2
    exit 1
fi

# Исправление неинициализированной переменной execstack в tccelf.c
# (появляется при сборке с современным GCC и приводит к падению при
# компоновке статического ELF). Патч применяется, только если нужен.
if grep -q "int i, f, n, phnum, phfill, execstack;" "$TCC_SRC/tccelf.c"; then
    sed -i 's/int i, f, n, phnum, phfill, execstack;/int i, f, n, phnum, phfill, execstack = 0;/' \
        "$TCC_SRC/tccelf.c"
    echo "[tcc] исправлена инициализация execstack в tccelf.c"
fi

rm -rf "$BUILD"
mkdir -p "$GEN" "$PREFIX/usr/bin" "$TCC_PREFIX/include"

echo "[1/6] plibc"
bash "$ROOT/tools/build-plibc.sh"

echo "[2/6] config.h и tccdefs_.h"
cp "$ROOT/tools/tcc-config.h" "$GEN/config.h"
gcc -DC2STR "$TCC_SRC/conftest.c" -o "$GEN/c2str"
"$GEN/c2str" "$TCC_SRC/include/tccdefs.h" "$GEN/tccdefs_.h"

echo "[3/6] сборка tcc"
gcc -m32 -ffreestanding -fno-builtin -fno-stack-protector \
    -fno-pic -fno-pie -fno-common -Os -std=gnu99 \
    -DONE_SOURCE=1 -DTCC_TARGET_I386 \
    -I"$GEN" -I"$ROOT/plibc/include" -I"$TCC_SRC" \
    -c "$TCC_SRC/tcc.c" -o "$GEN/tcc.o"
ld -m elf_i386 -static -e _start "$GEN/tcc.o" "$PLIBC_LIB" -o "$GEN/tcc"
cp "$GEN/tcc" "$PREFIX/usr/bin/tcc"

echo "[4/6] libtcc1.a и runmain.o"
LIB_OBJECTS=()
for name in libtcc1 stdatomic builtin dsohandle; do
    "$GEN/tcc" -c "$TCC_SRC/lib/$name.c" -o "$GEN/$name.o" -I"$TCC_SRC"
    LIB_OBJECTS+=("$GEN/$name.o")
done
for name in atomic alloca alloca-bt pic86; do
    "$GEN/tcc" -c "$TCC_SRC/lib/$name.S" -o "$GEN/$name.o" -I"$TCC_SRC"
    LIB_OBJECTS+=("$GEN/$name.o")
done
"$GEN/tcc" -ar rcs "$GEN/libtcc1.a" "${LIB_OBJECTS[@]}"

# runmain.o определяет exit(), который конфликтует с exit() из plibc.
# Переименовываем его: для -run достаточно _runmain и __rt_exit.
"$GEN/tcc" -c "$TCC_SRC/lib/runmain.c" -o "$GEN/runmain.o" \
    -I"$TCC_SRC" -Dexit=__tcc_runmain_exit

cp "$GEN/libtcc1.a" "$GEN/runmain.o" "$TCC_PREFIX/"

echo "[5/6] crt и libc"
cp "$ROOT"/build/plibc-crt/*.o "$TCC_PREFIX/"
cp "$PLIBC_LIB" "$TCC_PREFIX/libc.a"

echo "[6/6] заголовки"
cp "$TCC_SRC"/include/*.h "$TCC_PREFIX/include/"
cp -r "$ROOT"/plibc/include/* "$TCC_PREFIX/include/"

echo "Готово: $PREFIX"
echo "  бинарник: $PREFIX/usr/bin/tcc"
echo "  установка: cp -r $PREFIX/usr /"
