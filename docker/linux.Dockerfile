# Builds and tests LyricFlow for Linux, and cross-builds it for Windows.
FROM rust:1-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends \
        pkg-config libssl-dev libdbus-1-dev dbus \
        libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libgl1-mesa-dev libegl1 \
        libx11-6 libxcursor1 libxi6 libxrandr2 libfontconfig1-dev \
        fonts-dejavu-core fonts-noto-cjk \
        gcc-mingw-w64-x86-64 \
        xvfb openbox picom x11-apps imagemagick xdotool \
        sway grim \
 && rm -rf /var/lib/apt/lists/* \
 && rustup component add clippy \
 && rustup target add x86_64-pc-windows-gnu
