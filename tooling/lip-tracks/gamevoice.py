# SPDX-License-Identifier: GPL-3.0-or-later
"""Reads voices, subtitles and lip tracks of an installed game. Writes nothing.

The MP3 data in the voice files is decoded by the codec of Windows, in memory,
so this module runs on Windows only. A generator in Rust would use the decoder
the frontends already have.
"""

from __future__ import annotations

import ctypes
import os
import struct
import sys
from collections import defaultdict
from collections.abc import Iterator
from pathlib import Path

import numpy as np

from acoustic import RATE

REPO = Path(__file__).resolve().parents[2]
DIALOGUE, LIP = 2029, 3004
# The codec's sound starts this much later than the same file in Godot and in
# Siloxide (median of 40 voices of each game).
CODEC_DELAY = 0.0705


def work_folder(path: str) -> Path:
    """A folder for what is made from the game: never inside the repository."""
    folder = Path(path).resolve()
    if folder == REPO or REPO in folder.parents:
        sys.exit(f"{folder} is inside the repository; what is made from a game stays outside it")
    folder.mkdir(parents=True, exist_ok=True)
    return folder


def _archive(path: Path, kind: int) -> Iterator[tuple[str, bytes]]:
    data = path.read_bytes()
    if data[:4] == b"RIM ":
        count, table = struct.unpack_from("<II", data, 12)
        for entry in range(count):
            name, own, _, offset, size = struct.unpack_from("<16sIIII", data, table + 32 * entry)
            if own == kind:
                yield name.split(b"\0")[0].decode("latin1").lower(), data[offset : offset + size]
    elif data[:4] in (b"ERF ", b"MOD "):
        (count,) = struct.unpack_from("<I", data, 16)
        names, places = struct.unpack_from("<II", data, 24)
        for entry in range(count):
            name, _, own = struct.unpack_from("<16sIH", data, names + 24 * entry)
            if own == kind:
                offset, size = struct.unpack_from("<II", data, places + 8 * entry)
                yield name.split(b"\0")[0].decode("latin1").lower(), data[offset : offset + size]


def _spoken_entries(data: bytes) -> Iterator[tuple[str, int]]:
    """(voice, talk-table index) of a dialogue file. ``Sound`` names the voice, and
    ``VO_ResRef`` does when ``Sound`` is empty (ADR-0034 amendment 3)."""
    structs, struct_count, fields, _, labels, label_count, values, _, lists, _ = struct.unpack_from("<10I", data, 8)
    label = [data[labels + 16 * i : labels + 16 * i + 16].split(b"\0")[0] for i in range(label_count)]
    for index in range(struct_count):
        _, first, count = struct.unpack_from("<III", data, structs + 12 * index)
        own = [first] if count == 1 else struct.unpack_from(f"<{count}I", data, lists + first)
        voice: dict[bytes, str] = {}
        text = -1
        for field in own:
            kind, name, value = struct.unpack_from("<III", data, fields + 12 * field)
            if kind == 11 and label[name] in (b"Sound", b"VO_ResRef"):
                size = data[values + value]
                voice[label[name]] = data[values + value + 1 : values + value + 1 + size].decode("latin1").lower()
            elif kind == 12 and label[name] == b"Text":
                (text,) = struct.unpack_from("<i", data, values + value + 4)
        named = voice.get(b"Sound") or voice.get(b"VO_ResRef")
        if named and text >= 0:
            yield named, text


class Game:
    """The voiced lines of one installation."""

    def __init__(self, root: Path) -> None:
        folder = next((root / name for name in ("streamwaves", "StreamVoice") if (root / name).is_dir()), None)
        if folder is None:
            sys.exit(f"{root}: no folder of voices")
        self.voices = {path.stem.lower(): path for path in sorted(folder.rglob("*")) if path.suffix.lower() == ".wav"}
        self.lips: dict[str, tuple[float, list[tuple[float, int]]]] = {}
        for path in sorted((root / "lips").glob("*.mod")):
            for name, data in _archive(path, LIP):
                if name not in self.lips and len(data) > 16:
                    length, count = struct.unpack_from("<fI", data, 8)
                    self.lips[name] = (length, [struct.unpack_from("<fB", data, 16 + 5 * key) for key in range(count)])
        self.subtitles = self._read_subtitles(root)

    def _read_subtitles(self, root: Path) -> dict[str, list[str]]:
        """Every text a voice is heard with. A voice with three or more is mostly
        alien speech that stands for many lines."""
        table = (root / "dialog.tlk").read_bytes()
        count, texts = struct.unpack_from("<II", table, 12)

        def text(index: int) -> str:
            if index >= count:
                return ""
            offset, size = struct.unpack_from("<II", table, 20 + 40 * index + 28)
            return table[texts + offset : texts + offset + size].decode("cp1252", "replace").strip()

        found: dict[str, set[str]] = defaultdict(set)
        dialogues = [
            data
            for path in sorted((root / "modules").iterdir())
            if path.suffix.lower() in (".rim", ".erf", ".mod")
            for _, data in _archive(path, DIALOGUE)
        ]
        if (root / "override").is_dir():
            dialogues += [path.read_bytes() for path in sorted((root / "override").rglob("*.dlg"))]
        for data in dialogues:
            try:
                for voice, index in _spoken_entries(data):
                    found[voice].add(text(index))
            except (struct.error, IndexError):
                continue
        for index in range(count):
            voice = table[20 + 40 * index + 4 : 20 + 40 * index + 20].split(b"\0")[0].decode("latin1").lower().strip()
            if voice and voice not in found:
                found[voice] = {text(index)}
        return {voice: sorted(own - {""}) for voice, own in found.items() if voice in self.voices and own - {""}}

    def samples(self, voice: str) -> np.ndarray | None:
        """A voice as the frontends play it: 16 kHz, one channel, 16-bit range."""
        data = self.voices[voice].read_bytes()
        decoded = _decode(data[58:] if data[:4] == b"RIFF" else data)
        if decoded is None:
            return None
        rate, samples = decoded
        samples = samples[int(CODEC_DELAY * rate) :]
        if len(samples) < rate // 5:
            return None
        times = np.arange(int(len(samples) * RATE / rate)) / RATE
        return np.interp(times, np.arange(len(samples)) / rate, samples)


_RATES = (44100, 48000, 32000)
_KBITS_1 = (0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320)
_KBITS_2 = (0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160)


class _Wave(ctypes.Structure):
    _pack_ = 1
    _fields_ = [
        ("tag", ctypes.c_uint16), ("channels", ctypes.c_uint16), ("rate", ctypes.c_uint32), ("bytes", ctypes.c_uint32),
        ("align", ctypes.c_uint16), ("bits", ctypes.c_uint16), ("extra", ctypes.c_uint16),
    ]  # fmt: skip


class _Mp3(ctypes.Structure):
    _pack_ = 1
    _fields_ = [
        ("wave", _Wave), ("id", ctypes.c_uint16), ("flags", ctypes.c_uint32), ("block", ctypes.c_uint16),
        ("frames", ctypes.c_uint16), ("delay", ctypes.c_uint16),
    ]  # fmt: skip


class _Header(ctypes.Structure):
    _fields_ = [
        ("size", ctypes.c_uint32), ("status", ctypes.c_uint32), ("user", ctypes.c_size_t),
        ("source", ctypes.c_void_p), ("source_size", ctypes.c_uint32), ("source_used", ctypes.c_uint32), ("source_user", ctypes.c_size_t),
        ("target", ctypes.c_void_p), ("target_size", ctypes.c_uint32), ("target_used", ctypes.c_uint32), ("target_user", ctypes.c_size_t),
        ("reserved", ctypes.c_uint32 * 15),
    ]  # fmt: skip


def _first_frame(data: bytes) -> int | None:
    for at in range(min(len(data) - 4, 4096)):
        second = data[at + 1]
        is_layer_3 = data[at] == 0xFF and second & 0xE0 == 0xE0 and (second >> 1) & 3 == 1 and (second >> 3) & 3 != 1
        if is_layer_3 and 0 < data[at + 2] >> 4 < 15 and (data[at + 2] >> 2) & 3 < 3:
            return at
    return None


def _decode(data: bytes) -> tuple[int, np.ndarray] | None:
    if os.name != "nt":
        sys.exit("decoding a voice needs the MP3 codec of Windows")
    start = _first_frame(data)
    if start is None:
        return None
    data = data[start:]
    version = (data[1] >> 3) & 3
    rate = _RATES[(data[2] >> 2) & 3] // {3: 1, 2: 2, 0: 4}[version]
    bits = (_KBITS_1 if version == 3 else _KBITS_2)[data[2] >> 4] * 1000
    channels = 1 if data[3] >> 6 == 3 else 2
    block = (144 if version == 3 else 72) * bits // rate
    source = _Mp3(_Wave(0x55, channels, rate, bits // 8, 1, 0, 12), 1, 2, block, 1, 0)
    target = _Wave(1, channels, rate, rate * 2 * channels, 2 * channels, 16, 0)
    codec = ctypes.WinDLL("msacm32")
    handle, header = ctypes.c_void_p, ctypes.POINTER(_Header)
    codec.acmStreamOpen.argtypes = [ctypes.POINTER(handle), handle, *[ctypes.c_void_p] * 3, *[ctypes.c_size_t] * 2, ctypes.c_uint32]
    codec.acmStreamClose.argtypes = [handle, ctypes.c_uint32]
    for name in ("acmStreamPrepareHeader", "acmStreamConvert", "acmStreamUnprepareHeader"):
        getattr(codec, name).argtypes = [handle, header, ctypes.c_uint32]
    stream = handle()
    if codec.acmStreamOpen(ctypes.byref(stream), None, ctypes.byref(source), ctypes.byref(target), None, 0, 0, 4):
        return None
    encoded = ctypes.create_string_buffer(data, len(data))
    room = int(len(data) * 8 / bits * rate * 2 * channels) + 131072
    decoded = ctypes.create_string_buffer(room)
    work = _Header(size=ctypes.sizeof(_Header), source=ctypes.addressof(encoded), source_size=len(data))
    work.target, work.target_size = ctypes.addressof(decoded), room
    codec.acmStreamPrepareHeader(stream, ctypes.byref(work), 0)
    failed = codec.acmStreamConvert(stream, ctypes.byref(work), 0x30)
    used = work.target_used
    codec.acmStreamUnprepareHeader(stream, ctypes.byref(work), 0)
    codec.acmStreamClose(stream, 0)
    if failed or not used:
        return None
    samples = np.frombuffer(decoded.raw[: used - used % (2 * channels)], "<i2").astype(float)
    return rate, samples.reshape(-1, channels).mean(1)
