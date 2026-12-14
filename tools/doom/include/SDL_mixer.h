// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/*
 * Заглушка для i_sound.c: при включённом FEATURE_SOUND он включает
 * SDL_mixer.h, но в Perfix используется собственный звуковой модуль,
 * и ни один тип из SDL_mixer не нужен.
 */
#ifndef PERFIX_STUB_SDL_MIXER_H
#define PERFIX_STUB_SDL_MIXER_H
#endif
