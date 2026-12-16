// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PLIBC_UNISTD_H
#define PLIBC_UNISTD_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

#if defined(__x86_64__)
typedef long ssize_t;
#else
typedef int ssize_t;
#endif
typedef long off_t;
typedef int pid_t;

#ifndef STDIN_FILENO
#define STDIN_FILENO 0
#define STDOUT_FILENO 1
#define STDERR_FILENO 2
#endif

#ifndef PLIBC_SEEK_DEFINED
#define PLIBC_SEEK_DEFINED
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#endif

#ifndef F_OK
#define F_OK 0
#define X_OK 1
#define W_OK 2
#define R_OK 4
#endif

ssize_t read(int fd, void *buffer, size_t count);
ssize_t write(int fd, const void *buffer, size_t count);
int close(int fd);
int pipe(int fds[2]);
int fsync(int fd);
int fdatasync(int fd);
void sync(void);
int dup(int fd);
int dup2(int oldfd, int newfd);
off_t lseek(int fd, off_t offset, int whence);
int truncate(const char *path, off_t length);
int ftruncate(int fd, off_t length);
void *sbrk(long increment);

char *getcwd(char *buffer, size_t size);
int chdir(const char *path);
int fchdir(int fd);
int unlink(const char *path);
int rmdir(const char *path);
int link(const char *old_path, const char *new_path);
int linkat(int old_dirfd, const char *old_path, int new_dirfd,
           const char *new_path, int flags);
int unlinkat(int dirfd, const char *path, int flags);
int symlink(const char *target, const char *link_path);
ssize_t readlink(const char *path, char *buffer, size_t size);
int symlinkat(const char *target, int new_dirfd, const char *link_path);
ssize_t readlinkat(int dirfd, const char *path, char *buffer, size_t size);
int faccessat(int dirfd, const char *path, int mode, int flags);
int access(const char *path, int mode);
int isatty(int fd);
char *ttyname(int fd);
int ttyname_r(int fd, char *buffer, size_t length);
int getpid(void);
pid_t getppid(void);
pid_t getpgrp(void);
int setpgid(pid_t pid, pid_t pgid);
pid_t getpgid(pid_t pid);
pid_t setsid(void);
pid_t getsid(pid_t pid);
int setpgrp(void);
typedef unsigned int uid_t;
typedef unsigned int gid_t;
uid_t getuid(void);
uid_t geteuid(void);
gid_t getgid(void);
gid_t getegid(void);
int setuid(uid_t uid);
int setgid(gid_t gid);
int seteuid(uid_t euid);
int setegid(gid_t egid);
int setreuid(uid_t ruid, uid_t euid);
int setregid(gid_t rgid, gid_t egid);
int setresuid(uid_t ruid, uid_t euid, uid_t suid);
int getresuid(uid_t *ruid, uid_t *euid, uid_t *suid);
int setresgid(gid_t rgid, gid_t egid, gid_t sgid);
int getresgid(gid_t *rgid, gid_t *egid, gid_t *sgid);
int getgroups(int size, gid_t list[]);
int setgroups(size_t size, const gid_t *list);
int fchownat(int dirfd, const char *path, uid_t owner, gid_t group, int flags);
int lchown(const char *path, uid_t owner, gid_t group);
unsigned int sleep(unsigned int seconds);
int usleep(unsigned int microseconds);
unsigned int alarm(unsigned int seconds);
int pause(void);

extern char **environ;

int execvp(const char *path, char *const argv[]);

#ifdef __cplusplus
}
#endif

#endif
