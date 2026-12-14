<!--
  SPDX-License-Identifier: GPL-3.0-or-later
  Copyright (C) 2026 SypherOne WAIC
-->

# Perfix для aarch64

Порт 64-битной no_std Perfix на AArch64. Целевая машина для разработки —
QEMU `virt` (ARMv8-A, PL011 UART, GIC, virtio).

## Сборка и запуск

```bash
bash tools/build-aarch64.sh
qemu-system-aarch64 -M virt -cpu cortex-a57 -m 256M \
    -kernel build/perfix-aarch64.img -nographic
```

Сборка даёт два файла:

- `build/perfix-aarch64.elf` — ELF для отладки и `-kernel` (но DTB в x0
  QEMU для ELF не передаёт);
- `build/perfix-aarch64.img` — плоский Linux arm64 Image с заголовком
  (`ARM\x64`, `text_offset = 0x80000`); QEMU грузит его как Linux-ядро и
  передаёт адрес DTB в `x0`.

## Состояние

Этап 1 (готов):

- вход `_start`, очистка BSS, собственный стек;
- PL011 UART (0x09000000) — баннер, десятичный и hex-вывод;
- получение DTB через Linux Image protocol (QEMU virt кладёт его,
  например, на 0x48000000 при 256 МиБ);
- разбор DTB: `/model` и `/memory` (base/size с учётом
  `#address-cells = 2`, `#size-cells = 2`);
- вектора исключений (`VBAR_EL1`), проверены на `brk #0`
  (vector 4, ESR `0xf2...`);
- таймер: `CNTFRQ_EL0` (62.5 МГц) и `CNTPCT_EL0`.

Пример вывода:

```
Perfix 0.4.0 (aarch64, 64-bit)
boot: QEMU virt, PL011 UART ready
dtb: found at 0x48000000
exceptions: vectors installed
timer: CNTFRQ=62500000 Hz, CNTPCT=154466 (0.002 s)
dtb: model = linux,dummy-virt
dtb: memory 0x40000000 + 256 MiB
```

Этап 2 (готов):

- включён FP/SIMD (`CPACR_EL1.FPEN`), иначе компилятор ловил trap на
  NEON (`ESR EC=0x7`);
- **GICv3**: дистрибьютор + redistributor CPU0, группа 1, `ICC_*_EL1`;
- **таймерное прерывание CNTP** (PPI 30) каждые 10 мс; в IRQ
  сохраняются `x0–x30` и `q0–q31`, чтобы не портить NEON основного кода;
- исправлена ошибка вектора: запись IRQ больше не затирает `x3`
  (раньше номер вектора ломал регистр и портил вывод);
- **ввод с PL011**: RX-опроса в цикле, эхо, Backspace, Enter и строка
  `echo: ...`.

Запуск:

```bash
qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 256M \
    -kernel build/perfix-aarch64.img -nographic
```

Пример:

```
gic: GICv3 ready, timer IRQ 30 every 10 ms
uptime: 1 s
uptime: 2 s
abc
echo: abc
```

Этап 3 (готов):

- карта памяти из DTB: `/memory` (base/size) и границы ядра
  (`__kernel_end`); DTB вычитается из свободной области;
- простой bump-аллокатор (`heap: 0x400a4000 .. 0x48000000`);
- UART-консоль с командами:

```
perfix> help
commands: help, uptime, mem, alloc <n>, echo <text>
perfix> mem
memory: base=0x40000000 size=256 MiB
heap:   0x400a4000 .. 0x48000000
perfix> alloc 1024
allocated 0x400a4000
```

Этап 4 (готов): virtio-mmio + legacy virtio-blk (version 1, слот 31):

```
perfix> blkinfo
virtio-blk: sectors=32768 (16 MiB)
perfix> readsec 0
sector 0: 0x50 0x45 0x52 0x46 0x49 0x58 ...   (PERFIXDISK-AARCH64)
```

Запуск с диском:

```bash
qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 256M \
    -kernel build/perfix-aarch64.img \
    -drive if=none,id=d0,file=build/virtio.img,format=raw \
    -device virtio-blk-device,drive=d0 -nographic
```

Этап 5 (готов): ext4 поверх virtio-blk.

- переиспользован `kernel/src/fs/ext4/fs.rs` через `#[path]`;
- реализован `BlockDevice` для virtio-blk (чтение сектора);
- исправлены кольца virtio: индексы avail/used теперь монотонные,
  иначе второй и последующие запросы игнорировались устройством;
- команды `mount`, `ls`, `cat <файл>`.

```
perfix> ls
ext4: block size=1024, blocks=59392, inodes=14848
DIR  .
DIR  ..
DIR  lost+found
DIR  apps
FILE hello.txt
...
perfix> cat hello.txt
Hello from ext4 on Perfix amd64!
```

Этап 6 (готов): запись ext4 через virtio-blk.

- добавлен `VIRTIO_BLK_T_OUT` (write_sector), общий submit-путь
  virtio-blk для чтения и записи;
- ФС монтируется `mount_read_write`;
- команды `writefile <имя> <текст>` и `mkdir <имя>`.

```
perfix> writefile a64test.txt Hello-from-aarch64
written inode=111 bytes=18
perfix> cat a64test.txt
Hello-from-aarch64
perfix> mkdir a64dir
mkdir inode=112
```

Проверено и на хосте через `debugfs`: файл и каталог реально появились
на ext4-разделе.

Этап 7 (в работе): virtio-net.

- устройство находится (legacy v1, MAC читается), реализованы
  очереди RX/TX, virtio_net_hdr, отправка ARP;
- **пока не работает**: QEMU trace показывает, что запись `QueueNum`
  и `QueuePFN` принимаются, notify по TX-очереди доходит
  (`virtio_queue_notify n=1`), но устройство не забирает дескриптор
  (`used.idx` остаётся 0). Добавлена поддержка **modern virtio-mmio**
  (split-очереди, `QueueReady`, `QueueDesc/Driver/Device`): QEMU trace
  подтверждает адреса очередей и запись `QueueReady`, но TX-дескриптор
  всё равно не забирается. Чтение `Status`/`GuestFeatures`/`QueueNum`
  в этом QEMU возвращает 0 даже у рабочих устройств, поэтому нужен
  дальнейший разбор (сравнение с эталонным драйвером или QEMU trace
  содержимого дескрипторов).

Этап 8 (готов): PCIe ECAM.

- доступ к ECAM по адресу `0x40_1000_0000` (QEMU virt);
- команда `pci` перечисляет шину 0: vendor/device/class.

```
perfix> pci
pci 0:0 vendor=0x1b36 device=0x8 class=0x6 subclass=0
pci 0:1 vendor=0x1af4 device=0x1000 class=0x2 subclass=0
pci 0:2 vendor=0x1af4 device=0x1001 class=0x1 subclass=0
```

(1af4:1000 — virtio-net-pci, 1af4:1001 — virtio-blk-pci.)

Этап 9 (в работе): virtio-pci net.

- PCI capabilities (vendor-specific, cfg_type common/notify/device);
- самостоятельное назначение BAR (при `-kernel` прошивка их не назначает);
- common config, MAC из device config, очереди RX/TX, notify.

Устройство и MAC определяются, но TX-дескриптор по-прежнему не
забирается (`used.idx` = 0) — та же проблема, что и с mmio. Нужен
дальнейший разбор формата дескрипторов/очереди.

Этап 10 (в работе): графика ramfb.

- найден fw_cfg (`0x09020000`), разобран каталог файлов
  (`etc/ramfb`, селектор `0x25`);
- реализован `ramfb.rs`: DMA-структуры (big-endian), конфиг
  framebuffer 1024x768 XRGB8888, заливка;
- **готово**: framebuffer 1024x768 XRGB8888 через ramfb. Ключ — конфиг
  QEMU `RAMFBCfg` **packed 28 байт с big-endian полями**, DMA-структура
  тоже big-endian; запись ровно 28 байт.

![ramfb на aarch64](doc/ramfb.png)

Этап 11 (готов): текстовая консоль в framebuffer.

- `fbconsole.rs` использует шрифт `kernel/src/font_8x16.rs`;
- 8x16, 128x48 знакомест, прокрутка, `\n`, `\r`, `\t`, Backspace;
- весь вывод (`uart_put`) дублируется на экран после команды `ramfb`.

![Текстовая консоль в framebuffer](doc/fbconsole.png)

Этап 12 (готов): графическая демо-сцена — заготовка pdesk.

- `gui` рисует верхнюю панель, окно с заголовком, рамкой и текстом
  (шрифт 8x16) поверх ramfb;
- периодический `[uptime]` убран, строка ввода больше не перебивается.

![GUI-демо на aarch64](doc/gui-demo.png)

Этап 13 (готов): ELF64-программы и SVC.

- обработчик SVC64 (vector 4, `ESR EC=0x15`), Linux arm64 ABI:
  `write` (x8=64), `exit` (x8=93);
- загрузчик ELF64 (`ET_EXEC`, `EM_AARCH64`) в `exec <файл>`: сегменты
  `PT_LOAD`, BSS, стек из heap, trampoline `exec_enter`/`exec_exit`;
- тестовая программа `arch/aarch64/test/hello.S`:

```
perfix> exec /hello64.elf
exec: entry=0x440000d4
Hello from aarch64 ELF!
exec: exit code=0
```

Сборка теста:

```bash
aarch64-linux-gnu-gcc -nostdlib -static \
    -Wl,-Ttext-segment=0x44000000 -o build/hello64.elf \
    arch/aarch64/test/hello.S
```

Этап 14 (готов): файловые syscall.

- `openat` (x8=56), `read` (63), `close` (57), `lseek` (62),
  `gettimeofday` (169), `getpid` (172), `write` (64), `exit` (93);
- таблица файловых дескрипторов, чтение через ext4;
- тестовая программа открывает `/hello.txt` и печатает содержимое:

```
perfix> exec /hello64.elf
exec: entry=0x4400010c
Hello from ext4 on Perfix amd64!
exec: exit code=0
```

Этап 15 (готов): plibc под aarch64.

- `syscall.rs`: ABI `svc #0`, номера Linux arm64 (openat/read/write/
  close/lseek/brk/gettimeofday/exit), `openat(AT_FDCWD, ...)`;
- `_start` для aarch64 и `argc/argv` на стеке;
- `timeval` 64-битный для aarch64, C-часть собирается
  `aarch64-linux-gnu-gcc`;
- в ядре добавлен `brk` (214) для malloc.

Сборка и запуск:

```bash
bash tools/build-plibc-aarch64.sh
# положить build/plibc_test_aarch64.elf в ext4-образ
perfix> exec /plibc_test_aarch64.elf
exec: entry=0x440000f4
hello from plibc printf: ABCDEFGHIJ
numbers: -7 42 123456789 9876543210
exec: exit code=3
```

Этап 16 (в работе): ввод для GUI.

- `wndemo` — интерактивный курсор: стрелки (ANSI `ESC[A/B/C/D`) из
  UART двигают белый квадрат по сцене `gui`, `q` — выход;
- так как в headless-QEMU virtio-input не доставляет события,
  управление пока идёт через последовательный порт.

![Интерактивный курсор](doc/wndemo.png)

Известное ограничение: `virtio-keyboard/tablet` инициализируются
(device id 18), но события в headless-QEMU не приходят — нужен
разбор/другой путь ввода для pdesk.

Этап 17 (готов): **pdesk на aarch64**.

- [pdesk_platform.rs](src/pdesk_platform.rs) реализует `pdesk::Platform`
  поверх ramfb, ext4 и UART-ввода;
- ввод: стрелки двигают курсор мыши, F1 (ESC O P) — клик, `Ctrl+Q` — выход;
- ввод/вывод файлов через ext4 (`list_directory`, `load_text_file`,
  `save_text_file`, `file_size`, `read_file_range`);
- стек ядра увеличен со 128 КиБ до 2 МиБ — pdesk переполнял его и затирал
  статики (симптом: `ramfb` «терял» активный framebuffer);
- скриншоты в headless-QEMU снимаются командой `fbdump` (PPM через UART),
  потому что во время работы pdesk монитор QEMU не отвечает.

```bash
perfix> pdesk
```

![PDesk на aarch64](doc/pdesk.png)

Этап 18 (готов): **сеть virtio-net (mmio, legacy)**.

- TX/RX очереди, ARP и IPv4/ICMP работают;
- команды: `net`, `arp`, `ping`, `netdiag`;
- при старте, если найден `virtio-net-device`, ядро само делает
  ARP + ICMP-пинг и печатает результат:
  `ping: reply from 10.0.2.2, 725 us`;
- проверка в `tools/test-all-arch.sh`:
  `OK: virtio-net (ARP + ICMP ping)`.

Запуск с сетью:

```bash
qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 256M \
  -kernel build/perfix-aarch64.img -display none \
  -netdev user,id=n0 -device virtio-net-device,netdev=n0 -serial stdio
```

Известное ограничение: **virtio-net-pci** (modern) TX-дескриптор не
забирается — используйте mmio-вариант.

Этап 19 (готов): **установщик на aarch64**.

```bash
perfix> install
install: writing GPT...
install: writing ESP...
install: done
```

- второй `virtio-blk` диск выбирается автоматически;
- пишется GPT (защитный MBR, основной и резервный заголовки, CRC32)
  и ESP на 64 МиБ;
- ESP — FAT16 (4 КиБ кластер), на нём `EFI/BOOT/BOOTAA64.EFI`
  (встроен в ядро) и `PERFIX.IMG` (текущий образ ядра из памяти);
- проверено: после `install` диск грузится через UEFI и запускает Perfix.

Тест: `bash tools/test-installer-aarch64.sh` (входит в
`tools/test-all-arch.sh`).

Этап 20 (готов): UDP/DNS.

- `net_send_udp` / `net_receive_udp`, IPv4 + UDP;
- команда `dns <имя>` — DNS-запрос к 10.0.2.3 (QEMU slirp):
  `dns: example.com -> 104.20.23.154 ttl=289`;
- файловые операции pdesk: создание/удаление/переименование/копирование
  файлов, пустой текст для нового файла, буфер 8 МиБ.

Этап 21 (готов): TCP и HTTP.

- `net_send_tcp` / `net_receive_tcp` (псевдо-заголовок, ACK, FIN);
- `http <url>` — DNS → TCP:80 → GET → тело ответа:

```
perfix> http http://example.com/
http: 577 bytes
<!doctype html><html lang=en>...
```

- Perfbrowse в pdesk использует этот же `net_http_get` через
  `Platform::browse` / `fetch_resource`;
- тест: `tools/test-http-aarch64.sh` (входит в `tools/test-all-arch.sh`).

Этап 22 (готов): RTC, PSCI, часы pdesk.

- PL031 (`0x09010000`): `date` печатает реальные дату/время UTC;
- PSCI `SYSTEM_OFF`/`SYSTEM_RESET` (HVC): команды `shutdown` и `reboot`,
  кнопка Shutdown в pdesk реально выключает QEMU;
- pdesk-часы в доке показывают реальное время и дату
  (`08:47 / 10.12.2026`), часовой пояс читается/пишется в `/etc/timezone`;
- тест `tools/test-rtc-aarch64.sh` в общем прогоне.

Этап 23 (готов): pdesk + сеть end-to-end.

- исправлен разбор escape-последовательностей (ожидание байта после `[`):
  стрелки больше не печатаются в терминале;
- клик по доку (F1) открывает приложение;
- Perfbrowse загружает страницы через `Platform::browse` → `net_http_get`:

![Perfbrowse на aarch64](doc/pdesk-browser.png)

На скриншоте: адрес `http://example.com/` и загруженный текст
«Example Domain».

Этап 24 (готов): файловые команды и установщик в pdesk.

- shell: `rm`, `cp`, `mv`, `df`, `free`; `cat`/`writefile`/`mkdir`
  понимают пути с ведущим `/`;
- pdesk: `installer_available`/`install_targets`/`install_perfix`
  подключены к нашему установщику — если в машине есть второй
  `virtio-blk`, в доке появляется установщик и ставит GPT+ESP;
- virtio-input: устройство инициализируется, но QEMU в headless-режиме
  не доставляет события (`sendkey`/QMP идут в консоль, а не в
  virtio-клавиатуру). Поэтому в pdesk ввод — стрелки + F1 (клик).

Этап 25 (в работе): унификация оболочки с i386.

- help и имена команд aarch64 приведены к i386 (`about`, `version`,
  `fetch`, `diskinfo`, `charset`, `write`, `rmdir`, `cd`, `pwd`,
  `listpart`, `cdpart`, `halt`, `calc`, `mouse`, `guinit`, `timezone`,
  `time`, `lspci`, `ping <ip>`, `browse`, `program/run`, `setup`…);
- файловые команды работают относительно текущего каталога (`cd`/`pwd`);
- `ping <ip>` принимает адрес; `mount` печатает параметры тома;
- эталон i386 и amd64 не изменялись.

Матрица паритета: [SHELL-PARITY.md](SHELL-PARITY.md).

- `time sync [host]` — SNTP (UDP:123), время пишется в PL031 RTC;
- `divzero`/`pagefault` — тесты исключений с восстановлением
  (pagefault ловится как alignment data abort);
- `browse <url>` — HTML в текст с переносом по словам.

- `mkfs.ext4 [n]` — переформатирование тома 1 (ext4 без journal),
  с последующим автоматическим монтированием;
- добавлен модуль `ext4_aarch64` (fs + mkfs рядом).

- `listpart` / `cdpart` — разбор MBR и GPT, выбор ext4-раздела;
  том с ext4 определяется по superblock, а не по порядку слотов QEMU;
- переключение virtio-blk между двумя дисками (swap состояния очередей).

- `tedit <file>` — редактор из i386 переиспользован через слой
  совместимости (`vga`/`keyboard`/`fs`/`disk`/`shell`/`auth`/`exfat`):
  ANSI-экран в UART, загрузка/сохранение через ext4.

- `pfpak` — пакетный менеджер i386 переиспользован целиком; добавлены
  `arena` (bump-аллокатор), `http` (fetch поверх TCP), `block`, расширен
  `vga`; проверено end-to-end: `pfpak install example` и
  `pfpak remove example` через локальный HTTP-репозиторий
  (`repo.list`, MANIFEST, tar.gz).

- **HTTPS/TLS 1.3**: подключены `crypto/` и `tls/` из ядра i386;
  добавлены `net::tcp` (постоянное TCP-соединение), `net::dns`,
  `timer`, `rtc`-шимы. `browse https://…` и `http https://…` работают
  с проверкой сертификатов:
  `http: 200 577 bytes`, страница рендерится.
- `browse` теперь использует общий `kernel/src/browser.rs`.
- `pfpak` может работать с https-репозиториями.

- **virtio-input**: причина «молчания» — QEMU игнорирует 8-битные
  записи статуса, нужны 32-битные. Драйвер читает EV_KEY/EV_ABS/EV_SYN;
  клавиатура и планшет подключены к pdesk (реальный ввод!):

![Клавиатура в pdesk](doc/pdesk-keyboard.png)

  Без `virtio-tablet` продолжает работать клавиатурный курсор.

- **pterm выполняет всю оболочку**: `Platform::run_command` перехватывает
  вывод (`capture_begin/capture_end`) и вызывает общий `run_command`;
  `help`, `version`, `calc`, `ls`, `mount`, `ping`, `browse`, `pfpak` и т.д.
  работают прямо в окне терминала pdesk.

![Полный help в pterm](doc/pterm-help.png)

- Исправлено выравнивание буфера pdesk (`BUFFER` теперь `repr(align(4096))`):
  это убирало случайные падения при загрузке иконок внешних приложений.
- **Двойная буферизация pdesk**: весь вывод рисуется в теневой кадр
  (`SHADOW`, 1024×768×4), `present()` копирует его в ramfb целиком —
  мигание при перерисовке убрано.
- **Перехват вывода для pterm**: `capture_byte` пропускает `\r`, поэтому
  строки больше не заканчиваются символом ♪ (это был CP866-глиф `0x0D`).
- **Мышь**: `mouse()` сначала вызывает `input::pump()` (инициализация
  устройств), затем берёт координаты/кнопки virtio-tablet. QEMU
  virtio-mmio не отдаёт `EV_BITS`/`ABS_INFO` через config-пространство,
  поэтому планшет определяется **динамически по первому EV_ABS**, а
  диапазон по умолчанию — `0..0x7fff`. Проверено QMP-событиями:
  курсор переместился в точку (22,11) при abs (700,500). Для мыши в GUI
  нужен `-device virtio-tablet-device`; без него работает клавиатурный
  курсор (стрелки + F1).

- **автотест паритета** `tools/test-shell-parity.sh` (входит в
  `tools/test-all-arch.sh`): все 48 команд i386 есть на aarch64,
  `help` совпадает построчно; `timezone` сохраняется в `/etc/timezone`,
  `time` учитывает пояс, `perfbrowse` — алиас `browse`.

- **Версия 0.4.0** во всех архитектурах (ядро, pdesk, установщик,
  pfpak-манифест, `fetch`, About).
- **Переключение раскладки EN/RU**: в pterm — **Alt+Shift** или
  **правый Ctrl**, русская ЙЦУКЕН-раскладка (CP866) работает; приглашение
  после команды показывает `perfix[RU]`. В консоли (UART) — команда
  `layout` (скрытая, не меняет список `help`), приглашение сразу
  становится `perfix[RU] />`. Ввод в UART остаётся ASCII.
- **Приглашение оболочки**: `perfix[EN] /путь> ` — как в i386/amd64,
  включая сокращение длинных путей; обновляется после `cd` и показывается
  в pterm.
- **Файловый менеджер (fmgr)**: список дисков `/dsk/a1`, каталоги и файлы
  с размерами, навигация — работает.
- **Автозапуск pdesk**: как в i386, при наличии дисплея (ramfb)
  pdesk стартует сразу после инициализации ядра; Ctrl+Q возвращает в
  текстовую консоль. Без ramfb (headless/тесты) остаётся обычная консоль.
- **Производительность pdesk**: `fill_rect` и отрисовка текста больше не
  пишут попиксельно — заливка построчная через `fill`. Главное: `timer::deadline(0)`
  теперь действительно «сейчас», а не «через секунду» — из-за этого
  неблокирующее TLS-чтение IRC раньше висело до 1 с на кадр. pIRC с
  активным соединением больше не лагает (выход по Ctrl+Q — 0.0 с).
- **pdesk TCP/TLS**: реализованы `tcp_connect/send/receive/close` и
  `tls_connect/send/receive/close` через общий `tls`-модуль — pIRC
  подключается к `perfix.irc-server.org:6697` по TLS 1.3.
- **Уникальные source-порты TCP** для каждого соединения: из-за повторного
  порта не грузились картинки в perfbrowse (GIF) после загрузки страницы.
- **`fetch` и About** выводят тот же набор полей, что i386/amd64:
  User, OS, Kernel, Uptime, Packages, Shell, Frame Buffer,
  Desktop Environment, CPU, Memory, Disk, NIC, Locale
  (About — OS/CPU/RAM/Space/Display).
- **Интернет в QEMU**: добавьте

  ```
  -netdev user,id=n0 -device virtio-net-device,netdev=n0
  ```

  или просто запустите `bash tools/run-pdesk-aarch64.sh` (GTK + сеть).
- **Paint/изображения**: `allocate_buffer` теперь арена на 32 MiB
  (раньше все поверхности делили один буфер — из-за этого Paint
  и иконки могли искажаться). `present` копирует только dirty-rect.

Дальше: «железные» команды (mtrr/usb/sound) — платформенные отличия.

Дальше: ramfb или EFI-стаб, страничная память, shell и pdesk.

## UEFI и GPT

Сборка GPT+ESP и EFI-загрузчика:

```bash
bash tools/build-disk-aarch64.sh
```

Скрипт берёт модули `arm64-efi` из `/usr/lib/grub/arm64-efi` или из
распакованного пакета ALARM:

```bash
curl -L -o build/grub-arm64.pkg.tar.xz \
  'http://mirror.archlinuxarm.org/aarch64/core/grub-2:2.16-1-aarch64.pkg.tar.xz'
mkdir -p build/grub-arm64
tar -xf build/grub-arm64.pkg.tar.xz -C build/grub-arm64
```

(Это GRUB `2:2.16`, совпадает с Arch/CachyOS `grub-mkimage 2.16`;
на GNU ftp максимум 2.14, а 2.16 — git-тег из
`gitlab.freedesktop.org/gnu-grub/grub`.)

Запуск в QEMU с UEFI (AAVMF):

```bash
qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 512M \
  -bios /usr/share/edk2/aarch64/QEMU_EFI.fd \
  -drive file=build/perfix-aarch64-disk.img,format=raw,if=none,id=hd0 \
  -device virtio-blk-pci,drive=hd0 -nographic
```

Текущее состояние: **собственный EFI-стаб работает**.

```bash
bash tools/build-efi-disk-aarch64.sh
```

QEMU/AАVMF загружает `BOOTAA64.EFI` (PE32+ ARM64) и наш код пишет в UART:

```
BdsDxe: starting Boot0002 "UEFI Misc Device" ...
Perfix EFI stub (aarch64)
UEFI boot works, UART ready
```

GRUB больше не нужен. Текущая схема:

- EFI-стаб находит ESP через `EFI_SIMPLE_FILE_SYSTEM_PROTOCOL` и читает
  `\PERFIX.IMG` (Linux Image) с корня раздела;
- DTB встроен (`build/virt-a64.dtb`, генерируется QEMU при сборке);
- стаб копирует ядро на `0x40080000`, вызывает `ExitBootServices`,
  выключает MMU (UEFI оставляет NX-страницы) и передаёт управление
  с DTB в `x0`.

Такой загрузчик можно положить на установочный диск вместе с
`PERFIX.IMG` — основа будущего установщика.

Проверка UEFI:

```
Perfix EFI loader (aarch64)
dtb: embedded at 0x4541a000
kernel: 87928 bytes at 0x40080000
efi: exiting to kernel

Perfix 0.4.0 (aarch64, 64-bit)
dtb: found at 0x4541a000
dtb: memory 0x40000000 + 256 MiB
gic: GICv3 ready, timer IRQ 30 every 10 ms
perfix>
```

`tools/test-all-arch.sh` теперь проверяет и прямой `-kernel`, и UEFI.
