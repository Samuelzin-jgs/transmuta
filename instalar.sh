#!/bin/bash
# Installs or updates Transmuta for this user, with VapourSynth and all plugins.
# Works inside the release package (everything is in it) and in a clone of the repository (builds, downloads the plugins).
set -euo pipefail
cd "$(dirname "$0")"
data=~/.local/share/transmuta
program=transmuta runtime=runtime
if [ ! -f "$program" ]; then
    cargo build --release
    program=target/release/transmuta
fi
if [ ! -d "$runtime" ] && [ ! -d "$data/runtime" ]; then
    echo "Baixando VapourSynth e plugins…"
    tmp=$(mktemp -d -p ~/.cache)
    trap 'rm -rf "$tmp"' EXIT
    # gh because the repository is private.
    gh release download --repo Samuelzin-jgs/transmuta --pattern '*.tar.zst' --dir "$tmp"
    tar -xf "$tmp"/*.tar.zst -C "$tmp" --strip-components 1
    runtime=$tmp/runtime
fi
if [ -d "$runtime" ]; then
    ! pgrep -f "$data/runtime/" > /dev/null || { echo "Há uma conversão em andamento. Espere terminar e rode de novo."; exit 1; }
    mkdir -p "$data"
    rm -rf "$data/runtime.novo"
    cp -a "$runtime" "$data/runtime.novo"
    rm -rf "$data/runtime"
    mv "$data/runtime.novo" "$data/runtime"
fi
install -Dm755 "$program" ~/.local/bin/transmuta
install -Dm644 assets/transmuta.svg ~/.local/share/icons/hicolor/scalable/apps/transmuta.svg
# Full path: the desktop may not have ~/.local/bin in its PATH.
mkdir -p ~/.local/share/applications
sed "s#^Exec=transmuta#Exec=$HOME/.local/bin/transmuta#" assets/transmuta.desktop > ~/.local/share/applications/transmuta.desktop
command -v ffmpeg ffprobe > /dev/null || echo "Falta o FFmpeg: instale o pacote ffmpeg do seu sistema."
echo "Pronto: procure Transmuta no menu."
