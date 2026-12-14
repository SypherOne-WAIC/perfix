<!--
  SPDX-License-Identifier: GPL-3.0-or-later
  Copyright (C) 2026 SypherOne WAIC
-->

# Perfix PDesk SDK — разработка сторонних приложений

Этот каталог содержит SDK для сторонних графических приложений Perfix,
работающих в PDesk. SDK использует существующие механизмы Perfix:
оконный менеджер PDesk, док, меню перфоратора, загрузчик ELF
(`kernel/src/exec.rs`) и plibc. Отдельной оконной системы SDK не создаёт.

## 1. Как это устроено

PDesk — это crate `pdesk`, который собирается внутрь ядра. Планировщика
процессов и пользовательского режима в Perfix нет: сторонняя ELF-программа
выполняется синхронно в ring 0 через `exec`. Поэтому SDK работает по
кооперативной схеме:

1. PDesk при старте сканирует `/apps/*/APP.MANIFEST` и добавляет иконки
   в Dock и пункты в меню перфоратора.
2. При нажатии на иконку PDesk создаёт настоящее окно рабочего стола
   (рамка, заголовок, кнопки свернуть/развернуть/закрыть) и запускает
   ELF-файл из манифеста.
3. Каждый графический вызов программы (`int 0x80`, `EAX = 0x500`)
   обслуживает `pdesk::sdk` в ядре: рисует в клиентской области окна и
   возвращает события мыши и клавиатуры.
4. Когда программа завершается, окно закрывается, и PDesk возвращается
   к обычному циклу рабочего стола.

Следствия архитектуры (важно для дизайна приложения):

- одновременно может работать только одно стороннее приложение —
  его окно модально, остальные окна PDesk на это время заморожены;
- программа не изолирована (ring 0), как и любая программа `exec`;
- приложение рисует в своей системе координат: `(0,0)` — левый верхний
  угол клиентской области окна;
- содержимое перерисовывается по событию `PDESK_EVENT_EXPOSE`/после
  каждого `pdesk_event_poll`; используйте `pdesk_begin_frame()` в начале
  каждого кадра.

## 2. Требования

- Linux x86-64 с `gcc`, `ld` с поддержкой i386, Rust nightly;
- собранная `plibc/target/i686-perfix/release/libplibc.a`
  (собирается `tools/build-plibc.sh`);
- целевая архитектура приложения — i686, статический `ET_EXEC`, без
  динамической линковки, PIE и интерпретатора.

## 3. Манифест приложения

Файл `APP.MANIFEST` кладётся в каталог приложения на диске Perfix:

```
/apps/example/APP.MANIFEST
/apps/example/ExampleApp.elf
/apps/example/icon.bmp
```

Формат — строки `Ключ: значение`:

```
AppName: ExampleApp
AppID: example.app
Version: 1.0.0
Executable: /apps/example/ExampleApp.elf
Icon: /apps/example/icon.bmp
Category: Utility
ShowInDock: true
ShowInPerforator: true
```

| Поле | Обязательно | Назначение |
| --- | --- | --- |
| `AppName` | да | название в доке и меню |
| `AppID` | да | уникальный идентификатор; защищает от дубликатов |
| `Version` | нет | версия приложения |
| `Executable` | да | абсолютный путь к ELF |
| `Icon` | нет | BMP или PNG; масштабируется до 48×48 |
| `Category` | нет | категория (справочно) |
| `ShowInDock` | нет | по умолчанию `true` |
| `ShowInPerforator` | нет | по умолчанию `true` |
| `Console` | нет | только текстовая консоль, без Dock/Perforator |

Регистрация хранится на диске, поэтому иконка и пункт меню появляются
после перезагрузки PDesk. Повторная регистрация того же `AppID`
дубликатов не создаёт.

## 4. Создание, сборка и упаковка приложения

### 4.1. Заготовка

```bash
bash tools/sdk/new-app.sh myapp
```

Скрипт создаёт `tools/sdk/apps/myapp` с `APP.MANIFEST`, `main.c` и
`icon.bmp`. Имя должно состоять из строчных латинских букв, цифр и
дефиса. Готовый пример — `tools/sdk/apps/example`.

### 4.2. Сборка

```bash
bash tools/sdk/build-example.sh                      # пример
bash tools/sdk/build-example.sh tools/sdk/apps/myapp # своё приложение
```

Второй аргумент задаёт каталог вывода (по умолчанию
`build/sdk-example/<имя>`). Скрипт компилирует все `.c` каталога с
`-m32 -ffreestanding -nostdlib`, линкует с `libplibc.a`, забирает имя
ELF из поля `Executable` манифеста, иконку — из поля `Icon`, и готовит
каталог, который нужно скопировать на диск Perfix в `/apps/<имя>`.
Результат для примера:

```
build/sdk-example/example/ExampleApp.elf
build/sdk-example/example/APP.MANIFEST
build/sdk-example/example/icon.bmp
```

### 4.3. Пакет pfpak

```bash
bash tools/sdk/package-app.sh tools/sdk/apps/myapp
```

Пакет появится в `build/sdk-packages/myapp/`: `<имя>-<версия>.tar.gz` и
`MANIFEST` с полями `name`, `version`, `maintainer`, `description`,
`size`, `depends` и списком файлов `/apps/...`. Версия и название
берутся из `APP.MANIFEST`, их можно переопределить опциями
`--name`, `--version`, `--maintainer`, `--description`, `--depends`.

С флагом `--publish` пакет копируется в
`$PFPAK_REPO/pfpak/fatcat/<имя>/`, а в `INDEX` добавляется или
обновляется строка `<имя> <версия>` (репозиторий по умолчанию —
`~/pfpak-repo`). Пример:

```bash
bash tools/sdk/package-app.sh tools/sdk/apps/myapp --publish \
    --description "My app for Perfix" --depends tinygl
```

После публикации пакет устанавливается как любой другой:

```
pfpak install myapp
```

## 5. Установка на диск Perfix

Скопируйте каталог `build/sdk-example/example` в `/apps/example` на
разделе с установленной системой. Например, если раздел смонтирован в
`/mnt/perfix`:

```bash
sudo mkdir -p /mnt/perfix/apps
sudo cp -r build/sdk-example/example /mnt/perfix/apps/
```

После перезагрузки PDesk просканирует `/apps` и покажет приложение в
доке и меню перфоратора.

### Запуск без `exec`

Оболочка Perfix (и pterm) умеет запускать программы по имени — команда
`exec` не обязательна. Поиск идёт в `/bin`, `/usr/bin`, `/lib`,
`/usr/lib`, `/apps`; для имени без пути дополнительно проверяется
суффикс `.elf`, а в `/apps` — вложенный каталог
(`/apps/<имя>/<имя>[.elf]`). Явный путь тоже работает:

```
ExampleApp
/apps/example/ExampleApp.elf
/usr/bin/foo
```

GUI-приложения SDK запускаются из Dock, меню перфоратора, а также по
имени, `AppID` или пути из терминала pterm — PDesk откроет их окно.
В консольной оболочке (до `guinit`) тот же ELF выполнится без окна PDesk.

`tools/build-iso.sh` теперь также собирает `libplibc.a` (шаг 3/6),
поэтому отдельный запуск `tools/build-plibc.sh` для сборки ISO не нужен.

## 6. API

Заголовок: `plibc/include/pdesk.h` (обёртка для SDK:
`tools/sdk/include/pdesk.h`). Все функции возвращают `0` при успехе и
отрицательное число при ошибке, если не указано иное.

### Окно

| Функция | Назначение |
| --- | --- |
| `pdesk_window_create(x, y, w, h, title)` | создать/настроить окно |
| `pdesk_window_show()` | показать окно |
| `pdesk_window_close()` | закрыть окно |
| `pdesk_window_resize(w, h)` | изменить размер |
| `pdesk_window_minimize()` | свернуть (скрыть) |
| `pdesk_window_maximize()` | развернуть/восстановить |
| `pdesk_window_set_title(title)` | сменить заголовок |

`x = 0, y = 0` — окно по центру; `w = 0` или `h = 0` — размер по
умолчанию. Минимальный размер — 160×120. Окно перетаскивается за
заголовок и меняет размер за края, как встроенные окна PDesk.

### Рисование

Цвета — `0x00RRGGBB`. Координаты — относительно клиентской области.

| Функция | Назначение |
| --- | --- |
| `pdesk_begin_frame()` | очистить список команд кадра |
| `pdesk_draw_text(x, y, fg, bg, text)` | строка шрифтом 8×16 (CP866) |
| `pdesk_draw_rect(x, y, w, h, color)` | залитый прямоугольник |
| `pdesk_draw_rect_outline(x, y, w, h, color)` | рамка 1 px |
| `pdesk_draw_image(x, y, w, h, path)` | BMP/PNG/GIF из файла |
| `pdesk_draw_pixels(x, y, w, h, pixels, format)` | пиксельный буфер (RGB565/RGB888/XRGB8888) |
| `pdesk_draw_pixels_ex(x, y, w, h, pixels, stride, format)` | то же с шагом строки в байтах |

Рисование отложенное: команды применяются при следующем
`pdesk_event_poll` и перерисовке. Вызывайте `pdesk_begin_frame()` в
начале каждого кадра, иначе команды будут накапливаться (не более 192
команд за кадр).

`pdesk_draw_image` читает первый кадр PNG, BMP или GIF и масштабирует его
в заданный прямоугольник. Формат пиксельного буфера задаётся константой
`PDESK_PIXELS_RGB565` (2 байта), `PDESK_PIXELS_RGB888` (3 байта, порядок
R, G, B) или `PDESK_PIXELS_XRGB8888` (4 байта, младшие 24 бита — цвет).
`pdesk_draw_pixels` считает шаг равным `width * bytes_per_pixel`;
`pdesk_draw_pixels_ex` позволяет передать собственный `stride`, если
строки буфера выровнены или в них есть поля. Буфер должен оставаться
доступным до следующего `pdesk_event_poll`.

### События

```c
typedef struct pdesk_event {
    int kind, x, y, button, key, width, height, reserved;
} pdesk_event;

int pdesk_event_poll(pdesk_event *event, unsigned int timeout_ms);
```

Возвращает `1` — событие получено, `0` — таймаут, `-1` — ошибка/окно
закрыто. `timeout_ms = 0` — ждать до первого события. `width`/`height`
всегда содержат актуальный размер клиентской области.

| `kind` | Значение |
| --- | --- |
| `PDESK_EVENT_MOUSE_MOVE` | движение мыши (x, y) |
| `PDESK_EVENT_MOUSE_DOWN` | нажатие (button 1/2) |
| `PDESK_EVENT_MOUSE_UP` | отпускание |
| `PDESK_EVENT_KEY_DOWN` | клавиша (key) |
| `PDESK_EVENT_RESIZE` | новый размер в width/height |
| `PDESK_EVENT_CLOSE` | нажата кнопка закрытия окна |
| `PDESK_EVENT_MINIMIZE` | окно свёрнуто |
| `PDESK_EVENT_EXPOSE` | требуется перерисовать |

Печатные символы приходят в `key` как байт CP866. Специальные клавиши —
константы `PDESK_KEY_*` (`ENTER`, `ESCAPE`, стрелки и т. д.).

### Регистрация

| Функция | Назначение |
| --- | --- |
| `pdesk_register_app(path)` | прочитать и проверить манифест |
| `pdesk_dock_add_icon(path)` | проверить `ShowInDock` |
| `pdesk_menu_add_item(path)` | проверить `ShowInPerforator` |
| `pdesk_unregister_app(path)` | удалить регистрацию (стереть манифест) |

Регистрация выполняется манифестом при старте PDesk. Функции
идемпотентны: они читают реальный файл манифеста, проверяют поля и
возвращают `0`, если приложение уже зарегистрировано и разрешено в
доке/меню. Повторный вызов не создаёт дубликат. Иконка в Dock
подсвечивается зелёной полосой, пока приложение запущено.
`pdesk_unregister_app` удаляет файл манифеста; иконка и пункт меню
исчезают после следующего запуска PDesk.

`pdesk_screen_width()` / `pdesk_screen_height()` возвращают размер
экрана в пикселях.

## 7. Минимальный пример

```c
#include <pdesk.h>

int main(void) {
    pdesk_event event;

    pdesk_register_app("/apps/example/APP.MANIFEST");

    if (pdesk_window_create(0, 0, 480, 240, "ExampleApp") < 0) {
        return 1;
    }

    pdesk_window_show();
    pdesk_begin_frame();
    pdesk_draw_text(20, 20, 0x00ffffff, 0x000c0c0c,
                    "Hello from third-party Perfix application!");

    while (pdesk_event_poll(&event, 500) >= 0) {
        if (event.kind == PDESK_EVENT_CLOSE) {
            break;
        }
    }

    pdesk_window_close();
    return 0;
}
```

Полный пример с кнопкой закрытия — `apps/example/ExampleApp.c`.

## 8. Ограничения и совместимость

- Архитектура: i686, Pentium II; без SSE/MMX в целевой конфигурации ядра.
- Только статический `ET_EXEC` i386; PIE и динамические библиотеки
  загрузчик Perfix отклоняет.
- Не используются X11, Wayland, GTK и Linux GUI API.
- Системный вызов SDK — собственный номер `0x500`; остальные вызовы
  совпадают с Linux i386 (`write`, `read`, `open`, `brk`, ...).
- Один экземпляр приложения за раз: запуск второго блокируется, пока
  работает первый (следствие отсутствия планировщика).
- Приложение выполняется в ring 0 без изоляции памяти. Ошибка в
  указателе может повредить систему — это свойство текущего `exec`.
- `pdesk_draw_image` держит одно изображение на кадр; повторный вызов
  заменяет предыдущее. Поддерживаются PNG, BMP и GIF (первый кадр).
- `ShowInDock`/`ShowInPerforator` разбираются и проверяются API; списки
  дока и меню строятся из всех зарегистрированных манифестов.

## 9. Проверка

1. Соберите ядро: `bash tools/build-iso.sh`.
2. Соберите SDK: `bash tools/sdk/build-example.sh`.
3. Скопируйте `build/sdk-example/example` в `/apps/example` на диске.
4. Загрузите Perfix, выполните `guinit`.
5. Убедитесь, что иконка появилась в Dock и пункт — в меню перфоратора.
6. Запустите приложение, проверьте окно, текст и кнопку Close.
7. Перезагрузите PDesk: регистрация должна сохраниться.
