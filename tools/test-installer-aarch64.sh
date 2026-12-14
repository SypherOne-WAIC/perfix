#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Проверка установщика: install на чистый диск, затем UEFI-загрузка с него.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"
BUILD="$ROOT/build"
TARGET="$BUILD/target-a64-test.img"
PRIMARY="$BUILD/primary-a64-test.img"

[ -f "$BUILD/perfix-aarch64.img" ] || bash tools/build-aarch64.sh

if [ ! -f "$PRIMARY" ]; then
    truncate -s 64M "$PRIMARY"
fi

truncate -s 128M "$TARGET"
rm -f "$BUILD/install-serial.log"

python3 - "$BUILD/perfix-aarch64.img" "$PRIMARY" "$TARGET" "$BUILD/install-serial.log" <<'PY'
import os, socket, subprocess, sys, time

kernel, primary, target, logfile = sys.argv[1:5]
sock = "/tmp/perfix-installer.sock"
try:
    os.unlink(sock)
except FileNotFoundError:
    pass

qemu = subprocess.Popen([
    "qemu-system-aarch64", "-M", "virt,gic-version=3", "-cpu", "max", "-m", "256M",
    "-kernel", kernel, "-display", "none",
    "-drive", f"if=none,id=d0,file={primary},format=raw",
    "-device", "virtio-blk-device,drive=d0",
    "-drive", f"if=none,id=d1,file={target},format=raw",
    "-device", "virtio-blk-device,drive=d1",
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
client.sendall(b"install\r")
data = b""
deadline = time.time() + 60

while time.time() < deadline:
    client.settimeout(0.5)
    try:
        chunk = client.recv(65536)
        if not chunk:
            break
        data += chunk
    except socket.timeout:
        pass
    if b"install: done" in data or b"install: " in data and b"failed" in data:
        break

open(logfile, "wb").write(data)
qemu.terminate()
try:
    qemu.wait(timeout=5)
except subprocess.TimeoutExpired:
    qemu.kill()

sys.exit(0 if b"install: done" in data else 1)
PY

rm -f "$BUILD/install-uefi.log"
timeout 40 qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 256M \
    -bios /usr/share/edk2/aarch64/QEMU_EFI.fd \
    -drive file="$TARGET",format=raw,if=none,id=hd0 \
    -device virtio-blk-pci,drive=hd0 -display none \
    -serial "file:$BUILD/install-uefi.log" -no-reboot \
    >"$BUILD/install-uefi-qemu.log" 2>&1 || true

grep -q "aarch64, 64-bit" "$BUILD/install-uefi.log"
