# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Shows modules of an installed game with the Siloxide frontend, and sums up what was wrong.

    uv run tooling/siloxide-tour.py --config <lab>/config/paths.toml --profile k1-patched \
        --out <lab>/runs/<name> [--modules danm13,tar_m02aa] [--shard 1/4] [--jobs 2]

Each module is a process of its own (`frontends/siloxide/examples/tour.rs`), so that a crash is one finding and
not the end. A module that already has a result is left out, so a run that was stopped goes on. `--summary` only
sums up.

Reports and pictures come from the game's content: the folder has to be outside the repository.
"""

import argparse
import json
import re
import subprocess
import sys
import time
import tomllib
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parent.parent
EXE = ".exe" if sys.platform == "win32" else ""
# Files that hold a part of a module, not one of their own.
PARTS = re.compile(r"(_s|_dlg|_adx|_a|_loc)$")


def game_folder(config: Path, profile: str) -> Path:
    paths = tomllib.loads(config.read_text(encoding="utf-8"))
    table = paths.get("k2", {}) if profile.startswith("k2") else paths
    patched = "patched_reference" if profile.startswith("k2") else "k1cp_reference"
    return Path(table["vanilla_reference" if profile.endswith("vanilla") else patched])


def modules_of(game: Path) -> list[str]:
    folder = next(path for path in game.iterdir() if path.name.lower() == "modules")
    files = [path for path in folder.iterdir() if path.suffix.lower() in (".mod", ".rim", ".erf")]
    names = {path.stem.lower() for path in files}
    # A name that ends like a part is one only if the rest is a module too.
    return sorted(name for name in names if PARTS.sub("", name) == name or PARTS.sub("", name) not in names)


def run(command: list[str], log: Path, timeout: float) -> tuple[int | str, float]:
    start = time.monotonic()
    with log.open("wb") as out:
        try:
            code = subprocess.run(command, stdout=out, stderr=subprocess.STDOUT, timeout=timeout).returncode
        except subprocess.TimeoutExpired:
            code = "timeout"
    return code, time.monotonic() - start


def visit(module: str, given: argparse.Namespace) -> dict:
    out: Path = given.out
    result = out / f"{module}.result.json"
    if result.exists():
        return json.loads(result.read_text(encoding="utf-8"))
    shared = ["--config", str(given.config), "--profile", given.profile]
    ticks = ["--ticks", str(given.ticks), "--seed", "1"]
    report = out / f"{module}.json"
    report.unlink(missing_ok=True)
    command = [str(given.tour), *shared, *ticks, "--module", module, "--out", str(out)]
    # Otherwise each new build of the program would make its shaders again, for twenty seconds.
    command += ["--shaders", str(out / "shaders.bin")]
    command += ["--pictures"] if given.pictures else []
    command += ["--measure", str(given.measure)] if given.measure else []
    code, seconds = run(command, out / f"{module}.log", given.timeout)
    found = json.loads(report.read_text(encoding="utf-8")) if report.exists() else {"module": module}
    found |= {"exit": code, "seconds": round(seconds, 1)}
    result.write_text(json.dumps(found, indent=1), encoding="utf-8")
    return found


def problems(found: dict) -> list[str]:
    """What is wrong with a module, each as a kind and a detail."""
    wrong = []
    if found.get("exit") != 0:
        wrong.append(f"stopped: {found.get('error') or found.get('exit')}")
        return wrong
    if not found.get("hears"):
        wrong.append("harness: the log was not heard")
    if found.get("failure"):
        wrong.append(f"failure: {found['failure']}")
    if not found.get("hash") or found["hash"] != found.get("twin_hash"):
        wrong.append("hash: not that of a world without a frontend")
    missing = found.get("missing", {})
    for room in missing.get("rooms", []):
        wrong.append(f"room {'not shown' if room['in_cache'] else 'not in the cache'}: {room['room']}")
    # What the content gives no model has no body in either frontend.
    for body in filter(lambda one: one["model"], missing.get("bodies", [])):
        where = "not shown" if body["in_cache"] else "not in the cache"
        wrong.append(f"{body['kind']} {where}: {body['model']}")
    chart = found.get("map") or {}
    # While a scene is shown there is no map.
    is_free = found.get("control") == "Player"
    if is_free and chart.get("name") and chart["has_map"] and not chart["is_shown"]:
        wrong.append(f"map: no picture ({chart['failed']})")
    wrong += [f"log: {line}" for line in found.get("logged", {})]
    if all(picture["deviation"] < 2 for picture in found.get("pictures", [])):
        wrong.append("picture: all of one colour")
    return wrong


def sum_up(all_found: list[dict]) -> int:
    kinds: Counter[str] = Counter()
    modules = {}
    for found in all_found:
        wrong = problems(found)
        modules[found["module"]] = wrong
        kinds.update({re.sub(r"[\d.]+", "#", one) for one in wrong})
    clean = sum(not wrong for wrong in modules.values())
    print(f"{len(modules)} modules, {clean} with nothing wrong")
    for kind, count in kinds.most_common(60):
        print(f"{count:5}  {kind[:200]}")
    for name in ("read_seconds", "show_seconds"):
        times = sorted((found[name], found["module"]) for found in all_found if name in found)
        if times:
            print(f"{name}: middle {times[len(times) // 2][0]:.1f}, longest {times[-1][0]:.1f} ({times[-1][1]})")
    return 0 if clean == len(modules) else 1


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--profile", required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--modules", default="", help="only these, separated by commas")
    parser.add_argument("--shard", default="1/1", help="which part of the list, such as 2/4")
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--ticks", type=int, default=600)
    parser.add_argument("--timeout", type=float, default=400)
    parser.add_argument("--measure", type=float, default=0)
    parser.add_argument("--pictures", action="store_true")
    parser.add_argument("--summary", action="store_true")
    built = REPOSITORY / "frontends/siloxide/target/debug/examples" / f"tour{EXE}"
    parser.add_argument("--tour", type=Path, default=built)
    given = parser.parse_args()
    given.out = given.out.resolve()
    if given.out.is_relative_to(REPOSITORY):
        parser.error("--out has to be outside the repository: what is written comes from the game")
    given.out.mkdir(parents=True, exist_ok=True)
    if given.summary:
        files = sorted(given.out.glob("*.result.json"))
        return sum_up([json.loads(file.read_text(encoding="utf-8")) for file in files])
    names = given.modules.split(",") if given.modules else modules_of(game_folder(given.config, given.profile))
    part, parts = map(int, given.shard.split("/"))
    names = names[part - 1 :: parts]
    with ThreadPoolExecutor(given.jobs) as pool:
        return sum_up(list(pool.map(lambda name: visit(name, given), names)))


if __name__ == "__main__":
    sys.exit(main())
