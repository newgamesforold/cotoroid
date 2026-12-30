# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Looks through the files of a release for what must not be published (docs/RELEASING.md).

usage: uv run tooling/check-release.py <folder> [--stage <folder>] [--unsigned]

<folder> holds what will be attached to the release: the setup, the Linux
tarball, the source archive, SHA256SUMS.txt and its signature. The setup is
compressed, so what went into it is read from --stage, by default the folder
`target/package/stage` of this checkout.

It fails when
  - the tarball or its gzip header says who packed it;
  - a file names a home folder of a person or a Windows build machine's debug path,
    or this computer's user or host name in a path;
  - a picture carries text, a date or camera data;
  - a file of the game or a save is inside, also inside the Godot pack;
  - SHA256SUMS.txt does not list exactly these files with their hashes;
  - the source archive or a package is not of the tag (its BUILD.txt says what it was
    built from), or the version differs between files.
Whether the signature is right is for `cotoroid-cli release verify`.
"""

import argparse
import getpass
import hashlib
import io
import re
import socket
import struct
import subprocess
import sys
import tarfile
import zipfile
from collections.abc import Iterator
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
BANNED = set(
    ".bif .key .tlk .rim .mod .erf .sav .tpc .ncs .mdl .mdx .wav .mp3 .2da .gff .cotsav .txi .tga .nss .glb .gltf".split()
)
# Our own fixes and the fixtures of tests, which are hand-made. `cotoroid-cli leak-check` guards the source.
IN_SOURCE = {".nss", ".cotsav"}
# Folders that programs we did not build name: Godot's build machine, and a path in its icon list.
KNOWN_HOMES = {"runner", "click"}
HOME = re.compile(rb"(?:/home/|/Users/|[A-Za-z]:[\\/]{1,2}Users[\\/]{1,2})([A-Za-z0-9._-]+)")
DEBUG_PATH = re.compile(rb"[A-Za-z]:[\\/][ -~]*\.pdb$")
PICTURE_NOTES = {b"tEXt", b"iTXt", b"zTXt", b"eXIf", b"tIME"}


def picture_notes(data: bytes) -> set[str]:
    """The parts of a PNG or JPEG that say something about its maker."""
    if data[:3] == b"\xff\xd8\xff":
        return {"Exif"} if b"Exif\0" in data[:65536] else set()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        return set()
    found, at = set(), 8
    while at + 8 <= len(data):
        size, kind = struct.unpack_from(">I4s", data, at)
        if kind in PICTURE_NOTES:
            found.add(kind.decode())
        at += size + 12
    return found


def debug_path(data: bytes) -> bool:
    """Whether the program names its debug file with the folder that it was built in."""
    at = data.find(b".pdb")
    while at >= 0:
        if DEBUG_PATH.search(data[max(0, at - 260) : at + 4]):
            return True
        at = data.find(b".pdb", at + 4)
    return False


def pack_files(data: bytes) -> Iterator[tuple[str, bytes]]:
    """The files of a Godot pack (.pck), versions 2 to 4."""
    magic, version, _, _, _, flags, base = struct.unpack_from("<4s5IQ", data)
    if magic != b"GDPC" or version not in (2, 3, 4) or flags & 1:
        raise ValueError("not a Godot pack that can be read")
    at = struct.unpack_from("<Q", data, 32)[0] if version >= 3 else 96
    count = struct.unpack_from("<I", data, at)[0]
    at += 4
    for _ in range(count):
        length = struct.unpack_from("<I", data, at)[0]
        name = data[at + 4 : at + 4 + length].rstrip(b"\0").decode()
        at += 4 + length
        start, size = struct.unpack_from("<QQ", data, at)
        at += 36
        start += base if flags & 2 else 0
        yield name.removeprefix("res://"), data[start : start + size]


def file_problems(name: str, data: bytes, own_names: set[str], is_source: bool = False) -> list[str]:
    found = []
    if PurePosixPath(name).suffix.lower() in (BANNED - IN_SOURCE if is_source else BANNED):
        found.append(f"{name}: a file of the game or a save")
    if name.lower().endswith(".pck"):
        for inner, body in pack_files(data):
            found += file_problems(f"{name}:{inner}", body, own_names)
        return found
    if notes := picture_notes(data):
        found.append(f"{name}: the picture carries {', '.join(sorted(notes))}")
    # Windows programs hold text with two bytes to a character too, at even or odd places.
    texts = [data]
    if name.lower().endswith((".exe", ".dll")):
        texts += [data[::2], data[1::2]]
    homes = {m.decode() for text in texts if b"home" in text or b"Users" in text for m in HOME.findall(text)}
    # The source has made-up home folders in tests. There only this computer's own names count.
    homes = {h for h in homes if h.lower() in own_names or not (is_source or h.lower() in KNOWN_HOMES)}
    if homes:
        found.append(f"{name}: names the home folder of {', '.join(sorted(homes))}")
    if not is_source and any(debug_path(text) for text in texts):
        found.append(f"{name}: names the folder it was built in")
    return found


def build_problems(name: str, record: bytes | None, version: str, commit: str | None) -> list[str]:
    """What BUILD.txt of a package says against its being the release."""
    if record is None:
        return [f"{name}: has no BUILD.txt, so nothing says what it was built from"]
    wanted = {"version": version, "commit": commit, "tag": f"v{version}", "tree": "clean", "binaries": "built"}
    said = dict(line.split(" ", 1) for line in record.decode(errors="replace").splitlines() if " " in line)
    return [
        f"{name}: BUILD.txt says {key} {said.get(key)}, not {value}"
        for key, value in wanted.items()
        if value is not None and said.get(key) != value
    ]


def tar_problems(name: str, data: bytes, own_names: set[str], version: str, commit: str | None) -> list[str]:
    found = []
    record = None
    if data[3] & 0b1_1000:
        found.append(f"{name}: the gzip header has a file name or a comment")
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
        members = tar.getmembers()
        owners = {who for m in members for who in (m.uname, m.gname) if who not in ("", "root")}
        if owners:
            found.append(f"{name}: names its owner: {', '.join(sorted(owners))}")
        if any(m.uid or m.gid for m in members):
            found.append(f"{name}: has the number of a user or a group")
        for m in members:
            if m.isfile():
                body = tar.extractfile(m).read()
                found += file_problems(f"{name}/{m.name}", body, own_names)
                if PurePosixPath(m.name).name == "BUILD.txt":
                    record = body
    return found + build_problems(name, record, version, commit)


def zip_problems(name: str, data: bytes, own_names: set[str], commit: str | None) -> list[str]:
    found = []
    with zipfile.ZipFile(io.BytesIO(data)) as source:
        # `git archive` writes the commit there.
        if commit and source.comment.decode(errors="replace") != commit:
            found.append(f"{name}: is not the source of the tag ({commit[:7]})")
        for entry in source.infolist():
            if not entry.is_dir():
                found += file_problems(f"{name}/{entry.filename}", source.read(entry), own_names, is_source=True)
    return found


def list_problems(sums: str, files: dict[str, bytes]) -> list[str]:
    listed = dict(reversed(line.split("  ", 1)) for line in sums.split("\n") if "  " in line)
    found = ["SHA256SUMS.txt: has Windows line ends"] if "\r" in sums else []
    for name in sorted(files.keys() | listed.keys()):
        if name not in listed:
            found.append(f"SHA256SUMS.txt: does not list {name}")
        elif name not in files:
            found.append(f"SHA256SUMS.txt: lists {name}, which is not there")
        elif hashlib.sha256(files[name]).hexdigest() != listed[name]:
            found.append(f"SHA256SUMS.txt: has another hash for {name}")
    return found


def release_problems(folder: Path, stage: Path, own_names: set[str], tag_commit, signed: bool = True) -> list[str]:
    files = {p.name: p.read_bytes() for p in sorted(folder.iterdir()) if p.is_file()}
    sums = files.pop("SHA256SUMS.txt", None)
    signature = files.pop("SHA256SUMS.txt.sig", None)
    found = ["SHA256SUMS.txt is missing"] if sums is None else list_problems(sums.decode(), files)
    if signed and signature is None:
        found.append("SHA256SUMS.txt.sig is missing: installed copies would refuse the update")
    kinds = {
        "setup": re.compile(r"Cotoroid-(.+)-Setup\.exe"),
        "Linux package": re.compile(r"Cotoroid-(.+)-linux-x86_64\.tar\.gz"),
        "source": re.compile(r"cotoroid-(.+)-source\.zip"),
    }
    versions = {}
    for kind, pattern in kinds.items():
        names = [name for name in files if pattern.fullmatch(name)]
        if len(names) != 1:
            found.append(f"{len(names)} files for the {kind}, not one")
            continue
        versions[kind] = pattern.fullmatch(names[0])[1]
    for name in files:
        if not any(pattern.fullmatch(name) for pattern in kinds.values()):
            found.append(f"{name}: does not belong to a release")
    if len(set(versions.values())) > 1:
        found.append(f"different versions: {versions}")
    commit, version = None, ""
    if versions:
        version = next(iter(versions.values()))
        tag = f"v{version}"
        commit = tag_commit(tag)
        if commit is None:
            found.append(f"there is no tag {tag}")
    for name, data in files.items():
        if name.endswith(".tar.gz"):
            found += tar_problems(name, data, own_names, version, commit)
        elif name.endswith(".zip"):
            found += zip_problems(name, data, own_names, commit)
        else:
            found += file_problems(name, data, own_names)
    staged = [p for p in sorted(stage.rglob("*")) if p.is_file()] if stage.is_dir() else []
    if not staged:
        found.append(f"{stage}: nothing there, so what is in the setup was not looked at (--stage)")
    else:
        record = stage / "BUILD.txt"
        found += build_problems("stage", record.read_bytes() if record.is_file() else None, version, commit)
    for p in staged:
        found += file_problems(f"stage/{p.relative_to(stage).as_posix()}", p.read_bytes(), own_names)
    return found


def tag_commit(tag: str) -> str | None:
    asked = subprocess.run(
        ["git", "-C", str(ROOT), "rev-parse", "--verify", "--quiet", f"refs/tags/{tag}^{{commit}}"],
        capture_output=True, text=True, check=False,
    )
    return asked.stdout.strip() or None


def main() -> int:
    ask = argparse.ArgumentParser(description="Looks through the files of a release for what must not be published.")
    ask.add_argument("folder", type=Path)
    ask.add_argument("--stage", type=Path, default=ROOT / "target/package/stage")
    ask.add_argument("--unsigned", action="store_true", help="the checksum list is not signed yet")
    given = ask.parse_args()
    own_names = {getpass.getuser().lower(), Path.home().name.lower(), socket.gethostname().lower()}
    found = release_problems(given.folder, given.stage, own_names, tag_commit, signed=not given.unsigned)
    for line in found:
        print(f"PROBLEM  {line}")
    print(f"check-release: {f'{len(found)} problems' if found else 'OK'}")
    return bool(found)


if __name__ == "__main__":
    sys.exit(main())
