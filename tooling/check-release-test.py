# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Tests tooling/check-release.py on made-up releases: `uv run tooling/check-release-test.py`."""

import gzip
import hashlib
import importlib.util
import io
import struct
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

spec = importlib.util.spec_from_file_location("check_release", Path(__file__).with_name("check-release.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

COMMIT = "0123456789" * 4
SETUP, LINUX, SOURCE = "Cotoroid-1.2.3-Setup.exe", "Cotoroid-1.2.3-linux-x86_64.tar.gz", "cotoroid-1.2.3-source.zip"


RECORD = f"version 1.2.3\ncommit {COMMIT}\ntag v1.2.3\ntree clean\nbinaries built\n".encode()


def tarball(files: dict[str, bytes | None], owner: str = "", number: int = 0, header_name: str = "") -> bytes:
    plain, packed = io.BytesIO(), io.BytesIO()
    files = {name: data for name, data in ({"BUILD.txt": RECORD} | files).items() if data is not None}
    with tarfile.open(fileobj=plain, mode="w") as tar:
        for name, data in files.items():
            member = tarfile.TarInfo(name)
            member.size, member.uname, member.gname, member.uid = len(data), owner, owner, number
            tar.addfile(member, io.BytesIO(data))
    with gzip.GzipFile(filename=header_name, mode="wb", fileobj=packed) as out:
        out.write(plain.getvalue())
    return packed.getvalue()


def source(files: dict[str, bytes], commit: str = COMMIT) -> bytes:
    packed = io.BytesIO()
    with zipfile.ZipFile(packed, "w") as out:
        out.comment = commit.encode()
        for name, data in files.items():
            out.writestr(name, data)
    return packed.getvalue()


def pack(files: dict[str, bytes]) -> bytes:
    entries, bodies = b"", b""
    base = 100 + sum(4 + len(name) + 36 for name in files)
    for name, data in files.items():
        entries += struct.pack("<I", len(name)) + name.encode()
        entries += struct.pack("<QQ", base + len(bodies), len(data)) + bytes(20)
        bodies += data
    return struct.pack("<4s5IQ", b"GDPC", 2, 4, 8, 0, 0, 0).ljust(96, b"\0") + struct.pack("<I", len(files)) + entries + bodies


def png(*kinds: bytes) -> bytes:
    return b"\x89PNG\r\n\x1a\n" + b"".join(struct.pack(">I4s", 2, kind) + bytes(6) for kind in kinds)


class Release(unittest.TestCase):
    def problems(self, files=None, stage=None, sums=None, signed=True):
        files = {SETUP: b"MZ", LINUX: tarball({"cotoroid": b"x"}), SOURCE: source({"a.rs": b"x"})} | (files or {})
        files = {name: data for name, data in files.items() if data is not None}
        if sums is None:
            sums = "".join(f"{hashlib.sha256(data).hexdigest()}  {name}\n" for name, data in files.items())
        with tempfile.TemporaryDirectory() as made:
            folder, staged = Path(made, "release"), Path(made, "stage")
            folder.mkdir()
            staged.mkdir()
            written = files | {"SHA256SUMS.txt": sums.encode()} | ({"SHA256SUMS.txt.sig": b"s"} if signed else {})
            for name, data in written.items():
                (folder / name).write_bytes(data)
            stage = {"BUILD.txt": RECORD, "Cotoroid.exe": b"MZ"} if stage is None else stage and {"BUILD.txt": RECORD} | stage
            for name, data in stage.items():
                (staged / name).write_bytes(data)
            return check.release_problems(folder, staged, {"pat"}, {"v1.2.3": COMMIT}.get)

    def one(self, expected: str, **given):
        found = self.problems(**given)
        self.assertEqual(len(found), 1, found)
        self.assertIn(expected, found[0])

    def test_a_clean_release_passes(self):
        self.assertEqual(self.problems(), [])

    def test_a_tarball_does_not_say_who_packed_it(self):
        self.one("names its owner: pat", files={LINUX: tarball({"cotoroid": b"x"}, owner="pat")})
        self.one("number of a user", files={LINUX: tarball({"cotoroid": b"x"}, number=1000)})
        self.one("gzip header", files={LINUX: tarball({"cotoroid": b"x"}, header_name="pat.tar")})
        self.assertEqual(self.problems(files={LINUX: tarball({"cotoroid": b"x"}, owner="root")}), [])

    def test_a_home_folder_is_found_in_every_kind_of_file(self):
        for text in (b"/home/sam/x", b"C:\\Users\\sam\\x", "C:\\Users\\sam".encode("utf-16-le"), b"\0" + "/home/sam/".encode("utf-16-le")):
            self.one("home folder of sam", stage={"Cotoroid.exe": b"MZ" + text})
        self.one("home folder of sam", files={LINUX: tarball({"cotoroid": b"/home/sam/x"})})
        self.one("Cotoroid.pck:a.gd", stage={"Cotoroid.pck": pack({"b.gd": b"x", "a.gd": b"/home/sam/x"})})
        self.assertEqual(self.problems(stage={"Cotoroid.exe": b"/home/runner/x"}), [])

    def test_in_the_source_only_the_builders_own_name_counts(self):
        self.assertEqual(self.problems(files={SOURCE: source({"a.rs": b"/home/sam/x"})}), [])
        self.one("home folder of pat", files={SOURCE: source({"a.rs": b"/home/pat/x"})})

    def test_a_debug_path_names_the_build_folder(self):
        self.one("built in", stage={"a.dll": b"D:\\work\\a.pdb"})
        self.assertEqual(self.problems(stage={"a.dll": b"\0a.pdb\0"}), [])

    def test_pictures_carry_no_notes(self):
        self.one("carries eXIf, tEXt", stage={"icon.png": png(b"IHDR", b"tEXt", b"eXIf")})
        self.assertEqual(self.problems(stage={"icon.png": png(b"IHDR", b"IDAT")}), [])

    def test_game_files_are_found_inside_archives(self):
        self.one("a file of the game", files={LINUX: tarball({"data/A.BIF": b"x"})})
        self.one("a file of the game", files={SOURCE: source({"a.utc.mdl": b"x"})})
        self.assertEqual(self.problems(files={SOURCE: source({"our_fix.nss": b"x"})}), [])
        self.one("a file of the game", files={LINUX: tarball({"our_fix.nss": b"x"})})
        self.one("a file of the game", stage={"Cotoroid.pck": pack({"a.tpc": b"x"})})

    def test_the_checksums_are_those_of_the_files(self):
        self.assertEqual(len(self.problems(sums="")), 3)
        lines = "".join(f"{'0' * 64}  {name}\n" for name in (SETUP, LINUX, SOURCE))
        self.assertEqual(len(self.problems(sums=lines)), 3)
        self.one("is missing: installed copies", signed=False)

    def test_all_files_are_of_one_version_and_the_tag(self):
        self.one("not the source of the tag", files={SOURCE: source({}, commit="f" * 40)})
        self.one("0 files for the setup", files={SETUP: None})
        self.one("does not belong", files={"notes.txt": b"x"})
        newer = {SOURCE: None, SOURCE.replace("1.2.3", "1.2.4"): source({})}
        self.one("different versions", files=newer)

    def test_a_package_says_that_it_was_built_from_the_tag(self):
        self.one("has no BUILD.txt", files={LINUX: tarball({"BUILD.txt": None})})
        for said, wrong in (("tree clean", "tree changed"), ("tag v1.2.3", "tag none"), ("binaries built", "binaries reused"),
                            (COMMIT, "f" * 40), ("version 1.2.3", "version 1.2.2")):
            record = RECORD.replace(said.encode(), wrong.encode())
            self.one("BUILD.txt says", files={LINUX: tarball({"BUILD.txt": record})})
            self.one("stage: BUILD.txt says", stage={"BUILD.txt": record})

    def test_a_setup_whose_content_was_not_seen_does_not_pass(self):
        self.one("was not looked at", stage={})


if __name__ == "__main__":
    unittest.main()
