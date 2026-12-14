#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Проверка TCP/HTTP: http://example.com/ из гостя через QEMU user-net.
set -euo pipefail

cd "$(dirname "$0")/.."
BUILD="$(pwd)/build"
LOG="$BUILD/http-aarch64.log"
rm -f "$LOG"

python3 - "$BUILD/perfix-aarch64.img" "$LOG" <<'PY'
import os, socket, subprocess, sys, time

kernel, logfile = sys.argv[1:3]
sock = "/tmp/perfix-http.sock"
try:
    os.unlink(sock)
except FileNotFoundError:
    pass

qemu = subprocess.Popen([
    "qemu-system-aarch64", "-M", "virt,gic-version=3", "-cpu", "max", "-m", "256M",
    "-kernel", kernel, "-display", "none",
    "-netdev", "user,id=n0", "-device", "virtio-net-device,netdev=n0",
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
client.sendall(b"http http://example.com/\r")
data = b""
deadline = time.time() + 25

while time.time() < deadline:
    client.settimeout(0.5)
    try:
        chunk = client.recv(65536)
        if not chunk:
            break
        data += chunk
    except socket.timeout:
        pass
    if b"http: " in data and (b"bytes" in data or b"failed" in data or b"timeout" in data):
        break

open(logfile, "wb").write(data)
qemu.terminate()
try:
    qemu.wait(timeout=5)
except subprocess.TimeoutExpired:
    qemu.kill()

sys.exit(0 if b"http: " in data and b"bytes" in data else 1)
PY
