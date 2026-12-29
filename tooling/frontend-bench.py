# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow>=10"]
# ///
"""Compares how long frames take in the Godot and the Siloxide frontend, with an installed game.

    cargo build --release -p cotoroid-godot
    (cd frontends/siloxide && cargo build --release)
    uv run tooling/frontend-bench.py --config <lab>/config/paths.toml --out <lab>/runs/<name> \
        [--scenes k1-patched:danm13,k2-patched:101per] [--presets High] [--sizes full,1280x720] [--repeats 5]

Both show the same area from the same camera in a window of the same size, with the same preset and without
waiting for the display. They take turns, one at a time, so that a computer that gets warm slows both. Each scene is
shown once before it counts, so that shaders are ready. A run that measured something else than it was asked for (another
size, vsync, another preset) is not used, and the comparison says so.

"faster" needs two things: the middle runs differ by 3 % or more, and no run of one is as slow as any run of the other.
Everything else is "even".

On a computer with several graphics cards, `--card radeon --godot-card 1` chooses the same one for both: Siloxide knows it by a
part of its name, Godot by its number in the list that it prints with `--verbose`. Runs on different cards are not compared.

Settings, saves and shaders of both programs are kept under --out, so the player's own are not touched. Pictures and
results come from the game's content: the folder has to be outside the repository. Leave the computer alone meanwhile,
and keep a laptop plugged in. `--summary` only compares what is there. Tests: `uv run tooling/frontend-bench-test.py`.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from statistics import median

REPOSITORY = Path(__file__).resolve().parent.parent
IS_WINDOWS = sys.platform == "win32"
FRONTENDS = ("siloxide", "godot")
# Below this many percent, two middle values count as the same.
LEAST = 3.0
# Fewer frames than this say little about the slowest one in a hundred.
FEWEST_FRAMES = 60
# So far may the worlds be apart when the measurement begins, in ticks of a sixtieth of a second.
TICKS_APART = 120
# Pictures of the same place differ by less than this on average, of 255. People who walk about account for some.
PICTURES_APART = 20.0


def cpu_of(found: dict) -> float:
    """What the main thread did in a frame, without waiting, on average."""
    if "cpu_ms" in found:
        return found["cpu_ms"]["mean"]
    # Godot's time for drawing includes waiting for the graphics card, so what it says of its own drawing is taken.
    phases = found["phases_ms"]
    return phases["physics"]["mean"] + phases["process"]["mean"] + found["render_cpu_ms"]["mean"]


METRICS = {
    "frame, middle": lambda found: found["frame_ms"]["p50"],
    "frame, slowest 1%": lambda found: found["frame_ms"]["p99"],
    "graphics card": lambda found: found["gpu_ms"]["p50"],
    "processor (about)": cpu_of,
    "loading, s": lambda found: found["info"]["load_s"],
}


def problems(found: dict, preset: str, size: list[int] | None) -> list[str]:
    """Why a run may not be compared."""
    if "failed" in found:
        return [found["failed"]]
    info = found["info"]
    wrong = []
    if size and list(map(int, info["size"])) != size:
        wrong.append(f"it was drawn at {info['size']} and not {size}")
    if info["vsync"] != 0:
        wrong.append("it waited for the display")
    if info.get("max_fps"):
        wrong.append(f"it was held to {info['max_fps']} frames a second")
    if str(info["preset"]).lower() != preset.lower():
        wrong.append(f"its preset was {info['preset']} and not {preset}")
    if found["count"] < FEWEST_FRAMES:
        wrong.append(f"it has only {found['count']} frames")
    if found["gpu_ms"]["p50"] <= 0:
        wrong.append("the graphics card gave no times")
    return wrong


def mismatches(ours: dict, theirs: dict) -> list[str]:
    """Why two runs that are fine by themselves may not be compared with each other."""
    a, b = ours["info"], theirs["info"]
    wrong = []
    if list(map(int, a["size"])) != list(map(int, b["size"])):
        wrong.append(f"the sizes are {a['size']} and {b['size']}")
    if abs(a["scale"] - b["scale"]) > 0.001:
        wrong.append(f"the render scales are {a['scale']} and {b['scale']}")
    if a["adapter"] != b["adapter"]:
        wrong.append(f"the graphics cards are {a['adapter']} and {b['adapter']}")
    if abs(a["tick"] - b["tick"]) > TICKS_APART:
        wrong.append(f"the worlds are at tick {a['tick']} and {b['tick']}")
    return wrong


def verdict(ours: list[float], theirs: list[float]) -> tuple[float, str]:
    """By how many percent the first are below the second, and which of them is faster."""
    a, b = median(ours), median(theirs)
    gain = (1 - a / b) * 100 if b else 0.0
    if gain >= LEAST and max(ours) < min(theirs):
        return gain, "siloxide faster"
    if gain <= -LEAST and min(ours) > max(theirs):
        return gain, "GODOT FASTER"
    return gain, "even"


def pictures_apart(a: Path, b: Path) -> float | None:
    if not (a.exists() and b.exists()):
        return None
    from PIL import Image, ImageChops, ImageStat

    small = [Image.open(path).convert("RGB").resize((160, 90)) for path in (a, b)]
    return sum(ImageStat.Stat(ImageChops.difference(*small)).mean) / 3


def scene_name(profile: str, module: str, preset: str, size: str) -> str:
    return f"{profile}_{module}_{preset.lower()}_{size}"


def sum_up(out: Path, plan: list[tuple[str, str, str, str]]) -> int:
    bad = 0
    lines = []
    for profile, module, preset, size in plan:
        name = scene_name(profile, module, preset, size)
        wanted = [int(side) for side in size.split("x")] if size != "full" else None
        runs: dict[str, list[dict]] = {}
        lines.append(f"\n## {module} ({profile}), {preset}, {size}\n")
        for frontend in FRONTENDS:
            runs[frontend] = []
            for file in sorted(out.glob(f"{name}_{frontend}_*.json")):
                found = json.loads(file.read_text(encoding="utf-8"))
                if wrong := problems(found, preset, wanted):
                    bad += 1
                    lines.append(f"- left out {file.name}: {'; '.join(wrong)}")
                else:
                    runs[frontend].append(found)
        ours, theirs = (runs[frontend] for frontend in FRONTENDS)
        if not (ours and theirs):
            bad += 1
            lines.append("- NO COMPARISON: a frontend has no run that counts")
            continue
        if wrong := {text for pair in zip(ours, theirs) for text in mismatches(*pair)}:
            bad += 1
            lines.append(f"- NO COMPARISON: {'; '.join(sorted(wrong))}")
            continue
        apart = pictures_apart(*(out / f"{name}_{frontend}_1.png" for frontend in FRONTENDS))
        if apart is None or apart > PICTURES_APART:
            lines.append(f"- LOOK AT THE PICTURES: {'one is missing' if apart is None else f'{apart:.0f} of 255 apart'}")
        lines.append(f"| {len(ours)} and {len(theirs)} runs | Siloxide | from – to | Godot | from – to | less | |")
        lines.append("|---|---:|---|---:|---|---:|---|")
        for metric, read in METRICS.items():
            a, b = [read(run) for run in ours], [read(run) for run in theirs]
            gain, who = verdict(a, b)
            sides = " | ".join(f"{median(one):.1f} | {min(one):.1f} – {max(one):.1f}" for one in (a, b))
            lines.append(f"| {metric} | {sides} | {gain:+.0f} % | {who} |")
        for title, key in (("Graphics card", "gpu_parts_ms"), ("Processor, one part can hold others", "work_ms")):
            parts = {part for run in ours for part in run[key]}
            all_parts = {part: median(run[key].get(part, 0.0) for run in ours) for part in parts}
            largest = sorted(all_parts.items(), key=lambda part: -part[1])[:18]
            lines.append(f"\n{title} (Siloxide): " + ", ".join(f"{part} {ms:.2f}" for part, ms in largest if ms >= 0.05))
        sections = {part for run in theirs for part in run["sections_ms"]}
        largest = sorted(((median(run["sections_ms"].get(p, {"mean": 0})["mean"] for run in theirs), p) for p in sections), reverse=True)
        lines.append("\nScripts (Godot): " + ", ".join(f"{part} {ms:.2f}" for ms, part in largest[:12] if ms >= 0.05))
    text = "\n".join(lines).strip() + "\n"
    (out / "summary.md").write_text(text, encoding="utf-8")
    print(text)
    return 1 if bad else 0


def own_folders(home: Path) -> dict[str, str]:
    """An environment in which a program keeps its files here."""
    names = ("APPDATA", "LOCALAPPDATA") if IS_WINDOWS else ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME")
    environment = dict(os.environ)
    for name in names:
        folder = home / name.lower()
        folder.mkdir(parents=True, exist_ok=True)
        environment[name] = str(folder)
    return environment


def stage_godot(out: Path, library: Path) -> Path:
    """The Godot project beside the release build of its library. Godot itself always asks for the debug build, which would
    make this frontend look slower than the one that players have."""
    stage = out / "godot"
    project = stage / "frontends/godot"
    shutil.copytree(REPOSITORY / "frontends/godot", project, dirs_exist_ok=True)
    debug = stage / "target/debug"
    debug.mkdir(parents=True, exist_ok=True)
    shutil.copy2(library, debug / library.name)
    return project


def command_of(frontend: str, given: argparse.Namespace, project: Path | None, scene: tuple, result: Path) -> list[str]:
    profile, module, preset, size = scene
    timing = {"out": result, "warm": given.warm, "span": given.span, "load-timeout": given.load_timeout}
    if frontend == "siloxide":
        command = [str(given.siloxide), "--config", str(given.config), "--profile", profile, "--module", module]
        command += ["--mute", "--autosave", "false", "--bench-preset", preset.capitalize()]
        command += ["--bench-size", size] if size != "full" else []
        return command + [text for name, value in timing.items() for text in (f"--bench-{name}", str(value))]
    command = [str(given.godot), "--path", str(project), "--disable-vsync", "--audio-driver", "Dummy"]
    command += ["--gpu-index", str(given.godot_card)] if given.godot_card is not None else []
    command += ["-w", "--resolution", size] if size != "full" else []
    command += ["-s", "res://smoke/frame_bench.gd", "--", f"--config={given.config}", f"--profile={profile}"]
    command += [f"--module={module}", f"--bench-preset={preset.lower()}"]
    return command + [f"--bench-{name}={value}" for name, value in timing.items()]


def run(frontend: str, given: argparse.Namespace, project: Path | None, scene: tuple, result: Path) -> None:
    result.unlink(missing_ok=True)
    command = command_of(frontend, given, project, scene, result)
    limit = given.load_timeout + given.warm + given.span + 20
    start = time.monotonic()
    log = result.with_suffix(".log")
    with log.open("wb") as file:
        try:
            environment = own_folders(given.out / "home" / frontend)
            if given.card:
                environment["SILOXIDE_GPU"] = given.card
            code = subprocess.run(command, stdout=file, stderr=subprocess.STDOUT, env=environment, timeout=limit).returncode
        except subprocess.TimeoutExpired:
            code = "timeout"
    if not result.exists():
        why = [line for line in log.read_text(encoding="utf-8", errors="replace").splitlines() if "FAILED" in line]
        result.write_text(json.dumps({"failed": why[0] if why else f"no result, exit {code}"}), encoding="utf-8")
    print(f"{result.stem}: exit {code}, {time.monotonic() - start:.0f} s", flush=True)


def main() -> int:
    # A console on Windows may not know every character of the table.
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--scenes", default="k1-patched:danm13,k1-patched:tar_m02ab,k1-patched:manm26ac")
    parser.add_argument("--presets", default="High", help="Low, Medium, High, Ultra, separated by commas")
    parser.add_argument("--sizes", default="full", help="full, or such as 1280x720, separated by commas")
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--warm", type=float, default=4)
    parser.add_argument("--span", type=float, default=6)
    parser.add_argument("--load-timeout", type=float, default=60)
    parser.add_argument("--card", help="the graphics card for Siloxide, a part of its name")
    parser.add_argument("--godot-card", type=int, help="the same card for Godot, its number")
    parser.add_argument("--summary", action="store_true")
    exe = ".exe" if IS_WINDOWS else ""
    library = "cotoroid_godot.dll" if IS_WINDOWS else "libcotoroid_godot.so"
    parser.add_argument("--siloxide", type=Path, default=REPOSITORY / f"frontends/siloxide/target/release/cotoroid{exe}")
    parser.add_argument("--godot-library", type=Path, default=REPOSITORY / "target/release" / library)
    parser.add_argument("--godot", default=os.environ.get("GODOT_BIN") or os.environ.get("GODOT") or "godot")
    given = parser.parse_args()
    given.out, given.config = given.out.resolve(), given.config.resolve()
    if given.out.is_relative_to(REPOSITORY):
        parser.error("--out has to be outside the repository: what is written comes from the game")
    plan = [
        (*scene.split(":", 1), preset, size)
        for scene in given.scenes.split(",")
        for preset in given.presets.split(",")
        for size in given.sizes.split(",")
    ]
    given.out.mkdir(parents=True, exist_ok=True)
    if given.summary:
        return sum_up(given.out, plan)
    for built in (given.siloxide, given.godot_library, given.config):
        if not built.exists():
            parser.error(f"{built} is not there")
    if (given.card is None) != (given.godot_card is None):
        parser.error("--card and --godot-card belong together")
    project = stage_godot(given.out, given.godot_library)
    for scene in plan:
        name = scene_name(*scene)
        for old in given.out.glob(f"{name}_*"):
            old.unlink()
        for frontend in FRONTENDS:
            first = given.out / f"first_{name}_{frontend}.json"
            run(frontend, given, project, scene, first)
        for number in range(1, given.repeats + 1):
            # Who comes first changes, so that neither always finds the computer warmer.
            for frontend in FRONTENDS if number % 2 else FRONTENDS[::-1]:
                run(frontend, given, project, scene, given.out / f"{name}_{frontend}_{number}.json")
    return sum_up(given.out, plan)


if __name__ == "__main__":
    sys.exit(main())
