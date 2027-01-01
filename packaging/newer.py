#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Says when there is something newer than what we ship: Git for Windows, dugite-native (Git for macOS), Git LFS and Qt, by the lists in pins/, and
than the Rust that builds it.

    newer.py                 it ends with 0: nothing newer, 1: something newer, 3: a security hole that ours may have, 2: it could not be found out

It asks GitHub, download.qt.io and static.rust-lang.org, and says nothing about us. A hole counts when it was published after the release of ours and doesn't name ours as
mended: what the projects write about versions is for people, so somebody has to look. Qt has no such list for programs: each newer release of our
series is to be looked at, in https://wiki.qt.io/List_of_known_vulnerabilities_in_Qt_products.

GITHUB_TOKEN is used when it is set: without it GitHub answers sixty questions an hour. Tests: python3 -I -m unittest discover -s packaging/tests
"""

from __future__ import annotations

import json
import os
import re
import sys
import tomllib
import urllib.request
from pathlib import Path

PINS = Path(__file__).resolve().parent / "pins"
GITHUB = "https://api.github.com/repos"
QT = "https://download.qt.io/official_releases/qt"
RUST = "https://static.rust-lang.org/dist/channel-rust-stable.toml"
# What we ship: its list, its project, the tag in the address, and the projects whose holes are its holes.
SHIPPED = (
    ("Git for Windows", "git-windows", "git-for-windows/git", ("git/git", "git-for-windows/git")),
    ("dugite-native (Git for macOS)", "git-macos", "desktop/dugite-native", ("git/git",)),
    ("Git LFS", "git-windows", "git-lfs/git-lfs", ("git-lfs/git-lfs",)),
)


def numbers(version: str) -> tuple[int, ...]:
    """The numbers of a version or a tag: v2.56.1.windows.2, v2.56.1-1, 6.12.1."""
    return tuple(int(part) for part in re.findall(r"\d+", version))


def tag_of(pins: str, project: str) -> str:
    """The tag of a project that a list of ours names."""
    found = set(re.findall(rf"github\.com/{re.escape(project)}/releases/download/([^/\s]+)/", pins))
    if len(found) != 1:
        raise ValueError(f"the list names {sorted(found)} of {project}")
    return found.pop()


def newest(releases: list[dict]) -> str:
    """The tag of the newest release that is no trial."""
    tags = [release["tag_name"] for release in releases if not release["prerelease"] and not release["draft"]]
    return max((tag for tag in tags if re.match(r"v\d", tag)), key=numbers)


def is_mended(advisory: dict, ours: str) -> bool:
    """Whether an advisory names our version among the mended ones. Of `v2.56.1.windows.2` and `v2.56.1-1` these are also 2.56.1."""
    plain = re.match(r"v?(\d+\.\d+\.\d+)", ours)[1]
    mended = [found for hole in advisory["vulnerabilities"] for found in re.findall(r"\d+(?:\.\d+){2}(?![\d(])", hole.get("patched_versions") or "")]
    return plain in mended


def holes(advisories: list[dict], ours: str, since: str) -> list[dict]:
    """Those that were published after ours was released (both times in the form of GitHub, which sorts) and that ours is not said to mend."""
    return [advisory for advisory in advisories if advisory["published_at"] > since and not is_mended(advisory, ours)]


def series(page: str, ours: str) -> list[str]:
    """The releases of our series of Qt that are newer, from the page of its folder."""
    begin = ".".join(ours.split(".")[:2])
    found = set(re.findall(rf'href="({re.escape(begin)}\.\d+)/"', page))
    if ours not in found:
        raise ValueError(f"{ours} is not on the page of Qt {begin}")
    return sorted((version for version in found if numbers(version) > numbers(ours)), key=numbers)


def rust_of(channel: str) -> str:
    """The version of Rust that the list of a channel names."""
    return re.search(r'^\[pkg\.rust\]\nversion = "(\d+\.\d+\.\d+) ', channel, re.MULTILINE)[1]


def ask(address: str) -> str:
    request = urllib.request.Request(address, headers={"User-Agent": "newer.py"})
    if address.startswith(GITHUB) and os.environ.get("GITHUB_TOKEN"):
        request.add_unredirected_header("Authorization", f"Bearer {os.environ['GITHUB_TOKEN']}")
    with urllib.request.urlopen(request, timeout=60) as answer:
        return answer.read().decode()


def look() -> int:
    is_newer = has_hole = False
    for name, pins, project, watched in SHIPPED:
        ours = tag_of((PINS / f"{pins}.txt").read_text(encoding="utf-8"), project)
        there = newest(json.loads(ask(f"{GITHUB}/{project}/releases?per_page=50")))
        since = json.loads(ask(f"{GITHUB}/{project}/releases/tags/{ours}"))["published_at"]
        found = [hole for other in watched for hole in holes(json.loads(ask(f"{GITHUB}/{other}/security-advisories?per_page=100")), ours, since)]
        behind = numbers(there) > numbers(ours)
        print(f"{name}: {ours}" + (f", and {there} is out" if behind else ", the newest"))
        for hole in found:
            print(f"  SECURITY, {hole['severity']}: {hole['summary']}\n  {hole['html_url']}")
        is_newer |= behind
        has_hole |= bool(found)
    ours = re.search(r"/(\d+\.\d+\.\d+)/submodules/", (PINS / "qt-sources.txt").read_text(encoding="utf-8"))[1]
    later = series(ask(f"{QT}/{'.'.join(ours.split('.')[:2])}/"), ours)
    print(f"Qt: {ours}" + (f", and {', '.join(later)} is out: look whether it mends a hole" if later else ", the newest of its series"))
    ours = tomllib.loads((PINS.parents[1] / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    there = rust_of(ask(RUST))
    behind = numbers(there) > numbers(ours)
    print(f"Rust: {ours}" + (f", and {there} is out" if behind else ", the newest"))
    return 3 if has_hole else int(is_newer or bool(later) or behind)


def main() -> int:
    try:
        return look()
    except (KeyError, OSError, TypeError, ValueError) as error:
        print(f"newer.py: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
