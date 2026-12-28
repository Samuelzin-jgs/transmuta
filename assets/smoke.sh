#!/bin/bash
# Installs the package, opens a video in it and leaves a picture of the screen and the messages in target/check.
set -uo pipefail
cd "$(dirname "$0")/.."
system=$1 arch=${2:-x86_64}
check=$PWD/target/check
mkdir -p "$check" target/smoke
case $system in
linux)
    image=$(ls "$PWD"/target/release-files/*.AppImage)
    (cd target/smoke && "$image" --appimage-extract > /dev/null)
    tools=$PWD/target/smoke/squashfs-root/runtime/bin
    # Without FUSE, as on many runners.
    program=(env APPIMAGE_EXTRACT_AND_RUN=1 LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a -s "-screen 0 1400x820x24" bash -c '"$0" "$1" & sleep 40; import -window root "$2/window.png"; kill $!' "$image")
    ;;
macos)
    hdiutil attach -quiet -nobrowse -mountpoint target/smoke/dmg target/release-files/*.dmg
    cp -R target/smoke/dmg/Transmuta.app target/smoke/
    hdiutil detach -quiet target/smoke/dmg
    codesign --verify "$PWD/target/smoke/Transmuta.app/Contents/MacOS/transmuta"
    tools=$PWD/target/smoke/Transmuta.app/Contents/Resources/runtime/bin
    program=("$PWD/target/smoke/Transmuta.app/Contents/MacOS/transmuta")
    ;;
windows)
    MSYS_NO_PATHCONV=1 target/release-files/*-windows-$arch-setup.exe /VERYSILENT /SUPPRESSMSGBOXES "/LOG=$(cygpath -w "$check/install.log")"
    here=$(cygpath "$LOCALAPPDATA")/Programs/Transmuta
    ls "$here"
    tools=$here/runtime/bin
    program=("$here/transmuta.exe")
    ;;
esac
clip=$PWD/target/smoke/clip.mkv clip_file=$PWD/target/smoke/clip.mkv
"$tools/ffmpeg" -v error -y -f lavfi -i testsrc2=s=720x480:r=30000/1001:d=4 -vf format=yuv422p10le,setfield=tff -c:v ffv1 "$clip"
[ "$system" = windows ] && clip=$(cygpath -w "$clip")
if [ "$system" = linux ]; then
    "${program[@]}" "$clip" "$check" > "$check/output.txt" 2>&1
else
    "${program[@]}" "$clip" > "$check/output.txt" 2>&1 &
    pid=$!
    sleep 60
    if [ "$system" = macos ]; then
        screencapture -x "$check/window.png"
    else
        powershell -Command "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \$b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \$p=New-Object System.Drawing.Bitmap \$b.Width,\$b.Height; [System.Drawing.Graphics]::FromImage(\$p).CopyFromScreen(0,0,0,0,\$p.Size); \$p.Save('$(cygpath -w "$check/window.png")')"
    fi
    kill -0 $pid && echo "still open" || { echo "it closed"; code=1; }
    kill $pid
fi
if [ "$system" = windows ]; then
    # As the program's own updater does it: must replace it and open it again.
    taskkill //F //IM transmuta.exe > /dev/null 2>&1
    rm "$here/transmuta.exe"
    MSYS_NO_PATHCONV=1 target/release-files/*-windows-$arch-setup.exe /SILENT /SUPPRESSMSGBOXES /NORESTART /UPDATE=1
    sleep 10
    tasklist | grep -i transmuta.exe && echo "updated and open" || { echo "the update did not open it"; code=1; }
fi
cat "$check/output.txt"
data=~/.local/share/transmuta
find "$data/erros" -name "*.txt" -newer "$clip_file" -exec cp {} "$check/" \; 2>/dev/null
cp "$data/previa/log" "$check/"
python3 - "$data" <<'PY'
import glob, json, sys
for f in glob.glob(sys.argv[1] + "/filtros-*.json"):
    print(len(json.load(open(f, encoding="utf-8"))), "filters described")
PY
ls "$check"
# A report means that the preview of the clip failed.
ls "$check"/[0-9]*.txt 2>/dev/null && code=1
exit ${code:-0}
