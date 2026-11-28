#ifndef PLIBC_STDIO_H
#define PLIBC_STDIO_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifndef PLIBC_SEEK_DEFINED
#define PLIBC_SEEK_DEFINED
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#endif

#ifndef EOF
#define EOF (-1)
#endif

int printf(const char *format, ...);
int sprintf(char *buffer, const char *format, ...);
int snprintf(char *buffer, size_t size, const char *format, ...);
int putchar(int character);
int puts(const char *string);

#ifdef __cplusplus
}
#endif

#endif
