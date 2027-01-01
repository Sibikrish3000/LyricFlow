#!/bin/sh
# Usage: packaging/linux.sh <folder with the two binaries> <version> <output folder>
# Makes a .deb, a .tar.gz, and an .rpm where rpmbuild is installed.
set -eu
bin=$1 version=$2 out=$3
cd "$(dirname "$0")/.."
. packaging/notices.sh

arch=$(dpkg --print-architecture)
name=lyricflow-$version-linux-$(uname -m)
stage=$(mktemp -d)
mkdir -p "$out"
out=$(cd "$out" && pwd)
notices "$stage/licenses"

# What an installed package holds, for the .deb and the .rpm.
files=$stage/files
mkdir -p "$files/usr/bin" "$files/usr/share/applications" "$files/usr/share/doc/lyricflow"
install -m 755 "$bin/lyricflow" "$bin/lyricflow-gui" "$files/usr/bin/"
install -m 644 packaging/lyricflow.desktop "$files/usr/share/applications/"
icons=usr/share/icons/hicolor
install -Dm 644 packaging/icons/lyricflow.svg "$files/$icons/scalable/apps/lyricflow.svg"
install -Dm 644 packaging/icons/lyricflow.png "$files/$icons/256x256/apps/lyricflow.png"
install -m 644 "$stage"/licenses/* "$files/usr/share/doc/lyricflow/"

cp -a "$files" "$stage/deb"
mkdir "$stage/deb/DEBIAN"
# The window libraries are loaded at run time, so nothing can work them out from the binaries.
cat >"$stage/deb/DEBIAN/control" <<CONTROL
Package: lyricflow
Version: $version
Architecture: $arch
Maintainer: LyricFlow <noreply@github.com>
Depends: libc6, libssl3 | libssl3t64, libdbus-1-3, libfontconfig1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libgl1, libegl1, libx11-6, libxcursor1, libxi6, libxrandr2
Section: sound
Priority: optional
Description: Word-by-word lyrics for whatever is playing
 A terminal app and a floating pop-over that follow your media player.
CONTROL
dpkg-deb --build --root-owner-group "$stage/deb" "$out/lyricflow_${version}_$arch.deb"

if command -v rpmbuild >/dev/null; then
    rpmbuild -bb --quiet --define "_topdir $stage/rpm" --define "_rpmdir $out" \
        --define '_build_name_fmt %%{NAME}-%%{VERSION}-%%{RELEASE}.%%{ARCH}.rpm' \
        --define "version $version" --define "staged $files" packaging/lyricflow.spec
fi

mkdir -p "$stage/$name"
cp "$bin/lyricflow" "$bin/lyricflow-gui" packaging/lyricflow.desktop packaging/icons/lyricflow.svg packaging/icons/lyricflow.png "$stage/$name/"
cp -r "$stage/licenses" "$stage/$name/"
tar -czf "$out/$name.tar.gz" -C "$stage" "$name"
