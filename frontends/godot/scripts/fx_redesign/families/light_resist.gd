# SPDX-License-Identifier: GPL-3.0-or-later
#
# Resistance family of the effects redesign: Energy
# Resistance, Improved Energy Resistance, Resist Force and Force Immunity. An invisible protection:
# a brief statement, then a near-invisible idle. Release: a thin Voronoi lattice sphere (1.1 m) sweeps
# over the body from the head to the feet in 0.4 s (energy: `force_rim`; force:
# `force_core`; a light-side cast adds gold nodes and rising gold sparkles, brief 1.2a). Idle: only a fresnel rim at 10 % (15 % for the improved and
# immunity forms, whose sweep runs twice), so it never stacks with the barrier family's volumes.
# On a damage tick on the protected creature (tier 2+) a patch of the lattice lights for 0.25 s; at
# tier 3 with a small refraction. The patch is placed on the side facing the camera: the runner's
# `on_pulse` carries no hit direction, and the core's events are what tell it the protection worked.
# End: the rim fades in 0.5 s.
extends "res://scripts/fx_redesign/fx_family.gd"

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")

## The energy lattice is a Force effect too (brief 1.2a): lighter Force blue, not the technology teal.
const ENERGY_LINE := Color("#7FA6FF")
const IDLE_RIM := 0.10
const IDLE_RIM_IMPROVED := 0.15
const SWEEP_S := 0.4
const SWEEP_GAP_S := 0.45


func id() -> String:
	return "light_resist"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_RESIST_COLD_HEAT_ENERGY": "energy",
		"FORCE_POWER_RESIST_POISON_DISEASE_SONIC": "improved_energy",
		"FORCE_POWER_RESIST_FORCE": "force",
		"FORCE_POWER_FORCE_IMMUNITY": "force_immunity",
	}


func row_looks() -> Dictionary:
	return {
		"VFX_PRO_RESIST_ELEMENTS": {"look": "energy", "power": "FORCE_POWER_RESIST_COLD_HEAT_ENERGY"},
		"VFX_PRO_RESIST_FORCE": {"look": "force", "power": "FORCE_POWER_RESIST_FORCE"},
		"VFX_PRO_RESIST_POISON": {"look": "improved_energy", "power": "FORCE_POWER_RESIST_POISON_DISEASE_SONIC"},
	}


func make_cast_look(look: String, _kit: Node) -> Node3D:
	match look:
		"energy", "improved_energy", "force", "force_immunity":
			return ResistLook.new(look)
	return null


class ResistLook extends PARTS.HoldLook:
	var kind := "energy"
	var twice := false
	var line := ENERGY_LINE
	var nodes := 0.0
	var idle := IDLE_RIM
	var cells := 3.2

	func _init(which := "energy") -> void:
		kind = which
		twice = which == "improved_energy" or which == "force_immunity"
		idle = IDLE_RIM_IMPROVED if twice else IDLE_RIM
		if which == "force" or which == "force_immunity":
			line = PALETTE.FORCE_CORE
			nodes = 0.9
		if which == "force_immunity":
			cells = 4.6   # denser cells: the stronger form (brief 9.13)

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "both", gather_s, {"motes": 8})

	func released_hook() -> void:
		var t := int(cast.target) if int(cast.target) >= 0 else int(cast.caster)
		PARTS.flash(self, kit.point(t, "chest"), line, 0.9, 3.0, 0.15, 0.6)

	func arm(entity: int) -> Dictionary:
		# The lattice is Force blue; its nodes carry the side's accent (gold for light, crimson for dark, none for universal).
		var lit := str(side()) != "universal"
		var lat: MeshInstance3D = PARTS.lattice(self, entity, {"line": line, "node": PARTS.accent_color(self),
			"node_amount": (nodes if nodes > 0.0 else 0.5) if lit else 0.0, "alpha": 1.6 if kind.begins_with("force") else 1.1, "cells": cells})
		PARTS.sparkle(self, kit.feet(entity), {2: 8, 3: 12, 4: 16}, {"shape": "ring", "radius": 0.5, "emit_s": 0.4, "cone_deg": 30.0,
			"speed": Vector2(0.4, 0.8), "life_s": 1.0})
		lat.start_sweeps(2 if twice else 1, SWEEP_GAP_S)
		var rim: MeshInstance3D = PARTS.rim(self, entity, {"kind": "capsule", "color_low": line, "rim_power": 2.2, "gain": 1.4})
		rim.level = 0.0
		return {"lattice": lat, "rim": rim, "sweep_total": SWEEP_S + (SWEEP_GAP_S if twice else 0.0) + 0.2}

	func step_state(_entity: int, st: Dictionary, _dt: float) -> void:
		var rim: Variant = st.rim
		if is_instance_valid(rim) and rim is Node:
			var ramp := smoothstep(float(st.sweep_total) * 0.6, float(st.sweep_total) + 0.2, float(st.t))
			rim.level = idle * ramp * fade_of(st)

	## The core's damage ticks on a protected creature say nothing about what the protection did (a blaster bolt is
	## not stopped by Energy Resistance, and a negated Force power does no damage), so no patch lights here (brief 9.13).
	func on_pulse(_entity: int) -> void:
		pass

	## Energy Resistance soaked a hit of damage type `type_name` ("sonic", "fire", "cold", "elec"; the palette's token): the
	## patch lights in the type's colour at its centre with a force_core lattice edge. Called by the runner when it routes
	## the soak (not yet: see the report); kind "force" and "force_immunity" use `on_negate`.
	func on_soak(entity: int, type_name: String, from_dir := Vector3.ZERO) -> void:
		if kind == "force" or kind == "force_immunity":
			return
		_patch(entity, PALETTE.color(type_name), from_dir)

	## A hostile Force power was negated: the patch lights on the side facing the caster of that power (`from_dir`, from the
	## protected creature towards the caster; zero: towards the camera), and the incoming power plays its resisted read.
	func on_negate(entity: int, from_dir := Vector3.ZERO) -> void:
		if kind == "force" or kind == "force_immunity":
			_patch(entity, line, from_dir)

	func _patch(entity: int, centre_colour: Color, from_dir: Vector3) -> void:
		if not states.has(entity) or MODERN_FX.tier < MODERN_FX.FAST:
			return
		var st: Dictionary = states[entity]
		var lat: Variant = st.lattice
		if not (is_instance_valid(lat) and lat is Node) or float(st.ending) >= 0.0:
			return
		var chest: Vector3 = kit.point(entity, "chest")
		var toward := from_dir
		toward.y = 0.0
		if toward.length() < 0.001:
			toward = Vector3.BACK
			var cam: Camera3D = kit.camera()
			if cam != null:
				toward = cam.global_position - chest
				toward.y = 0.0
				toward = toward.normalized() if toward.length() > 0.001 else Vector3.BACK
		toward = toward.normalized()
		var spot := chest + toward * 0.95 + Vector3(randf_range(-0.2, 0.2), randf_range(-0.25, 0.35), 0.0)
		lat.hit(spot, centre_colour)
		if MODERN_FX.tier >= MODERN_FX.FULL:
			var d: MeshInstance3D = DISTORT.make(self, "sphere", {"radius": 1.0, "strength": 0.02, "edge": centre_colour, "edge_alpha": 0.0, "body_glow": 0.0, "life": 0.3})
			d.global_position = spot
			PARTS.grow(self, d, 0.2, 0.45, 0.25, 0.5)
