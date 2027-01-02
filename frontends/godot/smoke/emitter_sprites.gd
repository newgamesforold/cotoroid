# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the sprites of `single` emitters and of the clip
# switches of emitters (scripts/emitters.gd): synthetic model
# scenes (emitter nodes with their parameters in `extras.kotor`, as the converter
# writes them) and synthetic tracks, a texture written to user://, no game
# content. Checks:
#   - single emitters of each render mode (normal, billboard_to_local_z,
#     billboard_to_world_z, aligned_to_world_z) and blend (lighten additive,
#     normal alpha) draw one sprite each, with the texture, mode, frame, colour,
#     alpha, size (and a separate height) and place of its emitter; fixed
#     sprites of the same texture, mode, blend and grid share one MultiMesh
#   - an emitter off statically, with no texture or no size, and a `single` chunk are
#     not drawn and are counted; an explosion emitter is an idle burst (fx_burst.gd)
#   - a keyed emitter is drawn as its own sprite under its emitter node, and
#     follows the clips: off and on, fades linearly between keys, negative alpha
#     clamps to 0, a clip without tracks leaves the static look, two copies of a
#     model show different clips, the `default` clip loops on the caller's clock
#     when no player has a clip, an AnimationPlayer's clip and position drive it
#     (and a paused player holds it)
#   - a model without tracks (a cache of converter version 10) still draws
#   - a fountain is switched by its clip (emitting, alpha, colour, size), and one
#     that only a clip switches on is built
#   - an emitter under a node that a clip moves is a sprite node of its own; a room with its loops on
#     draws one too (ROOM_LOOPS.sprites_follow) and it travels with the loop, with them off it is fixed
#   - the setting hides and shows the sprites, new copies follow it, the sprites
#     of a projectile or flash copy are stripped
#   - sprites are no MeshInstance3D (camera collision and bounds ignore them)
#   - read_tracks reads the clips' tracks from the document JSON and skips
#     malformed ones
#   - an emitter's `render_order` is its sprite's render priority (batched and lone), sprites of
#     different orders do not share a batch, order 0 keeps the shared material, and the exported
#     fields this build does not act on (loop, spawn_type, blast, dead space) are counted (C10)
# With COTOROID_EM_REAL_MODELS (comma-separated resrefs, supplied at run time,
# never committed) it also loads those models from the configured asset cache and
# prints counts and timings only. Prints EMITTER_SPRITES_SMOKE_OK.
extends Node

const EMITTERS := preload("res://scripts/emitters.gd")
const ROOM_LOOPS := preload("res://scripts/room_loops.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const FX := preload("res://scripts/fx_particles.gd")
const DIR := "user://emitter_sprites_smoke"
const MODEL := DIR + "/model.glb"

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("emitter_sprites_smoke FAIL: %s" % what)


func _near(a: float, b: float) -> bool:
	return absf(a - b) < 0.001


# ---- builders ----

func _write_texture(name: String) -> void:
	var image := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	image.fill(Color(1.0, 1.0, 1.0, 1.0))
	_check(image.save_png(DIR + "/" + name) == OK, "wrote " + name)


# An emitter node as the converter writes it: type, emitter settings, static
# controllers (each an array, like the glTF extras).
func _emitter(node_name: String, update: String, render: String, blend: String, c: Dictionary,
		at := Vector3.ZERO, uri := "fx.png", grid := Vector2i(1, 1), chunk := "") -> Node3D:
	var n := Node3D.new()
	n.name = node_name
	n.position = at
	n.set_meta("extras", {"kotor": {
		"type": "emitter",
		"emitter": {"update": update, "render": render, "blend": blend, "chunk": chunk,
			"texture_uri": uri, "x_grid": grid.x, "y_grid": grid.y},
		"static_controllers": c,
	}})
	return n


func _single(node_name: String, c: Dictionary, render := "normal", blend := "normal",
		at := Vector3.ZERO, uri := "fx.png", grid := Vector2i(1, 1)) -> Node3D:
	var full := {"birthrate": [1.0], "alphastart": [1.0], "sizestart": [0.5], "colorstart": [1.0, 1.0, 1.0]}
	full.merge(c, true)
	return _emitter(node_name, "single", render, blend, full, at, uri, grid)


func _model(children: Array, tracks := {}) -> Node3D:
	var root := Node3D.new()
	root.name = "Model"
	if not tracks.is_empty():
		root.set_meta(EMITTERS.TRACKS_META, tracks)
	for child in children:
		root.add_child(child)
	return root


func _track(times: Array, values: Array, columns := 1) -> Dictionary:
	return {"c": columns, "t": PackedFloat32Array(times), "v": PackedFloat32Array(values)}


func _clip(length: float, nodes: Dictionary) -> Dictionary:
	return {"length": length, "nodes": nodes}


func _sprite_nodes(root: Node) -> Array:
	var out := []
	for n in root.find_children("*", "MultiMeshInstance3D", true, false):
		if n.has_meta(EMITTERS.SPRITE_META):
			out.append(n)
	return out


func _state(root: Node, node_name: String) -> Dictionary:
	var sprite: Node = root.find_child("ModelSprite", true, false) if node_name == "" \
		else root.find_child(node_name, true, false).get_node("ModelSprite")
	return sprite.get_meta("cotoroid_sprite_state", {})


func _sprite_of(root: Node, node_name: String) -> MultiMeshInstance3D:
	return root.find_child(node_name, true, false).get_node("ModelSprite") as MultiMeshInstance3D


# ---- the run ----

func _run() -> void:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR))
	_write_texture("fx.png")
	_write_texture("fx2.png")
	EMITTERS.sprites_visible = true
	# These checks read the original drawing (shader text, per-sprite rows): tier 0. The modern
	# views are checked by smoke/fx_particles.gd.
	MODERN_FX.tier = MODERN_FX.OFF

	_run_modes()
	_run_batching_and_skips()
	_run_tracks()
	_run_player()
	_run_loops()
	_run_no_tracks()
	_run_fountain()
	_run_fountain_modes()
	_run_billboard_v04()
	_run_animated_parent()
	_run_render_order()
	await _run_setting()
	_run_read_tracks()
	await _run_stress()
	await _run_real_models()

	if _failures == 0:
		print("EMITTER_SPRITES_SMOKE_OK")
	get_tree().quit(0 if _failures == 0 else 1)


# Render modes, blends, frames, colour, alpha, size, place.
func _run_modes() -> void:
	# The models write the cut-out blend as `punch-through`; every spelling bends what is behind.
	for name in ["punch", "punchthrough", "punch-through"]:
		_check(EMITTERS._sheet_particle_shader(name).code.contains("hint_screen_texture"), "%s bends the picture behind it" % name)
	_check(not EMITTERS._sheet_particle_shader("normal").code.contains("hint_screen_texture"), "normal blends")
	var root := _model([
		_single("n", {"sizestart": [0.5], "colorstart": [1.0, 0.5, 0.25], "alphastart": [0.8]},
			"normal", "lighten", Vector3(1, 0, 0)),
		_single("l", {"sizestart": [1.0], "sizestart_y": [2.0], "framestart": [3.0]},
			"billboard_to_local_z", "normal", Vector3(0, 2, 0), "fx.png", Vector2i(2, 2)),
		_single("w", {}, "billboard_to_world_z", "normal", Vector3(0, 0, 3)),
		_single("f", {}, "aligned_to_world_z", "normal", Vector3(4, 0, 0)),
		_single("x", {}, "some_future_mode", "normal", Vector3(5, 0, 0)),
	])
	var stats := EMITTERS.apply(root, MODEL)
	_check(stats["emitters"] == 5 and stats["drawn"] == 5 and stats["skipped"] == 0,
		"five single emitters drawn: %s" % stats)
	_check(stats["sprites"] == 5 and stats["sprites_batched"] == 5 and stats["sprites_dynamic"] == 0,
		"all five are fixed sprites")
	# normal/lighten, l, w, f, and x (an unknown mode is camera facing, like normal,
	# but blends normally: its own group) = 5 groups.
	_check(stats["sprite_groups"] == 5, "one group per mode and blend (%d)" % stats["sprite_groups"])

	var by_mode := {}
	for g in _sprite_nodes(root):
		var m: ShaderMaterial = g.material_override
		by_mode["%d%s" % [m.get_shader_parameter("mode"), "+" if m.shader.code.contains("blend_add") else "-"]] = g
	_check(by_mode.has("0+") and by_mode.has("1-") and by_mode.has("2-") and by_mode.has("3-") and by_mode.has("0-"),
		"modes 0 (lighten, alpha), 1, 2, 3 present: %s" % [by_mode.keys()])
	# Orientation by mode: 1 the emitter's own X-Y plane, 2 flat in the world's
	# horizontal plane, 3 upright turning about the world's vertical. Checked in both sprite shaders.
	var codes := {"model sprites": "", "particle sprites": (load("res://shaders/fx_particle_sprite.gdshader") as Shader).code}
	if by_mode.has("3-"):
		codes["model sprites"] = (by_mode["3-"] as MultiMeshInstance3D).material_override.shader.code
	for which in codes:
		var code: String = codes[which]
		var b1 := _branch(code, 1)
		var b2 := _branch(code, 2)
		var b3 := _branch(code, 3)
		_check(b1.contains("MODELVIEW_MATRIX * vec4(1.0, 0.0, 0.0, 0.0)") and b1.contains("MODELVIEW_MATRIX * vec4(0.0, 0.0, -1.0, 0.0)")
			and not b1.contains("cross("), "%s: billboard_to_local_z lies in the emitter's X-Y plane" % which)
		_check(b2.contains("VIEW_MATRIX * vec4(1.0, 0.0, 0.0, 0.0)") and b2.contains("VIEW_MATRIX * vec4(0.0, 0.0, -1.0, 0.0)")
			and not b2.contains("MODELVIEW") and not b2.contains("cross("), "%s: billboard_to_world_z lies flat" % which)
		_check(b3.contains("VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)") and b3.contains("cross("),
			"%s: aligned_to_world_z stands upright and turns" % which)
		var b4 := _branch(code, 4)
		_check(b4.contains("MODELVIEW_MATRIX * vec4(1.0, 0.0, 0.0, 0.0)") and b4.contains("MODELVIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)")
			and not b4.contains("cross("), "%s: aligned_to_particle_dir lies fixed in the emitter's X-Z plane" % which)
	if by_mode.has("0+"):
		var g: MultiMeshInstance3D = by_mode["0+"]
		var mm := g.multimesh
		var rows: Dictionary = g.get_meta(EMITTERS.ROWS_META)
		_check(mm.instance_count == 1 and rows["origins"][0].is_equal_approx(Vector3(1, 0, 0)),
			"the sprite sits at its emitter")
		var want := Color(1.0, 0.5, 0.25, 0.8)
		var got: Color = rows["colours"][0]
		_check(_near(got.r, want.srgb_to_linear().r) and _near(got.g, want.srgb_to_linear().g)
			and _near(got.b, want.srgb_to_linear().b) and _near(got.a, 0.8), "colour and alpha of the emitter (%s)" % got)
		var d: Vector2 = rows["sizes"][0]
		_check(_near(d.x, 0.5) and _near(d.y, 0.5), "square size 0.5 (%s)" % d)
		_check(g.material_override.shader.code.contains("ALPHA = v_tint.a;"), "additive ignores the texture alpha")
		_check(g.material_override.get_shader_parameter("tex") != null, "texture set")
	if by_mode.has("1-"):
		var g: MultiMeshInstance3D = by_mode["1-"]
		var rows: Dictionary = g.get_meta(EMITTERS.ROWS_META)
		var d: Vector2 = rows["sizes"][0]
		_check(_near(d.x, 1.0) and _near(d.y, 2.0), "sizestart_y is the height (%s)" % d)
		# 2 x 2 flipbook, frame 3: the second column of the second row.
		var f: Vector4 = g.material_override.get_shader_parameter("frame")
		_check(_near(f.x, 0.5) and _near(f.y, 0.5), "grid 2 x 2 (%s)" % f)
		var off: Vector2 = rows["offsets"][0]
		_check(_near(off.x, 0.5) and _near(off.y, 0.5), "framestart 3 offsets to (0.5, 0.5) (%s)" % off)
		_check(g.material_override.shader.code.contains("t.a * v_tint.a"), "alpha blend uses the texture alpha")
	for g in _sprite_nodes(root):
		_check(g.visible and g.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF, "visible, no shadow")
	# Sprites are not MeshInstance3D: camera collision and bounds do not see them.
	_check(root.find_children("*", "MeshInstance3D", true, false).is_empty(), "no MeshInstance3D")
	root.free()


# Batching, and the emitters that are not drawn.
func _run_batching_and_skips() -> void:
	var kids := []
	for i in 300:
		kids.append(_single("a%d" % i, {"sizestart": [0.3 + 0.001 * i], "colorstart": [0.1, 0.2, 0.3 + 0.001 * i]},
			"normal", "normal", Vector3(i, 0, 0)))
	kids.append(_single("other_texture", {}, "normal", "normal", Vector3.ZERO, "fx2.png"))
	kids.append(_single("off", {"birthrate": [0.0]}))
	kids.append(_single("faint", {"alphastart": [0.0]}))
	kids.append(_single("flat", {"sizestart": [0.0]}))
	kids.append(_single("no_texture", {}, "normal", "normal", Vector3.ZERO, "missing.png"))
	kids.append(_emitter("chunky", "single", "normal", "normal", {"sizestart": [0.5]}, Vector3.ZERO, "fx.png", Vector2i(1, 1), "chunk"))
	kids.append(_emitter("zap", "lightning", "normal", "lighten", {"sizestart": [0.5]}))
	kids.append(_emitter("boom", "explosion", "normal", "lighten", {"sizestart": [0.5], "birthrate": [1.0], "lifeexp": [1.0]}))
	var root := _model(kids)
	var stats := EMITTERS.apply(root, MODEL)
	_check(stats["sprites"] == 301 and stats["sprites_batched"] == 301, "301 sprites (%s)" % stats)
	_check(stats["sprite_groups"] == 2, "300 sprites of different colour and size share one group, plus the other texture (%d)" % stats["sprite_groups"])
	var sizes := []
	for g in _sprite_nodes(root):
		sizes.append(g.multimesh.instance_count)
	sizes.sort()
	_check(sizes == [1, 300], "group sizes 1 and 300: %s" % [sizes])
	_check(stats["sprites_off"] == 2, "birthrate 0 and alpha 0 are off (%d)" % stats["sprites_off"])
	_check(stats["sprites_unusable"] == 3, "size 0, missing texture, a chunk (%d)" % stats["sprites_unusable"])
	_check(stats["emitters"] == 308 and stats["drawn"] == 303 and stats["skipped"] == 5, "counts (the lightning emitter is a bolt now, the explosion emitter an idle burst): %s" % stats)
	_check(int(stats.get("bursts", 0)) == 1 and root.get_node("boom").has_node("Burst") and not root.get_node("boom").get_node("Burst").emitting, "the explosion emitter is a burst that waits for its event")
	root.free()


# The emitter header fields (audit C10): render order, and the ones counted as unread.
func _run_render_order() -> void:
	var low := _single("low", {})
	var high := _single("high", {})
	var higher := _single("higher", {})
	var plain := _single("plain", {})
	for pair in [[low, 0], [high, 3], [higher, 7]]:
		var extras: Dictionary = pair[0].get_meta("extras")
		extras["kotor"]["emitter"]["render_order"] = pair[1]
	# A lone (keyed) sprite and a batched one of the same texture and order 3.
	var keyed := _single("keyed", {})
	keyed.get_meta("extras")["kotor"]["emitter"]["render_order"] = 3
	var odd := _single("odd", {})
	var e: Dictionary = odd.get_meta("extras")["kotor"]["emitter"]
	e["loop"] = 1
	e["spawn_type"] = 1
	var wind := _single("wind", {})
	var w: Dictionary = wind.get_meta("extras")["kotor"]["emitter"]
	w["blast_radius"] = 5.0
	w["blast_length"] = 2.0
	var root := _model([low, high, higher, plain, odd, wind, keyed], {"default": _clip(1.0, {"keyed": {"alphastart": _track([0.0, 1.0], [1.0, 1.0])}})})
	var stats := EMITTERS.apply(root, MODEL)
	var groups := _sprite_nodes(root).filter(func(n: Node) -> bool: return n.get_meta(EMITTERS.SPRITE_META) == "batched")
	var priorities := []
	for g in groups:
		priorities.append((g.material_override as ShaderMaterial).render_priority)
	priorities.sort()
	_check(priorities == [FX.OVER_WATER_PRIORITY, FX.OVER_WATER_PRIORITY + 3, FX.OVER_WATER_PRIORITY + 7], "one batch per order, each at its priority over the particles' own: %s" % [priorities])
	_check(_sprite_of(root, "keyed").material_override.render_priority == FX.OVER_WATER_PRIORITY + 3, "a lone sprite takes its emitter's order")
	var shared: MultiMeshInstance3D = groups.filter(func(g: Node) -> bool: return (g.material_override as ShaderMaterial).render_priority == FX.OVER_WATER_PRIORITY)[0]
	_check(shared.multimesh.instance_count == 4, "emitters of order 0 still share one material and batch (%d)" % shared.multimesh.instance_count)
	_check(stats["render_ordered"] == 3, "the ordered sprites are counted (%d)" % stats["render_ordered"])
	_check(stats["fields_unread"] == 2, "the emitters with loop, spawn type or a blast are counted, not lost (%d)" % stats["fields_unread"])
	root.free()


# A keyed single emitter and its clips.
func _run_tracks() -> void:
	var tracks := {
		"on2off": _clip(1.0, {"lamp": {
			"alphastart": _track([0.0, 1.0], [1.0, 0.0]),
			"birthrate": _track([0.0, 0.5, 1.0], [1.0, 1.0, 0.0]),
		}}),
		"off": _clip(0.0, {"lamp": {"alphastart": _track([0.0], [0.0])}}),
		"on": _clip(0.0, {"lamp": {"alphastart": _track([0.0], [1.0]), "colorstart": _track([0.0], [0.2, 0.4, 0.6], 3)}}),
		"weird": _clip(1.0, {"lamp": {"alphastart": _track([0.0, 1.0], [-0.3, 1.0])}}),
		"grow": _clip(1.0, {"lamp": {"sizestart": _track([0.0, 1.0], [0.5, 1.5])}}),
		"default": _clip(2.0, {"lamp": {"alphastart": _track([0.0, 2.0], [0.0, 1.0])}}),
		"other": _clip(1.0, {"someone_else": {"alphastart": _track([0.0], [0.0])}}),
	}
	var template := _model([
		_single("lamp", {"sizestart": [0.5]}, "normal", "lighten", Vector3(0, 1, 0)),
		_single("plain", {}, "normal", "lighten", Vector3(0, 2, 0)),
	], tracks)
	var stats := EMITTERS.apply(template, MODEL)
	_check(stats["sprites"] == 2 and stats["sprites_dynamic"] == 1 and stats["sprites_batched"] == 1,
		"the keyed emitter is its own sprite, the other batched: %s" % stats)
	_check(stats["tracked"] == 1, "one drawn emitter is keyed (%d)" % stats["tracked"])
	var lamp := template.get_node("lamp")
	_check(lamp.get_node_or_null("ModelSprite") != null, "the keyed sprite hangs under its emitter node")

	var inst: Node3D = template.duplicate()
	add_child(inst)
	var bound := EMITTERS.bind(inst)
	_check(bound.size() == 1 and bound[0]["single"], "bind finds the keyed emitter")
	_check(EMITTERS.clip_length(inst, "on2off") == 1.0, "clip length")

	EMITTERS.update(inst, "on2off", 0.0)
	_check(_state(inst, "lamp")["on"] and _near(_state(inst, "lamp")["tint"].a, 1.0), "on2off starts on")
	EMITTERS.update(inst, "on2off", 0.5)
	_check(_state(inst, "lamp")["on"] and _near(_state(inst, "lamp")["tint"].a, 0.5), "alpha halfway (linear)")
	_check(_sprite_of(inst, "lamp").visible, "visible while on")
	EMITTERS.update(inst, "on2off", 1.0)
	_check(not _state(inst, "lamp")["on"] and not _sprite_of(inst, "lamp").visible, "on2off ends off")
	EMITTERS.update(inst, "on2off", 5.0)
	_check(not _state(inst, "lamp")["on"], "held at the last key past the end")
	EMITTERS.update(inst, "off", 0.0)
	_check(not _state(inst, "lamp")["on"], "the off clip: alpha 0")
	EMITTERS.update(inst, "on", 0.0)
	var on_state := _state(inst, "lamp")
	_check(on_state["on"] and _sprite_of(inst, "lamp").visible, "off then on again")
	_check(_near(on_state["tint"].r, 0.2) and _near(on_state["tint"].g, 0.4) and _near(on_state["tint"].b, 0.6),
		"colour from a three-column track")
	EMITTERS.update(inst, "weird", 0.0)
	_check(not _state(inst, "lamp")["on"] and _near(_state(inst, "lamp")["tint"].a, 0.0), "negative alpha clamps to 0 (off)")
	EMITTERS.update(inst, "weird", 0.5)
	_check(_near(_state(inst, "lamp")["tint"].a, 0.35), "interpolates from the negative key (%s)" % _state(inst, "lamp")["tint"].a)
	EMITTERS.update(inst, "grow", 0.5)
	_check(_near(_state(inst, "lamp")["size"].x, 1.0) and _near(_state(inst, "lamp")["size"].y, 1.0), "size follows its track")
	EMITTERS.update(inst, "no_such_clip", 0.0)
	_check(_state(inst, "lamp")["on"] and _near(_state(inst, "lamp")["size"].x, 0.5), "a clip without tracks leaves the static look")
	EMITTERS.update(inst, "other", 0.0)
	_check(_state(inst, "lamp")["on"], "a clip that keys other emitters leaves this one")

	# Two copies of one template show different clips.
	var other: Node3D = template.duplicate()
	add_child(other)
	EMITTERS.bind(other)
	EMITTERS.update(inst, "on", 0.0)
	EMITTERS.update(other, "off", 0.0)
	_check(_state(inst, "lamp")["on"] and not _state(other, "lamp")["on"]
		and _sprite_of(inst, "lamp").visible and not _sprite_of(other, "lamp").visible, "copies are independent")
	# No player: the default clip, looped on the caller's clock.
	_check(EMITTERS.drive(inst, null, 3.0) == "default", "no player: the default clip")
	_check(_near(_state(inst, "lamp")["tint"].a, 0.5), "default at clock 3 (length 2) is at 1 s: alpha 0.5 (%s)" % _state(inst, "lamp")["tint"].a)
	other.free()
	inst.free()
	template.free()


# Several clips at once (a room's looping clips): each emitter follows the first
# clip that keys it, at that clip's time; one no clip keys follows `default` on the clock.
func _run_loops() -> void:
	var tracks := {
		"animloop1": _clip(4.0, {"lamp": {"alphastart": _track([0.0, 4.0], [0.0, 1.0])}, "both": {"alphastart": _track([0.0], [0.25])}}),
		"animloop2": _clip(8.0, {"beam": {"alphastart": _track([0.0, 8.0], [1.0, 0.0])}, "both": {"alphastart": _track([0.0], [0.75])}}),
		"default": _clip(2.0, {"idle": {"alphastart": _track([0.0, 2.0], [0.0, 1.0])}}),
	}
	var template := _model([_single("lamp", {}), _single("beam", {}), _single("both", {}), _single("idle", {}), _single("plain", {})], tracks)
	EMITTERS.apply(template, MODEL)
	var inst: Node3D = template.duplicate()
	add_child(inst)
	_check(EMITTERS.bind(inst).size() == 4, "bind lists the four emitters some clip keys")
	var pairs := [["animloop1", 1.0], ["animloop2", 2.0], ["default", 0.5]]
	_check(EMITTERS.update_loops(inst, pairs) == 4, "update_loops drives the four bound emitters")
	_check(_near(_state(inst, "lamp")["tint"].a, 0.25), "lamp follows animloop1 at its own time (%s)" % _state(inst, "lamp")["tint"].a)
	_check(_near(_state(inst, "beam")["tint"].a, 0.75), "beam follows animloop2 at its own time (%s)" % _state(inst, "beam")["tint"].a)
	_check(_near(_state(inst, "both")["tint"].a, 0.25), "keyed by two clips: the first in the list wins")
	_check(_near(_state(inst, "idle")["tint"].a, 0.25), "keyed by no loop: the default clip (%s)" % _state(inst, "idle")["tint"].a)
	var clip_only := [["animloop2", 4.0]]
	EMITTERS.update_loops(inst, clip_only)
	_check(_near(_state(inst, "lamp")["tint"].a, 1.0), "a clip nobody plays leaves the emitter at its static look")
	_check(_near(_state(inst, "both")["tint"].a, 0.75) and _near(_state(inst, "beam")["tint"].a, 0.5), "...and the others follow the clip they have")
	var picked := EMITTERS.pick_keyed(tracks, pairs, "nodes", "nobody")
	_check(picked[0].is_empty(), "pick_keyed: no clip keys it")
	_check(EMITTERS.drive_loops(inst, [], 1.0).size() == 1, "drive_loops with no players: the default clip alone")
	inst.free()
	template.free()


# An AnimationPlayer's clip and position drive the switch.
func _run_player() -> void:
	var tracks := {
		"on2off": _clip(1.0, {"lamp": {"alphastart": _track([0.0, 1.0], [1.0, 0.0])}}),
		"off": _clip(1.0, {"lamp": {"alphastart": _track([0.0], [0.0])}}),
	}
	var root := _model([_single("lamp", {})], tracks)
	var player := AnimationPlayer.new()
	var library := AnimationLibrary.new()
	for clip_name in ["on2off", "off", "idle"]:
		var anim := Animation.new()
		anim.length = 1.0
		library.add_animation(clip_name, anim)
	player.add_animation_library("", library)
	root.add_child(player)
	EMITTERS.apply(root, MODEL)
	add_child(root)
	EMITTERS.bind(root)

	player.play("on2off")
	player.seek(0.25, true)
	player.pause()
	_check(EMITTERS.drive(root, player, 99.0) == "on2off", "the player's clip, not the default")
	var held := float(_state(root, "lamp")["tint"].a)
	_check(_near(held, 0.75), "at the player's position, not the clock (%s)" % held)
	_check(EMITTERS.drive(root, player, 123.0) == "on2off" and _near(float(_state(root, "lamp")["tint"].a), held),
		"a paused player holds the switch whatever the clock does")
	player.seek(1.0, true)
	EMITTERS.drive(root, player, 0.0)
	_check(not _state(root, "lamp")["on"], "off at the end of on2off")
	player.play("on2off")
	player.seek(0.5, true)
	player.stop()
	_check(_near(EMITTERS.player_time(player), 1.0), "a stopped clip holds at its end")
	player.play("on2off")
	player.seek(0.99, true)
	player.advance(0.5)
	_check(_near(EMITTERS.player_time(player), 1.0), "a finished clip reads its end")
	player.play("off")
	player.pause()
	EMITTERS.drive(root, player, 0.0)
	_check(not _state(root, "lamp")["on"], "the off clip")
	player.play("idle")
	player.pause()
	_check(EMITTERS.drive(root, player, 0.0) == "idle" and _state(root, "lamp")["on"], "a clip with no tracks: static look")
	root.free()


# A cache of converter version 10 has no tracks.
func _run_no_tracks() -> void:
	var root := _model([_single("lamp", {}), _single("lit", {}, "normal", "lighten")])
	var stats := EMITTERS.apply(root, MODEL)
	_check(stats["sprites"] == 2 and stats["tracked"] == 0, "a model without tracks still draws: %s" % stats)
	_check(EMITTERS.bind(root).is_empty() and EMITTERS.drive(root, null, 1.0) == "" and EMITTERS.update(root, "on", 0.0) == 0,
		"nothing to drive")
	for g in _sprite_nodes(root):
		_check(g.visible, "static sprites are shown")
	root.free()
	var empty := _model([_single("lamp", {})])
	empty.set_meta(EMITTERS.TRACKS_META, {})
	_check(EMITTERS.apply(empty, MODEL)["sprites"] == 1 and EMITTERS.bind(empty).is_empty(), "empty tracks are no tracks")
	empty.free()


# Fountains follow their clips.
func _run_fountain() -> void:
	var fountain := _emitter("smoke", "fountain", "normal", "normal", {
		"birthrate": [4.0], "lifeexp": [2.0], "sizestart": [1.0], "sizemid": [1.0], "sizeend": [1.0],
		"alphastart": [1.0], "alphamid": [1.0], "alphaend": [1.0], "colorstart": [0.5, 0.5, 0.5],
		"xsize": [10.0], "ysize": [10.0],
	})
	var starts_off := _emitter("spark", "fountain", "normal", "normal", {
		"birthrate": [0.0], "lifeexp": [1.0], "sizestart": [1.0], "alphastart": [1.0],
	})
	var tracks := {
		"on": _clip(1.0, {
			"smoke": {"birthrate": _track([0.0], [4.0]), "sizestart": _track([0.0], [2.0]), "colorstart": _track([0.0], [1.0, 0.5, 0.25], 3)},
			"spark": {"birthrate": _track([0.0], [3.0])},
		}),
		"off": _clip(1.0, {"smoke": {"birthrate": _track([0.0], [0.0])}, "spark": {"birthrate": _track([0.0], [0.0])}}),
		"dim": _clip(1.0, {"smoke": {"alphastart": _track([0.0], [0.0]), "alphamid": _track([0.0], [0.0]), "alphaend": _track([0.0], [0.0])}}),
	}
	var template := _model([fountain, starts_off], tracks)
	var stats := EMITTERS.apply(template, MODEL)
	_check(stats["drawn"] == 2 and stats["tracked"] == 2, "both fountains drawn, the one that a clip switches on too: %s" % stats)
	var inst: Node3D = template.duplicate()
	add_child(inst)
	var bound := EMITTERS.bind(inst)
	_check(bound.size() == 2 and not bound[0]["single"], "fountains are bound")
	var smoke: CPUParticles3D = inst.get_node("smoke/Particles")
	var spark: CPUParticles3D = inst.get_node("spark/Particles")
	EMITTERS.update(inst, "off", 0.0)
	_check(not smoke.emitting and not spark.emitting, "off stops the fountains")
	EMITTERS.update(inst, "on", 0.0)
	_check(smoke.emitting and spark.emitting, "on starts them")
	_check(_near(smoke.scale_amount_min, 2.0) and _near(smoke.scale_amount_max, 2.0), "size ratio 2 (%s)" % smoke.scale_amount_min)
	_check(_near(smoke.color.r, 2.0) and _near(smoke.color.g, 1.0) and _near(smoke.color.b, 0.5), "colour ratio (%s)" % smoke.color)
	EMITTERS.update(inst, "dim", 0.0)
	_check(not smoke.emitting, "alpha 0 everywhere stops it")
	EMITTERS.update(inst, "none", 0.0)
	_check(smoke.emitting and not spark.emitting, "no tracks: the static look (the second is off statically)")
	inst.free()
	template.free()


# Fountains take the render modes of the `single` sprites, and a sheet its own height:
# the original particles (a sheet shader for modes 1-3) and the modern view (fx_particle.gdshader `mode`).
func _run_fountain_modes() -> void:
	var base := {"birthrate": [4.0], "lifeexp": [2.0], "sizestart": [1.0], "sizemid": [1.0], "sizeend": [1.0],
		"alphastart": [1.0], "alphamid": [1.0], "alphaend": [1.0], "colorstart": [1.0, 1.0, 1.0]}
	var tall := base.duplicate()
	tall["sizestart_y"] = [2.0]
	tall["mass"] = [1.0]
	tall["velocity"] = [1.5]
	var heavy := base.duplicate()
	heavy["mass"] = [1.0]
	var root := _model([
		_emitter("fn", "fountain", "normal", "normal", heavy),
		_emitter("fl", "fountain", "billboard_to_local_z", "normal", base),
		_emitter("fw", "fountain", "billboard_to_world_z", "lighten", tall),
		_emitter("fa", "fountain", "aligned_to_world_z", "punch", base),
		_emitter("fu", "fountain", "aligned_to_world_z", "lighten", base),
		_emitter("fd", "fountain", "aligned_to_particle_dir", "normal", heavy),
	])
	var stats := EMITTERS.apply(root, MODEL)
	_check(stats["drawn"] == 6, "six fountains drawn: %s" % stats)
	var want := {"fl": 1, "fw": 2, "fa": 3, "fd": 4}
	var n_p: CPUParticles3D = root.get_node("fn/Particles")
	_check((n_p.mesh as QuadMesh).material is StandardMaterial3D, "a normal fountain keeps its camera-facing material")
	for name in want:
		var p: CPUParticles3D = root.get_node("%s/Particles" % name)
		var m := (p.mesh as QuadMesh).material as ShaderMaterial
		_check(m != null and m.get_shader_parameter("mode") == want[name], "%s draws in mode %d" % [name, want[name]])
	var fw: CPUParticles3D = root.get_node("fw/Particles")
	var fw_m := (fw.mesh as QuadMesh).material as ShaderMaterial
	_check(fw_m.shader.code.contains("blend_add"), "a lighten sheet adds")
	_check(((root.get_node("fa/Particles") as CPUParticles3D).mesh as QuadMesh).material.shader.code.contains("hint_screen_texture"),
		"a punch sheet bends the picture behind it")
	var hot := _model([_emitter("h", "fountain", "normal", "punch-through", base)])
	EMITTERS.apply(hot, MODEL)
	var hot_m := ((hot.get_node("h/Particles") as CPUParticles3D).mesh as QuadMesh).material as ShaderMaterial
	_check(hot_m != null and hot_m.get_shader_parameter("mode") == 0, "so does a camera-facing one")
	hot.free()
	_check(fw.split_scale and _near((fw.mesh as QuadMesh).size.x, 2.0), "a sheet with a height splits its scale, quad 2 m")
	_check(_near(fw.scale_curve_x.sample(0.0), 0.5) and _near(fw.scale_curve_y.sample(0.0), 1.0),
		"width 1 and height 2 of 2 (%s, %s)" % [fw.scale_curve_x.sample(0.0), fw.scale_curve_y.sample(0.0)])
	# `mass` pulls every mode (v0.4.0: vel.z -= dt * mass * 9.81), camera-facing and along-travel ones too.
	_check(_near(fw.gravity.y, -9.81) and _near(fw.gravity.x, 0.0), "a sheet with mass 1 falls at the earth's pull (%s)" % fw.gravity)
	_check(_near(n_p.gravity.y, -9.81), "a normal fountain with mass 1 falls too (%s)" % n_p.gravity)
	var fl: CPUParticles3D = root.get_node("fl/Particles")
	_check(fl.gravity == Vector3.ZERO, "a sheet with no mass keeps no pull")
	var fd: CPUParticles3D = root.get_node("fd/Particles")
	_check(_near(fd.gravity.y, -9.81), "an aligned_to_particle_dir sheet with mass 1 falls (%s)" % fd.gravity)
	FX.set_soft(fd.mesh as QuadMesh, true)
	_check(float(((fd.mesh as QuadMesh).material as ShaderMaterial).get_shader_parameter("soft_distance")) > 0.0,
		"tier 1 softens a sheet along its travel (it lies on no surface)")
	_check(not fl.split_scale, "a sheet with no height stays square")
	var fu: CPUParticles3D = root.get_node("fu/Particles")
	var fu_m := (fu.mesh as QuadMesh).material as ShaderMaterial
	FX.set_soft(fu.mesh as QuadMesh, true)
	_check(float(fu_m.get_shader_parameter("soft_distance")) > 0.0, "tier 1 softens a standing sheet's edge")
	FX.set_soft(fu.mesh as QuadMesh, false)
	_check(float(fu_m.get_shader_parameter("soft_distance")) == 0.0, "tier 0 leaves it hard")
	# A sheet lying in a plane is never faded by the surface it lies on.
	FX.set_soft(fw.mesh as QuadMesh, true)
	_check(float(fw_m.get_shader_parameter("soft_distance")) == 0.0, "a flat sheet keeps no soft fade at tier 1")
	# The orientation of each mode, in the sheet shader and the modern particle shader.
	var codes := {"sheet particles": fw_m.shader.code,
		"modern particles": (load("res://shaders/fx_particle.gdshader") as Shader).code}
	for which in codes:
		var code: String = codes[which]
		var b1 := _branch(code, 1)
		var b2 := _branch(code, 2)
		var b3 := _branch(code, 3)
		_check(b1.contains("normalize(MODEL_MATRIX[0].xyz)") and b1.contains("-normalize(MODEL_MATRIX[2].xyz)")
			and not b1.contains("INV_VIEW"), "%s: billboard_to_local_z lies in the emitter's X-Y plane" % which)
		_check(b2.contains("vec4(1.0, 0.0, 0.0, 0.0), vec4(0.0, 0.0, -1.0, 0.0)") and not b2.contains("MODEL_MATRIX[0]")
			and not b2.contains("INV_VIEW"), "%s: billboard_to_world_z lies flat whatever the emitter's rotation" % which)
		_check(b3.contains("vec3(0.0, 1.0, 0.0)") and b3.contains("cross("), "%s: aligned_to_world_z stands and turns" % which)
		var b4 := _branch(code, 4)
		_check(b4.contains("normalize(MODEL_MATRIX[0].xyz)") and b4.contains("vec4(normalize(MODEL_MATRIX[1].xyz), 0.0)")
			and not b4.contains("INV_VIEW") and not b4.contains("cross("),
			"%s: aligned_to_particle_dir lies fixed in the particle's X-Z plane, Z (its launch) high" % which)
		_check(code.contains("if (mode == 1 || mode == 2) {") and code.contains("SHEET_LIFT / max(length(c_v)"),
			"%s: a sheet lying in a plane is drawn nearer the camera" % which)
		_check(code.contains("vec4(sin(a) * t, cos(a) * t") or code.contains("vec4(sin(a) * sy, cos(a) * sy"),
			"%s: the quad's Y is the particle's own Y scale (its height)" % which)
	# The modern view of an additive sheet (a GLOW): its mode, and the height as a split scale curve.
	var e: Dictionary = EMITTERS._kotor(root.get_node("fw")).get("emitter", {})
	var info := FX.classify(e, tall, {})
	var view := FX._make_gpu(root.get_node("fw"), e, tall, FX.GLOW, load("res://icon.svg") if ResourceLoader.exists("res://icon.svg") else ImageTexture.new(), 4.0, info)
	_check(view != null and (view.material_override as ShaderMaterial).get_shader_parameter("mode") == 2,
		"the modern view of a world-Z sheet draws in mode 2")
	if view != null:
		_check((view.process_material as ParticleProcessMaterial).scale_curve is CurveXYZTexture, "and takes its height")
		_check(_near((view.process_material as ParticleProcessMaterial).gravity.y, -9.81), "and falls with its mass")
		_check(float((view.material_override as ShaderMaterial).get_shader_parameter("soft")) == 0.0, "and has no soft fade")
		_check((view.material_override as ShaderMaterial).render_priority == FX.OVER_WATER_PRIORITY, "and draws after real water, as every modern view does")
		view.free()
	# A blended sheet along its travel (a wave's spray) is OTHER: no modern view, so its sheet particles (mode 4) draw
	# it at every tier.
	var e_d: Dictionary = EMITTERS._kotor(root.get_node("fd")).get("emitter", {})
	_check(FX.classify(e_d, heavy, {})["kind"] == FX.OTHER, "a blended aligned_to_particle_dir fountain is OTHER")
	_check(not root.get_node("fd").has_node(FX.GPU_NAME), "and has no modern view: its sheet particles draw it")
	_check(((fd.mesh as QuadMesh).material as ShaderMaterial).render_priority == FX.OVER_WATER_PRIORITY
		and FX.OVER_WATER_PRIORITY > 1, "and it draws after real water (priority %d)" % FX.OVER_WATER_PRIORITY)
	_check(fw_m.render_priority == FX.OVER_WATER_PRIORITY, "and so do the other sheets: water writes depth, so one under it stays hidden")
	root.free()


# An emitter under a node that a clip moves is a sprite node of its own.
# v0.4.0: signed gravity in every mode, the spin of `particlerot` in radians a second, a
# linked emitter as a ribbon of N - 1 segments, and the switch that restores the old behaviour.
func _run_billboard_v04() -> void:
	_check(FX.research_v04, "research_v04 is on by default")
	var base := {"birthrate": [4.0], "lifeexp": [2.0], "sizestart": [1.0], "sizemid": [1.0], "sizeend": [1.0],
		"alphastart": [1.0], "alphamid": [1.0], "alphaend": [1.0], "colorstart": [1.0, 1.0, 1.0]}
	var rising := base.duplicate()
	rising["mass"] = [-0.5]
	var absurd := base.duplicate()
	absurd["mass"] = [400.0]
	var spinning := base.duplicate()
	spinning["particlerot"] = [TAU]
	var root := _model([
		_emitter("rise", "fountain", "normal", "normal", rising),
		_emitter("silly", "fountain", "billboard_to_world_z", "normal", absurd),
		_emitter("spin", "fountain", "normal", "normal", spinning),
		_emitter("spinw", "fountain", "billboard_to_world_z", "normal", spinning),
		_emitter("spind", "fountain", "aligned_to_particle_dir", "normal", spinning),
		_emitter("burst", "explosion", "normal", "normal", rising),
	])
	var clamps := FX.mass_clamps
	EMITTERS.apply(root, MODEL)
	var rise: CPUParticles3D = root.get_node("rise/Particles")
	_check(_near(rise.gravity.y, 0.5 * 9.81), "a negative mass lifts, unclamped to 0..3 (%s)" % rise.gravity)
	_check(_near((root.get_node("silly/Particles") as CPUParticles3D).gravity.y, -50.0 * 9.81) and FX.mass_clamps == clamps + 1,
		"an absurd mass is cut to 50 and the cut counted (%d)" % (FX.mass_clamps - clamps))
	_check(_near((root.get_node("burst/" + EMITTERS.BURST_FX.NAME) as CPUParticles3D).gravity.y, 0.5 * 9.81), "an explosion lifts with its mass too")
	for mode_name in ["spin", "spinw"]:
		var sp: CPUParticles3D = root.get_node("%s/Particles" % mode_name)
		_check(_near(sp.angular_velocity_min, 360.0) and _near(sp.angular_velocity_max, 360.0),
			"%s: particlerot 2 pi is 360 degrees a second (radians a second): %s" % [mode_name, sp.angular_velocity_min])
	_check((root.get_node("spind/Particles") as CPUParticles3D).angular_velocity_min == 0.0, "aligned_to_particle_dir keeps its birth orientation (no spin)")
	_check((root.get_node("rise/Particles") as CPUParticles3D).angular_velocity_min == 0.0, "no particlerot, no spin")
	root.free()
	# The switch off: the old pull (a sheet only, 0..3), no spin.
	FX.research_v04 = false
	var old := _model([_emitter("rise", "fountain", "normal", "normal", rising), _emitter("sheet", "fountain", "billboard_to_world_z", "normal", absurd),
		_emitter("spin", "fountain", "normal", "normal", spinning)])
	EMITTERS.apply(old, MODEL)
	_check((old.get_node("rise/Particles") as CPUParticles3D).gravity == Vector3.ZERO, "research_v04 off: a normal fountain has no pull")
	_check(_near((old.get_node("sheet/Particles") as CPUParticles3D).gravity.y, -3.0 * 9.81), "research_v04 off: a sheet's mass is clamped to 0..3")
	_check((old.get_node("spin/Particles") as CPUParticles3D).angular_velocity_min == 0.0, "research_v04 off: no spin")
	old.free()
	FX.research_v04 = true
	# `linked`: a ribbon of N - 1 segments.
	var linked := _model([_emitter("trail", "fountain", "linked", "lighten", base), _emitter("keyed", "fountain", "linked", "lighten", base)],
		{"clip": _clip(1.0, {"keyed": {"birthrate": _track([0.0, 1.0], [0.0, 4.0])}})})
	EMITTERS.apply(linked, MODEL)
	var ribbon := linked.get_node_or_null("trail/Ribbon")
	_check(ribbon != null and linked.get_node_or_null("trail/Particles") == null, "a linked emitter is a ribbon, not sprites")
	_check(linked.get_node_or_null("keyed/Particles") != null and linked.get_node_or_null("keyed/Ribbon") == null,
		"a linked emitter that a clip keys keeps its sprites")
	if ribbon != null:
		var at := Transform3D(Basis.IDENTITY, Vector3.ZERO)
		for i in 12:
			ribbon.step(0.1, at)
		var n: int = ribbon.count()
		_check(n >= 3, "live particles: %d" % n)
		var segs: int = ribbon.build(Vector3(0.0, 2.0, 5.0))
		_check(segs == n - 1 and ribbon.segments == n - 1 and ribbon.vertices == 2 * n, "N = %d particles draw N - 1 segments (%d) from 2 N vertices (%d)" % [n, segs, ribbon.vertices])
		var mesh: ImmediateMesh = (ribbon.get_node("RibbonMesh") as MeshInstance3D).mesh
		_check(mesh.get_surface_count() == 1, "one shared-vertex strip surface")
		# Gravity and drag integrate in the ribbon as for the other modes.
		var y0: float = ribbon.position_of(0).y
		ribbon.pull = 9.81
		ribbon.rate = 0.0
		ribbon.step(0.1, at)
		_check(ribbon.count() > 0 and ribbon.position_of(0).y < y0 + ribbon.speed * 0.1, "the ribbon's particles feel mass")
		ribbon.rate = 0.0
		for i in 40:
			ribbon.step(0.1, at)
		_check(ribbon.count() == 0 and ribbon.build(Vector3.ZERO) == 0, "they die at the end of their life and nothing is drawn")
		# What a frame costs (reported, no limit): 100 live particles.
		var heavy := _model([_emitter("many", "fountain", "linked", "lighten", base.merged({"birthrate": [100.0], "lifeexp": [1.0], "velocity": [2.0]}, true))])
		EMITTERS.apply(heavy, MODEL)
		var big = heavy.get_node("many/Ribbon")
		for i in 12:
			big.step(0.1, at)
		big.cpu_usec = 0
		for i in 200:
			big.step(0.016, at)
			big.build(Vector3(0.0, 3.0, 8.0))
		print("emitter_sprites_smoke: ribbon of ~%d particles: %.0f us a frame (step + build)" % [big.count(), float(big.cpu_usec) / 200.0])
		heavy.free()
	_run_motion_blur()
	# The switch off: sprites.
	FX.research_v04 = false
	var old_linked := _model([_emitter("trail", "fountain", "linked", "lighten", base)])
	EMITTERS.apply(old_linked, MODEL)
	_check(old_linked.get_node_or_null("trail/Particles") != null and old_linked.get_node_or_null("trail/Ribbon") == null, "research_v04 off: a linked emitter is sprites")
	old_linked.free()
	FX.research_v04 = true
	linked.free()


# A motion-blur streak grows from the muzzle; blurlength 0 is no blur; the switch restores the fixed streak.
func _blurs(quad: MeshInstance3D) -> bool:
	var v: Variant = (quad.material_override as ShaderMaterial).get_shader_parameter("blur")
	return v is Vector3 and (v as Vector3).x > 0.0


func _run_motion_blur() -> void:
	var c := {"sizestart": [0.1], "sizemid": [0.1], "sizeend": [0.1], "alphastart": [1.0], "colorstart": [1.0, 1.0, 1.0],
		"birthrate": [1.0], "lifeexp": [2.0], "blurlength": [0.05]}
	var none := c.duplicate()
	none["blurlength"] = [0.0]
	var unset := c.duplicate()
	unset["blurlength"] = [10.0]
	var root := _model([_emitter("blur", "explosion", "motion_blur", "lighten", c), _emitter("noblur", "explosion", "motion_blur", "lighten", none),
		_emitter("tenblur", "explosion", "motion_blur", "lighten", unset)])
	root.set_meta(EMITTERS.FX_META, MODEL)
	EMITTERS.fx_attach(root, 1.0, 20.0, true)
	var quads := {}
	for n in ["blur", "noblur", "tenblur"]:
		quads[n] = root.get_node(n).get_child(root.get_node(n).get_child_count() - 1) as MeshInstance3D
	var m := quads["blur"].material_override as ShaderMaterial
	var lagged: Vector3 = m.get_shader_parameter("blur")
	_check(_near(lagged.x, 0.05) and _near(lagged.y, 1.0) and _near(lagged.z, 0.1), "the streak knows its lag, reach (blurlength x speed) and launch length (%s)" % lagged)
	_check(_near((quads["blur"].mesh as QuadMesh).size.y, 1.1) and _near(float(m.get_shader_parameter("length_full")), 1.1), "its quad is the full length, size + reach")
	_check(quads["blur"].get_instance_shader_parameter("born") != null, "each quad is stamped with the effect clock it was born at")
	_check(_near((quads["noblur"].mesh as QuadMesh).size.y, 0.1) and not _blurs(quads["noblur"]),
		"a blurlength of 0 is no blur: the plain quad")
	_check(_near((quads["tenblur"].mesh as QuadMesh).size.y, EMITTERS.MAX_FX_LENGTH), "the unset 10 is a lag like any other: the streak grows to the length cap")
	# The anchor rule per tick: t = clamp(dt, 0, blurlength) / blurlength; the gap from a muzzle tends to speed x blurlength.
	var anchor := 0.0
	var head := 0.0
	var dt := 1.0 / 60.0
	var gaps := []
	for i in 120:
		head += 20.0 * dt
		if i == 0 or i == 59 or i == 119:
			gaps.append(head - anchor)    # the quad runs from the lagging anchor to the particle
		anchor = lerpf(anchor, head, clampf(dt, 0.0, 0.05) / 0.05)
	_check(absf(float(gaps[0]) - 20.0 * dt) < 0.001 and absf(float(gaps[2]) - 1.0) < 0.1 and float(gaps[0]) < float(gaps[1]), "the lagging anchor grows the gap from the muzzle to speed x blurlength (%s)" % [gaps])
	var closed := 20.0 * 0.05 * (1.0 - exp(-1.0 / 0.05))
	_check(absf(float(gaps[1]) - closed) < 0.06, "and the shader curve reach x (1 - e^(-age / lag)) matches (%s vs %s)" % [gaps[1], closed])
	root.free()
	FX.research_v04 = false
	var old := _model([_emitter("blur", "explosion", "motion_blur", "lighten", c), _emitter("tenblur", "explosion", "motion_blur", "lighten", unset)])
	old.set_meta(EMITTERS.FX_META, MODEL)
	EMITTERS.fx_attach(old, 1.0, 20.0, true)
	var oq := old.get_node("blur").get_child(old.get_node("blur").get_child_count() - 1) as MeshInstance3D
	_check(not _blurs(oq) and _near((oq.mesh as QuadMesh).size.y, 1.1),
		"research_v04 off: a fixed streak of size + blurlength x speed")
	var ot := old.get_node("tenblur").get_child(old.get_node("tenblur").get_child_count() - 1) as MeshInstance3D
	_check(_near((ot.mesh as QuadMesh).size.y, 0.5), "research_v04 off: the unset 10 is 5 sizes")
	old.free()
	FX.research_v04 = true


func _moving_model() -> Node3D:
	var arm := Node3D.new()
	arm.name = "arm"
	arm.add_child(_single("tip", {}))
	var still := Node3D.new()
	still.name = "still"
	still.add_child(_single("fixed", {}))
	var root := _model([arm, still])
	var player := AnimationPlayer.new()
	var anim := Animation.new()
	anim.length = 1.0
	var t := anim.add_track(Animation.TYPE_POSITION_3D)
	anim.track_set_path(t, NodePath("arm"))
	anim.position_track_insert_key(t, 0.0, Vector3.ZERO)
	anim.position_track_insert_key(t, 1.0, Vector3(1, 0, 0))
	var library := AnimationLibrary.new()
	library.add_animation("swing", anim)
	player.add_animation_library("", library)
	root.add_child(player)
	return root


func _run_animated_parent() -> void:
	var root := _moving_model()
	var arm := root.get_node("arm")
	var stats := EMITTERS.apply(root, MODEL)
	_check(stats["sprites_dynamic"] == 1 and stats["sprites_batched"] == 1, "moved parent: own sprite; still parent: batched (%s)" % stats)
	_check(arm.get_node("tip/ModelSprite") != null, "the sprite follows its emitter node")
	root.free()
	# A model whose clips are never played (a room with its loops off) draws both as fixed sprites.
	var room := _moving_model()
	var room_stats := EMITTERS.apply(room, MODEL, ROOM_LOOPS.sprites_follow(false))
	_check(room_stats["sprites_batched"] == 2 and room_stats["sprites_dynamic"] == 0, "loops off: both fixed (%s)" % room_stats)
	room.free()
	# A room with its loops on: a card under a node the loop moves (a flock of animals) flies with it.
	var looped := _moving_model()
	var lib := (looped.find_children("*", "AnimationPlayer", true, false)[0] as AnimationPlayer).get_animation_library("")
	lib.rename_animation("swing", "animloop1")
	var looped_stats := EMITTERS.apply(looped, MODEL, ROOM_LOOPS.sprites_follow(true))
	_check(looped_stats["sprites_dynamic"] == 1 and looped_stats["sprites_batched"] == 1, "loops on: the moved card is its own sprite (%s)" % looped_stats)
	add_child(looped)
	var sprite := looped.get_node_or_null("arm/tip/ModelSprite") as Node3D
	var loops: Array = ROOM_LOOPS.start(looped)
	var before := sprite.global_position if sprite != null else Vector3.ZERO
	for p in loops:
		(p as AnimationPlayer).advance(0.5)
	_check(sprite != null and _near(sprite.global_position.x - before.x, 0.5), "loops on: the card travels with the loop (%s)" % [sprite.global_position if sprite != null else null])
	looped.free()


# The setting.
func _run_setting() -> void:
	var tracks := {"off": _clip(1.0, {"lamp": {"alphastart": _track([0.0], [0.0])}})}
	var template := _model([_single("lamp", {}), _single("fixed", {}, "normal", "normal", Vector3(1, 0, 0))], tracks)
	EMITTERS.apply(template, MODEL)
	var first: Node3D = template.duplicate()
	add_child(first)
	EMITTERS.bind(first)
	EMITTERS.update(first, "none", 0.0)
	_check(_sprite_nodes(first).size() == 2 and _sprite_nodes(first).all(func(n): return n.visible), "shown by default")
	EMITTERS.set_sprites_visible(get_tree(), false)
	_check(not EMITTERS.sprites_visible and _sprite_nodes(first).all(func(n): return not n.visible), "the setting hides them")
	EMITTERS.update(first, "none", 0.0)
	_check(_sprite_nodes(first).all(func(n): return not n.visible), "a keyed sprite that is on stays hidden")
	# A copy made from a template built while they were shown follows the setting.
	var second: Node3D = template.duplicate()
	EMITTERS.sync_visibility(second)
	add_child(second)
	EMITTERS.bind(second)
	EMITTERS.update(second, "none", 0.0)
	_check(_sprite_nodes(second).all(func(n): return not n.visible), "new copies follow the setting")
	EMITTERS.set_sprites_visible(get_tree(), true)
	EMITTERS.update(first, "none", 0.0)
	_check(_sprite_nodes(first).all(func(n): return n.visible), "shown again")
	EMITTERS.update(first, "off", 0.0)
	_check(not _sprite_of(first, "lamp").visible and first.find_child("ModelSprites0", true, false).visible,
		"a keyed sprite that its clip switches off stays off")
	# A template built with the setting off starts hidden.
	EMITTERS.sprites_visible = false
	var hidden := _model([_single("fixed", {})])
	EMITTERS.apply(hidden, MODEL)
	_check(_sprite_nodes(hidden).all(func(n): return not n.visible), "built hidden")
	EMITTERS.sprites_visible = true
	hidden.free()
	# A projectile or flash copy has none of them (EMITTERS.fx_attach draws its emitters).
	var stripped := EMITTERS.strip_sprites(second)
	_check(stripped == 2 and _sprite_nodes(second).is_empty() and not second.has_meta(EMITTERS.BOUND_META),
		"strip_sprites removes the sprites and the binding (%d)" % stripped)
	first.free()
	second.free()
	template.free()
	await get_tree().process_frame


# read_tracks over a synthetic document JSON.
func _run_read_tracks() -> void:
	var state := GLTFState.new()
	state.set_json({"animations": [
		{"name": "on2off", "extras": {"kotor": {"length": 2.0, "emitter_tracks": [
			{"node": 3, "name": "Lamp", "controller": "AlphaStart", "columns": 1, "times": [0.0, 1.0], "values": [1.0, 0.0]},
			{"node": 3, "name": "lamp", "controller": "colorstart", "columns": 3, "times": [0.0], "values": [1.0, 0.5, 0.25]},
			{"node": 3, "name": "lamp", "controller": "birthrate", "columns": 1, "times": [0.0, 1.0], "values": [1.0]},
			{"node": 4, "name": "lamp", "controller": "sizestart", "columns": 0, "times": [0.0], "values": []},
			{"node": 4, "controller": "sizestart", "columns": 1, "times": [0.0], "values": [1.0]},
			"junk",
		]}}},
		{"name": "no_tracks", "extras": {"kotor": {"length": 1.0}}},
		{"name": "bad", "extras": {"kotor": {"emitter_tracks": "nope"}}},
		{"extras": {}},
	]})
	var tracks := EMITTERS.read_tracks(state)
	_check(tracks.keys() == ["on2off"], "only the clip with good tracks: %s" % [tracks.keys()])
	var lamp: Dictionary = tracks.get("on2off", {}).get("nodes", {}).get("lamp", {})
	_check(lamp.keys().size() == 2 and lamp.has("alphastart") and lamp.has("colorstart"),
		"names lowercased, malformed tracks skipped: %s" % [lamp.keys()])
	_check(lamp.get("colorstart", {}).get("c", 0) == 3 and lamp.get("alphastart", {}).get("t", PackedFloat32Array()).size() == 2, "columns and times")
	_check(_near(tracks["on2off"]["length"], 2.0), "length from the clip")
	var none := GLTFState.new()
	none.set_json({"nodes": []})
	_check(EMITTERS.read_tracks(none).is_empty(), "no animations: no tracks")


# Cost of a model with a lot of sprites (the scale of the largest model of the
# K1CP stack: about 1,600 over four textures), synthetic. Prints the build time
# and the counts always, and the frame time with and without them in a windowed
# run. Checks that they cost a handful of nodes.
func _run_stress() -> void:
	var kids := []
	for i in 1600:
		var at := Vector3(float(i % 40) * 0.8 - 16.0, 0.0, float(i / 40) * 0.8 - 16.0)
		kids.append(_single("s%d" % i, {"sizestart": [0.6]}, "billboard_to_local_z" if i % 3 == 0 else "normal",
			"lighten" if i % 5 == 0 else "normal", at, "fx.png" if i % 2 == 0 else "fx2.png"))
	var root := _model(kids)
	var started := Time.get_ticks_usec()
	var stats := EMITTERS.apply(root, MODEL)
	var build_ms := float(Time.get_ticks_usec() - started) / 1000.0
	_check(stats["sprites"] == 1600 and stats["sprite_groups"] <= 8, "1,600 sprites in a handful of groups (%d)" % stats["sprite_groups"])
	print("emitter_sprites_smoke: stress: %d sprites in %d groups, apply %.1f ms" % [stats["sprites"], stats["sprite_groups"], build_ms])
	if DisplayServer.get_name() != "headless":
		var camera := Camera3D.new()
		add_child(camera)
		camera.make_current()
		camera.position = Vector3(0.0, 14.0, 18.0)
		add_child(root)
		camera.look_at(Vector3(0.0, 0.0, 0.0))
		var vsync := DisplayServer.window_get_vsync_mode()
		DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
		for shown in [false, true]:
			EMITTERS.set_sprites_visible(get_tree(), shown)
			for i in 30:
				await get_tree().process_frame
			var t0 := Time.get_ticks_usec()
			var calls := 0
			for i in 120:
				await get_tree().process_frame
				calls = maxi(calls, int(RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME)))
			print("emitter_sprites_smoke: stress windowed, sprites %s: %.2f ms per frame, draw calls %d" % ["shown" if shown else "hidden", float(Time.get_ticks_usec() - t0) / 120000.0, calls])
		DisplayServer.window_set_vsync_mode(vsync)
		camera.queue_free()
		EMITTERS.sprites_visible = true
	root.queue_free()


# Optional: real models of the configured asset cache, named by COTOROID_EM_REAL_MODELS.
# Counts and timings only. In a windowed run it also reports the frame time and
# the draw calls with the models in view.
func _run_real_models() -> void:
	var wanted := OS.get_environment("COTOROID_EM_REAL_MODELS")
	if wanted == "":
		print("emitter_sprites_smoke: real models SKIPPED (COTOROID_EM_REAL_MODELS unset)")
		return
	var assets := _cache_root().path_join("k1-patched/assets")
	var latest := FileAccess.get_file_as_string(assets.path_join("LATEST")).strip_edges()
	if latest == "":
		print("emitter_sprites_smoke: real models SKIPPED (no k1-patched asset cache)")
		return
	var holder := Node3D.new()
	add_child(holder)
	var camera := Camera3D.new()
	add_child(camera)
	camera.make_current()
	var total := {}
	var loaded := 0
	var apply_ms := 0.0
	var named := 0
	var x := 0.0
	for resref in wanted.split(",", false):
		named += 1
		var path := assets.path_join(latest).path_join("models").path_join(resref.strip_edges() + ".glb")
		if not FileAccess.file_exists(path):
			continue
		var doc := GLTFDocument.new()
		var state := GLTFState.new()
		if doc.append_from_file(path, state) != OK:
			continue
		var node: Node3D = doc.generate_scene(state)
		if node == null:
			continue
		loaded += 1
		node.set_meta(EMITTERS.TRACKS_META, EMITTERS.read_tracks(state))
		var started := Time.get_ticks_usec()
		var stats := EMITTERS.apply(node, path)
		apply_ms += float(Time.get_ticks_usec() - started) / 1000.0
		for k in stats:
			total[k] = int(total.get(k, 0)) + int(stats[k])
		node.position = Vector3(x, 0.0, 0.0)
		x += 60.0
		holder.add_child(node)
		var bound := EMITTERS.bind(node)
		total["bound"] = int(total.get("bound", 0)) + bound.size()
	var line := "emitter_sprites_smoke: real models: %d named, %d loaded, apply %.1f ms;" % [named, loaded, apply_ms]
	for k in total:
		line += " %s=%d" % [k, total[k]]
	print(line)
	if DisplayServer.get_name() == "headless":
		print("emitter_sprites_smoke: frame time SKIPPED (headless)")
	else:
		camera.position = Vector3(0.0, 8.0, 30.0)
		camera.look_at(Vector3(0.0, 0.0, 0.0))
		for i in 30:
			await get_tree().process_frame
		var frames := 120
		var started := Time.get_ticks_usec()
		var draw_calls := 0
		var primitives := 0
		for i in frames:
			await get_tree().process_frame
			draw_calls = maxi(draw_calls, int(RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME)))
			primitives = maxi(primitives, int(RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME)))
		var wall := float(Time.get_ticks_usec() - started) / 1000.0
		print("emitter_sprites_smoke: windowed %d frames, %.2f ms per frame, draw calls %d, primitives %d" % [frames, wall / frames, draw_calls, primitives])
	holder.queue_free()
	camera.queue_free()


# The body of the shader branch `if (mode == n)` / `else if (mode == n)`, up to its closing brace ("" if none).
func _branch(code: String, n: int) -> String:
	var at := code.find("(mode == %d) {" % n)
	if at < 0:
		return ""
	var close := code.find("\n\t}", at)
	return code.substr(at, (close if close > at else code.length()) - at)


## The configured asset cache root (`cache_root` of the lab configuration); empty when it cannot be read.
func _cache_root() -> String:
	if ClassDB.class_exists("CotoroidMods"):
		var mods: Object = ClassDB.instantiate("CotoroidMods")
		if mods != null:
			return str(mods.call("cache_root")).replace("\\", "/")
	return ""
