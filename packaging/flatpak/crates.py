#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes the list of the crates that flatpak-builder fetches before the build, which has no network: each with the checksum of Cargo.lock.

    crates.py <Cargo.lock> <crates.json>

It is made anew for each build, so it can't be another one than Cargo.lock. Tests: python3 -I -m unittest discover -s packaging/tests
"""

import json
import re
import sys
import tomllib
from pathlib import Path

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
# Cargo takes this folder for crates.io. A path in its settings counts from the folder above that of the settings.
SETTINGS = """\
[source.crates-io]
replace-with = "vendored"

[source.vendored]
directory = "cargo/vendor"
"""


class LockError(Exception):
    """Cargo.lock has something that can't be fetched like this."""


def sources(lock: dict) -> list[dict]:
    found: list[dict] = []
    for package in lock["package"]:
        name, version = package["name"], package["version"]
        if "source" not in package:
            continue
        if package["source"] != CRATES_IO:
            raise LockError(f"{name} is not from crates.io but from {package['source']}")
        if not re.fullmatch(r"[A-Za-z0-9_-]+", name) or not re.fullmatch(r"[A-Za-z0-9.+-]+", version) or not re.fullmatch(r"[0-9a-f]{64}", package["checksum"]):
            raise LockError(f"{name} {version} looks wrong")
        folder = f"cargo/vendor/{name}-{version}"
        found.append({"type": "archive", "archive-type": "tar-gzip", "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
                      "sha256": package["checksum"], "dest": folder})
        found.append({"type": "inline", "contents": json.dumps({"package": package["checksum"], "files": {}}), "dest": folder,
                      "dest-filename": ".cargo-checksum.json"})
    if not found:
        raise LockError("no crate is in it")
    return [*found, {"type": "inline", "contents": SETTINGS, "dest": "cargo", "dest-filename": "config.toml"}]


def main(arguments: list[str]) -> int:
    if len(arguments) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    try:
        lock = tomllib.loads(Path(arguments[0]).read_text(encoding="utf-8"))
        Path(arguments[1]).write_text(json.dumps(sources(lock), indent=1) + "\n", encoding="utf-8")
    except (LockError, KeyError, OSError, ValueError) as error:
        print(f"crates.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
