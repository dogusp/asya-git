#!/usr/bin/env bash
# Stands in for flatpak-spawn: starts the command in a group of its own with the variables of the "session" beside it.
here=${0%/*}
printf '%s\n' "$@" '---' >>"$here/arguments"
echo $$ >"$here/spawn"
[ ! -e "$here/refuses" ] || { echo 'Portal call failed: nobody is there' >&2; exit 1; }
taken=() folder=
while :; do
    case $1 in
        --host | --watch-bus | --forward-fd=9) ;;
        --env-fd=8) handed=1 ;;
        --unset-env=*) taken+=("${1#*=}") ;;
        --directory=*) folder=${1#*=} ;;
        *) break ;;
    esac
    shift
done
for name in $(compgen -e); do unset "$name"; done
. "$here/session"
for name in "${taken[@]}"; do unset "$name"; done
if [ -n "$handed" ]; then
    : >"$here/variables"
    while IFS= read -r -d '' variable; do
        printf '%s\n' "$variable" >>"$here/variables"
        export "$variable"
    done <&8
    exec 8<&-
fi
cd "$folder" || exit 1
set -m
"$@" &
group=$!
exec 9>&-
trap 'echo INT >>"$here/signals"; kill -s INT -- "-$group"' INT
trap 'echo TERM >>"$here/signals"; kill -s TERM "$group"' TERM
while :; do
    wait "$group"
    code=$?
    kill -s 0 "$group" 2>/dev/null || exit "$code"
done
