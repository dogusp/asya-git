#!/bin/sh
# Starts the program given, without a screen and without a session bus, and closes it as a session does. Fails when it does not get ready, when Qt
# complains, or when it does not close by itself. Its folders are new ones, so nobody's repositories or sign-ins are touched.
#
#   start.sh <program>
set -eu

HOME=$(mktemp -d)
complaints=$HOME/complaints log=$HOME/.local/state/asya-for-git/logs/asya-for-git.log
export HOME QT_QPA_PLATFORM=offscreen QT_FORCE_STDERR_LOGGING=1 DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/asya-for-git-test-bus
unset XDG_DATA_HOME XDG_CONFIG_HOME XDG_CACHE_HOME XDG_STATE_HOME XDG_RUNTIME_DIR
"$1" 2> "$complaints" &
app=$!
fail() {
    cat "$complaints" "$log" >&2 || true
    echo "error: $1" >&2
    kill -KILL "$app" 2> /dev/null || true
    exit 1
}
seconds=0
until grep -q 'Qt runs' "$log" 2> /dev/null; do
    [ "$seconds" -lt 60 ] || fail "it did not get ready"
    kill -0 "$app" 2> /dev/null || fail "it ended by itself"
    sleep 1
    seconds=$((seconds + 1))
done
# The window is made after that line; if it can't be, the program ends.
sleep 3
kill -0 "$app" 2> /dev/null || fail "it ended by itself"
# An AppImage that unpacks itself waits for the program; one that is mounted becomes it.
program=$app
if [ -n "${APPIMAGE_EXTRACT_AND_RUN:-}" ] && [ "${1%.AppImage}" != "$1" ]; then
    program=$(cut -d ' ' -f 1 "/proc/$app/task/$app/children")
fi
kill -TERM "$program"
status=0
wait "$app" || status=$?
[ "$status" -eq 0 ] || fail "it ended with $status"
grep -q 'ended' "$log" || fail "it did not close in order"
[ ! -s "$complaints" ] || fail "Qt complains"
rm -rf "$HOME"
