#!/bin/bash
# Installs, looks at, starts and removes one package on a clean system. As root in a container of the distribution (packaging/test-linux.sh starts it).
#
#   package.sh <package> <x.y.z>        /src  the source
set -euo pipefail

package=$1 version=$2
[[ -e /run/.containerenv || -e /.dockerenv ]] || { echo "error: this installs and removes as root, so only in a container" >&2; exit 2; }
# shellcheck disable=SC1091 # the system's
source /etc/os-release
say() { printf '\n== %s: %s\n' "$PRETTY_NAME" "$*"; }
fail() { echo "error: $*" >&2; exit 1; }
quietly() { "$@" > /tmp/said 2>&1 || { cat /tmp/said; exit 1; }; }
export DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
APP_ID=io.github.dogusp.asya-for-git
app=/opt/asya-for-git share=/usr/share program=/usr/bin/asya-for-git kind=${package##*.}

if command -v apt-get > /dev/null; then
  apt-get update -qq
  add() { quietly apt-get install -y -qq "$@"; }
  take_away() { quietly apt-get purge -y -qq asya-for-git; }
  desktop=(libgl1 libegl1 libfontconfig1 libx11-6 libx11-xcb1 libxcb1 libxcb-glx0 libxcb-randr0 libxcb-shm0 libxcb-sync1 libxcb-xfixes0
    libwayland-client0 libdbus-1-3 libgssapi-krb5-2 fonts-dejavu-core ca-certificates git)
  if apt-cache show libglib2.0-0t64 > /dev/null 2>&1; then desktop+=(libglib2.0-0t64); else desktop+=(libglib2.0-0); fi
  add desktop-file-utils appstream
elif command -v zypper > /dev/null; then
  # It rolls: an image of last month and packages of today don't go together.
  quietly zypper --non-interactive dup
  add() { quietly zypper --non-interactive install --allow-unsigned-rpm "$@"; }
  take_away() { quietly zypper --non-interactive remove asya-for-git; }
  desktop=()
  add findutils diffutils util-linux gawk desktop-file-utils AppStream
else
  add() { quietly dnf -y -q install "$@"; }
  take_away() { quietly dnf -y -q remove asya-for-git; }
  desktop=(mesa-libGL mesa-libEGL fontconfig libX11 libX11-xcb libxcb glib2 libwayland-client dbus-libs krb5-libs dejavu-sans-fonts ca-certificates git-core)
  add findutils diffutils util-linux desktop-file-utils appstream
fi
useradd --create-home tester
as_user() { setpriv --reuid=tester --regid="$(id -g tester)" --init-groups env HOME=/home/tester "$@"; }

if [[ $kind == AppImage ]]; then
  kind=appimage
  # Nothing to install. What every desktop has is put there (`system` in linux/libraries.txt), and nothing of what is carried: what is forgotten
  # there shows here. A container has no FUSE.
  ((${#desktop[@]})) || fail "the AppImage is not tested on this system"
  add "${desktop[@]}"
  export APPIMAGE_EXTRACT_AND_RUN=1
  (cd /tmp && quietly "$package" --appimage-extract)
  app=/tmp/squashfs-root/usr share=$app/share program=/tmp/squashfs-root/AppRun
  test -s "$app/licences/runtime/libfuse.txt"
else
  add "$package"
fi

say "the files are there"
for file in bin/asya-for-git bin/asya-for-git-helper licences/{asya-for-git,Ubuntu-Sans,SOURCES,rust-libraries,libraries,ICU}.txt licences/qt/LGPL-3.0-only.txt licences/rust-standard-library.html; do
  test -s "$app/$file" || fail "no $file"
done
[[ $(cat "$app/share/asya-for-git/package") == "$kind" ]] || fail "it does not know which package it is"
cmp "/src/packaging/share/$APP_ID.svg" "$share/icons/hicolor/scalable/apps/$APP_ID.svg"
desktop-file-validate "$share/applications/$APP_ID.desktop"
# Before 1.0.3 it doesn't know the licence of the font, Ubuntu-font-1.0, by its name.
if printf '1.0.3\n%s\n' "$(appstreamcli --version | grep -oE '[0-9]+(\.[0-9]+)+' | head -1)" | sort --version-sort --check=quiet; then
  appstreamcli validate --no-net "$share/metainfo/$APP_ID.metainfo.xml"
fi
grep -qx 'MimeType=x-scheme-handler/asya-for-git;' "$share/applications/$APP_ID.desktop"
[[ -z $(find "$app" -perm /022 ! -type l) ]] || fail "somebody other than root may write in it"

say "every library is there"
# The carried ones find each other by the program's path; looked at alone they need the folder named.
missing=$(find "$app" -type f \( -name '*.so*' -o -path '*/bin/*' \) -exec env LD_LIBRARY_PATH="$app/lib" ldd {} + | grep 'not found' || true)
[[ -z $missing ]] || fail "$missing"

say "the programs answer"
[[ $(as_user "$program" --version) == "Asya for Git $version" ]] || fail "--version of the app"
[[ $(as_user "$app/bin/asya-for-git-helper" --version) == "Asya for Git helper $version" ]] || fail "--version of the helper"

say "starts and closes"
as_user sh /src/packaging/tests/start.sh "$program"
if [[ $kind == appimage ]]; then
  as_user sh /src/packaging/tests/start.sh "$package"
  exit 0
fi

say "came with a Git that is new enough"
[[ $(printf '%s\n' 2.39 "$(git --version | awk '{ print $3 }')" | sort -V | head -1) == 2.39 ]] || fail "Git is too old"

say "leaves with everything but what is the user's"
kept=/home/tester/.local/state/asya-for-git/kept
as_user mkdir -p "$(dirname "$kept")"
as_user touch "$kept"
take_away
[[ ! -e $app && ! -e $program && ! -L $program ]] || fail "something is left"
test -e "$kept"
