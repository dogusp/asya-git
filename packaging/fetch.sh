#!/bin/bash
# Fetches every file of lists in packaging/pins, `<SHA-256> <address> <file>` a line, and checks each one. A file that is there and right is kept.
#
#   packaging/fetch.sh <folder> <list>...       fetch.sh /tmp/qt qt-macos qt-sources
#
# Also for Git's bash on Windows and for the bash 3.2 of macOS.
set -euo pipefail

pins=$(cd "$(dirname "$0")/pins" && pwd)
mkdir -p "${1:?usage: $0 <folder> <list>...}"
cd "$1"
shift

checksum() {
  if command -v sha256sum > /dev/null; then sha256sum < "$1"; else shasum -a 256 < "$1"; fi | cut -d ' ' -f 1
}

for list in "$@"; do
  while read -r wanted address file; do
    if [[ -z $wanted || $wanted == '#'* ]]; then continue; fi
    if [[ -f $file && $(checksum "$file") == "$wanted" ]]; then continue; fi
    # Under another name until it is known to be right. A name without a folder: curl may be a program of Windows', which can't read our paths.
    curl --proto '=https' --proto-redir '=https' --tlsv1.2 --retry 5 -fsSL -o "$file.part" "$address"
    seen=$(checksum "$file.part")
    if [[ $seen != "$wanted" ]]; then
      echo "error: $address has another checksum: $seen" >&2
      exit 1
    fi
    mv "$file.part" "$file"
  done < <(tr -d '\r' < "$pins/$list.txt")
done
