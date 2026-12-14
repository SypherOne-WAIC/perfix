// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/* Конфигурация TCC для Perfix (i386, статический ELF, plibc). */

#define TCC_VERSION "0.9.28rc"

#define CC_NAME CC_gcc
#define GCC_MAJOR 12
#define GCC_MINOR 2

#define TCC_TARGET_I386 1

#define CONFIG_TCC_STATIC 1
#define CONFIG_TCC_BCHECK 0
#define CONFIG_TCC_BACKTRACE 0
#define CONFIG_TCC_SEMLOCK 0
#define CONFIG_TCC_PREDEFS 1

#define CONFIG_TCCDIR "/usr/lib/tcc"
#define CONFIG_TCC_CRTPREFIX "{B}"
#define CONFIG_TCC_SYSINCLUDEPATHS "{B}/include:/usr/include"
#define CONFIG_TCC_LIBPATHS "{B}:/usr/lib:/lib"
#define CONFIG_TCC_ELFINTERP "-"
#define CONFIG_TCC_SWITCHES ""
#define CONFIG_TRIPLET "i686-perfix"
