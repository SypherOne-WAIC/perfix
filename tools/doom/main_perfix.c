// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/*
 * Точка входа Doom для Perfix.
 *
 * Дополняет аргументы значениями по умолчанию (кадровый буфер RGB565 и
 * путь к WAD), после чего передаёт управление doomgeneric.
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "doomgeneric.h"

static const char *default_wads[] = {
    "/apps/doom/DOOM1.WAD",
    "/apps/doom/doom1.wad",
    "/apps/doom/freedoom1.wad",
    "/apps/doom/FREEDOOM1.WAD",
    "DOOM1.WAD",
    "doom1.wad",
    "freedoom1.wad",
    NULL,
};

/*
 * Shareware WAD больше лимита pfpak (2 МиБ на файл), поэтому в пакете
 * он лежит тремя кусками. Первый — обычный IWAD, остальные подключаются
 * как PWAD и дополняют его недостающими lump'ами.
 */
static const char *split_wads[] = {
    "/apps/doom/doom1_2.wad",
    "/apps/doom/doom1_3.wad",
    NULL,
};

static int has_parm(int argc, char **argv, const char *name) {
    int index;

    for (index = 1; index < argc; index++) {
        if (strcmp(argv[index], name) == 0) {
            return 1;
        }
    }

    return 0;
}

static int file_exists(const char *path) {
    FILE *file = fopen(path, "rb");

    if (file != NULL) {
        fclose(file);
        return 1;
    }

    return 0;
}

static const char *find_wad(void) {
    int index;

    for (index = 0; default_wads[index] != NULL; index++) {
        if (file_exists(default_wads[index])) {
            return default_wads[index];
        }
    }

    return NULL;
}

int main(int argc, char **argv) {
    char **arguments;
    const char *wad;
    int count = 0;
    int index;

    arguments = (char **)calloc((size_t)argc + 16, sizeof(char *));

    if (arguments == NULL) {
        fprintf(stderr, "Doom: не хватает памяти\n");
        return 1;
    }

    for (index = 0; index < argc; index++) {
        arguments[count++] = argv[index];
    }

    if (!has_parm(argc, argv, "-gfxmode")) {
        arguments[count++] = "-gfxmode";
        arguments[count++] = "rgb565";
    }

    wad = find_wad();

    if (!has_parm(argc, argv, "-iwad") && wad != NULL) {
        arguments[count++] = "-iwad";
        arguments[count++] = (char *)wad;
    }

    if (wad != NULL && !has_parm(argc, argv, "-file")) {
        int split = 0;

        for (index = 0; split_wads[index] != NULL; index++) {
            if (file_exists(split_wads[index])) {
                split = 1;
                break;
            }
        }

        if (split) {
            arguments[count++] = "-perfixsplit";
            arguments[count++] = "-file";

            for (index = 0; split_wads[index] != NULL; index++) {
                if (file_exists(split_wads[index])) {
                    arguments[count++] = (char *)split_wads[index];
                }
            }
        }
    }

    arguments[count] = NULL;

    doomgeneric_Create(count, arguments);

    /*
     * doomgeneric_Create только инициализирует игру и рисует первый кадр;
     * дальнейшие кадры и обработку ввода порт должен запрашивать сам.
     */
    for (;;) {
        doomgeneric_Tick();
    }
}
