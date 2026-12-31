#!/bin/bash
# Fetches and unpacks Qt on Windows (in Git's bash) or a Mac. On Linux it comes with the distribution, or with packaging/linux/Containerfile.
#
#   packaging/qt.sh <folder>
#
# In a job on GitHub it also sets QT and QMAKE, by which app/build.rs finds it, and puts Qt's programs on the path.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "${1:?usage: $0 <folder>}"
folder=$(cd "$1" && pwd)
end='' place=$folder
case $(uname -s) in
  MINGW* | MSYS*) list=qt-windows end=.exe place=$(cygpath -m "$folder") ;;
  Darwin) list=qt-macos ;;
  *) echo "error: on Linux Qt comes from the distribution" >&2; exit 1 ;;
esac
"$here/fetch.sh" "$folder" "$list"
for archive in "$folder"/*.7z; do
  # The tar of macOS reads 7z and keeps the links inside of Qt's frameworks.
  if [[ -n $end ]]; then
    7z x -y -bso0 -bsp0 "-o$place" "$place/$(basename "$archive")"
  else
    tar -xf "$archive" -C "$folder"
  fi
  rm "$archive"
done
"$folder/bin/qmake$end" -query
if [[ -n ${GITHUB_ENV:-} ]]; then
  printf 'QT=%s\nQMAKE=%s\n' "$place" "$place/bin/qmake$end" >> "$GITHUB_ENV"
  echo "$place/bin" >> "$GITHUB_PATH"
fi
