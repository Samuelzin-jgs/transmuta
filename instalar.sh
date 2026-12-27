#!/bin/bash
# Builds the program and adds it to the applications menu of this user.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
install -Dm755 target/release/transmuta ~/.local/bin/transmuta
install -Dm644 assets/transmuta.svg ~/.local/share/icons/hicolor/scalable/apps/transmuta.svg
# Full path: the desktop may not have ~/.local/bin in its PATH.
mkdir -p ~/.local/share/applications
sed "s#^Exec=transmuta#Exec=$HOME/.local/bin/transmuta#" assets/transmuta.desktop > ~/.local/share/applications/transmuta.desktop
echo "Pronto: procure Transmuta no menu."
