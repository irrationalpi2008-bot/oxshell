#!/usr/bin/env bash
# Sandbox for testing oxshell without touching the live session.
#
#   contrib/nested.sh start            # nested niri window; prints env file path
#   contrib/nested.sh run <args...>    # oxshell <args> inside it (bg); prints PID
#   contrib/nested.sh msg <args...>    # oxshell <args> msg ... against the nested instance
#   contrib/nested.sh shot <file.png>  # grim screenshot of the nested output
#   contrib/nested.sh pointer <cmd...> # virtual pointer in the nested output: move X Y,
#                                      # click X Y [btn], drag X1 Y1 X2 Y2 [steps], wheel X Y up|down [n]
#   contrib/nested.sh stop             # kill nested niri (and everything in it)
#
# Isolation: oxshell gets its own XDG_RUNTIME_DIR (IPC sockets), a private
# D-Bus session (no stealing org.freedesktop.Notifications / tray names from
# the real desktop), a scratch HOME (state files such as termshell's
# state.json), and NIRI_SOCKET pointing at the nested compositor.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SB=${OXSHELL_SANDBOX:-/tmp/oxshell-sb-$(id -u)}   # short: unix socket paths are limited to 108 bytes
BIN=${OXSHELL_BIN:-$ROOT/target/release/oxshell}
REAL_RT=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
mkdir -p "$SB/run" "$SB/home/.config" "$SB/home/.local/state"
chmod 700 "$SB/run"
for d in .local/share .config/fontconfig .icons .fonts; do
  [ -e "$HOME/$d" ] && [ ! -e "$SB/home/$d" ] && ln -s "$HOME/$d" "$SB/home/$d"
done

envfile="$SB/env"
load() { [ -f "$envfile" ] || { echo "not started" >&2; exit 1; }; . "$envfile"; }

case "${1:-}" in
start)
  scale=${SCALE:-1}
  cat >"$SB/niri.kdl" <<EOF
output "winit" {
    scale $scale
}
hotkey-overlay {
    skip-at-startup
}
prefer-no-csd
input {
    keyboard {
        // wtype's key releases sometimes arrive late in a nested niri (any
        // client repeats the key); a long delay keeps tests deterministic
        repeat-delay 3000
    }
}
EOF
  # a config error makes niri fall back to its default config (which spawns
  # programs): validate first
  niri validate -c "$SB/niri.kdl" >/dev/null 2>&1 || { echo "bad scratch niri config" >&2; exit 1; }
  env -u NIRI_SOCKET niri -c "$SB/niri.kdl" >"$SB/niri.log" 2>&1 &
  npid=$!
  sock=""
  for _ in $(seq 50); do
    sleep 0.2
    sock=$(grep -ao 'listening on Wayland socket: wayland-[0-9]*' "$SB/niri.log" | grep -o 'wayland-[0-9]*$' || true)
    [ -n "$sock" ] && break
  done
  [ -n "$sock" ] || { echo "nested niri did not come up (see $SB/niri.log)" >&2; kill $npid 2>/dev/null; exit 1; }
  sleep 0.3
  nsock=$REAL_RT/niri.$sock.$npid.sock
  cat >"$envfile" <<EOF
NIRI_PID=$npid
NESTED_WL=$REAL_RT/$sock
NESTED_NIRI=$nsock
EOF
  echo "nested niri pid=$npid wayland=$REAL_RT/$sock niri_socket=$nsock"
  ;;
run)
  shift; load
  # dbus-run-session gives the shell a private bus; exec keeps the PID useful
  # one log per config (concurrent instances don't clobber each other);
  # $SB/oxshell.log points at the latest run
  cfgname=$(printf '%s' "$*" | sed 's/.*-[cp] *//; s/ .*//; s|/*$||; s|.*/||')
  log="$SB/log-${cfgname:-default}.log"
  ln -sfn "$log" "$SB/oxshell.log"
  # OXSHELL_NESTED_NO_NIRI=1 hides niri's IPC (tests the generic protocol paths)
  niri_sock=$NESTED_NIRI
  [ -n "${OXSHELL_NESTED_NO_NIRI:-}" ] && niri_sock=""
  env XDG_RUNTIME_DIR="$SB/run" WAYLAND_DISPLAY="$NESTED_WL" NIRI_SOCKET="$niri_sock" HOME="$SB/home" \
    XDG_CONFIG_HOME="$SB/home/.config" XDG_STATE_HOME="$SB/home/.local/state" \
    dbus-run-session -- "$BIN" "$@" >"$log" 2>&1 &
  sleep 0.3
  # the oxshell process is the child of dbus-run-session
  pid=$(pgrep -P $! -x oxshell || true)
  echo "${pid:-$!}"
  ;;
msg)
  shift; load
  env XDG_RUNTIME_DIR="$SB/run" "$BIN" "$@"
  ;;
pointer)
  # virtual pointer inside the nested compositor only (see src/bin/oxtest.rs)
  shift; load
  ext=$(NIRI_SOCKET="$NESTED_NIRI" niri msg -j outputs | python3 -c 'import json,sys; o=next(iter(json.load(sys.stdin).values()))["logical"]; print("%dx%d" % (o["width"], o["height"]))')
  WAYLAND_DISPLAY="$NESTED_WL" OXTEST_DISPLAY="$NESTED_WL" OXTEST_EXTENT="$ext" "$(dirname "$BIN")/oxtest" "$@"
  ;;
shot)
  load
  WAYLAND_DISPLAY="$NESTED_WL" grim "${2:-$SB/shot.png}"
  echo "${2:-$SB/shot.png}"
  ;;
stop)
  load
  kill "$NIRI_PID" 2>/dev/null || true
  rm -f "$envfile"
  ;;
*)
  sed -n 2,15p "$0"; exit 2 ;;
esac
