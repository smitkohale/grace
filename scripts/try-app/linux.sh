#!/usr/bin/env bash
# Tries Grace's Linux package the way a person uses it, on an Ubuntu or Debian
# computer that's thrown away afterwards, with a virtual screen.
#
#   scripts/try-app/linux.sh NEW.deb
#
# First the public Grace, with a made-up person's projects and chats
# (made-up.mjs). Then the new package over it: is everything still there, does
# she start, stay and quit, does she say when something's wrong, and do the
# system's own updates leave her alone? Then she's removed.
set -euo pipefail

if [ -z "${GITHUB_ACTIONS:-}" ] && [ "${GRACE_THROWAWAY:-}" != yes ]; then
  echo "This installs and removes programs. Only on a computer you throw away: set GRACE_THROWAWAY=yes." >&2
  exit 2
fi
new=$(realpath "$1")
here=$(realpath "$(dirname "$0")")
work=$(mktemp -d)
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
as_root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }
packages() {
  as_root env DEBIAN_FRONTEND=noninteractive apt-get -y -q "$@" >"$work/apt.log" 2>&1 ||
    { tail -40 "$work/apt.log" && return 1; }
}
made_up() { node "$here/made-up.mjs" "$@" || wrong=1; }

has_window() { xwininfo -name Grace -stats 2>/dev/null | grep -q "Map State: IsViewable"; }
page_ran() { grep -qxE "light|dark" "$HOME/.grace/window-theme"; }
running() { [ "$(pgrep -xc grace-app)" = "$1" ]; }

# Opens Grace from the entry her package puts in the menu.
launch() { gio launch "$(dpkg -L "$1" | grep '\.desktop$')" >>"$work/grace.log" 2>&1; }
start() {
  # Her window's page writes light or dark here, once it runs.
  mkdir -p "$HOME/.grace" && echo unknown >"$HOME/.grace/window-theme"
  launch "$1"
  check "she starts, with a window called Grace" soon 60 has_window
  check "the page in it runs" soon 30 page_ran
}

# Chooses Quit Grace in her tray menu, as a desktop's panel does.
quit() {
  local bus=(gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus)
  local app menu item name
  app=$(pgrep -xo grace-app)
  for name in $("${bus[@]}" --method org.freedesktop.DBus.ListNames | grep -oE ":[0-9.]+"); do
    "${bus[@]}" --method org.freedesktop.DBus.GetConnectionUnixProcessID "$name" 2>/dev/null |
      grep -q "uint32 $app," || continue
    menu=$(gdbus introspect --session --recurse --dest "$name" --object-path / 2>/dev/null |
      sed -nE 's/^ *node (\/.*[Mm]enu) \{$/\1/p' | head -1)
    [ -n "$menu" ] && break
  done
  [ -n "$menu" ] || return 1
  local tray=(gdbus call --session --dest "$name" --object-path "$menu")
  item=$("${tray[@]}" --method com.canonical.dbusmenu.GetLayout 0 -- -1 '[]' |
    grep -oE "\([0-9]+, \{[^}]*'Quit Grace'" | grep -oE "^\([0-9]+" | tr -d '(')
  "${tray[@]}" --method com.canonical.dbusmenu.Event "$item" clicked '<int32 0>' 0 >/dev/null
}

say "A screen, and a desktop session"
packages update
packages install xvfb x11-utils dbus libglib2.0-bin procps
export DISPLAY=:77
Xvfb "$DISPLAY" -screen 0 1280x900x24 >"$work/screen.log" 2>&1 &
screen=$!
dbus-daemon --session --fork --print-address=1 --print-pid=1 >"$work/bus"
export DBUS_SESSION_BUS_ADDRESS=$(sed -n 1p "$work/bus")
trap 'kill $screen $(sed -n 2p "$work/bus") 2>/dev/null || true' EXIT
soon 20 xwininfo -root >/dev/null

say "The public Grace, in use"
packages install "$(node "$here/released.mjs" get "$work")"
was=$(dpkg-query -W -f '${Package} ${Version}\n' | grep -i '^grace')
echo "installed: $was"
made_up make /usr/bin/grace
start "${was% *}"
check "she quits from her tray menu" quit
check "nothing of her still runs" soon 20 running 0
made_up refuses
made_up remember /usr/bin/grace

say "The new one over it"
packages install "$new"
grep -E "^(The following|  grace|Setting up grace|Removing grace)" "$work/apt.log" || true
name=$(dpkg-deb -f "$new" Package)
version=$(dpkg-deb -f "$new" Version)
check "only the new one is installed" \
  [ "$(dpkg-query -W -f '${db:Status-Abbrev}${Package} ${Version}\n' | grep -i '^ii *grace')" = "ii $name $version" ]
start "$name"
sleep 10
check "she stays running" running 1
check "and keeps her window" has_window
second=0
timeout 20 grace-app >>"$work/grace.log" 2>&1 || second=$?
check "a second start ends by itself (exit $second)" [ "$second" = 0 ]
check "and leaves one Grace, with her window" eval 'running 1 && has_window'
check "her command line works: $(grace --version)" [ "$(grace --version)" = "grace $version" ]
check "her hooks run the new one too" soon 20 cmp -s /usr/bin/grace "$HOME/.grace/bin/grace"
made_up same /usr/bin/grace
made_up refuses
check "she quits from her tray menu" quit
check "nothing of her still runs" soon 20 running 0

say "When other programs use up the folders a computer watches"
could_not_check() { grep "^Grace's tray says" "$work/grace.log" | tail -1 | grep -q "couldn't check"; }
could_check() { ! could_not_check; }
room=$(sysctl -n fs.inotify.max_user_watches)
# It calls itself done even where it may not change this, as in a container.
as_root sysctl -q fs.inotify.max_user_watches=0 2>/dev/null || true
if [ "$(sysctl -n fs.inotify.max_user_watches)" = 0 ]; then
  start "$name"
  check "her tray says she couldn't check" soon 10 could_not_check
  as_root sysctl -q fs.inotify.max_user_watches="$room"
  check "and within a minute after there's room, she could" soon 75 could_check
  check "she quits from her tray menu" quit
  check "nothing of her still runs" soon 20 running 0
else
  echo "Not tried: this computer's limit can't be changed from here."
fi

say "When her window can't open"
told() { [ "$(grep -c "^Grace notified: Grace couldn't open her window" "$work/grace.log")" = "$1" ]; }
# No place for what it keeps.
XDG_DATA_HOME=/dev/null launch "$name"
check "she says so" soon 20 told 1
launch "$name"
check "and says it again when she's opened again" soon 20 told 2
check "she quits from her tray menu" quit
check "nothing of her still runs" soon 20 running 0

say "The system's own updates"
as_root apt-get -s dist-upgrade >"$work/upgrade" || true
check "they don't replace her with another program" eval '! grep -iE "^(Inst|Remv) grace" "$work/upgrade"'

say "Taking her off"
dpkg -L "$name" | while read -r path; do [ -d "$path" ] || echo "$path"; done >"$work/files"
packages remove "$name"
check "her $(wc -l <"$work/files") files are gone" eval '! xargs -d "\n" ls -d <"$work/files" 2>/dev/null'
check "her data stays" [ -s "$HOME/.grace/grace.db" ]
# Nothing takes her hooks out here. They run the copy in her data.
made_up refuses
echo "Left behind:"
find "$HOME" -maxdepth 4 \( -path "$HOME/.grace" -o -name "*app.grace.desktop*" -o -name "grace-app*" \) 2>/dev/null | sed "s/^/      /"

if [ $wrong != 0 ]; then
  say "What Grace wrote"
  tail -40 "$work/grace.log"
fi
exit $wrong
