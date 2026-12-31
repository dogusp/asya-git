#!/bin/bash
# Tests what build-linux.sh made, each package on clean systems of the distributions it is for. Needs podman or docker, and no screen.
#
#   packaging/test-linux.sh <folder>/packages
#
# The images are not pinned: a package has to work with the distributions as they are on the day.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
packages=$(cd "${1:?usage: $0 <folder with the packages>}" && pwd)
engine=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)} || { echo "error: podman or docker is needed" >&2; exit 2; }
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$here/../Cargo.toml")
(cd "$packages" && sha256sum --check SHA256SUMS)
count=0
while read -r image ending; do
  for package in "$packages"/*."$ending"; do
    [[ -e $package ]] || continue
    # An AppImage comes from a download, so nothing has made it a program yet.
    [[ $ending != AppImage ]] || chmod +x "$package"
    "$engine" run --rm --security-opt label=disable --volume "$packages:/packages:ro" --volume "$here/..:/src:ro" "$image" \
      bash /src/packaging/tests/package.sh "/packages/$(basename "$package")" "$version" < /dev/null
    count=$((count + 1))
  done
done <<'SYSTEMS'
docker.io/library/debian:12 deb
docker.io/library/debian:13 deb
docker.io/library/ubuntu:24.04 deb
docker.io/library/ubuntu:26.04 deb
registry.fedoraproject.org/fedora:45 rpm
registry.opensuse.org/opensuse/tumbleweed:latest rpm
docker.io/library/debian:12 AppImage
docker.io/library/ubuntu:24.04 AppImage
registry.fedoraproject.org/fedora:45 AppImage
SYSTEMS
((count)) || { echo "error: there are no packages in $packages" >&2; exit 1; }
echo "$count tests of packages passed"
