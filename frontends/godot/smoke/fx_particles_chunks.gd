# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the chunk particles (scripts/fx_particles_chunks.gd): a tiny
# synthetic model (a box) is exported to user://, no game content. Checks that make builds a
# GPUParticles3D "Chunks" with the mesh, amount, lifetime, box, spread, velocity and gravity of
# the data; that a missing model file, an empty chunk and a zero life give null; that two
# emitters of one chunk share the cached mesh; that drive switches emitting; and the tiers
# (0 and 1 hidden, 2 half the amount, 3 all). Prints FX_PARTICLES_CHUNKS_SMOKE_OK.
extends Node

const CHUNKS := preload("res://scripts/fx_particles_chunks.gd")
const DIR := "user://fx_particles_chunks_smoke"

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_particles_chunks_smoke FAIL: %s" % what)


func _near(a: float, b: float) -> bool:
	return absf(a - b) < 0.001


func _write_model(file: String) -> void:
	var root := Node3D.new()
	var mi := MeshInstance3D.new()
	mi.name = "Box"
	mi.mesh = BoxMesh.new()
	root.add_child(mi)
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	_check(doc.append_from_scene(root, state) == OK, "exported the synthetic model")
	_check(doc.write_to_filesystem(state, ProjectSettings.globalize_path(DIR + "/" + file)) == OK, "wrote " + file)
	root.free()


func _run() -> void:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR))
	_write_model("rubble.glb")
	var glb := ProjectSettings.globalize_path(DIR + "/emitter.glb")
	var e := {"update": "fountain", "chunk": "Rubble"}
	var c := {
		"birthrate": [4.0], "lifeexp": [2.0], "xsize": [200.0], "ysize": [100.0],
		"spread": [1.0], "velocity": [3.0], "randvel": [1.0], "mass": [1.0],
		"sizestart": [0.5], "sizemid": [0.5], "sizeend": [0.5], "particlerot": [2.0],
	}

	var p := CHUNKS.make(e, c, glb, 7)
	_check(p != null and p.name == "Chunks", "make returns Chunks")
	if p != null:
		var m := p.process_material as ParticleProcessMaterial
		_check(p.draw_pass_1 != null, "draw_pass_1 is the chunk mesh")
		_check(p.amount == 8, "amount 4 x 2 s (%d)" % p.amount)
		_check(_near(p.lifetime, 2.0), "lifetime")
		_check(not p.one_shot and not p.local_coords and p.fixed_fps == 30 and p.use_fixed_seed, "settings")
		_check(m.emission_box_extents.is_equal_approx(Vector3(1.0, 0.0, 0.5)), "box %s" % m.emission_box_extents)
		_check(_near(m.spread, rad_to_deg(0.5)), "spread %f" % m.spread)
		_check(_near(m.initial_velocity_min, 3.0) and _near(m.initial_velocity_max, 4.0), "velocity")
		_check(_near(m.gravity.y, -9.81), "gravity from mass %s" % m.gravity)
		_check(_near(m.angular_velocity_max, 720.0) and _near(m.angular_velocity_min, -720.0), "spin")
		_check(_near(m.scale_min, 0.5), "scale")
		_check(p.visibility_aabb.size.x > 8.0, "aabb covers the flight")

	# A rate that a clip reaches raises the amount (capped at 48); no mass: mild gravity.
	var no_mass := c.duplicate()
	no_mass.erase("mass")
	var q := CHUNKS.make(e, no_mass, glb, 8, 100.0)
	_check(q != null and q.amount == 48, "amount capped at 48")
	_check(q != null and _near(q.process_material.gravity.y, -2.0), "default gravity")
	# Shared cache between two emitters of one chunk.
	_check(q != null and p != null and q.draw_pass_1 == p.draw_pass_1, "mesh cache shared")

	# Nothing drawable.
	_check(CHUNKS.make({"chunk": "nofile"}, c, glb, 1) == null, "missing model file: null")
	_check(CHUNKS.make({"chunk": ""}, c, glb, 1) == null, "empty chunk: null")
	var no_life := c.duplicate()
	no_life["lifeexp"] = [0.0]
	_check(CHUNKS.make(e, no_life, glb, 1) == null, "zero life: null")
	var no_rate := c.duplicate()
	no_rate["birthrate"] = [0.0]
	_check(CHUNKS.make(e, no_rate, glb, 1) == null, "zero birthrate: null")

	if p != null:
		var holder := Node3D.new()
		holder.add_child(p)
		add_child(holder)
		CHUNKS.drive(holder, false, 1.0)
		_check(not p.emitting, "drive(false)")
		CHUNKS.drive(holder, true, 2.0)
		_check(p.emitting and _near(p.process_material.scale_min, 1.0), "drive(true) with size scale")
		CHUNKS.apply_tier(holder, 0)
		_check(not p.visible and not p.emitting, "tier 0 hidden")
		CHUNKS.apply_tier(holder, 1)
		_check(not p.visible and not p.emitting, "tier 1 hidden")
		CHUNKS.apply_tier(holder, 2)
		_check(p.visible and p.emitting and _near(p.amount_ratio, 0.5), "tier 2 half")
		CHUNKS.apply_tier(holder, 3)
		_check(p.visible and _near(p.amount_ratio, 1.0), "tier 3 full")
		CHUNKS.drive(holder, false, 1.0)
		CHUNKS.apply_tier(holder, 4)
		_check(not p.emitting, "a clip that switched it off stays off at tier 4")
		holder.queue_free()
	if q != null:
		q.free()

	if _failures == 0:
		print("FX_PARTICLES_CHUNKS_SMOKE_OK")
	get_tree().quit(0 if _failures == 0 else 1)
