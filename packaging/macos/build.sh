#!/bin/bash
# Builds the disk image for macOS, for both kinds of Mac in one, on a Mac with Xcode's command line tools, Python and Rust.
#
#   packaging/macos/build.sh lay-out <folder>
#   packaging/macos/build.sh pack <app.tar of the first> <folder>
#
# <folder> must not exist. The first builds everything and leaves app.tar, the app without our signature. The second signs it and leaves
# asya-for-git-<version>-universal.dmg and SHA256SUMS. They are two so that a certificate is never where cargo runs other people's code.
#
# For the first:
#   QT, QMAKE       Qt for both kinds of Mac and its qmake (packaging/qt.sh)
# For the second:
#   IDENTITY        the name of a "Developer ID Application" certificate in the keychain; without it the app is signed "ad hoc", without a
#                   certificate, and the user allows it once in System Settings (first-start.txt)
#   NOTARY_KEY, NOTARY_KEY_ID, NOTARY_ISSUER
#                   a key of App Store Connect (a .p8 file), its id and its issuer: with all three and IDENTITY, Apple checks the app and the image, and
#                   macOS then opens them without a warning
#
# macdeployqt, Qt's own tool, lays out the app. Everything is signed here, from the inside out. Nothing is published. macOS has bash 3.2.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
usage() { echo "error: see the top of $0" >&2; exit 2; }
what=${1:-} packed=''
case $what in
  lay-out) [[ $# == 2 ]] || usage; out=$2 ;;
  pack) [[ $# == 3 ]] || usage; packed=$2 out=$3 ;;
  *) usage ;;
esac
[[ ! -e $out ]] || { echo "error: $out exists already" >&2; exit 1; }
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$out/work
app="$work/image/Asya for Git.app"
contents=$app/Contents
mkdir -p "$work/image"

lay_out() {
  : "${QT:?}" "${QMAKE:?}"
  # shellcheck source=packaging/version.sh
  source "$here/../version.sh"
  local python=${PYTHON:-python3} name target part arch missing=0
  [[ -s $here/asya-for-git.icns ]] || { echo "error: $here/asya-for-git.icns is missing (packaging/README.md, The icon)" >&2; exit 1; }
  cd "$root"
  mkdir -p "$contents/MacOS" "$contents/Resources" "$work/fetched"
  # Qt 6.12's oldest.
  export MACOSX_DEPLOYMENT_TARGET=14.4

  echo "== Git"
  # What takes a minute comes first, and the rest takes an hour.
  "$here/../git.sh" macos "$work/git" "$contents/Resources/git"

  echo "== licences"
  "$here/../fetch.sh" "$work/fetched" qt-sources
  "$python" -I "$here/../licences.py" ours "$contents/Resources/licences"
  "$python" -I "$here/../licences.py" crates "$contents/Resources/licences" aarch64-apple-darwin x86_64-apple-darwin
  "$python" -I "$here/../licences.py" qt "$QT" "$work/fetched" "$contents/Resources/licences/qt"
  "$python" -I "$here/../licences.py" git macos "$work/git" "$contents/Resources/licences"

  echo "== the programs"
  # No path of this machine in them, and room for the places of the libraries that macdeployqt writes into them.
  export RUSTFLAGS="-C link-arg=-Wl,-headerpad_max_install_names --remap-path-prefix=$root=. --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo"
  export CARGO_TARGET_DIR=$root/target
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  for target in aarch64-apple-darwin x86_64-apple-darwin; do
    # Each by itself: what one of them needs is not switched on in the other.
    for name in asya-for-git asya-for-git-helper; do cargo build --release --locked --target "$target" --package "$name"; done
  done
  for name in asya-for-git asya-for-git-helper; do
    lipo -create "$CARGO_TARGET_DIR/aarch64-apple-darwin/release/$name" "$CARGO_TARGET_DIR/x86_64-apple-darwin/release/$name" -output "$contents/MacOS/$name"
  done

  echo "== the app"
  cp "$here/Info.plist" "$contents/Info.plist"
  # Apple takes numbers only for the second.
  plutil -replace CFBundleShortVersionString -string "$LABEL" "$contents/Info.plist"
  plutil -replace CFBundleVersion -string "$VERSION" "$contents/Info.plist"
  plutil -lint -s "$contents/Info.plist"
  cp "$here/asya-for-git.icns" "$contents/Resources/"
  echo macos > "$contents/Resources/package.txt"
  # The command for the terminal, which the app links to where a terminal finds it.
  mkdir "$contents/Resources/bin"
  install -m 755 "$here/asya-for-git" "$contents/Resources/bin/asya-for-git"
  # It copies, and corrects the places the libraries look for each other.
  "$QT/bin/macdeployqt" "$app" -qmldir="$root/app/qml" -verbose=1 -no-codesign
  # The window uses no network and no database.
  rm -rf "$contents/PlugIns/tls" "$contents/PlugIns/networkinformation" "$contents/PlugIns/sqldrivers"

  # A part that is missing gives no error before it is needed.
  for part in Frameworks/QtCore.framework Frameworks/QtQuick.framework Frameworks/QtSvg.framework PlugIns/platforms/libqcocoa.dylib \
    PlugIns/imageformats/libqsvg.dylib PlugIns/imageformats/libqjpeg.dylib Resources/qml/QtQuick/{Controls/impl,Effects,Templates,Window}/qmldir \
    Resources/qml/QtQml/Models/qmldir Resources/git/bin/git Resources/git/libexec/git-core/git-lfs Resources/git/etc/gitconfig Resources/bin/asya-for-git \
    Resources/licences/{asya-for-git,rust-libraries,SOURCES,qt/LGPL-3.0-only,git/COPYING,git/LGPL-2.1}.txt Resources/licences/rust-standard-library.html; do
    [[ -e $contents/$part ]] || { echo "error: $part is not in the app" >&2; missing=1; }
  done
  for name in MacOS/asya-for-git MacOS/asya-for-git-helper Resources/git/bin/git Resources/git/libexec/git-core/git-lfs; do
    # One at a time: the lipo of newer tools takes no second one.
    for arch in arm64 x86_64; do
      lipo "$contents/$name" -verify_arch "$arch" || { echo "error: $name is not for $arch" >&2; missing=1; }
    done
    # otool names the file itself above each part, and that one is in this machine's folders.
    if otool -L -l "$contents/$name" | grep -vF "$contents/$name (" | grep -F -e "$HOME/" -e "$QT/"; then
      echo "error: $name looks for libraries in this machine's folders" >&2
      missing=1
    fi
  done
  ((missing == 0)) || { find "$app" -type f | sort; exit 1; }
  tar -cf "$out/app.tar" -C "$work/image" "Asya for Git.app"
}

identity=${IDENTITY:--} notary=${NOTARY_KEY:-}

# `sign <file or bundle> [<more options of codesign>]`: in the hardened runtime, with Apple's time when there is a certificate.
sign() {
  local what=$1
  shift
  if [[ $identity != - ]]; then set -- --timestamp "$@"; fi
  codesign --force --options runtime --sign "$identity" "$@" "$what"
}

# Signs the app from the inside out, as Apple asks: what is signed holds the signatures of what is in it.
sign_app() {
  local file count=0
  # The libraries of Qt, and the programs of Git. Those of its names that are links lead to one of these.
  find "$contents/Frameworks" "$contents/PlugIns" "$contents/Resources" -type f \( -name '*.dylib' -o -perm +111 \) -print0 > "$work/files"
  while IFS= read -r -d '' file; do
    case $file in *.framework/*) continue ;; esac
    if [[ $(file -b "$file") == Mach-O* ]]; then
      sign "$file"
      count=$((count + 1))
    fi
  done < "$work/files"
  ((count > 20)) || { echo "error: only $count programs and libraries were found" >&2; exit 1; }
  for file in "$contents"/Frameworks/*.framework; do sign "$file/Versions/A"; done
  sign "$contents/MacOS/asya-for-git-helper" --identifier io.github.dogusp.asya-for-git.helper
  if [[ $identity == - ]]; then
    sign "$app" --entitlements "$here/without-certificate.entitlements"
  else
    sign "$app"
  fi
  codesign --verify --deep --strict --verbose=2 "$app"
}

# Has Apple check a file, and fails with Apple's reasons when it says no.
notarise() {
  local answer=$work/notary.json id
  xcrun notarytool submit "$1" --key "$notary" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER" \
    --wait --timeout 1h --output-format json > "$answer" || { cat "$answer" >&2; exit 1; }
  if [[ $(plutil -extract status raw -o - "$answer") != Accepted ]]; then
    cat "$answer" >&2
    id=$(plutil -extract id raw -o - "$answer")
    xcrun notarytool log "$id" --key "$notary" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER" >&2
    exit 1
  fi
}

pack() {
  local version file
  if [[ -n $notary ]]; then
    [[ $identity != - ]] || { echo "error: Apple checks only what is signed with a certificate (IDENTITY)" >&2; exit 1; }
    : "${NOTARY_KEY_ID:?}" "${NOTARY_ISSUER:?}"
  fi
  tar -xf "$packed" -C "$work/image"
  version=$(plutil -extract CFBundleShortVersionString raw -o - "$contents/Info.plist")

  echo "== signatures"
  sign_app
  if [[ -n $notary ]]; then
    echo "== Apple's check of the app"
    # The app gets the answer too, so that it opens without a network after it was dragged out of the image.
    ditto -c -k --keepParent "$app" "$work/app.zip"
    notarise "$work/app.zip"
    xcrun stapler staple "$app"
  fi

  echo "== the image"
  file=$out/asya-for-git-$version-universal.dmg
  # Dragging one onto the other installs it.
  ln -s /Applications "$work/image/Applications"
  if [[ -z $notary ]]; then cp "$here/first-start.txt" "$work/image/Read me first.txt"; fi
  hdiutil create -volname "Asya for Git $version" -srcfolder "$work/image" -fs HFS+ -format ULFO "$file"
  if [[ $identity != - ]]; then codesign --sign "$identity" --timestamp "$file"; fi
  if [[ -n $notary ]]; then
    echo "== Apple's check of the image"
    notarise "$file"
    xcrun stapler staple "$file"
  fi
  (cd "$out" && shasum -a 256 -- *.dmg > SHA256SUMS && cat SHA256SUMS)
  if [[ $identity == - ]]; then
    echo "signed without a certificate: macOS warns at the first start"
  elif [[ -z $notary ]]; then
    echo "signed, but not checked by Apple: macOS warns at the first start"
  else
    echo "signed and checked by Apple"
  fi
}

if [[ $what == pack ]]; then pack; else lay_out; fi
rm -r "${work:?}"
