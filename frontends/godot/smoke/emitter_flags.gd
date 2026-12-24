# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the emitter flags word (audit C10; scripts/emitter_flags.gd, emitters.gd,
# fx_particles.gd). Synthetic emitter nodes with their data in `extras.kotor`; no game content.
#   - INHERIT on a `normal` fountain makes its particles ride the emitter (local coordinates), in the
#     original view and the GPU view; in another render mode the world is kept, and it is counted;
#   - RANDOM gives a flipbook a spread of start frames, in both views; without the bit the start is fixed;
#   - bits that are not acted on (bounce, wind, tinted, ...) are counted by name in `flag_seen`;
#   - a cache of converter v17 or older (no `depth_texture` key, a wrong word) is read as no flags and
#     counted in `flags_old_cache`;
#   - the converter's two spellings of "no flags" and an unknown high bit are counted.
# Prints EMITTER_FLAGS_OK.
extends Node

const EMITTERS := preload("res://scripts/emitters.gd")
const FX := preload("res://scripts/fx_particles.gd")
const FLAGS := preload("res://scripts/emitter_flags.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const DIR := "user://emitter_flags_smoke"
const MODEL := DIR + "/model.glb"

var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("emitter_flags FAIL: %s" % what)


# It rises 4.4 m in its life, so it is not stationary smoke (which keeps the original) and gets a GPU view.
func _grey_smoke(node_name: String, flags: int, render := "normal", grid := Vector2i(1, 1), with_marker := true) -> Node3D:
	var n := Node3D.new()
	n.name = node_name
	var e := {"update": "fountain", "render": render, "blend": "normal", "chunk": "",
		"texture_uri": "soft.png", "x_grid": grid.x, "y_grid": grid.y, "flags": flags}
	if with_marker:
		e["depth_texture"] = "null"
	n.set_meta("extras", {"kotor": {
		"type": "emitter",
		"emitter": e,
		"static_controllers": {"colormid": [0.5, 0.5, 0.5], "lifeexp": [4.0], "sizestart": [0.5], "sizemid": [1.0],
			"sizeend": [2.0], "velocity": [1.0], "randvel": [0.2], "birthrate": [10.0], "xsize": [10.0], "ysize": [10.0],
			"framestart": [0.0], "frameend": [float(grid.x * grid.y - 1)]},
	}})
	return n


func _view(node: Node3D, view_name: String) -> Node:
	return node.get_node_or_null(view_name)


func _ready() -> void:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR))
	var soft := Image.create(16, 16, false, Image.FORMAT_RGBA8)
	for y in 16:
		for x in 16:
			var d := Vector2(x - 7.5, y - 7.5).length() / 7.5
			soft.set_pixel(x, y, Color(0.8, 0.8, 0.8, clampf(1.0 - d, 0.0, 1.0) * 0.8))
	_check(soft.save_png(DIR + "/soft.png") == OK, "wrote soft.png")
	MODERN_FX.tier = MODERN_FX.FULL

	var root := Node3D.new()
	add_child(root)
	var rides := _grey_smoke("rides", FLAGS.INHERIT)
	var flat := _grey_smoke("flat", FLAGS.INHERIT, "billboard_to_world_z")
	var plain := _grey_smoke("plain", 0)
	var sheet_random := _grey_smoke("sheet_random", FLAGS.RANDOM, "normal", Vector2i(2, 2))
	var sheet_fixed := _grey_smoke("sheet_fixed", 0, "normal", Vector2i(2, 2))
	var counted := _grey_smoke("counted", 0x004 | 0x008 | 0x010 | 0x100 | 0x1000 | 0x20000)
	var old := _grey_smoke("old", 0x4C4C55, "normal", Vector2i(1, 1), false)
	for n in [rides, flat, plain, sheet_random, sheet_fixed, counted, old]:
		root.add_child(n)
	var stats := EMITTERS.apply(root, MODEL)

	var p_rides := _view(rides, "Particles") as CPUParticles3D
	_check(p_rides != null and p_rides.local_coords, "INHERIT on a normal fountain: the particles ride the emitter")
	var g_rides := _view(rides, FX.GPU_NAME) as GPUParticles3D
	_check(g_rides != null and g_rides.local_coords, "... in the GPU view too")
	var p_flat := _view(flat, "Particles") as CPUParticles3D
	_check(p_flat != null and not p_flat.local_coords, "INHERIT in another render mode keeps the world, as before")
	var p_plain := _view(plain, "Particles") as CPUParticles3D
	_check(p_plain != null and not p_plain.local_coords, "no flags: the world, as before")
	_check(int(stats.get("flag_acted.inherit", 0)) == 1, "one emitter acted on for INHERIT (%s)" % [stats])
	_check(int(stats.get("flag_seen.inherit", 0)) == 2, "two set the bit: counted (%s)" % [stats])

	var p_rand := _view(sheet_random, "Particles") as CPUParticles3D
	var p_fixed := _view(sheet_fixed, "Particles") as CPUParticles3D
	_check(p_rand != null and p_rand.anim_offset_max > p_rand.anim_offset_min, "RANDOM: a spread of start frames (%f..%f)" % [p_rand.anim_offset_min, p_rand.anim_offset_max])
	_check(p_fixed != null and is_equal_approx(p_fixed.anim_offset_max, p_fixed.anim_offset_min), "no RANDOM: one start frame")
	var g_rand := _view(sheet_random, FX.GPU_NAME) as GPUParticles3D
	var pm := g_rand.process_material as ParticleProcessMaterial if g_rand != null else null
	_check(pm != null and pm.anim_offset_max > pm.anim_offset_min, "... in the GPU view too")
	_check(int(stats.get("flag_acted.random", 0)) == 1, "one emitter acted on for RANDOM")

	var seen := {}
	for k in stats:
		if String(k).begins_with("flag_seen."):
			seen[String(k).substr(10)] = stats[k]
	_check(int(seen.get("affected_wind", 0)) == 1 and int(seen.get("tinted", 0)) == 1 and int(seen.get("bounce", 0)) == 1, "wind, tinted and bounce are counted, not acted on (%s)" % [seen])
	_check(int(seen.get("unknown_0x1000", 0)) == 1 and int(seen.get("unknown_high", 0)) == 1, "unknown bits are counted (%s)" % [seen])
	_check(int(seen.get("inherit_local", 0)) == 1, "inherit_local is counted (it is what the world already is)")
	_check(stats["flags_old_cache"] == 1, "a cache without `depth_texture` is counted (%d)" % stats["flags_old_cache"])
	_check(int(seen.get("inherit", 0)) == 2 and not seen.has("p2p"), "the old cache's word 0x4C4C55 was not read as flags (%s)" % [seen])
	_check(FLAGS.bits({"flags": 0x4C4C55}) == 0 and FLAGS.bits({"flags": 0x22, "depth_texture": ""}) == 0x22, "bits() trusts only a v18 emitter")
	_check(not FLAGS.rides({"flags": 0x40, "depth_texture": "null", "render": "aligned_to_world_z"}), "rides() is normal-mode only")

	# P2P and P2P_SEL (v0.4.0): P2P alone is the attraction ("gravity") type, the only one that applies drag.
	var v17 := {"flags": 1}   # no depth_texture: a converter v17 word is not read
	_check(FLAGS.p2p_gravity({"flags": 0x001, "depth_texture": ""}) and not FLAGS.p2p_bezier({"flags": 0x001, "depth_texture": ""}), "P2P alone is the gravity type")
	_check(FLAGS.p2p_bezier({"flags": 0x003, "depth_texture": ""}) and not FLAGS.p2p_gravity({"flags": 0x003, "depth_texture": ""}), "P2P with P2P_SEL is the bezier type")
	_check(not FLAGS.p2p_gravity({"flags": 0x002, "depth_texture": ""}) and not FLAGS.p2p_gravity(v17) and not FLAGS.p2p_gravity({"depth_texture": ""}), "P2P_SEL alone, an old cache and no flags are neither")
	var dragged := {"drag": [0.6], "velocity": [10.0], "randvel": [2.0]}
	_check(FX.drag_applies({"flags": 1, "depth_texture": ""}, dragged) and not FX.drag_applies({"flags": 3, "depth_texture": ""}, dragged)
		and not FX.drag_applies({"flags": 0, "depth_texture": ""}, dragged), "drag acts on the gravity type only")
	_check(not FX.drag_applies({"flags": 1, "depth_texture": ""}, {"drag": [0.0], "velocity": [10.0]}) and not FX.drag_applies({"flags": 1, "depth_texture": ""}, {"drag": [1.0], "velocity": [10.0]}),
		"a drag of 0 (unset) or 1 slows nothing")

	if _failures == 0:
		print("EMITTER_FLAGS_OK: inherit and random acted on in both views, other bits counted, old caches ignored")
		get_tree().quit(0)
	else:
		get_tree().quit(1)
