#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

"""Рисует icon.bmp 48x48 с какодемоном для пакета doom.

Какодемон — узнаваемый монстр из DOOM: красный шар с одним глазом,
рогами и зубастой пастью. Иконка не должна совпадать с шестерёнкой
gears-tinygl, поэтому у неё свой силуэт и красная палитра.
"""

import sys

from PIL import Image, ImageDraw

SIZE = 48


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else "icon.bmp"

    image = Image.new("RGB", (SIZE, SIZE), (10, 7, 9))
    draw = ImageDraw.Draw(image)

    # Тёмно-красное свечение вокруг монстра.
    for y in range(SIZE):
        for x in range(SIZE):
            dx = (x - SIZE / 2) / 22
            dy = (y - SIZE / 2) / 22
            glow = max(0.0, 1.0 - (dx * dx + dy * dy) ** 0.5)
            draw.point(
                (x, y),
                (
                    int(14 + 80 * glow),
                    int(6 + 10 * glow),
                    int(8 + 8 * glow),
                ),
            )

    # Шар тела и его подсветка сверху.
    draw.ellipse((5, 11, 42, 44), fill=(150, 22, 18), outline=(70, 8, 8))
    draw.ellipse((7, 13, 40, 42), fill=(184, 34, 24))
    draw.ellipse((11, 13, 36, 26), fill=(214, 58, 38))

    # Костяные рога.
    draw.polygon([(11, 14), (6, 4), (15, 10)], fill=(206, 190, 160), outline=(90, 74, 60))
    draw.polygon([(36, 14), (41, 4), (32, 10)], fill=(206, 190, 160), outline=(90, 74, 60))

    # Единственный зелёный глаз.
    draw.ellipse((15, 18, 32, 37), fill=(60, 90, 30), outline=(40, 50, 20))
    draw.ellipse((17, 20, 30, 35), fill=(110, 190, 60))
    draw.ellipse((20, 23, 27, 32), fill=(20, 40, 16))
    draw.ellipse((22, 25, 24, 28), fill=(190, 240, 150))

    # Нависающие брови.
    draw.line([(13, 16), (23, 20)], fill=(80, 10, 10), width=2)
    draw.line([(34, 16), (24, 20)], fill=(80, 10, 10), width=2)

    # Тёмная пасть и зубы.
    draw.ellipse((10, 33, 37, 46), fill=(60, 4, 6))
    draw.polygon([(12, 36), (17, 40), (12, 41)], fill=(235, 225, 200))
    draw.polygon([(18, 38), (22, 42), (18, 42)], fill=(235, 225, 200))
    draw.polygon([(24, 38), (28, 42), (24, 42)], fill=(235, 225, 200))
    draw.polygon([(30, 38), (35, 41), (30, 42)], fill=(235, 225, 200))
    draw.polygon([(16, 41), (20, 37), (20, 42)], fill=(235, 225, 200))
    draw.polygon([(27, 41), (31, 37), (31, 42)], fill=(235, 225, 200))

    image.save(path, "BMP")
    print(f"icon: {SIZE}x{SIZE} -> {path}")


if __name__ == "__main__":
    sys.exit(main())
