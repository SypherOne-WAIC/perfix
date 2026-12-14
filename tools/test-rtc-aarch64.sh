#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Проверка RTC (date) и PSCI shutdown.
set -euo pipefail

cd "$(dirname "$0")/.."
BUILD="$(pwd)/build"

python3 - "$BUILD/perfix-aarch64.img" <<'PY'
import os, socket, subprocess, sys, time

kernel = sys.argv[1]
sock = "/tmp/perfix-rtc.sock"
try:
    os.unlink(sock)
except FileNotFoundError:
    pass

qemu = subprocess.Popen([
    "qemu-system-aarch64", "-M", "virt,gic-version=3", "-cpu", "max", "-m", "256M",
    "-kernel", kernel, "-display", "none",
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
client.sendall(b"date\r")
time.sleep(1)
client.sendall(b"shutdown\r")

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
    if qemu.poll() is not None and b"shutdown: power off" in data:
        break

deadline = time.time() + 5
while qemu.poll() is None and time.time() < deadline:
    time.sleep(0.1)

exited = qemu.poll() is not None
try:
    qemu.terminate()
    qemu.wait(timeout=5)
except subprocess.TimeoutExpired:
    qemu.kill()

ok = b"date: " in data and b" UTC" in data and b"shutdown: power off" in data and exited
sys.exit(0 if ok else 1)
PY
