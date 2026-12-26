#!/usr/bin/env bash
# Starts the built program on a screen that nobody sees (Xvfb) and uses it with the keyboard,
# as a person would: copy a file to the other panel, look into an archive, make a folder.
# It checks on disk that these happened and keeps a picture of the screen after each step.
# The Linux workflow runs it (.github/workflows/linux.yml); on a Linux PC:
#
#   scripts/linux-smoke.sh src-tauri/target/debug/catamaran /tmp/pictures
#
# It needs xvfb, a window manager (openbox), xdotool, imagemagick, dbus and zip. The program
# runs with a home folder of its own, made for the run: nothing of the user's is touched.
set -u

if [ "${1:-}" != "--inside" ]; then
  app="$(realpath "$1")"
  out="$(realpath -m "$2")"
  mkdir -p "$out"
  work="$(mktemp -d)"
  export HOME="$work/home" XDG_RUNTIME_DIR="$work/run"
  unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
  mkdir -p "$HOME/docs" "$HOME/pictures" "$XDG_RUNTIME_DIR"
  chmod 700 "$XDG_RUNTIME_DIR"
  printf 'A note.\n' > "$HOME/notes.txt"
  touch -d '2020-02-03 04:05:06' "$HOME/notes.txt"
  printf 'inside the archive\n' > "$work/inside.txt"
  (cd "$work" && zip -q "$HOME/sample.zip" inside.txt)
  # Software drawing: the screen has no graphics card.
  export LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 WEBKIT_DISABLE_COMPOSITING_MODE=1
  exec dbus-run-session -- xvfb-run -a -s "-screen 0 1280x900x24" bash "$0" --inside "$app" "$out"
fi

app="$2"
out="$3"
state=0
fail() { echo "::error::$1"; state=1; }
shot() { import -window root "$out/$1.png" 2>/dev/null || echo "no picture: $1"; }
key() { xdotool key --delay 120 "$@"; sleep 0.8; }

openbox >/dev/null 2>&1 &
sleep 1
"$app" > "$out/app.log" 2>&1 &
pid=$!
sock="$XDG_RUNTIME_DIR/catamaran/control.sock"
for _ in $(seq 1 30); do [ -S "$sock" ] && break; sleep 1; done
sleep 12
shot 1-first-start
kill -0 "$pid" 2>/dev/null || fail "Catamaran is not running any more"
[ -S "$sock" ] || fail "The control socket is not there"

if [ "$state" = 0 ]; then
  win="$(xdotool search --onlyvisible --name '^Catamaran$' | head -1)"
  [ -n "$win" ] && xdotool windowactivate --sync "$win"
  sleep 1
  # The Setup Assistant of a first start: Cancel leaves everything as it is.
  key Escape
  shot 2-panels
  # Both panels show the home folder: [..], docs, pictures, notes.txt, sample.zip.
  # The right panel goes into "pictures"; back to the left one.
  key Tab
  key Home
  key Down Down
  key Return
  key Tab
  # F5 on notes.txt: the copy dialog, then the copy.
  key Home
  key Down Down Down
  key F5
  sleep 1
  shot 3-copy-dialog
  key Return
  sleep 2
  shot 4-copied
  # Into the archive and out again.
  key End
  key Return
  sleep 2
  shot 5-inside-the-archive
  key BackSpace
  sleep 1
  # F7: a new folder.
  key F7
  sleep 1
  xdotool type --delay 80 "made here"
  key Return
  sleep 1
  shot 6-new-folder
  # The Net menu: what only Windows can do is greyed out.
  key alt+n
  shot 7-net-menu
  key Escape

  echo "--- the home folder afterwards:"
  ls -la --time-style=long-iso "$HOME" "$HOME/pictures"
  cmp -s "$HOME/notes.txt" "$HOME/pictures/notes.txt" || fail "F5 did not copy notes.txt into the other panel's folder"
  [ "$(stat -c %Y "$HOME/pictures/notes.txt" 2>/dev/null)" = "$(stat -c %Y "$HOME/notes.txt")" ] || fail "The copy of notes.txt does not have its original's date"
  [ -d "$HOME/made here" ] || fail "F7 did not make the folder"
  kill -0 "$pid" 2>/dev/null || fail "Catamaran stopped while it was used"
fi

kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
echo "--- what the program wrote:"
cat "$out/app.log"
exit "$state"
