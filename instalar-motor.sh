#!/bin/bash
# Copies VapourSynth, Python and the third-party plugins out of the Hybrid AppImage.
# Nothing of Hybrid itself (program, vsscripts) is copied. Usage: instalar-motor.sh Hybrid-….AppImage
set -euo pipefail
app=$(realpath "${1:?Uso: instalar-motor.sh Hybrid-….AppImage}")
to="${HOME}/.local/share/transmuta/runtime"
[ -e "$to" ] && { echo "$to já existe. Apague-o para instalar de novo."; exit 1; }
tmp=$(mktemp -d)
"$app" --appimage-mount > "$tmp/mount" & pid=$!
trap 'kill $pid 2>/dev/null; rm -rf "$tmp"' EXIT
until [ -s "$tmp/mount" ]; do kill -0 $pid; sleep 0.2; done
mkdir -p "$to.novo"
cp -a "$(cat "$tmp/mount")/usr/vapoursynth/python/." "$to.novo/"
rm -f "$to.novo"/lib/python3*/site-packages/vapoursynth/vsconfig-write.py
mv "$to.novo" "$to"
echo "Pronto: $to"
