#!/bin/sh
# A stand-in for an AI's own command, such as `claude`. It answers what a test
# left beside it, and keeps what it was asked. It's a file of its own, linked
# to under the AI's name, because a program that was just written can't always
# be started at once.
if [ -f "$0.stubborn" ]; then trap '' TERM; fi
printf '%s\n' "$@" > "$0.args"
pwd > "$0.folder"
/bin/cat > "$0.asked"
if [ -f "$0.slow" ]; then
    /bin/sleep 4
    echo late > "$0.finished"
fi
if [ -f "$0.errors" ]; then /bin/cat "$0.errors" >&2; fi
if [ -f "$0.answer" ]; then /bin/cat "$0.answer"; fi
if [ -f "$0.fails" ]; then exit 1; fi
exit 0
