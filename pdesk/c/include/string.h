// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PERFIX_STRING_H
#define PERFIX_STRING_H

#include <stddef.h>

#ifndef memcpy
void *memcpy(void *destination, const void *source, size_t count);
#endif

#ifndef memset
void *memset(void *destination, int value, size_t count);
#endif

#ifndef memmove
void *memmove(void *destination, const void *source, size_t count);
#endif

#ifndef memcmp
int memcmp(const void *left, const void *right, size_t count);
#endif

#endif
