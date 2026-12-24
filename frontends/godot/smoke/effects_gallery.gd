# SPDX-License-Identifier: GPL-3.0-or-later
#
# The effects gallery: a developer scene that shows each modern graphical effect close up, on
# real converted content where the asset cache has a model for it, else on a synthetic one
# (the on-screen label says which). Not a test of outcomes; it is how the modern effects get looked at.
# Run it windowed for the pictures; headless it only steps the stations.
#
#   godot --path frontends/godot res://smoke/effects_gallery.tscn -- [options]
#
# Keys: Left/Right previous/next station, Up/Down another real source of the station, Space
# retrigger, 0-4 effects tier (through scripts/modern_fx.gd), F12 save a picture, H hide the label,
# mouse drag turns the camera, wheel zooms.
# Options (after `--`):
#   --profile=<p>        use the asset cache of that profile (k1cp, vanilla); none: all synthetic
#   --cache=<dir>        a cache's assets folder instead; --out=<dir> where pictures and picks go
#   --rescan             scan the cache again (the picks are kept in the output folder)
#   --list               print the stations (real or synthetic) and end
#   --station=<id>, --tier=<0-4>   where to start
#   --capture=<dir>      walk the stations and save <station>_t<tier>_<n>.png there
#   --stations=a,b       with --capture or --list, only these; --tiers=0,2,4 only these tiers
#   --frames=30,90       with --capture, the frames after the trigger to photograph
#   --variant=<n>        start on the n-th real source of each station
#   --no-label           leave the label out of the pictures
# Captures and the picks file go to --out (default: effects-gallery in user://), never in the
# repository; nothing here enforces that, the caller chooses the folder. The last line is
# EFFECTS_GALLERY_OK stations=<n> real=<n> synthetic=<n>.
extends Node3D

const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const PICK := preload("res://smoke/effects_gallery_pick.gd")
const SYNTH := preload("res://smoke/effects_gallery_synth.gd")
const FX_STATIONS := preload("res://smoke/effects_gallery_fx.gd")
const COMBAT_STATIONS := preload("res://smoke/effects_gallery_combat.gd")
const SCENE_STATIONS := preload("res://smoke/effects_gallery_scene.gd")
const FX_CACHES := preload("res://scripts/fx_caches.gd")
const SMOKE_MAPS := preload("res://scripts/fx_smoke_maps.gd")

const LEVELS := ["off", "low", "fast", "full", "ultra"]
const DT := 1.0 / 60.0
## id, (unused, kept empty), group, the picker list that gives it a real source ("" none), title, what to look for
const STATIONS := [
	["smoke", "", "fx", "smoke", "Smoke", "Smoke: soft grey wisps that rise and thin out; no round blobs, no hard edge where it meets the floor"],
	["smoke_six", "", "fx", "smoke", "Smoke: today and six-way", "Smoke, side by side: left today's puffs, right the baked smoke (tiers 3 and 4): rolling detail inside the puffs, a lit side, a dark dense core and a glow at the rim when the light is behind. Not a flat disc moving; no hard edge; no flicker between frames"],
	["smoke_still", "", "fx", "smoke_still", "Stationary smoke", "Stationary smoke: smoke whose emitter does not travel (it rises 3 m at most in its life), drawn as the original at every tier: puffs that stand where they are born, turn slowly and fade, each playing the content's own flipbook, with soft edges from tier 1"],
	["haze", "", "fx", "smoke_still", "Fill smoke: puffs and haze", "Fill smoke (a haze, a corridor full of fumes), side by side at tiers 3 and 4: left puffs only, right a haze body plus fewer puffs. Right should read as haze you stand in, billowing, with no puff edges, no box, no balls; not frozen. Needs Forward+; tiers 0 to 2 draw the same on both sides"],
	["steam", "", "fx", "steam", "Steam", "Steam: a bright jet that rushes up and thins to nothing"],
	["cloud", "", "fx", "cloud", "Cloud", "Cloud: slow, wide haze or dust that drifts"],
	["fire", "", "fx", "fire", "Fire", "Fire: flickering orange flame that lights its surroundings"],
	["sparks", "", "fx", "sparks", "Sparks", "Sparks: bright thin streaks that fly out and fall. In the game they are the burst of an impact effect, put on a character when a Force power or a parried blow hits it; here on a near-black floor"],
	["glow", "", "fx", "glow", "Glow sprites", "Glow sprites: soft additive glows that stay steady, such as a hologram map or a galaxy in a cutscene backdrop; no jelly shapes, no strips"],
	["cards", "", "fx", "cards", "Cut-out cards", "Cut-out cards: in the content these are flocks of birds, flat cut-out cards that flap (a 16-frame flipbook slowed to about 5 seconds) while the room's animation carries them across the sky; the clip plays here; dark, blue or pale birds on a pale backdrop, one flock out of a larger sky"],
	["lightning", "", "fx", "lightning", "Lightning", "Lightning: jagged bolts that change shape as they flicker"],
	["chunks", "", "fx", "chunks", "Chunks", "Chunks: small real models of rock or machine parts, flung out by a blast or a rockfall, that tumble and fall"],
	["burst", "", "fx", "burst", "Explosion debris", "Explosion debris: what a destroyed placeable or machine throws out when its animation fires the explosion emitters, at High and up built from the grenade's parts - fireball, smoke, sparks and hot shards - once every four seconds. In the game this follows a clip: a droid or crate that dies"],
	["force_burst", "", "combat", "force_burst", "Force or buff: burst", "Force burst: a quick flare that spreads from one point"],
	["force_aura", "", "combat", "force_aura", "Force or buff: aura", "Force aura: a glow that stays around the target"],
	["force_spiral", "", "combat", "force_spiral", "Force or buff: spiral", "Force spiral: light that turns around an axis"],
	["bolt", "", "combat", "bolt", "Blaster bolt", "Blaster bolt: a bright streak with a hot core and a soft glow"],
	["muzzle", "", "combat", "muzzle", "Muzzle flash", "Muzzle flash: a short, bright flare at the barrel"],
	["hit", "", "combat", "", "Hit sparks", "Hit sparks: sparks that fly off where a bolt hits"],
	["scorch", "", "combat", "", "Missed bolt: wall scorch", "Wall scorch: a dark burn mark that stays where a missed bolt hit"],
	["glance", "", "combat", "", "Glance or parry", "Glance or parry: a flash and a ring where a blow is turned aside"],
	["saber", "", "combat", "saber", "Lightsaber", "Lightsaber: a glowing blade with a white core"],
	["grenade", "", "combat", "grenade", "Grenade: shockwave and decal", "Grenade: a fireball, a shockwave ring and a scorch mark on the floor"],
	["fog", "", "scene", "lightmap", "Volumetric fog", "Volumetric fog: a gentle haze in the room, not milky"],
	["sky", "", "scene", "sky", "Sky box", "Sky box: a sky with drifting clouds and twinkling stars"],
	["water", "", "scene", "water", "Water", "Water: a see-through surface that reflects the room and ripples"],
	["decal", "", "scene", "decal", "Decal edges", "Decal edges: marks on a surface with soft, clean edges"],
	["flipbook", "", "scene", "flipbook", "Flipbook surface", "Flipbook surface: a texture whose frames play like film"],
	["forcefield", "", "scene", "forcefield", "Force field", "Force field: a see-through cage that shimmers; every 2.5 seconds a shot strikes it (a ring of light runs out from the spot, tier 1 and up)"],
	["hologram", "", "scene", "hologram", "Hologram", "Hologram: a person shown as a translucent figure made of light, with scanlines and flicker, the way recorded messages are shown in the game; each source is a character model drawn as a hologram"],
	["dissolve", "", "scene", "creature", "Corpse dissolve", "Corpse dissolve: a body that breaks away from its edges"],
	["shadow", "", "scene", "creature", "Contact and real shadows", "Shadows: a soft blob under each figure, a real shadow at tier 4"],
	["lightmap", "", "scene", "lightmap", "Lightmap filter", "Lightmap filter: smooth light on the walls, no blocky texels"],
]

var pick: RefCounted = PICK.new()
var synth: RefCounted = SYNTH.new()
var lighting: Node
var env: Environment
var camera: Camera3D
var stage: Node3D
var rooms: Node3D
var backdrop: Node3D
var tier := 3
var variant := 0
var frame := 0

var _profile := ""
var _cache := ""
var _out := ""
var _capture := ""
var _tiers: Array = [0, 2, 4]
var _only: Array = []
var _frames: Array = []
var _list := false
var _label: Label
var _label_on := true
var _start_station := ""
var _index := 0
var _result: Dictionary = {}
var _groups := {}
var _templates := {}
var _transitions := {}
var _orbit := {"target": Vector3(0, 1, 0), "distance": 5.0, "yaw": 20.0, "pitch": 14.0}
var _dragging := false
var _stats := {}
var _variant0 := 0
var _last_image: Image
var _empty := 0


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--profile="):
			_profile = arg.substr(10)
		elif arg.begins_with("--cache="):
			_cache = arg.substr(8)
		elif arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--capture="):
			_capture = arg.substr(10)
		elif arg.begins_with("--tiers="):
			_tiers = _ints(arg.substr(8))
		elif arg.begins_with("--stations="):
			_only = Array(arg.substr(11).split(","))
		elif arg.begins_with("--frames="):
			_frames = _ints(arg.substr(9))
		elif arg.begins_with("--station="):
			_start_station = arg.substr(10)
		elif arg.begins_with("--tier="):
			tier = clampi(arg.substr(7).to_int(), 0, 4)
		elif arg.begins_with("--variant="):
			variant = arg.substr(10).to_int()
			_variant0 = variant
		elif arg == "--list":
			_list = true
		elif arg == "--no-label":
			_label_on = false
		elif arg == "--rescan":
			_stats["rescan"] = true
	_groups = {"fx": FX_STATIONS.new(), "combat": COMBAT_STATIONS.new(), "scene": SCENE_STATIONS.new()}
	if pick.open(_profile, _cache, _out):
		pick.load_or_scan(_stats.has("rescan"))
	else:
		print("effects_gallery: no cache%s; every station is synthetic" % ((" for profile " + _profile) if _profile != "" else ""))
	if _list:
		_print_list()
		get_tree().quit(0)
		return
	_build_rig()
	if _start_station != "":
		for i in STATIONS.size():
			if STATIONS[i][0] == _start_station:
				_index = i
	if _capture != "":
		_run_capture.call_deferred()
	else:
		set_tier(tier)


static func _ints(text: String) -> Array:
	var out: Array = []
	for part in text.split(","):
		out.append(part.to_int())
	return out


func _selected() -> Array:
	var out: Array = []
	for i in STATIONS.size():
		if _only.is_empty() or _only.has(STATIONS[i][0]):
			out.append(i)
	return out


func has_real(index: int) -> bool:
	var list_id: String = STATIONS[index][3]
	return list_id != "" and not pick.list_for(list_id).is_empty()


func _print_list() -> void:
	var real := 0
	var total := 0
	for i in _selected():
		var is_real := has_real(i)
		total += 1
		real += 1 if is_real else 0
		print("%-13s %s  %s" % [STATIONS[i][0], "real     " if is_real else "synthetic", STATIONS[i][4]])
	print("EFFECTS_GALLERY_OK stations=%d real=%d synthetic=%d" % [total, real, total - real])


# ---- the rig: environment, camera, lights, a neutral backdrop ----

func _build_rig() -> void:
	env = Environment.new()
	var world_env := WorldEnvironment.new()
	world_env.environment = env
	add_child(world_env)
	camera = Camera3D.new()
	camera.current = true
	camera.fov = 60.0
	camera.far = 300.0
	add_child(camera)
	var key := DirectionalLight3D.new()
	key.rotation_degrees = Vector3(-48.0, 35.0, 0.0)
	key.light_energy = 0.55
	add_child(key)
	lighting = AREA_LIGHTING.new()
	add_child(lighting)
	lighting.setup(null, camera, world_env)
	backdrop = Node3D.new()
	backdrop.name = "Backdrop"
	add_child(backdrop)
	var floor_mesh := MeshInstance3D.new()
	floor_mesh.name = "Floor"
	var plane := PlaneMesh.new()
	plane.size = Vector2(40, 40)
	floor_mesh.mesh = plane
	floor_mesh.material_override = _flat(Color(0.34, 0.34, 0.36))
	backdrop.add_child(floor_mesh)
	var wall := MeshInstance3D.new()
	wall.name = "Wall"
	var quad := QuadMesh.new()
	quad.size = Vector2(40, 14)
	wall.mesh = quad
	wall.position = Vector3(0, 7, -9)
	wall.material_override = _flat(Color(0.5, 0.5, 0.53))
	backdrop.add_child(wall)
	rooms = Node3D.new()
	rooms.name = "Rooms"
	add_child(rooms)
	stage = Node3D.new()
	stage.name = "Stage"
	add_child(stage)
	var layer := CanvasLayer.new()
	add_child(layer)
	_label = Label.new()
	_label.position = Vector2(12, 8)
	_label.add_theme_color_override("font_color", Color(1, 1, 0.85))
	_label.add_theme_color_override("font_outline_color", Color.BLACK)
	_label.add_theme_constant_override("outline_size", 6)
	_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_label.custom_minimum_size = Vector2(1180, 0)
	_label.visible = _label_on
	layer.add_child(_label)


static func _flat(colour: Color) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_color = colour
	m.roughness = 0.95
	return m


## A neutral area (ambient light, no fog) with `extra` keys; the backdrop colour is ours.
func set_area(extra := {}) -> void:
	var area := {"ambient": Color(0.6, 0.6, 0.62)}
	area.merge(extra, true)
	lighting.set_area(area)
	style()


func style() -> void:
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color(0.09, 0.1, 0.12)


func show_backdrop(on: bool) -> void:
	backdrop.visible = on


## The colours of the backdrop's floor and wall (the usual ones: 0.34 and 0.5 grey).
func shade_backdrop(floor_colour := Color(0.34, 0.34, 0.36), wall_colour := Color(0.5, 0.5, 0.53)) -> void:
	((backdrop.get_node("Floor") as MeshInstance3D).material_override as StandardMaterial3D).albedo_color = floor_colour
	((backdrop.get_node("Wall") as MeshInstance3D).material_override as StandardMaterial3D).albedo_color = wall_colour


## Stands the backdrop (a floor and a wall behind) on `floor_y` under `centre`, `scale` times its
## usual size, so a model far from the origin or a tall plume still has something behind it.
func place_backdrop(floor_y: float, centre: Vector3, scale := 1.0) -> void:
	backdrop.position = Vector3(centre.x, floor_y, centre.z)
	backdrop.scale = Vector3.ONE * maxf(scale, 1.0)


## Turns the camera about `target` at `distance`.
func aim(target: Vector3, distance: float, yaw := 20.0, pitch := 14.0) -> void:
	_orbit = {"target": target, "distance": maxf(distance, 0.3), "yaw": yaw, "pitch": pitch}
	_apply_orbit()


func _apply_orbit() -> void:
	var yaw := deg_to_rad(float(_orbit.yaw))
	var pitch := deg_to_rad(float(_orbit.pitch))
	var offset := Vector3(sin(yaw) * cos(pitch), sin(pitch), cos(yaw) * cos(pitch)) * float(_orbit.distance)
	camera.position = (_orbit.target as Vector3) + offset
	camera.look_at(_orbit.target)


## Frames `box` (world space) from the side: the camera stands back until the box's bounding sphere
## fills about 70 percent of the view (a plume rarely fills its box), at least 1.6 m, at most 90 m.
func frame_box(box: AABB, yaw := 25.0, pitch := 12.0, fill := 0.7) -> void:
	var radius := maxf(box.size.length() * 0.5, 0.4)
	var distance := fill * radius / sin(deg_to_rad(camera.fov * 0.5) * 0.85)
	aim(box.get_center(), clampf(distance, 1.6, 90.0), yaw, pitch)


## Puts the camera at `eye` looking at `target` (inside a room, say).
func look_from(eye: Vector3, target: Vector3) -> void:
	camera.position = eye
	camera.look_at(target)
	_orbit = {"target": target, "distance": eye.distance_to(target), "yaw": 0.0, "pitch": 0.0, "fixed": true}


# ---- real models ----

## A fresh copy of a converted model by resref (the way module.gd builds one), or null.
## `strip` leaves out the sprites of `single` emitters (a projectile or flash).
func model(resref: String, strip := false, moves := true, lit := true) -> Node3D:
	if not pick.found or resref == "":
		return null
	var key := resref if lit else resref + "|unlit"
	if not _templates.has(key):
		var path: String = pick.glb_path(resref)
		var loaded: Dictionary = CREATURE_MODEL.load_template(path, lighting if lit else null, moves, null) if FileAccess.file_exists(path) else {}
		_templates[key] = loaded.get("node")
		_transitions[key] = loaded.get("transitions", {})
	var template: Node3D = _templates[key]
	if template == null:
		return null
	var inst: Node3D = CREATURE_MODEL.copy_of(template)
	if strip:
		EMITTERS.strip_sprites(inst)
	else:
		EMITTERS.sync_visibility(inst)
		EMITTERS.bind(inst)
		MESH_FX.bind(inst)
	return inst


## The candidate for a picker list at the current variant, or {}.
func candidate(list_id: String) -> Dictionary:
	var list: Array = pick.list_for(list_id)
	if list.is_empty():
		return {}
	return list[variant % list.size()]


## World-space box of every MeshInstance3D under `root` (or the given names only).
func box_of(root: Node3D, only: Array = []) -> AABB:
	var box := AABB()
	var first := true
	for found in root.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi.mesh == null or not mi.is_inside_tree():
			continue
		if not only.is_empty() and not only.has(mi.name) and not only.has(mi.get_parent().name):
			continue
		var b := mi.global_transform * mi.mesh.get_aabb()
		box = b if first else box.merge(b)
		first = false
	return box


# ---- tiers, stations ----

func set_tier(t: int) -> void:
	tier = clampi(t, 0, 4)
	lighting.set_fx(LEVELS[tier])
	style()
	if MODERN_FX.tier != tier:
		printerr("effects_gallery: tier %d asked, modern_fx says %d" % [tier, MODERN_FX.tier])
	trigger()


func trigger() -> void:
	if lighting != null and lighting._shadows != null:
		lighting._shadows.reset()
	for group in _groups.values():
		if group.has_method("cleanup"):
			group.cleanup()
	for child in stage.get_children():
		stage.remove_child(child)
		child.free()
	for child in rooms.get_children():
		rooms.remove_child(child)
		child.free()
	lighting.set_actor_source(func() -> Array: return [])
	show_backdrop(true)
	place_backdrop(0.0, Vector3.ZERO)
	shade_backdrop()
	set_area()
	aim(Vector3(0, 1, 0), 5.0)
	frame = 0
	var s: Array = STATIONS[_index]
	_result = _groups[s[2]].build(self, s[0])
	if _result.is_empty():
		_result = {"source": "synthetic", "note": "nothing built"}
	_update_label()


func current_id() -> String:
	return STATIONS[_index][0]


func _update_label() -> void:
	var s: Array = STATIONS[_index]
	var variants: int = pick.list_for(s[3]).size() if s[3] != "" else 0
	_label.text = "[%d/%d] %s  %s\nLook for: %s\nsource: %s%s   tier %d (%s)   frame %d\n%s" % [
		_index + 1, STATIONS.size(), s[0], s[4], s[5], _result.get("source", "?"),
		("  %d/%d" % [variant % variants + 1, variants]) if variants > 0 else "", tier, LEVELS[tier], frame, _result.get("note", "")]


func _exit_tree() -> void:
	synth.free_helper()
	# What the gallery loaded and nobody freed: the model templates (orphan nodes), the stations' own
	# helpers and what the effect scripts keep in static variables.
	for group in _groups.values():
		if group.has_method("cleanup"):
			group.cleanup()
	for key in _templates:
		var template: Variant = _templates[key]
		if template is Node and is_instance_valid(template):
			(template as Node).free()
	_templates.clear()
	FX_CACHES.release()


func _process(delta: float) -> void:
	if lighting == null:
		return
	var dt := DT if _capture != "" else minf(delta, 0.1)
	frame += 1
	var step: Variant = _result.get("step")
	if step is Callable and (step as Callable).is_valid():
		(step as Callable).call(dt, frame)
	var again := float(_result.get("repeat", 0.0))
	if again > 0.0 and _capture == "" and float(frame) * DT >= again:
		trigger()
	lighting.update(dt)
	if frame % 10 == 0:
		_update_label()


# ---- input ----

func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo:
		var key := (event as InputEventKey).keycode
		if key == KEY_RIGHT or key == KEY_LEFT:
			_index = (_index + (1 if key == KEY_RIGHT else STATIONS.size() - 1)) % STATIONS.size()
			variant = 0
			trigger()
		elif key == KEY_UP or key == KEY_DOWN:
			variant += 1 if key == KEY_DOWN else 99
			trigger()
		elif key == KEY_SPACE:
			trigger()
		elif key >= KEY_0 and key <= KEY_4:
			set_tier(key - KEY_0)
		elif key == KEY_F12:
			save_picture(PICK.log_dir(_out).path_join("gallery_%s_t%d_%d.png" % [current_id(), tier, Time.get_ticks_msec()]))
		elif key == KEY_H:
			_label.visible = not _label.visible
	elif event is InputEventMouseButton:
		var mb := event as InputEventMouseButton
		if mb.button_index == MOUSE_BUTTON_LEFT:
			_dragging = mb.pressed
		elif mb.pressed and mb.button_index == MOUSE_BUTTON_WHEEL_UP and not _orbit.has("fixed"):
			_orbit.distance = maxf(0.5, float(_orbit.distance) * 0.9)
			_apply_orbit()
		elif mb.pressed and mb.button_index == MOUSE_BUTTON_WHEEL_DOWN and not _orbit.has("fixed"):
			_orbit.distance = float(_orbit.distance) * 1.1
			_apply_orbit()
	elif event is InputEventMouseMotion and _dragging and not _orbit.has("fixed"):
		var motion := event as InputEventMouseMotion
		_orbit.yaw = float(_orbit.yaw) - motion.relative.x * 0.3
		_orbit.pitch = clampf(float(_orbit.pitch) + motion.relative.y * 0.3, -80.0, 85.0)
		_apply_orbit()


func save_picture(file: String) -> bool:
	if DisplayServer.get_name() == "headless":
		return false
	DirAccess.make_dir_recursive_absolute(file.get_base_dir())
	var img := get_viewport().get_texture().get_image()
	_last_image = img
	if img == null or img.save_png(file) != OK:
		printerr("effects_gallery: could not write %s" % file)
		return false
	print("effects_gallery: wrote %s" % file)
	return true


# ---- scripted mode ----

func _run_capture() -> void:
	DirAccess.make_dir_recursive_absolute(_capture)
	var headless := DisplayServer.get_name() == "headless"
	if headless:
		print("effects_gallery: headless, the stations are stepped and no pictures are written")
	var total := 0
	var real := 0
	var pictures := 0
	for i in _selected():
		_index = i
		variant = _variant0
		var real_here := false
		var drew := false
		var drew_modern := false
		var asked_modern := false
		var failed_modern := false
		_last_image = null
		for t in _tiers:
			set_tier(int(t))
			real_here = real_here or _result.get("source", "") == "real"
			var moments: Array = _frames if not _frames.is_empty() else _result.get("moments", [30, 90])
			var n := 0
			for m in moments:
				while frame < int(m):
					await get_tree().process_frame
				n += 1
				_update_label()
				await get_tree().process_frame
				if save_picture(_capture.path_join("%s_t%d_%d.png" % [STATIONS[i][0], t, n])):
					pictures += 1
			if _last_image != null:
				var verdict: String = await _verdict(_last_image)
				asked_modern = asked_modern or t >= 2
				if verdict == "":
					drew = true
					drew_modern = drew_modern or t >= 2
				else:
					printerr("effects_gallery: WARNING %s tier %d: %s" % [STATIONS[i][0], t, verdict])
					failed_modern = failed_modern or t >= 2
		# What the modern effects draw is what the gallery is for: a source that shows at tier 0 only
		# but nothing at tier 2 and up is dropped too, when those tiers were asked.
		# One modern tier that shows nothing is enough: a source that draws at one and not another is not an example.
		if asked_modern:
			drew = drew_modern and not failed_modern
		if _last_image != null and not drew:
			_empty += 1
			var cand := candidate(STATIONS[i][3]) if STATIONS[i][3] != "" else {}
			printerr("effects_gallery: WARNING %s draws nothing at any tier asked (%s)%s" % [STATIONS[i][0], str(cand.get("resref", "synthetic")), "; dropped from the picks" if real_here and not cand.is_empty() else ""])
			if real_here and not cand.is_empty():
				pick.drop(STATIONS[i][3], str(cand.resref))
		total += 1
		real += 1 if real_here else 0
		print("effects_gallery: %s %s" % [STATIONS[i][0], "real" if real_here else "synthetic"])
	print("effects_gallery: %d pictures" % pictures)
	if _empty > 0:
		printerr("effects_gallery: WARNING %d station(s) drew nothing" % _empty)
	print("EFFECTS_GALLERY_OK stations=%d real=%d synthetic=%d" % [total, real, total - real])
	get_tree().quit(0)


# What is wrong with the picture just taken, or "" when it shows something: the stage and the
# rooms are hidden for two frames and the picture is compared with the bare backdrop, and the
# picture itself must not be one flat colour or black. An effect that draws nothing, or a camera
# that looks away from it, cannot pass as a success.
func _verdict(shot: Image) -> String:
	var w := shot.get_width()
	var h := shot.get_height()
	var sum := 0.0
	var sum2 := 0.0
	var n := 0
	for y in range(130, h, 3):
		for x in range(0, w, 3):
			var c := shot.get_pixel(x, y)
			var l := c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722
			sum += l
			sum2 += l * l
			n += 1
	var mean := sum / maxf(n, 1)
	var sd := sqrt(maxf(sum2 / maxf(n, 1) - mean * mean, 0.0))
	if mean < 0.025:
		return "the picture is black"
	if sd < 0.012:
		return "the picture is one flat colour"
	# Everything of the station goes, but what it marks `gallery_keep` (a slab behind a hologram).
	# A station can name what to hide instead (`probe`: the particles of a model, not the model).
	var hidden: Array = []
	var probe: Variant = _result.get("probe")
	if probe is Callable:
		for node in (probe as Callable).call():
			if is_instance_valid(node) and (node as Node3D).visible:
				(node as Node3D).visible = false
				hidden.append(node)
	else:
		for holder in [stage, rooms]:
			for child in holder.get_children():
				if child is Node3D and (child as Node3D).visible and not child.has_meta("gallery_keep"):
					(child as Node3D).visible = false
					hidden.append(child)
	await get_tree().process_frame
	await get_tree().process_frame
	var bare := get_viewport().get_texture().get_image()
	for child in hidden:
		if is_instance_valid(child):
			(child as Node3D).visible = true
	if bare == null or bare.get_size() != shot.get_size():
		return ""
	var changed := 0
	var seen := 0
	for y in range(130, h, 3):
		for x in range(0, w, 3):
			var a := shot.get_pixel(x, y)
			var b := bare.get_pixel(x, y)
			seen += 1
			if absf(a.r - b.r) + absf(a.g - b.g) + absf(a.b - b.b) > 0.06:
				changed += 1
	if float(changed) < 0.001 * float(seen):
		return "nothing of the stage shows (%d of %d samples differ from the bare backdrop)" % [changed, seen]
	return ""
