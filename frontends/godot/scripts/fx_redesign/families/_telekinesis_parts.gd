# SPDX-License-Identifier: GPL-3.0-or-later
#
# Shared pieces of the telekinesis family (telekinesis.gd): the release flash, the Push impact
# shell, thrown dust and the tier 4 flight extras. Not a family (the leading "_" keeps the
# registry's scan off it).
extends RefCounted

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const LIGHT_PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")
const AURA := preload("res://scripts/fx_redesign/fx_body_aura.gd")
const FLASH_ENERGY := 2.0
const FLASH_RANGE := 4.0
const FLASH_S := 0.06



## A basis whose +y runs along `dir`.
static func basis_along(dir: Vector3) -> Basis:
	var y := dir.normalized() if dir.length() > 0.0001 else Vector3.UP
	var ref := Vector3.UP if absf(y.dot(Vector3.UP)) < 0.95 else Vector3.RIGHT
	var x := ref.cross(y).normalized()
	var z := x.cross(y).normalized()
	return Basis(x, y, z)


## The release flash (2.1: 0.06 s, force_rim, energy 2, 4 m). A power of a side (data: spells.2da) adds a few motes in
## its accent (gold rising, crimson sinking; brief 1.2a); telekinesis is universal in the data, so normally none.
static func flash(look: Node, at: Vector3) -> void:
	var kit: Node = look.kit
	kit.lights.flash(at, PALETTE.FORCE_RIM, FLASH_ENERGY, FLASH_RANGE, 0.0, FLASH_S * 0.5, FLASH_S * 2.0, bool(look.cast.get("player", false)))
	LIGHT_PARTS.sparkle(look, at, {2: 3, 3: 5, 4: 8}, {"shape": "sphere", "radius": 0.3, "cone_deg": 90.0, "speed": Vector2(0.3, 0.8), "life_s": 0.8})


## A Push impact shell on `entity`'s chest bulging away from `from` (radius r).
static func impact_shell(look: Node, entity: int, from: Vector3, r: float, grow_s := 0.1) -> Node:
	var kit: Node = look.kit
	var at: Vector3 = kit.point(entity, "chest")
	var d: MeshInstance3D = DISTORT.make(look, "hemisphere", {"radius": 1.0, "strength": 0.03, "edge_alpha": 0.5, "life": grow_s + 0.5})
	d.global_position = at
	var away := at - from
	away.y = 0.0
	d.global_basis = basis_along(away)
	var shell := ShellDriver.new()
	shell.part = d
	shell.radius = r
	shell.grow = grow_s
	look.add_part(shell)
	return shell


## Dust and grit thrown off `entity` away from `from` (the Push burst; counts per tier).
static func thrown_dust(look: Node, entity: int, from: Vector3, by_tier: Dictionary) -> void:
	var kit: Node = look.kit
	var at: Vector3 = kit.point(entity, "chest")
	var away := at - from
	away.y = 0.0
	away = away.normalized() if away.length() > 0.001 else Vector3.RIGHT
	DUST.burst(look, at, kit.particles(look, by_tier), {"dir": (away + Vector3(0.0, 0.25, 0.0)).normalized(), "cone_deg": 70.0,
		"speed": Vector2(3.0, 6.0), "gravity": -6.0, "life_s": 0.8, "size": Vector2(0.025, 0.07), "color": PALETTE.DUST})


## The Force's hold on a thrown body (brief 10 rule 1): a whole-body aura on its own meshes from the
## impact until it lands (fx_body_aura.gd `end_when_still`). A victim that saved is not thrown: a short
## faint flicker of it instead. Returns the aura or null.
static func held_aura(look: Node, entity: int, saved: bool) -> Node:
	if saved:
		return AURA.start(look, entity, {"mask": "whole", "intensity": 0.5, "fade_in": 0.05, "fade_out": 0.2, "life_s": 0.25})
	return AURA.start(look, entity, {"mask": "whole", "intensity": 0.9, "fade_in": 0.06, "fade_out": 0.35, "end_when_still": true,
		"flow": 0.35, "breakup": 0.8})


## A Push landing on `entity` (brief 9.1). A victim that saved plays the resisted read: the shell at 60 %
## size, half the dust thrown down at its feet, no flight extras (the core gives no flight).
static func push_on(look: Node, entity: int, from: Vector3, r: float, dust_by_tier: Dictionary, saved: bool) -> void:
	held_aura(look, entity, saved)
	if saved:
		impact_shell(look, entity, from, r * 0.6)
		var kit: Node = look.kit
		var half := {}
		for k in dust_by_tier:
			half[k] = maxi(int(dust_by_tier[k]) / 2, 1)
		DUST.burst(look, kit.feet(entity) + Vector3(0.0, 0.1, 0.0), kit.particles(look, half), {"dir": Vector3.UP, "cone_deg": 85.0,
			"speed": Vector2(1.0, 2.5), "gravity": -9.0, "life_s": 0.6, "size": Vector2(0.025, 0.07), "color": PALETTE.DUST, "shape": "ring", "radius": 0.3})
		return
	impact_shell(look, entity, from, r)
	thrown_dust(look, entity, from, dust_by_tier)
	flight_extras(look, entity, from)


## Tier 4 extras of a body thrown by the Force: a dust trail on its feet for the 30 flight ticks,
## a swept-dust decal where it stood, and a few dark debris flakes.
static func flight_extras(look: Node, entity: int, from: Vector3) -> void:
	if MODERN_FX.tier < MODERN_FX.ULTRA:
		return
	var kit: Node = look.kit
	var feet: Vector3 = kit.feet(entity)
	var away := feet - from
	away.y = 0.0
	away = away.normalized() if away.length() > 0.001 else Vector3.RIGHT
	var trail: Node = DUST.burst(look, feet, kit.particles(look, {4: 17}), {"emit_s": 0.5, "life_s": 0.6, "speed": Vector2(0.1, 0.4),
		"dir": Vector3.UP, "cone_deg": 120.0, "gravity": -0.5, "size": Vector2(0.06, 0.14), "color": PALETTE.DUST})
	if trail != null:
		trail.follow = func() -> Vector3: return kit.feet(entity)
	RINGS.decal(look, feet + away * 1.0, {"kind": "dust_sweep", "size": Vector3(1.0, 1.0, 2.0), "yaw": atan2(away.x, away.z), "alpha": 0.35, "life_s": 1.5})
	DUST.burst(look, kit.point(entity, "chest"), kit.particles(look, {4: 6}), {"dir": (away + Vector3.UP * 0.5).normalized(), "cone_deg": 80.0,
		"speed": Vector2(2.0, 4.5), "gravity": -9.8, "life_s": 1.0, "size": Vector2(0.03, 0.06), "color": Color(0.12, 0.11, 0.1),
		"flakes": true, "spin": 540.0, "fade": false})


## Grows an impact shell 0 -> radius in `grow` seconds, then lets its refraction fade (0.25 s).
class ShellDriver extends Node:
	var part: MeshInstance3D
	var radius := 1.2
	var grow := 0.1
	var age := 0.0
	var held := false

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if not is_instance_valid(part):
			return false
		var g := 1.0 - pow(1.0 - clampf(age / grow, 0.0, 1.0), 2.0)
		part.scale = Vector3.ONE * maxf(radius * g, 0.01)
		part.set_fade(1.0 if age < grow else exp(-(age - grow) / 0.1))
		return part.is_inside_tree() and age < grow + 0.5


