# SPDX-License-Identifier: GPL-3.0-or-later
#
# Shader warm-up behind the loading screen. Godot compiles a shader
# the first time a mesh using it is drawn, so the first fight, the first Force power or the first
# explosion hitched for the compile. While the loading screen is up (start_veil.gd calls `begin`
# once per session, when it starts its wait) this puts one tiny quad per distinct spatial shader of
# res://shaders in front of the active camera for a few drawn frames and then frees them. The
# loading screen is a CanvasLayer above the 3D view, so the quads are never seen.
#
# Which shaders: every spatial `.gdshader` in res://shaders (the list is read from the folder, so a
# new shader is warmed without a change here), minus the modern-effects ones when the tier is OFF
# (modern_fx.gd: at tier 0 every effect is the original's), plus the pick-halo materials from their
# own factories (stencil and next pass). Shaders built from code strings at run time (the room and
# sky variants of area_lighting.gd, fx_atmosphere.gd, surface_materials.gd, the dissolve and
# explosion variants) are not covered: the rooms are in the scene during the loading screen anyway.
#
# Presentation only: nothing here touches the core, a save or a hash. A no-op headless and with no
# camera. The quads cast no shadow and are given the smallest extent that still draws.
extends Node3D

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PICK_HALO := preload("res://scripts/pick_halo.gd")
const MODEL_PREFETCH := preload("res://scripts/model_prefetch.gd")

const SHADER_DIR := "res://shaders"
## Frames (drawn) the quads stay in the scene, then they are freed.
const WARM_FRAMES := 3
## Edge of each quad in metres, and how far in front of the camera they sit.
const QUAD_SIZE := 0.02
const DISTANCE := 1.5

## Once per session: the shaders stay compiled in the renderer's cache after the quads are gone.
static var _done := false
## Loading a shader compiles it on the main thread (about 7 ms each, 0.2 s for the set), so the
## loading screen loads one a frame while it waits for the model workers (`prepare_step`), and
## `begin` only places what is ready (loading what is left at once).
static var _pending: PackedStringArray = []
static var _prepared: Array[Dictionary] = []
static var _prepare_started := false
## The warmed materials, for the rest of the session. The last material of a shader gone frees the
## shader, and freeing it waits for its pipelines still compiling in the background: with the quads
## freed after WARM_FRAMES that stalled the first moments of a load for up to 0.9 s, and what had
## been compiled went with it.
static var _kept: Array[Material] = []

var _drawn := 0


## Pure and cheap: the shader files to warm at `tier`, sorted.
static func shader_paths(tier: int) -> PackedStringArray:
	var out := PackedStringArray()
	for file in DirAccess.get_files_at(SHADER_DIR):
		var file_name := file.trim_suffix(".remap")
		if not file_name.ends_with(".gdshader"):
			continue
		# The halo shaders come below from their own factory (stencil mask and next pass).
		if file_name.begins_with("pick_halo"):
			continue
		if tier <= MODERN_FX.OFF and file_name.begins_with("fx_"):
			continue
		out.append("%s/%s" % [SHADER_DIR, file_name])
	out.sort()
	return out


## Lets the kept materials go (fx_caches.gd, when the game quits or the scene changes); the next
## loading screen warms up again.
static func release() -> void:
	_kept.clear()
	_done = false


## The materials to warm at `tier`: [{name, material}]. Non-spatial shaders (canvas items) are left
## out: they are drawn by the 2D renderer, which the screen itself keeps warm.
static func entries(tier: int) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for path in shader_paths(tier):
		var shader := load(path) as Shader
		if shader == null or shader.get_mode() != Shader.MODE_SPATIAL:
			continue
		var m := ShaderMaterial.new()
		m.shader = shader
		out.append({"name": path.get_file().get_basename(), "material": m})
	out.append({"name": "pick_halo", "material": PICK_HALO.halo_material()})
	out.append({"name": "pick_halo_glow", "material": PICK_HALO.glow_material()})
	out.append({"name": "pick_halo_invisible", "material": PICK_HALO.invisible_material()})
	return out


## One step of the preparation: loads (and so compiles) the next shader of the list. Call once a
## frame while a loading screen is up; cheap once everything is loaded or the warm-up has run.
## Nothing while a model parse runs (model_prefetch.gd): a shader not in the cache is compiled by
## worker tasks this thread waits for, and the parse waits for this thread; together they froze
## a new game on a fresh install. `begin` loads what is left once the parse is done.
static func prepare_step() -> void:
	if _done or DisplayServer.get_name() == "headless":
		return
	if MODEL_PREFETCH.any_running():
		return
	if not _prepare_started:
		_prepare_started = true
		_pending = shader_paths(MODERN_FX.tier)
		return
	if _pending.is_empty():
		return
	var path := _pending[0]
	_pending.remove_at(0)
	_prepare_one(path)


static func _prepare_one(path: String) -> void:
	var shader := load(path) as Shader
	if shader == null or shader.get_mode() != Shader.MODE_SPATIAL:
		return
	var m := ShaderMaterial.new()
	m.shader = shader
	_prepared.append({"name": path.get_file().get_basename(), "material": m})


## Starts the warm-up under `viewport`'s active camera. Returns the holder node, or null when it
## does nothing (already done this session, headless, no camera).
static func begin(viewport: Viewport) -> Node3D:
	if _done or viewport == null:
		return null
	if DisplayServer.get_name() == "headless":
		return null
	var cam := viewport.get_camera_3d()
	if cam == null:
		return null
	_done = true
	var holder: Node3D = (load("res://scripts/shader_warmup.gd") as GDScript).new()
	holder.name = "ShaderWarmup"
	var quad := QuadMesh.new()
	quad.size = Vector2(QUAD_SIZE, QUAD_SIZE)
	var list: Array[Dictionary]
	if _prepare_started:
		for path in _pending:
			_prepare_one(path)
		_pending.clear()
		list = _prepared.duplicate()
		list.append({"name": "pick_halo", "material": PICK_HALO.halo_material()})
		list.append({"name": "pick_halo_glow", "material": PICK_HALO.glow_material()})
		list.append({"name": "pick_halo_invisible", "material": PICK_HALO.invisible_material()})
		_prepared.clear()
	else:
		list = entries(MODERN_FX.tier)
	for i in list.size():
		var mi := MeshInstance3D.new()
		mi.mesh = quad
		mi.material_override = list[i]["material"]
		_kept.append(list[i]["material"])
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		mi.position = Vector3((i % 8 - 3.5) * QUAD_SIZE * 1.5, (floorf(i / 8.0) - 2.0) * QUAD_SIZE * 1.5, -DISTANCE)
		holder.add_child(mi)
	cam.add_child(holder)
	return holder


func _ready() -> void:
	RenderingServer.frame_post_draw.connect(_on_drawn)


func _on_drawn() -> void:
	_drawn += 1
	if _drawn >= WARM_FRAMES:
		RenderingServer.frame_post_draw.disconnect(_on_drawn)
		queue_free()
