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
python=$(command -v "${PYTHON:-python}")
# The user's PATH in the registry, past the console and its code page, with the names of variables in it:
#   show            its type and text, `REG_EXPAND_SZ %USERPROFILE%\x`; nothing when there is none
#   put <as shown>  nothing takes it out. REG_BINARY has its text as bytes
#   keep <file>     for `restore <file>`, whatever it is
path_of_user() {
  "$python" -I - "$@" <<'PYTHON'
import ast, sys, winreg
TYPES = {number: name for name, number in vars(winreg).items() if name in ("REG_SZ", "REG_EXPAND_SZ", "REG_BINARY")}

def read(key):
    try:
        return winreg.QueryValueEx(key, "Path")
    except FileNotFoundError:
        return None

def write(key, value):
    if value is not None:
        winreg.SetValueEx(key, "Path", 0, value[1], value[0])
    elif read(key) is not None:
        winreg.DeleteValue(key, "Path")

with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Environment", 0, winreg.KEY_QUERY_VALUE | winreg.KEY_SET_VALUE) as key:
    match sys.argv[1:]:
        case ["show"]:
            if (found := read(key)) is not None:
                text = found[0].decode() if isinstance(found[0], bytes) else str(found[0])
                sys.stdout.buffer.write(f"{TYPES.get(found[1], found[1])} {text}".encode())
        case ["put", ""]:
            write(key, None)
        case ["put", shown]:
            name, _, text = shown.partition(" ")
            write(key, (text.encode() if name == "REG_BINARY" else text, getattr(winreg, name)))
        case ["keep", file]:
            with open(file, "w", encoding="ascii") as kept:
                kept.write(ascii(read(key)))
        case ["restore", file]:
            with open(file, encoding="ascii") as kept:
                write(key, ast.literal_eval(kept.read()))
        case _:
            sys.exit(2)
PYTHON
}
letters() { printf '%*s' "$1" '' | tr ' ' x; }
# Where the installer writes down that it added the folder.
forget_the_path() { reg.exe delete 'HKCU\Software\asya-for-git' /v FolderInPath /f > /dev/null; }

[[ ! -e $data && ! -e $place ]] || fail "Asya for Git is here already"
machine_path=$(cygpath -w "$kept/path-of-this-machine.txt")
path_of_user keep "$machine_path"
trap 'path_of_user restore "$machine_path"' EXIT
# One with a variable and a space, as people have them.
path_of_user put 'REG_EXPAND_SZ %USERPROFILE%\x;C:\a b;C:\c'
before=$(path_of_user show)
[[ $before == 'REG_EXPAND_SZ %USERPROFILE%\x;C:\a b;C:\c' ]] || fail "the PATH for this test was not written: $before"
bin=$(cygpath -w "$place/bin")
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
[[ $(path_of_user show) == "$before;$bin" ]] || fail "the PATH of this user is now: $(path_of_user show)"

# Nothing of the machine that built it: no Qt and no Git.
system=$(cygpath -u "$SYSTEMROOT")
unset QT QMAKE
export PATH=/usr/bin:$system/System32:$system:$system/System32/WindowsPowerShell/v1.0

say "the programs answer"
[[ $("$place/asya-for-git.exe" --version | tr -d '\r') == "Asya for Git $VERSION" ]] || fail "--version of the app"
[[ $("$place/asya-for-git-helper.exe" --version | tr -d '\r') == "Asya for Git helper $VERSION" ]] || fail "--version of the helper"
# The window belongs to no console (2), and neither does the helper, or a black window would flash up at each question of Git's. The command belongs to
# the one it is typed in (3).
for program in asya-for-git:2 asya-for-git-helper:2 bin/asya-for-git:3; do
  "$python" -I - "$(cygpath -w "$place/${program%:*}.exe")" "${program#*:}" <<'PYTHON' || fail "${program%:*} is of the wrong kind"
import struct, sys
content = open(sys.argv[1], "rb").read(4096)
head = struct.unpack_from("<I", content, 0x3C)[0]
sys.exit(struct.unpack_from("<H", content, head + 24 + 68)[0] != int(sys.argv[2]))
PYTHON
done
[[ $(find "$place/bin" -type f | wc -l) == 1 ]] || fail "there is more than the command in the PATH"
# It lies there alone and is started in folders of strangers, so every library that it names has to be one of Windows' own, and is looked for in System32
# only (0x800, LOAD_LIBRARY_SEARCH_SYSTEM32). Microsoft's runtime is in System32 of this machine, but not of every one.
"$python" -I - "$(cygpath -w "$place/bin/asya-for-git.exe")" <<'PYTHON' || fail "the command could load a library of a stranger"
import re, struct, sys
content = open(sys.argv[1], "rb").read()
head = struct.unpack_from("<I", content, 0x3C)[0]
count, size = struct.unpack_from("<H", content, head + 6)[0], struct.unpack_from("<H", content, head + 20)[0]
assert struct.unpack_from("<H", content, head + 24)[0] == 0x20B, "not a program for 64 bits"
sections = [struct.unpack_from("<IIII", content, head + 24 + size + 40 * number + 8) for number in range(count)]

def at(address):
    for length, begin, in_file, offset in sections:
        if begin <= address < begin + max(length, in_file):
            return address - begin + offset
    sys.exit(f"nothing is at {address:#x}")

def table(number):
    return struct.unpack_from("<II", content, head + 24 + 112 + 8 * number)

def names(number, step, field):
    place = table(number)[0]
    if place == 0:
        return
    place = at(place)
    while (name := struct.unpack_from("<I", content, place + field)[0]) != 0:
        begin = at(name)
        yield content[begin:content.index(b"\0", begin)].decode("ascii").lower()
        place += step

# Those that are loaded at once, and those that are loaded when they are needed.
libraries = [*names(1, 20, 12), *names(13, 32, 4)]
print("it loads:", *libraries)
strange = [name for name in libraries if re.match(r"vcruntime|msvcp|concrt|ucrtbase|api-ms-win-crt", name)]
flags = struct.unpack_from("<H", content, at(table(10)[0]) + 78)[0]
if strange or not libraries or flags != 0x800:
    sys.exit(f"strange: {strange}, where it looks: {flags:#x}")
PYTHON

say "the command for the terminal"
command=$place/bin/asya-for-git.exe
[[ $("$command" --version | tr -d '\r') == "Asya for Git $VERSION" ]] || fail "--version of the command"
# As it is typed in both of Windows' terminals, with the PATH that a new one has.
typed=$(PATH=$place/bin:$PATH cmd.exe /d /c 'asya-for-git --version' | tr -d '\r')
[[ $typed == "Asya for Git $VERSION" ]] || fail "cmd.exe does not find it: $typed"
typed=$(PATH=$place/bin:$PATH powershell.exe -NoProfile -NonInteractive -Command 'asya-for-git --version' | tr -d '\r')
[[ $typed == "Asya for Git $VERSION" ]] || fail "PowerShell does not find it: $typed"
refuses() {
  local code=0
  "$command" "${@:2}" 2> "$kept/refused.txt" || code=$?
  [[ $code == "$1" && -s $kept/refused.txt ]] || fail "the command ended with $code: ${*:2}"
}
refuses 2 --help
refuses 2 one two
refuses 1 'C:\not there'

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

say "a terminal has its prompt back, and the app opens what it was given"
runs() { tasklist.exe /fi "imagename eq asya-for-git.exe" /nh | grep -c '^asya-for-git.exe' || true; }
[[ $(runs) == 0 ]] || fail "one still runs"
# Somebody reads what it says, as `$x = asya-for-git .` and `| more` do. That ends only when nobody holds the other end any more, so the app must not have it.
# The limit is around the reading: the command itself ends at once either way.
# shellcheck disable=SC2016 # the inner shell reads these
silent() { timeout 20 bash -c 'said=$("$0" "$1" 2>&1) && [[ -z $said ]]' "$command" "$1"; }
(cd "$kept" && silent trial) || fail "the prompt does not come back, or the command said something"
for ((count = 0; count < 60; count++)); do
  if grep -q '[\\/]trial"' "$data/state/state.json" 2> /dev/null; then break; fi
  sleep 1
done
grep -q '[\\/]trial"' "$data/state/state.json" || fail "the repository is not in the list"
[[ $(runs) == 1 ]] || fail "the app did not stay, or the command did"
# The letters that are something else in a shell or on a command line, and a backslash at the end, where it stands before a quote.
odd="$kept/a b & 100% (x)"
"$git" init -q "$(cygpath -w "$odd")"
silent "$(cygpath -w "$odd")\\" || fail "the prompt does not come back after the second one"
for ((count = 0; count < 60; count++)); do
  if grep -qF 'a b & 100% (x)"' "$data/state/state.json"; then break; fi
  sleep 1
done
grep -qF 'a b & 100% (x)"' "$data/state/state.json" || fail "a word did not arrive as it was typed"
taskkill.exe /im asya-for-git.exe
for ((count = 0; count < 30; count++)); do
  if [[ $(runs) == 0 ]]; then break; fi
  sleep 1
done
[[ $(runs) == 0 ]] || fail "it does not close"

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
[[ $(path_of_user show) == "$before;$bin" ]] || fail "after an update the PATH of this user is: $(path_of_user show)"
[[ $(cat "$data/mine.txt") == mine && $(cat "$place/theirs.txt") == theirs && $(cat "$local/Programs/outside.txt") == theirs ]] || fail "a file of the user's is gone"
rm "${local:?}/Programs/outside.txt" "${place:?}/theirs.txt"

say "an update does not put back what the user took out of the PATH"
path_of_user put "$before"
install third
[[ $(path_of_user show) == "$before" ]] || fail "it is there again: $(path_of_user show)"

say "an installation that was interrupted before the PATH is made good by the next one"
forget_the_path
install after-an-interrupted-one
[[ $(path_of_user show) == "$before;$bin" ]] || fail "it is not there: $(path_of_user show)"

say "a PATH that is no text, or would be too long, stays as it is"
# The second one is exactly one letter too long with our folder, and the third is too long already.
for number in 0 $((2047 - ${#bin})) 2100; do
  other='REG_BINARY abc'
  ((number == 0)) || other="REG_SZ C:\\$(letters $((number - 3)))"
  path_of_user put "$other"
  forget_the_path 2> /dev/null || true
  install "left-alone-$number"
  [[ $(path_of_user show) == "$other" ]] || fail "the PATH of $number letters is now: $(path_of_user show)"
  if reg.exe query 'HKCU\Software\asya-for-git' /v FolderInPath > /dev/null 2>&1; then fail "it is written down as added"; fi
done
grep -q 'too long' "$kept/install-left-alone-2100.log" || fail "the log does not say why"
# One letter less, and it fits.
fits="REG_SZ C:\\$(letters $((2046 - ${#bin} - 3)))"
path_of_user put "$fits"
install that-fits
[[ $(path_of_user show) == "$fits;$bin" ]] || fail "one that fits is now: $(path_of_user show)"

# In the middle, and as some write it.
path_of_user put "REG_EXPAND_SZ %USERPROFILE%\\x;$bin\\;C:\\a b;C:\\c"

say "is removed: settings, sign-ins and repositories stay"
cmdkey.exe "/generic:$id/test" /user:test /pass:test > /dev/null
[[ $(secrets) == 1 ]]
remove first
[[ $(path_of_user show) == "$before" ]] || fail "after the removal the PATH of this user is: $(path_of_user show)"
if registered asya-for-git; then fail "our key is left"; fi
[[ ! -e $place ]] || { find "$place" >&2; fail "this was left behind"; }
[[ $(cat "$data/mine.txt") == mine && $(secrets) == 1 && -e $trial/.git/HEAD ]] || fail "it took something of the user's along"
for key in 'Classes\asya-for-git' "Classes\\AppUserModelId\\$id"; do
  if registered "$key"; then fail "$key is left"; fi
done

say "every letter and the type of the PATH stay, and are there again after the removal"
number=0
for theirs in 'REG_SZ C:\a;C:\b;' 'REG_SZ C:\a;;C:\b' 'REG_EXPAND_SZ %USERPROFILE%\x;;'; do
  number=$((number + 1))
  path_of_user put "$theirs"
  install "letters-$number"
  wanted="$theirs;$bin"
  [[ $theirs != *';' ]] || wanted="$theirs$bin;"
  [[ $(path_of_user show) == "$wanted" ]] || fail "the PATH of this user is now: $(path_of_user show)"
  remove "letters-$number"
  [[ $(path_of_user show) == "$theirs" ]] || fail "after the removal the PATH of this user is: $(path_of_user show)"
done

say "is removed with settings and sign-ins, when that is asked for"
# This user has no PATH of their own.
path_of_user put ''
install second
[[ $(path_of_user show) == "REG_EXPAND_SZ $bin" ]] || fail "the PATH of this user is now: $(path_of_user show)"
remove all /REMOVEDATA
[[ -z $(path_of_user show) ]] || fail "this is left in the PATH: $(path_of_user show)"
[[ ! -e $place && ! -e $data && $(secrets) == 0 ]] || fail "something is left"
test -e "$trial/.git/HEAD"
echo "nothing is left but the repository"
