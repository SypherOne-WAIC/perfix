// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PLIBC_SYS_FSUID_H
#define PLIBC_SYS_FSUID_H

#include <unistd.h>

#ifdef __cplusplus
extern "C" {
#endif

int setfsuid(uid_t fsuid);
int setfsgid(gid_t fsgid);

#ifdef __cplusplus
}
#endif

#endif
