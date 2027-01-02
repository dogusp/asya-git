#!/bin/bash
# Starts an installed Asya for Git on the real desktop of Windows or macOS and closes it as the system does. The counterpart of start.sh, for the two
# systems whose folders can't be somewhere else. Fails when it does not get ready, when Qt complains, or when it does not close by itself.
#
#   start-installed.sh <program> <folder for what is kept>
set -euo pipefail

program=$1 kept=$2
[[ ${ASYA_FOR_GIT_THROWAWAY_MACHINE:-} == yes ]] || { echo "error: only on a machine that is thrown away" >&2; exit 2; }
if [[ $OSTYPE == darwin* ]]; then
  log=$HOME/Library/Logs/asya-for-git/asya-for-git.log
else
  log=$(cygpath -u "$LOCALAPPDATA")/asya-for-git/logs/asya-for-git.log
fi
# Only what this start writes is looked at.
rm -f "$log"
QT_FORCE_STDERR_LOGGING=1 "$program" 2> "$kept/complaints.log" &
app=$!
fail() {
  cat "$kept/complaints.log" "$log" >&2 || true
  echo "error: $1" >&2
  kill -KILL "$app" 2> /dev/null || true
  exit 1
}
# Where it stands still, which its log can't say.
stuck() {
  if [[ $OSTYPE == darwin* ]]; then sample "$app" 2 -mayDie >&2 || true; fi
}
seconds=0
until grep -q 'Qt runs' "$log" 2> /dev/null; do
  ((seconds++ < 120)) || { stuck; fail "it did not get ready"; }
  kill -0 "$app" 2> /dev/null || fail "it ended by itself"
  sleep 1
done
# The window is made after that line; if it can't be, the program ends.
sleep 5
kill -0 "$app" 2> /dev/null || fail "it ended by itself"
if [[ $OSTYPE == darwin* ]]; then
  screencapture -x "$kept/start.png" || true
  kill -TERM "$app"
else
  # Without /f it asks the window to close.
  MSYS2_ARG_CONV_EXCL='*' taskkill.exe /im asya-for-git.exe
fi
status=0
wait "$app" || status=$?
[[ $status == 0 ]] || fail "it ended with $status"
grep -q 'ended' "$log" || fail "it did not close in order"
[[ ! -s $kept/complaints.log ]] || fail "Qt complains"
