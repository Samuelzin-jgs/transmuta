#!/bin/bash
# Builds Transmuta and installs it for this user. The runtime must be there already, see README.md.
set -euo pipefail
cd "$(dirname "$0")"
data=~/.local/share/transmuta
[ -d "$data/runtime" ] || { echo "The runtime is missing. Run: python3 pacote.py $data/runtime"; exit 1; }
cargo build --release
install -Dm755 target/release/transmuta ~/.local/bin/transmuta
install -Dm644 assets/transmuta.svg ~/.local/share/icons/hicolor/scalable/apps/transmuta.svg
# Full path: the desktop may not have ~/.local/bin in its PATH.
mkdir -p ~/.local/share/applications
sed "s#^Exec=transmuta#Exec=$HOME/.local/bin/transmuta#" assets/transmuta.desktop > ~/.local/share/applications/transmuta.desktop
command -v ffmpeg ffprobe > /dev/null || [ -x "$data/runtime/bin/ffmpeg" ] || echo "FFmpeg is missing: install the ffmpeg package of your system."
echo "Done: look for Transmuta in the menu."
