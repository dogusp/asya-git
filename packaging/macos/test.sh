#!/bin/bash
# Installs, looks at, starts, replaces and removes Asya for Git on a Mac.
#
#   packaging/macos/test.sh <folder of build.sh pack> <folder for logs>
#
# It uses the user's own folders, so it runs only on a machine that is thrown away afterwards, with ASYA_FOR_GIT_THROWAWAY_MACHINE=yes. It refuses one
# where Asya for Git is already. macOS asks about a downloaded program because the browser marks it; nothing marks it here, so that question is not
# part of this test. macOS has bash 3.2.
set -euo pipefail

[[ ${ASYA_FOR_GIT_THROWAWAY_MACHINE:-} == yes ]] || { echo "error: see the top of $0" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=packaging/version.sh
source "$here/../version.sh"
packages=$(cd "$1" && pwd)
mkdir -p "$2"
kept=$(cd "$2" && pwd)
app='/Applications/Asya for Git.app'
contents=$app/Contents
data="$HOME/Library/Application Support/asya-for-git"
image=$(echo "$packages"/asya-for-git-*-universal.dmg)
say() { printf '\n== %s\n' "$*"; }
fail() { echo "error: $*" >&2; exit 1; }
# As Finder does it: the old app goes whole, and the new one comes in its place.
put() {
  local mount
  mount=$(mktemp -d)
  hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$image"
  [[ $(readlink "$mount/Applications") == /Applications ]] || fail "the image has no way to Applications"
  rm -rf "$app"
  ditto "$mount/Asya for Git.app" "$app"
  hdiutil detach "$mount"
  codesign --verify --deep --strict --verbose=2 "$app"
}

[[ ! -e $data && ! -e $app ]] || fail "Asya for Git is here already"
(cd "$packages" && shasum -a 256 --check SHA256SUMS)

say "installs"
put
plist() { plutil -extract "$1" raw -o - "$contents/Info.plist"; }
[[ $(plist CFBundleIdentifier) == io.github.dogusp.asya-for-git && $(plist CFBundleVersion) == "$VERSION" ]] || fail "Info.plist"
[[ $(plist CFBundleURLTypes.0.CFBundleURLSchemes.0) == asya-for-git ]] || fail "our addresses"
[[ $(cat "$contents/Resources/package.txt") == macos ]] || fail "it does not know which package it is"
# What a user is told of it. Without a paid certificate the right answer is "rejected".
spctl --assess --type execute --verbose "$app" 2>&1 | tee "$kept/gatekeeper.txt" || true
# Each program is in the hardened runtime, as Apple asks.
for program in MacOS/asya-for-git MacOS/asya-for-git-helper Resources/git/bin/git Resources/git/libexec/git-core/git-lfs; do
  grep -q 'flags=.*runtime' <<<"$(codesign --display --verbose=2 "$contents/$program" 2>&1)" || fail "$program is not in the hardened runtime"
done

# Nothing of the machine that built it.
unset QT QMAKE
say "the programs answer"
[[ $("$contents/MacOS/asya-for-git" --version) == "Asya for Git $VERSION" ]] || fail "--version of the app"
[[ $("$contents/MacOS/asya-for-git-helper" --version) == "Asya for Git helper $VERSION" ]] || fail "--version of the helper"

say "the command for the terminal"
# Linked as the app does it, into a folder whose name has a space, and through a second link as some have their folders.
commands="$kept/the commands"
mkdir -p "$commands"
ln -s "$contents/Resources/bin/asya-for-git" "$commands/asya-for-git"
ln -s "$commands" "$kept/linked"
command=$kept/linked/asya-for-git
[[ $("$command" --version) == "Asya for Git $VERSION" ]] || fail "--version through the link"
refuses() {
  local code=0
  "$command" "${@:2}" 2> "$kept/refused.txt" || code=$?
  [[ $code == "$1" && -s $kept/refused.txt ]] || fail "the command ended with $code: ${*:2}"
}
refuses 2 --help
refuses 2 one two
refuses 2 ''
refuses 1 "$kept/not there"
cp "$contents/Resources/bin/asya-for-git" "$kept/alone"
if "$kept/alone" 2> /dev/null; then fail "it runs outside of the app"; fi

say "its Git works as the app starts it, with Git LFS, over https and with a hook"
own=$contents/Resources/git
trial=$kept/trial
git() {
  GIT_EXEC_PATH=$own/libexec/git-core GIT_TEMPLATE_DIR=$own/share/git-core/templates GIT_CONFIG_SYSTEM=$own/etc/gitconfig GIT_CONFIG_GLOBAL=/dev/null \
    "$own/bin/git" "$@"
}
git --version
git lfs version
git config --system --get filter.lfs.process
git init -q "$trial"
(
  cd "$trial"
  printf '#!/bin/sh\necho ran > hook.txt\n' > .git/hooks/pre-commit
  chmod +x .git/hooks/pre-commit
  echo one > one.txt
  git add one.txt
  git -c user.name=Test -c user.email=test@example.org commit -q -m one
  [[ $(cat hook.txt) == ran ]]
) || fail "its Git does not work"
git ls-remote --exit-code https://github.com/git/git.git refs/heads/master
# The helper for the keychain says nothing when nothing is stored, and never fails.
printf 'protocol=https\nhost=nothing.invalid\n\n' | git credential-osxkeychain get

say "starts and closes"
"$here/../tests/start-installed.sh" "$contents/MacOS/asya-for-git" "$kept"
window() {
  local what
  # What plutil has to say comes on the standard output too.
  for what in width height corner.0 corner.1; do plutil -extract "window.$what" raw -o - "$data/state/state.json" || return 1; done | tr '\n' ' '
}
place=$(window) || fail "where the window was is not in state.json: $place"
echo "the window: $place"

comes() {
  local count
  for ((count = 0; count < 60; count++)); do
    if pgrep -x asya-for-git > /dev/null; then return; fi
    sleep 1
  done
  fail "$1"
}
closes() {
  local count
  sleep 5
  pkill -x asya-for-git
  for ((count = 0; count < 30; count++)); do
    if ! pgrep -x asya-for-git > /dev/null; then return; fi
    sleep 1
  done
  fail "it does not close"
}
say "is started for one of our addresses"
open 'asya-for-git://test'
comes "macOS does not know whose addresses they are"
closes

say "is started from a terminal, which has its prompt back, and opens what it was given"
# What `open` starts goes on by itself: the line after it is the prompt.
(cd "$kept" && "$command" trial)
comes "the command starts nothing"
knows() {
  local count
  for ((count = 0; count < 30; count++)); do
    if grep -qF "$1" "$data/state/state.json"; then return; fi
    sleep 1
  done
  fail "the repository is not in the list"
}
knows "$(cd "$trial" && pwd -P)"
# The one that runs hears the second, which ends.
"$command" 'https://example.org/lamp.git'
sleep 5
[[ $(pgrep -x asya-for-git | wc -l) -eq 1 ]] || fail "the second one did not hand over"
closes

say "is replaced and removed: settings and repositories stay"
mkdir -p "$data"
echo mine > "$data/mine.txt"
put
"$here/../tests/start-installed.sh" "$contents/MacOS/asya-for-git" "$kept"
now=$(window) || fail "where the window was is not in state.json: $now"
read -r _ height corner <<< "$place"
read -r _ height_now corner_now <<< "$now"
# On a small screen the Dock leaves less than the 660 the window needs, and how much changes when the Dock gets another icon.
[[ $corner_now == "$corner" && ( $now == "$place" || $height -lt 660 && $height_now -le 660 ) ]] || fail "its window was at $place and is now at $now"
rm -rf "$app"
[[ $(cat "$data/mine.txt") == mine && -e $trial/.git/HEAD ]] || fail "it took something of the user's along"
echo "done"
