// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PLIBC_GRP_H
#define PLIBC_GRP_H

#ifdef __cplusplus
extern "C" {
#endif

#ifndef PLIBC_UID_T_DEFINED
#define PLIBC_UID_T_DEFINED
typedef unsigned int uid_t;
typedef unsigned int gid_t;
#endif

struct group {
    char *gr_name;
    char *gr_passwd;
    gid_t gr_gid;
    char **gr_mem;
};

struct group *getgrnam(const char *name);
struct group *getgrgid(gid_t gid);
struct group *getgrent(void);
void setgrent(void);
void endgrent(void);

#ifdef __cplusplus
}
#endif

#endif
