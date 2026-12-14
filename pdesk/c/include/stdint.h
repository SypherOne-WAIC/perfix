// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/* Минимальные заголовки для сборки minimp3 без libc.
 * Ядро Perfix не использует стандартную библиотеку, поэтому компилятору
 * C достаточно знать размеры целых типов и прототипы memcpy/memset. */

#ifndef PERFIX_STDINT_H
#define PERFIX_STDINT_H

typedef __INT8_TYPE__ int8_t;
typedef __UINT8_TYPE__ uint8_t;
typedef __INT16_TYPE__ int16_t;
typedef __UINT16_TYPE__ uint16_t;
typedef __INT32_TYPE__ int32_t;
typedef __UINT32_TYPE__ uint32_t;
typedef __INT64_TYPE__ int64_t;
typedef __UINT64_TYPE__ uint64_t;

#endif
