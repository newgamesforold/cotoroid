# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow>=10", "psutil>=6"]
# ///
"""Compares loading a module from the game's own files, as the Siloxide frontend does it, with loading it from an asset cache.

    (cd frontends/siloxide && cargo build --release --example direct_load)
    uv run tooling/direct-load-bench.py --config <lab>/config/paths.toml --out <lab>/runs/<name> \
        [--scenes k1-patched:unk_m41aa,k1-modded:unk_m41aa] [--cards "rtx,radeon"] [--repeats 5]

The ways are `cache` and `live`. First each profile is prepared once, as the setup and the page for mods do it, and that is
timed too. Every run is a new process. The ways take turns, and each scene is shown once before it counts, so that shaders are
ready and the computer has the files in memory. A disk that has to be read is therefore NOT in these times.

The caches are not touched: the game gets a copy of the profile's cache under --out, made of hard links, and has a store of
textures of its own there. "All threads" is the work of the whole run in processor time, which says more than the clock when
the computer is busy with something else. Results come from the game's content, so --out has to be outside the
repository, and on the same disk as the caches. Leave the computer alone meanwhile. `--summary` only compares what is there.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
import tomllib
from pathlib import Path
from statistics import median

REPOSITORY = Path(__file__).resolve().parent.parent
PROGRAM = REPOSITORY / "frontends/siloxide/target/release/examples" / (
    "direct_load.exe" if sys.platform == "win32" else "direct_load"
)


# Files that a program may write anew are copied, so that the link does not lead into the cache.
def is_written(name: str) -> bool:
    return name.endswith(".json") or name in ("LATEST", "APPLIED")


def mirror(source: Path, target: Path) -> None:
    """The same files again, without their contents taking space twice."""
    for folder, _, files in os.walk(source):
        to = target / Path(folder).relative_to(source)
        to.mkdir(parents=True, exist_ok=True)
        for name in files:
            if (to / name).exists():
                continue
            link = shutil.copy2 if is_written(name) else os.link
            link(Path(folder) / name, to / name)


def copy_caches(config: Path, out: Path, profiles: set[str]) -> Path:
    """A configuration that names copies of the caches."""
    text = config.read_text(encoding="utf-8")
    known = tomllib.loads(text)
    lab = Path(os.environ.get("KOTOR_LAB_ROOT") or known["lab_root"]).expanduser()
    caches = lab / known["cache_root"]
    copies = out / "caches"
    for profile in profiles:
        assets = caches / profile / "assets"
        latest = (assets / "LATEST").read_text().strip()
        mirror(assets / latest, copies / profile / "assets" / latest)
        shutil.copy2(assets / "LATEST", copies / profile / "assets" / "LATEST")
        if (caches / profile / "audio").is_dir():
            mirror(caches / profile / "audio", copies / profile / "audio")
        if profile.endswith("modded"):
            mirror(caches / "mods", copies / "mods")
    lines = [
        f"cache_root = {json.dumps(copies.as_posix())}" if line.startswith("cache_root") else line
        for line in text.splitlines()
    ]
    own = out / "paths.toml"
    own.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return own


def run(command: list[str], card: str) -> tuple[int, float]:
    """Run it, and say how much memory it had at most and how long all its threads were at work."""
    import psutil

    # The converter has a list of cards of its own.
    power = {} if "rtx" in card.lower() or "geforce" in card.lower() else {"COTOROID_GPU_POWER": "low"}
    process = subprocess.Popen(command, env={**os.environ, **power}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    most, spent = 0, 0.0
    watched = psutil.Process(process.pid)
    while process.poll() is None:
        try:
            memory = watched.memory_info()
            most = max(most, getattr(memory, "peak_wset", memory.rss))
            times = watched.cpu_times()
            spent = times.user + times.system
        except psutil.Error:
            pass
        time.sleep(0.1)
    return most, spent


def pictures_apart(a: Path, b: Path) -> float | None:
    if not (a.exists() and b.exists()):
        return None
    from PIL import Image, ImageChops, ImageStat

    pictures = [Image.open(path).convert("RGB") for path in (a, b)]
    return sum(ImageStat.Stat(ImageChops.difference(*pictures)).mean) / 3


def sum_up(out: Path, plan: list[tuple[str, str]], cards: list[str], ways: list[str]) -> int:
    bad = 0
    lines = ["# Loading from the cache and without it", ""]
    for profile, module in plan:
        for card in cards:
            base = f"{profile}_{module}_{card}"
            lines += [f"## {module} ({profile}), {card}", ""]
            lines += [
                "| way | area there, s | lowest to highest | models there, s | session, s | all threads, s | most memory, GB | picture |",
                "|---|---|---|---|---|---|---|---|",
            ]
            notes = []
            first = None
            for way in ways:
                found = [json.loads(file.read_text(encoding="utf-8")) for file in sorted(out.glob(f"{base}_{way}_[0-9]*.json"))]
                good = [one for one in found if one["error"] is None]
                bad += len(found) - len(good)
                if not good:
                    lines.append(f"| {way} | NOT RUN |")
                    continue
                names = {one["card"] for one in good}
                if len(names) != 1 or card.lower() not in next(iter(names)).lower():
                    bad += 1
                    notes.append(f"- {way}: it ran on {names}")
                times = [one["area_s"] for one in good]
                apart = pictures_apart(out / f"{base}_{ways[0]}.png", out / f"{base}_{way}.png")
                first = first or median(times)
                lines.append(
                    f"| {way} | **{median(times):.2f}** ({median(times) - first:+.2f}) | {min(times):.2f} to {max(times):.2f}, "
                    f"{len(times)} runs | {median(one['models_s'] for one in good):.2f} "
                    f"| {median(one['session_s'] for one in good):.2f} | {median(one['threads_s'] for one in good):.1f} "
                    f"| {median(one['memory'] for one in good) / 1e9:.1f} "
                    f"| {'' if apart is None else f'{apart:.2f} of 255 apart'} |"
                )
                logged = {line: count for one in good for line, count in one["logged"].items()}
                notes += [f"- {way} logged: {line} ({count})" for line, count in list(logged.items())[:5]]
            lines += ["", *notes, ""]
    for file in sorted(out.glob("*_prepare.json")):
        found = json.loads(file.read_text(encoding="utf-8"))
        bad += found["error"] is not None
        lines.append(f"- {file.stem}: {found.get('prepare_s', 0):.1f} s. {found.get('note')} {found.get('encoder') or ''}")
    text = "\n".join(lines)
    (out / "summary.md").write_text(text, encoding="utf-8")
    print(text)
    return bad


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--scenes", default="k1-patched:unk_m41aa,k1-modded:unk_m41aa")
    parser.add_argument("--cards", default="rtx,radeon")
    parser.add_argument("--ways", default="cache,live")
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--summary", action="store_true")
    arguments = parser.parse_args()
    out = arguments.out.resolve()
    if out.is_relative_to(REPOSITORY):
        parser.error("--out has to be outside the repository")
    plan = [tuple(scene.split(":")) for scene in arguments.scenes.split(",")]
    cards, ways = arguments.cards.split(","), arguments.ways.split(",")
    if not arguments.summary:
        out.mkdir(parents=True, exist_ok=True)
        config = copy_caches(arguments.config, out, {profile for profile, _ in plan})
        for profile in sorted({profile for profile, _ in plan}):
            file = out / f"{profile}_prepare.json"
            if not file.exists():
                run([str(PROGRAM), "--config", str(config), "--profile", profile, "--prepare", "--out", str(file)], cards[0])
        for profile, module in plan:
            for card in cards:
                # Number 0 does not count: it prepares shaders and takes a picture.
                for number in range(arguments.repeats + 1):
                    # Another one begins each time, as the first may find a cooler computer.
                    turn = number % len(ways)
                    for way in ways[turn:] + ways[:turn]:
                        name = f"{profile}_{module}_{card}_{way}"
                        file = out / (f"{name}_{number}.json" if number else f"{name}_first.json")
                        command = [str(PROGRAM), "--config", str(config), "--profile", profile, "--module", module]
                        command += ["--card", card, "--out", str(file), "--shaders", str(out / f"shaders-{card}.bin")]
                        command += ["--asset-cache"] if way == "cache" else []
                        command += [] if number else ["--shot", str(out / f"{name}.png")]
                        file.unlink(missing_ok=True)
                        memory, spent = run(command, card)
                        if not file.exists():
                            file.write_text(json.dumps({"error": "it ended without a result"}), encoding="utf-8")
                        found = json.loads(file.read_text(encoding="utf-8"))
                        file.write_text(json.dumps({**found, "memory": memory, "threads_s": spent}, indent=1), encoding="utf-8")
                        print(f"{file.stem}: {found.get('area_s', found['error'])}", flush=True)
    return 1 if sum_up(out, plan, cards, ways) else 0


if __name__ == "__main__":
    sys.exit(main())
