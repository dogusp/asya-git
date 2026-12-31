# shellcheck shell=bash
# To be sourced. Puts what is outside of the programs' own folder into a package, the same in all of them.
#   /src  the source    /out  bundle/ (linux/build.sh)
APP_ID=io.github.dogusp.asya-for-git

# `make_root <root of the package> <kind>`, for the .deb and the .rpm
make_root() {
  mkdir -p "$1/opt" "$1/usr/bin"
  cp -a /out/bundle "$1/opt/asya-for-git"
  # By its real place the program finds its libraries and the helper.
  ln -s /opt/asya-for-git/bin/asya-for-git "$1/usr/bin/asya-for-git"
  share "$1/opt/asya-for-git" "$1/usr/share" "$2"
}

# `share <folder of the programs> <folder share> <kind>`
share() {
  # Which package this is, for the word about a new version: one word, at the same place in every package for Linux.
  mkdir -p "$1/share/asya-for-git"
  echo "$3" > "$1/share/asya-for-git/package"
  install -Dm644 "/src/packaging/share/$APP_ID.desktop" -t "$2/applications"
  install -Dm644 "/src/packaging/share/$APP_ID.metainfo.xml" -t "$2/metainfo"
  install -Dm644 "/src/packaging/share/$APP_ID.svg" -t "$2/icons/hicolor/scalable/apps"
}
