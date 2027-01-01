#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Collects the licence texts of what a package carries. A part without a text stops the build: a package without one must not go out.

    licences.py ours <folder>                                 our own, the fonts', and where the sources are
    licences.py crates <folder> <target>...                   the Rust libraries in our programs, for these targets of Rust
    licences.py qt <Qt> <its sources> <folder>                Qt's, from its own lists of its parts (SPDX) and its sources
    licences.py git <windows|macos> <downloads> <folder>      those of the Git we ship (packaging/git.sh)

`crates` asks cargo, offline when CARGO_NET_OFFLINE says so. Tests: python3 -I -m unittest discover -s packaging/tests
"""

from __future__ import annotations

import fnmatch
import json
import posixpath
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
PROGRAMS = ("asya-for-git", "asya-for-git-helper")
# Words of an SPDX expression that are no licence.
NO_LICENCE = {"AND", "OR", "WITH", "NONE", "NOASSERTION"}
IS_TEXT = re.compile(r"(licen[cs]es?|copying|copyright|notice|unlicense|patents)([-_.].*)?", re.IGNORECASE)
# `license.rs` is a program.
NO_TEXT = {".rs", ".c", ".h", ".py", ".go", ".json", ".toml"}


class LicenceError(Exception):
    """A package can't be made like this; the message says why."""


# --- the Rust libraries


def shipped(metadata: dict, programs: tuple[str, ...]) -> set[str]:
    """The ids of the packages that are built into the programs or run while they are built, from `cargo metadata`. What only tests use is left out."""
    names = {package["id"]: package["name"] for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    waiting = [node for node in nodes if names[node] in programs]
    if len(waiting) != len(programs):
        raise LicenceError(f"cargo doesn't know all of {', '.join(programs)}")
    found: set[str] = set()
    while waiting:
        node = waiting.pop()
        if node in found:
            continue
        found.add(node)
        # Build scripts write code into the programs, so theirs count too.
        waiting += [dep["pkg"] for dep in nodes[node]["deps"] if any(kind["kind"] != "dev" for kind in dep["dep_kinds"])]
    return found


def satisfied(expression: str, allowed: set[str]) -> bool:
    """Whether an SPDX expression can be met with these licences, as cargo-deny sees it. The older form with a slash means OR."""
    waiting = re.findall(r"[()]|[^\s()]+", expression.replace("/", " OR "))

    def one() -> bool:
        if not waiting:
            raise LicenceError(f"not a licence: {expression!r}")
        word = waiting.pop(0)
        if word == "(":
            inside = either()
            if not waiting or waiting.pop(0) != ")":
                raise LicenceError(f"not a licence: {expression!r}")
            return inside
        if waiting and waiting[0] == "WITH":
            word = " ".join([word, waiting.pop(0), waiting.pop(0) if waiting else ""])
        return word in allowed

    def both() -> bool:
        result = one()
        while waiting and waiting[0] == "AND":
            waiting.pop(0)
            result = one() and result
        return result

    def either() -> bool:
        result = both()
        while waiting and waiting[0] == "OR":
            waiting.pop(0)
            result = both() or result
        return result

    answer = either()
    if waiting:
        raise LicenceError(f"not a licence: {expression!r}")
    return answer


def without_text(text: str) -> list[tuple[str, list[str]]]:
    """licences/crates-without-text.txt: each file with the names it is for."""
    lines = [line.split() for line in text.splitlines() if line and not line.startswith("#")]
    return [(file, names) for file, *names in lines]


def texts_of_crate(package: dict, families: list[tuple[str, list[str]]], texts: Path) -> dict[str, str]:
    """The licence texts in a crate, those of code of others in its folders too; for one that brings none, the one that was looked up for it. There is no
    general text instead: it would lack the names of the authors, and nobody would know."""
    folder = Path(package["manifest_path"]).parent
    files = {file for file in folder.rglob("*") if file.is_file() and IS_TEXT.fullmatch(file.name) and file.suffix not in NO_TEXT}
    if package.get("license_file"):
        files.add((folder / package["license_file"]).resolve())
    found = {}
    for file in sorted(files):
        name = file.relative_to(folder).as_posix() if file.is_relative_to(folder) else file.name
        found[name] = file.read_text(encoding="utf-8", errors="replace").strip()
    # One inside of a folder is for that folder alone.
    if any("/" not in name and text for name, text in found.items()) or (package.get("license_file") and any(found.values())):
        return {name: text for name, text in found.items() if text}
    for file, names in families:
        if any(fnmatch.fnmatchcase(package["name"], name) for name in names):
            return found | {file: (texts / file).read_text(encoding="utf-8").strip()}
    raise LicenceError(f"{package['name']} {package['version']} ({package['license']}) brings no licence text. Look for it at {package.get('repository')}, and "
                       "enter it in packaging/licences/crates-without-text.txt")


def rust_list(chosen: list[dict], families: list[tuple[str, list[str]]], texts: Path) -> str:
    """The list of the crates, then each text once, with the crates it is for: most have one of a few."""
    lines = ["The Rust libraries in Asya for Git, each with its licence. https://crates.io has the source of each. The licences of Rust's own library are in",
             "rust-standard-library.html.", ""]
    lines += [f"{package['name']} {package['version']}  {package['license'] or 'see below'}" for package in chosen]
    groups: dict[str, tuple[str, list[str]]] = {}
    for package in chosen:
        for name, text in texts_of_crate(package, families, texts).items():
            groups.setdefault(" ".join(text.split()), (text, []))[1].append(f"{package['name']} {package['version']}: {name}")
    for text, names in groups.values():
        lines += ["", "=" * 78, *names, "=" * 78, "", text]
    return "\n".join(lines) + "\n"


def unused(families: list[tuple[str, list[str]]], chosen: list[dict]) -> list[str]:
    """The files in crates-without-text.txt that no crate needs any more."""
    return [file for file, names in families if not any(fnmatch.fnmatchcase(package["name"], name) for name in names for package in chosen)]


def crates(folder: Path, targets: list[str]) -> None:
    packages: dict[str, dict] = {}
    for target in targets:
        answer = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target], check=True, cwd=ROOT,
                                stdout=subprocess.PIPE).stdout
        metadata = json.loads(answer)
        ids = shipped(metadata, PROGRAMS)
        # What has no source is ours.
        packages.update((package["id"], package) for package in metadata["packages"] if package["id"] in ids and package["source"])
    chosen = sorted(packages.values(), key=lambda package: (package["name"], package["version"]))
    # The same rule as `cargo deny check`, over exactly what is shipped.
    allowed = set(tomllib.loads((ROOT / "deny.toml").read_text(encoding="utf-8"))["licenses"]["allow"])
    refused = [f"{package['name']} ({package['license']})" for package in chosen if not package["license"] or not satisfied(package["license"], allowed)]
    if refused:
        raise LicenceError(f"deny.toml doesn't allow {', '.join(refused)}")
    families = without_text((HERE / "licences" / "crates-without-text.txt").read_text(encoding="utf-8"))
    # Only with the crates of all three systems is it known that one is not needed.
    if all(any(system in target for target in targets) for system in ("linux", "windows", "apple")) and (left := unused(families, chosen)):
        raise LicenceError(f"crates-without-text.txt has {', '.join(left)}, which nothing needs")
    text = rust_list(chosen, families, HERE / "licences" / "crates")
    sysroot = subprocess.run(["rustc", "--print", "sysroot"], check=True, cwd=ROOT, stdout=subprocess.PIPE, text=True).stdout.strip()
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "rust-libraries.txt").write_text(text, encoding="utf-8")
    shutil.copyfile(Path(sysroot) / "share" / "doc" / "rust" / "COPYRIGHT-library.html", folder / "rust-standard-library.html")
    print(f"{len(chosen)} Rust libraries")


# --- Qt


def named_licences(lists: list[str]) -> set[str]:
    """The licences that Qt's lists name and don't have the text of themselves."""
    named: set[str] = set()
    inside: set[str] = set()
    for text in lists:
        for terms in re.findall(r"^PackageLicense(?:Concluded|Declared): (.*)$", text, re.MULTILINE):
            named |= set(re.findall(r"[^\s()]+", terms))
        inside |= set(re.findall(r"^LicenseID: (\S+)$", text, re.MULTILINE))
    return named - NO_LICENCE - inside


def parts_of(lists: list[str]) -> list[tuple[str, str, str]]:
    """Each part of Qt that its lists name: name, licences, and the place of its own notice in Qt's source, `qtbase/src/…`, if it has one."""
    parts = []
    for text in lists:
        for block in re.split(r"^(?=PackageName: )", text, flags=re.MULTILINE):
            name = re.match(r"PackageName: (\S+)", block)
            terms = " ".join(re.findall(r"^PackageLicense(?:Concluded|Declared): (.*)$", block, re.MULTILINE))
            folder = re.search(r"^\s*/src_dir/(\S+)/qt_attribution\.json$", block, re.MULTILINE)
            file = re.search(r"^\s*License file: (\S+)$", block, re.MULTILINE)
            if name:
                parts.append((name[1], terms, posixpath.normpath(f"{folder[1]}/{file[1]}") if folder and file else ""))
    return parts


def read_source(archive: Path, notices: set[str]) -> tuple[dict[str, bytes], dict[str, bytes]]:
    """From an archive of Qt's source: the texts in its folder LICENSES, and those of `notices` that it has."""
    texts: dict[str, bytes] = {}
    found: dict[str, bytes] = {}
    with tarfile.open(archive, "r:xz") as source:
        for member in source:
            top, *rest = member.name.split("/")
            # The top is called like qtbase-everywhere-src-6.12.1.
            place = "/".join([top.split("-")[0], *rest])
            is_text = len(rest) == 2 and rest[0] == "LICENSES" and rest[1].endswith(".txt")
            if member.isfile() and (is_text or place in notices):
                content = source.extractfile(member).read()
                (texts if is_text else found)[rest[1] if is_text else place] = content
    return texts, found


def qt(root: Path, sources: Path, folder: Path) -> None:
    lists = [file for file in sorted((root / "sbom").glob("*.spdx")) if not file.name.endswith(".source.spdx")]
    contents = [file.read_text(encoding="utf-8") for file in lists]
    named, parts = named_licences(contents), parts_of(contents)
    if not named:
        raise LicenceError(f"{root / 'sbom'}: {len(lists)} lists, and no licence in them")
    texts: dict[str, bytes] = {}
    notices: dict[str, bytes] = {}
    for archive in sorted(sources.glob("qt*-everywhere-src-*.tar.xz")):
        some, found = read_source(archive, {notice for _, _, notice in parts})
        texts.update(some)
        notices.update(found)
    # Some licences have no general text: then every part under one has to bring its own.
    under = {name: [notice for _, terms, notice in parts if name in re.findall(r"[^\s()]+", terms)] for name in named}
    general = {name for name in named if f"{name}.txt" in texts}
    missing = sorted(name for name in named - general if not under[name] or any(notice not in notices for notice in under[name]))
    if missing:
        raise LicenceError(f"no text for these licences of Qt: {', '.join(missing)}")
    (folder / "parts").mkdir(parents=True)
    # The LGPL adds to the GPL, so both go with it.
    for name in sorted(general | {"LGPL-3.0-only", "GPL-3.0-only"}):
        (folder / f"{name}.txt").write_bytes(texts[f"{name}.txt"])
    for file in lists:
        shutil.copyfile(file, folder / "parts" / file.name)
    for name, _, notice in parts:
        if notice in notices:
            (folder / "parts" / f"{name}.txt").write_bytes(notices[notice])
    print(f"Qt: {len(named)} licences of {len(parts)} parts")


# --- the Git we ship


def from_archive(archive: Path, folder: Path, wanted: re.Pattern[str]) -> int:
    """Writes the files of an archive whose path below its top matches, with that path. Returns how many."""
    count = 0
    with tarfile.open(archive) as source:
        for member in source:
            place = member.name.partition("/")[2]
            if not member.isfile() or not wanted.fullmatch(place) or ".." in place.split("/"):
                continue
            target = folder / place
            # A Windows without a program for files that have no ending would show nothing.
            target = target if target.suffix in {".txt", ".md"} else target.with_name(f"{target.name}.txt")
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(source.extractfile(member).read())
            count += 1
    return count


MINGW = "mingw-w64-ucrt-x86_64-"


def parts_of_mingit(table: str) -> dict[str, tuple[str, list[str]]]:
    """licences/mingit.txt: each part with the beginning of its source's name (empty: none is asked for) and its texts."""
    found = {}
    for line in table.splitlines():
        if line and not line.startswith("#"):
            part, source, *texts = line.split()
            if not texts:
                raise LicenceError(f"mingit.txt: {part} has no text")
            found[part.replace("mingw:", MINGW)] = ("" if source == "-" else source, texts)
    return found


def mingit(archive: Path, folder: Path) -> None:
    """Every part of the MinGit that is shipped has its licence text: in MinGit, where it stays, or here."""
    known = parts_of_mingit((HERE / "licences" / "mingit.txt").read_text(encoding="utf-8"))
    with zipfile.ZipFile(archive) as packed:
        inside = set(packed.namelist())
        versions = dict(line.split() for line in packed.read("etc/package-versions.txt").decode().splitlines() if line.strip())
    if versions.keys() != known.keys():
        raise LicenceError(f"mingit.txt: missing {sorted(versions.keys() - known.keys())}, not in MinGit {sorted(known.keys() - versions.keys())}")
    folder.mkdir(parents=True, exist_ok=True)
    lines = ["The parts of the Git in this package (MinGit of Git for Windows) and their licences. Paths with git\\ are in the folder of the program; the others",
             "are beside this file. The source of what is under the GNU GPL or LGPL: SOURCES.txt.", ""]
    for part, (_, texts) in known.items():
        places = []
        for text in texts:
            if text.startswith("+"):
                own = text[1:]
                shutil.copyfile(ROOT / "LICENSE" if own == "GPL-3.0.txt" else HERE / "licences" / "git" / own, folder / own)
                places.append(own)
            elif text in inside:
                places.append("git\\" + text.replace("/", "\\"))
            else:
                raise LicenceError(f"{part}: {text} is not in MinGit")
        lines.append(f"{part} {versions[part]}: {', '.join(places)}")
    (folder / "parts-of-MinGit.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def git(system: str, downloads: Path, folder: Path) -> None:
    everything = re.compile(r"(.*/)?" + IS_TEXT.pattern, re.IGNORECASE)
    for archive in sorted(downloads.glob("git-lfs-*.tar.gz")):
        if from_archive(archive, folder / "git-lfs", everything) == 0:
            raise LicenceError(f"{archive.name} has no licence text")
    # Git LFS is written in Go, whose own library is in the program.
    shutil.copyfile(HERE / "licences" / "git" / "Go.txt", folder / "git-lfs" / "Go.txt")
    if system == "windows":
        mingit(downloads / "mingit.zip", folder / "git")
        return
    (archive,) = downloads.glob("git-2.*.tar.xz")
    if from_archive(archive, folder / "git", re.compile(r"COPYING|LGPL-2\.1|reftable/LICENSE|sha1dc/LICENSE\.txt")) != 4:
        raise LicenceError(f"{archive.name} has not the licence texts that were expected")


def ours(folder: Path) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(ROOT / "LICENSE", folder / "asya-for-git.txt")
    shutil.copyfile(ROOT / "app" / "resources" / "fonts" / "LICENCE.txt", folder / "Ubuntu-Sans.txt")
    shutil.copyfile(HERE / "licences" / "SOURCES.txt", folder / "SOURCES.txt")


def main(arguments: list[str]) -> int:
    try:
        match arguments:
            case ["ours", folder]:
                ours(Path(folder))
            case ["crates", folder, _, *_]:
                crates(Path(folder), arguments[2:])
            case ["qt", root, sources, folder]:
                qt(Path(root), Path(sources), Path(folder))
            case ["git", "windows" | "macos" as system, downloads, folder]:
                git(system, Path(downloads), Path(folder))
            case _:
                print(__doc__, file=sys.stderr)
                return 2
    except (LicenceError, KeyError, OSError, ValueError, subprocess.CalledProcessError, tarfile.TarError, zipfile.BadZipFile) as error:
        print(f"licences.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
