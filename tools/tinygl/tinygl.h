// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PERFIX_TINYGL_H
#define PERFIX_TINYGL_H

/*
 * Небольшая обёртка TinyGL для PDesk.
 *
 * Приложение создаёт контекст, вызывает обычные функции OpenGL из
 * <GL/gl.h> и в конце кадра отдаёт кадр в окно через tgl_present().
 * Внутри используется 16-битный формат RGB565 (он же понимает PDesk).
 */

#ifdef __cplusplus
extern "C" {
#endif

typedef struct tgl_context tgl_context;

/* Создаёт контекст; ширина округляется вниз до кратного четырём. */
tgl_context *tgl_create(int width, int height);

/* Уничтожает контекст. */
void tgl_destroy(tgl_context *context);

/* Делает контекст текущим (нужно при нескольких контекстах). */
void tgl_make_current(tgl_context *context);

int tgl_width(tgl_context *context);
int tgl_height(tgl_context *context);

/* Байт между строками пиксельного буфера. */
int tgl_stride(tgl_context *context);

/* Указатель на кадр RGB565 в памяти. */
const void *tgl_pixels(tgl_context *context);

/* Меняет размер буфера и Z-буфера. */
int tgl_resize(tgl_context *context, int width, int height);

/* Отправляет кадр в текущее окно PDesk. */
int tgl_present(tgl_context *context);
int tgl_present_at(tgl_context *context, int x, int y);

#ifdef __cplusplus
}
#endif

#endif /* PERFIX_TINYGL_H */
