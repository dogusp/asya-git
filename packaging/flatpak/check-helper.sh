#!/bin/bash
# Whether a program built in the SDK also runs at the host: linked only to what every system has, and with glibc 2.34 or newer, as the other packages.
#
#   check-helper.sh <program>
set -euo pipefail

program=${1:?usage: $0 <program>}
fail() { echo "error: $program: $*" >&2; exit 1; }
foreign=$(readelf --dynamic --wide "$program" | sed -n 's/.*(NEEDED).*\[\(.*\)\]$/\1/p' | grep -vxE 'libc\.so\.6|libm\.so\.6|libgcc_s\.so\.1|ld-linux-x86-64\.so\.2' || true)
[[ -z $foreign ]] || fail "it needs $foreign"
# Weak ones may be missing: the program looks whether they are there.
newest=$(objdump -T "$program" | grep -v ' w ' | grep -oE 'GLIBC_[0-9.]+' | sort -uV | tail -1)
[[ -n $newest ]] || fail "no glibc in it"
[[ $(printf '%s\n' "$newest" GLIBC_2.34 | sort -V | tail -1) == GLIBC_2.34 ]] || fail "it needs $newest"
