#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Проверка, что ни одна архитектура не сломана.
#
# Сейчас реально существуют две сборки:
#   i386  — tools/build-iso.sh       → build/perfix-min.iso
#   amd64 — tools/build-iso-amd64.sh → build/perfix-min-amd64.iso
# aarch64 пока не начат: каталог arch/aarch64 пуст, поэтому шаг
# помечается SKIP. Когда появится Cargo.toml и скрипт сборки, проверка
# подключится автоматически.
#
# Скрипт ничего не коммитит и не удаляет: только собирает ISO и гоняет
# дымовой тест amd64 в QEMU.
set -euo pipefail

cd "$(dirname "$0")/.."

LOG_DIR="build/arch-tests"
mkdir -p "$LOG_DIR"

echo "[1/4] i386: сборка ISO"
bash tools/build-iso.sh >"$LOG_DIR/i386-build.log" 2>&1
test -f build/perfix-min.iso
echo "      OK: build/perfix-min.iso"

echo "[2/4] i386: заголовок Multiboot 1"
KERNEL_I386="kernel/target/i686-perfix/debug/perfix"
test -f "$KERNEL_I386"
if command -v grub-file >/dev/null 2>&1; then
    grub-file --is-x86-multiboot "$KERNEL_I386"
    echo "      OK: $KERNEL_I386"
else
    echo "      SKIP: grub-file не установлен"
fi

echo "[3/4] amd64: сборка ISO и дымовой тест"
bash tools/build-iso-amd64.sh >"$LOG_DIR/amd64-build.log" 2>&1
test -f build/perfix-min-amd64.iso
bash tools/test-amd64.sh

echo "[4/4] aarch64: сборка и запуск"
if [ -f arch/aarch64/Cargo.toml ]; then
    bash tools/build-aarch64.sh >"$LOG_DIR/aarch64-build.log" 2>&1

    if command -v qemu-system-aarch64 >/dev/null 2>&1; then
        timeout 20 qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 256M \
            -kernel build/perfix-aarch64.img -display none \
            -serial "file:$LOG_DIR/aarch64-serial.log" -no-reboot \
            >"$LOG_DIR/aarch64-qemu.log" 2>&1 || true

        if grep -q "aarch64, 64-bit" "$LOG_DIR/aarch64-serial.log" \
            && grep -q "dtb: found" "$LOG_DIR/aarch64-serial.log" \
            && grep -q "gic: GICv3 ready" "$LOG_DIR/aarch64-serial.log"; then
            echo "      OK: build/perfix-aarch64.img (UART, DTB, GICv3 IRQ)"

            if command -v qemu-system-aarch64 >/dev/null 2>&1 \
                && [ -f /usr/share/edk2/aarch64/QEMU_EFI.fd ]; then
                bash tools/build-efi-disk-aarch64.sh \
                    >"$LOG_DIR/aarch64-efi-build.log" 2>&1

                timeout 40 qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 256M \
                    -bios /usr/share/edk2/aarch64/QEMU_EFI.fd \
                    -drive file=build/perfix-aarch64-efi-disk.img,format=raw,if=none,id=hd0 \
                    -device virtio-blk-pci,drive=hd0 -display none \
                    -serial "file:$LOG_DIR/aarch64-uefi.log" -no-reboot \
                    >"$LOG_DIR/aarch64-uefi-qemu.log" 2>&1 || true

                if grep -q "aarch64, 64-bit" "$LOG_DIR/aarch64-uefi.log"; then
                    echo "      OK: UEFI GPT/ESP (perfix kernel booted)"
                else
                    echo "      WARN: UEFI загрузка не удалась" >&2
                fi

                timeout 20 qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 256M \
                    -kernel build/perfix-aarch64.img -display none \
                    -netdev user,id=n0 -device virtio-net-device,netdev=n0 \
                    -serial "file:$LOG_DIR/aarch64-net.log" -no-reboot \
                    >"$LOG_DIR/aarch64-net-qemu.log" 2>&1 || true

                if grep -q "ping: reply from 10.0.2.2" "$LOG_DIR/aarch64-net.log"; then
                    echo "      OK: virtio-net (ARP + ICMP ping)"
                else
                    echo "      WARN: сеть не ответила" >&2
                fi

                if bash tools/test-installer-aarch64.sh \
                    >"$LOG_DIR/aarch64-installer.log" 2>&1; then
                    echo "      OK: установщик (GPT+ESP, UEFI-загрузка)"
                else
                    echo "      WARN: установщик не сработал" >&2
                fi

                if bash tools/test-dns-aarch64.sh \
                    >"$LOG_DIR/aarch64-dns.log" 2>&1; then
                    echo "      OK: UDP/DNS (example.com)"
                else
                    echo "      WARN: DNS не ответил (нет внешней сети?)" >&2
                fi

                if bash tools/test-http-aarch64.sh \
                    >"$LOG_DIR/aarch64-http.log" 2>&1; then
                    echo "      OK: TCP/HTTP (example.com)"
                else
                    echo "      WARN: HTTP не ответил (нет внешней сети?)" >&2
                fi

                if bash tools/test-rtc-aarch64.sh \
                    >"$LOG_DIR/aarch64-rtc.log" 2>&1; then
                    echo "      OK: RTC (date) и PSCI shutdown"
                else
                    echo "      WARN: RTC/shutdown не сработали" >&2
                fi

                if bash tools/test-shell-aarch64.sh \
                    >"$LOG_DIR/aarch64-shell.log" 2>&1; then
                    echo "      OK: shell-паритет (help/calc/fs/исключения)"
                else
                    echo "      WARN: shell-паритет не прошёл" >&2
                fi
            else
                echo "      SKIP: UEFI (нет QEMU_EFI.fd)"
            fi
        else
            echo "      FAIL: aarch64 не загрузился" >&2
            exit 1
        fi
    else
        echo "      SKIP: qemu-system-aarch64 не установлен"
    fi
else
    echo "      SKIP: порт aarch64 ещё не начат"
fi

echo
if bash tools/test-shell-parity.sh >"$LOG_DIR/shell-parity.log" 2>&1; then
    echo "  OK: паритет оболочки (команды i386 ⊂ aarch64, help совпадает)"
else
    echo "  FAIL: паритет оболочки" >&2
    cat "$LOG_DIR/shell-parity.log" >&2
    exit 1
fi

echo "Все существующие архитектуры проверены."
