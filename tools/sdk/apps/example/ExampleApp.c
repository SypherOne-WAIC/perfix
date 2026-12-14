// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/*
 * ExampleApp — демонстрационное стороннее приложение Perfix.
 *
 * Регистрируется манифестом, добавляет иконку в Dock и пункт в меню
 * перфоратора, открывает собственное окно PDesk и рисует приветствие.
 * Кнопка Close (или Esc/Enter, или системная кнопка закрытия окна)
 * завершает работу.
 */

#include <pdesk.h>

static const unsigned int DESKTOP = 0x001b2b38;
static const unsigned int PANEL = 0x000c0c0c;
static const unsigned int TEXT = 0x00ffffff;
static const unsigned int MUTED = 0x00a8b6c4;
static const unsigned int ACCENT = 0x002c5a7c;
static const unsigned int ACCENT_HOT = 0x00e81123;
static const unsigned int BORDER = 0x005a6a7a;

static int button_hit(int x, int y, int width, int height) {
    int left = width - 130;
    int top = height - 56;

    return x >= left && x < left + 110 && y >= top && y < top + 32;
}

static void redraw(int width, int height, int hot) {
    int left = width - 130;
    int top = height - 56;

    if (width < 240) {
        width = 240;
    }

    if (height < 120) {
        height = 120;
    }

    pdesk_begin_frame();

    pdesk_draw_rect(0, 0, width, height, PANEL);
    pdesk_draw_rect(14, 14, width - 28, 44, DESKTOP);
    pdesk_draw_rect_outline(14, 14, width - 28, 44, BORDER);

    pdesk_draw_text(26, 26, TEXT, DESKTOP,
                    "Hello from third-party Perfix application!");

    pdesk_draw_text(26, 78, MUTED, PANEL,
                    "This window belongs to PDesk window manager.");
    pdesk_draw_text(26, 98, MUTED, PANEL,
                    "Press Close, Esc or Enter to exit.");

    pdesk_draw_rect(left, top, 110, 32, hot ? ACCENT_HOT : ACCENT);
    pdesk_draw_rect_outline(left, top, 110, 32, BORDER);
    pdesk_draw_text(left + 31, top + 8, TEXT, hot ? ACCENT_HOT : ACCENT, "Close");
}

int main(void) {
    const char *manifest = "/apps/example/APP.MANIFEST";
    pdesk_event event;
    int width = 460;
    int height = 216;
    int running = 1;

    /* Регистрация идемпотентна: дубликаты не создаются. */
    pdesk_register_app(manifest);
    pdesk_dock_add_icon(manifest);
    pdesk_menu_add_item(manifest);

    if (pdesk_window_create(0, 0, 480, 240, "ExampleApp") < 0) {
        return 1;
    }

    pdesk_window_show();
    redraw(width, height, 0);

    while (running) {
        int result;

        event.kind = PDESK_EVENT_NONE;
        event.x = 0;
        event.y = 0;
        event.button = 0;
        event.key = 0;
        event.width = width;
        event.height = height;

        result = pdesk_event_poll(&event, 200);

        if (result < 0) {
            break;
        }

        if (result > 0) {
            if (event.width > 0) {
                width = event.width;
            }

            if (event.height > 0) {
                height = event.height;
            }

            switch (event.kind) {
            case PDESK_EVENT_CLOSE:
                running = 0;
                break;

            case PDESK_EVENT_KEY_DOWN:
                if (event.key == PDESK_KEY_ESCAPE || event.key == PDESK_KEY_ENTER) {
                    running = 0;
                }
                break;

            case PDESK_EVENT_MOUSE_DOWN:
                if (event.button == PDESK_BUTTON_LEFT &&
                    button_hit(event.x, event.y, width, height)) {
                    running = 0;
                }
                break;

            default:
                break;
            }
        }

        if (running) {
            redraw(width, height, 0);
        }
    }

    pdesk_window_close();
    return 0;
}
