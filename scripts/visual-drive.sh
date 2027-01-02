#!/usr/bin/env bash
# Drives the real launcher on a virtual screen: a private D-Bus session, a headless KWin with
# Xwayland and the fixture of visual-fixture.sh. Nothing of the user's session is touched.
#
#   scripts/visual-drive.sh <work dir> <launcher binary> <fake_game binary> <steps file>
#
# The steps file is sourced by bash once the window is up. It can use:
#   click X Y | drag X Y X2 Y2 | key KEY... (xdotool names) | type_text TEXT | shot NAME
# with coordinates in the pixels of the window's own screenshots (<work dir>/shots/NAME.png), and
# reads $DATA (the instance's data folder) and $FIXTURE (the fixture folder).
# LAYOUT=fr selects a keyboard layout; MANIFEST_JQ is a jq filter applied to the fixture's manifest.
# Needs: kwin_wayland, Xwayland, xdotool, ImageMagick, jq, python3.
set -euo pipefail

if [ "${1:-}" != --inside ]; then
  [ $# -eq 4 ] || { sed -n '2,14p' "$0" >&2; exit 2; }
  work=$(realpath -m "$1") launcher=$(realpath "$2") fake=$(realpath "$3") steps=$(realpath "$4")
  here=$(dirname "$(realpath "$0")")
  rm -rf "$work/fx" "$work/session"
  mkdir -p "$work/shots" "$work/session/run" "$work/session/config"
  chmod 700 "$work/session/run"
  eval "$("$here/visual-fixture.sh" "$work/fx" "$fake")"
  # Without this KWin asks before letting xdotool send input.
  printf '[Xwayland]\nXwaylandEisNoPrompt=true\n' >"$work/session/config/kwinrc"
  printf '[Layout]\nLayoutList=%s\nUse=true\n' "${LAYOUT:-us}" >"$work/session/config/kxkbrc"
  export WORK="$work" LAUNCHER="$launcher" STEPS="$steps" FIXTURE="$work/fx"
  export APP_CONFIG="$XDG_CONFIG_HOME"
  XDG_CONFIG_HOME="$work/session/config" XDG_RUNTIME_DIR="$work/session/run" XKB_DEFAULT_LAYOUT="${LAYOUT:-us}" \
    timeout 240 dbus-run-session -- kwin_wayland --virtual --width 1400 --height 1000 --xwayland \
    --no-lockscreen --no-global-shortcuts --exit-with-session "bash $(realpath "$0") --inside" \
    >"$work/session/kwin.log" 2>&1
  # Portals and the wallet daemon the private bus activated outlive it: stop those of this run.
  for proc in /proc/[0-9]*; do
    tr "\0" "\n" 2>/dev/null <"$proc/environ" | grep -qx "FIXTURE=$work/fx" && kill "${proc#/proc/}" 2>/dev/null || true
  done
  cat "$work/session/steps.log"
  exit
fi

exec >"$WORK/session/steps.log" 2>&1
set +e
DATA="$TO_RECOMP_LIBRARY/tos/instances/gamecube/data"
manifest="$TO_RECOMP_LIBRARY/tos/release/recomplauncher.json"
if [ -n "${MANIFEST_JQ:-}" ]; then
  jq "$MANIFEST_JQ" "$manifest" >"$manifest.new" && mv "$manifest.new" "$manifest"
fi
(cd "$FIXTURE_CATALOG_DIR" && exec python3 -m http.server 8765 --bind 127.0.0.1 >/dev/null 2>&1) &
server=$!
[ "${LAYOUT:-us}" = us ] || setxkbmap "$LAYOUT"
env -u WAYLAND_DISPLAY XDG_CONFIG_HOME="$APP_CONFIG" "$LAUNCHER" >"$WORK/session/app.log" 2>&1 &
app=$!
window=
for _ in $(seq 60); do
  window=$(xdotool search --name 'To Recomp Launcher' 2>/dev/null | head -1)
  [ -n "$window" ] && break
  sleep 0.5
done
sleep 4
# The first press only gives the window the focus.
xdotool mousemove --window "$window" 700 500 click 1
sleep 1

click() { xdotool mousemove --window "$window" "$1" "$2" click 1; sleep 0.8; }
drag() { xdotool mousemove --window "$window" "$1" "$2" mousedown 1 mousemove --window "$window" "$3" "$4" mouseup 1; sleep 0.8; }
key() { for k in "$@"; do xdotool key --clearmodifiers "$k"; sleep 0.4; done; sleep 0.4; }
type_text() { xdotool type --delay 60 "$1"; sleep 0.6; }
shot() { import -window "$window" "$WORK/shots/$1.png"; echo "shot $1"; }

# shellcheck source=/dev/null
. "$STEPS"

kill -0 "$app" 2>/dev/null && echo "launcher alive" || echo "launcher gone"
grep -i panic "$WORK/session/app.log"
kill "$app" "$server" 2>/dev/null
