#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Дымовой тест 64-битного ISO: загружает build/perfix-min-amd64.iso в QEMU
# и проверяет, что ядро загрузилось и дошло до оболочки (вывод в COM1).
#
# Ядро после загрузки уходит в hlt, поэтому timeout завершает QEMU
# принудительно; код 124 — ожидаемый.
set -euo pipefail

cd "$(dirname "$0")/.."

ISO="build/perfix-min-amd64.iso"
LOG="$(mktemp)"
trap 'rm -f "$LOG"' EXIT

if [ ! -f "$ISO" ]; then
    echo "error: нет $ISO (сначала bash tools/build-iso-amd64.sh)" >&2
    exit 1
fi

if ! command -v qemu-system-x86_64 >/dev/null 2>&1; then
    echo "error: не найден qemu-system-x86_64" >&2
    exit 1
fi

timeout 40 qemu-system-x86_64 \
    -cdrom "$ISO" \
    -m 256M \
    -display none \
    -serial stdio \
    -no-reboot \
    >"$LOG" 2>&1 || true

if grep -q "long mode: enabled" "$LOG" && grep -q "framebuffer: 1024x768x32" "$LOG"; then
    echo "amd64 smoke test: OK"
    exit 0
fi

echo "amd64 smoke test: FAIL" >&2
cat "$LOG" >&2
exit 1
