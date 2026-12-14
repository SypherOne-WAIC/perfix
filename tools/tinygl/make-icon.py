#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

"""Рисует icon.bmp 48x48 с шестерёнкой для gears-tinygl."""

import math
import sys

from PIL import Image, ImageDraw


def gear_points(cx, cy, inner, outer, teeth, tooth_depth):
    points = []
    step = 2 * math.pi / teeth
    for i in range(teeth):
        base = i * step
        points.append((cx + inner * math.cos(base), cy + inner * math.sin(base)))
        points.append((cx + outer * math.cos(base + step * 0.12), cy + outer * math.sin(base + step * 0.12)))
        points.append((cx + (outer + tooth_depth) * math.cos(base + step * 0.30), cy + (outer + tooth_depth) * math.sin(base + step * 0.30)))
        points.append((cx + (outer + tooth_depth) * math.cos(base + step * 0.48), cy + (outer + tooth_depth) * math.sin(base + step * 0.48)))
        points.append((cx + outer * math.cos(base + step * 0.66), cy + outer * math.sin(base + step * 0.66)))
        points.append((cx + inner * math.cos(base + step * 0.90), cy + inner * math.sin(base + step * 0.90)))
    return points


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else "icon.bmp"

    image = Image.new("RGB", (48, 48), (24, 38, 54))
    draw = ImageDraw.Draw(image)

    for y in range(48):
        shade = 24 + y // 4
        draw.line([(0, y), (48, y)], fill=(shade, shade + 12, shade + 24))

    draw.ellipse((4, 4, 44, 44), fill=(20, 30, 44), outline=(64, 88, 112))
    draw.ellipse((6, 6, 42, 42), fill=(36, 52, 72))

    points = gear_points(24, 24, 7, 15, 8, 3.2)
    draw.polygon(points, fill=(196, 208, 220), outline=(120, 136, 152))

    points = gear_points(24, 24, 7, 14, 8, 2.4)
    draw.polygon(points, fill=(214, 226, 238), outline=(140, 156, 172))

    draw.ellipse((18, 18, 30, 30), fill=(52, 70, 92), outline=(24, 34, 48))
    draw.ellipse((21, 21, 27, 27), fill=(30, 42, 58))

    draw.arc((8, 8, 40, 40), 200, 320, fill=(104, 148, 196))
    image.save(path, "BMP")


if __name__ == "__main__":
    main()
