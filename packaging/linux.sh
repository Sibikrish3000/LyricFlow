#!/bin/sh
# Usage: packaging/linux.sh <folder with the two binaries> <version> <output folder>
set -eu
bin=$1 version=$2 out=$3
cd "$(dirname "$0")/.."
. packaging/notices.sh

arch=$(dpkg --print-architecture)
name=lyricflow-$version-linux-$(uname -m)
stage=$(mktemp -d)
mkdir -p "$out"

root=$stage/deb
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/applications"
install -m 755 "$bin/lyricflow" "$bin/lyricflow-gui" "$root/usr/bin/"
install -m 644 packaging/lyricflow.desktop "$root/usr/share/applications/"
notices "$root/usr/share/doc/lyricflow"
# The window libraries are loaded at run time, so nothing can work them out from the binaries.
cat > "$root/DEBIAN/control" <<CONTROL
Package: lyricflow
Version: $version
Architecture: $arch
Maintainer: LyricFlow <noreply@github.com>
Depends: libc6, libssl3, libdbus-1-3, libfontconfig1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libgl1, libegl1, libx11-6, libxcursor1, libxi6, libxrandr2
Section: sound
Priority: optional
Description: Word-by-word lyrics for whatever is playing
 A terminal app and a floating pop-over that follow your media player.
CONTROL
dpkg-deb --build --root-owner-group "$root" "$out/lyricflow_${version}_$arch.deb"

mkdir -p "$stage/$name"
cp "$bin/lyricflow" "$bin/lyricflow-gui" packaging/lyricflow.desktop "$stage/$name/"
notices "$stage/$name/licenses"
tar -czf "$out/$name.tar.gz" -C "$stage" "$name"
