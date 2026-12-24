# SPDX-License-Identifier: GPL-3.0-or-later
#
# M0 palette of the effects redesign: the display
# colours every designed look takes its colour from, never a content colour. The same values are in
# `shaders/fx_palette.gdshaderinc` for shaders (keep the two in step; the fx_redesign smoke checks
# a few).
#
# API (static, no instance needed):
#   PALETTE.FORCE_CORE ...            the tokens as Color constants (display values, alpha 1)
#   PALETTE.color("force_core")       a token by its brief name; magenta (and a warning) for an
#                                     unknown name, so a typo shows on screen instead of hiding
#   PALETTE.hdr("light_white", 2.0)   the colour times an HDR multiplier (rgb only)
#   PALETTE.with_alpha(c, a)          the colour with alpha `a`
#   PALETTE.saturated(c, 1.3)         saturation raised (additive layers go through AgX, which
#                                     pales saturated colours: author at 1.3x, as the bolts do)
#   PALETTE.TOKENS                    every token by name (for the board and the smoke)
#   Limits from the brief: HDR_RELEASE_MAX (the release flash, the only moment above x2),
#   FORCE_MAX (force_rim: the Force is never whiter than this).
extends RefCounted

const FORCE_CORE := Color("#3A6BFF")
const FORCE_RIM := Color("#7FA6FF")
const FORCE_DEEP := Color("#14297A")
const LIGHT_HEART := Color("#FFD98A")
const LIGHT_WHITE := Color("#FFF4DC")
const DARK_INK := Color("#0A0306")
const DARK_BLOOD := Color("#5A0612")
const DARK_CRIMSON := Color("#C0182A")
const SITH_LIGHTNING_CORE := Color("#EAF0FF")
const SITH_LIGHTNING_BLOOM := Color("#5C7DFF")
const MIND_LIGHT := Color("#9FB8FF")
const MIND_DARK := Color("#5B2A8C")
const TECH_SHIELD := Color("#47E0FF")
const ION := Color("#4DF2E6")
const STUN_WHITE := Color("#D8F4FF")
const STASIS_ICE := Color("#9AD8FF")
const ELEC := Color("#CFE0FF")
const HASTE_AMBER := Color("#FFB347")
const VALOR_GOLD := Color("#FFC740")
const WEAK_RED := Color("#FF5A4D")
const POISON_BILE := Color("#5C6B1F")
const POISON_VEIN := Color("#061003")
const SLOW_SLATE := Color("#7F858F")
const SLOW_EDGE := Color("#6B4799")
const FIRE := Color("#FF6A1A")
const COLD := Color("#8CD1FF")
const ACID := Color("#9BE836")
const SONIC := Color("#C9C2E0")
## Telekinesis grit and dust (2.1): the floor's own tone by default.
const DUST := Color("#8A7F70")

## HDR multipliers named by the brief.
const HDR_LIGHT_WHITE := 2.0
const HDR_DARK_CRIMSON := 1.5
const HDR_SITH_CORE := 3.0
## Only a release flash may go above x2 (1.4 motion rule 1).
const HDR_RELEASE_MAX := 3.0
## The brightest the Force may get (1.2).
const FORCE_MAX := FORCE_RIM

const TOKENS := {
	"force_core": FORCE_CORE, "force_rim": FORCE_RIM, "force_deep": FORCE_DEEP,
	"light_heart": LIGHT_HEART, "light_white": LIGHT_WHITE,
	"dark_ink": DARK_INK, "dark_blood": DARK_BLOOD, "dark_crimson": DARK_CRIMSON,
	"sith_lightning_core": SITH_LIGHTNING_CORE, "sith_lightning_bloom": SITH_LIGHTNING_BLOOM,
	"mind_light": MIND_LIGHT, "mind_dark": MIND_DARK,
	"tech_shield": TECH_SHIELD, "ion": ION, "stun_white": STUN_WHITE, "stasis_ice": STASIS_ICE,
	"elec": ELEC, "haste_amber": HASTE_AMBER, "valor_gold": VALOR_GOLD, "weak_red": WEAK_RED,
	"poison_bile": POISON_BILE, "poison_vein": POISON_VEIN, "slow_slate": SLOW_SLATE, "slow_edge": SLOW_EDGE,
	"fire": FIRE, "cold": COLD, "acid": ACID, "sonic": SONIC, "dust": DUST,
}

## The accent a Force power adds to its Force blue, by side (brief 1.2a).
##   accent     the side's colour (gold for light, crimson for dark, force_rim for universal)
##   highlight  sparkle / glint colour
##   smoke      dark only: the ink that fouls the blue (normal blend); else transparent
##   deep       the side's shadow tone
##   blend      "add" for light and universal, "mix" for dark smoke
##   drift      +1 rises (light), -1 sinks (dark), 0 none (universal)
##   share      the most of the coloured light the accent may take (blue keeps the rest)
const ACCENTS := {
	"light": {"accent": LIGHT_HEART, "highlight": LIGHT_WHITE, "smoke": Color(0, 0, 0, 0), "deep": VALOR_GOLD,
		"blend": "add", "drift": 1.0, "share": 0.35},
	"dark": {"accent": DARK_CRIMSON, "highlight": DARK_CRIMSON, "smoke": DARK_INK, "deep": DARK_BLOOD,
		"blend": "mix", "drift": -1.0, "share": 0.35},
	"universal": {"accent": FORCE_RIM, "highlight": FORCE_RIM, "smoke": Color(0, 0, 0, 0), "deep": FORCE_DEEP,
		"blend": "add", "drift": 0.0, "share": 0.0},
}


static func accent(side: String) -> Dictionary:
	return ACCENTS.get(side, ACCENTS["universal"])


static var _warned := {}


## The token `name` (the brief's lowercase name).
static func color(name: String) -> Color:
	if TOKENS.has(name):
		return TOKENS[name]
	if not _warned.has(name):
		_warned[name] = true
		push_warning("fx_palette: no token %s (drawn magenta)" % name)
	return Color(1.0, 0.0, 1.0)


## `c` times `mult` (rgb only; alpha kept).
static func hdr(name_or_color: Variant, mult: float) -> Color:
	var c: Color = color(name_or_color) if name_or_color is String or name_or_color is StringName else name_or_color
	return Color(c.r * mult, c.g * mult, c.b * mult, c.a)


static func with_alpha(c: Color, a: float) -> Color:
	return Color(c.r, c.g, c.b, a)


## Saturation scaled by `amount` (1.3: the brief's authoring rule for additive layers).
static func saturated(c: Color, amount := 1.3) -> Color:
	var out := Color.from_hsv(c.h, clampf(c.s * amount, 0.0, 1.0), c.v, c.a)
	return out
