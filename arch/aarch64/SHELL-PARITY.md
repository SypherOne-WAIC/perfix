<!--
  SPDX-License-Identifier: GPL-3.0-or-later
  Copyright (C) 2026 SypherOne WAIC
-->

# Паритет команд оболочки: i386 → amd64 → aarch64

Эталон — i386 (`kernel/src/shell.rs`). amd64 переиспользует этот файл целиком
(`#[path = "../../../kernel/src/shell.rs"] mod shell;`), поэтому набор команд
там совпадает автоматически. aarch64 имеет собственную реализацию; ниже —
матрица переноса.

Обозначения: ✅ работает, 🟡 частично/упрощённо, ❌ ещё не перенесено.

| Команда | i386 | amd64 | aarch64 |
|---|---|---|---|
| help | ✅ | ✅ | ✅ (текст совпадает, кроме строки exec) |
| about | ✅ | ✅ | ✅ |
| version | ✅ | ✅ | ✅ |
| clear | ✅ | ✅ | ✅ |
| divzero | ✅ | ✅ | ✅ (sdiv не ловит деление на 0 — команда показывает это) |
| pagefault | ✅ | ✅ | ✅ (alignment fault, восстановление) |
| diskinfo | ✅ | ✅ | ✅ |
| sata | ✅ | ✅ | 🟡 (сообщает «не найдено») |
| mount | ✅ | ✅ | ✅ (volume info) |
| ls [path] | ✅ | ✅ | ✅ |
| cat <file> | ✅ | ✅ | ✅ |
| charset | ✅ | ✅ | ✅ (текстовая таблица) |
| write <f> <text> | ✅ | ✅ | ✅ |
| tedit <file> | ✅ | ✅ | ✅ (ANSI-экран, ext4) |
| rm <file> | ✅ | ✅ | ✅ |
| mkdir <dir> | ✅ | ✅ | ✅ |
| rmdir <dir> | ✅ | ✅ | ✅ |
| cd <dir> | ✅ | ✅ | ✅ |
| pwd | ✅ | ✅ | ✅ |
| Up/Down (history) | ✅ | ✅ | ✅ |
| listpart | ✅ | ✅ | ✅ (MBR+GPT) |
| cdpart | ✅ | ✅ | ✅ (ext4-раздел) |
| fetch | ✅ | ✅ | ✅ |
| halt | ✅ | ✅ | ✅ (PSCI) |
| calc | ✅ | ✅ | ✅ |
| cp / mv | ✅ | ✅ | ✅ (относительно cwd) |
| mouse | ✅ | ✅ | ✅ (virtio-tablet; без него — клавиатурный курсор) |
| guinit | ✅ | ✅ | ✅ (pdesk) |
| timezone | ✅ | ✅ | 🟡 (только вывод GMT+N) |
| time | ✅ | ✅ | ✅ (RTC + SNTP `time sync`) |
| mkfs.ext4 | ✅ | ✅ | ✅ (том 1, LBA 2048) |
| elev | ✅ | ✅ | ✅ (root) |
| exec | ✅ | ✅ | ✅ (ELF64 aarch64) |
| lspci | ✅ | ✅ | ✅ |
| net | ✅ | ✅ | ✅ |
| ping <ip> | ✅ | ✅ | ✅ |
| browse <url> | ✅ | ✅ | ✅ (общий browser.rs, HTTP и HTTPS/TLS 1.3) |
| pfpak | ✅ | ✅ | ✅ (общий pfpak + HTTP/HTTPS; проверены install/remove) |
| usb | ✅ | ✅ | 🟡 (сообщает «не найдено») |
| mtrr | ✅ | ✅ | 🟡 (неприменимо) |
| program / run | ✅ | ✅ | ✅ |
| sound / speaker | ✅ | ✅ | 🟡 (сообщает «нет оборудования») |
| install / setup | ✅ | ✅ | ✅ (GPT+ESP) |

Дополнительные команды порта aarch64 (не входят в help i386): `arp`, `date`,
`df`, `free`, `fbcheck`, `fbdump`, `fw`, `input`, `mem`, `netdiag`, `pci`,
`pnet`, `parp`, `readsec`, `reboot`, `shutdown`, `virtio`, `wndemo`, `alloc`,
`echo`, `dns`, `http`, `writefile`, `gui`, `pdesk`, `blkinfo`, `uptime`.

pterm в pdesk выполняет те же команды, что и консольная оболочка
(вывод перехватывается в буфер окна через `capture_begin`/`capture_end`).

Приглашение совпадает с i386/amd64: `perfix[EN] /путь> ` — раскладка и
текущий каталог, длинный путь сокращается до `...` + последние 31 символ.
То же приглашение показывает pterm в pdesk. Раскладка переключается
Alt+Shift или правым Ctrl (как в i386), в pterm доступна русская
ЙЦУКЕН-раскладка; в консоли раскладка переключается командой `layout`
(скрыта из `help`, чтобы не нарушать паритет).

Автопроверка: `tools/test-shell-parity.sh` сравнивает исходники —
все 48 команд i386 присутствуют на aarch64, текст `help` совпадает
(44 строки).

Следующие шаги: «железные» команды (mtrr/usb/sound) — платформенные.
