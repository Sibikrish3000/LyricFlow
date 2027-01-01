#!/bin/sh
# Usage: packaging/manifests.sh <version> <folder with the packages> <output folder>
# Writes the package managers' files (Arch AUR, Homebrew, winget) for a release.
set -eu
version=$1 dist=$2 out=$3
repo=https://github.com/Sibikrish3000/LyricFlow
url=$repo/releases/download/v$version
description="Word-by-word lyrics for whatever is playing"

sum() { sha256sum "$dist/$1" | cut -d' ' -f1; }
x86=$(sum "lyricflow-$version-linux-x86_64.tar.gz")
arm=$(sum "lyricflow-$version-linux-aarch64.tar.gz")
dmg=$(sum "lyricflow-$version-macos-universal.dmg")
setup=$(sum "lyricflow-$version-windows-x86_64-setup.exe" | tr a-f A-F)

mkdir -p "$out/aur" "$out/homebrew/Casks" "$out/winget"
depends="openssl dbus fontconfig libxkbcommon libxkbcommon-x11 wayland libglvnd libx11 libxcursor libxi libxrandr"

cat >"$out/aur/PKGBUILD" <<PKGBUILD
# Maintainer: LyricFlow <noreply@github.com>
pkgname=lyricflow-bin
pkgver=$version
pkgrel=1
pkgdesc="$description"
arch=('x86_64' 'aarch64')
url="$repo"
license=('GPL-3.0-only')
depends=($depends)
provides=('lyricflow')
conflicts=('lyricflow')
options=('!strip' '!debug')
source_x86_64=("$url/lyricflow-$version-linux-x86_64.tar.gz")
source_aarch64=("$url/lyricflow-$version-linux-aarch64.tar.gz")
sha256sums_x86_64=('$x86')
sha256sums_aarch64=('$arm')

package() {
    cd "lyricflow-\$pkgver-linux-\$CARCH"
    install -Dm755 -t "\$pkgdir/usr/bin" lyricflow lyricflow-gui
    install -Dm644 -t "\$pkgdir/usr/share/applications" lyricflow.desktop
    install -Dm644 -t "\$pkgdir/usr/share/icons/hicolor/scalable/apps" lyricflow.svg
    install -Dm644 -t "\$pkgdir/usr/share/icons/hicolor/256x256/apps" lyricflow.png
    install -Dm644 -t "\$pkgdir/usr/share/licenses/\$pkgname" licenses/*
}
PKGBUILD

{
    printf 'pkgbase = lyricflow-bin\n\tpkgdesc = %s\n\tpkgver = %s\n\tpkgrel = 1\n\turl = %s\n\tarch = x86_64\n\tarch = aarch64\n\tlicense = GPL-3.0-only\n' "$description" "$version" "$repo"
    for d in $depends; do printf '\tdepends = %s\n' "$d"; done
    printf '\tprovides = lyricflow\n\tconflicts = lyricflow\n\toptions = !strip\n\toptions = !debug\n'
    printf '\tsource_x86_64 = %s/lyricflow-%s-linux-x86_64.tar.gz\n\tsha256sums_x86_64 = %s\n' "$url" "$version" "$x86"
    printf '\tsource_aarch64 = %s/lyricflow-%s-linux-aarch64.tar.gz\n\tsha256sums_aarch64 = %s\n' "$url" "$version" "$arm"
    printf '\npkgname = lyricflow-bin\n'
} >"$out/aur/.SRCINFO"

cat >"$out/homebrew/Casks/lyricflow.rb" <<CASK
cask "lyricflow" do
  version "$version"
  sha256 "$dmg"

  url "$repo/releases/download/v#{version}/lyricflow-#{version}-macos-universal.dmg"
  name "LyricFlow"
  desc "$description"
  homepage "$repo"

  depends_on macos: ">= :big_sur"

  app "LyricFlow.app"
  binary "#{appdir}/LyricFlow.app/Contents/MacOS/lyricflow"

  zap trash: [
    "~/Library/Application Support/lyricflow",
    "~/Library/Caches/lyricflow",
  ]

  caveats <<~EOS
    LyricFlow isn't notarized, so macOS blocks it the first time. To allow it:
      xattr -dr com.apple.quarantine "#{appdir}/LyricFlow.app"
  EOS
end
CASK

id=Sibikrish3000.LyricFlow
schema=1.10.0
head() { printf '# yaml-language-server: $schema=https://aka.ms/winget-manifest.%s.%s.schema.json\nPackageIdentifier: %s\nPackageVersion: %s\n' "$1" "$schema" "$id" "$version"; }
tail() { printf 'ManifestType: %s\nManifestVersion: %s\n' "$1" "$schema"; }
{
    head version
    printf 'DefaultLocale: en-US\n'
    tail version
} >"$out/winget/$id.yaml"
{
    head installer
    printf 'InstallerType: inno\nScope: user\nInstallers:\n- Architecture: x64\n  InstallerUrl: %s/lyricflow-%s-windows-x86_64-setup.exe\n  InstallerSha256: %s\n' "$url" "$version" "$setup"
    tail installer
} >"$out/winget/$id.installer.yaml"
{
    head defaultLocale
    printf 'PackageLocale: en-US\nPublisher: LyricFlow\nPackageName: LyricFlow\nLicense: GPL-3.0-only\nLicenseUrl: %s/blob/v%s/LICENSE\nShortDescription: %s\nPackageUrl: %s\n' "$repo" "$version" "$description" "$repo"
    tail defaultLocale
} >"$out/winget/$id.locale.en-US.yaml"
