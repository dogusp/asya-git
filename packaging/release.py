#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""What the release workflow asks. It publishes nothing and changes no file of the project.

    release.py check <vX.Y.Z>                        whether every file of the project names this version
    release.py notes <X.Y.Z>                         the text of the release, from CHANGELOG.md
    release.py collect <X.Y.Z> <packages> <sources> <out>
                                                     every file of the release with one SHA256SUMS: <packages> has a folder for each system,
                                                     <sources> receives what the lists *-sources.txt in pins/ name

Tests: python3 -I -m unittest discover -s packaging/tests
"""

from __future__ import annotations

import hashlib
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib
import xml.etree.ElementTree as ElementTree
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
VERSION = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+")
ABOUT = """\

### Which file

| System | File |
| --- | --- |
| Debian, Ubuntu | `asya-for-git_{version}-1_amd64.deb` |
| Fedora, openSUSE | `asya-for-git-{version}-1.x86_64.rpm` |
| Any Linux | `asya-for-git-{version}-x86_64.AppImage` or `asya-for-git-{version}-x86_64.flatpak` |
| Windows 10 and 11 | `asya-for-git-{version}-x86_64-setup.exe` |
| macOS 14.4 and newer | `asya-for-git-{version}-universal.dmg` |

`SHA256SUMS` has the checksum of every file. The other archives are the source of what the packages carry: you don't need them to use the app.

On Linux the Git of your computer is used, 2.39 or newer; the packages for Windows and macOS bring Git {git} and Git LFS. The Flatpak runs Git, editors
and terminals outside of its sandbox, with your rights: it is a way to install the app, not a protection.

The installer for Windows is not signed, so Windows may warn at the first start. Whether the one for macOS is, is said in the image.
"""


class ReleaseError(Exception):
    """It can't be released like this; the message says why."""


def packages_of(version: str) -> dict[str, set[str]]:
    """The files of each system, by the folder that its job leaves them in."""
    image = f"asya-for-git-{version}-x86_64.AppImage"
    return {
        "package-linux": {f"asya-for-git_{version}-1_amd64.deb", f"asya-for-git-{version}-1.x86_64.rpm", image, f"{image}.zsync"},
        "package-flatpak": {f"asya-for-git-{version}-x86_64.flatpak"},
        "package-windows": {f"asya-for-git-{version}-x86_64-setup.exe"},
        "package-macos": {f"asya-for-git-{version}-universal.dmg"},
    }


def section(changelog: str, version: str) -> tuple[str, str]:
    """The day and the text of a version in CHANGELOG.md."""
    found = re.search(rf"^## \[{re.escape(version)}\] - (\d{{4}}-\d{{2}}-\d{{2}})\n(.*?)(?=^## |^\[[^\]]+\]: |\Z)", changelog, re.MULTILINE | re.DOTALL)
    if not found or not found[2].strip():
        raise ReleaseError(f"CHANGELOG.md has no section `## [{version}] - <day>` with text")
    return found[1], found[2].strip() + "\n"


def check(tag: str, root: Path = ROOT) -> None:
    version = tag.removeprefix("v")
    if not VERSION.fullmatch(version) or tag != f"v{version}":
        raise ReleaseError(f"{tag} is not vX.Y.Z")
    wrong = []
    named = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    if named != version:
        wrong.append(f"Cargo.toml has {named}")
    for package in tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))["package"]:
        if package["name"].startswith("asya-for-git") and package["version"] != version:
            wrong.append(f"Cargo.lock has {package['name']} {package['version']}")
    day, _ = section((root / "CHANGELOG.md").read_text(encoding="utf-8"), version)
    metainfo = ElementTree.parse(root / "packaging" / "share" / "io.github.dogusp.asya-for-git.metainfo.xml").find("releases/release")
    if (metainfo.get("version"), metainfo.get("date")) != (version, day):
        wrong.append(f"the AppStream data begins with {metainfo.get('version')} of {metainfo.get('date')}, CHANGELOG.md says {day}")
    if wrong:
        raise ReleaseError("; ".join(wrong))


def git_version() -> str:
    """The version of the Git that is shipped."""
    return re.search(r"/git-([0-9.]+)\.tar", (HERE / "pins" / "git-sources.txt").read_text(encoding="utf-8"))[1]


def notes(version: str, root: Path = ROOT) -> str:
    return section((root / "CHANGELOG.md").read_text(encoding="utf-8"), version)[1] + ABOUT.format(version=version, git=git_version())


def checksum(file: Path) -> str:
    with file.open("rb") as opened:
        return hashlib.file_digest(opened, "sha256").hexdigest()


def take_packages(version: str, packages: Path, out: Path) -> None:
    """The packages, and nothing else: each has to be what its job wrote the checksum of."""
    for folder, wanted in packages_of(version).items():
        lines = (packages / folder / "SHA256SUMS").read_text(encoding="utf-8").split("\n")
        # A star stands before the name where Windows wrote it.
        sums = {name.lstrip("*"): found for found, name in (line.split(maxsplit=1) for line in map(str.strip, lines) if line)}
        there = {file.name for file in (packages / folder).iterdir()} - {"SHA256SUMS"}
        if there != wanted or sums.keys() != wanted:
            raise ReleaseError(f"{folder} has {sorted(there)} and checksums of {sorted(sums)}, and not {sorted(wanted)}")
        for name in wanted:
            if checksum(packages / folder / name) != sums[name]:
                raise ReleaseError(f"{name} is not what was built")
            shutil.copyfile(packages / folder / name, out / name)


def listed(name: str) -> list[str]:
    lines = (HERE / "pins" / f"{name}.txt").read_text(encoding="utf-8").splitlines()
    return [line.split()[2] for line in lines if line and not line.startswith("#")]


def take_sources(sources: Path, out: Path) -> None:
    """The source of what the packages carry (licences/SOURCES.txt says so to everybody who has one)."""
    for name in listed("qt-sources") + listed("appimage-sources"):
        shutil.copyfile(sources / name, out / name)
    # Many small ones: as one file.
    top = f"git-sources-{git_version()}"
    with tarfile.open(out / f"{top}.tar", "w") as archive:
        archive.add(HERE / "pins" / "git-sources.txt", f"{top}/README.txt")
        for name in sorted(listed("git-sources")):
            archive.add(sources / name, f"{top}/{name}")


def collect(version: str, packages: Path, sources: Path, out: Path) -> None:
    out.mkdir(parents=True)
    take_packages(version, packages, out)
    subprocess.run([HERE / "fetch.sh", sources, "qt-sources", "git-sources", "appimage-sources"], check=True)
    take_sources(sources, out)
    lines = [f"{checksum(file)}  {file.name}\n" for file in sorted(out.iterdir())]
    (out / "SHA256SUMS").write_text("".join(lines), encoding="utf-8")
    print("".join(lines), end="")


def main(arguments: list[str]) -> int:
    try:
        match arguments:
            case ["check", tag]:
                check(tag)
            case ["notes", version]:
                print(notes(version), end="")
            case ["collect", version, packages, sources, out]:
                collect(version, Path(packages), Path(sources), Path(out))
            case _:
                print(__doc__, file=sys.stderr)
                return 2
    except (ReleaseError, KeyError, OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"release.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
