#!/bin/bash
# Wraps the finished folder into the AppImage. In the container of linux/Containerfile.wrap (packaging/build-linux.sh).
#   /src  the source    /out  bundle/    /packages  receives it and its .zsync    VERSION, SOURCE_DATE_EPOCH
set -euo pipefail

# shellcheck source=packaging/linux/root.sh
source /src/packaging/linux/root.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app=$work/asya-for-git.AppDir
mkdir "$app"
cp -a /out/bundle "$app/usr"
share "$app/usr" "$app/usr/share" appimage
install -Dm644 /src/packaging/licences/linux/runtime/*.txt -t "$app/usr/licences/runtime"
# The program itself, not a script that sets variables: those would reach Git and everything else that is started.
ln -s usr/bin/asya-for-git "$app/AppRun"
install -m644 "/src/packaging/share/$APP_ID.desktop" "/src/packaging/share/$APP_ID.svg" "$app/"
ln -s "$APP_ID.svg" "$app/.DirIcon"
# appimagetool looks for this older name of the same file.
ln -s "$APP_ID.metainfo.xml" "$app/usr/share/metainfo/$APP_ID.appdata.xml"
desktop-file-validate "$app/$APP_ID.desktop"
appstreamcli validate --no-net "$app/usr/share/metainfo/$APP_ID.metainfo.xml"
find "$app" -type d -exec chmod 755 {} +
find "$app" -exec touch --no-dereference --date="@$SOURCE_DATE_EPOCH" {} +

# `~` has no place in the name of a download.
name=asya-for-git-${VERSION//\~/-}-x86_64.AppImage
cd /packages
# The address is for tools such as AppImageUpdate, when the user starts them. Asya for Git never asks it.
ARCH=x86_64 /opt/fetched/appimagetool --no-appstream --comp zstd --runtime-file /opt/fetched/appimage-runtime \
  --updateinformation "gh-releases-zsync|dogusp|asya-git|latest|asya-for-git-*-x86_64.AppImage.zsync" "$app" "$name"
[[ -s $name.zsync ]] || { echo "error: appimagetool made no .zsync" >&2; exit 1; }
