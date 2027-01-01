#!/bin/bash
# Makes the folder with the Git that comes with Asya for Git on Windows and macOS: Git and Git LFS, from the files of pins/git-*.txt.
#
#   packaging/git.sh windows|macos <folder for downloads> <folder to make>
#
# Where it stands in a package, and what the app tells it, is in packaging/README.md, "The Git we ship". macOS has bash 3.2.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
system=${1:?usage: $0 windows|macos <downloads> <folder>} downloads=${2:?} out=${3:?}
[[ ! -e $out ]] || { echo "error: $out exists already" >&2; exit 1; }
"$here/fetch.sh" "$downloads" "git-$system"
downloads=$(cd "$downloads" && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The tar of Windows itself reads .zip too; not every bash for Windows has an unzip.
unpack() { "$(cygpath "$SYSTEMROOT")/System32/tar.exe" -xf "$(cygpath -w "$1")" -C "$(cygpath -w "$2")"; }

windows() {
  # Unpacked whole and left as it is: its own starter, cmd\git.exe, finds everything from its place.
  unpack "$downloads/mingit.zip" "$out"
  # On the path of whatever Git starts. MinGit's settings have the filter of Git LFS already.
  unpack "$downloads/git-lfs.zip" "$work"
  cp "$work"/*/git-lfs.exe "$out/ucrt64/bin/"
  grep -q '^\[filter "lfs"\]' "$out/etc/gitconfig"
}

macos() {
  local arch name file
  for arch in arm64 x86_64; do
    mkdir "$work/$arch"
    tar -xzf "$downloads/$arch.tar.gz" -C "$work/$arch"
    # Git's own parts have these names. All else there is Git Credential Manager with its .NET, twice the size of Git: Asya for Git signs in itself,
    # and one that the user has installed is found by the user's own settings.
    for file in "$work/$arch"/libexec/git-core/*; do
      name=$(basename "$file")
      case $name in
        git-credential-manager*) rm -rf "$file" ;;
        git | git-* | scalar | mergetools) ;;
        *) rm -rf "$file" ;;
      esac
    done
  done
  # `-R` keeps the links: most of Git's names are links to one program.
  cp -R "$work/arm64/." "$out/"
  # One program for both kinds of Mac; everything else has to be the same in both.
  while IFS= read -r name; do
    if cmp -s "$work/arm64/$name" "$work/x86_64/$name"; then continue; fi
    grep -q 'Mach-O 64-bit' <<<"$(file "$work/arm64/$name")" || { echo "error: $name differs between the two kinds of Mac" >&2; exit 1; }
    lipo -create "$work/arm64/$name" "$work/x86_64/$name" -output "$out/$name"
  done < <(cd "$work/arm64" && find . -type f)
  diff <(cd "$work/arm64" && find . | sort) <(cd "$work/x86_64" && find . | sort)
  cat "$here/macos/gitconfig" >> "$out/etc/gitconfig"
  install -m 755 "$here/macos/git-credential-osxkeychain" "$out/libexec/git-core/"
}

case $system in
  windows | macos) "$system" ;;
  *) echo "usage: $0 windows|macos <downloads> <folder>" >&2; exit 2 ;;
esac
