// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/*
 * Звуковой модуль doomgeneric для Perfix.
 *
 * Doom отдаёт эффекты в формате DMX (8-битный беззнаковый PCM с
 * заголовком). Здесь они один раз раскрываются в 48 кГц, 16 бит,
 * стерео и смешиваются в буфер, который неблокирующе отправляется
 * драйверу AC'97 через plibc. Музыка (MIDI) не поддерживается:
 * модуль заглушён, чтобы Doom не пытался инициализировать OPL.
 */

#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>

#include "audio.h"
#include "deh_str.h"
#include "doomtype.h"
#include "i_sound.h"
#include "m_misc.h"
#include "w_wad.h"
#include "z_zone.h"

#define MIX_RATE 48000
#define NUM_CHANNELS 16
/* Не больше 100 мс за один вызов, иначе после паузы звук «догонял» бы. */
#define MAX_FRAMES (MIX_RATE / 10)

struct cached_sfx {
    int16_t *samples;
    int frames;
};

struct mixing_channel {
    const int16_t *samples;
    int frames;
    uint32_t position; /* 8.8: старшие 24 бита — номер кадра. */
    int left;
    int right;
    int active;
};

static struct mixing_channel channels[NUM_CHANNELS];
static int16_t mix_buffer[MAX_FRAMES * 2];

static int sound_initialized;
static int use_sfx_prefix;
static uint64_t last_time_us;

int use_libsamplerate = 0;
float libsamplerate_scale = 0.65f;

static uint64_t now_microseconds(void) {
    struct timeval value;

    if (gettimeofday(&value, NULL) != 0) {
        return 0;
    }

    return (uint64_t)value.tv_sec * 1000000u + (uint64_t)value.tv_usec;
}

static void get_sfx_lump_name(sfxinfo_t *sfx, char *buffer, size_t size) {
    if (sfx->link != NULL) {
        sfx = sfx->link;
    }

    if (use_sfx_prefix) {
        M_snprintf(buffer, size, "ds%s", DEH_String(sfx->name));
    } else {
        M_StringCopy(buffer, DEH_String(sfx->name), size);
    }
}

static int perfix_get_sfx_lump_num(sfxinfo_t *sfx) {
    char name[9];

    get_sfx_lump_name(sfx, name, sizeof(name));

    return W_GetNumForName(name);
}

/*
 * Повторяет разбор DMX из i_sdlsound.c: первые и последние 16 байт
 * данных традиционно пропускаются, как это делает DMX.
 */
static struct cached_sfx *cache_sfx(sfxinfo_t *sfx) {
    struct cached_sfx *cached;
    unsigned char *lump;
    uint8_t *data;
    const uint8_t *source;
    unsigned int lumplen;
    unsigned int length;
    int samplerate;
    int frames;
    int i;
    uint32_t ratio;

    if (sfx->driver_data != NULL) {
        return (struct cached_sfx *)sfx->driver_data;
    }

    if (sfx->lumpnum < 0) {
        return NULL;
    }

    lump = W_CacheLumpNum(sfx->lumpnum, PU_STATIC);
    lumplen = W_LumpLength(sfx->lumpnum);

    if (lumplen < 40 || lump[0] != 0x03 || lump[1] != 0x00) {
        W_ReleaseLumpNum(sfx->lumpnum);
        return NULL;
    }

    samplerate = (lump[3] << 8) | lump[2];
    length = (uint32_t)lump[4] | ((uint32_t)lump[5] << 8)
        | ((uint32_t)lump[6] << 16) | ((uint32_t)lump[7] << 24);

    if (samplerate <= 0 || length <= 48 || length > lumplen - 8) {
        W_ReleaseLumpNum(sfx->lumpnum);
        return NULL;
    }

    data = lump + 16;
    length -= 32;
    source = data + 8;

    frames = (int)(((uint64_t)length * MIX_RATE) / (unsigned int)samplerate);

    if (frames <= 0) {
        W_ReleaseLumpNum(sfx->lumpnum);
        return NULL;
    }

    cached = malloc(sizeof(*cached) + (size_t)frames * 4);

    if (cached == NULL) {
        W_ReleaseLumpNum(sfx->lumpnum);
        return NULL;
    }

    cached->samples = (int16_t *)(cached + 1);
    cached->frames = frames;

    ratio = (uint32_t)(((uint64_t)length << 8) / (unsigned int)frames);

    for (i = 0; i < frames; i++) {
        uint32_t at = (uint32_t)i * ratio;
        unsigned int index = at >> 8;
        int16_t sample;

        if (index >= length) {
            index = length - 1;
        }

        sample = (int16_t)((source[index] | (source[index] << 8)) - 32768);
        cached->samples[i * 2] = sample;
        cached->samples[i * 2 + 1] = sample;
    }

    W_ReleaseLumpNum(sfx->lumpnum);
    sfx->driver_data = cached;

    return cached;
}

static void set_channel_volume(struct mixing_channel *channel, int vol, int sep) {
    int left = ((254 - sep) * vol) / 127;
    int right = (sep * vol) / 127;

    if (left < 0) {
        left = 0;
    } else if (left > 255) {
        left = 255;
    }

    if (right < 0) {
        right = 0;
    } else if (right > 255) {
        right = 255;
    }

    channel->left = left;
    channel->right = right;
}

static boolean perfix_init_sound(boolean prefix) {
    use_sfx_prefix = prefix;
    sound_initialized = true;
    last_time_us = now_microseconds();

    /* На случай, если предыдущая игра не остановила поток. */
    perfix_audio_stop();

    return true;
}

static void perfix_shutdown_sound(void) {
    perfix_audio_stop();
    sound_initialized = false;
}

static void perfix_update_sound_params(int handle, int vol, int sep) {
    if (!sound_initialized || handle < 0 || handle >= NUM_CHANNELS) {
        return;
    }

    set_channel_volume(&channels[handle], vol, sep);
}

static int perfix_start_sound(sfxinfo_t *sfxinfo, int channel, int vol, int sep) {
    struct cached_sfx *cached;

    if (!sound_initialized || channel < 0 || channel >= NUM_CHANNELS) {
        return -1;
    }

    cached = cache_sfx(sfxinfo);

    if (cached == NULL) {
        return -1;
    }

    channels[channel].samples = cached->samples;
    channels[channel].frames = cached->frames;
    channels[channel].position = 0;
    channels[channel].active = 1;
    set_channel_volume(&channels[channel], vol, sep);

    return channel;
}

static void perfix_stop_sound(int handle) {
    if (handle >= 0 && handle < NUM_CHANNELS) {
        channels[handle].active = 0;
    }
}

static boolean perfix_sound_is_playing(int handle) {
    if (!sound_initialized || handle < 0 || handle >= NUM_CHANNELS) {
        return false;
    }

    return channels[handle].active != 0;
}

static int16_t add_clamped(int16_t current, int32_t value) {
    int32_t mixed = (int32_t)current + value;

    if (mixed > 32767) {
        return 32767;
    }

    if (mixed < -32768) {
        return -32768;
    }

    return (int16_t)mixed;
}

static void mix_channels(int frames) {
    int channel;

    memset(mix_buffer, 0, (size_t)frames * 4);

    for (channel = 0; channel < NUM_CHANNELS; channel++) {
        struct mixing_channel *current = &channels[channel];
        int available;
        int count;
        int i;

        if (!current->active) {
            continue;
        }

        available = current->frames - (int)(current->position >> 8);

        if (available <= 0) {
            current->active = 0;
            continue;
        }

        count = frames < available ? frames : available;

        for (i = 0; i < count; i++) {
            uint32_t position = current->position + ((uint32_t)i << 8);
            unsigned int index = position >> 8;
            int fraction = (int)(position & 255);
            int16_t left_a = current->samples[index * 2];
            int16_t right_a = current->samples[index * 2 + 1];
            int16_t left_b = left_a;
            int16_t right_b = right_a;
            int32_t left;
            int32_t right;

            if (index + 1 < (unsigned int)current->frames) {
                left_b = current->samples[(index + 1) * 2];
                right_b = current->samples[(index + 1) * 2 + 1];
            }

            left = left_a + (((int32_t)left_b - left_a) * fraction >> 8);
            right = right_a + (((int32_t)right_b - right_a) * fraction >> 8);

            mix_buffer[i * 2] = add_clamped(
                mix_buffer[i * 2],
                (left * current->left) >> 8
            );
            mix_buffer[i * 2 + 1] = add_clamped(
                mix_buffer[i * 2 + 1],
                (right * current->right) >> 8
            );
        }

        current->position += (uint32_t)count << 8;

        if ((int)(current->position >> 8) >= current->frames) {
            current->active = 0;
        }
    }

    perfix_audio_write(mix_buffer, (unsigned int)frames * 4);
}

static void perfix_update_sound(void) {
    uint64_t now;
    uint64_t elapsed;
    int frames;

    if (!sound_initialized) {
        return;
    }

    now = now_microseconds();
    elapsed = now - last_time_us;

    if (elapsed > 100000) {
        elapsed = 100000;
    }

    last_time_us = now;
    frames = (int)((elapsed * MIX_RATE) / 1000000u);

    if (frames > MAX_FRAMES) {
        frames = MAX_FRAMES;
    }

    if (frames <= 0) {
        return;
    }

    mix_channels(frames);
}

static void perfix_cache_sounds(sfxinfo_t *sounds, int num_sounds) {
    (void)sounds;
    (void)num_sounds;
}

static snddevice_t sound_perfix_devices[] = {
    SNDDEVICE_SB,
    SNDDEVICE_PAS,
    SNDDEVICE_GUS,
    SNDDEVICE_WAVEBLASTER,
    SNDDEVICE_SOUNDCANVAS,
    SNDDEVICE_AWE32,
};

sound_module_t DG_sound_module = {
    sound_perfix_devices,
    (int)(sizeof(sound_perfix_devices) / sizeof(sound_perfix_devices[0])),
    perfix_init_sound,
    perfix_shutdown_sound,
    perfix_get_sfx_lump_num,
    perfix_update_sound,
    perfix_update_sound_params,
    perfix_start_sound,
    perfix_stop_sound,
    perfix_sound_is_playing,
    perfix_cache_sounds,
};

/*
 * Музыка: заглушка. Doom продолжает работать, просто без MIDI.
 */

static boolean perfix_init_music(void) {
    return true;
}

static void perfix_shutdown_music(void) {
}

static void perfix_set_music_volume(int volume) {
    (void)volume;
}

static void perfix_pause_music(void) {
}

static void perfix_resume_music(void) {
}

static void *perfix_register_song(void *data, int len) {
    (void)len;
    return data;
}

static void perfix_unregister_song(void *handle) {
    (void)handle;
}

static void perfix_play_song(void *handle, boolean looping) {
    (void)handle;
    (void)looping;
}

static void perfix_stop_song(void) {
}

static boolean perfix_music_is_playing(void) {
    return false;
}

music_module_t DG_music_module = {
    sound_perfix_devices,
    (int)(sizeof(sound_perfix_devices) / sizeof(sound_perfix_devices[0])),
    perfix_init_music,
    perfix_shutdown_music,
    perfix_set_music_volume,
    perfix_pause_music,
    perfix_resume_music,
    perfix_register_song,
    perfix_unregister_song,
    perfix_play_song,
    perfix_stop_song,
    perfix_music_is_playing,
    NULL,
};
