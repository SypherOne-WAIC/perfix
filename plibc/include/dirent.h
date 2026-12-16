// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PLIBC_DIRENT_H
#define PLIBC_DIRENT_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifndef PLIBC_INO_T_DEFINED
#define PLIBC_INO_T_DEFINED
typedef unsigned long ino_t;
#endif

struct dirent {
    ino_t d_ino;
    long d_off;
    unsigned short d_reclen;
    unsigned char d_type;
    char d_name[256];
};

typedef struct __plibc_dir DIR;

#define DT_UNKNOWN 0
#define DT_FIFO    1
#define DT_CHR     2
#define DT_DIR     4
#define DT_BLK     6
#define DT_REG     8
#define DT_LNK     10
#define DT_SOCK    12
#define DT_WHT     14

DIR *opendir(const char *path);
struct dirent *readdir(DIR *dir);
int closedir(DIR *dir);
void rewinddir(DIR *dir);
void seekdir(DIR *dir, long location);
long telldir(DIR *dir);

#ifdef __cplusplus
}
#endif

#endif
