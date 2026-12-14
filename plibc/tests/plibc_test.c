// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

// Тестовая программа для plibc.
//
// Проверяет строки и память, форматированный вывод, динамическое
// выделение памяти и файловый ввод-вывод через системные вызовы Perfix.

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int failures;

static void check(int condition, int line, const char *expression) {
    if (!condition) {
        printf("FAIL line %d: %s\n", line, expression);
        failures++;
    }
}

#define CHECK(expression) check((expression), __LINE__, #expression)

static void test_memory(void) {
    char source[32];
    char destination[32];

    memset(source, 'A', sizeof(source));
    source[5] = 0;

    CHECK(memcmp(source, "AAAAA", 5) == 0);

    memset(destination, 0, sizeof(destination));
    memcpy(destination, source, 6);
    CHECK(strcmp(destination, "AAAAA") == 0);

    memcpy(source, "abcdef", 7);
    memmove(source + 2, source, 5);
    CHECK(memcmp(source, "ababcde", 7) == 0);

    memset(destination, 0x7f, 8);
    CHECK((unsigned char)destination[0] == 0x7f);
    CHECK((unsigned char)destination[7] == 0x7f);

    printf("memory: ok\n");
}

static void test_strings(void) {
    char buffer[32] = {0};

    CHECK(strlen("") == 0);
    CHECK(strlen("Perfix") == 6);
    CHECK(strcmp("abc", "abc") == 0);
    CHECK(strcmp("abc", "abd") < 0);
    CHECK(strcmp("abd", "abc") > 0);
    CHECK(strncmp("abcdef", "abcxyz", 3) == 0);
    CHECK(strncmp("abcdef", "abcxyz", 4) < 0);

    strcpy(buffer, "hello");
    CHECK(strcmp(buffer, "hello") == 0);

    strcat(buffer, ", world");
    CHECK(strcmp(buffer, "hello, world") == 0);

    memset(buffer, 'x', sizeof(buffer));
    buffer[31] = 0;
    strncpy(buffer, "abc", 5);
    CHECK(buffer[0] == 'a' && buffer[1] == 'b' && buffer[2] == 'c');
    CHECK(buffer[3] == 0 && buffer[4] == 0);

    CHECK(strchr("perfix", 'f') != NULL);
    CHECK(strchr("perfix", 'z') == NULL);
    CHECK(strrchr("perfix", 'r') != NULL);

    printf("strings: ok\n");
}

static void test_printf(void) {
    char buffer[128];
    int length;

    length = snprintf(buffer, sizeof(buffer), "%d %u %x %s %c %%", -42, 42u, 0xBEEFu, "str", 'Z');
    CHECK(strcmp(buffer, "-42 42 beef str Z %") == 0);
    CHECK(length == (int)strlen(buffer));

    length = snprintf(buffer, 8, "%d", 123456789);
    CHECK(length == 9);
    CHECK(strcmp(buffer, "1234567") == 0);

    snprintf(buffer, sizeof(buffer), "%08d", 42);
    CHECK(strcmp(buffer, "00000042") == 0);

    snprintf(buffer, sizeof(buffer), "%-5s|", "ab");
    CHECK(strcmp(buffer, "ab   |") == 0);

    snprintf(buffer, sizeof(buffer), "%p", (void *)0x1234);
    CHECK(strcmp(buffer, "0x1234") == 0);

    printf("printf: ok\n");
}

static void test_alloc(void) {
    char *block = malloc(16);
    int *numbers = calloc(8, sizeof(int));
    int index;

    CHECK(block != NULL);
    CHECK(numbers != NULL);

    strcpy(block, "plibc");
    CHECK(strcmp(block, "plibc") == 0);

    for (index = 0; index < 8; index++) {
        CHECK(numbers[index] == 0);
        numbers[index] = index * index;
    }

    block = realloc(block, 64);
    CHECK(block != NULL);
    CHECK(strcmp(block, "plibc") == 0);

    strcpy(block + 32, "realloc");
    CHECK(strcmp(block + 32, "realloc") == 0);

    free(block);
    free(numbers);

    block = malloc(1024 * 1024);
    CHECK(block != NULL);

    if (block != NULL) {
        block[0] = 'x';
        block[1024 * 1024 - 1] = 'y';
        CHECK(block[0] == 'x' && block[1024 * 1024 - 1] == 'y');
    }

    free(block);

    printf("alloc: ok\n");
}

static void test_files(void) {
    static const char message[] = "Hello, Perfix file I/O!";
    char buffer[64];
    int fd;
    ssize_t written;
    ssize_t read_length;

    fd = open("plibc_test.txt", O_CREAT | O_TRUNC | O_RDWR);
    CHECK(fd >= 0);

    if (fd < 0) {
        printf("files: open for write failed (errno=%d)\n", errno);
        return;
    }

    written = write(fd, message, sizeof(message) - 1);
    CHECK(written == (ssize_t)(sizeof(message) - 1));

    CHECK(lseek(fd, 0, SEEK_SET) == 0);

    memset(buffer, 0, sizeof(buffer));
    read_length = read(fd, buffer, sizeof(buffer) - 1);
    CHECK(read_length == (ssize_t)(sizeof(message) - 1));
    CHECK(strcmp(buffer, message) == 0);

    CHECK(close(fd) == 0);

    fd = open("plibc_test.txt", O_RDONLY);
    CHECK(fd >= 0);

    if (fd >= 0) {
        memset(buffer, 0, sizeof(buffer));
        read_length = read(fd, buffer, sizeof(buffer) - 1);
        CHECK(read_length == (ssize_t)(sizeof(message) - 1));
        CHECK(strcmp(buffer, message) == 0);
        CHECK(close(fd) == 0);
    }

    fd = open("plibc_test.txt", O_WRONLY | O_APPEND);
    CHECK(fd >= 0);

    if (fd >= 0) {
        CHECK(write(fd, "++", 2) == 2);
        CHECK(close(fd) == 0);
    }

    fd = open("plibc_test.txt", O_RDONLY);
    CHECK(fd >= 0);

    if (fd >= 0) {
        memset(buffer, 0, sizeof(buffer));
        read_length = read(fd, buffer, sizeof(buffer) - 1);
        CHECK(read_length == (ssize_t)(sizeof(message) - 1 + 2));
        CHECK(strcmp(buffer, "Hello, Perfix file I/O!++") == 0);
        CHECK(close(fd) == 0);
    }

    printf("files: ok\n");
}

int main(int argc, char **argv) {
    printf("plibc test: argc=%d argv[0]=%s\n", argc, argv[0]);

    test_memory();
    test_strings();
    test_printf();
    test_alloc();
    test_files();

    if (failures == 0) {
        printf("ALL TESTS PASSED\n");
        return 0;
    }

    printf("FAILURES: %d\n", failures);
    return 1;
}
