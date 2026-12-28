#!/usr/bin/env bash
# Copyright (C) 2026 AQUILA contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# Builds AQUILA's Windows installer from the folder that the .zip holds, then tries it: installs it, looks that every file is
# there, installs it once more over itself with an old plug-in lying there, and takes it away again.
#   packaging/windows/installer.sh <version> <folder> <out>
set -euo pipefail
version=$1 stage=$(cd "$2" && pwd) out=$(mkdir -p "$3" && cd "$3" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
iscc="/c/Program Files (x86)/Inno Setup 6/ISCC.exe"
[ -x "$iscc" ] || choco install innosetup -y --no-progress
export AQUILA_VERSION="$version" AQUILA_STAGE="$(cygpath -w "$stage")" AQUILA_OUT="$(cygpath -w "$out")"
MSYS2_ARG_CONV_EXCL='/Qp' "$iscc" /Qp "$(cygpath -w "$here/aquila.iss")"
setup="$out/AQUILA-$version-windows-x86_64-setup.exe"
ls -l "$setup"

place="$(cygpath -u "$LOCALAPPDATA")/Programs/AQUILA"
menu="$(cygpath -u "$APPDATA")/Microsoft/Windows/Start Menu/Programs/AQUILA.lnk"
[ ! -e "$place" ] || { echo "AQUILA is installed here already: not tried"; exit 0; }
quiet() { MSYS2_ARG_CONV_EXCL='*' "$@" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART; }
same() { diff <(cd "$stage" && find . -type f | sort) <(cd "$place" && find . -type f ! -name 'unins*' | sort) && cmp "$stage/AQUILA.exe" "$place/AQUILA.exe"; }
quiet "$setup"
same; [ -f "$menu" ]
mkdir -p "$place/Plugins"; echo old > "$place/Plugins/of-the-version-before.zip"
quiet "$setup"
same
quiet "$place/unins000.exe"
# The uninstaller goes on for a moment after it has answered.
for _ in $(seq 30); do [ -e "$place/AQUILA.exe" ] || [ -e "$menu" ] || break; sleep 1; done
[ ! -e "$place/AQUILA.exe" ] && [ ! -e "$menu" ]
echo "The installer installs, updates and removes AQUILA."
