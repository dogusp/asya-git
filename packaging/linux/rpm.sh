#!/bin/bash
# Wraps the finished folder into the .rpm, for Fedora, openSUSE and RHEL. In the container of linux/Containerfile (packaging/build-linux.sh).
#   /src  the source    /out  bundle/    /packages  receives it    VERSION, SOURCE_DATE_EPOCH
set -euo pipefail

# shellcheck source=packaging/linux/root.sh
source /src/packaging/linux/root.sh
top=$(mktemp -d)
trap 'rm -rf "$top"' EXIT
make_root "$top/root" rpm
# rpm looks only at files that may be run for what they are linked to. Without it the package would ask for nothing that Qt needs.
find "$top/root/opt" -type f -name '*.so*' -exec chmod 755 {} +
# What the package has itself, it doesn't ask the system for.
bundled=$(cd /out/bundle/lib && printf '%s\n' *.so* | sed 's/\.so.*//' | sort -u | paste -sd '|')
rpmbuild -bb /src/packaging/linux/asya-for-git.spec \
  --define "_topdir $top" --define "app_version $VERSION" --define "ready $top/root" --define "bundled $bundled" \
  --define "commit_day $(LC_ALL=C date --utc --date="@$SOURCE_DATE_EPOCH" '+%a %b %d %Y')" \
  --define "_buildhost localhost" --define "use_source_date_epoch_as_buildtime 1" --define "clamp_mtime_to_source_date_epoch 1" \
  --define "source_date_epoch_from_changelog 0"
cp "$top"/RPMS/x86_64/asya-for-git-*.rpm /packages/
requires=$(rpm -qp --requires /packages/asya-for-git-*.rpm)
echo "$requires"
if grep -E '^lib(Qt6|icu)' <<< "$requires"; then
  echo "error: it asks the system for libraries that it brings" >&2
  exit 1
fi
while read -r kind library _; do
  if [[ $kind == system ]] && ! grep -qF "$library(" <<< "$requires"; then
    echo "error: it doesn't ask the system for $library, and needs it" >&2
    exit 1
  fi
done < /src/packaging/linux/libraries.txt
