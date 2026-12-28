#!/usr/bin/env bash
# Copyright (C) 2026 AQUILA contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio
#
# The two engines that AQUILA carries inside and that Cargo does not build: Master Assistant (C++, JUCE) and Verovio, which
# engraves the Score Editor's pages.
#   packaging/engines.sh <windows|linux|macos> <x86_64|aarch64> <folder>
# writes master.zip and score.zip there; LEMON_MASTER_BUNDLE and LEMON_SCORE_BUNDLE give them to the build of os-app.
# What is there already is kept. The sources and the build stay in ENGINES_WORK, else in <folder>/work.
set -euo pipefail
os=$1 arch=$2
mkdir -p "$3"; out=$(cd "$3" && pwd)
root=$(cd "$(dirname "$0")/.." && pwd)
work=${ENGINES_WORK:-$out/work}; mkdir -p "$work"
python=$(command -v python3 || command -v python)
jobs=${ENGINES_JOBS:-4}

configure=(-DCMAKE_BUILD_TYPE=Release)
case $os in
    macos) configure+=("-DCMAKE_OSX_ARCHITECTURES=${arch/aarch64/arm64}" -DCMAKE_OSX_DEPLOYMENT_TARGET=12.0) ;;
    # The programs find no Visual C++ runtime on a fresh Windows.
    windows) configure+=(-A x64 -DCMAKE_POLICY_DEFAULT_CMP0091=NEW -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded) ;;
esac

if [ ! -s "$out/master.zip" ]; then
    cmake -S "$root/plugins/lemon-master-assistant" -B "$work/master" "${configure[@]}" -DOXYGEN_ENABLE_NATIVE_OPTIMIZATIONS=OFF
    cmake --build "$work/master" --config Release --target oXygen_VST3 --parallel "$jobs"
    "$python" "$root/packaging/bundle-master-engine.py" --os "$os" --arch "$arch" --output "$out/master.zip" \
        --bundle "$work/master/oXygen_artefacts/Release/VST3/ML Master Assistant.vst3"
fi

if [ ! -s "$out/score.zip" ]; then
    revision=$(sed -n 's/^REVISION = "\([0-9a-f]*\)".*/\1/p' "$root/packaging/score/bundle.py")
    if [ ! -d "$work/verovio/.git" ]; then git init -q "$work/verovio"; fi
    git -C "$work/verovio" fetch -q --depth 1 https://github.com/rism-digital/verovio.git "$revision"
    git -C "$work/verovio" checkout -q FETCH_HEAD
    cmake -S "$work/verovio/cmake" -B "$work/score" "${configure[@]}" -DNO_HUMDRUM_SUPPORT=ON -DNO_ABC_SUPPORT=ON \
        -DNO_PAE_SUPPORT=ON -DNO_GABC_SUPPORT=ON
    cmake --build "$work/score" --config Release --parallel "$jobs"
    cmake --install "$work/score" --config Release --prefix "$work/score-install"
    "$python" "$root/packaging/score/bundle.py" "$work/verovio" "$work/score-install" "$out/score.zip"
fi
ls -l "$out/master.zip" "$out/score.zip"
