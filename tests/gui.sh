#!/bin/bash
# Bedientest in einem unsichtbaren KWin mit eigenem HOME.
# Aufruf: tests/gui.sh <Ordner mit niri/ und gtk-4.0/ als Vorlage>
set -e
cd "$(dirname "$0")/.."
src=$(realpath "$1")
tmp=$(mktemp -d)
bin=$(cargo test --no-run --message-format=json 2>/dev/null | grep -o '"executable":"[^"]*"' | tail -1 | cut -d'"' -f4)
mkdir -p "$tmp/home/.config" "$tmp/rt" "$tmp/tmp"; chmod 700 "$tmp/rt"
cp -r "$src/niri" "$src/gtk-4.0" "$tmp/home/.config/"
unset WAYLAND_DISPLAY DISPLAY NIRI_SOCKET DBUS_SESSION_BUS_ADDRESS
export HOME=$tmp/home XDG_CONFIG_HOME=$tmp/home/.config XDG_CACHE_HOME=$tmp/home/.cache XDG_STATE_HOME=$tmp/home/.local/state
export XDG_RUNTIME_DIR=$tmp/rt TMPDIR=$tmp/tmp LANG=de_DE.UTF-8
printf '#!/bin/bash\n"%s" --ignored --nocapture > "%s/log" 2>&1; echo $? > "%s/code"\n' "$bin" "$tmp" "$tmp" > "$tmp/in.sh"; chmod +x "$tmp/in.sh"
dbus-run-session -- kwin_wayland --virtual --width 1200 --height 1000 --no-lockscreen --exit-with-session "$tmp/in.sh" > "$tmp/kwin.log" 2>&1 || true
grep -v 'atspi.Registry\|^$' "$tmp/log" || true
echo "Bilder und Protokoll: $tmp"
exit "$(cat "$tmp/code")"
