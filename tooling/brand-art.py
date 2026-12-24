# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow>=10"]
# ///
"""Draws Cotoroid's own emblem: window/taskbar icon and boot splash.

Original artwork, no game content: a gold octagonal plate holding two linked
tori, one gold and one blue (the "co-" and the "toroid" of the name). The wordmark uses the repo's Saira font (OFL).

    uv run tooling/brand-art.py

Writes frontends/godot/brand/{icon.png, icon.ico, splash.png} and the pictures of
the README, release notes and website, site/img/{banner.png, social.png, icon.png}.
`--site` writes only the last three.
"""

from __future__ import annotations

import math
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

REPO = Path(__file__).resolve().parent.parent
OUT = REPO / "frontends" / "godot" / "brand"
SITE = REPO / "site" / "img"
FONT = REPO / "frontends" / "godot" / "fonts" / "Saira.ttf"

BG = (5, 7, 13)
NAVY = (14, 26, 46)
PLATE = (11, 18, 32)
GOLD = (214, 181, 106)
GOLD_DARK = (122, 92, 42)

# Linked tori, in units where the octagon rim's mid-line has radius 82.
RING_RADIUS = 38.0
RING_OFFSET = 19.0
RING_WIDTH = 18.0
RING_GOLD = ((94, 69, 31), (227, 194, 122))  # back, front
RING_BLUE = ((36, 72, 110), (140, 202, 255))

SS = 4  # supersampling factor


def octagon(cx: float, cy: float, r: float) -> list[tuple[float, float]]:
    # Flat top and sides: vertices at 22.5 deg + k*45 deg.
    return [
        (cx + r * math.cos(math.radians(22.5 + 45 * k)), cy + r * math.sin(math.radians(22.5 + 45 * k)))
        for k in range(8)
    ]


Mat = list[list[float]]
Vec = tuple[float, float, float]


def _rot_x(a: float) -> Mat:
    c, s = math.cos(a), math.sin(a)
    return [[1, 0, 0], [0, c, -s], [0, s, c]]


def _rot_y(a: float) -> Mat:
    c, s = math.cos(a), math.sin(a)
    return [[c, 0, s], [0, 1, 0], [-s, 0, c]]


def _mul(a: Mat, b: Mat) -> Mat:
    return [[sum(a[i][k] * b[k][j] for k in range(3)) for j in range(3)] for i in range(3)]


def _apply(m: Mat, v: Vec) -> Vec:
    x, y, z = (sum(m[i][k] * v[k] for k in range(3)) for i in range(3))
    return (x, y, z)


def _mix(a: tuple[int, int, int], b: tuple[int, int, int], t: float) -> tuple[int, int, int]:
    t = max(0.0, min(1.0, t))
    r, g, bl = (round(a[i] + (b[i] - a[i]) * t) for i in range(3))
    return (r, g, bl)


def linked_tori(cx: float, cy: float, unit: float):
    """Depth-sorted tube segments (z, p0, p1, colour) of two linked rings seen at an angle.

    A Hopf link: the gold ring lies in the xy-plane, the blue one in the xz-plane,
    each passing through the other's hole; nearer segments are lighter.
    """
    view = _mul(_rot_y(math.radians(22)), _rot_x(math.radians(-62)))
    rings = [
        (view, (-RING_OFFSET, 0.0, 0.0), RING_GOLD),
        (_mul(view, _rot_x(math.radians(90))), (RING_OFFSET, 0.0, 0.0), RING_BLUE),
    ]
    segs = []
    n = 180
    for m, centre, ramp in rings:
        c = _apply(view, centre)
        e1, e2 = _apply(m, (1, 0, 0)), _apply(m, (0, 1, 0))
        pts = []
        for k in range(n + 1):
            u = 2 * math.pi * k / n
            pts.append(tuple(c[i] + RING_RADIUS * (math.cos(u) * e1[i] + math.sin(u) * e2[i]) for i in range(3)))
        for a, b in zip(pts, pts[1:]):
            z = (a[2] + b[2]) / 2
            col = _mix(ramp[0], ramp[1], z / RING_RADIUS / 2 + 0.5)
            segs.append((z, (cx + a[0] * unit, cy + a[1] * unit), (cx + b[0] * unit, cy + b[1] * unit), col))
    segs.sort(key=lambda t: t[0])
    return segs


def emblem(size: int) -> Image.Image:
    """The emblem on a transparent square, `size` pixels."""
    s = size * SS
    c = s / 2
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    # Gold rim with a darker bevel, then the plate.
    d.polygon(octagon(c, c, s * 0.49), fill=GOLD_DARK)
    d.polygon(octagon(c, c, s * 0.47), fill=GOLD)
    d.polygon(octagon(c, c, s * 0.43), fill=GOLD_DARK)
    d.polygon(octagon(c, c, s * 0.415), fill=PLATE)

    # Two linked tori, drawn back to front as round-capped tube segments.
    unit = s * 0.45 / 82
    w = RING_WIDTH * unit
    for _, p0, p1, col in linked_tori(c, c, unit):
        d.line((p0, p1), fill=col, width=max(1, round(w)))
        for x, y in (p0, p1):
            d.ellipse((x - w / 2, y - w / 2, x + w / 2, y + w / 2), fill=col)

    return img.resize((size, size), Image.LANCZOS)


def splash(w: int, h: int) -> Image.Image:
    img = Image.new("RGBA", (w, h), BG + (255,))

    # Radial navy glow fading exactly to BG at the edges (so the bg_color
    # around a letterboxed splash matches).
    small = Image.new("RGB", (w // 8, h // 8))
    px = small.load()
    sw, sh = small.size
    for y in range(sh):
        for x in range(sw):
            dx = (x - sw / 2) / (sw / 2)
            dy = (y - sh * 0.45) / (sh / 2)
            t = max(0.0, 1.0 - math.hypot(dx * 0.9, dy * 1.2))
            t = t * t
            px[x, y] = tuple(round(BG[i] + (NAVY[i] - BG[i]) * t) for i in range(3))
    img.paste(small.resize((w, h), Image.BICUBIC), (0, 0))

    # Seeded starfield.
    rng = random.Random(1977)
    d = ImageDraw.Draw(img)
    for _ in range(420):
        x, y = rng.uniform(0, w), rng.uniform(0, h)
        b = rng.random() ** 3
        a = int(40 + 170 * b)
        rr = 0.6 + 1.2 * b
        d.ellipse((x - rr, y - rr, x + rr, y + rr), fill=(200, 215, 255, a))

    e = emblem(int(h * 0.40))
    img.alpha_composite(e, ((w - e.width) // 2, int(h * 0.20)))

    # Wordmark, letter-spaced.
    text = "COTOROID"
    fsize = int(h * 0.085)
    font = ImageFont.truetype(str(FONT), fsize)
    try:
        font.set_variation_by_axes([600])
    except Exception:
        pass
    track = fsize * 0.38
    widths = [font.getlength(ch) for ch in text]
    total = sum(widths) + track * (len(text) - 1)
    x = (w - total) / 2
    y = h * 0.69
    for ch, cw in zip(text, widths):
        d.text((x, y), ch, font=font, fill=GOLD)
        x += cw + track

    # Thin rules either side of a small diamond under the wordmark.
    ry = int(y + fsize * 1.45)
    half = total / 2
    cx = w / 2
    d.line((cx - half, ry, cx - 14, ry), fill=GOLD_DARK, width=2)
    d.line((cx + 14, ry, cx + half, ry), fill=GOLD_DARK, width=2)
    d.polygon([(cx, ry - 6), (cx + 6, ry), (cx, ry + 6), (cx - 6, ry)], fill=GOLD)
    return img.convert("RGB")


def banner(w: int, h: int) -> Image.Image:
    """The emblem with the wordmark beside it, on the starfield."""
    img = Image.new("RGBA", (w, h), BG + (255,))
    rng = random.Random(1977)
    sky = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(sky)
    for _ in range(w * h // 5000):
        x, y = rng.uniform(0, w), rng.uniform(0, h)
        b = rng.random() ** 3
        rr = 0.6 + 1.2 * b
        d.ellipse((x - rr, y - rr, x + rr, y + rr), fill=(200, 215, 255, int(40 + 170 * b)))
    img.alpha_composite(sky)

    e = emblem(round(w * 0.2))
    fsize = round(w * 0.075)
    font = ImageFont.truetype(str(FONT), fsize)
    font.set_variation_by_axes([600])
    track = fsize * 0.24
    widths = [font.getlength(ch) for ch in "COTOROID"]
    text_w = sum(widths) + track * (len(widths) - 1)
    gap = w * 0.045
    x = (w - e.width - gap - text_w) / 2
    img.alpha_composite(e, (round(x), (h - e.height) // 2))
    x += e.width + gap
    d = ImageDraw.Draw(img)
    for ch, cw in zip("COTOROID", widths):
        d.text((x, h / 2), ch, font=font, fill=GOLD, anchor="lm")
        x += cw + track
    return img.convert("RGB")


def site_art() -> None:
    SITE.mkdir(parents=True, exist_ok=True)
    banner(1600, 440).save(SITE / "banner.png", optimize=True)
    banner(1280, 640).save(SITE / "social.png", optimize=True)
    emblem(128).save(SITE / "icon.png", optimize=True)
    print(f"wrote {SITE}")


def main() -> None:
    site_art()
    if "--site" in sys.argv[1:]:
        return
    OUT.mkdir(parents=True, exist_ok=True)
    icon = emblem(256)
    icon.save(OUT / "icon.png")
    icon.save(OUT / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    splash(1920, 1080).save(OUT / "splash.png", optimize=True)
    print(f"wrote {OUT}")


if __name__ == "__main__":
    main()
