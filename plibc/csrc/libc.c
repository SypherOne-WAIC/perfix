// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/*
 * plibc: FILE-потоки, форматированный вывод и небольшие функции libc,
 * которым нужен C (varargs, double, qsort).
 *
 * Собирается gcc -m32 -ffreestanding и добавляется в libplibc.a.
 */

#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <setjmp.h>
#include <signal.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>
#include <utime.h>

/* ------------------------------------------------------------------ */
/* FILE                                                                */

#define FILE_READ  0x01
#define FILE_WRITE 0x02
#define FILE_EOF   0x04
#define FILE_ERR   0x08

struct _PlibcFile {
    int fd;
    int flags;
    int ungot;
    int buffered;
    unsigned int length;
    unsigned char buffer[BUFSIZ];
};

char **environ;

static FILE standard_input = { 0, FILE_READ, -1, 0, 0, { 0 } };
static FILE standard_output = { 1, FILE_WRITE, -1, 0, 0, { 0 } };
static FILE standard_error = { 2, FILE_WRITE, -1, 0, 0, { 0 } };

FILE *stdin = &standard_input;
FILE *stdout = &standard_output;
FILE *stderr = &standard_error;

static int write_all(int fd, const void *data, size_t length)
{
    const unsigned char *bytes = data;

    while (length > 0) {
        long written = write(fd, bytes, length);

        if (written < 0) {
            return -1;
        }

        if (written == 0) {
            break;
        }

        bytes += written;
        length -= (size_t)written;
    }

    return 0;
}

static int flush_file(FILE *file)
{
    if (file == NULL || file->length == 0) {
        return 0;
    }

    if (write_all(file->fd, file->buffer, file->length) < 0) {
        file->flags |= FILE_ERR;
        file->length = 0;
        return -1;
    }

    file->length = 0;
    return 0;
}

static int file_put(FILE *file, int character)
{
    if (file == NULL || !(file->flags & FILE_WRITE)) {
        errno = EBADF;
        return EOF;
    }

    if (file->length >= sizeof(file->buffer) && flush_file(file) < 0) {
        return EOF;
    }

    file->buffer[file->length++] = (unsigned char)character;
    return (unsigned char)character;
}

int fputc(int character, FILE *file)
{
    return file_put(file, character);
}

int putc(int character, FILE *file)
{
    return file_put(file, character);
}

int putchar(int character)
{
    return fputc(character, stdout);
}

int puts(const char *string)
{
    if (string == NULL) {
        errno = EINVAL;
        return -1;
    }

    if (fputs(string, stdout) < 0) {
        return -1;
    }

    if (fputc('\n', stdout) < 0) {
        return -1;
    }

    return 0;
}

int fputs(const char *string, FILE *file)
{
    if (string == NULL || file == NULL) {
        errno = EINVAL;
        return EOF;
    }

    while (*string != '\0') {
        if (file_put(file, *string++) == EOF) {
            return EOF;
        }
    }

    return 0;
}

int fflush(FILE *file)
{
    if (file == NULL) {
        int result = 0;

        result |= flush_file(stdin);
        result |= flush_file(stdout);
        result |= flush_file(stderr);
        return result;
    }

    return flush_file(file);
}

static FILE *make_file(int fd, const char *mode)
{
    FILE *file = malloc(sizeof(FILE));

    if (file == NULL) {
        errno = ENOMEM;
        return NULL;
    }

    file->fd = fd;
    file->flags = 0;
    file->ungot = -1;
    file->buffered = 1;
    file->length = 0;

    if (mode == NULL) {
        mode = "r";
    }

    if (strchr(mode, 'r') != NULL) {
        file->flags |= FILE_READ;
    }

    if (strchr(mode, 'w') != NULL || strchr(mode, 'a') != NULL) {
        file->flags |= FILE_WRITE;
    }

    if (strchr(mode, '+') != NULL) {
        file->flags |= FILE_READ | FILE_WRITE;
    }

    return file;
}

static int open_mode(const char *mode)
{
    int append = strchr(mode, 'a') != NULL;
    int plus = strchr(mode, '+') != NULL;

    if (append) {
        return plus ? O_RDWR | O_CREAT | O_APPEND
                    : O_WRONLY | O_CREAT | O_APPEND;
    }

    if (strchr(mode, 'w') != NULL) {
        return plus ? O_RDWR | O_CREAT | O_TRUNC
                    : O_WRONLY | O_CREAT | O_TRUNC;
    }

    return plus ? O_RDWR : O_RDONLY;
}

FILE *fopen(const char *path, const char *mode)
{
    int fd;
    FILE *file;

    if (path == NULL || mode == NULL || mode[0] == '\0') {
        errno = EINVAL;
        return NULL;
    }

    fd = open(path, open_mode(mode), 0666);

    if (fd < 0) {
        return NULL;
    }

    file = make_file(fd, mode);

    if (file == NULL) {
        close(fd);
    }

    return file;
}

FILE *fdopen(int fd, const char *mode)
{
    if (fd < 0) {
        errno = EBADF;
        return NULL;
    }

    return make_file(fd, mode);
}

static void reset_file(FILE *file, int fd, const char *mode)
{
    file->fd = fd;
    file->flags = 0;
    file->ungot = -1;
    file->length = 0;

    if (strchr(mode, 'r') != NULL) {
        file->flags |= FILE_READ;
    }

    if (strchr(mode, 'w') != NULL || strchr(mode, 'a') != NULL) {
        file->flags |= FILE_WRITE;
    }

    if (strchr(mode, '+') != NULL) {
        file->flags |= FILE_READ | FILE_WRITE;
    }
}

FILE *freopen(const char *path, const char *mode, FILE *file)
{
    int fd;

    if (file == NULL || mode == NULL) {
        errno = EINVAL;
        return NULL;
    }

    flush_file(file);

    if (path == NULL) {
        reset_file(file, file->fd, mode);
        return file;
    }

    fd = open(path, open_mode(mode), 0666);

    if (fd < 0) {
        return NULL;
    }

    if (file != stdin && file != stdout && file != stderr) {
        close(file->fd);
    }

    reset_file(file, fd, mode);
    return file;
}

int fclose(FILE *file)
{
    int result = 0;

    if (file == NULL) {
        errno = EBADF;
        return EOF;
    }

    result = flush_file(file);

    if (file != stdin && file != stdout && file != stderr) {
        if (close(file->fd) < 0) {
            result = -1;
        }

        free(file);
    }

    return result;
}

static int read_byte(FILE *file)
{
    unsigned char byte;
    long count;

    if (file == NULL || !(file->flags & FILE_READ)) {
        errno = EBADF;
        return EOF;
    }

    if (file->ungot >= 0) {
        int value = file->ungot;

        file->ungot = -1;
        return value;
    }

    count = read(file->fd, &byte, 1);

    if (count == 1) {
        return byte;
    }

    if (count == 0) {
        file->flags |= FILE_EOF;
    } else {
        file->flags |= FILE_ERR;
    }

    return EOF;
}

int fgetc(FILE *file)
{
    return read_byte(file);
}

int getc(FILE *file)
{
    return read_byte(file);
}

int getchar(void)
{
    return read_byte(stdin);
}

int ungetc(int character, FILE *file)
{
    if (file == NULL || character == EOF) {
        return EOF;
    }

    file->ungot = (unsigned char)character;
    file->flags &= ~FILE_EOF;
    return (unsigned char)character;
}

char *fgets(char *buffer, int size, FILE *file)
{
    int index = 0;

    if (buffer == NULL || size <= 0 || file == NULL) {
        errno = EINVAL;
        return NULL;
    }

    while (index + 1 < size) {
        int character = read_byte(file);

        if (character == EOF) {
            if (index == 0) {
                return NULL;
            }

            break;
        }

        buffer[index++] = (char)character;

        if (character == '\n') {
            break;
        }
    }

    buffer[index] = '\0';
    return buffer;
}

size_t fread(void *buffer, size_t size, size_t count, FILE *file)
{
    size_t total;
    size_t done = 0;
    unsigned char *bytes = buffer;
    int first = 1;

    if (size == 0 || count == 0) {
        return 0;
    }

    if (file == NULL || !(file->flags & FILE_READ)) {
        errno = EBADF;
        return 0;
    }

    total = size * count;

    if (file->ungot >= 0) {
        bytes[done++] = (unsigned char)file->ungot;
        file->ungot = -1;
    }

    while (done < total) {
        long result = read(file->fd, bytes + done, total - done);

        if (result < 0) {
            file->flags |= FILE_ERR;
            break;
        }

        if (result == 0) {
            file->flags |= FILE_EOF;
            break;
        }

        done += (size_t)result;
        first = 0;
    }

    (void)first;
    return done / size;
}

size_t fwrite(const void *buffer, size_t size, size_t count, FILE *file)
{
    size_t total = size * count;
    const unsigned char *bytes = buffer;
    size_t done = 0;

    if (size == 0 || count == 0) {
        return 0;
    }

    if (file == NULL || !(file->flags & FILE_WRITE)) {
        errno = EBADF;
        return 0;
    }

    while (done < total) {
        if (file->length >= sizeof(file->buffer) && flush_file(file) < 0) {
            break;
        }

        if (file->length == 0 && total - done >= sizeof(file->buffer)) {
            size_t chunk = total - done;

            if (write_all(file->fd, bytes + done, chunk) < 0) {
                file->flags |= FILE_ERR;
                break;
            }

            done += chunk;
            continue;
        }

        file->buffer[file->length++] = bytes[done++];
    }

    if (file->flags & FILE_ERR) {
        return done / size;
    }

    return count;
}

int fseek(FILE *file, long offset, int whence)
{
    if (file == NULL) {
        errno = EBADF;
        return -1;
    }

    flush_file(file);
    file->flags &= ~(FILE_EOF | FILE_ERR);
    file->ungot = -1;

    if (lseek(file->fd, offset, whence) < 0) {
        file->flags |= FILE_ERR;
        return -1;
    }

    return 0;
}

long ftell(FILE *file)
{
    if (file == NULL) {
        errno = EBADF;
        return -1;
    }

    flush_file(file);
    return (long)lseek(file->fd, 0, SEEK_CUR);
}

void rewind(FILE *file)
{
    fseek(file, 0, SEEK_SET);
    if (file != NULL) {
        file->flags &= ~(FILE_EOF | FILE_ERR);
    }
}

int feof(FILE *file)
{
    return file != NULL && (file->flags & FILE_EOF) != 0;
}

int ferror(FILE *file)
{
    return file != NULL && (file->flags & FILE_ERR) != 0;
}

void clearerr(FILE *file)
{
    if (file != NULL) {
        file->flags &= ~(FILE_EOF | FILE_ERR);
    }
}

int fileno(FILE *file)
{
    return file == NULL ? -1 : file->fd;
}

/* ------------------------------------------------------------------ */
/* Форматирование                                                      */

struct format_output {
    void (*put)(void *context, char character);
    void *context;
    unsigned int count;
    unsigned int limit;
    int overflow;
};

static void format_put(struct format_output *output, char character)
{
    if (output->count < output->limit) {
        output->put(output->context, character);
    } else {
        output->overflow = 1;
    }

    output->count++;
}

static void format_pad(struct format_output *output, int count, char character)
{
    while (count-- > 0) {
        format_put(output, character);
    }
}

static void format_number(struct format_output *output, unsigned long long value,
                          int negative, unsigned int base, int upper,
                          int width, int left, int zero, int plus, int space,
                          int alternate, int precision)
{
    const char *digits = upper ? "0123456789ABCDEF" : "0123456789abcdef";
    char buffer[64];
    int length = 0;
    int zeros = 0;
    int prefix = 0;
    int sign = 0;
    int pad;

    if (value == 0 && precision == 0) {
        length = 0;
    } else if (value == 0) {
        buffer[length++] = '0';
    } else {
        while (value > 0 && length < (int)sizeof(buffer)) {
            buffer[length++] = digits[value % base];
            value /= base;
        }
    }

    if (precision > length) {
        zeros = precision - length;
    }

    if (alternate && base == 16 && (length + zeros) > 0) {
        prefix = 2;
    } else if (alternate && base == 8 && length > 0 && buffer[length - 1] != '0') {
        prefix = 1;
    }

    if (negative) {
        sign = '-';
    } else if (plus) {
        sign = '+';
    } else if (space) {
        sign = ' ';
    }

    pad = width - length - zeros - prefix - (sign != 0);

    if (!left && !(zero && precision < 0)) {
        format_pad(output, pad, ' ');
    }

    if (sign != 0) {
        format_put(output, (char)sign);
    }

    if (prefix == 2) {
        format_put(output, '0');
        format_put(output, upper ? 'X' : 'x');
    } else if (prefix == 1) {
        format_put(output, '0');
    }

    if (!left && zero && precision < 0) {
        format_pad(output, pad, '0');
    }

    format_pad(output, zeros, '0');

    while (length > 0) {
        format_put(output, buffer[--length]);
    }

    if (left) {
        format_pad(output, pad, ' ');
    }
}

static void format_float(struct format_output *output, double value, int width,
                         int left, int zero, int plus, int space,
                         int precision)
{
    char buffer[64];
    int length = 0;
    int negative = 0;
    unsigned long long integer;
    unsigned long long fraction;
    unsigned long long scale = 1;
    int index;

    if (precision < 0) {
        precision = 6;
    }

    if (precision > 18) {
        precision = 18;
    }

    if (value < 0) {
        negative = 1;
        value = -value;
    }

    integer = (unsigned long long)value;
    value -= (double)integer;

    for (index = 0; index < precision; index++) {
        scale *= 10;
    }

    fraction = (unsigned long long)(value * (double)scale + 0.5);

    if (fraction >= scale) {
        fraction = 0;
        integer++;
    }

    if (precision > 0) {
        for (index = 0; index < precision; index++) {
            buffer[length++] = (char)('0' + fraction % 10);
            fraction /= 10;
        }

        buffer[length++] = '.';
    }

    do {
        buffer[length++] = (char)('0' + integer % 10);
        integer /= 10;
    } while (integer > 0 && length < (int)sizeof(buffer));

    if (negative) {
        buffer[length++] = '-';
    } else if (plus) {
        buffer[length++] = '+';
    } else if (space) {
        buffer[length++] = ' ';
    }

    if (!left && !zero) {
        format_pad(output, width - length, ' ');
    }

    if (!left && zero) {
        int pad = width - length;

        if (pad > 0 && buffer[length - 1] == '-') {
            format_put(output, '-');
            length--;
            pad--;
        }

        format_pad(output, pad, '0');
    }

    while (length > 0) {
        format_put(output, buffer[--length]);
    }

    if (left) {
        format_pad(output, width - (int)output->count, ' ');
    }
}

static void format_value(struct format_output *output, const char *format,
                         va_list arguments)
{
    const char *cursor = format;

    while (*cursor != '\0') {
        int left = 0;
        int zero = 0;
        int plus = 0;
        int space = 0;
        int alternate = 0;
        int width = 0;
        int precision = -1;
        int length = 0;
        char specifier;

        if (*cursor != '%') {
            format_put(output, *cursor++);
            continue;
        }

        cursor++;

        for (;;) {
            if (*cursor == '-') {
                left = 1;
            } else if (*cursor == '0') {
                zero = 1;
            } else if (*cursor == '+') {
                plus = 1;
            } else if (*cursor == ' ') {
                space = 1;
            } else if (*cursor == '#') {
                alternate = 1;
            } else {
                break;
            }

            cursor++;
        }

        if (*cursor == '*') {
            width = va_arg(arguments, int);
            if (width < 0) {
                left = 1;
                width = -width;
            }
            cursor++;
        } else {
            while (*cursor >= '0' && *cursor <= '9') {
                width = width * 10 + (*cursor++ - '0');
            }
        }

        if (*cursor == '.') {
            cursor++;
            precision = 0;

            if (*cursor == '*') {
                precision = va_arg(arguments, int);
                cursor++;

                if (precision < 0) {
                    precision = -1;
                }
            } else {
                while (*cursor >= '0' && *cursor <= '9') {
                    precision = precision * 10 + (*cursor++ - '0');
                }
            }
        }

        if (*cursor == 'h') {
            cursor++;
            length = 1;
            if (*cursor == 'h') {
                cursor++;
            }
        } else if (*cursor == 'l') {
            cursor++;
            length = 2;
            if (*cursor == 'l') {
                cursor++;
                length = 3;
            }
        } else if (*cursor == 'z' || *cursor == 't' || *cursor == 'j') {
            cursor++;
            length = 4;
        }

        specifier = *cursor;

        if (specifier == '\0') {
            break;
        }

        cursor++;

        switch (specifier) {
        case '%':
            format_put(output, '%');
            break;

        case 'c': {
            int character = va_arg(arguments, int);

            if (!left) {
                format_pad(output, width - 1, ' ');
            }

            format_put(output, (char)character);

            if (left) {
                format_pad(output, width - 1, ' ');
            }
            break;
        }

        case 's': {
            const char *string = va_arg(arguments, const char *);
            int size;

            if (string == NULL) {
                string = "(null)";
            }

            size = (int)strlen(string);

            if (precision >= 0 && size > precision) {
                size = precision;
            }

            if (!left) {
                format_pad(output, width - size, ' ');
            }

            while (size-- > 0) {
                format_put(output, *string++);
            }

            if (left) {
                format_pad(output, width - (int)strlen(string), ' ');
            }
            break;
        }

        case 'd':
        case 'i': {
            long long value;

            if (length == 3) {
                value = va_arg(arguments, long long);
            } else if (length == 2 || length == 4) {
                value = va_arg(arguments, long);
            } else {
                value = va_arg(arguments, int);
            }

            if (value < 0) {
                format_number(output, (unsigned long long)(-(value + 1)) + 1, 1,
                              10, 0, width, left, zero, plus, space, alternate,
                              precision);
            } else {
                format_number(output, (unsigned long long)value, 0, 10, 0,
                              width, left, zero, plus, space, alternate,
                              precision);
            }
            break;
        }

        case 'u':
        case 'o':
        case 'x':
        case 'X': {
            unsigned long long value;
            unsigned int base = specifier == 'o' ? 8
                              : (specifier == 'u' ? 10 : 16);

            if (length == 3) {
                value = va_arg(arguments, unsigned long long);
            } else if (length == 2 || length == 4) {
                value = va_arg(arguments, unsigned long);
            } else {
                value = va_arg(arguments, unsigned int);
            }

            format_number(output, value, 0, base, specifier == 'X', width,
                          left, zero, 0, 0, alternate, precision);
            break;
        }

        case 'p': {
            void *pointer = va_arg(arguments, void *);

            format_number(output, (unsigned long)pointer, 0, 16, 0, width,
                          left, zero, 0, 0, 1, precision);
            break;
        }

        case 'f':
        case 'F':
        case 'g':
        case 'G':
        case 'e':
        case 'E': {
            double value = va_arg(arguments, double);
            format_float(output, value, width, left, zero, plus, space,
                         precision);
            break;
        }

        default:
            format_put(output, '%');
            format_put(output, specifier);
            break;
        }
    }
}

struct buffer_output {
    char *buffer;
    size_t size;
};

static void buffer_put(void *context, char character)
{
    struct buffer_output *output = context;
    size_t position = output->size;

    output->buffer[position] = character;
    output->size++;
}

struct file_output {
    FILE *file;
};

static void format_file_put(void *context, char character)
{
    struct file_output *output = context;

    file_put(output->file, (unsigned char)character);
}

int vsnprintf(char *buffer, size_t size, const char *format, va_list args)
{
    struct buffer_output context;
    struct format_output output;

    context.buffer = buffer;
    context.size = 0;

    output.put = buffer_put;
    output.context = &context;
    output.count = 0;
    output.limit = size > 0 ? (unsigned int)(size - 1) : 0;
    output.overflow = 0;

    format_value(&output, format, args);

    if (size > 0) {
        size_t stored = context.size < size ? context.size : size - 1;
        buffer[stored] = '\0';
    }

    return (int)output.count;
}

int vsprintf(char *buffer, const char *format, va_list args)
{
    return vsnprintf(buffer, (size_t)-1, format, args);
}

int snprintf(char *buffer, size_t size, const char *format, ...)
{
    va_list args;
    int result;

    va_start(args, format);
    result = vsnprintf(buffer, size, format, args);
    va_end(args);
    return result;
}

int sprintf(char *buffer, const char *format, ...)
{
    va_list args;
    int result;

    va_start(args, format);
    result = vsprintf(buffer, format, args);
    va_end(args);
    return result;
}

int vfprintf(FILE *file, const char *format, va_list args)
{
    struct file_output context;
    struct format_output output;

    if (file == NULL) {
        errno = EBADF;
        return -1;
    }

    context.file = file;
    output.put = format_file_put;
    output.context = &context;
    output.count = 0;
    output.limit = (unsigned int)-1;
    output.overflow = 0;

    format_value(&output, format, args);

    /* Стандартные потоки не буферизуем между вызовами: exit() не умеет
       сбрасывать буферы, а порядок вывода важен. */
    if (file == stdout || file == stderr) {
        flush_file(file);
    }

    return (int)output.count;
}

int fprintf(FILE *file, const char *format, ...)
{
    va_list args;
    int result;

    va_start(args, format);
    result = vfprintf(file, format, args);
    va_end(args);
    return result;
}

int vprintf(const char *format, va_list args)
{
    return vfprintf(stdout, format, args);
}

int printf(const char *format, ...)
{
    va_list args;
    int result;

    va_start(args, format);
    result = vfprintf(stdout, format, args);
    va_end(args);
    return result;
}

int vdprintf(int fd, const char *format, va_list args)
{
    FILE *file;
    int result;

    if (fd < 0) {
        errno = EBADF;
        return -1;
    }

    file = fdopen(fd, "w");

    if (file == NULL) {
        return -1;
    }

    result = vfprintf(file, format, args);
    flush_file(file);
    free(file);
    return result;
}

int dprintf(int fd, const char *format, ...)
{
    va_list args;
    int result;

    va_start(args, format);
    result = vdprintf(fd, format, args);
    va_end(args);
    return result;
}

/* ------------------------------------------------------------------ */
/* 64-битное деление без libgcc                                        */

unsigned long long __udivmoddi4(unsigned long long numerator,
                                unsigned long long denominator,
                                unsigned long long *remainder)
{
    unsigned long long quotient = 0;
    unsigned long long rest = 0;
    int bit;

    if (denominator == 0) {
        if (remainder != NULL) {
            *remainder = 0;
        }

        return 0;
    }

    for (bit = 63; bit >= 0; bit--) {
        rest = (rest << 1) | ((numerator >> bit) & 1);

        if (rest >= denominator) {
            rest -= denominator;
            quotient |= 1ULL << bit;
        }
    }

    if (remainder != NULL) {
        *remainder = rest;
    }

    return quotient;
}

/* ------------------------------------------------------------------ */
/* Числа                                                               */

static int digit_value(int character)
{
    if (character >= '0' && character <= '9') {
        return character - '0';
    }

    if (character >= 'a' && character <= 'z') {
        return character - 'a' + 10;
    }

    if (character >= 'A' && character <= 'Z') {
        return character - 'A' + 10;
    }

    return -1;
}

static unsigned long long parse_integer(const char *string, char **end,
                                        int base, int *negative)
{
    const char *cursor = string;
    unsigned long long value = 0;
    int any = 0;
    int sign = 0;

    while (*cursor == ' ' || *cursor == '\t' || *cursor == '\n' ||
           *cursor == '\r' || *cursor == '\f' || *cursor == '\v') {
        cursor++;
    }

    if (*cursor == '+' || *cursor == '-') {
        sign = *cursor == '-';
        cursor++;
    }

    if ((base == 0 || base == 16) && cursor[0] == '0' &&
        (cursor[1] == 'x' || cursor[1] == 'X')) {
        cursor += 2;
        base = 16;
    } else if (base == 0 && cursor[0] == '0') {
        base = 8;
    } else if (base == 0) {
        base = 10;
    }

    for (;;) {
        int digit = digit_value((unsigned char)*cursor);

        if (digit < 0 || digit >= base) {
            break;
        }

        value = value * (unsigned)base + (unsigned)digit;
        any = 1;
        cursor++;
    }

    if (end != NULL) {
        *end = (char *)(any ? cursor : string);
    }

    *negative = sign;
    return value;
}

long strtol(const char *string, char **end, int base)
{
    int negative;
    unsigned long long value = parse_integer(string, end, base, &negative);

    return negative ? -(long)value : (long)value;
}

unsigned long strtoul(const char *string, char **end, int base)
{
    int negative;
    unsigned long long value = parse_integer(string, end, base, &negative);

    return negative ? (unsigned long)-value : (unsigned long)value;
}

long long strtoll(const char *string, char **end, int base)
{
    int negative;
    unsigned long long value = parse_integer(string, end, base, &negative);

    return negative ? -(long long)value : (long long)value;
}

unsigned long long strtoull(const char *string, char **end, int base)
{
    int negative;
    unsigned long long value = parse_integer(string, end, base, &negative);

    return negative ? -value : value;
}

long atol(const char *string)
{
    return strtol(string, NULL, 10);
}

double atof(const char *string)
{
    return strtod(string, NULL);
}

#define MAX_POPEN_STREAMS 16

static struct {
    FILE *file;
    pid_t pid;
} popen_streams[MAX_POPEN_STREAMS];

FILE *popen(const char *command, const char *mode)
{
    int reading;
    int fds[2];
    pid_t pid;
    FILE *file;
    int slot = -1;

    if (command == NULL || mode == NULL ||
        (strcmp(mode, "r") != 0 && strcmp(mode, "w") != 0)) {
        errno = EINVAL;
        return NULL;
    }

    reading = mode[0] == 'r';

    for (int i = 0; i < MAX_POPEN_STREAMS; i++) {
        if (popen_streams[i].file == NULL) {
            slot = i;
            break;
        }
    }

    if (slot < 0) {
        errno = EMFILE;
        return NULL;
    }

    if (pipe(fds) != 0) {
        return NULL;
    }

    pid = fork();

    if (pid < 0) {
        int saved = errno;
        close(fds[0]);
        close(fds[1]);
        errno = saved;
        return NULL;
    }

    if (pid == 0) {
        if (reading) {
            close(fds[0]);
            if (dup2(fds[1], STDOUT_FILENO) < 0) {
                _exit(127);
            }
        } else {
            close(fds[1]);
            if (dup2(fds[0], STDIN_FILENO) < 0) {
                _exit(127);
            }
        }
        if (fds[0] > STDERR_FILENO) {
            close(fds[0]);
        }
        if (fds[1] > STDERR_FILENO) {
            close(fds[1]);
        }
        execl("/bin/sh", "sh", "-c", command, (char *)NULL);
        _exit(127);
    }

    int parent_fd;
    if (reading) {
        close(fds[1]);
        parent_fd = fds[0];
    } else {
        close(fds[0]);
        parent_fd = fds[1];
    }

    file = fdopen(parent_fd, mode);

    if (file == NULL) {
        int saved = errno;
        close(parent_fd);
        while (waitpid(pid, NULL, 0) < 0 && errno == EINTR) {
        }
        errno = saved;
        return NULL;
    }

    popen_streams[slot].file = file;
    popen_streams[slot].pid = pid;
    return file;
}

int pclose(FILE *file)
{
    int slot = -1;

    if (file == NULL) {
        errno = EINVAL;
        return -1;
    }

    for (int i = 0; i < MAX_POPEN_STREAMS; i++) {
        if (popen_streams[i].file == file) {
            slot = i;
            break;
        }
    }

    if (slot < 0) {
        errno = ECHILD;
        return -1;
    }

    pid_t pid = popen_streams[slot].pid;
    popen_streams[slot].file = NULL;
    popen_streams[slot].pid = 0;

    fclose(file);

    int status = 0;
    pid_t waited;

    do {
        waited = waitpid(pid, &status, 0);
    } while (waited < 0 && errno == EINTR);

    if (waited < 0) {
        return -1;
    }

    return status;
}

int system(const char *command)
{
    const char *shell = "/bin/sh";

    if (command == NULL) {
        return access(shell, X_OK) == 0 ? 1 : 0;
    }

    pid_t pid = fork();

    if (pid < 0) {
        return -1;
    }

    if (pid == 0) {
        execl(shell, "sh", "-c", command, (char *)NULL);
        _exit(127);
    }

    int status = 0;
    pid_t waited;

    do {
        waited = waitpid(pid, &status, 0);
    } while (waited < 0 && errno == EINTR);

    if (waited < 0) {
        return -1;
    }

    return status;
}

int sscanf(const char *input, const char *format, ...)
{
    const char *cursor = input;
    va_list arguments;
    int assigned = 0;

    if (input == NULL || format == NULL) {
        errno = EINVAL;
        return -1;
    }

    va_start(arguments, format);

    while (*format != '\0') {
        if (*format == ' ' || *format == '\t' || *format == '\n') {
            while (*cursor == ' ' || *cursor == '\t' ||
                   *cursor == '\n' || *cursor == '\r') {
                cursor++;
            }
            format++;
            continue;
        }

        if (*format != '%') {
            if (*cursor != *format) {
                break;
            }
            cursor++;
            format++;
            continue;
        }

        format++;

        if (*format == '%') {
            if (*cursor != '%') {
                break;
            }
            cursor++;
            format++;
            continue;
        }

        while (*format >= '0' && *format <= '9') {
            format++;
        }

        if (*format == 'l' || *format == 'h') {
            format++;
        }

        char *end = NULL;
        char specifier = *format++;

        switch (specifier) {
        case 'd': {
            long value = strtol(cursor, &end, 10);
            if (end == cursor) {
                goto done;
            }
            *va_arg(arguments, int *) = (int)value;
            cursor = end;
            assigned++;
            break;
        }

        case 'i': {
            long value = strtol(cursor, &end, 0);
            if (end == cursor) {
                goto done;
            }
            *va_arg(arguments, int *) = (int)value;
            cursor = end;
            assigned++;
            break;
        }

        case 'x':
        case 'X': {
            unsigned long value = strtoul(cursor, &end, 16);
            if (end == cursor) {
                goto done;
            }
            *va_arg(arguments, unsigned int *) = (unsigned int)value;
            cursor = end;
            assigned++;
            break;
        }

        case 'o': {
            unsigned long value = strtoul(cursor, &end, 8);
            if (end == cursor) {
                goto done;
            }
            *va_arg(arguments, unsigned int *) = (unsigned int)value;
            cursor = end;
            assigned++;
            break;
        }

        case 'u': {
            unsigned long value = strtoul(cursor, &end, 10);
            if (end == cursor) {
                goto done;
            }
            *va_arg(arguments, unsigned int *) = (unsigned int)value;
            cursor = end;
            assigned++;
            break;
        }

        case 'f':
        case 'F':
        case 'g':
        case 'G':
        case 'e':
        case 'E': {
            double value = strtod(cursor, &end);
            if (end == cursor) {
                goto done;
            }
            *va_arg(arguments, double *) = value;
            cursor = end;
            assigned++;
            break;
        }

        case 's': {
            while (*cursor == ' ' || *cursor == '\t' ||
                   *cursor == '\n' || *cursor == '\r') {
                cursor++;
            }

            if (*cursor == '\0') {
                goto done;
            }

            char *output = va_arg(arguments, char *);

            while (*cursor != '\0' && *cursor != ' ' && *cursor != '\t' &&
                   *cursor != '\n' && *cursor != '\r') {
                *output++ = *cursor++;
            }

            *output = '\0';
            assigned++;
            break;
        }

        default:
            goto done;
        }
    }

done:
    va_end(arguments);
    return assigned;
}

long double ldexpl(long double value, int exponent)
{
    while (exponent > 0) {
        value *= 2.0L;
        exponent--;
    }

    while (exponent < 0) {
        value /= 2.0L;
        exponent++;
    }

    return value;
}

double ldexp(double value, int exponent)
{
    return (double)ldexpl((long double)value, exponent);
}

float ldexpf(float value, int exponent)
{
    return (float)ldexpl((long double)value, exponent);
}

double strtod(const char *string, char **end)
{
    const char *cursor = string;
    double sign = 1.0;
    double value = 0.0;
    double scale = 0.1;
    int any = 0;

    while (*cursor == ' ' || *cursor == '\t' || *cursor == '\n') {
        cursor++;
    }

    if (*cursor == '+' || *cursor == '-') {
        if (*cursor == '-') {
            sign = -1.0;
        }
        cursor++;
    }

    while (*cursor >= '0' && *cursor <= '9') {
        value = value * 10.0 + (*cursor++ - '0');
        any = 1;
    }

    if (*cursor == '.') {
        cursor++;

        while (*cursor >= '0' && *cursor <= '9') {
            value += (*cursor++ - '0') * scale;
            scale *= 0.1;
            any = 1;
        }
    }

    if (any && (*cursor == 'e' || *cursor == 'E')) {
        const char *mark = cursor;
        int exponent = 0;
        int negative = 0;

        cursor++;

        if (*cursor == '+' || *cursor == '-') {
            negative = *cursor == '-';
            cursor++;
        }

        while (*cursor >= '0' && *cursor <= '9') {
            exponent = exponent * 10 + (*cursor++ - '0');
        }

        if (cursor == mark + 1) {
            cursor = mark;
        } else {
            while (exponent-- > 0) {
                value = negative ? value / 10.0 : value * 10.0;
            }
        }
    }

    if (end != NULL) {
        *end = (char *)(any ? cursor : string);
    }

    return sign * value;
}

float strtof(const char *string, char **end)
{
    return (float)strtod(string, end);
}

long double strtold(const char *string, char **end)
{
    return (long double)strtod(string, end);
}

/* ------------------------------------------------------------------ */
/* ctype, qsort, мелочи                                                */

#define CTYPE_LOWER 0x01
#define CTYPE_UPPER 0x02
#define CTYPE_DIGIT 0x04
#define CTYPE_SPACE 0x08
#define CTYPE_PUNCT 0x10
#define CTYPE_CNTRL 0x20
#define CTYPE_HEX   0x40
#define CTYPE_PRINT 0x80

static unsigned char ctype_flags(int character)
{
    unsigned int value = (unsigned int)character & 0xFF;
    unsigned char flags = 0;

    if (value >= 'a' && value <= 'z') {
        flags |= CTYPE_LOWER | CTYPE_PRINT;
    }
    if (value >= 'A' && value <= 'Z') {
        flags |= CTYPE_UPPER | CTYPE_PRINT;
    }
    if (value >= '0' && value <= '9') {
        flags |= CTYPE_DIGIT | CTYPE_HEX | CTYPE_PRINT;
    }
    if (value >= 'a' && value <= 'f') {
        flags |= CTYPE_HEX;
    }
    if (value >= 'A' && value <= 'F') {
        flags |= CTYPE_HEX;
    }
    if (value == ' ' || (value >= '\t' && value <= '\r')) {
        flags |= CTYPE_SPACE;
    }
    if (value < 0x20 || value == 0x7F) {
        flags |= CTYPE_CNTRL;
    }
    if (value >= 0x21 && value <= 0x7E && !(flags & (CTYPE_LOWER | CTYPE_UPPER | CTYPE_DIGIT))) {
        flags |= CTYPE_PUNCT | CTYPE_PRINT;
    }
    if (value == ' ') {
        flags |= CTYPE_PRINT;
    }

    return flags;
}

int isalnum(int c) { return (ctype_flags(c) & (CTYPE_LOWER | CTYPE_UPPER | CTYPE_DIGIT)) != 0; }
int isalpha(int c) { return (ctype_flags(c) & (CTYPE_LOWER | CTYPE_UPPER)) != 0; }
int isblank(int c) { return c == ' ' || c == '\t'; }
int iscntrl(int c) { return (ctype_flags(c) & CTYPE_CNTRL) != 0; }
int isdigit(int c) { return (ctype_flags(c) & CTYPE_DIGIT) != 0; }
int isgraph(int c) { return c > ' ' && c < 0x7F; }
int islower(int c) { return (ctype_flags(c) & CTYPE_LOWER) != 0; }
int isprint(int c) { return (ctype_flags(c) & CTYPE_PRINT) != 0; }
int ispunct(int c) { return (ctype_flags(c) & CTYPE_PUNCT) != 0; }
int isspace(int c) { return (ctype_flags(c) & CTYPE_SPACE) != 0; }
int isupper(int c) { return (ctype_flags(c) & CTYPE_UPPER) != 0; }
int isxdigit(int c) { return (ctype_flags(c) & CTYPE_HEX) != 0; }

int tolower(int c)
{
    return (c >= 'A' && c <= 'Z') ? c + ('a' - 'A') : c;
}

int toupper(int c)
{
    return (c >= 'a' && c <= 'z') ? c - ('a' - 'A') : c;
}

static void swap_bytes(unsigned char *left, unsigned char *right, size_t width)
{
    size_t index;

    for (index = 0; index < width; index++) {
        unsigned char temporary = left[index];
        left[index] = right[index];
        right[index] = temporary;
    }
}

void qsort(void *base, size_t count, size_t width,
           int (*compare)(const void *, const void *))
{
    unsigned char *bytes = base;
    size_t index;

    if (base == NULL || compare == NULL || width == 0 || count < 2) {
        return;
    }

    /* Простая сортировка вставками: массивы TCC невелики. */
    for (index = 1; index < count; index++) {
        size_t position = index;

        while (position > 0 &&
               compare(bytes + (position - 1) * width,
                       bytes + position * width) > 0) {
            swap_bytes(bytes + (position - 1) * width,
                       bytes + position * width, width);
            position--;
        }
    }
}

void *bsearch(const void *key, const void *base, size_t count, size_t width,
              int (*compare)(const void *, const void *))
{
    const unsigned char *bytes = base;
    size_t low = 0;
    size_t high = count;

    while (low < high) {
        size_t middle = low + (high - low) / 2;
        int result = compare(key, bytes + middle * width);

        if (result == 0) {
            return (void *)(bytes + middle * width);
        }

        if (result < 0) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }

    return NULL;
}

char *getenv(const char *name)
{
    size_t length;
    char **entry;

    if (name == NULL || environ == NULL) {
        return NULL;
    }

    length = strlen(name);

    for (entry = environ; *entry != NULL; entry++) {
        if (strncmp(*entry, name, length) == 0 && (*entry)[length] == '=') {
            return *entry + length + 1;
        }
    }

    return NULL;
}

/* ------------------------------------------------------------------ */
/* Строки, которых нет в Rust-части                                    */

size_t strnlen(const char *string, size_t maximum)
{
    size_t length = 0;

    while (length < maximum && string[length] != '\0') {
        length++;
    }

    return length;
}

char *strstr(const char *haystack, const char *needle)
{
    size_t length;

    if (haystack == NULL || needle == NULL) {
        return NULL;
    }

    length = strlen(needle);

    if (length == 0) {
        return (char *)haystack;
    }

    while (*haystack != '\0') {
        if (strncmp(haystack, needle, length) == 0) {
            return (char *)haystack;
        }

        haystack++;
    }

    return NULL;
}

char *strpbrk(const char *string, const char *accept)
{
    while (string != NULL && *string != '\0') {
        if (accept != NULL && strchr(accept, *string) != NULL) {
            return (char *)string;
        }

        string++;
    }

    return NULL;
}

char *strdup(const char *string)
{
    size_t length;
    char *copy;

    if (string == NULL) {
        return NULL;
    }

    length = strlen(string) + 1;
    copy = malloc(length);

    if (copy != NULL) {
        memcpy(copy, string, length);
    }

    return copy;
}

char *strndup(const char *string, size_t maximum)
{
    size_t length = strnlen(string, maximum);
    char *copy = malloc(length + 1);

    if (copy != NULL) {
        memcpy(copy, string, length);
        copy[length] = '\0';
    }

    return copy;
}

char *strerror(int error)
{
    switch (error) {
    case 0: return "Success";
    case EPERM: return "Operation not permitted";
    case ENOENT: return "No such file or directory";
    case EIO: return "Input/output error";
    case ENOEXEC: return "Exec format error";
    case EBADF: return "Bad file descriptor";
    case EAGAIN: return "Resource temporarily unavailable";
    case ENOMEM: return "Cannot allocate memory";
    case EACCES: return "Permission denied";
    case EEXIST: return "File exists";
    case ENODEV: return "No such device";
    case ENOTDIR: return "Not a directory";
    case EISDIR: return "Is a directory";
    case EINVAL: return "Invalid argument";
    case EMFILE: return "Too many open files";
    case ENOSPC: return "No space left on device";
    case EPIPE: return "Broken pipe";
    case ERANGE: return "Numerical result out of range";
    default: return "Unknown error";
    }
}

void perror(const char *prefix)
{
    int error = errno;

    if (prefix != NULL && *prefix != '\0') {
        fprintf(stderr, "%s: %s\n", prefix, strerror(error));
    } else {
        fprintf(stderr, "%s\n", strerror(error));
    }
}

/* ------------------------------------------------------------------ */
/* Время, каталоги, память                                             */

static struct tm time_value;

static int64_t tm_floor_div(int64_t value, int64_t divisor)
{
    int64_t quotient = value / divisor;
    int64_t remainder = value % divisor;

    if (remainder != 0 && ((remainder < 0) != (divisor < 0))) {
        quotient--;
    }

    return quotient;
}

static int64_t tm_floor_mod(int64_t value, int64_t divisor)
{
    return value - tm_floor_div(value, divisor) * divisor;
}

static int tm_is_leap(int64_t year)
{
    return (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
}

static int tm_month_length(int64_t year, int month)
{
    static const int lengths[12] = {
        31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31
    };

    if (month < 0 || month > 11) {
        return 30;
    }

    return lengths[month] + (month == 1 && tm_is_leap(year));
}

static int64_t tm_days_from_civil(int64_t year, int month, int day)
{
    int64_t y = year - (month <= 2 ? 1 : 0);
    int64_t era = tm_floor_div(y, 400);
    int64_t yoe = y - era * 400;
    int64_t mp = month + (month > 2 ? -3 : 9);
    int64_t doy = (153 * mp + 2) / 5 + day - 1;
    int64_t doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;

    return era * 146097 + doe - 719468;
}

static void tm_civil_from_days(int64_t days, int64_t *year, int *month, int *day)
{
    int64_t z = days + 719468;
    int64_t era = tm_floor_div(z, 146097);
    int64_t doe = z - era * 146097;
    int64_t yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    int64_t y = yoe + era * 400;
    int64_t doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    int64_t mp = (5 * doy + 2) / 153;
    int64_t d = doy - (153 * mp + 2) / 5 + 1;
    int64_t m = mp + (mp < 10 ? 3 : -9);

    y += (m <= 2 ? 1 : 0);
    *year = y;
    *month = (int)m;
    *day = (int)d;
}

static void tm_from_seconds(int64_t seconds, struct tm *out)
{
    int64_t days = tm_floor_div(seconds, 86400);
    int64_t remainder = seconds - days * 86400;
    int64_t year = 0;
    int month = 1;
    int day = 1;

    tm_civil_from_days(days, &year, &month, &day);
    out->tm_sec = (int)(remainder % 60);
    out->tm_min = (int)((remainder / 60) % 60);
    out->tm_hour = (int)(remainder / 3600);
    out->tm_mday = day;
    out->tm_mon = month - 1;
    out->tm_year = (int)(year - 1900);
    out->tm_wday = (int)tm_floor_mod(days + 4, 7);
    out->tm_yday = (int)(days - tm_days_from_civil(year, 1, 1));
    out->tm_isdst = 0;
}

double difftime(time_t later, time_t earlier)
{
    return (double)((int64_t)later - (int64_t)earlier);
}

struct tm *gmtime(const time_t *value)
{
    int64_t seconds = value == NULL ? 0 : (int64_t)*value;

    tm_from_seconds(seconds, &time_value);
    return &time_value;
}

struct tm *localtime(const time_t *value)
{
    return gmtime(value);
}

time_t mktime(struct tm *value)
{
    int64_t year;
    int64_t month;
    int64_t year_adjust;
    int normalized_month;
    int64_t days;
    int64_t seconds;
    time_t result;

    if (value == NULL) {
        errno = EINVAL;
        return (time_t)-1;
    }

    year = (int64_t)value->tm_year + 1900;
    month = value->tm_mon;
    year_adjust = tm_floor_div(month, 12);
    year += year_adjust;
    normalized_month = (int)(month - year_adjust * 12);
    days = tm_days_from_civil(year, normalized_month + 1, 1) +
        ((int64_t)value->tm_mday - 1);
    seconds = days * 86400 +
        (int64_t)value->tm_hour * 3600 +
        (int64_t)value->tm_min * 60 +
        (int64_t)value->tm_sec;
    result = (time_t)seconds;

    if ((int64_t)result != seconds) {
        errno = EOVERFLOW;
        return (time_t)-1;
    }

    tm_from_seconds(seconds, value);
    return result;
}

static const char *const tm_short_weekdays[7] = {
    "Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"
};
static const char *const tm_long_weekdays[7] = {
    "Sunday", "Monday", "Tuesday", "Wednesday",
    "Thursday", "Friday", "Saturday"
};
static const char *const tm_short_months[12] = {
    "Jan", "Feb", "Mar", "Apr", "May", "Jun",
    "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"
};
static const char *const tm_long_months[12] = {
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December"
};

struct tm_format_output {
    char *buffer;
    size_t size;
    size_t length;
    int overflow;
};

static void tm_format_char(struct tm_format_output *out, char value)
{
    if (out->length + 1 < out->size) {
        out->buffer[out->length] = value;
    } else {
        out->overflow = 1;
    }

    out->length++;
}

static void tm_format_text(struct tm_format_output *out, const char *text)
{
    while (*text != '\0') {
        tm_format_char(out, *text++);
    }
}

static void tm_format_number(struct tm_format_output *out, int64_t value,
                             int width, char pad)
{
    char digits[32];
    int length = 0;
    int negative = value < 0;
    uint64_t magnitude = negative ? (uint64_t)(-(value + 1)) + 1 :
                                   (uint64_t)value;

    if (magnitude == 0) {
        digits[length++] = '0';
    }

    while (magnitude > 0) {
        digits[length++] = (char)('0' + magnitude % 10);
        magnitude /= 10;
    }

    if (negative) {
        tm_format_char(out, '-');
    }

    while (length < width) {
        tm_format_char(out, pad);
        width--;
    }

    while (length > 0) {
        tm_format_char(out, digits[--length]);
    }
}

static const char *tm_weekday_name(int wday, int long_name)
{
    if (wday < 0 || wday > 6) {
        return "???";
    }

    return long_name ? tm_long_weekdays[wday] : tm_short_weekdays[wday];
}

static const char *tm_month_name(int month, int long_name)
{
    if (month < 0 || month > 11) {
        return "???";
    }

    return long_name ? tm_long_months[month] : tm_short_months[month];
}

static int tm_iso_week(const struct tm *value, int64_t *iso_year)
{
    int64_t year = (int64_t)value->tm_year + 1900;
    int weekday_monday = (value->tm_wday + 6) % 7;
    int64_t thursday = (int64_t)value->tm_yday - weekday_monday + 3;

    if (thursday < 0) {
        year--;
        thursday += tm_is_leap(year) ? 366 : 365;
    } else {
        int64_t year_days = tm_is_leap(year) ? 366 : 365;

        if (thursday >= year_days) {
            thursday -= year_days;
            year++;
        }
    }

    *iso_year = year;
    return (int)(thursday / 7) + 1;
}

static size_t tm_strftime_impl(char *buffer, size_t size,
                               const char *format, const struct tm *value)
{
    struct tm_format_output out;

    out.buffer = buffer;
    out.size = size;
    out.length = 0;
    out.overflow = 0;

    if (buffer == NULL || size == 0 || format == NULL || value == NULL) {
        return 0;
    }

    while (*format != '\0') {
        char specifier;

        if (*format != '%') {
            tm_format_char(&out, *format++);
            continue;
        }

        format++;

        if (*format == 'E' || *format == 'O') {
            format++;
        }

        specifier = *format;

        if (specifier == '\0') {
            out.overflow = 1;
            break;
        }

        format++;

        switch (specifier) {
        case 'a':
            tm_format_text(&out, tm_weekday_name(value->tm_wday, 0));
            break;
        case 'A':
            tm_format_text(&out, tm_weekday_name(value->tm_wday, 1));
            break;
        case 'b':
        case 'h':
            tm_format_text(&out, tm_month_name(value->tm_mon, 0));
            break;
        case 'B':
            tm_format_text(&out, tm_month_name(value->tm_mon, 1));
            break;
        case 'c':
            tm_format_text(&out, tm_weekday_name(value->tm_wday, 0));
            tm_format_char(&out, ' ');
            tm_format_text(&out, tm_month_name(value->tm_mon, 0));
            tm_format_char(&out, ' ');
            tm_format_number(&out, value->tm_mday, 2, ' ');
            tm_format_char(&out, ' ');
            tm_format_number(&out, value->tm_hour, 2, '0');
            tm_format_char(&out, ':');
            tm_format_number(&out, value->tm_min, 2, '0');
            tm_format_char(&out, ':');
            tm_format_number(&out, value->tm_sec, 2, '0');
            tm_format_char(&out, ' ');
            tm_format_number(&out, (int64_t)value->tm_year + 1900, 4, '0');
            break;
        case 'C':
            tm_format_number(&out,
                tm_floor_div((int64_t)value->tm_year + 1900, 100), 2, '0');
            break;
        case 'd':
            tm_format_number(&out, value->tm_mday, 2, '0');
            break;
        case 'D':
            tm_format_number(&out, value->tm_mon + 1, 2, '0');
            tm_format_char(&out, '/');
            tm_format_number(&out, value->tm_mday, 2, '0');
            tm_format_char(&out, '/');
            tm_format_number(&out, tm_floor_mod(value->tm_year + 1900, 100), 2, '0');
            break;
        case 'e':
            tm_format_number(&out, value->tm_mday, 2, ' ');
            break;
        case 'F':
            tm_format_number(&out, (int64_t)value->tm_year + 1900, 4, '0');
            tm_format_char(&out, '-');
            tm_format_number(&out, value->tm_mon + 1, 2, '0');
            tm_format_char(&out, '-');
            tm_format_number(&out, value->tm_mday, 2, '0');
            break;
        case 'g': {
            int64_t iso_year = 0;

            tm_iso_week(value, &iso_year);
            tm_format_number(&out, tm_floor_mod(iso_year, 100), 2, '0');
            break;
        }
        case 'G': {
            int64_t iso_year = 0;

            tm_iso_week(value, &iso_year);
            tm_format_number(&out, iso_year, 4, '0');
            break;
        }
        case 'H':
            tm_format_number(&out, value->tm_hour, 2, '0');
            break;
        case 'I': {
            int hour = value->tm_hour % 12;

            if (hour == 0) {
                hour = 12;
            }
            tm_format_number(&out, hour, 2, '0');
            break;
        }
        case 'j':
            tm_format_number(&out, value->tm_yday + 1, 3, '0');
            break;
        case 'k':
            tm_format_number(&out, value->tm_hour, 2, ' ');
            break;
        case 'l': {
            int hour = value->tm_hour % 12;

            if (hour == 0) {
                hour = 12;
            }
            tm_format_number(&out, hour, 2, ' ');
            break;
        }
        case 'm':
            tm_format_number(&out, value->tm_mon + 1, 2, '0');
            break;
        case 'M':
            tm_format_number(&out, value->tm_min, 2, '0');
            break;
        case 'n':
            tm_format_char(&out, '\n');
            break;
        case 'p':
            tm_format_text(&out, value->tm_hour < 12 ? "AM" : "PM");
            break;
        case 'P':
            tm_format_text(&out, value->tm_hour < 12 ? "am" : "pm");
            break;
        case 'r': {
            int hour = value->tm_hour % 12;

            if (hour == 0) {
                hour = 12;
            }
            tm_format_number(&out, hour, 2, '0');
            tm_format_char(&out, ':');
            tm_format_number(&out, value->tm_min, 2, '0');
            tm_format_char(&out, ':');
            tm_format_number(&out, value->tm_sec, 2, '0');
            tm_format_char(&out, ' ');
            tm_format_text(&out, value->tm_hour < 12 ? "AM" : "PM");
            break;
        }
        case 'R':
            tm_format_number(&out, value->tm_hour, 2, '0');
            tm_format_char(&out, ':');
            tm_format_number(&out, value->tm_min, 2, '0');
            break;
        case 's': {
            struct tm copy = *value;
            time_t epoch = mktime(&copy);

            tm_format_number(&out, (int64_t)epoch, 1, '0');
            break;
        }
        case 'S':
            tm_format_number(&out, value->tm_sec, 2, '0');
            break;
        case 't':
            tm_format_char(&out, '\t');
            break;
        case 'T':
            tm_format_number(&out, value->tm_hour, 2, '0');
            tm_format_char(&out, ':');
            tm_format_number(&out, value->tm_min, 2, '0');
            tm_format_char(&out, ':');
            tm_format_number(&out, value->tm_sec, 2, '0');
            break;
        case 'u':
            tm_format_number(&out, value->tm_wday == 0 ? 7 : value->tm_wday, 1, '0');
            break;
        case 'U':
            tm_format_number(&out,
                (value->tm_yday + 7 - value->tm_wday) / 7, 2, '0');
            break;
        case 'V': {
            int64_t iso_year = 0;

            tm_format_number(&out, tm_iso_week(value, &iso_year), 2, '0');
            break;
        }
        case 'w':
            tm_format_number(&out, value->tm_wday, 1, '0');
            break;
        case 'W': {
            int weekday_monday = (value->tm_wday + 6) % 7;

            tm_format_number(&out,
                (value->tm_yday + 7 - weekday_monday) / 7, 2, '0');
            break;
        }
        case 'x':
            tm_format_number(&out, value->tm_mon + 1, 2, '0');
            tm_format_char(&out, '/');
            tm_format_number(&out, value->tm_mday, 2, '0');
            tm_format_char(&out, '/');
            tm_format_number(&out, tm_floor_mod(value->tm_year + 1900, 100), 2, '0');
            break;
        case 'X':
            tm_format_number(&out, value->tm_hour, 2, '0');
            tm_format_char(&out, ':');
            tm_format_number(&out, value->tm_min, 2, '0');
            tm_format_char(&out, ':');
            tm_format_number(&out, value->tm_sec, 2, '0');
            break;
        case 'y':
            tm_format_number(&out, tm_floor_mod(value->tm_year + 1900, 100), 2, '0');
            break;
        case 'Y':
            tm_format_number(&out, (int64_t)value->tm_year + 1900, 4, '0');
            break;
        case 'z':
            tm_format_text(&out, "+0000");
            break;
        case 'Z':
            tm_format_text(&out, "UTC");
            break;
        case '%':
            tm_format_char(&out, '%');
            break;
        default:
            tm_format_char(&out, '%');
            tm_format_char(&out, specifier);
            break;
        }
    }

    if (out.overflow || out.length + 1 > out.size) {
        buffer[0] = '\0';
        return 0;
    }

    buffer[out.length] = '\0';
    return out.length;
}

size_t strftime(char *buffer, size_t size, const char *format,
                const struct tm *value)
{
    return tm_strftime_impl(buffer, size, format, value);
}

char *asctime(const struct tm *value)
{
    static char result[32];
    char temporary[64];
    size_t length;

    if (value == NULL) {
        errno = EINVAL;
        return NULL;
    }

    length = tm_strftime_impl(temporary, sizeof(temporary),
        "%a %b %e %H:%M:%S %Y\n", value);

    if (length == 0 || length >= sizeof(result)) {
        result[0] = '\0';
        return result;
    }

    memcpy(result, temporary, length + 1);
    return result;
}

char *ctime(const time_t *value)
{
    return asctime(localtime(value));
}

char *tzname[2] = { "UTC", "UTC" };
long timezone = 0;
int daylight = 0;

void tzset(void)
{
    tzname[0] = "UTC";
    tzname[1] = "UTC";
    timezone = 0;
    daylight = 0;
}

#ifdef __aarch64__
extern int __plibc_gettimeofday(unsigned long *seconds,
                                unsigned long *micros);
#else
extern int __plibc_gettimeofday(unsigned int *seconds,
                                unsigned int *micros);
#endif

int gettimeofday(struct timeval *value, void *timezone)
{
#ifdef __aarch64__
    unsigned long seconds = 0;
    unsigned long micros = 0;
#else
    unsigned int seconds = 0;
    unsigned int micros = 0;
#endif

    (void)timezone;

    if (value == NULL) {
        return 0;
    }

    if (__plibc_gettimeofday(&seconds, &micros) != 0) {
        return -1;
    }

    value->tv_sec = (long)seconds;
    value->tv_usec = (long)micros;

    return 0;
}

int settimeofday(const struct timeval *value, const void *timezone)
{
    (void)value;
    (void)timezone;
    return 0;
}

#ifndef __i386__
char *getcwd(char *buffer, size_t size)
{

    if (buffer == NULL) {
        buffer = malloc(size > 0 ? size : 2);
    }

    if (buffer == NULL) {
        errno = ENOMEM;
        return NULL;
    }

    if (size < 2) {
        errno = ERANGE;
        return NULL;
    }

    buffer[0] = '/';
    buffer[1] = '\0';
    return buffer;
}

#endif /* !__i386__ */

char *realpath(const char *path, char *resolved)
{
    size_t length;
    char *copy;

    if (path == NULL) {
        errno = EINVAL;
        return NULL;
    }

    length = strlen(path) + 1;

    if (resolved != NULL) {
        memcpy(resolved, path, length);
        return resolved;
    }

    copy = malloc(length);

    if (copy != NULL) {
        memcpy(copy, path, length);
    }

    return copy;
}

#ifndef __i386__
int chdir(const char *path)
{

    (void)path;
    return 0;
}

#endif

#ifndef __i386__
int unlink(const char *path)
{

    (void)path;
    return 0;
}

#endif

#ifndef __i386__
int rmdir(const char *path)
{

    (void)path;
    return 0;
}

#endif

int remove(const char *path)
{

    (void)path;
    return 0;
}

#ifndef __i386__
int rename(const char *old_path, const char *new_path)
{
    (void)old_path;
    (void)new_path;
    return -1;
}

int truncate(const char *path, off_t length)
{
    (void)path;
    (void)length;
    errno = ENOSYS;
    return -1;
}

int ftruncate(int fd, off_t length)
{
    (void)fd;
    (void)length;
    errno = ENOSYS;
    return -1;
}

int renameat(int old_dirfd, const char *old_path, int new_dirfd,
             const char *new_path)
{
    (void)old_dirfd;
    (void)old_path;
    (void)new_dirfd;
    (void)new_path;
    errno = ENOSYS;
    return -1;
}

int unlinkat(int dirfd, const char *path, int flags)
{
    (void)dirfd;
    (void)path;
    (void)flags;
    errno = ENOSYS;
    return -1;
}

int linkat(int old_dirfd, const char *old_path, int new_dirfd,
           const char *new_path, int flags)
{
    (void)old_dirfd;
    (void)old_path;
    (void)new_dirfd;
    (void)new_path;
    (void)flags;
    errno = ENOSYS;
    return -1;
}

int symlinkat(const char *target, int new_dirfd, const char *link_path)
{
    (void)target;
    (void)new_dirfd;
    (void)link_path;
    errno = ENOSYS;
    return -1;
}

ssize_t readlinkat(int dirfd, const char *path, char *buffer, size_t size)
{
    (void)dirfd;
    (void)path;
    (void)buffer;
    (void)size;
    errno = ENOSYS;
    return -1;
}

int fstatat(int dirfd, const char *path, struct stat *buffer, int flags)
{
    (void)dirfd;
    (void)path;
    (void)buffer;
    (void)flags;
    errno = ENOSYS;
    return -1;
}

int statx(int dirfd, const char *path, int flags, unsigned int mask,
          struct statx *buffer)
{
    (void)dirfd;
    (void)path;
    (void)flags;
    (void)mask;
    (void)buffer;
    errno = ENOSYS;
    return -1;
}

int fchmodat(int dirfd, const char *path, mode_t mode, int flags)
{
    (void)dirfd;
    (void)path;
    (void)mode;
    (void)flags;
    errno = ENOSYS;
    return -1;
}

int mkdirat(int dirfd, const char *path, mode_t mode)
{
    (void)dirfd;
    (void)path;
    (void)mode;
    errno = ENOSYS;
    return -1;
}

int fchownat(int dirfd, const char *path, uid_t owner, gid_t group, int flags)
{
    (void)dirfd;
    (void)path;
    (void)owner;
    (void)group;
    (void)flags;
    errno = ENOSYS;
    return -1;
}

int faccessat(int dirfd, const char *path, int mode, int flags)
{
    (void)dirfd;
    (void)path;
    (void)mode;
    (void)flags;
    errno = ENOSYS;
    return -1;
}

int link(const char *old_path, const char *new_path)
{
    (void)old_path;
    (void)new_path;
    errno = ENOSYS;
    return -1;
}

int symlink(const char *target, const char *link_path)
{
    (void)target;
    (void)link_path;
    errno = ENOSYS;
    return -1;
}

ssize_t readlink(const char *path, char *buffer, size_t size)
{
    (void)path;
    (void)buffer;
    (void)size;
    errno = ENOSYS;
    return -1;
}

int fchdir(int fd)
{
    (void)fd;
    errno = ENOSYS;
    return -1;
}

int lchown(const char *path, uid_t owner, gid_t group)
{
    (void)path;
    (void)owner;
    (void)group;
    errno = ENOSYS;
    return -1;
}

int utime(const char *path, const struct utimbuf *times)
{
    (void)path;
    (void)times;
    errno = ENOSYS;
    return -1;
}

int utimes(const char *path, const struct timeval times[2])
{
    (void)path;
    (void)times;
    errno = ENOSYS;
    return -1;
}

int futimesat(int dirfd, const char *path, const struct timeval times[2])
{
    (void)dirfd;
    (void)path;
    (void)times;
    errno = ENOSYS;
    return -1;
}

int utimensat(int dirfd, const char *path,
              const struct timespec times[2], int flags)
{
    (void)dirfd;
    (void)path;
    (void)times;
    (void)flags;
    errno = ENOSYS;
    return -1;
}

int futimens(int fd, const struct timespec times[2])
{
    (void)fd;
    (void)times;
    errno = ENOSYS;
    return -1;
}

DIR *opendir(const char *path)
{
    (void)path;
    errno = ENOSYS;
    return NULL;
}

struct dirent *readdir(DIR *dir)
{
    (void)dir;
    errno = ENOSYS;
    return NULL;
}

int closedir(DIR *dir)
{
    (void)dir;
    errno = ENOSYS;
    return -1;
}

void rewinddir(DIR *dir)
{
    (void)dir;
    errno = ENOSYS;
}

void seekdir(DIR *dir, long location)
{
    (void)dir;
    (void)location;
    errno = ENOSYS;
}

long telldir(DIR *dir)
{
    (void)dir;
    errno = ENOSYS;
    return -1;
}
#endif

#ifndef __i386__
int access(const char *path, int mode)
{
    (void)mode;

    if (path == NULL) {
        errno = EINVAL;
        return -1;
    }

    {
        int fd = open(path, O_RDONLY, 0);

        if (fd < 0) {
            return -1;
        }

        close(fd);
    }

    return 0;
}
#endif

#ifndef __i386__
int isatty(int fd)
{
    return fd >= 0 && fd <= 2;
}

int ioctl(int fd, unsigned long request, ...)
{
    (void)fd;
    (void)request;
    errno = ENOTTY;
    return -1;
}

int tcgetattr(int fd, struct termios *termios_p)
{
    (void)fd;
    (void)termios_p;
    errno = ENOTTY;
    return -1;
}

int tcsetattr(int fd, int optional_actions, const struct termios *termios_p)
{
    (void)fd;
    (void)optional_actions;
    (void)termios_p;
    errno = ENOTTY;
    return -1;
}

int tcdrain(int fd)
{
    (void)fd;
    errno = ENOTTY;
    return -1;
}

int tcflush(int fd, int queue_selector)
{
    (void)fd;
    (void)queue_selector;
    errno = ENOTTY;
    return -1;
}

int tcflow(int fd, int action)
{
    (void)fd;
    (void)action;
    errno = ENOTTY;
    return -1;
}

pid_t tcgetpgrp(int fd)
{
    (void)fd;
    errno = ENOTTY;
    return -1;
}

int tcsetpgrp(int fd, pid_t pgrp)
{
    (void)fd;
    (void)pgrp;
    errno = ENOTTY;
    return -1;
}

speed_t cfgetospeed(const struct termios *termios_p)
{
    (void)termios_p;
    return 0;
}

speed_t cfgetispeed(const struct termios *termios_p)
{
    (void)termios_p;
    return 0;
}

int cfsetospeed(struct termios *termios_p, speed_t speed)
{
    (void)termios_p;
    (void)speed;
    errno = ENOSYS;
    return -1;
}

int cfsetispeed(struct termios *termios_p, speed_t speed)
{
    (void)termios_p;
    (void)speed;
    errno = ENOSYS;
    return -1;
}

char *ttyname(int fd)
{
    if (isatty(fd)) {
        return "/dev/tty";
    }

    errno = ENOTTY;
    return NULL;
}

int ttyname_r(int fd, char *buffer, size_t length)
{
    static const char name[] = "/dev/tty";

    if (buffer == NULL) {
        return EINVAL;
    }

    if (!isatty(fd)) {
        return ENOTTY;
    }

    if (length < sizeof(name)) {
        return ERANGE;
    }

    memcpy(buffer, name, sizeof(name));
    return 0;
}
#endif

#ifndef __i386__
int getpid(void)
{
    return 1;
}

int getppid(void)
{
    return 0;
}

int getpgrp(void)
{
    return 0;
}

int setpgid(int pid, int pgid)
{
    (void)pid;
    (void)pgid;
    errno = ENOSYS;
    return -1;
}

int getpgid(int pid)
{
    (void)pid;
    errno = ENOSYS;
    return -1;
}

int setsid(void)
{
    errno = ENOSYS;
    return -1;
}

int getsid(int pid)
{
    (void)pid;
    errno = ENOSYS;
    return -1;
}

int setpgrp(void)
{
    errno = ENOSYS;
    return -1;
}
#endif

int execl(const char *path, const char *arg, ...)
{
    char *argv[256];
    size_t count = 0;
    va_list arguments;

    argv[count++] = (char *)arg;
    if (arg != NULL) {
        va_start(arguments, arg);
        while (count < 255) {
            char *next = va_arg(arguments, char *);
            argv[count++] = next;
            if (next == NULL) {
                break;
            }
        }
        va_end(arguments);
    }

    if (argv[count - 1] != NULL) {
        errno = E2BIG;
        return -1;
    }
    return execv(path, argv);
}

int execlp(const char *file, const char *arg, ...)
{
    char *argv[256];
    size_t count = 0;
    va_list arguments;

    argv[count++] = (char *)arg;
    if (arg != NULL) {
        va_start(arguments, arg);
        while (count < 255) {
            char *next = va_arg(arguments, char *);
            argv[count++] = next;
            if (next == NULL) {
                break;
            }
        }
        va_end(arguments);
    }

    if (argv[count - 1] != NULL) {
        errno = E2BIG;
        return -1;
    }
    return execvp(file, argv);
}

int execle(const char *path, const char *arg, ...)
{
    char *argv[256];
    char *const *envp = NULL;
    size_t count = 0;
    va_list arguments;

    va_start(arguments, arg);
    argv[count++] = (char *)arg;
    if (arg == NULL) {
        envp = va_arg(arguments, char *const *);
    } else {
        while (count < 255) {
            char *next = va_arg(arguments, char *);
            argv[count++] = next;
            if (next == NULL) {
                envp = va_arg(arguments, char *const *);
                break;
            }
        }
    }
    va_end(arguments);

    if (argv[count - 1] != NULL) {
        errno = E2BIG;
        return -1;
    }
    return execve(path, argv, envp);
}

#ifdef __i386__
unsigned int sleep(unsigned int seconds)
{
    struct timespec request;
    struct timespec remaining;

    request.tv_sec = (time_t)seconds;
    request.tv_nsec = 0;

    if (nanosleep(&request, &remaining) == 0) {
        return 0;
    }

    if (errno == EINTR) {
        return (unsigned int)remaining.tv_sec + (remaining.tv_nsec > 0);
    }

    return seconds;
}

int usleep(unsigned int microseconds)
{
    struct timespec request;

    request.tv_sec = (time_t)(microseconds / 1000000U);
    request.tv_nsec = (long)(microseconds % 1000000U) * 1000L;

    if (nanosleep(&request, NULL) == 0) {
        return 0;
    }

    return -1;
}
#else
unsigned int sleep(unsigned int seconds)
{
    (void)seconds;
    return 0;
}

int usleep(unsigned int microseconds)
{
    (void)microseconds;
    return 0;
}
#endif

#ifndef __i386__
int stat(const char *path, struct stat *buffer)
{

    int fd;
    long size;

    if (path == NULL || buffer == NULL) {
        errno = EINVAL;
        return -1;
    }

    fd = open(path, O_RDONLY, 0);

    if (fd < 0) {
        return -1;
    }

    size = (long)lseek(fd, 0, SEEK_END);
    lseek(fd, 0, SEEK_SET);
    close(fd);

    memset(buffer, 0, sizeof(*buffer));
    buffer->st_mode = S_IFREG | 0644;
    buffer->st_nlink = 1;
    buffer->st_size = size < 0 ? 0 : size;
    buffer->st_blksize = 512;
    return 0;
}

#endif

#ifndef __i386__
int fstat(int fd, struct stat *buffer)
{

    long size;

    if (buffer == NULL) {
        errno = EINVAL;
        return -1;
    }

    size = (long)lseek(fd, 0, SEEK_CUR);

    memset(buffer, 0, sizeof(*buffer));
    buffer->st_mode = (fd >= 0 && fd <= 2) ? (S_IFREG | 0666) : (S_IFREG | 0644);
    buffer->st_nlink = 1;
    buffer->st_size = size < 0 ? 0 : size;
    return 0;
}

#endif

#ifndef __i386__
int chmod(const char *path, mode_t mode)
{

    (void)path;
    (void)mode;
    return 0;
}

#endif

#ifndef __i386__
int seteuid(uid_t euid)
{
    (void)euid;
    errno = ENOSYS;
    return -1;
}

int setegid(gid_t egid)
{
    (void)egid;
    errno = ENOSYS;
    return -1;
}

int setreuid(uid_t ruid, uid_t euid)
{
    (void)ruid;
    (void)euid;
    errno = ENOSYS;
    return -1;
}

int setregid(gid_t rgid, gid_t egid)
{
    (void)rgid;
    (void)egid;
    errno = ENOSYS;
    return -1;
}

int setresuid(uid_t ruid, uid_t euid, uid_t suid)
{
    (void)ruid;
    (void)euid;
    (void)suid;
    errno = ENOSYS;
    return -1;
}

int getresuid(uid_t *ruid, uid_t *euid, uid_t *suid)
{
    (void)ruid;
    (void)euid;
    (void)suid;
    errno = ENOSYS;
    return -1;
}

int setresgid(gid_t rgid, gid_t egid, gid_t sgid)
{
    (void)rgid;
    (void)egid;
    (void)sgid;
    errno = ENOSYS;
    return -1;
}

int getresgid(gid_t *rgid, gid_t *egid, gid_t *sgid)
{
    (void)rgid;
    (void)egid;
    (void)sgid;
    errno = ENOSYS;
    return -1;
}

int getgroups(int size, gid_t list[])
{
    (void)size;
    (void)list;
    errno = ENOSYS;
    return -1;
}

int setgroups(size_t size, const gid_t *list)
{
    (void)size;
    (void)list;
    errno = ENOSYS;
    return -1;
}

int setfsuid(uid_t fsuid)
{
    (void)fsuid;
    return 0;
}

int setfsgid(gid_t fsgid)
{
    (void)fsgid;
    return 0;
}

#endif

#ifndef __i386__
int mkdir(const char *path, mode_t mode)
{

    (void)path;
    (void)mode;
    return -1;
}

#endif /* !__i386__ */

void *mmap(void *address, size_t length, int protection, int flags, int fd,
           long offset)
{
    (void)address;
    (void)protection;
    (void)flags;
    (void)fd;
    (void)offset;

    return malloc(length);
}

int munmap(void *address, size_t length)
{
    (void)length;
    free(address);
    return 0;
}

int mprotect(void *address, size_t length, int protection)
{
#if defined(__x86_64__) || defined(__aarch64__)
    /* Плоская модель: страницы уже доступны. */
    (void)address;
    (void)length;
    (void)protection;
    return 0;
#else
    long result;

    __asm__ volatile("int $0x80"
                     : "=a"(result)
                     : "a"(125), "b"(address), "c"(length), "d"(protection)
                     : "memory");

    if (result < 0 && result > -4096) {
        errno = (int)-result;
        return -1;
    }

    return (int)result;
#endif
}

#ifndef __i386__
sighandler_t signal(int number, sighandler_t handler)
{
    (void)number;
    return handler;
}

int raise(int number)
{
    (void)number;
    return 0;
}

int kill(pid_t pid, int signal)
{
    (void)pid;
    (void)signal;
    errno = ENOSYS;
    return -1;
}

int sigaction(int number, const struct sigaction *action,
              struct sigaction *old_action)
{
    (void)number;
    (void)action;
    (void)old_action;
    errno = ENOSYS;
    return -1;
}

int sigprocmask(int how, const sigset_t *set, sigset_t *old_set)
{
    (void)how;
    (void)set;
    (void)old_set;
    errno = ENOSYS;
    return -1;
}

int sigpending(sigset_t *set)
{
    (void)set;
    errno = ENOSYS;
    return -1;
}

int sigemptyset(sigset_t *set)
{
    if (set == NULL) {
        errno = EINVAL;
        return -1;
    }
    *set = 0;
    return 0;
}

int sigfillset(sigset_t *set)
{
    if (set == NULL) {
        errno = EINVAL;
        return -1;
    }
    *set = ~(sigset_t)0;
    return 0;
}

int sigaddset(sigset_t *set, int signal)
{
    if (set == NULL || signal < 1 || signal > 31) {
        errno = EINVAL;
        return -1;
    }
    *set |= (sigset_t)1UL << (unsigned int)(signal - 1);
    return 0;
}

int sigdelset(sigset_t *set, int signal)
{
    if (set == NULL || signal < 1 || signal > 31) {
        errno = EINVAL;
        return -1;
    }
    *set &= ~((sigset_t)1UL << (unsigned int)(signal - 1));
    return 0;
}

int sigismember(const sigset_t *set, int signal)
{
    if (set == NULL || signal < 1 || signal > 31) {
        errno = EINVAL;
        return -1;
    }
    return (*set & ((sigset_t)1UL << (unsigned int)(signal - 1))) != 0;
}

int sigsuspend(const sigset_t *set)
{
    (void)set;
    errno = ENOSYS;
    return -1;
}

unsigned int alarm(unsigned int seconds)
{
    (void)seconds;
    return 0;
}

int pause(void)
{
    errno = ENOSYS;
    return -1;
}

int nanosleep(const struct timespec *request, struct timespec *remaining)
{
    (void)request;
    (void)remaining;
    errno = ENOSYS;
    return -1;
}

pid_t wait4(pid_t pid, int *status, int options, void *rusage)
{
    (void)pid;
    (void)status;
    (void)options;
    (void)rusage;
    errno = ENOSYS;
    return -1;
}

pid_t waitpid(pid_t pid, int *status, int options)
{
    return wait4(pid, status, options, NULL);
}

pid_t wait(int *status)
{
    return wait4(-1, status, 0, NULL);
}

pid_t wait3(int *status, int options, void *rusage)
{
    return wait4(-1, status, options, rusage);
}
#endif

void *dlopen(const char *filename, int flags)
{
    (void)filename;
    (void)flags;
    return NULL;
}

const char *dlerror(void)
{
    return "dynamic loading is not supported";
}

void *dlsym(void *handle, const char *symbol)
{
    (void)handle;
    (void)symbol;
    return NULL;
}

int dlclose(void *handle)
{
    (void)handle;
    return 0;
}

void __plibc_assert_fail(const char *expression, const char *file, int line)
{
    fprintf(stderr, "%s:%d: assertion failed: %s\n",
            file == NULL ? "?" : file, line,
            expression == NULL ? "?" : expression);
    abort();
}
