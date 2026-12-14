#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Собирает Doom для Perfix из исходников doomgeneric.
#
# Запуск:
#     bash tools/doom/build.sh
#
# Переменные окружения:
#     DOOMGENERIC_SRC — каталог doomgeneric/ с исходниками
#                       (по умолчанию ~/pfpak-repo/source-code/doomgeneric/doomgeneric)
#
# Результат:
#     build/doom/Doom.elf
set -euo pipefail

cd "$(dirname "$0")/../.."
ROOT="$(pwd)"

SOURCE="${DOOMGENERIC_SRC:-$HOME/pfpak-repo/source-code/doomgeneric/doomgeneric}"
PLIBC="$ROOT/plibc/target/i686-perfix/release/libplibc.a"
BUILD="$ROOT/build/doom"
OBJ="$BUILD/obj"

CFLAGS=(
    -m32 -ffreestanding -fno-builtin -fno-stack-protector
    -fno-pic -fno-pie -fno-common -Os -std=gnu99
    -DNORMALUNIX -DLINUX -D_DEFAULT_SOURCE -DFEATURE_SOUND=1
    -DDOOMGENERIC_RESX=640 -DDOOMGENERIC_RESY=400
    -I"$ROOT/tools/doom/include" -I"$SOURCE" -I"$ROOT/plibc/include"
)

SOURCES="dummy am_map doomdef doomstat dstrings d_event d_items d_iwad d_loop
    d_main d_mode d_net f_finale f_wipe g_game hu_lib hu_stuff info i_cdmus
    i_endoom i_joystick i_scale i_sound i_system i_timer memio m_argv m_bbox
    m_cheat m_config m_controls m_fixed m_menu m_misc m_random p_ceilng
    p_doors p_enemy p_floor p_inter p_lights p_map p_maputl p_mobj p_plats
    p_pspr p_saveg p_setup p_sight p_spec p_switch p_telept p_tick p_user
    r_bsp r_data r_draw r_main r_plane r_segs r_sky r_things sha1 sounds
    statdump st_lib st_stuff s_sound tables v_video wi_stuff w_checksum w_file
    w_main w_wad z_zone w_file_stdc i_input i_video doomgeneric"

if [ ! -d "$SOURCE" ]; then
    echo "error: не найден каталог doomgeneric: $SOURCE" >&2
    echo "       задайте DOOMGENERIC_SRC" >&2
    exit 1
fi

if [ ! -f "$PLIBC" ]; then
    echo "error: сначала соберите libplibc.a (bash tools/build-iso.sh)" >&2
    exit 1
fi

mkdir -p "$OBJ"

echo "[1/3] Сборка doomgeneric"
OBJECTS=()

for source in $SOURCES; do
    object="$OBJ/doom-$source.o"
    gcc "${CFLAGS[@]}" -c "$SOURCE/$source.c" -o "$object"
    OBJECTS+=("$object")
done

echo "[2/3] Платформенный слой Perfix"
gcc "${CFLAGS[@]}" -c "$ROOT/tools/doom/doomgeneric_perfix.c" \
    -o "$OBJ/doomgeneric_perfix.o"
gcc "${CFLAGS[@]}" -c "$ROOT/tools/doom/main_perfix.c" \
    -o "$OBJ/main_perfix.o"
gcc "${CFLAGS[@]}" -c "$ROOT/tools/doom/doomgeneric_perfix_sound.c" \
    -o "$OBJ/doomgeneric_perfix_sound.o"
OBJECTS+=("$OBJ/doomgeneric_perfix.o" "$OBJ/main_perfix.o"
    "$OBJ/doomgeneric_perfix_sound.o")

echo "[3/3] Компоновка"
ld -m elf_i386 -static -e _start -o "$BUILD/Doom.elf" \
    "${OBJECTS[@]}" "$PLIBC"
strip "$BUILD/Doom.elf"

echo "Готово: $BUILD/Doom.elf ($(stat -c%s "$BUILD/Doom.elf") байт)"
