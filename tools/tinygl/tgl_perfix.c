// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/*
 * Мост между TinyGL и PDesk.
 *
 * TinyGL рисует в собственный 16-битный буфер. PDesk умеет принимать
 * такой буфер вызовом pdesk_draw_pixels(), поэтому отдельный blit не
 * нужен: кадр передаётся как есть.
 */

#include <stdlib.h>

#include "zbuffer.h"
#include "zgl.h"

#include "tinygl.h"

/*
 * Прямой вызов SDK PDesk (int 0x80, EAX = 0x500, EBX = указатель на
 * аргументы). Так библиотека не зависит от версии pdesk.h в libc и
 * работает со старыми установленными системами.
 */
struct tgl_pdesk_call {
    unsigned int op;
    int x;
    int y;
    int w;
    int h;
    unsigned int color;
    unsigned int color2;
    unsigned int flags;
    unsigned int ptr;
    unsigned int len;
};

#define TGL_OP_DRAW_PIXELS 19u
#define TGL_PIXELS_RGB565 1u
#define TGL_SYS_PDESK 0x500u

static int tgl_pdesk_call(struct tgl_pdesk_call *call) {
    int result;

    __asm__ __volatile__(
        "int $0x80"
        : "=a"(result)
        : "a"(TGL_SYS_PDESK), "b"(call)
        : "memory", "cc"
    );

    return result;
}

struct tgl_context {
    ZBuffer *zb;
};

tgl_context *tgl_create(int width, int height) {
    if (width < 4 || height < 1) {
        return NULL;
    }

    width &= ~3;

    ZBuffer *zb = ZB_open(width, height, ZB_MODE_5R6G5B, 0, NULL, NULL, NULL);

    if (zb == NULL) {
        return NULL;
    }

    glInit(zb);

    tgl_context *context = (tgl_context *)malloc(sizeof(*context));

    if (context == NULL) {
        ZB_close(zb);
        return NULL;
    }

    context->zb = zb;
    return context;
}

void tgl_destroy(tgl_context *context) {
    if (context == NULL) {
        return;
    }

    glClose();
    ZB_close(context->zb);
    free(context);
}

void tgl_make_current(tgl_context *context) {
    if (context == NULL) {
        return;
    }

    GLContext *gl = gl_get_context();

    if (gl != NULL) {
        gl->zb = context->zb;
    }
}

int tgl_width(tgl_context *context) {
    return context != NULL ? context->zb->xsize : 0;
}

int tgl_height(tgl_context *context) {
    return context != NULL ? context->zb->ysize : 0;
}

int tgl_stride(tgl_context *context) {
    return context != NULL ? context->zb->linesize : 0;
}

const void *tgl_pixels(tgl_context *context) {
    return context != NULL ? context->zb->pbuf : NULL;
}

int tgl_resize(tgl_context *context, int width, int height) {
    if (context == NULL || width < 4 || height < 1) {
        return -1;
    }

    ZB_resize(context->zb, NULL, width, height);
    tgl_make_current(context);
    glViewport(0, 0, context->zb->xsize, context->zb->ysize);
    return 0;
}

int tgl_present_at(tgl_context *context, int x, int y) {
    if (context == NULL) {
        return -1;
    }

    struct tgl_pdesk_call call;
    call.op = TGL_OP_DRAW_PIXELS;
    call.x = x;
    call.y = y;
    call.w = context->zb->xsize;
    call.h = context->zb->ysize;
    call.color = 0;
    call.color2 = 0;
    call.flags = TGL_PIXELS_RGB565;
    call.ptr = (unsigned int)context->zb->pbuf;
    call.len = (unsigned int)context->zb->linesize;

    return tgl_pdesk_call(&call);
}

int tgl_present(tgl_context *context) {
    return tgl_present_at(context, 0, 0);
}
