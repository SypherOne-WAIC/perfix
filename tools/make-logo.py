#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

"""Собирает pdesk/src/logo.bin из исходного PNG с логотипом Perfix.

Логотип обрезается по содержимому, масштабируется и сохраняется как
RGB565 (little-endian) без заголовка. Размеры дублируются в
pdesk/src/logo.rs. Белый фон исходника остаётся: на экране входа логотип
рисуется на белой карточке.

Использование: python3 tools/make-logo.py /path/to/perfixlogo.png
"""

import struct
import sys

from PIL import Image

WIDTH = 240
HEIGHT = 125
OUTPUT = "pdesk/src/logo.bin"


def content_box(image):
    """Границы содержимого без однопиксельной чёрной рамки по краям."""
    pixels = image.load()
    width, height = image.size
    left, top = width, height
    right, bottom = -1, -1

    for y in range(2, height - 2):
        for x in range(2, width - 2):
            r, g, b = pixels[x, y]

            if min(r, g, b) < 235:
                left = min(left, x)
                right = max(right, x)
                top = min(top, y)
                bottom = max(bottom, y)

    if right < left or bottom < top:
        return (0, 0, width, height)

    margin = 2
    return (
        max(0, left - margin),
        max(0, top - margin),
        min(width, right + 1 + margin),
        min(height, bottom + 1 + margin),
    )


def main():
    if len(sys.argv) != 2:
        print(__doc__)
        return 1

    image = Image.open(sys.argv[1]).convert("RGB")
    image = image.crop(content_box(image))
    image = image.resize((WIDTH, HEIGHT), Image.LANCZOS)
    pixels = image.load()

    data = bytearray()

    for y in range(HEIGHT):
        for x in range(WIDTH):
            r, g, b = pixels[x, y]
            value = ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)
            data += struct.pack("<H", value)

    with open(OUTPUT, "wb") as output:
        output.write(data)

    image.save("/tmp/opencode/logo-preview.png")
    print(f"logo: {WIDTH}x{HEIGHT}, {len(data)} bytes -> {OUTPUT}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
