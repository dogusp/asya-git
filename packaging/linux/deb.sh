#!/bin/bash
# Wraps the finished folder into the .deb. In the container of linux/Containerfile.wrap (packaging/build-linux.sh).
#   /src  the source    /out  bundle/ and depends.txt    /packages  receives it    VERSION, SOURCE_DATE_EPOCH
set -euo pipefail

# shellcheck source=packaging/linux/root.sh
source /src/packaging/linux/root.sh
MAINTAINER="dogusp <dogusp@users.noreply.github.com>"
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
# mktemp's folder is for its owner alone, and this one is the package's `./`.
chmod 755 "$root"
make_root "$root" deb
doc=$root/usr/share/doc/asya-for-git
mkdir -p "$doc" "$root/DEBIAN"
install -m644 /src/packaging/linux/copyright "$doc/copyright"
gzip -9n < /src/CHANGELOG.md > "$doc/changelog.gz"
gzip -9n > "$doc/changelog.Debian.gz" <<CHANGES
asya-for-git ($VERSION-1) stable; urgency=medium

  * What is new in this version: changelog.gz.

 -- $MAINTAINER  $(date --utc --date="@$SOURCE_DATE_EPOCH" --rfc-email)
CHANGES
desktop-file-validate "$root/usr/share/applications/$APP_ID.desktop"
appstreamcli validate --no-net "$root/usr/share/metainfo/$APP_ID.metainfo.xml"

# Git: `merge-tree --write-tree` (docs/ARCHITECTURE.md §5). Debian counts its versions with a 1: in front.
cat > "$root/DEBIAN/control" <<CONTROL
Package: asya-for-git
Version: $VERSION-1
Architecture: amd64
Maintainer: $MAINTAINER
Installed-Size: $(du --apparent-size -sk "$root/usr" "$root/opt" | awk '{ sum += $1 } END { print sum }')
Depends: git (>= 1:2.39), ca-certificates, $(cat /out/depends.txt)
Recommends: git-lfs, openssh-client, xdg-desktop-portal, gnome-keyring | org.freedesktop.secrets
Section: vcs
Priority: optional
Homepage: https://github.com/dogusp/asya-git
Description: desktop client for Git repositories
 Shows what you changed, lets you choose what goes into a commit, down to single
 lines, and takes you through branches, history, pull requests and conflicts. It
 works with GitHub, GitLab and Bitbucket, on their own servers too, and with
 every other Git remote.
 .
 It uses the Git of this computer, so hooks, signing and your settings work as
 in the terminal. No telemetry, no ads, no server of ours.
 .
 This package brings its own Qt in /opt/asya-for-git. It does not update itself:
 the app tells you when there is a new version.
CONTROL
find "$root/usr" -type d -exec chmod 755 {} +
(cd "$root" && find usr opt -type f -print0 | sort -z | xargs -0 md5sum) > "$root/DEBIAN/md5sums"
find "$root" -exec touch --no-dereference --date="@$SOURCE_DATE_EPOCH" {} +
package=/packages/asya-for-git_${VERSION}-1_amd64.deb
# xz, which every dpkg reads.
dpkg-deb --root-owner-group -Zxz --build "$root" "$package"
lintian --suppress-tags-from-file /src/packaging/linux/lintian-accepted.txt --fail-on error,warning "$package"
