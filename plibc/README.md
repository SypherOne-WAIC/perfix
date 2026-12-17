<!--
  SPDX-License-Identifier: GPL-3.0-or-later
  Copyright (C) 2026 SypherOne WAIC
-->

# Plibc — стандартная C-библиотека Perfix

`plibc` — отдельный `no_std`-крейт, который собирается в статическую
библиотеку `libplibc.a` и предоставляет C-программам минимальный набор
функций стандартной библиотеки: работу со строками и памятью, `printf`,
динамическое выделение памяти и файловый ввод-вывод через системные вызовы
Perfix (`int 0x80`).

Крейт собирается тем же nightly-таргетом, что и ядро:

```bash
cargo +nightly build --release -Z build-std=core -Z json-target-spec \
    --target kernel/i686-perfix.json \
    --manifest-path plibc/Cargo.toml
```

Готовая библиотека появится по пути:

```
plibc/target/i686-perfix/release/libplibc.a
```

Заголовочные файлы находятся в `plibc/include`. Пример сборки C-программы:

```bash
gcc -m32 -ffreestanding -fno-builtin -fno-stack-protector -nostdlib \
    -I plibc/include -c program.c -o program.o

ld -m elf_i386 -static -e _start program.o libplibc.a -o program.elf
```

`_start` предоставляется самой библиотекой: она читает `argc/argv` из
начального стека, вызывает `main` и завершает программу через `exit`.

## C-часть библиотеки

Форматирование с `va_list`, числа с плавающей точкой, `setjmp/longjmp` и
`qsort` неудобно реализовывать в `no_std` Rust, поэтому часть функций
написана на C в `plibc/csrc`. После сборки Rust-крейта их нужно добавить в
архив:

```bash
bash tools/build-plibc.sh          # вся библиотека + тест
# или только C-часть и crt-объекты:
bash tools/build-plibc-csrc.sh
```

Объекты `crt/*.o` используются TCC и другими статическими компоновщиками
как `crt1.o`/`crti.o`/`crtn.o`.

## Реализованные функции

- `string.h`: `memcpy`, `memmove`, `memset`, `memcmp`, `strlen`, `strnlen`,
  `strcmp`, `strncmp`, `strcpy`, `strncpy`, `strcat`, `strncat`, `strchr`,
  `strrchr`, `strstr`, `strpbrk`, `strdup`, `strndup`, `strerror`.
- `stdio.h`: `printf`, `fprintf`, `sprintf`, `snprintf`, `vprintf`,
  `vfprintf`, `vsprintf`, `vsnprintf`, `puts`, `putchar` и потоки
  `FILE`: `fopen`, `fdopen`, `freopen`, `fclose`, `fread`, `fwrite`,
  `fgetc`, `fgets`, `fputc`, `fputs`, `fflush`, `fseek`, `ftell`, `feof`,
  `ferror`, `fileno`, `ungetc`, `popen`, `pclose`.
- `stdlib.h`: `malloc`, `calloc`, `realloc`, `free`, `exit`, `abort`,
  `atoi`, `atol`, `strtol`, `strtoul`, `strtoll`, `strtoull`, `strtod`,
  `getenv`, `setenv`, `unsetenv`, `putenv`, `qsort`, `bsearch`, `system`.
- `unistd.h`: `read`, `write`, `close`, `pipe`, `fsync`, `fdatasync`,
  `sync`, `dup`, `dup2`, `lseek`, `getcwd`, `unlink`,
  `isatty`, `ttyname`, `ttyname_r`, `sleep`, `usleep`, `alarm`, `pause`,
  `getpid`, `getppid`, `getpgrp`, `setpgid`, `getpgid`, `setsid`,
  `getsid`, `setpgrp`, `sysconf`, `pathconf`, `fpathconf`, `confstr`,
  `ctermid`, `getlogin`, `fork`, `execve`, `execv`, `execvp`, `execl`,
  `execlp`, `execle`, `environ` и константы `_SC_*`/`_PC_*`/`_CS_PATH`.
  `execvp` ищет файл по `PATH` (по умолчанию `/bin:/usr/bin`), а
  `setenv`/`unsetenv`/`putenv` изменяют окружение, передаваемое
  `execv`/`execvp` дочерним программам.
- `pwd.h`, `grp.h`: `struct passwd`/`struct group`, `getpwnam`,
  `getpwuid`, `getpwent`, `setpwent`, `endpwent`, `getgrnam`, `getgrgid`,
  `getgrent`, `setgrent`, `endgrent` — чтение `/etc/passwd` и
  `/etc/group` через VFS; `getlogin` возвращает имя по текущему UID
  (для root без `/etc/passwd` — `root`).
- `limits.h`: фактические пределы i386-профиля (`PATH_MAX = 512`,
  `NAME_MAX = 255`, `PIPE_BUF = 1024`) и минимальные гарантии
  `_POSIX_*`.
- `termios.h`, `sys/ioctl.h`: `struct termios`, `struct winsize`, флаги
  и индексы `c_cc`, `ioctl`, `tcgetattr`, `tcsetattr`, `tcdrain`,
  `tcflush`, `tcflow`, `tcgetpgrp`, `tcsetpgrp`,
  `cfgetispeed`/`cfgetospeed`, `cfsetispeed`/`cfsetospeed` (на i386
  работают через syscall 54; на других архитектурах — заглушки).
- `signal.h`: сигналы `SIG*`, `SA_*`, `struct sigaction`, `sigset_t`,
  `signal`, `raise`, `kill`, `sigaction`, `sigprocmask`, `sigpending`,
  `sigemptyset`, `sigfillset`, `sigaddset`, `sigdelset`, `sigismember`,
  `sigsuspend`.
- `time.h`: `time` (Unix-время через syscall 13), `clock` (процессорное
  время через `times`), `nanosleep`, `localtime`/`gmtime`/`mktime`,
  `asctime`/`ctime`, `strftime` и `tzset`/`tzname`/`timezone`/`daylight`
  (часовой пояс пока только UTC).
- `sys/times.h`: `struct tms` и `times`; `sys/resource.h`: `struct rusage`,
  `RUSAGE_SELF`/`RUSAGE_CHILDREN`/`RUSAGE_THREAD` и `getrusage` (на i386
  через системные вызовы 43 и 77; на других архитектурах — заглушки).
- `sys/wait.h`: `wait`, `waitpid`, `wait3`, `wait4`, `WNOHANG`,
  `WUNTRACED`, `WCONTINUED` и макросы `WIF*`/`W*STATUS`/`WTERMSIG`.
- `fcntl.h`: `open`, `openat`, `creat`, `fcntl` (`F_GETFD`/`F_SETFD`,
  `F_GETFL`/`F_SETFL`, `F_DUPFD`/`F_DUPFD_CLOEXEC`), флаги `O_*`
  (`O_CREAT`/`O_EXCL`/`O_TRUNC`/`O_APPEND`/`O_NONBLOCK`/`O_SYNC`/
  `O_DSYNC`/`O_NOCTTY`/`O_CLOEXEC`) и `FD_CLOEXEC`.
- `errno.h`: глобальная переменная `errno` и базовые коды ошибок.
- `ctype.h`, `setjmp.h`, `sys/stat.h`, `sys/mman.h`, `sys/time.h`:
  минимальные реализации, достаточные для TCC и типовых программ.
- `math.h`: `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `exp`,
  `exp2`, `expm1`, `log`, `log2`, `log10`, `log1p`, `pow`, `sqrt`, `fabs`,
  `floor`, `ceil`, `trunc`, `round`, `rint`, `fmod`, `frexp`, `ldexp`,
  `modf`, `hypot`, `fmin`, `fmax`, `copysign` и `float`-обёртки. Реализация
  не зависит от libm и libgcc.
- `pdesk.h`: системные вызовы PDesk SDK, включая `pdesk_draw_pixels()` и
  `pdesk_draw_pixels_ex()` для вывода буфера RGB565/RGB888/XRGB8888.
- `audio.h`: неблокирующий вывод PCM через AC'97 —
  `perfix_audio_write()` и `perfix_audio_stop()`. Формат: 48 кГц,
  16 бит со знаком, стерео (чередующиеся L, R).

## Пользовательская оболочка `/bin/sh`

В `userspace/sh/sh.c` находится минимальная пользовательская оболочка,
собираемая с `plibc` командой `bash tools/build-sh.sh` в
`build/bin/sh.elf`. Она поддерживает `-c`, сценарии, интерактивный ввод,
`;`/`&&`/`||`, конвейеры `|`, перенаправления `<`/`>`/`>>`, кавычки,
`$VAR`/`$?`/`$$` и встроенные `cd`, `pwd`, `echo`, `export`, `unset`,
`exit`, `exec`, `:`, `true`, `false`, `history`, `ls` (опции `-a`, `-l`,
`-1`, `--`). В интерактивном режиме оболочка сама редактирует строку
(стрелки, Home/End, Delete/Backspace, Ctrl+A/E/B/F/K/U/W/L/C/D) и хранит
историю команд текущего сеанса (до 32 строк, Up/Down и `history`).
Управляющих конструкций (`if`/`for`/`while`/функций), glob и фоновых
заданий пока нет; история не сохраняется между запусками.

`system(command)` и `popen(command, mode)` в `plibc` запускают
`/bin/sh -c command`; при сборке установочного ISO i386 установщик
записывает эту оболочку в `/bin/sh` устанавливаемой системы. На
тестовых образах без установки `/bin/sh` нужно положить вручную.

## Системные вызовы

Номера вызовов совпадают с Linux i386:

| Номер | Вызов | Аргументы |
|-------|-------|-----------|
| 1 | `exit` | `ebx` — код возврата |
| 2 | `fork` | — |
| 3 | `read` | `ebx` — fd, `ecx` — буфер, `edx` — длина |
| 4 | `write` | `ebx` — fd, `ecx` — буфер, `edx` — длина |
| 5 | `open` | `ebx` — путь, `ecx` — флаги, `edx` — режим |
| 6 | `close` | `ebx` — fd |
| 8 | `creat` | `ebx` — путь, `ecx` — режим |
| 11 | `execve` | `ebx` — путь, `ecx` — `argv`, `edx` — `envp` |
| 13 | `time` | `ebx` — указатель на `time_t` или `NULL` |
| 19 | `lseek` | `ebx` — fd, `ecx` — смещение, `edx` — точка отсчёта |
| 36 | `sync` | — |
| 43 | `times` | `ebx` — `struct tms` или `NULL` |
| 45 | `brk` | `ebx` — новая граница кучи |
| 54 | `ioctl` | `ebx` — fd, `ecx` — запрос, `edx` — аргумент |
| 77 | `getrusage` | `ebx` — `who`, `ecx` — `struct rusage` |
| 118 | `fsync` | `ebx` — fd |
| 148 | `fdatasync` | `ebx` — fd |

## ABI

- Программа — статический ELF32 `ET_EXEC` для i386. Ядро размещает
  сегменты `PT_LOAD`, обнуляет BSS и передаёт управление точке входа.
- Начальный стек содержит `argc`, `argv`, `envp` и `auxv`. `_start`
  библиотеки передаёт `argc`/`argv` в `main` и вызывает `exit`.
- Системный вызов: `eax` — номер, `ebx`/`ecx`/`edx` — аргументы,
  результат в `eax`. Отрицательный результат означает ошибку (`-1`).
- Дескрипторы `0`/`1`/`2` — консоль. `open` выдаёт дескрипторы начиная
  с `3`; относительные пути разрешаются от текущего каталога оболочки.
- Память под `malloc` берётся из кучи программы: `brk` начинается с
  адреса `0x40000000`, физические страницы отображаются по мере роста.
  Запись в файл буферизуется (до 512 КиБ) и сохраняется при `close`,
  `fsync`/`fdatasync`/`sync` или завершении программы; `O_SYNC` и
  `O_DSYNC` сбрасывают файл после каждой записи.
- Программа работает в ring 3 со своим адресным пространством:
  память и порты ядра из неё недоступны, общение с ядром идёт через
  системные вызовы `int 0x80`. Прямой доступ к оборудованию из ring 3
  невозможен; для старых программ, работающих напрямую с портами,
  остаётся legacy-линия.
