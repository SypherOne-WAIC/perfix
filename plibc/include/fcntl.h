// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PLIBC_FCNTL_H
#define PLIBC_FCNTL_H

#ifdef __cplusplus
extern "C" {
#endif

#define O_RDONLY 00000000
#define O_WRONLY 00000001
#define O_RDWR   00000002
#define O_ACCMODE 00000003
#define O_CREAT  00000100
#define O_EXCL   00000200
#define O_NOCTTY 00000400
#define O_TRUNC  00001000
#define O_APPEND 00002000
#define O_NONBLOCK 00004000
#define O_DSYNC  00010000
#define O_SYNC   04010000
#define O_CLOEXEC 02000000

#define F_DUPFD 0
#define F_GETFD 1
#define F_SETFD 2
#define F_GETFL 3
#define F_SETFL 4
#define F_DUPFD_CLOEXEC 1030

#define FD_CLOEXEC 1

#define AT_FDCWD           (-100)
#define AT_SYMLINK_NOFOLLOW 0x100
#define AT_EACCESS          0x200
#define AT_REMOVEDIR        0x200
#define AT_SYMLINK_FOLLOW   0x400
#define AT_NO_AUTOMOUNT     0x800
#define AT_EMPTY_PATH       0x1000
#define AT_STATX_SYNC_AS_STAT 0
#define AT_STATX_FORCE_SYNC 0x2000
#define AT_STATX_DONT_SYNC  0x4000

int open(const char *path, int flags, ...);
int openat(int dirfd, const char *path, int flags, ...);
int creat(const char *path, int mode);
int fcntl(int fd, int command, ...);

#ifdef __cplusplus
}
#endif

#endif
