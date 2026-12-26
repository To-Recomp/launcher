#!/usr/bin/env bash
# Reports why launcher builds do not come up on a machine.
#   scripts/diagnose-startup.sh <app> [<app>...]   (writes the report to stdout)
# Each app is started for WAIT seconds (default 35), its output and the state of its processes are
# recorded, then the processes this script started are stopped. A Wayland session gets a second try
# through X11. Nothing is installed or changed.
set -u

wait_s=${WAIT:-35}
[ $# -gt 0 ] || { echo "usage: $0 <app> [<app>...]" >&2; exit 2; }

section() { printf '\n== %s\n' "$*"; }

section system
grep -E '^PRETTY_NAME' /etc/os-release
uname -r
ldd --version 2>&1 | head -1
env | grep -E '^(XDG_SESSION_TYPE|XDG_CURRENT_DESKTOP|DISPLAY|WAYLAND_DISPLAY|SSH_CONNECTION|LANG)=' | sort

section graphics
lspci -nnk 2>/dev/null | grep -A3 -E 'VGA|3D|Display' | grep -E 'VGA|3D|Display|driver'
ls /usr/share/vulkan/icd.d /etc/vulkan/icd.d 2>/dev/null
command -v vulkaninfo >/dev/null && timeout 15 vulkaninfo --summary 2>&1 | grep -E 'deviceName|driverName|apiVersion|ERROR'

section "session services (each call should answer at once)"
ask() {
  local name=$1 start end status error
  shift
  start=$(date +%s%N)
  error=$(timeout 30 busctl --user --timeout=28 "$@" 2>&1 >/dev/null)
  status=$?
  end=$(date +%s%N)
  echo "$name: status $status, $(((end - start) / 1000000)) ms ${error%%$'\n'*}"
}
ask portal call org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop \
  org.freedesktop.portal.Settings ReadOne ss org.freedesktop.appearance color-scheme
ask accessibility call org.a11y.Bus /org/a11y/bus org.a11y.Bus GetAddress
ask notifications call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ListNames
systemctl --user --failed --no-legend 2>/dev/null
journalctl --user --since '-1h' --no-pager 2>/dev/null |
  grep -iE 'portal|to-recomp|segfault|gpu|drm' | tail -15

run() {
  local label=$1 app=$2 log pid
  shift 2
  section "$label: $app"
  log=$(mktemp)
  # Its own process group: only what it started is inspected and stopped.
  # "$@" holds env's options and variables: options must come first.
  setsid env "$@" RUST_BACKTRACE=1 "$app" >"$log" 2>&1 &
  pid=$!
  sleep "$wait_s"
  if ps -o pid= -g "$pid" >/dev/null; then
    echo "still running after ${wait_s}s"
    ps -o pid,stat,pcpu,rss,wchan:24,comm -g "$pid"
    for p in $(ps -o pid= -g "$pid"); do
      for task in /proc/"$p"/task/*; do
        echo "$p/$(cat "$task/comm" 2>/dev/null) $(cat "$task/wchan" 2>/dev/null)"
      done
    done | head -60
    kill -TERM -- "-$pid" 2>/dev/null
    sleep 2
    kill -KILL -- "-$pid" 2>/dev/null
  else
    wait "$pid"
    echo "exited with status $?"
  fi
  echo "-- output"
  tail -40 "$log"
  rm -f "$log"
}

for app in "$@"; do
  app=$(realpath "$app")
  run default "$app"
  if [ -n "${WAYLAND_DISPLAY:-}" ] && [ -n "${DISPLAY:-}" ]; then
    run "through X11" "$app" -u WAYLAND_DISPLAY GDK_BACKEND=x11
  fi
done
