// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/* Проверка plibc на amd64: printf, malloc, free, brk. */
#include <stdio.h>
#include <stdlib.h>


int main(void) {
    char *buffer = malloc(64);

    if (buffer == 0) {
        printf("malloc failed\n");
        return 1;
    }

    for (int index = 0; index < 10; index++) {
        buffer[index] = (char)('A' + index);
    }

    buffer[10] = 0;

    printf("hello from plibc printf: %s\n", buffer);
    printf("numbers: %d %u %ld %llu\n", -7, 42u, 123456789L, 9876543210ULL);

    free(buffer);
    return 3;
}
