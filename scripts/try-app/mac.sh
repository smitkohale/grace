#!/usr/bin/env bash
# Tries Grace's Mac app the way a person uses it, on a Mac that's thrown away
# afterwards.
#
#   scripts/try-app/mac.sh NEW.dmg
#
# First the public Grace, with a made-up person's projects and chats
# (made-up.mjs). Then the new app in its place: is everything still there, does
# she start, stay and quit? Then she's deleted.
#
# These files never came from a browser, so macOS doesn't ask whether to open an
# app that isn't notarized. Only a person can try that.
set -euo pipefail

if [ -z "${GITHUB_ACTIONS:-}" ] && [ "${GRACE_THROWAWAY:-}" != yes ]; then
  echo "This installs and removes programs. Only on a Mac you throw away: set GRACE_THROWAWAY=yes." >&2
  exit 2
fi
new=$1
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
app=/Applications/Grace.app
cli=$app/Contents/MacOS/grace
wrong=0

say() { printf '\n== %s\n' "$*"; }
check() { # WHAT COMMAND...: what should be so, and how to tell
  local what=$1
  shift
  if "$@"; then echo "ok    $what"; else echo "WRONG $what" && wrong=1; fi
}
soon() { # SECONDS COMMAND...: whether it comes true within that time
  local end=$((SECONDS + $1))
  shift
  until "$@"; do
    [ $SECONDS -lt $end ] || return 1
    sleep 0.3
  done
}
made_up() { node "$here/made-up.mjs" "$@" || wrong=1; }

# Opens the .dmg and drags her to Applications, in place of an older one.
install() {
  mkdir -p "$work/dmg"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/dmg" "$1"
  [ ! -e "$app" ] || rm -r "$app"
  cp -R "$work/dmg/Grace.app" /Applications/
  hdiutil detach -quiet "$work/dmg"
}

running() { [ "$(pgrep -x grace-app | wc -l | tr -d " ")" = "$1" ]; }
page_ran() { grep -qxE "light|dark" "$HOME/.grace/window-theme"; }
# Whether macOS lists a window of hers on the screen that's called Grace.
has_window() {
  osascript -l JavaScript - "$(pgrep -xo grace-app || echo 0)" <<'E' | grep -q "^[1-9]"
ObjC.import("CoreGraphics");
function run([app]) {
  const all = ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0)));
  return all.filter((one) => one.kCGWindowOwnerPID === Number(app) && one.kCGWindowName === "Grace").length;
}
E
}
start() {
  # Her window's page writes light or dark here, once it runs.
  mkdir -p "$HOME/.grace" && echo unknown >"$HOME/.grace/window-theme"
  open "$app"
  check "she starts, with a window called Grace" soon 60 has_window
  check "the page in it runs" soon 30 page_ran
}
quit() {
  osascript -e 'tell application "Grace" to quit'
  soon 20 running 0
}

say "The public Grace, in use"
install "$(node "$here/released.mjs" get "$work")"
echo "installed: $("$cli" --version)"
made_up make "$cli"
start
check "she quits" quit
made_up refuses
made_up remember "$cli"

say "The new one in its place"
install "$new"
version=$(defaults read "$app/Contents/Info" CFBundleShortVersionString)
start
sleep 10
check "she stays running" running 1
check "and keeps her window" has_window
open -n "$app"
sleep 5
check "a second start leaves one Grace, with her window" eval 'running 1 && has_window'
check "her command line works: $("$cli" --version)" [ "$("$cli" --version)" = "grace $version" ]
check "her hooks run the new one too" soon 20 cmp -s "$cli" "$HOME/.grace/bin/grace"
made_up same "$cli"
made_up refuses
check "she quits" quit

say "Deleting her"
rm -r "$app"
check "her data stays" [ -s "$HOME/.grace/grace.db" ]
echo "Left behind:"
find "$HOME/.grace" "$HOME/Library" -maxdepth 2 \( -path "$HOME/.grace" -o -name "*app.grace.desktop*" -o -iname "grace*" \) 2>/dev/null | sed "s/^/      /"
exit $wrong
