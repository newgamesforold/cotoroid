# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Measures the 16 mouth poses of a head, and makes 16 of our own for it.

    uv run tooling/lip-tracks/mouth.py --head k1=<p_carthh.glb> --head k2=<p_attonh.glb> \\
        --work <folder outside the repository>

A head is a converted model of the asset cache:
``<cache>/<profile>/assets/<LATEST>/models/<head>.glb``.

Prints, for every shape, what the mouth does in three sets of poses: ``now`` reads the
``talk`` clip at (s + 1) / 16 of its length (ADR-0034 amendment 2), ``keyed`` where its
keys are, at s / 15, and ``made`` is solved here from `TARGETS`. Writes the made poses to
``poses.tsv`` in the work folder: head, shape, bone, translation or rotation, value.
They start from the head's own bones, so they are made from game content.
"""

from __future__ import annotations

import argparse
import json
import struct
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from gamevoice import work_folder

JAW, UPPER, TONGUE = "f_jaw_g", "f_um_g", "f_tonguetip_g"
LOWER, CORNERS = ("f_llm_g", "f_rlm_g"), ("f_lmc_g", "f_rmc_g")
FACE, UPPER_TEETH, LOWER_TEETH = {"head", "head_geo"}, {"teethua01", "teethup"}, {"teethla01", "teethdwn"}

Pose = dict[tuple[str, str], np.ndarray]


@dataclass(frozen=True)
class Target:
    """What the mouth does for a shape, in mm, from how its sounds are made."""

    name: str
    teeth: float  # gap between the teeth
    lips: float | None  # height of the opening; below 0 pressed; None: the lower lip under the upper teeth
    wide: float = 0.0  # each corner outward from rest
    out: float = 0.0  # lips pushed forward
    up: float = 0.0  # share of the opening made by the upper lip
    tongue: tuple[float, float] = (0.0, 0.0)  # its tip up and forward from rest


TARGETS = (
    Target("rest", 1.5, 0),
    Target("ee", 2.5, 5.5, 2, -1, 0.45, (-2, -5)),
    Target("eh uh", 5.5, 8, -3, 0, 0.3, (0, -2)),
    Target("ah aw", 10, 12.5, -6, 0, 0.25, (-3, -4)),
    Target("oo oh", 6, 8, -12.5, 5, 0.4, (-2, -6)),
    Target("w", 3, 3, -12, 6, 0.4, (0, -3)),
    Target("s z", 0.5, 4.5, -1, 0, 0.45, (-3, -8)),
    Target("sh ch j", 1, 6.5, -8, 5, 0.5, (-3, -8)),
    Target("f v", 3.5, None, -3, 0, 0, (-2, -5)),
    Target("th", 4, 6.5, -2, 0, 0.35, (4, 9)),
    Target("t d l", 3.5, 5.5, -4, 0, 0.35, (4, -2)),
    Target("m p b", 2, -1, 0, -0.5),
    Target("n ng", 3, 4.5, -5, 0, 0.35, (4, -2)),
    Target("r", 3.5, 5, -7, 3.5, 0.4, (3, -2)),
    Target("k g", 5, 7, -3, 0, 0.25, (0, -4)),
    Target("er", 4, 6, -5, 3, 0.4, (3, -2)),
)


@dataclass(frozen=True)
class Look:
    """The middle of the mouth seen from the front, in mm."""

    opening: float
    upper_out: float
    lower_out: float


def _turn(rotation: np.ndarray) -> np.ndarray:
    x, y, z, w = rotation
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]
    )


def _root(rises: Callable[[float], float], low: float, high: float, steps: int = 24) -> float:
    """Where a function that rises with its argument passes 0."""
    middle = (low + high) / 2
    for _ in range(steps):
        middle = (low + high) / 2
        low, high = (middle, high) if rises(middle) < 0 else (low, middle)
    return middle


class Head:
    """A head whose mouth can be posed. Places are in mm in the space of ``head_g``:
    x to the side, y up, -z forward."""

    def __init__(self, path: Path) -> None:
        data = path.read_bytes()
        size = struct.unpack_from("<I", data, 12)[0]
        self.gltf, self.binary = json.loads(data[20 : 20 + size]), data[28 + size :]
        self.nodes = self.gltf["nodes"]
        self.parent = {child: index for index, node in enumerate(self.nodes) for child in node.get("children", [])}
        self.index = {node.get("name"): index for index, node in enumerate(self.nodes)}
        self.channels = []
        talk = next(clip for clip in self.gltf["animations"] if clip["name"] == "talk")
        for channel in talk["channels"]:
            target, sampler = channel["target"], talk["samplers"][channel["sampler"]]
            if target["path"] in ("translation", "rotation"):
                times, values = self._read(sampler["input"])[:, 0], self._read(sampler["output"])
                self.channels.append((self.nodes[target["node"]]["name"], target["path"], times, values))
        self.length = max(times[-1] for _, _, times, _ in self.channels)
        self.face, self.upper, self.lower = (self._mesh(names) for names in (FACE, UPPER_TEETH, LOWER_TEETH))
        rest = self.places(self.keyed(0))
        self.centre = rest[self.index[UPPER]][1, 3] * 1000
        corners = self._points(self.face, rest)[self.face[2]]
        self.front = self.face[2][
            (np.abs(corners[:, :, 0]).max(1) < 48)
            & (corners[:, :, 1].max(1) < self.centre + 22)
            & (corners[:, :, 1].min(1) > self.centre - 55)
            & (corners[:, :, 2].mean(1) < -45)
        ]

    def _read(self, accessor: int) -> np.ndarray:
        own = self.gltf["accessors"][accessor]
        view = self.gltf["bufferViews"][own["bufferView"]]
        kind = np.dtype({5121: "u1", 5123: "<u2", 5125: "<u4", 5126: "<f4"}[own["componentType"]])
        width = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[own["type"]]
        start, step = view.get("byteOffset", 0) + own.get("byteOffset", 0), view.get("byteStride") or width * kind.itemsize
        rows = [np.frombuffer(self.binary, kind, width, start + row * step) for row in range(own["count"])]
        return np.array(rows, float)

    def _mesh(self, names: set[str]) -> tuple:
        index = next(index for index, node in enumerate(self.nodes) if "mesh" in node and node.get("name") in names)
        node = self.nodes[index]
        part = self.gltf["meshes"][node["mesh"]]["primitives"][0]
        points = self._read(part["attributes"]["POSITION"])
        skin = None
        if "skin" in node:
            own = self.gltf["skins"][node["skin"]]
            inverse = self._read(own["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1)
            joints = self._read(part["attributes"]["JOINTS_0"]).astype(int)
            skin = own["joints"], inverse, joints, self._read(part["attributes"]["WEIGHTS_0"])
        return index, np.c_[points, np.ones(len(points))], self._read(part["indices"]).reshape(-1, 3).astype(int), skin

    def at(self, time: float) -> Pose:
        """The ``talk`` clip at a time."""
        pose: Pose = {}
        for name, path, times, values in self.channels:
            after = min(int(np.searchsorted(times, time)), len(times) - 1)
            before = max(after - 1, 0)
            share = 1.0 if after == before else float(np.clip((time - times[before]) / (times[after] - times[before]), 0, 1))
            first, second = values[before], values[after]
            if path == "rotation" and first @ second < 0:
                second = -second
            mixed = first * (1 - share) + second * share
            pose[name, path] = mixed / np.linalg.norm(mixed) if path == "rotation" else mixed
        return pose

    def now(self, shape: int) -> Pose:
        return self.at(self.length * (shape + 1) / 16)

    def keyed(self, shape: int) -> Pose:
        return self.at(self.length * shape / 15)

    def places(self, pose: Pose) -> dict[int, np.ndarray]:
        """The matrix of every node, in metres."""
        found: dict[int, np.ndarray] = {}

        def place(index: int) -> np.ndarray:
            if index not in found:
                node, own = self.nodes[index], np.eye(4)
                name = node.get("name")
                own[:3, :3] = _turn(pose.get((name, "rotation"), node.get("rotation", (0, 0, 0, 1))))
                own[:3, 3] = pose.get((name, "translation"), node.get("translation", (0, 0, 0)))
                found[index] = place(self.parent[index]) @ own if index in self.parent else own
            return found[index]

        for index in range(len(self.nodes)):
            place(index)
        back = np.linalg.inv(found[self.index["head_g"]])
        return {index: back @ own for index, own in found.items()}

    def _points(self, mesh: tuple, places: dict[int, np.ndarray]) -> np.ndarray:
        index, points, _, skin = mesh
        if skin is None:
            return (points @ places[index].T)[:, :3] * 1000
        bones, inverse, joints, weights = skin
        moves = np.array([places[bone] @ own for bone, own in zip(bones, inverse)])
        moved = np.einsum("vk,vkij,vj->vi", weights, moves[joints], points)[:, :3]
        return moved * 1000 / np.maximum(weights.sum(1), 1e-9)[:, None]

    def look(self, pose: Pose) -> Look:
        """The mouth is open where the first skin seen from the front lies behind the teeth."""
        places = self.places(pose)
        points, heights = self._points(self.face, places), np.arange(self.centre + 7, self.centre - 38, -0.25)
        depth = np.full((3, len(heights)), np.inf)
        for column, x in enumerate((-2.0, 0.3, 2.0)):
            for a, b, c in points[self.front]:
                area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
                if min(a[0], b[0], c[0]) > x or max(a[0], b[0], c[0]) < x or abs(area) < 1e-6:
                    continue
                u = ((x - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (heights - a[1])) / area
                v = ((b[0] - a[0]) * (heights - a[1]) - (x - a[0]) * (b[1] - a[1])) / area
                inside = (u >= -1e-6) & (v >= -1e-6) & (u + v <= 1 + 1e-6)
                here = a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2])
                depth[column, inside] = np.minimum(depth[column, inside], here[inside])
        skin = np.median(depth, axis=0)
        upper, lower = self._points(self.upper, places), self._points(self.lower, places)
        middle = (upper[:, 1].min() + lower[:, 1].max()) / 2
        open_rows = np.flatnonzero(skin > np.where(heights > middle, upper[:, 2].min(), lower[:, 2].min()) - 1.2)
        if not len(open_rows):
            return Look(0.0, -skin.min(), -skin.min())
        run = max(np.split(open_rows, np.flatnonzero(np.diff(open_rows) > 1) + 1), key=len)
        above, below = skin[max(run[0] - 36, 0) : run[0]], skin[run[-1] + 1 : run[-1] + 37]
        return Look(len(run) * 0.25, *(-own.min() if len(own) else np.nan for own in (above, below)))

    def teeth_gap(self, pose: Pose) -> float:
        places = self.places(pose)
        return self._points(self.upper, places)[:, 1].min() - self._points(self.lower, places)[:, 1].max()

    def width(self, pose: Pose) -> float:
        places = self.places(pose)
        left, right = (places[self.index[name]][0, 3] for name in CORNERS)
        return abs(right - left) * 1000

    def bone_opening(self, pose: Pose) -> float:
        """The middle of the upper lip over that of the lower one, by their bones."""
        places = self.places(pose)
        upper, *lower = (places[self.index[name]][1, 3] * 1000 for name in (UPPER, *LOWER))
        return upper - sum(lower) / 2

    def build(self, jaw: float, target: Target, upper: float = 0.0, lower: float = 0.0, lower_out: float = 0.0) -> Pose:
        """The bones for a jaw opened by ``jaw`` degrees and lips moved by mm."""
        half = np.radians(jaw) / 2
        pose: Pose = {(JAW, "rotation"): np.array([-np.sin(half), 0, 0, np.cos(half)])}
        back = _turn(pose[JAW, "rotation"]).T
        forward, narrow = -target.out * 0.7 if target.out > 0 else 0.0, max(-target.wide, 0.0)
        drop = -0.18 * max(target.lips or 0, 0)
        moves = {
            UPPER: (0, upper, -target.out),
            LOWER[0]: (narrow * 0.15, lower, -target.out - lower_out),
            LOWER[1]: (-narrow * 0.15, lower, -target.out - lower_out),
            CORNERS[0]: (-target.wide, drop, forward),
            CORNERS[1]: (target.wide, drop, forward),
            TONGUE: (0, target.tongue[0], -target.tongue[1]),
        }
        for name, move in moves.items():
            rest = np.array(self.nodes[self.index[name]].get("translation", (0, 0, 0)), float)
            turned = back @ np.array(move, float) if name in (*LOWER, TONGUE) else np.array(move, float)
            pose[name, "translation"] = rest + turned / 1000
        for name, side in zip(LOWER, (1, -1)):
            pose[name, "translation"][0] += side * narrow * 0.3 / 1000
        return pose

    def solve(self, target: Target) -> Pose:
        """Opens the jaw until the teeth, then moves the lower lip until the lips, are as wanted."""
        flat = Target(target.name, target.teeth, 0)
        jaw = _root(lambda angle: self.teeth_gap(self.build(angle, flat)) - target.teeth, -9, 20)
        if target.lips is None:
            tucked = lambda lower: self.build(jaw, target, 2.2, lower, -2.0)  # noqa: E731
            return tucked(_root(lambda lower: 1.5 - self.look(tucked(lower)).opening, -4, 18))
        upper, wanted, extra, lower = target.up * max(target.lips, 0), max(target.lips, 0.25), 0.0, 0.0
        for _ in range(4):
            lower = _root(lambda own: wanted - self.look(self.build(jaw, target, upper, own, extra)).opening, -14, 18, 18)
            if target.out <= 1:
                break
            # Rounded lips go forward together, also when the jaw takes the lower one back.
            seen = self.look(self.build(jaw, target, upper, lower, extra))
            extra += float(np.clip(seen.upper_out - seen.lower_out - 1, -4, 6)) * 0.8
        press = 1.2 if target.lips < 0 else 0.3 if target.lips == 0 else 0.0
        return self.build(jaw, target, upper, lower + press, extra)


def main() -> None:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--head", action="append", required=True, metavar="NAME=GLB")
    ask.add_argument("--work", type=work_folder, required=True)
    own = ask.parse_args()
    rows = []
    for name, path in (one.split("=", 1) for one in own.head):
        head = Head(Path(path))
        print(f"{name}, in mm: lip opening, corners apart, teeth gap")
        for shape, target in enumerate(TARGETS):
            made, told = head.solve(target), []
            for kind, pose in (("now", head.now(shape)), ("keyed", head.keyed(shape)), ("made", made)):
                told.append(f"{kind} {head.look(pose).opening:5.2f} {head.width(pose):3.0f} {head.teeth_gap(pose):5.1f}")
            print(f"  {shape:2} {target.name:8} " + " | ".join(told))
            for (bone, path_name), value in made.items():
                rows.append(f"{name}\t{shape}\t{bone}\t{path_name}\t{','.join(f'{part:.6f}' for part in value)}\n")
    (own.work / "poses.tsv").write_text("".join(rows), encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
