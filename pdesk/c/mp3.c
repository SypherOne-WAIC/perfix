// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/* Сборка minimp3 для ядра Perfix.
 *
 * Декодер не зависит от libc и malloc: используется только базовый
 * mp3dec_decode_frame с состоянием, выделенным вызывающей стороной.
 * memcpy/memset объявлены слабыми, чтобы не конфликтовать с символами
 * compiler-builtins, если они уже есть в ядре. */

#include <stddef.h>

__attribute__((weak)) void *memcpy(void *destination, const void *source, size_t count)
{
    unsigned char *to = (unsigned char *)destination;
    const unsigned char *from = (const unsigned char *)source;

    while (count--)
        *to++ = *from++;

    return destination;
}

__attribute__((weak)) void *memset(void *destination, int value, size_t count)
{
    unsigned char *to = (unsigned char *)destination;

    while (count--)
        *to++ = (unsigned char)value;

    return destination;
}

__attribute__((weak)) void *memmove(void *destination, const void *source, size_t count)
{
    unsigned char *to = (unsigned char *)destination;
    const unsigned char *from = (const unsigned char *)source;

    if (to < from)
    {
        while (count--)
            *to++ = *from++;
    }
    else if (to > from)
    {
        to += count;
        from += count;

        while (count--)
            *--to = *--from;
    }

    return destination;
}

__attribute__((weak)) int memcmp(const void *left, const void *right, size_t count)
{
    const unsigned char *a = (const unsigned char *)left;
    const unsigned char *b = (const unsigned char *)right;

    while (count--)
    {
        if (*a != *b)
            return (int)*a - (int)*b;

        a++;
        b++;
    }

    return 0;
}

#define MINIMP3_ONLY_MP3
#define MINIMP3_NO_SIMD
#define MINIMP3_IMPLEMENTATION
#include "minimp3.h"
