#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 SypherOne WAIC

# Упаковка приложения SDK в пакет pfpak.
#
# Запуск:
#     bash tools/sdk/package-app.sh <каталог-приложения> [опции]
#
# Опции:
#     --publish              скопировать пакет в репозиторий pfpak и
#                            обновить INDEX
#     --name ИМЯ             имя пакета (по умолчанию — имя каталога
#                            приложения, например example)
#     --version ВЕРСИЯ       версия (по умолчанию Version из APP.MANIFEST)
#     --maintainer АВТОР     мейнтейнер (по умолчанию $MAINTAINER или
#                            Densikasrv)
#     --description ТЕКСТ    описание пакета
#     --depends СПИСОК       зависимости через пробел или запятую
#     --category КАТЕГОРИЯ   категория для PfPak Store (по умолчанию
#                            Category из APP.MANIFEST)
#     --arch АРХИТЕКТУРЫ     архитектуры через пробел/запятую
#                            (по умолчанию текущая: i386/amd64/aarch64)
#     --type ТИП             тип исполняемого файла (по умолчанию ELF)
#
# Без --publish пакет остаётся в build/sdk-packages/<имя>/:
#     <имя>-<версия>.tar.gz
#     MANIFEST
#
# С --publish файлы копируются в $PFPAK_REPO/pfpak/fatcat/<имя>/ и в
# INDEX добавляется строка "<имя> <версия>". Репозиторий по умолчанию —
# ~/pfpak-repo; переопределяется переменной PFPAK_REPO.
set -euo pipefail

cd "$(dirname "$0")/../.."
ROOT="$(pwd)"

if [ "$#" -lt 1 ]; then
    echo "usage: bash tools/sdk/package-app.sh <app-dir> [--publish] [--name NAME] [--version V] [--maintainer M] [--description TEXT] [--depends LIST]" >&2
    exit 1
fi

APP_ARG="$1"
shift
APP_SRC="$(cd "$APP_ARG" && pwd)"
MANIFEST_SRC="$APP_SRC/APP.MANIFEST"

if [ ! -f "$MANIFEST_SRC" ]; then
    echo "error: в $APP_SRC нет APP.MANIFEST" >&2
    exit 1
fi

manifest_value() {
    sed -n "s/^[[:space:]]*$1[[:space:]]*:[[:space:]]*//p" "$MANIFEST_SRC" \
        | head -n 1 | tr -d '\r'
}

EXECUTABLE="$(manifest_value Executable)"

if [ -z "$EXECUTABLE" ]; then
    echo "error: в APP.MANIFEST нет поля Executable" >&2
    exit 1
fi

APP_NAME="$(basename "$(dirname "$EXECUTABLE")")"

if [ "$APP_NAME" = "." ] || [ "$APP_NAME" = "/" ] || [ -z "$APP_NAME" ]; then
    APP_NAME="$(basename "$APP_SRC")"
fi

APP_TITLE="$(manifest_value AppName)"
PKG_NAME="$(basename "$APP_SRC" | tr '[:upper:]' '[:lower:]')"
VERSION="$(manifest_value Version)"
MAINTAINER="${MAINTAINER:-Densikasrv}"
DESCRIPTION=""
DEPENDS=""
CATEGORY=""
ARCHITECTURES=""
EXEC_TYPE=""
PUBLISH=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        --publish) PUBLISH=1 ;;
        --name) PKG_NAME="${2:?--name требует значение}"; shift ;;
        --version) VERSION="${2:?--version требует значение}"; shift ;;
        --maintainer) MAINTAINER="${2:?--maintainer требует значение}"; shift ;;
        --description) DESCRIPTION="${2:?--description требует значение}"; shift ;;
        --depends) DEPENDS="${2:-}"; shift ;;
        --category) CATEGORY="${2:?--category требует значение}"; shift ;;
        --arch) ARCHITECTURES="${2:?--arch требует значение}"; shift ;;
        --type) EXEC_TYPE="${2:?--type требует значение}"; shift ;;
        *)
            echo "error: неизвестная опция $1" >&2
            exit 1
            ;;
    esac
    shift
done

PKG_NAME="$(printf '%s' "$PKG_NAME" | tr '[:upper:] ' '[:lower:]-')"
VERSION="${VERSION:-1.0.0}"
APP_TITLE="${APP_TITLE:-$PKG_NAME}"
DESCRIPTION="${DESCRIPTION:-$APP_TITLE for Perfix PDesk}"
DEPENDS="$(printf '%s' "$DEPENDS" | tr ',' ' ' | xargs)"
CATEGORY="${CATEGORY:-$(manifest_value Category)}"
CATEGORY="${CATEGORY:-Other}"
ARCHITECTURES="${ARCHITECTURES:-i386}"
ARCHITECTURES="$(printf '%s' "$ARCHITECTURES" | tr ',' ' ' | xargs)"
EXEC_TYPE="${EXEC_TYPE:-ELF}"

BUILD_ROOT="$ROOT/build/sdk-packages"
BUILD_DIR="$BUILD_ROOT/.build/$PKG_NAME"
STAGE="$BUILD_ROOT/.stage/$PKG_NAME"
PACKAGE_DIR="$BUILD_ROOT/$PKG_NAME"
TAR_NAME="$PKG_NAME-$VERSION.tar.gz"

echo "[1/3] Сборка $APP_TITLE"
bash "$ROOT/tools/sdk/build-example.sh" "$APP_SRC" "$BUILD_DIR"

echo "[2/3] Подготовка /apps/$APP_NAME"
rm -rf "$STAGE"
mkdir -p "$STAGE/apps/$APP_NAME"
cp -a "$BUILD_DIR"/. "$STAGE/apps/$APP_NAME"/

mkdir -p "$PACKAGE_DIR"
TAR="$PACKAGE_DIR/$TAR_NAME"
tar -C "$STAGE" -czf "$TAR" .
SIZE="$(stat -c%s "$TAR")"

{
    echo "name: $PKG_NAME"
    echo "version: $VERSION"
    echo "maintainer: $MAINTAINER"
    echo "description: $DESCRIPTION"
    echo "category: $CATEGORY"
    echo "architectures: $ARCHITECTURES"
    echo "type: $EXEC_TYPE"
    echo "size: $SIZE"
    if [ -n "$DEPENDS" ]; then
        echo "depends: $DEPENDS"
    else
        echo "depends:"
    fi
    echo "files:"
    while IFS= read -r file; do
        echo "/apps/$APP_NAME/${file#./}"
    done < <(cd "$STAGE/apps/$APP_NAME" && find . -type f | sort)
} > "$PACKAGE_DIR/MANIFEST"

echo "[3/3] Пакет: $TAR ($SIZE байт)"

if [ "$PUBLISH" -eq 1 ]; then
    PFPAK_REPO="${PFPAK_REPO:-$HOME/pfpak-repo}"
    DEST="$PFPAK_REPO/pfpak/fatcat/$PKG_NAME"

    if [ ! -d "$PFPAK_REPO/pfpak/fatcat" ]; then
        echo "error: не найден репозиторий pfpak: $PFPAK_REPO" >&2
        exit 1
    fi

    mkdir -p "$DEST"
    cp "$TAR" "$PACKAGE_DIR/MANIFEST" "$DEST/"

    python3 - "$PFPAK_REPO/pfpak/fatcat/INDEX" "$PKG_NAME" "$VERSION" <<'PY'
import sys

path, name, version = sys.argv[1], sys.argv[2], sys.argv[3]

try:
    with open(path, "r", encoding="utf-8") as handle:
        lines = [line.rstrip("\n") for line in handle]
except FileNotFoundError:
    lines = []

result = []
found = False

for line in lines:
    parts = line.split()
    if parts and parts[0] == name:
        if not found:
            result.append(f"{name} {version}")
            found = True
        continue
    result.append(line)

if not found:
    result.append(f"{name} {version}")

with open(path, "w", encoding="utf-8") as handle:
    handle.write("\n".join(result) + "\n")
PY

    echo "Опубликовано: $DEST"
    echo "INDEX: $PFPAK_REPO/pfpak/fatcat/INDEX"
fi
