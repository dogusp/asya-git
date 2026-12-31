#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Lays the folder out that the .deb, the .rpm and the AppImage wrap: the programs, the parts of Qt that the window uses, and the libraries that
not every computer has.

    lay_out.py <Qt> <the app's QML> <folder with the programs> <folder to fill>

It has Qt's own order (bin, lib, plugins, qml), so that Qt finds everything from the place of its libraries, wherever the folder stands. Which QML
modules there are says qmlimportscanner, Qt's own tool; which libraries, what each file is linked to. One that libraries.txt doesn't name stops it:
whether a library is carried is decided, not found out by a user whose computer doesn't have it. Beside the folder it writes depends.txt, for the .deb.

Tests: python3 -I -m unittest discover -s packaging/tests
"""

from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
LICENCES = HERE.parent / "licences" / "linux"
PROGRAMS = ("asya-for-git", "asya-for-git-helper")
# How the window's program finds the libraries (build.sh links it so). The old kind, DT_RPATH: it counts for what the carried libraries need in turn
# as well, and is no variable, so nothing that Asya for Git starts, Git above all, ever sees a library of ours.
OWN_PLACE = "$ORIGIN/../lib"

# Those that are loaded by a name and that no library names.
PLUGINS = (
    "platforms/libqwayland.so",
    "platforms/libqxcb.so",
    # For the tests of the packages.
    "platforms/libqoffscreen.so",
    "wayland-shell-integration/libxdg-shell.so",
    "wayland-graphics-integration-client/libdmabuf-server.so",
    "wayland-graphics-integration-client/libdrm-egl-server.so",
    "wayland-graphics-integration-client/libqt-plugin-wayland-egl.so",
    "xcbglintegrations/libqxcb-egl-integration.so",
    "xcbglintegrations/libqxcb-glx-integration.so",
    # Accents typed with two keys, and input methods.
    "platforminputcontexts/libcomposeplatforminputcontextplugin.so",
    "platforminputcontexts/libibusplatforminputcontextplugin.so",
    # Our icons, and people's pictures from the services.
    "imageformats/libqgif.so",
    "imageformats/libqico.so",
    "imageformats/libqjpeg.so",
    "imageformats/libqsvg.so",
)
# Not here on purpose: `tls` and `networkinformation` (Qt is kept from the network, app/shims/start.cpp) and `platformthemes` (the app looks the same
# on every desktop).

# Styles that QtQuick.Controls offers and the app, which draws its own, never chooses.
OTHER_STYLES = {"Fusion", "FluentWinUI3", "Imagine", "Material", "Universal", "macOS", "iOS", "Windows"}


class LayOutError(Exception):
    """It can't be laid out like this; the message says why."""


def table(text: str) -> dict[str, tuple[str, str]]:
    """libraries.txt: each library with whether it is of the system or carried, and its Debian package."""
    found = {}
    for line in text.splitlines():
        if not line or line.startswith("#"):
            continue
        kind, name, *package = line.split(maxsplit=2)
        if kind not in {"system", "carry"} or (kind == "system") != bool(package):
            raise LayOutError(f"libraries.txt: {line}")
        found[name] = (kind, package[0] if package else "")
    return found


def dynamic(output: str) -> tuple[list[str], str]:
    """The libraries a file needs, and its DT_RPATH, from `readelf --dynamic --wide`."""
    def values(tag: str) -> list[str]:
        return re.findall(rf"\({tag}\)[^\[\n]*\[(.*)\]$", output, re.MULTILINE)
    return values("NEEDED"), ":".join(values("RPATH"))


def dynamic_of(file: Path) -> tuple[list[str], str]:
    return dynamic(subprocess.run(["readelf", "--dynamic", "--wide", file], check=True, stdout=subprocess.PIPE, text=True).stdout)


def is_elf(file: Path) -> bool:
    with file.open("rb") as opened:
        return opened.read(4) == b"\x7fELF"


def is_wanted(module: Path) -> bool:
    """Whether a QML module goes along, by its folder below Qt's."""
    return not OTHER_STYLES & set(module.parts) and "QtTest" not in module.parts


def qml_modules(root: Path, qml: Path) -> list[Path]:
    """The folders, below Qt's, of the QML modules that the app imports and those that these import."""
    scanner = [root / "libexec" / "qmlimportscanner", "-rootPath", qml, "-importPath", root / "qml"]
    entries = json.loads(subprocess.run(scanner, check=True, stdout=subprocess.PIPE).stdout)
    places = {Path(entry["path"]).resolve() for entry in entries if entry.get("path")}
    # The app's own module is inside of its program.
    below = {place.relative_to(root) for place in places if place.is_relative_to(root / "qml")}
    return sorted(module for module in below if is_wanted(module))


def system_library(name: str) -> Path:
    listed = subprocess.run(["ldconfig", "-p"], check=True, stdout=subprocess.PIPE, text=True).stdout
    for line in listed.splitlines():
        found = re.match(r"\s*(\S+) \(libc6,x86-64[^)]*\) => (/\S+)$", line)
        if found and found[1] == name:
            return Path(found[2]).resolve()
    raise LayOutError(f"{name} is not installed here")


def write_licences(carried: dict[str, Path], folder: Path) -> None:
    """The licences of the libraries from Rocky Linux, asked of rpm, and those that have to be written down by us."""
    lines = []
    packages = {}
    for name, file in sorted(carried.items()):
        form = "%{NAME}\n%{VERSION}-%{RELEASE}\n%{LICENSE}\n%{SOURCERPM}\n"
        package, version, licence, source = subprocess.run(["rpm", "-qf", "--qf", form, file], check=True, stdout=subprocess.PIPE,
                                                           text=True).stdout.splitlines()[:4]
        listed = subprocess.run(["rpm", "-q", "--licensefiles", package], check=True, stdout=subprocess.PIPE, text=True).stdout
        packages[package] = (source, [Path(line) for line in listed.splitlines() if Path(line).is_file()])
        lines.append(f"{name}: {package} {version} ({licence}), Rocky Linux 9\n")
    for package, (source, texts) in packages.items():
        # Of several packages from one source, only one may have the texts.
        texts = texts or [text for other, found in packages.values() if other == source for text in found]
        target = folder / "libraries" / package
        target.mkdir(parents=True)
        instead = LICENCES / f"{package}.txt"
        if not texts and not instead.is_file():
            raise LayOutError(f"the package {package} has no licence text, and {LICENCES} neither")
        for text in texts or [instead]:
            shutil.copyfile(text, target / f"{text.name.removesuffix('.txt')}.txt")
    (folder / "libraries.txt").write_text("".join(lines), encoding="utf-8")
    shutil.copyfile(LICENCES / "icu.txt", folder / "ICU.txt")


def lay_out(root: Path, qml: Path, programs: Path, out: Path) -> None:
    known = table((HERE / "libraries.txt").read_text(encoding="utf-8"))

    def take(source: Path, place: str) -> Path:
        target = out / place
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
        return target

    for name in PROGRAMS:
        take(programs / name, f"bin/{name}")
    if dynamic_of(out / "bin" / PROGRAMS[0])[1] != OWN_PLACE:
        raise LayOutError(f"{PROGRAMS[0]} doesn't look for its libraries beside itself")
    for name in PLUGINS:
        take(root / "plugins" / name, f"plugins/{name}")
    modules = qml_modules(root, qml)
    if not modules:
        raise LayOutError("qmlimportscanner found no module of Qt")
    for module in modules:
        for file in sorted((root / module).iterdir()):
            # The types are for tools.
            if file.is_file() and file.suffix != ".qmltypes":
                take(file, str(module / file.name))

    carried: dict[str, Path] = {}
    seen: set[str] = set()
    waiting = [file for file in sorted(out.rglob("*")) if file.is_file() and is_elf(file)]
    while waiting:
        for name in dynamic_of(waiting.pop())[0]:
            if name in seen:
                continue
            seen.add(name)
            if (root / "lib" / name).is_file():
                waiting.append(take(root / "lib" / name, f"lib/{name}"))
            elif known.get(name, ("", ""))[0] == "carry":
                carried[name] = system_library(name)
                waiting.append(take(carried[name], f"lib/{name}"))
    outside = {name for name in seen if not (root / "lib" / name).is_file()}
    if outside != known.keys():
        raise LayOutError(f"libraries.txt: missing {sorted(outside - known.keys())}, not needed {sorted(known.keys() - outside)}")
    depends = sorted({known[name][1] for name in outside if known[name][0] == "system"})
    (out.parent / "depends.txt").write_text(", ".join(depends) + "\n", encoding="utf-8")
    write_licences(carried, out / "licences")
    print(f"{len(modules)} QML modules, {len(outside)} libraries that are not Qt's, {len(carried)} of them carried")


def main(arguments: list[str]) -> int:
    if len(arguments) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    try:
        lay_out(*(Path(argument).resolve() for argument in arguments))
    except (LayOutError, OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"lay_out.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
