#!/bin/bash
# Makes the files of a release in target/release-files from target/release-runtime (made by pacote.py) and the built program.
# Usage: pacote.sh linux|macos|windows x86_64|arm64 PROGRAM
set -euo pipefail
cd "$(dirname "$0")"
system=$1 arch=$2 program=$3
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
runtime=target/release-runtime out=target/release-files stage=target/stage
name=Transmuta-$version-$system-$arch
rm -rf "$stage"
mkdir -p "$out" "$stage"
case $system in
linux)
    cp -a "$program" "$stage/transmuta"
    cp -al "$runtime" "$stage/runtime"
    cp README.md CREDITS.md assets/transmuta.desktop assets/transmuta.png "$stage/"
    ln -s transmuta "$stage/AppRun"
    ln -s transmuta.png "$stage/.DirIcon"
    machine=${arch/arm64/aarch64}
    curl -sSfL -o target/appimagetool "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$machine.AppImage"
    chmod +x target/appimagetool
    ARCH=$machine target/appimagetool --appimage-extract-and-run -n "$stage" "$out/$name.AppImage"
    ;;
macos)
    app=$stage/Transmuta.app/Contents
    mkdir -p "$app/MacOS" "$app/Resources" "$stage/icon.iconset"
    cp "$program" "$app/MacOS/transmuta"
    cp -a "$runtime" "$app/Resources/runtime"
    cp README.md CREDITS.md "$app/Resources/"
    for size in 16 32 128 256; do sips -z $size $size assets/transmuta.png --out "$stage/icon.iconset/icon_${size}x$size.png" > /dev/null; done
    iconutil -c icns "$stage/icon.iconset" -o "$app/Resources/transmuta.icns"
    rm -r "$stage/icon.iconset"
    cat > "$app/Info.plist" <<XML
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Transmuta</string>
<key>CFBundleIdentifier</key><string>io.github.transmuta</string>
<key>CFBundleExecutable</key><string>transmuta</string>
<key>CFBundleIconFile</key><string>transmuta</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>15.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
XML
    # Not a certificate, only what Apple's processors ask of every program.
    codesign --force -s - "$app/MacOS/transmuta"
    ln -s /Applications "$stage/Applications"
    hdiutil create -quiet -volname Transmuta -srcfolder "$stage" -ov -format ULFO "$out/$name.dmg"
    ;;
windows)
    cp "$program" "$stage/transmuta.exe"
    iscc=$(command -v ISCC || echo "/c/Program Files (x86)/Inno Setup 6/ISCC.exe")
    MSYS_NO_PATHCONV=1 "$iscc" /Q "/DVersion=$version" "/DArch=$arch" "/DName=$name" assets/windows.iss
    ;;
esac
ls -lh "$out"
