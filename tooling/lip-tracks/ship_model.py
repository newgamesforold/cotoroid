# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Writes a trained model as Cotoroid reads it.

    uv run tooling/lip-tracks/ship_model.py <work folder>/model.npz

The file `crates/cotoroid-frontend/data/speech-model.bin` has the count of mixtures of a state, then for every
mixture its weight, its 39 means and its 39 variances, as little-endian numbers of 4 bytes.
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

from acoustic import Model

TARGET = Path(__file__).resolve().parents[2] / "crates/cotoroid-frontend/data/speech-model.bin"


def main() -> None:
    model = Model.load(Path(sys.argv[1]))
    if model.sounds != ["sil", *sorted(model.sounds[1:])]:
        sys.exit("the sounds are not silence and then the others in order")
    rows = np.concatenate([model.weight[:, None], model.mean, model.variance], axis=1).astype("<f4")
    TARGET.write_bytes(np.array([model.mixtures], "<u4").tobytes() + rows.tobytes())
    print(f"{len(model.sounds)} sounds, {model.mixtures} mixtures, {TARGET.stat().st_size} bytes")


if __name__ == "__main__":
    main()
