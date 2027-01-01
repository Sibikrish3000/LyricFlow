# Wraps the built programs. packaging/linux.sh sets version and staged (not "files": that would replace the %%files heading).
%global debug_package %{nil}
%global __os_install_post %{nil}

Name: lyricflow
Version: %{version}
Release: 1
Summary: Word-by-word lyrics for whatever is playing
License: GPL-3.0-only
URL: https://github.com/Sibikrish3000/LyricFlow
# Loaded at run time, so not found from the binaries. Named by file, which Fedora and openSUSE share.
Requires: libxkbcommon.so.0()(64bit)
Requires: libxkbcommon-x11.so.0()(64bit)
Requires: libwayland-client.so.0()(64bit)
Requires: libGL.so.1()(64bit)
Requires: libEGL.so.1()(64bit)
Requires: libX11.so.6()(64bit)
Requires: libXcursor.so.1()(64bit)
Requires: libXi.so.6()(64bit)
Requires: libXrandr.so.2()(64bit)
Requires: libfontconfig.so.1()(64bit)

%description
A terminal app and a floating pop-over that follow your media player.

%install
cp -a %{staged}/. %{buildroot}/

%files
/usr/bin/lyricflow
/usr/bin/lyricflow-gui
/usr/share/applications/lyricflow.desktop
/usr/share/icons/hicolor/scalable/apps/lyricflow.svg
/usr/share/icons/hicolor/256x256/apps/lyricflow.png
/usr/share/doc/lyricflow
