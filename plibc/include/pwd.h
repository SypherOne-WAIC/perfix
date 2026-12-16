// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PLIBC_PWD_H
#define PLIBC_PWD_H

#ifdef __cplusplus
extern "C" {
#endif

#ifndef PLIBC_UID_T_DEFINED
#define PLIBC_UID_T_DEFINED
typedef unsigned int uid_t;
typedef unsigned int gid_t;
#endif

struct passwd {
    char *pw_name;
    char *pw_passwd;
    uid_t pw_uid;
    gid_t pw_gid;
    char *pw_gecos;
    char *pw_dir;
    char *pw_shell;
};

struct passwd *getpwnam(const char *name);
struct passwd *getpwuid(uid_t uid);
struct passwd *getpwent(void);
void setpwent(void);
void endpwent(void);

#ifdef __cplusplus
}
#endif

#endif
