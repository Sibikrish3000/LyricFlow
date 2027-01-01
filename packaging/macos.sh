#!/bin/sh
# Usage: packaging/macos.sh <folder with the two binaries> <version> <output folder>
# Makes a .dmg with LyricFlow.app, which also carries the terminal program.
set -eu
bin=$1 version=$2 out=$3
cd "$(dirname "$0")/.."
. packaging/notices.sh

stage=$(mktemp -d)
app=$stage/LyricFlow.app/Contents
mkdir -p "$app/MacOS" "$out"
cp "$bin/lyricflow-gui" "$bin/lyricflow" "$app/MacOS/"
notices "$app/Resources/licenses"
cp packaging/icons/lyricflow.icns "$app/Resources/"
ln -s /Applications "$stage/Applications"
cat >"$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleName</key><string>LyricFlow</string>
    <key>CFBundleIdentifier</key><string>io.github.sibikrish3000.lyricflow</string>
    <key>CFBundleExecutable</key><string>lyricflow-gui</string>
    <key>CFBundleIconFile</key><string>lyricflow</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
# ponytail: ad-hoc signature, so macOS warns on first open; notarising needs a paid Apple developer account.
codesign --force --sign - "$app/MacOS/lyricflow"
codesign --force --sign - "$stage/LyricFlow.app"
hdiutil create -quiet -volname LyricFlow -srcfolder "$stage" -ov -format UDZO "$out/lyricflow-$version-macos-universal.dmg"
