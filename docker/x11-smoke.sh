#!/bin/sh
# Looks at the pop-over on a virtual X11 screen with a window manager and a compositor:
#   docker/run.sh cargo build --release && docker/run.sh dbus-run-session -- docker/x11-smoke.sh
# Screenshots and logs land in /target/shots.
set -eu
export DISPLAY=:9 HOME=/tmp/home LYRICFLOW_FAKE='Lemon;Kenshi Yonezu;255'
out=/target/shots
mkdir -p "$out" "$HOME"
rm -f "$out"/*

cargo test --locked -q -p lyricflow-core --no-run 2>"$out/build.log"
Xvfb :9 -screen 0 1280x720x24 >"$out/xvfb.log" 2>&1 &
sleep 2
openbox >"$out/openbox.log" 2>&1 &
picom --backend xrender >"$out/picom.log" 2>&1 &
cargo test --locked -q -p lyricflow-core -- --ignored serve_a_song >"$out/player.log" 2>&1 &
sleep 2
/target/release/lyricflow-gui >"$out/gui.log" 2>&1 &
sleep 20

where() { xdotool getwindowgeometry "$win" | tr '\n' ' '; echo; }
saved() { grep -E '^(position|locked)' "$HOME/.config/lyricflow/settings.toml" | tr '\n' ' '; echo; }
# Processor use of the pop-over over ten seconds, in percent of one core.
busy() {
    pid=$(pgrep -x -o lyricflow-gui)
    before=$(awk '{print $14 + $15}' "/proc/$pid/stat")
    sleep 10
    echo "$1: $((($(awk '{print $14 + $15}' "/proc/$pid/stat") - before) * 10 / $(getconf CLK_TCK)))%"
}
win=$(xdotool search --name '^LyricFlow$' | head -1)
echo "window: $(where)"
import -window root "$out/1-shown.png"
busy "processor, shown"

eval "$(xdotool getwindowgeometry --shell "$win")"
x=$((X + WIDTH / 3)) y=$((Y + HEIGHT / 2))
xdotool mousemove $x $y
sleep 1
xdotool mousedown 1
for i in 1 2 3 4 5 6 7 8; do xdotool mousemove $((x + i * 25)) $((y + i * 30)); sleep 0.1; done
xdotool mouseup 1
sleep 5
echo "after dragging: $(where)"
echo "saved: $(saved)"
import -window root "$out/2-dragged.png"

sed -i 's/^locked = false/locked = true/' "$HOME/.config/lyricflow/settings.toml"
sleep 5
eval "$(xdotool getwindowgeometry --shell "$win")"
xdotool mousemove $((X + WIDTH / 3)) $((Y + HEIGHT / 2))
sleep 1
under=$(xdotool getmouselocation --shell | sed -n 's/^WINDOW=//p')
echo "locked: $(saved)"
echo "overlay $win, window under the pointer $under"

/target/release/lyricflow-gui --settings
sleep 4
import -window root "$out/3-settings.png"
/target/release/lyricflow-gui --quit
sleep 2
if pgrep -x lyricflow-gui >/dev/null; then echo "still running after --quit"; else echo "quit"; fi
echo "gui log:"
head -20 "$out/gui.log"
