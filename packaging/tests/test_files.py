"""What the workflows and the packages must not lose: python3 -I -m unittest discover -s packaging/tests"""

import importlib.util
import re
import tempfile
import tomllib
import unittest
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

    def test_a_crate_without_a_text_gets_the_general_one_or_stops_the_build(self):
        with tempfile.TemporaryDirectory() as folder:
            crate = {"name": "one", "version": "1.0.0", "license": "MIT OR Apache-2.0", "authors": ["Somebody"], "manifest_path": f"{folder}/Cargo.toml"}
            general = PACKAGING / "licences" / "texts"
            (name,) = licences.texts_of_crate(crate, general)
            self.assertIn("Somebody", name)
            with self.assertRaises(licences.LicenceError):
                licences.texts_of_crate(crate | {"license": "Unheard-Of-1.0"}, general)
            Path(folder, "LICENSE-MIT").write_text("its own", encoding="utf-8")
            self.assertEqual(licences.texts_of_crate(crate, general), {"LICENSE-MIT": "its own"})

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
        self.assertFalse(lay_out.is_wanted(Path("qml/QtQuick/Controls/Material")))
        self.assertFalse(lay_out.is_wanted(Path("qml/QtTest")))


if __name__ == "__main__":
    unittest.main()
