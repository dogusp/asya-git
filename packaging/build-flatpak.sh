#!/bin/bash
# Builds the Flatpak, as one file to download.
#
#   packaging/build-flatpak.sh [--ref <commit>] <folder>
#
# What is built is the commit (HEAD without --ref), never what is not committed. Needs flatpak and flatpak-builder; the runtime and the SDK come from
# Flathub, for this user. <folder> must be new or empty. It receives packages/ with the .flatpak and its SHA256SUMS. Nothing is published, and nothing goes
# to Flathub, ever.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=packaging/version.sh
source "$here/version.sh"
ref=HEAD
if [[ ${1:-} == --ref ]]; then ref=${2:?}; shift 2; fi
work=${1:?usage: $0 [--ref <commit>] <folder>}
id=io.github.dogusp.asya-for-git
mkdir -p "$work"
work=$(cd "$work" && pwd)
[[ -z $(ls -A "$work") ]] || { echo "error: $work has files in it" >&2; exit 2; }
mkdir "$work/source" "$work/packages"

commit=$(git -C "$root" rev-parse --verify "$ref^{commit}")
git -C "$root" archive --format=tar "$commit" | tar -xf - -C "$work/source"
VERSION=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$work/source/Cargo.toml")
LABEL=$VERSION
[[ -n $(git -C "$root" tag --points-at "$commit" --list "v$VERSION") ]] || LABEL+=-git.${commit:0:7}
SOURCE_DATE_EPOCH=$(git -C "$root" log -1 --format=%ct "$commit")
export SOURCE_DATE_EPOCH
for needed in Cargo.lock "packaging/share/$id.svg"; do
  [[ -f $work/source/$needed ]] || { echo "error: the commit has no $needed" >&2; exit 1; }
done
# The manifest and the scripts of the commit that is built.
cp "$work/source/packaging/flatpak/$id.yml" "$work/"
python3 -I "$work/source/packaging/flatpak/crates.py" "$work/source/Cargo.lock" "$work/crates.json"

flathub=https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak remote-add --user --if-not-exists flathub "$flathub"
cd "$work"
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse --default-branch=stable --repo=repo build "$id.yml"
# With the address of the runtime's source: who installs the file gets the runtime from there.
flatpak build-bundle --runtime-repo="$flathub" repo "packages/asya-for-git-$LABEL-x86_64.flatpak" "$id" stable
cd packages
sha256sum -- * > SHA256SUMS
cat SHA256SUMS
