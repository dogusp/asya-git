# shellcheck shell=bash
# To be sourced. Sets VERSION (x.y.z, from Cargo.toml), LABEL (the same, and between releases also the commit) and SOURCE_DATE_EPOCH, from the
# commit that is checked out.
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
VERSION=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | tr -d '\r')
[[ $VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "error: no version in Cargo.toml" >&2; exit 1; }
# In the folder, not with -C: Git for Windows can't read its path where MSYS2_ARG_CONV_EXCL keeps paths as they are.
in_root() { (cd "$root" && git "$@"); }
SOURCE_DATE_EPOCH=$(in_root log -1 --format=%ct)
export SOURCE_DATE_EPOCH
LABEL=$VERSION
if [[ -z $(in_root tag --points-at HEAD --list "v$VERSION") ]]; then
  LABEL+=-git.$(in_root rev-parse --short=7 HEAD)
fi
