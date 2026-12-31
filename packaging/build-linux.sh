#!/bin/bash
# Builds the packages for Linux but the Flatpak: .deb, .rpm and AppImage.
#
#   packaging/build-linux.sh [--ref <commit>] [--jobs <n>] <folder> [deb] [rpm] [appimage]
#
# Without a kind all three. What is built is the commit (HEAD without --ref), never what is not committed. Every step runs in a container of a
# pinned image, with podman or docker (CONTAINER_ENGINE chooses), and only the one that fetches the crates has the network. The packages land in
# <folder>/packages with their SHA256SUMS. <folder> must be new, empty or from an earlier run; Cargo's folders in it are used again.
# Nothing is published.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
usage() { sed -n '2,/^set /{/^#/s/^# \{0,1\}//p}' "$0" >&2; exit 2; }
ref=HEAD jobs=$(nproc) work='' kinds=()
while (($#)); do
  case $1 in
    --ref) ref=${2:?}; shift ;;
    --jobs) jobs=${2:?}; shift ;;
    deb | rpm | appimage) kinds+=("$1") ;;
    -*) usage ;;
    *) [[ -z $work ]] || usage; work=$1 ;;
  esac
  shift
done
[[ -n $work ]] || usage
((${#kinds[@]})) || kinds=(deb rpm appimage)
engine=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)} || { echo "error: podman or docker is needed" >&2; exit 2; }

mark=.asya-for-git-packages
mkdir -p "$work"
work=$(cd "$work" && pwd)
if [[ ! -e $work/$mark && -n $(ls -A "$work") ]]; then
  echo "error: $work has other files in it" >&2
  exit 2
fi
touch "$work/$mark"
rm -rf "${work:?}"/{src,out,packages}
mkdir -p "$work"/{src,out,packages,build/cargo,build/target}

commit=$(git -C "$root" rev-parse --verify "$ref^{commit}")
# Everything that carries a time carries the commit's.
epoch=$(git -C "$root" log -1 --format=%ct "$commit")
version=$(git -C "$root" show "$commit:Cargo.toml" | sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p')
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "error: no version in Cargo.toml" >&2; exit 1; }
# A build between releases sorts before the release it leads to, for dpkg and for rpm.
if [[ -z $(git -C "$root" tag --points-at "$commit" --list "v$version") ]]; then
  version+="~git$(date --utc --date="@$epoch" +%Y%m%d%H%M).${commit:0:7}"
fi
git -C "$root" archive --format=tar "$commit" | tar -xf - -C "$work/src"
for needed in Cargo.lock CHANGELOG.md packaging/share/io.github.dogusp.asya-for-git.svg; do
  [[ -f $work/src/$needed ]] || { echo "error: the commit has no $needed" >&2; exit 1; }
done

# The source is a copy, as cxx-qt writes a file for editors into it. What is written there stays the caller's.
run() {
  local options=(--rm --security-opt label=disable --cpus "$jobs")
  [[ $(basename "$engine") == podman ]] || options+=(--user "$(id -u):$(id -g)" --env HOME=/tmp)
  "$engine" run "${options[@]}" --env VERSION="$version" --env SOURCE_DATE_EPOCH="$epoch" --env CARGO_BUILD_JOBS="$jobs" \
    --env CARGO_HOME=/build/cargo --env CARGO_TARGET_DIR=/build/target --env CARGO_INCREMENTAL=0 \
    --volume "$work/src:/src" --volume "$work/build:/build" --volume "$work/out:/out" --volume "$work/packages:/packages" "$@"
}
builder=asya-for-git-packages-build wrapper=asya-for-git-packages-wrap
"$engine" build --tag "$builder" --file "$here/linux/Containerfile" "$here"
"$engine" build --tag "$wrapper" --file "$here/linux/Containerfile.wrap" "$here"

echo "asya-for-git $version from $commit: ${kinds[*]}"
run "$builder" cargo fetch --locked --manifest-path /src/Cargo.toml --target x86_64-unknown-linux-gnu
run --network none "$builder" bash /src/packaging/linux/build.sh
for kind in "${kinds[@]}"; do
  image=$wrapper
  [[ $kind != rpm ]] || image=$builder
  run --network none "$image" bash "/src/packaging/linux/$kind.sh"
done
cd "$work/packages"
sha256sum -- * > SHA256SUMS
cat SHA256SUMS
