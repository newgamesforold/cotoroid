# SPDX-License-Identifier: GPL-3.0-or-later
#
# Synthetic sources of the effects gallery (smoke/effects_gallery.gd): textures made in code and
# written to user://effects_gallery/, emitter models built with the helpers of
# smoke/fx_particles.gd, and the stub world and module that scripts/combat_fx.gd and
# scripts/visual_fx.gd talk to. No game content. Used by a station when the asset cache has no
# model for it (the label then says "synthetic").
extends RefCounted

const EMITTERS := preload("res://scripts/emitters.gd")
const PARTICLE_SMOKE := preload("res://smoke/fx_particles.gd")
const EX_SMOKE := preload("res://smoke/explosion_fx.gd")
const DIR := "user://effects_gallery"

var _helper: Node = null
var _written := false


func free_helper() -> void:
	if _helper != null and is_instance_valid(_helper):
		_helper.free()


static func dir_abs() -> String:
	return ProjectSettings.globalize_path(DIR)


## A path inside the synthetic folder (absolute, so Image.load_from_file takes it).
static func path(file: String) -> String:
	return dir_abs().path_join(file)


# ---- textures ----

func write_textures() -> void:
	if _written:
		return
	_written = true
	DirAccess.make_dir_recursive_absolute(dir_abs())
	var noise := FastNoiseLite.new()
	noise.frequency = 0.07
	var puff := Image.create(64, 64, false, Image.FORMAT_RGBA8)
	var flame := Image.create(64, 64, false, Image.FORMAT_RGB8)
	var glow := Image.create(64, 64, false, Image.FORMAT_RGB8)
	var card := Image.create(64, 64, false, Image.FORMAT_RGBA8)
	for y in 64:
		for x in 64:
			var d := Vector2(x - 31.5, y - 31.5).length() / 31.5
			var n := 0.5 + 0.5 * noise.get_noise_2d(x, y)
			puff.set_pixel(x, y, Color(0.82, 0.82, 0.82, clampf((1.0 - d) * (0.55 + 0.7 * n), 0.0, 1.0) * 0.85))
			var f := clampf(1.0 - d, 0.0, 1.0)
			flame.set_pixel(x, y, Color(f, f * f * 0.65, f * f * f * 0.2))
			glow.set_pixel(x, y, Color.WHITE * (f * f))
			# A leaf: an ellipse standing on its tip, with a pale vein.
			var ex := (x - 31.5) / 14.0
			var ey := (y - 31.5) / 29.0
			var inside := ex * ex + ey * ey < 1.0
			var vein := absf(x - 31.5) < 1.2
			card.set_pixel(x, y, Color(0.75, 0.9, 0.7, 1.0) if vein and inside else (Color(0.2, 0.55, 0.15, 1.0) if inside else Color(0, 0, 0, 0)))
	puff.save_png(path("puff.png"))
	flame.save_png(path("flame.png"))
	glow.save_png(path("glow.png"))
	card.save_png(path("card.png"))
	var plain := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	plain.fill(Color.WHITE)
	plain.save_png(path("plain.png"))
	# A box to throw as a chunk.
	var root := Node3D.new()
	var mi := MeshInstance3D.new()
	mi.name = "Rubble"
	var box := BoxMesh.new()
	box.size = Vector3(0.18, 0.12, 0.15)
	var mat := StandardMaterial3D.new()
	mat.albedo_color = Color(0.35, 0.3, 0.27)
	box.material = mat
	mi.mesh = box
	root.add_child(mi)
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	if doc.append_from_scene(root, state) == OK:
		doc.write_to_filesystem(state, path("rubble.glb"))
	root.free()


# ---- emitter models ----

func _grey(v: float) -> Array:
	return [v, v, v]


## A synthetic emitter model for a gallery station (the emitters drawn by EMITTERS.apply),
## or null for an id that is not an emitter station.
func emitter_model(id: String) -> Node3D:
	write_textures()
	if _helper == null:
		_helper = PARTICLE_SMOKE.new()
	var h: Node = _helper
	var kids: Array = []
	match id:
		"smoke":
			kids = [h._fountain("smoke", {"lifeexp": [3.0], "velocity": [1.0], "randvel": [0.3], "sizestart": [0.5],
				"sizemid": [1.0], "sizeend": [1.8], "birthrate": [6.0], "spread": [0.6], "colormid": _grey(0.45),
				"colorstart": _grey(0.45), "colorend": _grey(0.45)}, "normal", "normal", "puff.png")]
		"smoke_still":
			kids = [h._fountain("smoke", {"lifeexp": [4.0], "velocity": [0.2], "randvel": [0.1], "sizestart": [1.0],
				"sizemid": [1.6], "sizeend": [2.2], "birthrate": [4.0], "spread": [1.2], "xsize": [200.0], "ysize": [200.0],
				"colormid": _grey(0.4), "colorstart": _grey(0.4), "colorend": _grey(0.4)}, "normal", "normal", "puff.png")]
		"haze":
			# Fill smoke, the kind a corridor or a room is full of: big, slow, long-lived puffs from a wide rectangle.
			# It rises (4 m in its life), so it is not stationary smoke, which keeps the original.
			kids = [h._fountain("smoke", {"lifeexp": [6.0], "velocity": [0.6], "randvel": [0.2], "sizestart": [3.0],
				"sizemid": [4.0], "sizeend": [5.0], "birthrate": [5.0], "spread": [1.5], "xsize": [500.0], "ysize": [300.0],
				"colormid": _grey(0.5), "colorstart": _grey(0.5), "colorend": _grey(0.5)}, "normal", "normal", "puff.png")]
		"steam":
			kids = [h._fountain("steam", {"colormid": _grey(1.0), "colorstart": _grey(1.0), "colorend": _grey(1.0),
				"velocity": [2.0], "randvel": [0.5], "lifeexp": [1.5], "sizestart": [0.3], "sizemid": [0.6], "sizeend": [1.0],
				"birthrate": [14.0], "spread": [0.4]}, "normal", "normal", "puff.png")]
		"cloud":
			kids = [h._fountain("cloud", {"sizestart": [6.0], "sizemid": [8.0], "sizeend": [9.0], "lifeexp": [8.0],
				"velocity": [0.2], "birthrate": [1.5], "spread": [3.0], "xsize": [600.0], "ysize": [600.0],
				"colormid": _grey(0.55), "colorstart": _grey(0.55), "colorend": _grey(0.55)}, "normal", "normal", "puff.png")]
		"fire":
			kids = [h._fountain("fire", {"lifeexp": [1.0], "sizestart": [0.4], "sizemid": [0.6], "sizeend": [0.2],
				"velocity": [0.6], "randvel": [0.2], "birthrate": [18.0], "colorstart": _grey(1.0), "colormid": _grey(1.0),
				"colorend": _grey(1.0), "spread": [0.5]}, "lighten", "normal", "flame.png")]
		"sparks":
			kids = [h._fountain("sparks", {"lifeexp": [0.9], "sizestart": [0.03], "sizemid": [0.03], "sizeend": [0.015],
				"velocity": [3.5], "randvel": [1.0], "mass": [1.0], "birthrate": [30.0], "spread": [1.2], "alphastart": [1.0],
				"alphamid": [1.0], "colorstart": [1.0, 0.8, 0.4], "colormid": [1.0, 0.8, 0.4], "colorend": [1.0, 0.5, 0.2]},
				"lighten", "motion_blur", "plain.png")]
		"glow":
			var c := {"birthrate": [1.0], "alphastart": [1.0], "sizestart": [0.8]}
			kids = []
			var colours := [[0.3, 0.5, 1.0], [1.0, 0.5, 0.2], [0.4, 1.0, 0.5]]
			for i in 3:
				var cc := c.duplicate()
				cc["colorstart"] = colours[i]
				kids.append(h._emitter("glow%d" % i, "single", "normal", "lighten", cc, Vector3(-1.4 + 1.4 * i, 1.0, 0), "glow.png"))
		"cards":
			var c2 := {"birthrate": [1.0], "alphastart": [1.0], "sizestart": [1.1], "colorstart": [1.0, 1.0, 1.0]}
			kids = []
			for i in 5:
				kids.append(h._emitter("card%d" % i, "single", "billboard_to_local_z", "normal", c2, Vector3(-1.6 + 0.8 * i, 0.6, 0.2 * (i % 2)), "card.png"))
		"lightning":
			var lc := {"lightningsubdiv": [3.0], "lightningzigzag": [14.0], "lightningradius": [1.0], "lightningdelay": [0.08],
				"sizestart": [0.12], "sizemid": [0.12], "sizeend": [0.12], "alphastart": [1.0], "alphamid": [1.0], "alphaend": [1.0],
				"colormid": [0.45, 0.6, 1.0]}
			var bolt: Node3D = h._emitter("bolt", "lightning", "linked", "lighten", lc)
			bolt.get_meta("extras")["kotor"]["emitter"]["branch_count"] = 3
			kids = [bolt]
		"burst":
			var fire_burst := {"birthrate": [14.0], "lifeexp": [1.2], "xsize": [60.0], "ysize": [60.0], "spread": [3.0],
				"velocity": [2.5], "randvel": [1.5], "mass": [0.0], "sizestart": [0.25], "sizemid": [0.6], "sizeend": [0.9],
				"alphastart": [1.0], "alphamid": [0.7], "alphaend": [0.0], "colorstart": [1.0, 0.8, 0.4], "colormid": [1.0, 0.45, 0.15],
				"colorend": [0.4, 0.2, 0.1]}
			var spark_burst := {"birthrate": [24.0], "lifeexp": [0.9], "xsize": [30.0], "ysize": [30.0], "spread": [1.6],
				"velocity": [4.0], "randvel": [2.0], "mass": [1.0], "sizestart": [0.03], "sizemid": [0.03], "sizeend": [0.015],
				"alphastart": [1.0], "alphamid": [1.0], "alphaend": [0.0], "colorstart": [1.0, 0.8, 0.4], "colormid": [1.0, 0.7, 0.3], "colorend": [1.0, 0.4, 0.1]}
			var rubble_burst := {"birthrate": [9.0], "lifeexp": [1.8], "xsize": [60.0], "ysize": [60.0], "spread": [1.2],
				"velocity": [3.5], "randvel": [1.5], "mass": [1.0], "sizestart": [1.0], "sizemid": [1.0], "sizeend": [1.0],
				"particlerot": [2.0]}
			kids = [h._emitter("flash", "explosion", "normal", "lighten", fire_burst, Vector3.ZERO, "plain.png"),
				h._emitter("sparks", "explosion", "motion_blur", "lighten", spark_burst, Vector3.ZERO, "plain.png"),
				h._emitter("rubble", "explosion", "normal", "normal", rubble_burst, Vector3.ZERO, "plain.png", Vector2i(1, 1), "Rubble")]
		"chunks":
			var cc2 := {"birthrate": [6.0], "lifeexp": [1.6], "xsize": [100.0], "ysize": [100.0], "spread": [0.9],
				"velocity": [3.0], "randvel": [1.0], "mass": [1.0], "sizestart": [1.0], "sizemid": [1.0], "sizeend": [1.0],
				"particlerot": [2.0]}
			kids = [h._emitter("rubble", "fountain", "normal", "normal", cc2, Vector3.ZERO, "plain.png", Vector2i(1, 1), "Rubble")]
		_:
			return null
	var model: Node3D = h._model(kids)
	var glb := path("emitter.glb")
	model.set_meta(EMITTERS.FX_META, glb)
	EMITTERS.apply(model, glb)
	return model


# ---- stubs for combat_fx.gd and visual_fx.gd ----

class CombatWorld extends Node:
	signal step_events(events_json: String)
	var gap := 8.0
	var projectile := ""
	var flash := ""

	func audio_tick() -> int:
		return 0

	func audio_clock_held() -> bool:
		return false

	func audio_install_serial() -> int:
		return 0

	func entity_index_for_id(index: int, _generation: int) -> int:
		return index

	func entity_alive(_index: int) -> bool:
		return true

	func interpolated_position(index: int) -> Vector3:
		return Vector3(gap * index, 0.0, 0.0)

	func combat_fx(_base_item: int, _target_id: int) -> Dictionary:
		var out := {"ranged": true, "projectile_color": Color(0.9, 0.2, 0.15)}
		if projectile != "":
			out["projectile_model"] = projectile
		if flash != "":
			out["muzzle_flash_model"] = flash
		return out


class CombatModule extends Node3D:
	var nodes := {}
	## Callable(resref) -> Node3D or null: the gallery's loader for real effect models.
	var loader := Callable()

	func add_entity(index: int, gap: float) -> void:
		var holder := Node3D.new()
		var mesh := MeshInstance3D.new()
		var capsule := CapsuleMesh.new()
		capsule.radius = 0.28
		capsule.height = 1.8
		var mat := StandardMaterial3D.new()
		mat.albedo_color = Color(0.45, 0.5, 0.6) if index == 0 else Color(0.6, 0.45, 0.42)
		capsule.material = mat
		mesh.mesh = capsule
		mesh.position = Vector3(0.0, 0.9, 0.0)
		holder.add_child(mesh)
		add_child(holder)
		holder.global_position = Vector3(gap * index, 0.0, 0.0)
		nodes[index] = holder

	func get_entity_node(i: int) -> Node3D:
		return nodes.get(i)

	func get_entity_weapon_node(_i: int, _left: bool) -> Node3D:
		return null

	func instance_model(resref: String) -> Node3D:
		return loader.call(resref) if loader.is_valid() else null
