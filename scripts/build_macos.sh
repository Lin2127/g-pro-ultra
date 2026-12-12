#!/usr/bin/env bash
set -e
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR/.."

echo "Compilando G Pro • Ultra para macOS (.dmg / .app)..."
if ! command -v cargo-tauri >/dev/null 2>&1; then
  cargo install tauri-cli --version "^2" --locked
fi
cargo tauri build
echo "Concluído! Instalador em: src-tauri/target/release/bundle/dmg/"
