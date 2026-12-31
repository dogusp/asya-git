#!/bin/bash
# Builds the programs and lays out the folder that the .deb, the .rpm and the AppImage wrap. In the container of linux/Containerfile, without a
# network (packaging/build-linux.sh starts it).
#
#   /src  the source, a copy    /build  Cargo's folders    /out  receives bundle/ and depends.txt
set -euo pipefail

# shellcheck disable=SC1091 # part of the image
source /opt/rh/gcc-toolset-14/enable
here=/src/packaging
bundle=/out/bundle
export QMAKE=/opt/qt/bin/qmake CARGO_NET_OFFLINE=true
export CFLAGS="-O2 -fstack-protector-strong -D_FORTIFY_SOURCE=2" CXXFLAGS="-O2 -fstack-protector-strong -D_FORTIFY_SOURCE=2"
# lay_out.py says why it is the old kind of path. lld, as cxx-qt would take this system's gold, which leaves its start-up code out. No path of
# this machine is in the programs.
RUSTFLAGS="-C link-arg=-fuse-ld=lld -C link-arg=-Wl,--disable-new-dtags -C link-arg=-Wl,-rpath,\$ORIGIN/../lib -C link-arg=-Wl,-z,relro,-z,now"
RUSTFLAGS+=" -C strip=symbols --remap-path-prefix=/src=. --remap-path-prefix=$CARGO_HOME=cargo"
export RUSTFLAGS
cd /src
# Each by itself: what one of them needs is not switched on in the other.
cargo build --release --locked --package asya-for-git
cargo build --release --locked --package asya-for-git-helper

rm -rf "$bundle"
python3.12 -I "$here/linux/lay_out.py" /opt/qt app/qml "$CARGO_TARGET_DIR/release" "$bundle"
python3.12 -I "$here/licences.py" ours "$bundle/licences"
python3.12 -I "$here/licences.py" crates "$bundle/licences" x86_64-unknown-linux-gnu
python3.12 -I "$here/licences.py" qt /opt/qt /opt/fetched "$bundle/licences/qt"
find "$bundle" -type d -exec chmod 755 {} +
find "$bundle" -type f -exec chmod 644 {} +
chmod 755 "$bundle"/bin/*
"$bundle/bin/asya-for-git-helper" capability | grep -x 'version 0'
