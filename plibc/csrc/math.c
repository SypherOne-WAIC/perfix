// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/*
 * Математическая библиотека Perfix.
 *
 * Реализация намеренно не зависит от libm и libgcc: только арифметика
 * double и разбор битов формата IEEE-754. Это позволяет использовать
 * функции в freestanding-программах и при сборке TinyGL обычным gcc
 * или tcc.
 */

#include <math.h>

typedef union {
    double value;
    struct {
        unsigned int low;
        unsigned int high;
    } word;
} DoubleBits;

static double bits_double(unsigned int low, unsigned int high) {
    DoubleBits bits;
    bits.word.low = low;
    bits.word.high = high;
    return bits.value;
}

static double quiet_nan(void) {
    return bits_double(0x00000000u, 0x7ff80000u);
}

static double positive_infinity(void) {
    return bits_double(0x00000000u, 0x7ff00000u);
}

int __signbit(double x) {
    DoubleBits bits;
    bits.value = x;
    return (int)(bits.word.high >> 31);
}

double fabs(double x) {
    DoubleBits bits;
    bits.value = x;
    bits.word.high &= 0x7fffffffu;
    return bits.value;
}

double copysign(double x, double y) {
    DoubleBits a;
    DoubleBits b;
    a.value = x;
    b.value = y;
    a.word.high = (a.word.high & 0x7fffffffu) | (b.word.high & 0x80000000u);
    return a.value;
}

/* Возвращает экспоненту двоичного представления (несмещённую). */
static int binary_exponent(double x) {
    DoubleBits bits;
    bits.value = x;
    return (int)((bits.word.high >> 20) & 0x7ff) - 1023;
}

/* Убирает дробную часть, округляя к нулю. */
static double truncate_to_integer(double x) {
    if (isnan(x) || isinf(x) || x == 0.0) {
        return x;
    }

    int exponent = binary_exponent(x);

    if (exponent >= 52) {
        return x;
    }

    if (exponent < 0) {
        return copysign(0.0, x);
    }

    DoubleBits bits;
    bits.value = x;
    int clear = 52 - exponent;

    if (clear >= 32) {
        bits.word.low = 0;
        int high_clear = clear - 32;

        if (high_clear >= 20) {
            bits.word.high &= 0xfff00000u;
        } else if (high_clear > 0) {
            bits.word.high &= ~((1u << high_clear) - 1u);
        }
    } else if (clear > 0) {
        bits.word.low &= ~((1u << clear) - 1u);
    }

    return bits.value;
}

double trunc(double x) {
    return truncate_to_integer(x);
}

double floor(double x) {
    double truncated = truncate_to_integer(x);

    if (truncated != x && x < 0.0) {
        return truncated - 1.0;
    }

    return truncated;
}

double ceil(double x) {
    double truncated = truncate_to_integer(x);

    if (truncated != x && x > 0.0) {
        return truncated + 1.0;
    }

    return truncated;
}

double round(double x) {
    if (x >= 0.0) {
        return floor(x + 0.5);
    }

    return ceil(x - 0.5);
}

double rint(double x) {
    double truncated = truncate_to_integer(x);
    double fraction = x - truncated;

    if (fraction > 0.5) {
        return truncated + 1.0;
    }

    if (fraction < -0.5) {
        return truncated - 1.0;
    }

    if (fraction == 0.5 || fraction == -0.5) {
        /* Ближайшее чётное. */
        if (fmod(truncated, 2.0) != 0.0) {
            return truncated + (x > 0.0 ? 1.0 : -1.0);
        }
    }

    return truncated;
}

double nearbyint(double x) {
    return rint(x);
}

/*
 * Остаток от деления. Масштабируем делитель степенями двойки, поэтому
 * число итераций пропорционально разнице экспонент, а не величине x.
 */
double fmod(double x, double y) {
    if (isnan(x) || isnan(y) || isinf(x) || y == 0.0) {
        return quiet_nan();
    }

    if (isinf(y)) {
        return x;
    }

    double ax = fabs(x);
    double ay = fabs(y);

    if (ax < ay) {
        return x;
    }

    double divisor = ay;

    while (divisor <= ax) {
        double next = divisor * 2.0;

        if (isinf(next)) {
            break;
        }

        divisor = next;
    }

    while (divisor >= ay) {
        if (ax >= divisor) {
            ax -= divisor;
        }

        if (divisor <= ay) {
            break;
        }

        divisor *= 0.5;
    }

    return copysign(ax, x);
}

// ldexp/ldexpf предоставляет libc.c (через long double), чтобы не
// дублировать символы при компоновке.

double frexp(double x, int *exponent) {
    if (exponent != 0) {
        *exponent = 0;
    }

    if (x == 0.0 || isnan(x) || isinf(x)) {
        return x;
    }

    if (x < 2.2250738585072014e-308 && x > -2.2250738585072014e-308) {
        /* Субнормальное число: нормализуем умножением на 2^54. */
        double result = frexp(x * 18014398509481984.0, exponent);

        if (exponent != 0) {
            *exponent -= 54;
        }

        return result;
    }

    int exp = binary_exponent(x);
    DoubleBits bits;
    bits.value = x;
    bits.word.high = (bits.word.high & 0x800fffffu) | 0x3fe00000u;

    if (exponent != 0) {
        *exponent = exp + 1;
    }

    return bits.value;
}

double modf(double x, double *integer) {
    double whole = truncate_to_integer(x);

    if (integer != 0) {
        *integer = whole;
    }

    return x - whole;
}

double sqrt(double x) {
    if (isnan(x) || x < 0.0) {
        return quiet_nan();
    }

    if (x == 0.0 || isinf(x)) {
        return x;
    }

    /* Начальное приближение по «магической» константе. */
    DoubleBits bits;
    bits.value = x;
    bits.word.high = (bits.word.high >> 1) + 0x1ff80000u;
    bits.word.low = 0;
    double guess = bits.value;

    /* Итерации Ньютона: 6 шагов достаточно для double. */
    for (int i = 0; i < 6; i++) {
        guess = 0.5 * (guess + x / guess);
    }

    return guess;
}

double hypot(double x, double y) {
    double ax = fabs(x);
    double ay = fabs(y);

    if (ax < ay) {
        double t = ax;
        ax = ay;
        ay = t;
    }

    if (ax == 0.0) {
        return 0.0;
    }

    double ratio = ay / ax;
    return ax * sqrt(1.0 + ratio * ratio);
}

double fmin(double x, double y) {
    if (isnan(x)) {
        return y;
    }

    if (isnan(y)) {
        return x;
    }

    return x < y ? x : y;
}

double fmax(double x, double y) {
    if (isnan(x)) {
        return y;
    }

    if (isnan(y)) {
        return x;
    }

    return x > y ? x : y;
}

/* Приводит угол к отрезку [-pi, pi]. */
static double reduce_angle(double x) {
    /*
     * 2*pi не представимо в double точно. Старшая часть даёт точный
     * остаток fmod, а младшая поправка компенсирует накопленную ошибку
     * при большом числе оборотов (например, sin(1e9)).
     */
    const double two_pi_hi = 6.283185307179586;
    const double two_pi_lo = 2.4492935982947064e-16;
    double rest = fmod(x, two_pi_hi);

    /*
     * Для очень больших аргументов поправка сама теряет смысл без
     * полного алгоритма Пейна—Хэнека, поэтому не применяем её.
     */
    if (fabs(x) < 1e15) {
        double turns = (x - rest) / two_pi_hi;
        rest -= turns * two_pi_lo;
    }

    if (rest > M_PI) {
        rest -= two_pi_hi;
    } else if (rest < -M_PI) {
        rest += two_pi_hi;
    }

    return rest;
}

double sin(double x) {
    if (isnan(x) || isinf(x)) {
        return quiet_nan();
    }

    double angle = reduce_angle(x);
    double square = angle * angle;

    /* Ряд Тейлора для sin(x). */
    double term = angle;
    double sum = angle;

    for (int n = 1; n <= 12; n++) {
        term *= -square / (double)((2 * n) * (2 * n + 1));
        sum += term;

        if (fabs(term) < 1e-19) {
            break;
        }
    }

    return sum;
}

double cos(double x) {
    if (isnan(x) || isinf(x)) {
        return quiet_nan();
    }

    double angle = reduce_angle(x);
    double square = angle * angle;

    /* Ряд Тейлора для cos(x). */
    double term = 1.0;
    double sum = 1.0;

    for (int n = 1; n <= 12; n++) {
        term *= -square / (double)((2 * n - 1) * (2 * n));
        sum += term;

        if (fabs(term) < 1e-19) {
            break;
        }
    }

    return sum;
}

double tan(double x) {
    return sin(x) / cos(x);
}

double atan(double x) {
    if (isnan(x)) {
        return x;
    }

    if (isinf(x)) {
        return copysign(M_PI_2, x);
    }

    if (x < 0.0) {
        return -atan(-x);
    }

    if (x > 1.0) {
        return M_PI_2 - atan(1.0 / x);
    }

    /* Уменьшаем аргумент: atan(x) = 2 * atan(x / (1 + sqrt(1 + x^2))). */
    double scale = 1.0;

    for (int i = 0; i < 4; i++) {
        x = x / (1.0 + sqrt(1.0 + x * x));
        scale *= 2.0;
    }

    double square = x * x;
    double term = x;
    double sum = x;

    for (int n = 1; n < 20; n++) {
        term *= -square;
        double add = term / (double)(2 * n + 1);
        sum += add;

        if (fabs(add) < 1e-19) {
            break;
        }
    }

    return scale * sum;
}

double atan2(double y, double x) {
    if (isnan(x) || isnan(y)) {
        return quiet_nan();
    }

    if (y == 0.0) {
        if (x < 0.0 || (x == 0.0 && __signbit(x))) {
            return copysign(M_PI, y == 0.0 ? y : 1.0);
        }

        return copysign(0.0, y);
    }

    if (x == 0.0) {
        return copysign(M_PI_2, y);
    }

    if (x > 0.0) {
        return atan(y / x);
    }

    if (y > 0.0) {
        return atan(y / x) + M_PI;
    }

    return atan(y / x) - M_PI;
}

double asin(double x) {
    if (isnan(x) || x < -1.0 || x > 1.0) {
        return quiet_nan();
    }

    return atan2(x, sqrt(1.0 - x * x));
}

double acos(double x) {
    if (isnan(x) || x < -1.0 || x > 1.0) {
        return quiet_nan();
    }

    return atan2(sqrt(1.0 - x * x), x);
}

double exp(double x) {
    if (isnan(x)) {
        return x;
    }

    if (x > 709.782712893384) {
        return positive_infinity();
    }

    if (x < -745.1332191019411) {
        return 0.0;
    }

    const double ln2 = 0.69314718055994530942;
    int scale = (int)(x / ln2);
    double remainder = x - (double)scale * ln2;

    /* Ряд для exp(r), |r| <= ln2 / 2. */
    double term = 1.0;
    double sum = 1.0;

    for (int n = 1; n <= 24; n++) {
        term *= remainder / (double)n;
        sum += term;

        if (fabs(term) < 1e-20) {
            break;
        }
    }

    return ldexp(sum, scale);
}

double exp2(double x) {
    if (isnan(x)) {
        return x;
    }

    int scale = (int)floor(x);
    double fraction = x - (double)scale;

    return ldexp(exp(fraction * 0.69314718055994530942), scale);
}

double expm1(double x) {
    return exp(x) - 1.0;
}

double log(double x) {
    if (isnan(x) || x < 0.0) {
        return quiet_nan();
    }

    if (x == 0.0) {
        return -positive_infinity();
    }

    if (isinf(x)) {
        return x;
    }

    if (x < 2.2250738585072014e-308) {
        /* Субнормальные числа нормализуем до разбора экспоненты. */
        return log(x * 18014398509481984.0) - 54.0 * 0.69314718055994530942;
    }

    int exponent = binary_exponent(x);
    double mantissa = ldexp(x, -exponent);

    /* mantissa в [1, 2); при необходимости сдвигаем к [0.5, 1). */
    if (mantissa >= 1.5) {
        mantissa *= 0.5;
        exponent += 1;
    }

    /* log(m) = 2 * atanh((m - 1) / (m + 1)). */
    double z = (mantissa - 1.0) / (mantissa + 1.0);
    double square = z * z;
    double term = z;
    double sum = z;

    for (int n = 1; n < 30; n++) {
        term *= square;
        double add = term / (double)(2 * n + 1);
        sum += add;

        if (fabs(add) < 1e-19) {
            break;
        }
    }

    return 2.0 * sum + (double)exponent * 0.69314718055994530942;
}

double log2(double x) {
    return log(x) * 1.4426950408889634074;
}

double log10(double x) {
    return log(x) * 0.43429448190325182765;
}

double log1p(double x) {
    return log(1.0 + x);
}

double pow(double x, double y) {
    if (y == 0.0) {
        return 1.0;
    }

    if (isnan(x) || isnan(y)) {
        return quiet_nan();
    }

    if (x == 1.0) {
        return 1.0;
    }

    if (x == 0.0) {
        if (y > 0.0) {
            return (__signbit(x) && fmod(y, 2.0) != 0.0) ? -0.0 : 0.0;
        }

        return positive_infinity();
    }

    if (x > 0.0) {
        return exp(y * log(x));
    }

    /* Отрицательное основание: результат вещественный только для целого y. */
    double whole = truncate_to_integer(y);

    if (whole != y) {
        return quiet_nan();
    }

    double magnitude = exp(y * log(-x));

    if (fmod(fabs(y), 2.0) != 0.0) {
        return -magnitude;
    }

    return magnitude;
}

float fabsf(float x) { return (float)fabs((double)x); }
float floorf(float x) { return (float)floor((double)x); }
float ceilf(float x) { return (float)ceil((double)x); }
float truncf(float x) { return (float)trunc((double)x); }
float roundf(float x) { return (float)round((double)x); }
float sqrtf(float x) { return (float)sqrt((double)x); }
float fmodf(float x, float y) { return (float)fmod((double)x, (double)y); }
float frexpf(float x, int *exponent) { return (float)frexp((double)x, exponent); }

float modff(float x, float *integer) {
    double whole = 0.0;
    float fraction = (float)modf((double)x, &whole);

    if (integer != 0) {
        *integer = (float)whole;
    }

    return fraction;
}

float sinf(float x) { return (float)sin((double)x); }
float cosf(float x) { return (float)cos((double)x); }
float tanf(float x) { return (float)tan((double)x); }
float asinf(float x) { return (float)asin((double)x); }
float acosf(float x) { return (float)acos((double)x); }
float atanf(float x) { return (float)atan((double)x); }
float atan2f(float y, float x) { return (float)atan2((double)y, (double)x); }
float expf(float x) { return (float)exp((double)x); }
float logf(float x) { return (float)log((double)x); }
float log10f(float x) { return (float)log10((double)x); }
float powf(float x, float y) { return (float)pow((double)x, (double)y); }
float copysignf(float x, float y) { return (float)copysign((double)x, (double)y); }
float fminf(float x, float y) { return (float)fmin((double)x, (double)y); }
float fmaxf(float x, float y) { return (float)fmax((double)x, (double)y); }
