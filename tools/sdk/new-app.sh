#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Создание заготовки стороннего приложения SDK.
#
# Запуск:
#     bash tools/sdk/new-app.sh <имя>
#
# Имя — строчные латинские буквы, цифры и дефис (например myapp).
# Каталог tools/sdk/apps/<имя> получит APP.MANIFEST, main.c и icon.bmp.
#
# Сборка и запуск:
#     bash tools/sdk/build-example.sh tools/sdk/apps/<имя>
#     bash tools/sdk/package-app.sh tools/sdk/apps/<имя>
set -euo pipefail

cd "$(dirname "$0")/../.."
ROOT="$(pwd)"

if [ "$#" -ne 1 ]; then
    echo "usage: bash tools/sdk/new-app.sh <имя>" >&2
    exit 1
fi

NAME="$1"

case "$NAME" in
    *[!a-z0-9-]*|'')
        echo "error: имя должно состоять из строчных латинских букв, цифр и дефиса" >&2
        exit 1
        ;;
esac

TITLE="$(printf '%s' "${NAME:0:1}" | tr '[:lower:]' '[:upper:]')${NAME:1}"
APP_DIR="$ROOT/tools/sdk/apps/$NAME"
ICON_SRC="$ROOT/tools/sdk/apps/example/icon.bmp"

if [ -e "$APP_DIR" ]; then
    echo "error: $APP_DIR уже существует" >&2
    exit 1
fi

if [ ! -f "$ICON_SRC" ]; then
    echo "error: не найдена иконка $ICON_SRC" >&2
    exit 1
fi

mkdir -p "$APP_DIR"
cp "$ICON_SRC" "$APP_DIR/icon.bmp"

cat > "$APP_DIR/APP.MANIFEST" <<EOF
AppName: $TITLE
AppID: $NAME.app
Version: 1.0.0
Executable: /apps/$NAME/$TITLE.elf
Icon: /apps/$NAME/icon.bmp
Category: Utility
ShowInDock: true
ShowInPerforator: true
EOF

cat > "$APP_DIR/main.c" <<EOF
/*
 * $TITLE — приложение Perfix PDesk SDK.
 *
 * Создано tools/sdk/new-app.sh. Открывает окно, рисует приветствие
 * и закрывается по Esc, Enter или кнопке закрытия окна.
 */

#include <pdesk.h>

static void redraw(int width, int height) {
    pdesk_begin_frame();
    pdesk_draw_rect(0, 0, width, height, 0x001b2b38);
    pdesk_draw_text(20, 20, 0x00ffffff, 0x001b2b38, "$TITLE");
    pdesk_draw_text(20, 48, 0x00a8b6c4, 0x001b2b38,
                    "Press Esc or Enter to exit.");
}

int main(void) {
    pdesk_event event;
    int width = 400;
    int height = 200;

    if (pdesk_window_create(0, 0, width, height, "$TITLE") < 0) {
        return 1;
    }

    pdesk_window_show();
    redraw(width, height);

    while (pdesk_event_poll(&event, 200) >= 0) {
        if (event.kind == PDESK_EVENT_CLOSE) {
            break;
        }

        if (event.kind == PDESK_EVENT_KEY_DOWN &&
            (event.key == PDESK_KEY_ESCAPE || event.key == PDESK_KEY_ENTER)) {
            break;
        }

        if (event.width > 0) {
            width = event.width;
        }

        if (event.height > 0) {
            height = event.height;
        }

        redraw(width, height);
    }

    pdesk_window_close();
    return 0;
}
EOF

echo "Создано: $APP_DIR"
echo
echo "Дальше:"
echo "  bash tools/sdk/build-example.sh tools/sdk/apps/$NAME"
echo "  bash tools/sdk/package-app.sh tools/sdk/apps/$NAME"
