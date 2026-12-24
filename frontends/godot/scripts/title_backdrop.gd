# SPDX-License-Identifier: GPL-3.0-or-later
#
# The 3D backdrop of the title scene (main menu
# sections 7.1 and 7.3). Presentation only: no core is stepped, nothing is hashed or saved.
# It is one of three kinds, `kind`:
#
# * "plain": a dark colour and nothing else (the content, or the model, is missing).
# * "menu_scene" (7.1): the original's menu model, `MENU_MODEL`, read from the asset cache
#   (`CotoroidWorld.model_path`, GLB). Its single animation loops. The camera frames the
#   model from the model's own `camerahook` node (the camera the original renders it from,
#   see CAMERA_HOOK), level and looking down -Z, at a narrow vertical field of view; with no
#   hook it frames the bounding box. It drifts by a few centimetres and a degree. Black
#   behind everything, the model's own smoke emitters and lights, a key and a rim light on
#   the actors, glow, very light fog. Nothing cuts or flashes.
# * "vista" (7.4): a hand-picked shot of the newest save's planet or place (title_shots.gd):
#   the rooms of the shot's module, loaded into a second CotoroidWorld that is never stepped,
#   drawn from the cache with area_lighting.gd (the same lightmaps, lights, fog and surface
#   materials as the game, at the Graphics preset), no creatures. A "sky" shot keeps only the
#   sky box and what is far away. The camera stands at the shot's eye and turns so the subject
#   sits beside the menu column at any window shape (title_shots.gd `frame`), drifting by
#   about a degree.
#
# The caller (title.gd) decides which kind to try; each `show_*` returns false and leaves the
# kind "plain" when it cannot (`load_error` says why), so a missing model, a module that does
# not load or a cache without models never breaks the menu. Models are read like module.gd's
# `_instance` does (creature_model.gd `load_template`: GLTFDocument from the cached GLB, the
# emitters, area_lighting.gd `process_model` and the mesh effects), then the looping clips.
extends Node3D

const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const ROOM_LOOPS := preload("res://scripts/room_loops.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const GRAPHICS := preload("res://scripts/settings_graphics.gd")
const FX_PARTICLES := preload("res://scripts/fx_particles.gd")
const FIXUPS := preload("res://scripts/material_fixups.gd")
const FX_SABER := preload("res://scripts/fx_combat_saber.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

## The original's menu model (provisional name, not yet confirmed).
const MENU_MODEL := "mainmenu"
## The menu scene's model (the game's, set by the title from game_assets.gd).
var menu_model := MENU_MODEL
## The meshes of that model that are not drawn, by node name (game_assets.gd).
var menu_hidden: Array = []
const KIND_PLAIN := "plain"
const KIND_MENU := "menu_scene"
const KIND_VISTA := "vista"
const TITLE_SHOTS := preload("res://scripts/title_shots.gd")

const FOV := 40.0
## The menu scene's camera: the model's dummy node the original puts its camera on, the
## vertical field of view that reproduces the original's framing (Malak about two thirds of
## the height, a quarter of the width left of centre at 4:3; wider windows show more at the
## sides), a pitch in degrees (negative looks down), and the drift: metres and degrees.
const CAMERA_HOOK := "camerahook"
const MENU_FOV := 24.0
const MENU_PITCH := 0.0
const DRIFT_METRES := 0.03
const DRIFT_DEGREES := 0.6
## The menu scene's smoke (_add_smoke): the name prefix of the model's smoke emitters, the
## colour and opacity multiplier that lifts their dark greys over black, and the ambient of
## the lit puffs (Ultra).
const SMOKE_EMITTERS := "fx_puffysand"
const SMOKE_TINT := Color(3.0, 3.1, 3.4, 1.5)
const SMOKE_AMBIENT := Color(0.35, 0.42, 0.55)
## Faint glowing motes falling through the smoke: how many, their size (metres) and the box
## they fall in (centre and size, model space). 0 turns them off.
const SMOKE_MOTES := 18
const SMOKE_MOTE_SIZE := 0.012
const SMOKE_MOTES_AT := Vector3(0.0, 1.6, -1.0)
const SMOKE_MOTES_BOX := Vector3(5.0, 2.4, 2.5)
## Where the menu model sits on screen without a camera hook, as a share of the visible width right of centre.
const MENU_SHIFT := 0.2
## A sky shot keeps a mesh whose box is longer than SKY_SIZE metres (the sky box), anything
## under such a mesh, and anything whose centre is more than SKY_FAR metres from the eye.
const SKY_SIZE := 300.0
const SKY_FAR := 200.0
## The vista's drift: degrees of turn and tilt, metres of sway.
const VISTA_DRIFT_DEGREES := 0.8
const VISTA_DRIFT_METRES := 0.15
## Physics layer of the rooms' collision, built only for the shot picker (`collide`), which
## puts the subject where the mouse ray meets the rooms (the module scene uses 1 << 19).
const ROOM_LAYER := 1 << 19

const DEFAULT_BACKGROUND := Color(0.012, 0.022, 0.05)
## Behind the menu scene: black, as the original's.
const MENU_BACKGROUND := Color(0.0, 0.0, 0.0)

var kind := KIND_PLAIN
## The animation the menu model loops ("" when it has none).
var animation_name := ""
## How many smoke emitters the menu scene shows (_add_smoke).
var smoke_emitters := 0
## How many rooms the vista drew.
var rooms_drawn := 0
## The vista's shot (title_shots.gd) and the part of the window beside the menu (shares of
## the width, `set_free_area`). `collide` builds the rooms' collision (the picker).
var shot := {}
var free_area := Vector2(0.0, 0.6)
var collide := false
## Off: the camera is the caller's (the picker flies it).
var drive_camera := true
## The last framing (title_shots.gd `frame`).
var framing := {}
var load_error := ""
var camera: Camera3D

var _background := DEFAULT_BACKGROUND
var _env_node: WorldEnvironment
var _env: Environment
var _lighting: Node3D
var _content: Node3D
var _templates := {}
var _driven: Array = []
var _clock := 0.0
var _focus := Vector3.ZERO
var _distance := 8.0
var _radius := 1.0
var _viewport_aspect := 1.78
var _shapes := {}
## The camera hook of the menu model: where it is, and the direction it looks (backdrop space).
var _hook_found := false
var _hook_position := Vector3.ZERO
var _hook_basis := Basis.IDENTITY
## The modern lightsaber blades of the models drawn: {root, fx, version}, like gear.gd `_blades`.
var _blades: Array = []
## `MODERN_FX.version` the Environment and the blades were last built for.
var _fx_version := -1


## Builds the camera and the empty Environment. `background` is the colour behind everything.
func setup(background := DEFAULT_BACKGROUND) -> void:
	name = "TitleBackdrop"
	_background = background
	_env = Environment.new()
	_env.background_mode = Environment.BG_COLOR
	_env.background_color = _background
	_env.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED   # see area_lighting.gd
	_env_node = WorldEnvironment.new()
	_env_node.environment = _env
	add_child(_env_node)
	camera = Camera3D.new()
	camera.fov = FOV
	camera.far = 600.0
	camera.current = true
	add_child(camera)
	_content = Node3D.new()
	_content.name = "Content"
	add_child(_content)


# ---- 7.1: the menu scene ----

## Draws the menu model of `world` (a CotoroidWorld whose profile is open). False (and
## `load_error`) when the cache has no such model or it holds nothing to draw.
func show_menu_scene(world: Object) -> bool:
	_clear()
	if world == null or not world.has_method("model_path"):
		load_error = "no model source"
		return false
	_prepare_lighting(null)
	var node := _model(world, menu_model)
	if node == null:
		load_error = "the menu model is not in the asset cache"
		return false
	var model := node.duplicate() as Node3D
	_content.add_child(model)
	for hidden in menu_hidden:
		var mesh := model.find_child(String(hidden), true, false) as Node3D
		if mesh == null:
			push_error("title backdrop: %s has no mesh %s to hide" % [menu_model, hidden])
		else:
			mesh.visible = false
	var box := _bounds(model)
	if box.size.length() < 0.001:
		_clear()
		load_error = "the menu model has nothing to draw"
		return false
	_solid_skins(model)
	_start_animation(model)
	_style_blades(model)
	_find_hook(model)
	_radius = maxf(box.size.length() * 0.5, 0.1)
	_focus = box.get_center()
	_distance = _radius / sin(deg_to_rad(FOV) * 0.5) * 0.85
	_style_environment()
	_add_lights()
	_add_smoke(model)
	kind = KIND_MENU
	_place_camera()
	return true


# ---- 7.4: the vista ----

## Draws `a_shot` (title_shots.gd) from `world`, a CotoroidWorld that loaded the shot's module
## and is never stepped. The backdrop adopts the world (it is freed with it). False (and
## `load_error`) when it draws no room; the caller falls back to the menu scene.
func show_vista(world: Object, a_shot: Dictionary) -> bool:
	_clear()
	if world == null or not world.has_method("room_count") or int(world.call("room_count")) <= 0:
		load_error = "the module has no rooms"
		return false
	_prepare_lighting(world)
	for i in int(world.call("room_count")):
		var model := String(world.call("room_model", i))
		var template := _model(world, model)
		if template == null:
			continue
		var room := template.duplicate() as Node3D
		room.position = world.call("room_position", i)
		_content.add_child(room)
		EMITTERS.sync_visibility(room)
		var bound := EMITTERS.bind(room).size() + MESH_FX.bind(room)
		var loops := ROOM_LOOPS.start(room, true)
		if bound > 0 or not loops.is_empty():
			_driven.append({"root": room, "loops": loops})
		if collide:
			_add_collision(room)
		rooms_drawn += 1
	if rooms_drawn == 0:
		_clear()
		load_error = "none of the rooms is in the asset cache"
		return false
	shot = a_shot
	_focus = TITLE_SHOTS.vec(shot.get("eye"))
	if String(shot.get("kind", "area")) == "sky":
		keep_sky()
	_add_models(world)
	kind = KIND_VISTA
	_place_camera()
	return true


## The part of the window beside the menu column, as shares of its width (title.gd).
func set_free_area(area: Vector2) -> void:
	free_area = area
	_place_camera()


## A sky shot: hides every mesh but the sky box (over SKY_SIZE), what is under it and what is
## over SKY_FAR from the eye, and the rooms' lights. Returns how many meshes it kept.
func keep_sky() -> int:
	var kept := 0
	for found in _content.find_children("*", "GeometryInstance3D", true, false):
		var g := found as GeometryInstance3D
		var box: AABB = _in_backdrop(g) * g.get_aabb()
		if box.size.length() > SKY_SIZE or box.get_center().distance_to(_focus) > SKY_FAR or _under_huge(g):
			kept += 1
		else:
			g.visible = false
	for found in _content.find_children("*", "Light3D", true, false):
		(found as Light3D).visible = false
	return kept


func _under_huge(node: Node) -> bool:
	var p := node.get_parent()
	while p != null and p != _content:
		if p is GeometryInstance3D:
			var g := p as GeometryInstance3D
			if (_in_backdrop(g) * g.get_aabb()).size.length() > SKY_SIZE:
				return true
		p = p.get_parent()
	return false


# The shot's own models (`add`: a ship in open space), with a light of their own.
func _add_models(world: Object) -> void:
	var adds: Array = shot.get("add", [])
	if adds.is_empty():
		return
	for spec in adds:
		if not spec is Dictionary:
			continue
		var template := _model(world, String(spec.get("model", "")).to_lower())
		if template == null:
			continue
		var node := template.duplicate() as Node3D
		node.name = "Added_" + String(spec.get("model", ""))
		_content.add_child(node)
		node.position = TITLE_SHOTS.vec(spec.get("at"))
		node.scale = Vector3.ONE * float(spec.get("scale", 1.0))
		node.rotation_degrees = TITLE_SHOTS.vec(spec.get("rot"))
		_style_blades(node)
		_start_animation(node)
	var light := DirectionalLight3D.new()
	light.name = "AddedLight"
	light.rotation_degrees = Vector3(-25.0, 60.0, 0.0)
	light.light_energy = 1.4
	_content.add_child(light)


# ---- models ----

# A processed template of the cached model `name` (null when the cache has none), like
# module.gd `_instance` builds it: the GLB, the lighting's materials and lights, the emitters.
func _model(world: Object, model_name: String) -> Node3D:
	if model_name == "":
		return null
	if _templates.has(model_name):
		return _templates[model_name]
	var path := String(world.call("model_path", model_name)) if world.has_method("model_path") else ""
	var node: Node3D = CREATURE_MODEL.load_template(path, _lighting, true, null)["node"]
	_fix_template(node)
	_templates[model_name] = node
	return node


# The world runs the material fix-ups over every model it attaches (module.gd,
# creature_model.gd `attach_to_hook`); without them additive glows draw as opaque panels.
func _fix_template(node: Node3D) -> int:
	return FIXUPS.apply(node) if node != null else 0


# The lighting node that turns the cached materials into the game's (lightmaps, fog flags,
# surface effects) and makes the lights of the models. With a world it also owns the
# Environment (the area's ambient, fog and tonemapping, at the Graphics preset); without
# one it works on a throwaway Environment and the menu scene styles its own.
func _prepare_lighting(world: Object) -> void:
	if _lighting != null:
		return
	_lighting = AREA_LIGHTING.new()
	_lighting.name = "AreaLighting"
	add_child(_lighting)
	if world != null:
		_lighting.call("setup", world, camera, _env_node)
		_lighting.call("refresh_area")
	else:
		var scratch := WorldEnvironment.new()
		scratch.environment = Environment.new()
		_lighting.call("setup", null, camera, scratch)
		scratch.free()
	# The Graphics page's lighting rows (effects level, probes, surface cap) reach the node
	# through its group.
	SETTINGS.apply_graphics()


# Back to the empty plain backdrop: the models, the lights, the lighting node and the
# Environment the last attempt changed are gone, so a fallback starts clean.
func _clear() -> void:
	kind = KIND_PLAIN
	_release_blades()
	animation_name = ""
	_hook_found = false
	rooms_drawn = 0
	_driven.clear()
	_shapes.clear()
	shot = {}
	framing = {}
	for child in _content.get_children():
		_content.remove_child(child)
		child.queue_free()
	for node in get_children():
		if node.is_in_group("title_backdrop_extra"):
			remove_child(node)
			node.queue_free()
	if _lighting != null:
		_lighting.call("reset_models")
		_lighting.remove_from_group(AREA_LIGHTING.GRAPHICS_GROUP)
		remove_child(_lighting)
		_lighting.queue_free()
		_lighting = null
	_free_templates()
	_env = Environment.new()
	_env.background_mode = Environment.BG_COLOR
	_env.background_color = _background
	_env.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED   # see area_lighting.gd
	_env_node.environment = _env
	if camera != null:
		camera.attributes = null


func _free_templates() -> void:
	for t in _templates.values():
		if t != null:
			t.free()
	_templates.clear()


func _exit_tree() -> void:
	for blade in _blades:
		FX_SABER.forget(blade["fx"])
	_blades.clear()
	_free_templates()


# The axis-aligned box of the meshes under `root`, in the backdrop's space.
func _bounds(root: Node3D) -> AABB:
	var box := AABB()
	var first := true
	for found in root.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := found as MeshInstance3D
		if mesh_instance.mesh == null or not mesh_instance.visible:
			continue
		var part: AABB = _in_backdrop(mesh_instance) * mesh_instance.get_aabb()
		box = part if first else box.merge(part)
		first = false
	return box


func _in_backdrop(node: Node3D) -> Transform3D:
	var t := Transform3D.IDENTITY
	var n: Node = node
	while n != null and n != self:
		if n is Node3D:
			t = (n as Node3D).transform * t
		n = n.get_parent()
	return t


# Loops the model's animation: its only one, else the longest.
func _start_animation(model: Node3D) -> void:
	var best: AnimationPlayer = null
	var best_name := ""
	var best_length := -1.0
	for found in model.find_children("*", "AnimationPlayer", true, false):
		var player := found as AnimationPlayer
		for lib_name in player.get_animation_library_list():
			var lib := player.get_animation_library(lib_name)
			for anim_name in lib.get_animation_list():
				var anim := lib.get_animation(anim_name)
				if anim.length > best_length:
					best_length = anim.length
					best = player
					best_name = anim_name if lib_name == &"" else "%s/%s" % [lib_name, anim_name]
	if best == null:
		return
	best.get_animation(best_name).loop_mode = Animation.LOOP_LINEAR
	best.play(best_name)
	animation_name = best_name
	if EMITTERS.bind(model).size() + MESH_FX.bind(model) > 0:
		_driven.append({"root": model, "player": best})


# The camera hook of the menu model: its position and facing in the backdrop's space. The
# converted hook carries only the converter's axis change, so the original's camera looks
# along the model's -Z, level; the position is the hook's.
func _find_hook(model: Node3D) -> void:
	_hook_found = false
	var hook := model.find_child(CAMERA_HOOK, true, false) as Node3D
	if hook == null:
		return
	var position_in := _in_backdrop(hook).origin
	var facing := _in_backdrop(model).basis.orthonormalized()
	_hook_position = position_in
	_hook_basis = facing
	_hook_found = true


# ---- modern blades (as gear.gd `_style_blade`) ----

# Registers `root`, a model that may hold a lightsaber (a mesh with extras.kotor.type "saber"),
# for the modern blade at effects tier 1 and up. The blade is lit for as long as it is shown.
func _style_blades(root: Node3D) -> void:
	_blades.append({"root": root, "fx": {}, "version": -1})
	_refresh_blades()


# Builds, rebuilds (the tier changed) or puts back (tier 0) each model's blade.
func _refresh_blades() -> void:
	var wanted := MODERN_FX.at_least(MODERN_FX.LOW)
	for blade in _blades:
		var fx: Dictionary = blade["fx"]
		if not fx.is_empty() and (not wanted or int(blade["version"]) != MODERN_FX.version):
			FX_SABER.detach(fx)
			fx = {}
			blade["fx"] = fx
			blade["version"] = -1
		if wanted and fx.is_empty() and is_instance_valid(blade["root"]) and int(blade["version"]) != MODERN_FX.version:
			blade["fx"] = FX_SABER.attach(blade["root"])
			blade["version"] = MODERN_FX.version
		elif not wanted:
			blade["version"] = MODERN_FX.version


# The models are going: puts the materials back and gives each blade's light back.
func _release_blades() -> void:
	for blade in _blades:
		FX_SABER.detach(blade["fx"])
	_blades.clear()


# ---- the look ----

func _extra(node: Node) -> void:
	node.add_to_group("title_backdrop_extra")
	add_child(node)


# Glow, light fog, tonemapping and a light depth of field behind the model.
func _style_environment() -> void:
	_env.background_mode = Environment.BG_COLOR
	_env.background_color = MENU_BACKGROUND
	_env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	_env.ambient_light_color = Color(0.32, 0.42, 0.62)
	_env.ambient_light_energy = 0.12
	# As area_lighting.gd `apply` does: AgX with the world's curve and saturation when the
	# lighting is modern, glow from effects tier 1; at tier 0 the original's linear, unglowed look.
	var modern := _lighting == null or bool(_lighting.call("is_modern"))
	AREA_LIGHTING.set_tone(_env, modern)
	_env.glow_enabled = modern and MODERN_FX.at_least(MODERN_FX.LOW)
	_fx_version = MODERN_FX.version
	_env.glow_intensity = 0.8
	_env.glow_strength = 1.0
	_env.glow_bloom = 0.06
	_env.glow_hdr_threshold = 0.9
	_env.glow_blend_mode = Environment.GLOW_BLEND_MODE_SCREEN
	# Very light fog: it deepens the far wall a little and adds no colour of its own.
	_env.fog_enabled = true
	_env.fog_mode = Environment.FOG_MODE_EXPONENTIAL
	_env.fog_density = 0.004
	_env.fog_light_color = Color(0.02, 0.03, 0.06)
	_env.fog_light_energy = 1.0
	camera.fov = MENU_FOV if _hook_found else FOV
	camera.attributes = null


func _add_lights() -> void:
	# Both light only the actors' layer (area_lighting.gd LAYER_ACTORS): a lightmapped
	# surface already holds its baked light.
	var key := DirectionalLight3D.new()
	key.name = "KeyLight"
	key.light_color = Color(1.0, 0.93, 0.82)
	key.light_energy = 1.4
	key.light_cull_mask = AREA_LIGHTING.LAYER_ACTORS
	key.shadow_enabled = true
	key.rotation_degrees = Vector3(-38.0, -32.0, 0.0)
	_extra(key)
	var rim := DirectionalLight3D.new()
	rim.name = "RimLight"
	rim.light_color = Color(0.45, 0.7, 1.0)
	rim.light_energy = 1.8
	rim.light_cull_mask = AREA_LIGHTING.LAYER_ACTORS
	rim.shadow_enabled = false
	rim.rotation_degrees = Vector3(-18.0, 158.0, 0.0)
	_extra(rim)


# The menu scene's smoke: the model's own smoke emitters (SMOKE_EMITTERS), drawn as the game
# draws emitters (emitters.gd, fx_particles.gd). Its puffs stay where they are born, so it is
# stationary smoke and draws the original quads at every Graphics effects level
# (`FxParticles.keeps_original`), lying around Malak's feet as the original's does. Their
# colours are dark greys at half opacity, which barely show over the black behind them, so
# SMOKE_TINT lifts colour and opacity at every level. SMOKE_AMBIENT is the ambient of any lit
# puffs (Ultra) a model with moving smoke would draw (the menu has no area to give one). They
# used to be replaced by volumetric fog, which was found a flat haze, costly in a wide window,
# and blended actors lost their legs in it.
# Returns how many emitters it found.
func _add_smoke(model: Node3D) -> int:
	smoke_emitters = 0
	RenderingServer.global_shader_parameter_set(&"cot_fx_ambient", SMOKE_AMBIENT)
	for found in model.find_children(SMOKE_EMITTERS + "*", "Node3D", true, false):
		var particles := (found as Node).get_node_or_null("Particles") as CPUParticles3D
		if particles == null:
			continue
		# The original sprites (Low, Off): a vertex colour stops at 1, so the lift goes on a
		# copy of their material (the model template shares it with nothing else).
		var quad := particles.mesh
		var sprite := quad.surface_get_material(0) as BaseMaterial3D if quad != null else null
		if sprite != null:
			var lifted := sprite.duplicate() as BaseMaterial3D
			lifted.albedo_color = sprite.albedo_color * SMOKE_TINT
			particles.material_override = lifted
		FX_PARTICLES.drive(particles, true, SMOKE_TINT, 1.0)
		smoke_emitters += 1
	_add_motes()
	return smoke_emitters


# The menu model's skinned meshes draw solid. An HD mod's body texture with an alpha channel
# and no TXI converts as blended; blended, Malak's body was mixed
# with the moving smoke and lost his legs in some frames. Nothing stands behind him on the
# menu that the alpha could show. Each blended material is replaced by a solid copy.
func _solid_skins(model: Node3D) -> int:
	var count := 0
	for found in model.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := found as MeshInstance3D
		if mesh_instance.skin == null or mesh_instance.mesh == null:
			continue
		for surface in mesh_instance.mesh.get_surface_count():
			var material := mesh_instance.get_active_material(surface) as BaseMaterial3D
			if material == null or material.transparency == BaseMaterial3D.TRANSPARENCY_DISABLED:
				continue
			if material.blend_mode != BaseMaterial3D.BLEND_MODE_MIX:
				continue
			var solid := material.duplicate() as BaseMaterial3D
			solid.transparency = BaseMaterial3D.TRANSPARENCY_DISABLED
			mesh_instance.set_surface_override_material(surface, solid)
			count += 1
	return count


# A few faint blue motes falling slowly through the smoke, each a sprite with a tight core
# inside a wide soft halo (one draw per mote), so they read as embers of light in the smoke
# rather than as stars. Unshaded and additive; SMOKE_MOTES 0 leaves them out.
func _add_motes() -> void:
	if SMOKE_MOTES <= 0:
		return
	var glow := Gradient.new()
	glow.offsets = PackedFloat32Array([0.0, 0.12, 0.35, 1.0])
	glow.colors = PackedColorArray([
		Color(1, 1, 1, 1), Color(1, 1, 1, 0.75), Color(1, 1, 1, 0.12), Color(1, 1, 1, 0)])
	var sprite := GradientTexture2D.new()
	sprite.gradient = glow
	sprite.fill = GradientTexture2D.FILL_RADIAL
	sprite.fill_from = Vector2(0.5, 0.5)
	sprite.fill_to = Vector2(1.0, 0.5)
	sprite.width = 64
	sprite.height = 64
	var material := StandardMaterial3D.new()
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	material.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	material.disable_fog = true
	material.billboard_mode = BaseMaterial3D.BILLBOARD_PARTICLES
	material.vertex_color_use_as_albedo = true
	material.albedo_texture = sprite
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE * SMOKE_MOTE_SIZE * 6.0
	quad.material = material
	var process := ParticleProcessMaterial.new()
	process.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
	process.emission_box_extents = SMOKE_MOTES_BOX * 0.5
	process.direction = Vector3(0.15, -1.0, 0.0)
	process.spread = 25.0
	process.initial_velocity_min = 0.05
	process.initial_velocity_max = 0.14
	process.gravity = Vector3.ZERO
	process.turbulence_enabled = true
	process.turbulence_noise_strength = 0.4
	process.turbulence_noise_speed_random = 0.3
	var fade := Gradient.new()
	fade.offsets = PackedFloat32Array([0.0, 0.2, 0.75, 1.0])
	fade.colors = PackedColorArray([
		Color(0.45, 0.7, 1.0, 0.0), Color(0.45, 0.7, 1.0, 0.4),
		Color(0.45, 0.7, 1.0, 0.3), Color(0.45, 0.7, 1.0, 0.0)])
	var ramp := GradientTexture1D.new()
	ramp.gradient = fade
	process.color_ramp = ramp
	process.scale_min = 0.6
	process.scale_max = 1.2
	var motes := GPUParticles3D.new()
	motes.name = "SmokeMotes"
	motes.amount = SMOKE_MOTES
	motes.lifetime = 14.0
	motes.preprocess = 14.0
	motes.process_material = process
	motes.draw_pass_1 = quad
	motes.visibility_aabb = AABB(-SMOKE_MOTES_BOX, SMOKE_MOTES_BOX * 2.0)
	_content.add_child(motes)
	motes.global_position = SMOKE_MOTES_AT


# A collision body per room mesh (the picker's mouse ray).
func _add_collision(room: Node3D) -> void:
	var body: StaticBody3D = null
	for found in room.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := found as MeshInstance3D
		var mesh := mesh_instance.mesh
		if mesh == null or not mesh_instance.visible:
			continue
		var shape: ConcavePolygonShape3D = _shapes.get(mesh)
		if shape == null:
			shape = mesh.create_trimesh_shape()
			if shape != null:
				shape.backface_collision = true
			_shapes[mesh] = shape
		if shape == null or shape.get_faces().is_empty():
			continue
		if body == null:
			body = StaticBody3D.new()
			body.name = "CameraCollision"
			body.collision_layer = ROOM_LAYER
			body.collision_mask = 0
			room.add_child(body)
		var collider := CollisionShape3D.new()
		collider.shape = shape
		var t := Transform3D.IDENTITY
		var n: Node = mesh_instance
		while n != null and n != room:
			if n is Node3D:
				t = (n as Node3D).transform * t
			n = n.get_parent()
		collider.transform = t
		body.add_child(collider)


# ---- the camera ----

func _process(delta: float) -> void:
	_clock += delta
	# A sky box past the camera's 600 m is drawn, as in the module scene.
	if _lighting != null:
		_lighting.call("fit_camera_far")
	for entry in _driven:
		var root: Variant = entry["root"]
		if not is_instance_valid(root):
			continue
		if entry.has("loops"):
			EMITTERS.drive_loops(root, entry["loops"], _clock)
			MESH_FX.drive_loops(root, entry["loops"], _clock)
		else:
			var player: Variant = entry.get("player", null)
			var driver: AnimationPlayer = player if is_instance_valid(player) else null
			EMITTERS.drive(root, driver, _clock)
			MESH_FX.drive(root, driver, _clock)
	if _lighting != null:
		_lighting.call("update", delta)
	# The Graphics page applies live: a new tier restyles the Environment and the blades.
	if kind == KIND_MENU and _fx_version != MODERN_FX.version:
		_style_environment()
	for blade in _blades:
		if blade["version"] != MODERN_FX.version:
			_refresh_blades()
			break
	for blade in _blades:
		if not (blade["fx"] as Dictionary).is_empty():
			FX_SABER.update(blade["fx"], true, delta, false)
	_place_camera()


# The size of the window decides how far right of centre the menu model sits.
func _place_camera() -> void:
	if camera == null or not camera.is_inside_tree():
		return
	var viewport := get_viewport().get_visible_rect().size
	_viewport_aspect = viewport.x / maxf(viewport.y, 1.0)
	match kind:
		KIND_MENU:
			if _hook_found:
				var yaw := deg_to_rad(DRIFT_DEGREES) * sin(_clock * 0.07)
				var tilt := deg_to_rad(MENU_PITCH + DRIFT_DEGREES * 0.5 * sin(_clock * 0.05))
				var turn := Basis(Vector3.UP, yaw) * Basis(Vector3.RIGHT, tilt)
				var drift := Vector3(sin(_clock * 0.09), 0.5 * sin(_clock * 0.06), sin(_clock * 0.045)) * DRIFT_METRES
				camera.global_transform = Transform3D(_hook_basis * turn, _hook_position + drift)
				return
			var azimuth := sin(_clock * 0.07) * 0.1
			var elevation := 0.12 + sin(_clock * 0.05) * 0.03
			var wanted := _distance * (1.0 + 0.03 * sin(_clock * 0.04))
			var dir := Vector3(sin(azimuth) * cos(elevation), sin(elevation), cos(azimuth) * cos(elevation))
			var visible_width := 2.0 * wanted * tan(deg_to_rad(FOV) * 0.5) * _viewport_aspect
			var right := dir.cross(Vector3.UP).normalized()
			# Looking left of the model puts it right of the screen's centre.
			var look := _focus - right * visible_width * MENU_SHIFT
			camera.global_position = _focus + dir * wanted - right * visible_width * MENU_SHIFT
			camera.look_at(look, Vector3.UP)
		KIND_VISTA:
			if not drive_camera:
				return
			framing = TITLE_SHOTS.frame(shot, _viewport_aspect, free_area)
			var turn := deg_to_rad(VISTA_DRIFT_DEGREES) * sin(_clock * 0.05)
			var tilt := deg_to_rad(VISTA_DRIFT_DEGREES * 0.4) * sin(_clock * 0.037)
			var sway := Vector3(sin(_clock * 0.043), 0.4 * sin(_clock * 0.031), sin(_clock * 0.029)) * VISTA_DRIFT_METRES
			camera.fov = float(framing["fov"])
			camera.global_transform = Transform3D(
				Basis.from_euler(Vector3(float(framing["pitch"]) + tilt, float(framing["yaw"]) + turn, 0.0)),
				_focus + sway)
		_:
			camera.global_position = Vector3(0.0, 0.0, 5.0)
