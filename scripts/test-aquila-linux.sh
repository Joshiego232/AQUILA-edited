#!/usr/bin/env bash
# Build and launch the AQUILA development version on Linux / ChromeOS Linux.
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
command -v cargo >/dev/null 2>&1 || { echo "Rust/Cargo is required. See docs/garageband-web-integration.md."; exit 1; }
export PYTHON="${PYTHON:-python3}"
cargo run --release --locked -p lemonstudio -- "$@"
