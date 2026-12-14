#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Демонстрация PDesk на aarch64 в headless-QEMU:
# запускает pdesk, набирает "help" virtio-клавиатурой и снимает скриншот.
set -euo pipefail

cd "$(dirname "$0")/.."
BUILD="$(pwd)/build"
SHOT="$BUILD/pdesk-demo.png"

[ -f "$BUILD/perfix-aarch64.img" ] || bash tools/build-aarch64.sh
[ -f "$BUILD/ext4-a64.img" ] || {
    echo "нет build/ext4-a64.img" >&2
    exit 1
}

python3 - "$BUILD" "$SHOT" <<'PY'
import os, socket, struct, subprocess, sys, time, zlib

build, shot = sys.argv[1:3]
serial = "/tmp/pdesk-demo.sock"
monitor = "/tmp/pdesk-demo.mon"
for path in (serial, monitor):
    try:
        os.unlink(path)
    except FileNotFoundError:
        pass

qemu = subprocess.Popen([
    "qemu-system-aarch64", "-M", "virt,gic-version=3", "-cpu", "max", "-m", "256M",
    "-kernel", f"{build}/perfix-aarch64.img", "-display", "none",
    "-device", "ramfb", "-device", "virtio-keyboard-device",
    "-device", "virtio-tablet-device",
    "-drive", f"if=none,id=d0,file={build}/ext4-a64.img,format=raw",
    "-device", "virtio-blk-device,drive=d0",
    "-netdev", "user,id=n0",
    "-device", "virtio-net-device,netdev=n0",
    "-serial", f"unix:{serial},server,nowait",
    "-monitor", f"unix:{monitor},server,nowait", "-no-reboot",
])

client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
for _ in range(100):
    try:
        client.connect(serial)
        break
    except OSError:
        time.sleep(0.1)

time.sleep(7)

mon = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
for _ in range(100):
    try:
        mon.connect(monitor)
        break
    except OSError:
        time.sleep(0.1)
time.sleep(0.3)

for key in ("h", "e", "l", "p", "ret"):
    mon.sendall(f"sendkey {key}\n".encode())
    time.sleep(0.3)

time.sleep(2)
# Ctrl+Q через UART завершает pdesk
client.sendall(b"\x11")
time.sleep(2)
client.sendall(b"fbdump\r")

header = b"P6\n1024 768\n255\n"
need = len(header) + 1024 * 768 * 3
data = b""
deadline = time.time() + 120
client.settimeout(1)

while time.time() < deadline:
    try:
        chunk = client.recv(1 << 20)
        if not chunk:
            break
        data += chunk
    except socket.timeout:
        pass

    index = data.find(header)
    if index >= 0 and len(data) >= index + need:
        break

index = data.find(header)
qemu.terminate()
try:
    qemu.wait(timeout=5)
except subprocess.TimeoutExpired:
    qemu.kill()

if index < 0:
    print("не удалось получить framebuffer", file=sys.stderr)
    sys.exit(1)

ppm = data[index:index + need]
parts = ppm.split(b"\n", 3)
width, height = map(int, parts[1].split())
pixels = parts[3]
raw = bytearray()
for y in range(height):
    raw.append(0)
    raw += pixels[y * width * 3:(y + 1) * width * 3]

def chunk(kind, payload):
    return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", zlib.crc32(kind + payload) & 0xffffffff)

png = b"\x89PNG\r\n\x1a\n"
png += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress(bytes(raw), 9))
png += chunk(b"IEND", b"")

open(shot, "wb").write(png)
print(f"Скриншот: {shot}")
PY
