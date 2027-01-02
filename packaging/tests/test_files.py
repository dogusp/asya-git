"""What the workflows and the packages must not lose: python3 -I -m unittest discover -s packaging/tests"""

import hashlib
import importlib.util
import json
import os
import plistlib
import re
import subprocess
import tarfile
import tempfile
import tomllib
import unittest
import zipfile
import xml.etree.ElementTree as ElementTree
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PACKAGING = ROOT / "packaging"
APP_ID = "io.github.dogusp.asya-for-git"


def load(place):
    spec = importlib.util.spec_from_file_location(Path(place).stem, PACKAGING / place)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


licences = load("licences.py")
lay_out = load("linux/lay_out.py")
crates = load("flatpak/crates.py")
newer = load("newer.py")
release = load("release.py")


def pins(name):
    lines = (PACKAGING / "pins" / f"{name}.txt").read_text(encoding="utf-8").splitlines()
    return [line.split() for line in lines if line and not line.startswith("#")]


class Workflows(unittest.TestCase):
    def files(self):
        files = sorted((ROOT / ".github" / "workflows").glob("*.y*ml"))
        self.assertTrue(files)
        return [(file.name, file.read_text(encoding="utf-8")) for file in files]

    def test_nothing_runs_for_a_pull_request(self):
        for name, text in self.files():
            code = re.sub(r"#.*", "", text)
            self.assertNotRegex(code, r"pull_request|merge_group|issue_comment|workflow_run", name)

    def test_every_action_is_pinned_by_its_commit(self):
        for name, text in self.files():
            for action in re.findall(r"uses:\s*(\S+)", text):
                self.assertRegex(action, r"^(\./|[\w./-]+@[0-9a-f]{40}$)", name)

    def test_every_job_has_a_limit_and_the_workflow_only_reads(self):
        for name, text in self.files():
            jobs = text.split("\njobs:\n")[1]
            self.assertEqual(len(re.findall(r"^    runs-on:", jobs, re.MULTILINE)), len(re.findall(r"^    timeout-minutes:", jobs, re.MULTILINE)), name)
            self.assertIn("\npermissions:\n  contents: read\n", text, name)


    def test_a_release_is_built_on_no_machine_of_our_own(self):
        texts = dict(self.files())
        self.assertIn("uses: ./.github/workflows/packages.yml\n    with:\n      only_github: true\n", texts["release.yml"])
        for name, text in texts.items():
            for machine in re.findall(r"runs-on: (.*)", text):
                if "vars." in machine:
                    self.assertTrue(name == "packages.yml" and machine.startswith("${{ !inputs.only_github && "), (name, machine))
                self.assertNotIn("self-hosted", machine, name)

    def test_a_release_is_only_a_draft_and_only_by_hand(self):
        text = dict(self.files())["release.yml"]
        self.assertRegex(text, r"\non:\n  workflow_dispatch:\n    inputs:")
        self.assertEqual(text.count("gh release create"), 1)
        self.assertRegex(text, r"gh release create [^\n]*--draft --verify-tag")
        for name, other in self.files():
            self.assertNotRegex(other, r"gh release (edit|upload)|git push|git tag|--draft=false", name)
            self.assertEqual(len(re.findall(r": write\b", other)), 1 if name == "release.yml" else 0, name)

    def test_only_the_signing_has_secrets(self):
        for name, text in self.files():
            for job in re.split(r"^(?=  [\w-]+:$)", text.split("\njobs:\n")[1], flags=re.MULTILINE):
                if "secrets." in job:
                    self.assertEqual(name, "release.yml")
                    self.assertTrue(job.startswith("  macos-sign:"), job[:30])
                    self.assertNotIn("cargo", job)


class Pins(unittest.TestCase):
    def test_every_download_has_a_checksum_and_a_safe_address(self):
        lists = sorted((PACKAGING / "pins").glob("*.txt"))
        for file in lists:
            if file.stem == "mingit-parts":
                continue
            lines = pins(file.stem)
            self.assertTrue(lines, file.name)
            for line in lines:
                self.assertEqual(len(line), 3, line)
                checksum, address, name = line
                self.assertRegex(checksum, r"^[0-9a-f]{64}$")
                self.assertTrue(address.startswith("https://"), address)
                self.assertRegex(name, r"^[\w.+-]+$")
            self.assertEqual(len({line[2] for line in lines}), len(lines), file.name)

    def test_rust_is_of_one_version(self):
        ours = tomllib.loads((ROOT / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
        self.assertRegex(ours, r"^\d+\.\d+\.\d+$")
        self.assertIn(f"\nARG RUST={ours}\n", (PACKAGING / "linux" / "Containerfile").read_text(encoding="utf-8"))

    def test_qt_is_of_one_version(self):
        for name in ("qt-linux", "qt-windows", "qt-macos", "qt-sources"):
            for _, address, _ in pins(name):
                if "icu-linux" not in address:
                    self.assertIn("6.12.1", address)
        self.assertIn("bundled(qt6-qtbase) = 6.12.1", (PACKAGING / "linux" / "asya-for-git.spec").read_text(encoding="utf-8"))

    def test_git_is_of_one_version_and_its_source_is_offered(self):
        def git(name, form):
            return {found[1] for _, address, _ in pins(name) if (found := re.search(form, address))}
        self.assertEqual(git("git-windows", r"MinGit-(\d+\.\d+\.\d+)"), git("git-macos", r"dugite-native-v(\d+\.\d+\.\d+)"))
        self.assertEqual(git("git-windows", r"MinGit-(\d+\.\d+\.\d+)"), git("git-sources", r"/git-(\d+\.\d+\.\d+)\.tar"))
        self.assertEqual(git("git-windows", r"git-lfs-v(\d\S+)\.tar"), git("git-sources", r"git-lfs-v(\d\S+)\.tar"))

    def test_the_source_of_each_part_of_mingit_under_the_gpl_is_offered(self):
        parts = dict(line.split() for line in (PACKAGING / "pins" / "mingit-parts.txt").read_text(encoding="utf-8").splitlines() if line)
        offered = " ".join(file for _, _, file in pins("git-sources"))
        for part in ("bash", "coreutils", "dash", "gawk", "grep", "sed"):
            # `1~` counts the times a version was numbered anew; it is not in the names of the files.
            self.assertIn(f"msys2-{part}-{re.sub(r'^[0-9]+~', '', parts[part])}.", offered)


class Shared(unittest.TestCase):
    def test_the_versions_and_names_agree(self):
        version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
        metainfo = ElementTree.parse(PACKAGING / "share" / f"{APP_ID}.metainfo.xml").getroot()
        self.assertEqual(metainfo.find("releases/release").get("version"), version)
        self.assertEqual(metainfo.findtext("id"), APP_ID)
        system = (ROOT / "crates" / "system" / "src" / "lib.rs").read_text(encoding="utf-8")
        self.assertIn(f'"{APP_ID}"', system)
        desktop = (PACKAGING / "share" / f"{APP_ID}.desktop").read_text(encoding="utf-8")
        self.assertIn(f"\nIcon={APP_ID}\n", desktop)
        single = (ROOT / "crates" / "system" / "src" / "single.rs").read_text(encoding="utf-8")
        self.assertIn('SCHEME: &str = "asya-for-git"', single)
        self.assertIn("\nMimeType=x-scheme-handler/asya-for-git;\n", desktop)


    def test_each_system_knows_our_addresses(self):
        plist = plistlib.loads((PACKAGING / "macos" / "Info.plist").read_bytes())
        self.assertEqual(plist["CFBundleIdentifier"], APP_ID)
        self.assertEqual(plist["CFBundleURLTypes"][0]["CFBundleURLSchemes"], ["asya-for-git"])
        installer = (PACKAGING / "windows" / "asya-for-git.iss").read_text(encoding="utf-8")
        self.assertIn(f'#define Id "{APP_ID}"', installer)
        self.assertIn('ValueName: "URL Protocol"', installer)
        self.assertIn("PrivilegesRequired=lowest", installer)

    def test_the_command_for_the_terminal_comes_where_the_others_look_for_it(self):
        place = "Contents/Resources/bin/asya-for-git"
        script = PACKAGING / "macos" / "asya-for-git"
        self.assertTrue(script.stat().st_mode & 0o111)
        self.assertIn(f"own%/{place}", script.read_text(encoding="utf-8"))
        system = (ROOT / "crates" / "system" / "src" / "command_line" / "place.rs").read_text(encoding="utf-8")
        self.assertIn(f'SCRIPT: &str = "{place}"', system)
        self.assertIn('"$contents/Resources/bin/asya-for-git"', (PACKAGING / "macos" / "build.sh").read_text(encoding="utf-8"))
        build = (PACKAGING / "windows" / "build.sh").read_text(encoding="utf-8")
        self.assertIn('/launcher/release/asya-for-git-launcher.exe" "$bundle/bin/asya-for-git.exe"', build)
        # It lies there alone, and the folder it is started in can be a stranger's.
        for flag in ("-C target-feature=+crt-static", "-C link-arg=/DEPENDENTLOADFLAG:0x800"):
            self.assertRegex(build, re.escape(flag) + r'[^\n]*CARGO_TARGET_DIR=[^\n]*/target/launcher"[^\n]*\\\n +cargo build [^\n]*asya-for-git-launcher')

    def test_the_installer_keeps_the_path_of_the_user(self):
        installer = (PACKAGING / "windows" / "asya-for-git.iss").read_text(encoding="utf-8")
        self.assertIn("\nChangesEnvironment=yes\n", installer)
        # Nothing but the two procedures, which read it before they write.
        self.assertNotRegex(installer, r'Root: [^\n]*Subkey: "Environment"')
        written = re.findall(r"Reg(\w+)\(HKCU, 'Environment', 'Path', ?(.*?)\)", installer)
        self.assertEqual(written, [("QueryStringValue", "Path"), ("WriteStringValue", "Longer"), ("WriteExpandStringValue", "Longer"), ("WriteStringValue", "Path")])
        # "Not there" is only what a list of all values says. These answer the same when they could not look.
        self.assertNotIn("RegValueExists(HKCU, 'Environment'", installer)
        self.assertIn("RegGetValueNames(HKCU, 'Environment', Names)", installer)
        # It is read whole or not at all: an update and a removal go through the same way.
        self.assertEqual(installer.count("AddToPath("), 2)
        # The procedure, the removal, and the old entry once the program is in another folder.
        self.assertEqual(installer.count("TakeFromPath("), 3)
        # That it was added is written down after it was, or an installation that was interrupted would never add it.
        self.assertRegex(installer, r"if not AddToPath\(Folder\) then\n +Exit;\n +RegWriteStringValue\(HKCU, OurKey, InPath,")

    def test_the_command_of_a_mac_starts_the_app_and_refuses_the_rest(self):
        if os.name != "posix":
            self.skipTest("a script for Unix")
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            contents = root / "Asya for Git.app" / "Contents"
            opener = root / "open"
            for place, text in (
                (contents / "MacOS" / "asya-for-git", 'echo "the app $*"'),
                (opener, 'printf "%s\\n" "$@"'),
                (contents / "Resources" / "bin" / "asya-for-git",
                 (PACKAGING / "macos" / "asya-for-git").read_text(encoding="utf-8").replace("/usr/bin/open", f"'{opener}'")),
            ):
                place.parent.mkdir(parents=True, exist_ok=True)
                place.write_text(text if text.startswith("#!") else f"#!/bin/sh\n{text}\n", encoding="utf-8")
                place.chmod(0o755)
            (root / "a b").mkdir()
            (root / "commands").mkdir()
            command = root / "commands" / "asya-for-git"
            command.symlink_to(contents / "Resources" / "bin" / "asya-for-git")

            def run(*words, program=command):
                done = subprocess.run([program, *words], cwd=root, capture_output=True, encoding="utf-8", timeout=30, check=False)
                return done.returncode, done.stdout.splitlines() or bool(done.stderr)
            app = str(root / "Asya for Git.app")
            self.assertEqual(run(), (0, ["-a", app]))
            self.assertEqual(run("a b"), (0, ["-a", app, f"{root}/a b"]))
            self.assertEqual(run(f"{root}/a b"), (0, ["-a", app, f"{root}/a b"]))
            address = "https://git.example/lamp.git?a=1&b=$(x)"
            self.assertEqual(run(address), (0, ["-n", "-a", app, "--args", address]))
            self.assertEqual(run("--version"), (0, ["the app --version"]))
            for words in (("--help",), ("",), ("a b", "a b")):
                self.assertEqual(run(*words), (2, True), words)
            self.assertEqual(run("not there"), (1, True))
            alone = root / "alone"
            alone.write_bytes(command.read_bytes())
            alone.chmod(0o755)
            self.assertEqual(run(program=alone), (1, True))

    def test_the_flatpak_has_the_qt_of_the_others_and_nothing_hidden(self):
        manifest = (PACKAGING / "flatpak" / f"{APP_ID}.yml").read_text(encoding="utf-8")
        self.assertIn(f"runtime-version: '{'.'.join(re.findall('[0-9]+', pins('qt-sources')[0][2])[:2])}'", manifest)
        given = set(re.findall(r"^  - --(?:socket|share|device|filesystem|talk-name)=(\S+)$", manifest, re.MULTILINE))
        written = (PACKAGING / "flatpak" / "permissions.txt").read_text(encoding="utf-8").splitlines()
        self.assertEqual({line.removesuffix(" talk").split(" ")[-1] for line in written}, given)


class Flatpak(unittest.TestCase):
    def test_every_crate_comes_with_its_checksum(self):
        ours = {"name": "asya-for-git", "version": "1.0.0"}
        one = {"name": "one", "version": "1.2.3+4", "source": crates.CRATES_IO, "checksum": "a" * 64}
        archive, mark, settings = crates.sources({"package": [ours, one]})
        self.assertEqual((archive["url"], archive["sha256"]), ("https://static.crates.io/crates/one/one-1.2.3+4.crate", "a" * 64))
        self.assertEqual(json.loads(mark["contents"])["package"], "a" * 64)
        self.assertEqual((archive["dest"], settings["dest"]), ("cargo/vendor/one-1.2.3+4", "cargo"))
        for wrong in (one | {"source": "git+https://example.org/one"}, one | {"name": "../one"}, one | {"checksum": "b"}):
            with self.assertRaises(crates.LockError):
                crates.sources({"package": [wrong]})


class Newer(unittest.TestCase):
    def test_versions_are_compared_by_number(self):
        def made(tag, trial=False):
            return {"tag_name": tag, "prerelease": trial, "draft": False}
        releases = [made("v2.9.0.windows.1"), made("v2.56.1.windows.2"), made("v2.98.0-rc1.windows.1", True), made("continuous")]
        self.assertEqual(newer.newest(releases), "v2.56.1.windows.2")

    def test_our_own_lists_name_what_is_looked_for(self):
        for _, name, project, _ in newer.SHIPPED:
            self.assertRegex(newer.tag_of((PACKAGING / "pins" / f"{name}.txt").read_text(encoding="utf-8"), project), r"^v\d")

    def test_a_hole_counts_until_ours_mends_it(self):
        def hole(day, mended):
            return {"published_at": f"2026-11-{day}T00:00:00Z", "vulnerabilities": [{"patched_versions": mended}]}
        since = "2026-11-10T00:00:00Z"
        ours = "v2.56.1.windows.2"
        self.assertEqual(newer.holes([hole("09", None), hole("11", "2.55.1, 2.56.1")], ours, since), [])
        for mended in (None, "", "2.56.10", "2.56.1(3)", "2.57.0"):
            self.assertEqual(len(newer.holes([hole("11", mended)], ours, since)), 1, mended)

    def test_only_our_series_of_qt_counts(self):
        page = '<a href="6.12.0/"> <a href="6.12.1/"> <a href="6.12.10/"> <a href="6.12.2/">'
        self.assertEqual(newer.series(page, "6.12.1"), ["6.12.2", "6.12.10"])
        with self.assertRaises(ValueError):
            newer.series("<html>", "6.12.1")


    def test_the_list_of_rust_is_read(self):
        channel = '[pkg.cargo]\nversion = "0.101.0 (a 2026-11-25)"\n[pkg.rust]\nversion = "1.100.1 (b 2026-11-25)"\n'
        self.assertEqual(newer.rust_of(channel), "1.100.1")


class Release(unittest.TestCase):
    CHANGELOG = "# Changelog\n\n## [Unreleased]\n\n## [1.2.0] - 2027-02-01\n\n### Added\n\n- New.\n\n## [1.1.0] - 2027-01-01\n\n- Old.\n"

    def test_the_notes_are_those_of_the_version(self):
        self.assertEqual(release.section(self.CHANGELOG, "1.2.0"), ("2027-02-01", "### Added\n\n- New.\n"))
        for missing in ("1.3.0", "1.2"):
            with self.assertRaises(release.ReleaseError):
                release.section(self.CHANGELOG, missing)

    def test_every_file_has_to_name_the_version(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "packaging" / "share").mkdir(parents=True)
            (root / "Cargo.toml").write_text('[workspace.package]\nversion = "1.2.0"\n', encoding="utf-8")
            (root / "Cargo.lock").write_text('[[package]]\nname = "asya-for-git"\nversion = "1.2.0"\n', encoding="utf-8")
            (root / "CHANGELOG.md").write_text(self.CHANGELOG, encoding="utf-8")
            metainfo = root / "packaging" / "share" / f"{APP_ID}.metainfo.xml"
            metainfo.write_text('<component><releases><release version="1.2.0" date="2027-02-01"/></releases></component>', encoding="utf-8")
            release.check("v1.2.0", root)
            metainfo.write_text('<component><releases><release version="1.2.0" date="2027-02-02"/></releases></component>', encoding="utf-8")
            for tag in ("v1.2.0", "v1.1.0", "1.2.0", "v1.2.0-rc1"):
                with self.assertRaises(release.ReleaseError):
                    release.check(tag, root)

    def test_only_what_was_built_goes_out(self):
        with tempfile.TemporaryDirectory() as folder:
            packages, out = Path(folder, "packages"), Path(folder, "out")
            out.mkdir()
            for name, files in release.packages_of("1.2.0").items():
                (packages / name).mkdir(parents=True)
                for file in files:
                    (packages / name / file).write_text(file, encoding="utf-8")
                # As Windows writes it.
                sums = "".join(f"{hashlib.sha256(file.encode()).hexdigest()} *{file}\r\n" for file in files)
                (packages / name / "SHA256SUMS").write_bytes(sums.encode())
            release.take_packages("1.2.0", packages, out)
            self.assertEqual(len(list(out.iterdir())), 7)
            (packages / "package-windows" / "more.exe").touch()
            with self.assertRaises(release.ReleaseError):
                release.take_packages("1.2.0", packages, out)
            (packages / "package-windows" / "more.exe").unlink()
            next((packages / "package-macos").glob("*.dmg")).write_text("another", encoding="utf-8")
            with self.assertRaises(release.ReleaseError):
                release.take_packages("1.2.0", packages, out)

    def test_the_sources_that_are_promised_go_along(self):
        with tempfile.TemporaryDirectory() as folder:
            sources, out = Path(folder, "sources"), Path(folder, "out")
            sources.mkdir()
            out.mkdir()
            for name in ("qt-sources", "appimage-sources", "git-sources"):
                for file in release.listed(name):
                    (sources / file).write_text(file, encoding="utf-8")
            release.take_sources(sources, out)
            (archive,) = out.glob("git-sources-*.tar")
            with tarfile.open(archive) as opened:
                self.assertEqual(len(opened.getnames()), len(release.listed("git-sources")) + 1)
            self.assertTrue(list(out.glob("qtbase-everywhere-src-*.tar.xz")) and list(out.glob("appimage-fuse-*")))


class Licences(unittest.TestCase):
    def test_what_only_tests_use_is_not_shipped(self):
        def dep(name, kind):
            return {"pkg": name, "dep_kinds": [{"kind": kind}]}
        names = ("app", "used", "deep", "builder", "tester")
        nodes = {"app": [dep("used", None), dep("builder", "build"), dep("tester", "dev")], "used": [dep("deep", None)]}
        metadata = {"packages": [{"id": name, "name": name} for name in names],
                    "resolve": {"nodes": [{"id": name, "deps": nodes.get(name, [])} for name in names]}}
        self.assertEqual(licences.shipped(metadata, ("app",)), {"app", "used", "deep", "builder"})
        with self.assertRaises(licences.LicenceError):
            licences.shipped(metadata, ("app", "gone"))

    def test_a_crate_without_a_text_stops_the_build(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            crate = {"name": "one-more", "version": "1.0.0", "license": "MIT", "manifest_path": f"{folder}/Cargo.toml", "repository": "https://example.org"}
            (root / "src").mkdir()
            # Neither a program nor the text of a part is the licence of the whole.
            (root / "license.rs").write_text("fn main() {}", encoding="utf-8")
            (root / "src" / "LICENSE").write_text("of a part", encoding="utf-8")
            (root / "COPYING").touch()
            for families in ([], [("kdab.txt", ["one", "two-*"])]):
                with self.assertRaises(licences.LicenceError):
                    licences.texts_of_crate(crate, families, PACKAGING / "licences" / "crates")
            found = licences.texts_of_crate(crate, [("kdab.txt", ["one-*"])], PACKAGING / "licences" / "crates")
            self.assertEqual((found["src/LICENSE"], "KDAB" in found["kdab.txt"]), ("of a part", True))
            (root / "LICENSE-MIT").write_text("its own\n", encoding="utf-8")
            self.assertEqual(licences.texts_of_crate(crate, [], root), {"LICENSE-MIT": "its own", "src/LICENSE": "of a part"})
        with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory() as second:
            Path(folder, "LICENSE-MIT").write_text("its own", encoding="utf-8")
            Path(second, "LICENSE").write_text("its  own\n", encoding="utf-8")
            crate = {"name": "one-more", "version": "1.0.0", "license": "MIT", "manifest_path": f"{folder}/Cargo.toml"}
            other = crate | {"name": "two", "manifest_path": f"{second}/Cargo.toml"}
            text = licences.rust_list([crate, other], [], Path(folder))
            self.assertEqual(text.count("its own"), 1)
            self.assertIn("one-more 1.0.0: LICENSE-MIT\ntwo 1.0.0: LICENSE\n", text)

    def test_the_texts_that_were_looked_up_are_there_and_used(self):
        families = licences.without_text((PACKAGING / "licences" / "crates-without-text.txt").read_text(encoding="utf-8"))
        self.assertEqual({file for file, _ in families}, {file.name for file in (PACKAGING / "licences" / "crates").iterdir()})
        self.assertEqual(licences.unused([("a", ["one-*"]), ("b", ["two"])], [{"name": "one-more"}]), ["b"])

    def test_licences_are_read_as_cargo_deny_reads_them(self):
        allowed = {"MIT", "ISC", "Apache-2.0 WITH LLVM-exception"}
        for good in ("MIT", "MIT/Apache-2.0", "GPL-2.0 OR MIT AND ISC", "(GPL-2.0 OR MIT) AND ISC", "Apache-2.0 WITH LLVM-exception OR GPL-2.0"):
            self.assertTrue(licences.satisfied(good, allowed), good)
        for bad in ("Apache-2.0", "MIT AND GPL-2.0", "(MIT OR ISC) AND GPL-2.0", "GPL-2.0 AND MIT"):
            self.assertFalse(licences.satisfied(bad, allowed), bad)
        for wrong in ("", "MIT ISC", "(MIT"):
            with self.assertRaises(licences.LicenceError):
                licences.satisfied(wrong, allowed)

    def test_every_part_of_mingit_has_its_text_and_its_source(self):
        known = licences.parts_of_mingit((PACKAGING / "licences" / "mingit.txt").read_text(encoding="utf-8"))
        parts = dict(line.split() for line in (PACKAGING / "pins" / "mingit-parts.txt").read_text(encoding="utf-8").splitlines() if line)
        self.assertEqual(known.keys(), parts.keys())
        offered = {file for _, _, file in pins("git-sources")}
        own = {text[1:] for _, texts in known.values() for text in texts if text.startswith("+")} - {"GPL-3.0.txt"}
        self.assertEqual(own | {"Go.txt"}, {file.name for file in (PACKAGING / "licences" / "git").iterdir()})
        for part, (source, texts) in known.items():
            # Git's own parts are numbered otherwise than its source.
            begin = source if source.startswith("git-for-windows") else f"{source}-{re.sub(r'^[0-9]+~', '', parts[part])}."
            self.assertTrue(not source or any(file.startswith(begin) for file in offered), part)
            if any(re.search(r"[GL]?GPL|COPYING3|COPYING\.LIB", text) for text in texts):
                self.assertTrue(source, f"{part} is under the GPL or LGPL and has no source")

    def test_a_new_part_of_mingit_stops_the_build(self):
        known = licences.parts_of_mingit((PACKAGING / "licences" / "mingit.txt").read_text(encoding="utf-8"))
        texts = {text for _, wanted in known.values() for text in wanted if not text.startswith("+")}
        versions = "".join(f"{part} 1-1\n" for part in known)
        for more, without, is_good in (("", "", True), ("newcomer 1-1\n", "", False), ("", "usr/share/licenses/zlib/LICENSE", False)):
            with tempfile.TemporaryDirectory() as folder:
                archive = Path(folder, "mingit.zip")
                with zipfile.ZipFile(archive, "w") as packed:
                    packed.writestr("etc/package-versions.txt", versions + more)
                    for text in texts - {without}:
                        packed.writestr(text, "text")
                if is_good:
                    licences.mingit(archive, Path(folder, "out"))
                    self.assertTrue(Path(folder, "out", "GPL-3.0.txt").is_file())
                else:
                    with self.assertRaises(licences.LicenceError):
                        licences.mingit(archive, Path(folder, "out"))

    def test_the_about_window_knows_the_files_of_the_packages(self):
        about = (ROOT / "app" / "src" / "bridge" / "about.rs").read_text(encoding="utf-8")
        script = (PACKAGING / "licences.py").read_text(encoding="utf-8") + (PACKAGING / "linux" / "lay_out.py").read_text(encoding="utf-8")
        for file in ("rust-libraries.txt", "parts-of-MinGit.txt", "libraries.txt", "ICU.txt", "SOURCES.txt"):
            self.assertIn(file, about)
            self.assertIn(file, script)

    def test_qts_lists_are_read(self):
        text = ("PackageName: zlib\nPackageLicenseConcluded: Zlib AND (MIT OR LicenseRef-Own)\n"
                "    /src_dir/qtbase/src/3rdparty/zlib/qt_attribution.json\n    License file: LICENSE\n\nLicenseID: LicenseRef-Own\n")
        self.assertEqual(licences.named_licences([text]), {"Zlib", "MIT"})
        self.assertEqual(licences.parts_of([text]), [("zlib", "Zlib AND (MIT OR LicenseRef-Own)", "qtbase/src/3rdparty/zlib/LICENSE")])


class LayOut(unittest.TestCase):
    def test_the_list_of_libraries_is_right(self):
        table = lay_out.table((PACKAGING / "linux" / "libraries.txt").read_text(encoding="utf-8"))
        self.assertEqual(table["libc.so.6"], ("system", "libc6 (>= 2.34)"))
        self.assertEqual(table["libxkbcommon.so.0"], ("carry", ""))
        for wrong in ("carry liba.so libfoo", "system liba.so", "other liba.so"):
            with self.assertRaises(lay_out.LayOutError):
                lay_out.table(wrong)

    def test_what_a_file_is_linked_to(self):
        output = (" 0x01 (NEEDED)             Shared library: [libQt6Gui.so.6]\n 0x01 (NEEDED)             Shared library: [libc.so.6]\n"
                  " 0x0f (RPATH)              Library rpath: [$ORIGIN/../lib]\n")
        self.assertEqual(lay_out.dynamic(output), (["libQt6Gui.so.6", "libc.so.6"], "$ORIGIN/../lib"))
        self.assertEqual(lay_out.dynamic(output.replace("RPATH", "RUNPATH"))[1], "")

    def test_no_foreign_style_goes_along(self):
        self.assertTrue(lay_out.is_wanted(Path("qml/QtQuick/Templates")))
        # Its icon takes the colour for ours.
        self.assertTrue(lay_out.is_wanted(Path("qml/QtQuick/Controls/impl")))
        self.assertFalse(lay_out.is_wanted(Path("qml/QtQuick/Controls/Material")))
        self.assertFalse(lay_out.is_wanted(Path("qml/QtTest")))


if __name__ == "__main__":
    unittest.main()
