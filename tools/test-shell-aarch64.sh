#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Проверка паритета shell aarch64 с i386: help, calc, исключения, fs.
set -euo pipefail

cd "$(dirname "$0")/.."
BUILD="$(pwd)/build"

[ -f "$BUILD/ext4-a64.img" ] || {
    echo "нет build/ext4-a64.img" >&2
    exit 1
}

python3 - "$BUILD/perfix-aarch64.img" "$BUILD/ext4-a64.img" <<'PY'
import os, socket, subprocess, sys, time

kernel, ext4 = sys.argv[1:3]
sock = "/tmp/perfix-shell.sock"
try:
    os.unlink(sock)
except FileNotFoundError:
    pass

qemu = subprocess.Popen([
    "qemu-system-aarch64", "-M", "virt,gic-version=3", "-cpu", "max", "-m", "256M",
    "-kernel", kernel, "-display", "none",
    "-drive", f"if=none,id=d0,file={ext4},format=raw,file.locking=off",
    "-device", "virtio-blk-device,drive=d0",
    "-serial", f"unix:{sock},server,nowait", "-no-reboot",
])

client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
for _ in range(100):
    try:
        client.connect(sock)
        break
    except OSError:
        time.sleep(0.1)

time.sleep(1)

commands = [
    b"help\r",
    b"calc 2 + 3\r",
    b"divzero\r",
    b"pagefault\r",
    b"mount\r",
    b"pwd\r",
    b"cd /\r",
    b"mkdir /shelltest\r",
    b"rmdir /shelltest\r",
    b"write /shelltest.txt hello-parity\r",
    b"cat /shelltest.txt\r",
    b"rm /shelltest.txt\r",
]

for command in commands:
    client.sendall(command)
    time.sleep(0.5)

data = b""
deadline = time.time() + 10

while time.time() < deadline:
    client.settimeout(0.5)
    try:
        chunk = client.recv(65536)
        if not chunk:
            break
        data += chunk
    except socket.timeout:
        pass

qemu.terminate()
try:
    qemu.wait(timeout=5)
except subprocess.TimeoutExpired:
    qemu.kill()

text = data.decode("utf-8", "replace")
required = [
    "Available commands:",
    "= 5",
    "divzero: sdiv 5/0 -> 0",
    "pagefault: caught data abort",
    "Volume ext4:",
    "rmdir: done",
    "hello-parity",
]

ok = all(item in text for item in required)
sys.exit(0 if ok else 1)
PY
