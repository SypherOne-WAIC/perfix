#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

"""Преобразует дамп VGA-текста QEMU (xp /Nbx 0xb8000) в читаемые строки."""
import re
import sys

path = sys.argv[1] if len(sys.argv) > 1 else "/tmp/vga.txt"
data = open(path, "r", errors="ignore").read()
values = []

for line in data.splitlines():
    match = re.match(r"^[0-9a-f]{8}:((?:\s+0x[0-9a-f]{2})+)", line)
    if not match:
        continue
    for token in match.group(1).split():
        values.append(int(token, 16))

chars = []
for index in range(0, len(values) - 1, 2):
    code = values[index]
    if code == 0:
        chars.append(" ")
    elif 32 <= code < 127:
        chars.append(chr(code))
    else:
        chars.append("?")

for row in range(0, len(chars), 80):
    line = "".join(chars[row:row + 80]).rstrip()
    if line:
        print(f"{row // 80:02d}| {line}")
