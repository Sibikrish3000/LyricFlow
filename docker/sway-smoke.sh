#!/bin/sh
# Looks at the layer-surface pop-over on a headless Sway:
#   docker/run.sh cargo build --release && docker/run.sh docker/sway-smoke.sh
# Screenshots and logs land in /target/shots-sway.
set -eu
export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/xdg LYRICFLOW_FAKE='Lemon;Kenshi Yonezu;255'
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman LIBGL_ALWAYS_SOFTWARE=1
out=/target/shots-sway
# Sway won't run as root, which the container is: build as root, look as somebody else.
if [ "$(id -u)" = 0 ]; then
    mkdir -p "$out"
    rm -f "$out"/*
    chmod 777 "$out"
    PLAYER=$(cargo test --locked -p lyricflow-core --no-run 2>&1 | sed -n 's/.*unittests src.lib.rs (\(.*\))/\1/p')
    MOUSE=$(cargo test --locked -p lyricflow-gui --no-run 2>&1 | sed -n 's/.*unittests src.main.rs (\(.*\))/\1/p')
    export PLAYER MOUSE
    # D-Bus wants a user it can look up, and the folder to be there.
    useradd --uid 1000 --no-create-home --home-dir "$HOME" look
    mkdir -p "$HOME" "$XDG_RUNTIME_DIR"
    chmod 700 "$XDG_RUNTIME_DIR"
    chown look "$HOME" "$XDG_RUNTIME_DIR"
    exec setpriv --reuid=1000 --regid=1000 --clear-groups dbus-run-session -- "$0"
fi
printf 'xwayland disable\noutput HEADLESS-1 resolution 1280x720\n' >/tmp/sway.conf
sway -c /tmp/sway.conf >"$out/sway.log" 2>&1 &
sleep 3
export WAYLAND_DISPLAY=wayland-1
SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock)
export SWAYSOCK
"$PLAYER" --ignored serve_a_song >"$out/player.log" 2>&1 &
sleep 2
/target/release/lyricflow-gui >"$out/gui.log" 2>&1 &
sleep 20

config=$HOME/.config/lyricflow/settings.toml
# Processor use of the pop-over over ten seconds, in percent of one core.
busy() {
    pid=$(pgrep -x -o lyricflow-gui)
    before=$(awk '{print $14 + $15}' "/proc/$pid/stat")
    sleep 10
    echo "$1: $((($(awk '{print $14 + $15}' "/proc/$pid/stat") - before) * 10 / $(getconf CLK_TCK)))%"
}
saved() { grep -A3 -E '^position' "$config" 2>/dev/null | tr -d '\n '; echo; }
# Drags from $1,$2 by eight steps of $3,$4.
drag() {
    LYRICFLOW_DRAG="$*" "$MOUSE" --ignored be_a_mouse >>"$out/mouse.log" 2>&1
    sleep 3
}
grim "$out/1-shown.png"
busy "processor, shown"
# Low in the middle of 1280x720: grab it there.
drag 500 540 -30 -40
echo "after dragging: $(saved)"
grim "$out/2-dragged.png"

sed -i 's/^locked = false/locked = true/' "$config" || { echo "nothing was saved"; exit 1; }
sleep 4
drag 400 220 30 30
echo "after dragging while locked: $(saved)"
sed -i 's/^visible = true/visible = false/' "$config"
sleep 4
busy "processor, hidden"
sed -i -e 's/^visible = false/visible = true/' -e 's/^locked = true/locked = false/' "$config"

/target/release/lyricflow-gui --settings
sleep 6
grim "$out/3-settings.png"
echo "processes: $(pgrep -x -c lyricflow-gui)"
/target/release/lyricflow-gui --quit
sleep 3
if pgrep -x lyricflow-gui >/dev/null; then echo "still running after --quit"; else echo "quit"; fi
echo "gui log:"
head -20 "$out/gui.log"
