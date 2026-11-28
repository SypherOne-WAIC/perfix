# Plibc — стандартная C-библиотека Perfix

`plibc` — отдельный `no_std`-крейт, который собирается в статическую
библиотеку `libplibc.a` и предоставляет C-программам минимальный набор
функций стандартной библиотеки: работу со строками и памятью, `printf`,
динамическое выделение памяти и файловый ввод-вывод через системные вызовы
Perfix (`int 0x80`).

Крейт собирается тем же nightly-таргетом, что и ядро:

```bash
cargo +nightly build --release -Z build-std=core \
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

## Реализованные функции

- `string.h`: `memcpy`, `memmove`, `memset`, `memcmp`, `strlen`, `strcmp`,
  `strncmp`, `strcpy`, `strncpy`, `strcat`, `strncat`, `strchr`, `strrchr`.
- `stdio.h`: `printf`, `sprintf`, `snprintf`, `putchar`, `puts`.
- `stdlib.h`: `malloc`, `calloc`, `realloc`, `free`, `exit`, `abort`,
  `atoi`, `abs`.
- `unistd.h`: `read`, `write`, `close`, `lseek`.
- `fcntl.h`: `open` и флаги `O_*`.
- `errno.h`: глобальная переменная `errno` и базовые коды ошибок.

## Системные вызовы

Номера вызовов совпадают с Linux i386:

| Номер | Вызов | Аргументы |
|-------|-------|-----------|
| 1 | `exit` | `ebx` — код возврата |
| 3 | `read` | `ebx` — fd, `ecx` — буфер, `edx` — длина |
| 4 | `write` | `ebx` — fd, `ecx` — буфер, `edx` — длина |
| 5 | `open` | `ebx` — путь, `ecx` — флаги, `edx` — режим |
| 6 | `close` | `ebx` — fd |
| 19 | `lseek` | `ebx` — fd, `ecx` — смещение, `edx` — точка отсчёта |
| 45 | `brk` | `ebx` — новая граница кучи |
