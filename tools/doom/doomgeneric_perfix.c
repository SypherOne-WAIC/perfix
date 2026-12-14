// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/*
 * Платформенный слой doomgeneric для Perfix.
 *
 * Doom рисует кадр 640x400 в DG_ScreenBuffer. Здесь кадр упаковывается
 * в RGB565 и отправляется в окно PDesk, а клавиатура PDesk переводится
 * в коды Doom. Звуковые эффекты микширует doomgeneric_perfix_sound.c
 * и отправляет их в AC'97 через неблокирующий вызов plibc.
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>

#include "doomgeneric.h"
#include "doomkeys.h"
#include "doomstat.h"
#include "pdesk.h"

/* Оформление окна PDesk: рамка, заголовок и внутренние отступы. */
#define WINDOW_INSET_X 16
#define WINDOW_INSET_Y 44

#define KEY_QUEUE_SIZE 64

struct key_event {
    unsigned char pressed;
    unsigned char key;
};

static struct key_event key_queue[KEY_QUEUE_SIZE];
static int key_head;
static int key_tail;

static int window_open;

/*
 * PDesk не сообщает отпускание клавиши, а Doom хранит состояние клавиши
 * до отпускания. Поэтому удержание эмулируется по автоповтору PS/2:
 * первое нажатие оставляет клавишу «зажатой», а если повторов нет дольше
 * таймаута, платформенный слой сам присылает отпускание.
 *
 * До первого автоповтора ждём дольше: у PS/2 задержка обычно 250–500 мс.
 */
#define KEY_HOLD_TIMEOUT_MS 600
#define KEY_REPEAT_TIMEOUT_MS 200
#define KEY_CODE_COUNT 256

static unsigned char key_held[KEY_CODE_COUNT];
static unsigned char key_repeated[KEY_CODE_COUNT];
static uint32_t key_last_seen[KEY_CODE_COUNT];

static void queue_key(int pressed, unsigned char key) {
    int next = (key_tail + 1) % KEY_QUEUE_SIZE;

    if (next == key_head) {
        /* Очередь переполнена: старые события уже неактуальны. */
        return;
    }

    key_queue[key_tail].pressed = (unsigned char)(pressed != 0);
    key_queue[key_tail].key = key;
    key_tail = next;
}

/*
 * Переводит код PDesk в код Doom. Буквы Doom ожидает в верхнем
 * регистре, служебные клавиши — в виде KEY_*.
 */
static unsigned char translate_key(int key) {
    if (key >= PDESK_KEY_CONTROL) {
        /* Ctrl в Doom по умолчанию стреляет. */
        return KEY_FIRE;
    }

    switch (key) {
    case PDESK_KEY_ENTER:
        return KEY_ENTER;
    case PDESK_KEY_BACKSPACE:
        return KEY_BACKSPACE;
    case PDESK_KEY_TAB:
        return KEY_TAB;
    case PDESK_KEY_ESCAPE:
        return KEY_ESCAPE;
    case PDESK_KEY_DELETE:
        return KEY_DEL;
    case PDESK_KEY_HOME:
        return KEY_HOME;
    case PDESK_KEY_END:
        return KEY_END;
    case PDESK_KEY_UP:
        return KEY_UPARROW;
    case PDESK_KEY_DOWN:
        return KEY_DOWNARROW;
    case PDESK_KEY_LEFT:
        return KEY_LEFTARROW;
    case PDESK_KEY_RIGHT:
        return KEY_RIGHTARROW;
    case PDESK_KEY_PAGE_UP:
        return KEY_PGUP;
    case PDESK_KEY_PAGE_DOWN:
        return KEY_PGDN;
    default:
        break;
    }

    if (key >= 'a' && key <= 'z') {
        /*
         * В игре WASD дублируют штатные действия Doom: W/S — вперёд и
         * назад, A/D — стрейф. В меню и при вводе имени буквы остаются
         * буквами, иначе нельзя было бы сохранить игру.
         */
        if (gamestate == GS_LEVEL && !menuactive && !paused) {
            switch (key) {
            case 'w':
                return KEY_UPARROW;
            case 's':
                return KEY_DOWNARROW;
            case 'a':
                return KEY_STRAFE_L;
            case 'd':
                return KEY_STRAFE_R;
            default:
                break;
            }
        }

        return (unsigned char)(key - 'a' + 'A');
    }

    if (key >= 0x80) {
        /* Кириллица и прочие байты CP866 Doom не понимает. */
        return 0;
    }

    return (unsigned char)key;
}

/*
 * Присылает отпускание для клавиш, автоповтор которых прекратился.
 * Вызывается из DG_GetKey, то есть каждый раз, когда Doom забирает
 * события, — достаточно часто, чтобы отпускание не запаздывало.
 */
static void release_expired_keys(void) {
    uint32_t now = DG_GetTicksMs();
    int key;

    if (now == 0) {
        return;
    }

    for (key = 1; key < KEY_CODE_COUNT; key++) {
        uint32_t timeout;

        if (!key_held[key]) {
            continue;
        }

        timeout = key_repeated[key] ? KEY_REPEAT_TIMEOUT_MS
                                    : KEY_HOLD_TIMEOUT_MS;

        if ((uint32_t)(now - key_last_seen[key]) > timeout) {
            queue_key(0, (unsigned char)key);
            key_held[key] = 0;
            key_repeated[key] = 0;
        }
    }
}

static void handle_event(const pdesk_event *event) {
    switch (event->kind) {
    case PDESK_EVENT_CLOSE:
        if (window_open) {
            pdesk_window_close();
        }
        exit(0);

    case PDESK_EVENT_KEY_DOWN: {
        unsigned char key = translate_key(event->key);

        if (key != 0) {
            if (!key_held[key]) {
                key_held[key] = 1;
                key_repeated[key] = 0;
                queue_key(1, key);
            } else {
                /*
                 * Автоповтор. Для игры достаточно обновить время, но
                 * меню Doom листаются именно по событиям нажатия,
                 * поэтому повторяем их и здесь.
                 */
                key_repeated[key] = 1;
                queue_key(1, key);
            }

            key_last_seen[key] = DG_GetTicksMs();
        }
        break;
    }

    default:
        break;
    }
}

/*
 * Обрабатывает не более одного события PDesk. timeout_ms == 0 ждёт
 * бесконечно, поэтому нулевое ожидание заменяем на 1 мс.
 */
static void pump_events(unsigned int timeout_ms) {
    pdesk_event event;

    if (pdesk_event_poll(&event, timeout_ms == 0 ? 1 : timeout_ms) > 0) {
        handle_event(&event);
    }
}

void DG_Init(void) {
    key_head = 0;
    key_tail = 0;

    if (pdesk_window_create(0, 0,
                            DOOMGENERIC_RESX + WINDOW_INSET_X,
                            DOOMGENERIC_RESY + WINDOW_INSET_Y,
                            "Doom") < 0) {
        fprintf(stderr, "Doom: не удалось создать окно PDesk\n");
        exit(1);
    }

    window_open = 1;
    pdesk_window_show();

    /* Первый poll нужен, чтобы окно появилось до начала игры. */
    pump_events(50);
}

void DG_DrawFrame(void) {
    /*
     * I_FinishUpdate уже разложил палитру Doom в RGB565, поэтому кадр
     * уходит в PDesk без дополнительного преобразования.
     */
    pdesk_begin_frame();
    pdesk_draw_pixels(0, 0, DOOMGENERIC_RESX, DOOMGENERIC_RESY,
                      DG_ScreenBuffer, PDESK_PIXELS_RGB565);

    /* poll показывает кадр и заодно забирает одно событие ввода. */
    pump_events(1);
}

void DG_SleepMs(uint32_t ms) {
    pump_events(ms);
}

uint32_t DG_GetTicksMs(void) {
    struct timeval value;

    if (gettimeofday(&value, NULL) != 0) {
        return 0;
    }

    return (uint32_t)(value.tv_sec * 1000u + value.tv_usec / 1000u);
}

int DG_GetKey(int *pressed, unsigned char *doomKey) {
    release_expired_keys();

    if (key_head == key_tail) {
        return 0;
    }

    *pressed = key_queue[key_head].pressed;
    *doomKey = key_queue[key_head].key;
    key_head = (key_head + 1) % KEY_QUEUE_SIZE;

    return 1;
}

void DG_SetWindowTitle(const char *title) {
    if (window_open && title != NULL) {
        pdesk_window_set_title(title);
    }
}
