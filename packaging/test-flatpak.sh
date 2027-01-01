#!/bin/bash
# Installs, looks at, starts and removes the Flatpak. Needs flatpak, dbus-run-session, git, xvfb-run and the portal with GTK's part, which answers only with a
# screen; the app itself needs none.
#
#   packaging/test-flatpak.sh <folder>/packages
#
# It installs for this user, whose Asya for Git it would replace: only on a machine that is thrown away, with ASYA_FOR_GIT_THROWAWAY_MACHINE=yes.
set -euo pipefail

[[ ${ASYA_FOR_GIT_THROWAWAY_MACHINE:-} == yes ]] || { echo "error: see the top of $0" >&2; exit 2; }
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-$(mktemp -d)}
# Flatpak's service for the host is started by the bus, with the folder above.
if [[ ${ASYA_FOR_GIT_TEST_BUS:-} != yes ]]; then ASYA_FOR_GIT_TEST_BUS=yes exec xvfb-run -a dbus-run-session -- "$0" "$@"; fi
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=packaging/version.sh
source "$here/version.sh"
packages=$(cd "${1:?usage: $0 <folder with the package>}" && pwd)
id=io.github.dogusp.asya-for-git
say() { printf '\n== %s\n' "$*"; }
fail() { echo "error: $*" >&2; exit 1; }
inside() { flatpak run --user --command="$1" "$id" "${@:2}"; }
data=$HOME/.var/app/$id
[[ ! -e $data ]] || fail "Asya for Git is here already"

say "installs"
(cd "$packages" && sha256sum --check SHA256SUMS)
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user --noninteractive "$packages"/*.flatpak
place=$(flatpak info --user --show-location "$id")
[[ $(cat "$place/files/share/asya-for-git/package") == flatpak ]] || fail "it does not know which package it is"
for file in asya-for-git Ubuntu-Sans SOURCES rust-libraries; do
  test -s "$place/files/share/licenses/$id/$file.txt" || fail "no licence $file"
done
desktop=$place/export/share/applications/$id.desktop
grep -q '^Exec=.*flatpak run .*asya-for-git.* @@u %u @@$' "$desktop" || fail "the desktop file"
grep -qx 'MimeType=x-scheme-handler/asya-for-git;' "$desktop" || fail "our addresses"

say "has the permissions of the manifest and no other"
# In one line each, whatever their order. What is KDE's comes from the runtime, for every app that uses it.
permissions() {
  while IFS='=' read -r name values; do
    case $name in
      '['*) section=$name ;;
      ?*) tr ';' '\n' <<< "$values" | sed "/^$/d; s/^/$section $name /" ;;
    esac
  done | grep -v -e kdeglobals -e ' com\.canonical\.AppMenu\.Registrar ' -e ' org\.kde\.kconfig\.notify ' -e ' org\.kde\.KGlobalSettings ' | LC_ALL=C sort
}
flatpak info --user --show-permissions "$id" | permissions | tee "$XDG_RUNTIME_DIR/permissions"
diff "$here/flatpak/permissions.txt" "$XDG_RUNTIME_DIR/permissions" || fail "other permissions than in the manifest"

say "the programs answer, and every library is there"
[[ $(inside asya-for-git --version) == "Asya for Git $VERSION" ]] || fail "--version of the app"
missing=$(inside ldd /app/bin/asya-for-git | grep 'not found' || true)
[[ -z $missing ]] || fail "$missing"

say "the helper runs at the host, where Git starts it"
# shellcheck disable=SC2016 # for the shell in the sandbox
helper=$(inside sh -c 'sed -n "s/^app-path=//p" /.flatpak-info')/bin/asya-for-git-helper
[[ -x $helper ]] || fail "it is not at $helper"
[[ $(inside flatpak-spawn --host "$helper" --version) == "Asya for Git helper $VERSION" ]] || fail "--version of the helper"

say "Git at the host sees the same files, and its environment goes through a descriptor"
trial=$(mktemp -d)
git init -q "$trial"
# shellcheck disable=SC2016 # for the shell in the sandbox
answer=$(inside sh -c 'printf "GIT_TRIAL=seen\0" > "$1/env"; exec 3< "$1/env"; exec flatpak-spawn --host --watch-bus --env-fd=3 --directory="$1" git -c "alias.trial=!echo \$GIT_TRIAL" trial' sh "$trial")
[[ $answer == seen ]] || fail "Git at the host: $answer"

say "starts and closes"
# As every desktop brings it along: who answers for its settings.
config=${XDG_CONFIG_HOME:-$HOME/.config}
mkdir -p "$config/xdg-desktop-portal"
printf '[preferred]\ndefault=gtk\n' > "$config/xdg-desktop-portal/portals.conf"
log=$data/.local/state/asya-for-git/logs/asya-for-git.log
flatpak run --user --env=QT_QPA_PLATFORM=offscreen --env=QT_FORCE_STDERR_LOGGING=1 "$id" 2> "$XDG_RUNTIME_DIR/complaints" &
app=$!
stop() { cat "$XDG_RUNTIME_DIR/complaints" "$log" >&2 || true; flatpak kill "$id" || true; fail "$1"; }
seconds=0
until grep -q 'Qt runs' "$log" 2> /dev/null; do
  ((seconds++ < 60)) || stop "it did not get ready"
  kill -0 "$app" 2> /dev/null || stop "it ended by itself"
  sleep 1
done
sleep 3
kill -0 "$app" 2> /dev/null || stop "it ended by itself"
pkill -TERM -x asya-for-git
status=0
wait "$app" || status=$?
[[ $status == 0 ]] || stop "it ended with $status"
grep -q 'ended' "$log" || stop "it did not close in order"
grep -q 'no session bus' "$log" && stop "it does not reach the session bus: no keyring, no notifications"
[[ ! -s $XDG_RUNTIME_DIR/complaints ]] || stop "Qt complains"

say "is removed, and settings and repositories stay"
flatpak uninstall --user --noninteractive "$id"
[[ -e $log && -e $trial/.git/HEAD ]] || fail "it took something of the user's along"
rm -rf "${data:?}" "${trial:?}"
echo "done"
