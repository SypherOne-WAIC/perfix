// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

#ifndef PERFIX_AUDIO_H
#define PERFIX_AUDIO_H

/*
 * Аудиовыход Perfix (AC'97).
 *
 * Формат: 48000 Гц, 16 бит со знаком, стерео, чередование L, R.
 * Вызов неблокирующий: данные копируются в очередь драйвера.
 */

#ifdef __cplusplus
extern "C" {
#endif

/* Возвращает число принятых байт (может быть меньше bytes). */
int perfix_audio_write(const void *samples, unsigned int bytes);

/* Останавливает воспроизведение и очищает очередь. */
void perfix_audio_stop(void);

#ifdef __cplusplus
}
#endif

#endif /* PERFIX_AUDIO_H */
