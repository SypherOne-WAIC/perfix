<!--
  SPDX-License-Identifier: GPL-3.0-or-later
  Copyright (C) 2026 SypherOne WAIC
-->

# Perfix и POSIX

Этот документ фиксирует цель, границы и порядок работ по POSIX-совместимости.
Он описывает **план**, а не текущее состояние: Perfix 0.4.x не является
POSIX-совместимой системой и не заявляет такую совместимость.

Текущий экспериментальный прогресс по i386: [`POSIX-RING3.md`](POSIX-RING3.md).

## 1. Целевой профиль

Первая цель — системные интерфейсы POSIX.1-1988 / IEEE 1003.1-1988.
Практическая сверка ведётся по ISO/IEC 9945-1:1990: это та же база с
исправлениями и уточнениями.

Планируемый профиль:

- архитектура: сначала только i386;
- `_POSIX_VERSION = 198808L`;
- `_POSIX_JOB_CONTROL = 1`;
- `_POSIX_SAVED_IDS = 1`;
- `_POSIX_CHOWN_RESTRICTED = 1`;
- `_POSIX_NO_TRUNC = 1`;
- `_POSIX_VDISABLE = 0`;
- ABI системных вызовов: Linux i386 (`int 0x80`), чтобы не писать libc
  с нуля и иметь возможность использовать musl;
- ошибки ядра возвращаются как `-errno`, а не как `-1`;
- libc: musl; `plibc` остаётся временным SDK для старых приложений;
- корневая файловая система: ext2/3/4 с реальными правами;
- exFAT: только данные, без обещания POSIX-прав.

В первую цель **не входят**:

- сокеты;
- pthreads;
- POSIX.1b realtime;
- System V IPC;
- динамическая линковка;
- POSIX.2 (шелл и утилиты) — отдельный следующий этап;
- сертификация The Open Group.

## 2. Что переиспользуется, а что меняется

POSIX-ветка — это не новая ОС с нуля. Это тот же Perfix с новым ядром
выполнения.

### Переиспользуется

- загрузчики, ISO/EFI-сборка, инструменты;
- драйверы VGA/framebuffer, PS/2, ATA/AHCI, USB, RTC, PCI, таймеры;
- сеть, HTTP/TLS, аудио — на первом этапе как службы ядра;
- драйверы ext2/3/4 и exFAT;
- установщик, pfpak, формат пакетов;
- значительная часть PDesk, после выноса за границу ядра или за новый API.

### Меняется

- запуск программ: ring 0 → ring 3;
- адресные пространства: общий identity-map → своё у каждого процесса;
- системные вызовы и соглашение об ошибках;
- процессы, `fork`/`execve`/`wait4`/`_exit`, PID, зомби;
- планировщик: кооперативный → вытесняющий;
- файловые дескрипторы, `cwd`, `uid/gid`, `umask`: глобальные → per-process;
- VFS: whole-file буфер → inode + open file description + offset + refcount;
- проверка прав: только в shell → в VFS;
- каталоги: команды shell → `opendir`/`readdir`;
- сигналы: заглушки → доставка, маски, `sigaction`, `sigreturn`;
- терминал: сырые клавиши → line discipline, `termios`, job control;
- оболочка и команды: ядро → `/bin/sh` в user space;
- `plibc`: временный SDK → musl или другой полноценный libc.

## 3. Модель веток и миграция

### Ветки

- `main` — обычная линия `0.4.x → 0.5.x → 0.6.x`, стабильные релизы;
- `posix-unstable` — долгоживущая интеграционная POSIX-ветка;
- короткие ветки от `posix-unstable`: `posix/ring3`, `posix/process`,
  `posix/vfs`, `posix/signals`, `posix/tty`, `posix/musl`;
- `legacy-0.6` — появится после `0.7.0` как замороженная старая линия.

### Синхронизация

- `main → posix-unstable`: регулярно, после релизов или раз в месяц;
- `posix-unstable → main`: только при выпуске `0.7.0`;
- конфликты в драйверах решаются в пользу `main`;
- конфликты в ядре выполнения решаются в пользу POSIX-архитектуры.

### Переходный период

Пока идёт миграция, репозиторий может собирать два загрузочных образа:

- legacy-ядро — текущий режим с ring 0, shell и старым ABI;
- POSIX-ядро — новый режим с ring 3, процессами и новым ABI.

В GRUB добавляется отдельный пункт меню. Это позволяет не ломать Doom,
PDesk и старые SDK-приложения, тестировать POSIX-ядро на реальной машине
и откатываться без переустановки.

Legacy-режим — временная мера. После `0.7.0` он либо удаляется, либо
остаётся в `legacy-0.6` без развития.

### Совместимость приложений

Старые приложения, собранные под `plibc` и кастомные вызовы, не будут
работать в POSIX-режиме без пересборки или shim-слоя. Это осознанный
архитектурный разрыв:

- старые приложения остаются в legacy-режиме;
- новые собираются против musl и POSIX ABI;
- исходники приложений по возможности сохраняют совместимость через SDK.

## 4. Этапы

### Этап 0. Профиль, тесты, ABI

- зафиксировать профиль и чек-лист функций;
- определить структуры `stat`, `termios`, `sigaction`, `dirent`;
- определить соглашение `-errno` и `copy_from_user`/`copy_to_user`;
- подготовить QEMU-образ и раннер тестов;
- не заявлять POSIX-совместимость до прохождения чек-листа.

### Этап 1. Ring 3 и вертикальный срез

- пользовательские code/data сегменты в GDT;
- TSS и отдельный стек ядра;
- `int 0x80` с DPL=3;
- 4 КиБ user-страницы, U/S-биты, page fault handler;
- загрузка ELF в отдельное адресное пространство;
- минимальные вызовы: `write`, `exit`, `brk`, `getpid`;
- тест: hello world в ring 3, затем корректный `exit`.

### Этап 2. Процессы и планировщик

- таблица процессов: PID, parent, state, exit status, credentials,
  fd table, cwd, root, signal state, address space;
- вытесняющий планировщик, idle, sleep/wakeup;
- `fork` (сначала копирование страниц, затем COW), `execve`, `wait4`,
  `_exit`;
- PID 1 — init, запускающий `/bin/sh`;
- оболочка и базовые команды переезжают в user space;
- тест: `sh -c 'echo ok'`, `fork` + `wait`, запуск дочернего ELF.

### Этап 3. VFS, файлы, каталоги, права

- VFS: superblock, inode, path resolution, mount, open file description;
- per-process fd table;
- `open`/`creat`/`read`/`write`/`lseek`/`close`;
- `dup`/`dup2`/`pipe`/`fcntl` в минимальном объёме;
- `stat`/`fstat`, `chmod`/`fchmod`, `chown`/`fchown`, `umask`, `access`;
- `mkdir`/`rmdir`/`unlink`/`rename`/`link`, `chdir`/`getcwd`;
- `opendir`/`readdir`/`closedir`/`rewinddir`/`telldir`/`seekdir`;
- проверка прав по uid/gid/mode, root-семантика, `setuid`/`setgid`;
- `truncate`/`ftruncate`, `utime`, корректный сброс метаданных.

### Этап 4. Сигналы и терминал

- `signal`/`sigaction`, `sigprocmask`, `sigpending`, `sigsuspend`;
- `kill`, `raise`, `alarm`, `pause`;
- доставка при возврате в user mode, `sigreturn`;
- действия по умолчанию: terminate/core/stop/continue/ignore;
- группы процессов, сессии, `setpgid`/`getpgrp`/`setsid`;
- управляющий терминал, foreground process group, job control;
- line discipline: canonical mode, echo, erase/kill, специальные символы;
- `termios`, `isatty`, `ttyname`;
- блокирующий `read`, `EINTR`.

### Этап 5. musl, BusyBox, тесты

- собрать musl под i386 и запустить статический hello world;
- запустить BusyBox: `sh`, `ls`, `cat`, `cp`, `mv`, `rm`, `mkdir`,
  `ps`, `kill`, `sleep`, `date`, `env`, `printf`;
- прогнать POSIX-тесты и закрыть расхождения;
- только после этого писать в README о POSIX.1-1988.

### Этап 6. POSIX.2 (опционально)

Шелл и утилиты. BusyBox закроет значительную часть, но формально это
отдельный стандарт.

## 5. Критерии 0.7.0

`0.7.0` выпускается не по календарю, а при выполнении критериев:

- user-mode процессы и изоляция памяти;
- `fork`/`exec`/`wait`/`exit`;
- per-process fd, cwd, uid/gid, umask;
- VFS с правами и каталогами;
- сигналы и базовый терминал;
- musl hello world;
- BusyBox: `sh`, `ls`, `cat`, `cp`, `mv`, `rm`, `mkdir`, `ps`, `kill`,
  `sleep`, `date`;
- выбранный набор POSIX-тестов;
- README с честными ограничениями, без слова «сертифицировано».

## 6. Тестирование

- Open POSIX Test Suite;
- `pjdfstest` — семантика файлов и каталогов;
- `musl libc-test`;
- выборочные тесты LTP;
- собственный чек-лист по тексту стандарта;
- отдельные тесты на:
  - shared file description после `fork`/`dup`;
  - `EINTR`;
  - права и `umask`;
  - `..` и корень;
  - `PATH_MAX`/`NAME_MAX`;
  - зомби и коды возврата;
  - job control.

## 7. Открытые решения

- higher-half ядро или низкий identity-map с supervisor-страницами;
- сохранять ли Linux i386 ABI целиком или только совместимое подмножество;
- как долго поддерживать legacy-загрузку;
- делать ли exFAT корнем с синтезированными правами;
- musl или newlib как первый libc;
- как портировать PDesk и Doom: legacy-режим или новый ABI.

## 8. Чего не делать

- не пытаться превратить `plibc` в полноценную POSIX-libc;
- не делать `fork` до появления отдельных адресных пространств;
- не оставлять shell и команды в ядре;
- не делать exFAT корнем с обещанием POSIX-прав;
- не добавлять сокеты, потоки и `mmap`-API раньше процессов и VFS;
- не заявлять POSIX-совместимость по наличию заголовков;
- не забывать, что `fork` и `dup` делят offset файла.
