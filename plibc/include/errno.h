#ifndef PLIBC_ERRNO_H
#define PLIBC_ERRNO_H

#ifdef __cplusplus
extern "C" {
#endif

extern int errno;

#define ENOENT 2
#define EIO    5
#define EBADF  9
#define ENOMEM 12
#define EACCES 13
#define EINVAL 22
#define EMFILE 24
#define ENOSPC 28

#ifdef __cplusplus
}
#endif

#endif
