# SPDX-License-Identifier: GPL-3.0-or-later
#
# How much of the modern effects to draw: one tier that the effect scripts and shaders read.
# Presentation only, nothing here decides an outcome. The tier follows the Graphics page's
# effects level (and F8), and is 0 when the lighting is classic (F7), when the "Modern effects"
# setting is off, or with `--classic-fx`; at 0 every effect is the original's.
#
#   tier  effects level  what it adds
#   0     off, classic   the original sprites and materials
#   1     low            smooth lightmaps, soft particle edges, the cheap combat effects
#   2     fast           GPU particles, contact shadows
#   3     full           volumetric fog, reflection probes captured once, real character shadows
#   4     ultra          lit smoke, screen-space distortion
#
# Shaders read the same number as the global uniform `cot_fx_tier` (project.godot,
# [shader_globals]). A script that builds something per tier compares `version` to see a change.
extends RefCounted

const OFF := 0
const LOW := 1
const FAST := 2
const FULL := 3
const ULTRA := 4
const TIER_OF_EFFECTS := {"off": OFF, "low": LOW, "fast": FAST, "full": FULL, "ultra": ULTRA}
const GLOBAL_UNIFORM := &"cot_fx_tier"

## The current tier. The default is the default effects level's, for scripts run with no module.
static var tier := FULL
## Goes up each time the tier changes.
static var version := 0
## Whether the modern looks draw now (tier 1 and up). The effects redesign
## is the only modern design (
## the looks before it were removed); tier 0 is the original's.
static func redesign() -> bool:
	return tier > OFF


## The tier a set of switches means (pure, for the smokes).
static func tier_for(effects: String, modern_lighting: bool, setting_on: bool, classic_flag: bool) -> int:
	if not modern_lighting or not setting_on or classic_flag:
		return OFF
	return int(TIER_OF_EFFECTS.get(effects, OFF))


## Sets the tier from the switches; called by area_lighting.gd whenever one changes.
static func sync(effects: String, modern_lighting: bool, setting_on: bool, args := OS.get_cmdline_user_args()) -> void:
	var wanted := tier_for(effects, modern_lighting, setting_on, args.has("--classic-fx"))
	if wanted != tier:
		tier = wanted
		version += 1
	RenderingServer.global_shader_parameter_set(GLOBAL_UNIFORM, float(tier))


static func at_least(wanted: int) -> bool:
	return tier >= wanted
