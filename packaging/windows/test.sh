#!/bin/bash
# Installs, looks at, starts, updates and removes Asya for Git on Windows, in Git's bash.
#
#   packaging/windows/test.sh <folder of build.sh> <folder for logs>
#
# It uses the user's own folders, registry and Credential Manager and deletes what Asya for Git has there, so it runs only on a machine that is thrown
# away afterwards, with ASYA_FOR_GIT_THROWAWAY_MACHINE=yes. It refuses one where Asya for Git is already.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
[[ ${ASYA_FOR_GIT_THROWAWAY_MACHINE:-} == yes ]] || { echo "error: see the top of $0" >&2; exit 2; }
# shellcheck source=packaging/version.sh
source "$here/../version.sh"
packages=$(cd "$1" && pwd)
mkdir -p "$2"
kept=$(cd "$2" && pwd)
setup=$(echo "$packages"/asya-for-git-*-setup.exe)
id=io.github.dogusp.asya-for-git
local=$(cygpath -u "${LOCALAPPDATA:?}")
place=$local/Programs/asya-for-git data=$local/asya-for-git
export MSYS2_ARG_CONV_EXCL='*'
say() { printf '\n== %s\n' "$*"; }
fail() { echo "error: $*" >&2; exit 1; }
registered() { reg.exe query "HKCU\\Software\\$1" > /dev/null 2>&1; }
secrets() { cmdkey.exe /list | grep -c "$id/" || true; }
install() {
  "$setup" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART "/LOG=$(cygpath -w "$kept/install-$1.log")"
  [[ -x $place/asya-for-git.exe ]] || fail "it is not there"
}
# The uninstaller goes on in a copy of itself: it is over when that has deleted the one here, its last file.
remove() {
  "$place/unins000.exe" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART "/LOG=$(cygpath -w "$kept/remove-$1.log")" "${@:2}"
  for _ in $(seq 60); do
    [[ -e $place/unins000.exe ]] || break
    sleep 1
  done
  sleep 2
  [[ ! -e $place/unins000.exe ]] || fail "it is still there"
}

[[ ! -e $data && ! -e $place ]] || fail "Asya for Git is here already"
(cd "$packages" && tr -d '\r' < SHA256SUMS | sha256sum --check)

say "refuses a folder with other files"
elsewhere=$local/Programs/asya-for-git-test-elsewhere
mkdir -p "$elsewhere"
echo theirs > "$elsewhere/Qt6Core.dll"
if "$setup" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART "/DIR=$(cygpath -w "$elsewhere")" "/LOG=$(cygpath -w "$kept/refused.log")"; then
  fail "it was installed among other files"
fi
[[ $(cat "$elsewhere/Qt6Core.dll") == theirs && $(find "$elsewhere" -type f | wc -l) == 1 ]] || fail "other files were changed"
rm -r "${local:?}/Programs/asya-for-git-test-elsewhere"

say "installs, for this user"
install first
for key in 'Classes\asya-for-git\shell\open\command' "Classes\\AppUserModelId\\$id"; do
  registered "$key" || fail "no $key"
done
reg.exe query 'HKCU\Software\Classes\asya-for-git' /v 'URL Protocol'
reg.exe query 'HKCU\Software\Classes\asya-for-git\shell\open\command' /ve | grep -F '\asya-for-git.exe" "%1"' || fail "our addresses start something else"
test -s "$(cygpath -u "$APPDATA")/Microsoft/Windows/Start Menu/Programs/Asya for Git.lnk"
[[ $(cat "$place/package.txt") == windows ]] || fail "it does not know which package it is"

# Nothing of the machine that built it: no Qt and no Git.
python=$(command -v "${PYTHON:-python}")
system=$(cygpath -u "$SYSTEMROOT")
unset QT QMAKE
export PATH=/usr/bin:$system/System32:$system:$system/System32/WindowsPowerShell/v1.0

say "the programs answer"
[[ $("$place/asya-for-git.exe" --version | tr -d '\r') == "Asya for Git $VERSION" ]] || fail "--version of the app"
[[ $("$place/asya-for-git-helper.exe" --version | tr -d '\r') == "Asya for Git helper $VERSION" ]] || fail "--version of the helper"
# The window belongs to no console (2), and neither does the helper, or a black window would flash up at each question of Git's.
for program in asya-for-git asya-for-git-helper; do
  "$python" -I - "$(cygpath -w "$place/$program.exe")" <<'PYTHON' || fail "$program opens a console"
import struct, sys
content = open(sys.argv[1], "rb").read(4096)
head = struct.unpack_from("<I", content, 0x3C)[0]
sys.exit(struct.unpack_from("<H", content, head + 24 + 68)[0] != 2)
PYTHON
done

say "its Git works, with Git LFS, over https and through a shell"
git=$place/git/cmd/git.exe
trial=$kept/trial
"$git" --version
"$git" lfs version
"$git" init -q "$(cygpath -w "$trial")"
(
  cd "$trial"
  "$git" config user.name Test
  "$git" config user.email test@example.org
  # A hook needs the shell that comes with it.
  printf '#!/bin/sh\necho ran > hook.txt\n' > .git/hooks/pre-commit
  echo one > one.txt
  "$git" add one.txt
  "$git" commit -q -m one
  [[ $(cat hook.txt) == ran ]]
) || fail "its Git does not work"
"$git" ls-remote --exit-code https://github.com/git/git.git refs/heads/master

say "starts and closes"
"$here/../tests/start-installed.sh" "$place/asya-for-git.exe" "$kept"

say "touches nothing while the program runs and does not close"
echo old > "$place/asya-for-git-helper.exe"
"$place/asya-for-git.exe" &
running=$!
sleep 5
kill -0 "$running" || fail "it does not run"
if "$setup" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCLOSEAPPLICATIONS "/LOG=$(cygpath -w "$kept/running.log")"; then
  fail "it was installed over a program that runs"
fi
[[ $(cat "$place/asya-for-git-helper.exe") == old ]] || fail "a half of it was installed"
kill "$running"
wait "$running" || true

say "is installed over an older one: settings stay, and what only the old one had goes"
echo mine > "$data/mine.txt"
mkdir -p "$place/git/old"
echo old | tee "$place/git/old/one.dll" > "$place/old.dll"
echo theirs | tee "$local/Programs/outside.txt" > "$place/theirs.txt"
printf 'old.dll\r\ngit\\old\\one.dll\r\n..\\outside.txt\r\n' >> "$place/asya-for-git.files"
install again
[[ $("$place/asya-for-git-helper.exe" --version | tr -d '\r') == "Asya for Git helper $VERSION" ]] || fail "the helper is still the old one"
[[ ! -e $place/old.dll && ! -e $place/git/old ]] || fail "old files are left"
[[ $(cat "$data/mine.txt") == mine && $(cat "$place/theirs.txt") == theirs && $(cat "$local/Programs/outside.txt") == theirs ]] || fail "a file of the user's is gone"
rm "${local:?}/Programs/outside.txt" "${place:?}/theirs.txt"

say "is removed: settings, sign-ins and repositories stay"
cmdkey.exe "/generic:$id/test" /user:test /pass:test > /dev/null
[[ $(secrets) == 1 ]]
remove first
[[ ! -e $place ]] || { find "$place" >&2; fail "this was left behind"; }
[[ $(cat "$data/mine.txt") == mine && $(secrets) == 1 && -e $trial/.git/HEAD ]] || fail "it took something of the user's along"
for key in 'Classes\asya-for-git' "Classes\\AppUserModelId\\$id"; do
  if registered "$key"; then fail "$key is left"; fi
done

say "is removed with settings and sign-ins, when that is asked for"
install second
remove all /REMOVEDATA
[[ ! -e $place && ! -e $data && $(secrets) == 0 ]] || fail "something is left"
test -e "$trial/.git/HEAD"
echo "nothing is left but the repository"
