#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Сравнивает набор команд и текст help i386-оболочки и aarch64.
set -euo pipefail

cd "$(dirname "$0")/.."

python3 - <<'PY'
import re
import sys

shell = open("kernel/src/shell.rs").read()
aarch = open("arch/aarch64/src/main.rs").read()

i386 = set(re.findall(r'input == b"([a-z0-9._-]+)"', shell))
i386 |= set(re.findall(r'command_arg\(input, b"([a-z0-9._-]+)"\)', shell))

arm = set(re.findall(r'line == b"([a-z0-9._-]+)"', aarch))
arm |= set(re.findall(r'line\.strip_prefix\(b"([a-z0-9._-]+) ', aarch))
arm |= set(re.findall(r'line\.starts_with\(b"([a-z0-9._-]+) "\)', aarch))

missing = sorted(i386 - arm)
if missing:
    print("НЕТ команд на aarch64:", " ".join(missing))
    sys.exit(1)

# Текст help: строки b"..." в блоке help i386 и в shell_help().
start = shell.index('b"Available commands:"')
end = shell.index('} else if input == b"about"', start)
i386_help = re.findall(r'b"([^"]+)"', shell[start:end])
i386_help = [line for line in i386_help if line != "Available commands:"]

start = aarch.index("fn shell_help()")
end = aarch.index("fn ext4_list_path", start)
arm_help = re.findall(r'b"([^"]+)"', aarch[start:end])
arm_help = [line.removesuffix("\\n") for line in arm_help]
arm_help = [line for line in arm_help if line != "Available commands:"]

if i386_help != arm_help:
    print("help отличается")
    for left, right in zip(i386_help, arm_help):
        if left != right:
            print(f"  i386: {left}\n  arm : {right}")
    if len(i386_help) != len(arm_help):
        print(f"  строк: i386={len(i386_help)} aarch64={len(arm_help)}")
    sys.exit(1)

print(f"OK: команд i386={len(i386)}, help-строк={len(i386_help)}")
PY
