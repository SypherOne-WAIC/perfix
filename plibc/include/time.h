// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PLIBC_TIME_H
#define PLIBC_TIME_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef long time_t;
typedef long clock_t;

#define CLOCKS_PER_SEC 1000000L

struct tm {
    int tm_sec;
    int tm_min;
    int tm_hour;
    int tm_mday;
    int tm_mon;
    int tm_year;
    int tm_wday;
    int tm_yday;
    int tm_isdst;
};

struct timespec {
    time_t tv_sec;
    long tv_nsec;
};

time_t time(time_t *result);
clock_t clock(void);
int nanosleep(const struct timespec *request, struct timespec *remaining);
double difftime(time_t later, time_t earlier);
struct tm *localtime(const time_t *value);
struct tm *gmtime(const time_t *value);
time_t mktime(struct tm *value);
char *asctime(const struct tm *value);
char *ctime(const time_t *value);
size_t strftime(char *buffer, size_t size, const char *format,
                const struct tm *value);
void tzset(void);
extern char *tzname[2];
extern long timezone;
extern int daylight;

#ifdef __cplusplus
}
#endif

#endif
