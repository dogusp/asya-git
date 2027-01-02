#!/bin/bash
# Builds the installer for Windows, in Git's bash on a Windows with Visual Studio 2022's C++ tools, Python and Rust.
#
#   packaging/windows/build.sh <folder>
#
# <folder> must not exist. It receives asya-for-git-<version>-x86_64-setup.exe and SHA256SUMS. QT and QMAKE name Qt and its qmake.exe
# (packaging/qt.sh sets them on GitHub).
#
# windeployqt, Qt's own tool, finds the QML modules and plugins. It changes nothing in Qt's libraries here (--no-patchqt), so they keep the
# signature of the Qt Company; qt.conf tells them where they are. Nothing is signed by us, and nothing is published.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=packaging/version.sh
source "$here/../version.sh"
out=${1:?usage: $0 <folder>}
[[ ! -e $out ]] || { echo "error: $out exists already" >&2; exit 1; }
: "${QT:?}" "${QMAKE:?}"
for picture in ico png; do
  [[ -s $here/asya-for-git.$picture ]] || { echo "error: $here/asya-for-git.$picture is missing (packaging/README.md, The icon)" >&2; exit 1; }
done
mkdir -p "$out"
out=$(cd "$out" && pwd)
cd "$root"
# Windows has a sort and a find of its own.
export PATH=/usr/bin:$PATH
# Options that begin with one slash stay as they are.
export MSYS2_ARG_CONV_EXCL='*'
windows() { cygpath -w "$1"; }
qt=$(cygpath -u "$QT")
python=${PYTHON:-python}
work=$out/work bundle=$out/work/bundle
mkdir -p "$bundle" "$work/fetched"

echo "== the compiler of the installer"
# What takes a minute comes first, and the rest takes half an hour.
"$here/../fetch.sh" "$work/fetched" inno qt-sources
# For this user and "portable", its own word for: the files, and nothing in the registry or the Start menu.
timeout 300 "$work/fetched/get-inno.exe" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /PORTABLE=1 \
  "/DIR=$(windows "$work/inno")" "/LOG=$(windows "$work/inno.log")" || { cat "$work/inno.log" >&2; exit 1; }
[[ -s $work/inno/ISCC.exe ]] || { cat "$work/inno.log" >&2; echo "error: no compiler came" >&2; exit 1; }

echo "== Git"
"$here/../git.sh" windows "$work/git" "$bundle/git"

echo "== licences"
licences() { "$python" -I "$(windows "$here/../licences.py")" "$@"; }
licences ours "$(windows "$bundle/licences")"
licences crates "$(windows "$bundle/licences")" x86_64-pc-windows-msvc
licences qt "$(windows "$qt")" "$(windows "$work/fetched")" "$(windows "$bundle/licences/qt")"
licences git windows "$(windows "$work/git")" "$(windows "$bundle/licences")"

echo "== the programs"
programs=$(cygpath -u 'C:\Program Files (x86)')
kits=("$programs/Windows Kits/10/bin/"10.*/x64/rc.exe)
rc=${kits[${#kits[@]} - 1]}
[[ -x $rc ]] || { echo "error: there is no rc.exe of Windows' SDK" >&2; exit 1; }
printf '#define VERSION_NUMBERS %s\n#define VERSION_TEXT "%s"\n' "${VERSION//./,},0" "$LABEL" > "$work/version.h"
(cd "$here" && "$rc" /nologo "/i$(windows "$work")" "/fo$(windows "$work/program.res")" program.rc)
# app/build.rs links it into the program.
ASYA_FOR_GIT_WINDOWS_RESOURCE=$(windows "$work/program.res")
export ASYA_FOR_GIT_WINDOWS_RESOURCE
# No path of this machine in them, and no time.
RUSTFLAGS="--remap-path-prefix=$(windows "$root")=. --remap-path-prefix=$(windows "${CARGO_HOME:-$HOME/.cargo}")=cargo -C link-arg=/Brepro"
export RUSTFLAGS
CARGO_TARGET_DIR=$(windows "$root/target")
export CARGO_TARGET_DIR
# Each by itself: what one of them needs is not switched on in the other.
cargo build --release --locked --package asya-for-git
cargo build --release --locked --package asya-for-git-helper
# The command for the terminal lies alone in its folder and is started where the user is, perhaps in the clone of a stranger's repository. A library that is not
# beside it Windows would look for there too, so Microsoft's runtime is in the program itself, and what it still needs comes from System32 and nowhere else
# (https://learn.microsoft.com/en-us/cpp/build/reference/dependentloadflag). In a folder of its own: other flags would build everything anew.
RUSTFLAGS="$RUSTFLAGS -C target-feature=+crt-static -C link-arg=/DEPENDENTLOADFLAG:0x800" CARGO_TARGET_DIR=$(windows "$root/target/launcher") \
  cargo build --release --locked --package asya-for-git-launcher
cp "$root"/target/release/asya-for-git{,-helper}.exe "$bundle/"
# Nothing else goes into this folder. The installer puts it into the user's PATH, where nobody is to find our libraries and our Git.
mkdir "$bundle/bin"
cp "$root/target/launcher/release/asya-for-git-launcher.exe" "$bundle/bin/asya-for-git.exe"
grep -aq 'supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"' "$bundle/asya-for-git.exe" || { echo "error: our manifest is not in the program" >&2; exit 1; }

echo "== Qt"
# The window uses no network, no database and no style of Qt's.
"$qt/bin/windeployqt.exe" --release --no-patchqt --no-translations --no-compiler-runtime \
  --no-system-d3d-compiler --no-system-dxc-compiler --no-opengl-sw \
  --skip-plugin-types generic,networkinformation,qmltooling,sqldrivers,styles,tls \
  --qmldir "$(windows "$root/app/qml")" --plugindir "$(windows "$bundle/plugins")" \
  --qml-deploy-dir "$(windows "$bundle/qml")" "$(windows "$bundle/asya-for-git.exe")"
cp "$here/qt.conf" "$here/asya-for-git.png" "$bundle/"
echo windows > "$bundle/package.txt"

echo "== Microsoft's libraries"
# Beside the program, which needs no administrator: "local deployment"
# (https://learn.microsoft.com/en-us/cpp/windows/redistributing-visual-cpp-files).
studio=$("$programs/Microsoft Visual Studio/Installer/vswhere.exe" -latest -products '*' \
  -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath | tr -d '\r')
runtimes=("$(cygpath -u "$studio")"/VC/Redist/MSVC/14.*/x64/Microsoft.VC*.CRT)
cp "${runtimes[${#runtimes[@]} - 1]}"/*.dll "$bundle/"

# A part that is missing gives no error before it is needed.
missing=0
for part in bin/asya-for-git.exe Qt6{Core,Gui,Qml,Quick,Svg}.dll vcruntime140.dll vcruntime140_1.dll msvcp140.dll plugins/platforms/qwindows.dll \
  plugins/imageformats/{qgif,qico,qjpeg,qsvg}.dll qml/QtQuick/{,Controls/impl/,Effects/,Templates/,Window/}qmldir qml/QtQml/Models/qmldir \
  git/cmd/git.exe git/ucrt64/bin/git-lfs.exe licences/{asya-for-git,rust-libraries,SOURCES,qt/LGPL-3.0-only,git/GPL-3.0,git/parts-of-MinGit}.txt licences/rust-standard-library.html git/LICENSE.txt; do
  [[ -s $bundle/$part ]] || { echo "error: $part is not in the bundle" >&2; missing=1; }
done
((missing == 0)) || { find "$bundle" -path "$bundle/git" -prune -o -type f -print | sort; exit 1; }

echo "== the installer"
# What is ours, for the installer that comes after this one (asya-for-git.iss).
(cd "$bundle" && { echo io.github.dogusp.asya-for-git; { find . -type f -printf '%P\n'; echo asya-for-git.files; } | LC_ALL=C sort | tr / '\134'; }) \
  > "$work/asya-for-git.files"
mv "$work/asya-for-git.files" "$bundle/"
"$work/inno/ISCC.exe" /Qp "/DVersion=$LABEL" "/DNumbers=$VERSION.0" "/DBundle=$(windows "$bundle")" "/O$(windows "$out")" \
  "$(windows "$here/asya-for-git.iss")"
(cd "$out" && sha256sum -- *-setup.exe > SHA256SUMS && cat SHA256SUMS)
rm -r "${work:?}"
