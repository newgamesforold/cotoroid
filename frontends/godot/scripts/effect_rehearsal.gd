# SPDX-License-Identifier: GPL-3.0-or-later
#
# Plays every kind of effect once behind the loading screen, so that the first one in play costs no more
# than the next. What a kind of effect needs is made at its first use: the graphics
# driver's pipeline for each material and mesh layout, the compute program of each particle material, the glyphs of
# a font at a size, the look measured from a weapon's bolt model. Each is made on the main thread or waited for by it,
# so the first hit seen, the first bolt and the first explosion each froze the picture: tenths of a
# second on a laptop with built-in graphics.
#
# shader_warmup.gd covers the shader files with one quad each. This covers what a quad cannot: it
# builds the effects with the code that builds them in play (the combat effects of combat_fx.gd, the
# explosion, the small class effects, the grenade families, the outline on a real body, the video
# look, the conversation's text), so a change of an effect is rehearsed without a change here.
#
# The looks of the Force powers, the status looks and the lightsabers are power_rehearsal.gd's, area by area.
#
# `run` goes one part a frame, under the loading screen with the tree paused, once per session. Everything
# built is freed again; its materials are kept (`_kept`), because the last user of a material takes
# its compiled programs with it. Presentation only: no sound, nothing here touches the core, a save or a hash.
# Nothing happens headless or without a loading screen.
extends RefCounted

const LOAD_PROFILE := preload("res://scripts/load_profile.gd")
const FX_COMBAT := preload("res://scripts/fx_combat.gd")
const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const FAMILIES := preload("res://scripts/fx_grenade_families.gd")
const CLASS_FX := preload("res://scripts/fx_combat_vfx.gd")
const PICK_HALO := preload("res://scripts/pick_halo.gd")
const VIDEO_LOOK := preload("res://scripts/video_look.gd")
const UI := preload("res://scripts/ui_kit.gd")

## How far in front of the camera the effects stand, in metres.
const DISTANCE := 6.0
## Frames drawn with the last part up before everything is freed.
const LAST_FRAMES := 2
## An explosion is looked at this long after its start, when all its parts show, in seconds.
const EXPLOSION_AGE := 0.25
## The letters of a line of text (the basic Latin ones; others are drawn when they come).
const LETTERS := "ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 0123456789 .,;:!?'\"()[]-…"
## The sizes and fonts of a conversation's line, in units, beside the roles of ui_kit.gd.
const TALK_SIZES := [1.05, 1.0]

## The effect numbers looked through for grenades: visualeffects.2da numbers its effects that play once from 3000.
const GRENADE_EFFECTS := Vector2i(3000, 4000)

static var _done := false
## What `bolt_looks` and `models` found, for the game being played.
static var _looks: Array = []
static var _models := PackedStringArray()
## What the parts drew with, for the rest of the session.
static var _kept := {}
## Decals nobody sees that hold their textures in the renderer's decal atlas: the atlas is made anew
## whenever a texture comes that is not in it. By the colour texture.
static var _decals := {}


## Whether a rehearsal is still to come in this session.
static func wanted() -> bool:
	return not _done and DisplayServer.get_name() != "headless"


## Lets go of what is kept (fx_caches.gd); the next loading screen rehearses again.
static func release() -> void:
	_kept.clear()
	_looks = []
	_models = PackedStringArray()
	for decal in _decals.values():
		RenderingServer.free_rid(decal)
	_decals.clear()
	_done = false


## The parts at the current effects tier: [name, Callable(holder: Node3D)], in the order they run.
## `combat` is the module's combat_fx.gd, `bodies` are holders of actors in the scene.
static func parts(combat: Object, world: Object, bodies: Array) -> Array:
	var out: Array = []
	out.append(["text", _text])
	out.append(["video_look", _video_look])
	if combat != null:
		out.append(["combat", func(holder: Node3D) -> void: combat.rehearse(holder)])
		for look in bolt_looks(world):
			out.append(["bolt", func(holder: Node3D) -> void: combat.rehearse_bolt(holder, look[0], look[1])])
	if not bodies.is_empty():
		out.append(["outline", func(_holder: Node3D) -> void:
			for body in bodies:
				PICK_HALO.set_halo(body, true)])
	out.append(["explosion", func(holder: Node3D) -> void: _explosion(holder, "")])
	for family in FAMILIES.SPECIAL + FAMILIES.FIRE_BASED:
		out.append(["grenade_" + family, func(holder: Node3D) -> void: _explosion(holder, family)])
	if FX_COMBAT.modern():
		for kind in ["burst", "aura", "spiral"]:
			out.append(["class_" + kind, func(holder: Node3D) -> void: _class_effect(holder, kind)])
	return out


## The distinct [bolt model, muzzle flash model] pairs of the game's weapons, from its tables.
static func bolt_looks(world: Object) -> Array:
	var out: Array = []
	if world == null or not world.has_method("combat_fx") or not world.has_method("table_row"):
		return out
	if not _looks.is_empty():
		return _looks
	var row := 0
	while not (world.table_row("baseitems", row) as Dictionary).is_empty():
		var fx: Dictionary = world.combat_fx(row, -1)
		var look := [str(fx.get("projectile_model", "")), str(fx.get("muzzle_flash_model", ""))]
		if bool(fx.get("ranged", false)) and look != ["", ""] and not out.has(look):
			out.append(look)
		row += 1
	_looks = out
	return out


## The models the effects of a fight or a scene are drawn from: the weapons' bolts and flashes, and those of every
## grenade effect, which scripts use for what blows up in a scene. module.gd reads them with the
## module's own models, on the workers, and keeps them.
static func models(world: Object) -> PackedStringArray:
	if not _models.is_empty():
		return _models
	var out := PackedStringArray()
	for look in bolt_looks(world):
		for model in look:
			if model != "" and not out.has(model):
				out.append(model)
	if world != null and world.has_method("visual_effect_name") and world.has_method("visual_effect_phases"):
		for effect in range(GRENADE_EFFECTS.x, GRENADE_EFFECTS.y):
			if EXPLOSION.family_of(str(world.visual_effect_name(effect))) == "":
				continue
			var phases: Dictionary = world.visual_effect_phases(effect, -1)
			for phase in ["impact", "duration"]:
				for ref in phases.get(phase, []):
					var model := str(ref.get("model", ""))
					if model != "" and not out.has(model):
						out.append(model)
	_models = out
	return out


## Rehearses every part under `scene`, a part a frame (the rest as in `parts`). `told` is called with the share
## done, 0 to 1.
static func run(scene: Node, combat: Object, world: Object, bodies: Array, told := Callable()) -> void:
	var camera := scene.get_viewport().get_camera_3d()
	if not wanted() or camera == null:
		return
	_done = true
	var tree := scene.get_tree()
	var holder := Node3D.new()
	holder.name = "EffectRehearsal"
	# The tree is paused under the loading screen; the particles must run to be compiled.
	holder.process_mode = Node.PROCESS_MODE_ALWAYS
	holder.top_level = true
	scene.add_child(holder)
	holder.global_transform = Transform3D(Basis.IDENTITY, camera.global_position - camera.global_basis.z * DISTANCE)
	var started := LOAD_PROFILE.begin()
	var list := parts(combat, world, bodies)
	LOAD_PROFILE.end("rehearse_list", started)
	for i in list.size():
		var t := LOAD_PROFILE.begin()
		(list[i][1] as Callable).call(holder)
		keep(holder)
		LOAD_PROFILE.end("rehearse_" + str(list[i][0]), t)
		if told.is_valid():
			told.call(float(i + 1) / float(list.size()))
		await tree.process_frame
	for i in LAST_FRAMES:
		await tree.process_frame
	for body in bodies:
		if is_instance_valid(body):
			PICK_HALO.set_halo(body, false)
	if not is_instance_valid(holder):
		return
	if combat != null and is_instance_valid(combat):
		combat.rehearsed(holder)
	holder.queue_free()
	LOAD_PROFILE.end("rehearsal_total", started)


## Keeps the materials, particle programs and textures everything under `root` draws with.
static func keep(root: Node) -> void:
	for node in root.find_children("*", "VisualInstance3D", true, false):
		keep_node(node)


## The same for one node.
static func keep_node(node: Node) -> void:
	if node is Decal:
		_hold_decal(node.texture_albedo, node.texture_emission)
	if not node is GeometryInstance3D:
		return
	var g := node as GeometryInstance3D
	_keep_one(g.material_override)
	_keep_one(g.material_overlay)
	if g is MeshInstance3D and g.mesh != null:
		for i in g.mesh.get_surface_count():
			_keep_one(g.mesh.surface_get_material(i))
	elif g is GPUParticles3D:
		_keep_one(g.process_material)
		for i in g.draw_passes:
			var mesh: Mesh = g.get_draw_pass_mesh(i)
			if mesh != null:
				for j in mesh.get_surface_count():
					_keep_one(mesh.surface_get_material(j))


# One material of each written shader is enough: they share its programs.
static func _keep_one(material: Material) -> void:
	if material == null:
		return
	var key: Object = material
	if material is ShaderMaterial and material.shader != null:
		key = material.shader
	if not _kept.has(key):
		_kept[key] = material


# ---- the parts ----

static func _text(holder: Node3D) -> void:
	var layer := CanvasLayer.new()
	layer.layer = -1
	holder.add_child(layer)
	for role in UI.ROLES:
		layer.add_child(UI.text(LETTERS, role))
	for units in TALK_SIZES:
		var px := int(round(UI.u * float(units)))
		for font in [UI.italic(400.0), UI.font(500.0, 0.2)]:
			var line := Label.new()
			line.text = LETTERS
			line.add_theme_font_override("font", font)
			line.add_theme_font_size_override("font_size", px)
			layer.add_child(line)


static func _video_look(holder: Node3D) -> void:
	var layer := CanvasLayer.new()
	layer.layer = 0
	holder.add_child(layer)
	var look := VIDEO_LOOK.new()
	layer.add_child(look)
	look.set_effect(0, {"enablesaturation": "1", "enablescannoise": "1"})


static func _explosion(holder: Node3D, family: String) -> void:
	var spec := EXPLOSION.default_spec()
	if family == "":
		spec["scorch"] = true
		if FX_COMBAT.gpu():
			_hold_decal(FX_COMBAT.scorch_texture(false), FX_COMBAT.scorch_texture(true))
	else:
		spec["family"] = family
	var root: Node3D = EXPLOSION.new()
	root.build(spec)
	holder.add_child(root)
	root.advance(EXPLOSION_AGE)
	for child in root.find_children("*", "VisualInstance3D", true, false):
		(child as Node3D).visible = true


static func _class_effect(holder: Node3D, kind: String) -> void:
	var root: Node3D = CLASS_FX.new()
	root.build({"kind": kind, "radius": 0.6, "count": 6, "life": 1.0, "loops": kind != "burst", "light": true})
	holder.add_child(root)
	root.advance(EXPLOSION_AGE)


static func _hold_decal(albedo: Texture2D, emission: Texture2D) -> void:
	if albedo == null or _decals.has(albedo):
		return
	var decal := RenderingServer.decal_create()
	RenderingServer.decal_set_texture(decal, RenderingServer.DECAL_TEXTURE_ALBEDO, albedo.get_rid())
	if emission != null:
		RenderingServer.decal_set_texture(decal, RenderingServer.DECAL_TEXTURE_EMISSION, emission.get_rid())
	_decals[albedo] = decal
