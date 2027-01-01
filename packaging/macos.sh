#!/bin/sh
# Usage: packaging/macos.sh <folder with the two binaries> <version> <output folder>
set -eu
bin=$1 version=$2 out=$3
cd "$(dirname "$0")/.."
. packaging/notices.sh

name=lyricflow-$version-macos-universal
stage=$(mktemp -d)
app=$stage/$name/LyricFlow.app/Contents
mkdir -p "$app/MacOS" "$out"
cp "$bin/lyricflow-gui" "$app/MacOS/"
cp "$bin/lyricflow" "$stage/$name/"
notices "$stage/$name/licenses"
cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleName</key><string>LyricFlow</string>
    <key>CFBundleIdentifier</key><string>io.github.sibikrish3000.lyricflow</string>
    <key>CFBundleExecutable</key><string>lyricflow-gui</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
# ponytail: ad-hoc signature, so macOS warns on first open; notarising needs a paid Apple developer account.
codesign --force --sign - "$stage/$name/LyricFlow.app"
ditto -c -k --keepParent "$stage/$name" "$out/$name.zip"
