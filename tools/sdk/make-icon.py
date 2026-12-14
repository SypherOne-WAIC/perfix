# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

import struct

w = h = 48
rows = []

for y in range(h):
    row = bytearray()
    for x in range(w):
        b = max(0, 40 + int(60 * y / h))
        g = max(0, 70 + int(90 * x / w))
        r = 30

        if x < 3 or x >= w - 3 or y < 3 or y >= h - 3:
            r, g, b = 90, 110, 140

        ex0, ey0, ex1, ey1 = 16, 12, 32, 36
        if ex0 <= x <= ex1 and ey0 <= y <= ey1:
            if y < ey0 + 4 or (ey0 + 14 <= y <= ey0 + 18) or y > ey1 - 4 or x < ex0 + 5:
                r, g, b = 240, 245, 255

        row += bytes((b, g, r))

    while len(row) % 4:
        row += b"\x00"
    rows.append(row)

pixel = b"".join(reversed(rows))
offset = 14 + 40
size = offset + len(pixel)
header = b"BM" + struct.pack("<IHHI", size, 0, 0, offset)
dib = struct.pack("<IiiHHIIiiII", 40, w, h, 1, 24, 0, len(pixel), 2835, 2835, 0, 0)

with open("tools/sdk/apps/example/icon.bmp", "wb") as handle:
    handle.write(header + dib + pixel)

print("icon bytes", size)
