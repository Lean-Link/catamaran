#!/usr/bin/env bash
# Starts the built program on a Mac and uses it with the keyboard, as a person would: copy a
# file to the other panel, look into an archive, make a folder, open a menu with Option+letter.
# It checks on disk that these happened and keeps a picture of the screen after each step.
# The macOS workflows run it (.github/workflows/macos.yml, macos-packages.yml); on a Mac:
#
#   scripts/macos-smoke.sh src-tauri/target/debug/catamaran /tmp/pictures
#   scripts/macos-smoke.sh /Applications/Catamaran.app /tmp/pictures
#
# The keys are pressed through "System Events", so the program that runs this script (Terminal,
# on a Mac of your own) needs the permission "Accessibility" in System Settings > Privacy &
# Security, and "Screen Recording" for the pictures. The program runs with a home folder of
# its own, made for the run: its settings and the files it works on are not the user's.
set -u

app="$1"
case "$app" in *.app | *.app/) app="${app%/}/Contents/MacOS/catamaran" ;; esac
app="$(cd "$(dirname "$app")" && pwd)/$(basename "$app")"
mkdir -p "$2"
out="$(cd "$2" && pwd)"
state=0
fail() { echo "::error::$1"; state=1; }
shot() { screencapture -x "$out/$1.png" 2>/dev/null || echo "no picture: $1"; }
events() { osascript -e "tell application \"System Events\" to $1"; }
# Key codes, as on every Mac keyboard: the numbers of the keys, not of their letters.
ESC=53 TAB=48 RETURN=36 DOWN=125 HOME_KEY=115 END_KEY=119 BACKSPACE=51 F5=96 F7=98 N=45
key() {
  local code
  for code in "$@"; do
    events "key code $code" || fail "Key $code could not be pressed (is Accessibility allowed for this program?)"
    sleep 0.3
  done
  sleep 0.8
}

sw_vers
[ -x "$app" ] || { fail "There is no program at $app"; exit 1; }

work="$(mktemp -d)"
home="$work/home"
# "Library" is where a Mac program keeps its settings: made now, so that the list of the home
# folder is the same from the first moment ([..], docs, Library, pictures, notes.txt, sample.zip).
mkdir -p "$home/docs" "$home/pictures" "$home/Library"
printf 'A note.\n' > "$home/notes.txt"
touch -t 202002030405.06 "$home/notes.txt"
printf 'inside the archive\n' > "$work/inside.txt"
(cd "$work" && zip -q "$home/sample.zip" inside.txt)

# Where the program listens for its MCP server: it is there once the program has started.
sock="${TMPDIR:-/tmp}"
sock="${sock%/}/catamaran-$(id -un)/control.sock"
rm -f "$sock"

env -u XDG_RUNTIME_DIR HOME="$home" "$app" > "$out/app.log" 2>&1 &
pid=$!
for _ in $(seq 1 60); do [ -S "$sock" ] && break; kill -0 "$pid" 2>/dev/null || break; sleep 1; done
sleep 10
kill -0 "$pid" 2>/dev/null || fail "Catamaran is not running any more"
[ -S "$sock" ] || fail "The control socket is not there ($sock)"

if [ "$state" = 0 ]; then
  events "set frontmost of (first process whose unix id is $pid) to true" || fail "Catamaran could not be brought to the front"
  sleep 2
  shot 1-first-start
  echo "--- its windows: $(events "get name of every window of (first process whose unix id is $pid)" 2>&1)"
  # The Setup Assistant of a first start: Cancel leaves everything as it is.
  key $ESC
  shot 2-panels
  # Both panels show the home folder. The right panel goes into "pictures"; back to the left one.
  key $TAB
  key $HOME_KEY
  key $DOWN $DOWN $DOWN
  key $RETURN
  key $TAB
  # F5 on notes.txt: the copy dialog, then the copy.
  key $HOME_KEY
  key $DOWN $DOWN $DOWN $DOWN
  key $F5
  sleep 1
  shot 3-copy-dialog
  key $RETURN
  sleep 2
  shot 4-copied
  # Into the archive and out again.
  key $END_KEY
  key $RETURN
  sleep 2
  shot 5-inside-the-archive
  key $BACKSPACE
  sleep 1
  # F7: a new folder.
  key $F7
  sleep 1
  events 'keystroke "made here"' || fail "The folder's name could not be typed"
  sleep 0.8
  key $RETURN
  sleep 1
  shot 6-new-folder
  # Option+N is Alt+N: the Net menu, with what only Windows can do greyed out.
  events "key code $N using {option down}" || fail "Option+N could not be pressed"
  sleep 1
  shot 7-net-menu
  key $ESC

  echo "--- the home folder afterwards:"
  ls -laT "$home" "$home/pictures"
  cmp -s "$home/notes.txt" "$home/pictures/notes.txt" || fail "F5 did not copy notes.txt into the other panel's folder"
  [ "$(stat -f %m "$home/pictures/notes.txt" 2>/dev/null)" = "$(stat -f %m "$home/notes.txt")" ] || fail "The copy of notes.txt does not have its original's date"
  [ -d "$home/made here" ] || fail "F7 did not make the folder"
  kill -0 "$pid" 2>/dev/null || fail "Catamaran stopped while it was used"
  echo "--- its settings folder:"
  ls -la "$home/Library/Application Support/"*/ 2>&1 | head -20
else
  shot 1-not-started
fi

kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
echo "--- what the program wrote:"
cat "$out/app.log"
rm -rf "$work"
exit "$state"
