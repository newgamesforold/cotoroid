# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed screenshot for looking at the area lighting: loads
# scenes/module.tscn with the same user args as the module smoke (plus
# --lighting=, --lighting-fx=, ...), puts the camera by an entity and saves the
# viewport. Not a test (a headless run has no pixels); write the image
# outside the repository.
#   --out=<png>                  where to save (a Windows path, C:/...)
#   --at=creature|player|door|placeable|armoured[:N]   the Nth entity of that kind (default creature:0);
#                                armoured = a creature whose armour changes its body model or texture
#                                dangly = an entity with a swaying danglymesh in its model
#                                clickable = an entity the core offers a click now
#                                index:N = entity #N itself
#   --cam=dx,dy,dz               camera offset from the entity (default 2.5,1.8,3.5)
#   --far=<m> --fov=<deg>        camera far plane / vertical field of view (debug: bisect far-plane clipping)
#   --hud=off                    hide the HUD label
#   --hover=on                   put the hover on the target entity (the halo, if the core offers it a click)
#   --pick=on                    print what a click picks at the centre of the target's click box and 1.5 m above its feet
#   --wait=<frames>              frames before the shot (default 90)
#   --bench=<frames>             also time that many frames (vsync off): ms per frame, draw calls
#   --walk=<from>,<to>           hold W (the player walks forward) from frame <from> to frame <to> (sway)
#   --shots=<f1,f2,..>           save the image at each of these frames (name: <out minus .png>_<frame>.png), after --wait
#   --materials=on               one line per surface of the target's meshes: its material, how it blends and whether it writes depth
#   --doors=on                   no picture (runs headless): one line per door, and what a click on a door that offers nothing picks
extends Node

var _out := ""
var _kind := "creature"
var _nth := 0
var _offset := Vector3(2.5, 1.8, 3.5)
var _hud := true
var _hover := false
var _pick := false
var _wait := 90
var _bench := 0
var _far := 0.0
var _fov := 0.0
var _walk_from := -1
var _walk_to := -1
var _walking := false
var _shots: Array = []
var _target_index := -1
var _main: Node3D
var _frames := 0
const MAX_LOAD_FRAMES := 3600
var _load_frames := 0
var _target := Vector3.ZERO
var _captured := false


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--at="):
			var parts := arg.substr(5).split(":")
			_kind = parts[0]
			_nth = parts[1].to_int() if parts.size() > 1 else 0
		elif arg.begins_with("--cam="):
			var p := arg.substr(6).split_floats(",")
			if p.size() == 3:
				_offset = Vector3(p[0], p[1], p[2])
		elif arg.begins_with("--far="):
			_far = arg.substr(6).to_float()
		elif arg.begins_with("--fov="):
			_fov = arg.substr(6).to_float()
		elif arg == "--hud=off":
			_hud = false
		elif arg == "--hover=on":
			_hover = true
		elif arg == "--pick=on":
			_pick = true
		elif arg.begins_with("--wait="):
			_wait = arg.substr(7).to_int()
		elif arg.begins_with("--bench="):
			_bench = arg.substr(8).to_int()
		elif arg.begins_with("--walk="):
			var w := arg.substr(7).split(",")
			if w.size() == 2:
				_walk_from = w[0].to_int()
				_walk_to = w[1].to_int()
		elif arg.begins_with("--shots="):
			for part in arg.substr(8).split(","):
				_shots.append(part.to_int())
	if _bench > 0:
		DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
		Engine.max_fps = 0
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	process_priority = 1000


func _find_target() -> bool:
	var world: CotoroidWorld = _main.get_node("World")
	if _kind == "index":
		if _nth < 0 or _nth >= world.entity_count():
			return false
		_target = world.interpolated_position(_nth) + Vector3(0.0, 1.0, 0.0)
		_target_index = _nth
		return true
	var seen := 0
	for i in world.entity_count():
		if _matches(world, i) and not world.entity_is_staged(i):
			if seen == _nth:
				if _kind == "dangly":
					var names := []
					for mesh in _main._nodes[i].find_children("*", "MeshInstance3D", true, false):
						if mesh.is_in_group("cotoroid_dangly"):
							names.append("%s d=%.3f t=%.2f p=%.2f" % [mesh.name, mesh.get_meta("cotoroid_fx")["dangly"]["displacement"], mesh.get_meta("cotoroid_fx")["dangly"]["tightness"], mesh.get_meta("cotoroid_fx")["dangly"]["period"]])
					print("lighting_shot: dangly entity #%d kind=%s model=%s meshes=%s" % [i, world.entity_kind(i), world.entity_model(i), names])
				_target = world.interpolated_position(i) + Vector3(0.0, 1.0, 0.0)
				_target_index = i
				return true
			seen += 1
	return false


func _process(_delta: float) -> void:
	if _frames < 2 or not is_instance_valid(_main):
		return
	if _target_index >= 0:
		_target = (_main.get_node("World") as CotoroidWorld).interpolated_position(_target_index) + Vector3(0.0, 1.0, 0.0)
	var cam: Camera3D = _main.get_node("Camera3D")
	cam.global_position = _target + _offset
	cam.look_at(_target)
	if _far > 0.0:
		cam.far = _far
	if _fov > 0.0:
		cam.fov = _fov
	# The scene placed the hovered name through the camera before this moved it: place it again.
	if _main.has_method("_update_hover_name"):
		_main._update_hover_name()


func _physics_process(_delta: float) -> void:
	# A save start loads over several frames (the loading screen, then the models).
	if _frames == 1 and not _main.get("loaded") and _load_frames < MAX_LOAD_FRAMES:
		_load_frames += 1
		return
	_frames += 1
	if _frames == 2:
		if not _main.get("loaded"):
			printerr("lighting_shot: module did not load")
			get_tree().quit(3)
			return
		if not _find_target():
			printerr("lighting_shot: no %s #%d" % [_kind, _nth])
			get_tree().quit(4)
			return
		_main.get_node("HUD/Label").visible = _hud
		_main._presentation.draw_fade = false
		if OS.get_cmdline_user_args().has("--near=on"):
			_print_near()
			get_tree().quit(0)
			return
		if OS.get_cmdline_user_args().has("--placeables=on"):
			_print_placeables()
			get_tree().quit(0)
			return
		if OS.get_cmdline_user_args().has("--doors=on"):
			_print_doors()
			get_tree().quit(0)
			return
		if OS.get_cmdline_user_args().has("--approach=on"):
			print("lighting_shot: approach #%d: interact command %d" % [_target_index, (_main.get_node("World") as CotoroidWorld).interact(_target_index)])
	if OS.get_cmdline_user_args().has("--approach=on") and _frames % 15 == 0:
		_print_approach()
	if _walk_from >= 0:
		var want := _frames >= _walk_from and _frames < _walk_to
		if want != _walking:
			_walking = want
			(_main.get_node("World") as CotoroidWorld).input_action("move_forward", want)
	if _frames in _shots and _frames != _wait:
		await RenderingServer.frame_post_draw
		var shot := get_viewport().get_texture().get_image()
		shot.save_png(_out.trim_suffix(".png") + "_%03d.png" % _frames)
		if _main._item_notices != null:
			print("lighting_shot: frame %d item notices %s, waiting %d" % [_frames, _main._item_notices.lines(), _main._item_notices.waiting()])
		if _target_index >= 0:
			for mesh in _main._nodes[_target_index].find_children("*", "MeshInstance3D", true, false):
				if mesh.is_in_group("cotoroid_dangly"):
					print("lighting_shot: frame %d sway %s offset |%.4f| m" % [_frames, _main._dangly.sent_of(mesh), _main._dangly.offset_of(mesh).length()])
	if _frames >= _wait and not _captured:
		_captured = true
		_capture()


func _capture() -> void:
	if _hover and _target_index >= 0:
		_main.hover_entity(_target_index)
		var hovered_world := _main.get_node("World") as CotoroidWorld
		print("lighting_shot: hover on entity #%d, core offers a click: %s, open: %s" % [_target_index, hovered_world.is_affordance(_target_index), hovered_world.entity_open(_target_index)])
	await RenderingServer.frame_post_draw
	if _hover and _target_index >= 0:
		# An object with no visible mesh of its own lends its halo to room meshes: name them.
		var holder: Node3D = _main._nodes[_target_index]
		if holder.has_meta(_main.PICK_HALO.SHAPE_META):
			var names := []
			for mi in holder.get_meta(_main.PICK_HALO.SHAPE_META)["meshes"]:
				if is_instance_valid(mi):
					var box: AABB = mi.global_transform * mi.get_aabb()
					var surfaces := []
					for s in mi.get_surface_override_material_count():
						var m: Material = mi.get_active_material(s)
						var how := "none"
						if m is BaseMaterial3D:
							how = "base transparency %d" % (m as BaseMaterial3D).transparency
						elif m is ShaderMaterial and (m as ShaderMaterial).shader != null:
							var code := (m as ShaderMaterial).shader.code
							how = "shader blend %s cut %s add %s" % [code.contains("#define ALPHA_BLEND"), code.contains("#define ALPHA_SCISSOR"), code.contains("blend_add")]
						surfaces.append("%s mask %s" % [how, _main.PICK_HALO.see_through_texture(m) != null])
					names.append("%s size %.2f,%.2f,%.2f %s" % [mi.name, box.size.x, box.size.y, box.size.z, surfaces])
			print("lighting_shot: shape %s, adopted %d meshes: %s, anchor %s" % [holder.get_meta(_main.PICK_HALO.SHAPE_META)["kind"], names.size(), names, holder.get_meta(_main.PICK_HALO.SHAPE_META)["anchor"]])
			print("lighting_shot: name anchor %s, holder at %s, click box %s" % [_main._hover_anchor(_target_index), holder.global_position, _main._click_box(_target_index, holder)])
	if _bench > 0:
		var started := Time.get_ticks_usec()
		var calls := 0
		var rid := get_viewport().get_viewport_rid()
		RenderingServer.viewport_set_measure_render_time(rid, true)
		var gpu := 0.0
		var cpu := 0.0
		for i in _bench:
			await get_tree().process_frame
			gpu += RenderingServer.viewport_get_measured_render_time_gpu(rid)
			cpu += RenderingServer.viewport_get_measured_render_time_cpu(rid)
			calls = maxi(calls, int(RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME)))
		print("lighting_shot: bench %d frames, %.2f ms per frame, render gpu %.2f ms cpu %.2f ms, draw calls %d" % [_bench, float(Time.get_ticks_usec() - started) / 1000.0 / _bench, gpu / _bench, cpu / _bench, calls])
	await RenderingServer.frame_post_draw
	var image := get_viewport().get_texture().get_image()
	var err := image.save_png(_out)
	if _pick and _target_index >= 0:
		_print_picks()
	if OS.get_cmdline_user_args().has("--materials=on") and _target_index >= 0:
		_print_materials()
	print("lighting_shot: %s" % _main.lighting.text())
	print("lighting_shot: %s" % _main.lighting.surfaces_text())
	print("lighting_shot: %s" % _main._bodies.text())
	print("lighting_shot: %s" % _main._dangly.text())
	print("lighting_shot: %s" % _main.MESH_FX.text())
	var tracked := 0
	var glowing := 0
	var fading := 0
	var lights := 0
	for entry in _main._emitter_roots:
		var bound: Variant = entry["root"].get_meta("cotoroid_mesh_fx_bound") if is_instance_valid(entry["root"]) and entry["root"].has_meta("cotoroid_mesh_fx_bound") else null
		if bound == null:
			continue
		lights += bound["lights"].size()
		for m in bound["meshes"]:
			tracked += 1
			var state: Dictionary = m["mi"].get_meta("cotoroid_fx_state", {})
			if state.get("glow", Vector4.ZERO).w > 0.5:
				glowing += 1
			if state.get("blended", false):
				fading += 1
	print("lighting_shot: bound track roots: meshes %d (glowing now %d, fading now %d), lights %d" % [tracked, glowing, fading, lights])
	print("lighting_shot: world asks for: %s" % _body_counts(_main.get_node("World")))
	print("lighting_shot: size=%s err=%d out=%s" % [image.get_size(), err, _out])
	get_tree().quit(0 if err == OK and not _out.is_empty() else 1)


# Whether entity `i` is of the wanted kind ("armoured": a creature whose armour
# changes its body, whichever the --bodies setting shows).
func _matches(world: Object, i: int) -> bool:
	if _kind == "armoured":
		return world.entity_kind(i) == "creature" and _body_changed(world, i)
	if _kind == "dangly":
		var node: Node = _main._nodes[i] if i < _main._nodes.size() else null
		if node == null:
			return false
		for mesh in node.find_children("*", "MeshInstance3D", true, false):
			if mesh.is_in_group("cotoroid_dangly"):
				return true
		return false
	if _kind == "clickable":
		return world.is_affordance(i)
	return world.entity_kind(i) == _kind


func _body_changed(world: Object, i: int) -> bool:
	if not world.has_method("entity_body_model"):
		return false
	var model: String = world.entity_body_model(i)
	return (model != "" and model != world.entity_model(i)) or world.entity_body_texture(i) != ""


# Counts of the creatures whose armour changes the body (what the core asks for).
func _body_counts(world: Object) -> String:
	if not world.has_method("entity_body_model"):
		return "the world has no body queries"
	var creatures := 0
	var models := 0
	var textures := 0
	var either := 0
	var distinct_models := {}
	var distinct_textures := {}
	for i in world.entity_count():
		if world.entity_kind(i) != "creature" and world.entity_kind(i) != "player":
			continue
		creatures += 1
		var model: String = world.entity_body_model(i)
		var texture: String = world.entity_body_texture(i)
		var m: bool = model != "" and model != world.entity_model(i)
		var t: bool = texture != ""
		models += int(m)
		textures += int(t)
		either += int(m or t)
		if m:
			distinct_models[model] = true
		if t:
			distinct_textures[texture] = true
	return "creatures %d, body model changed %d (%d distinct), body texture %d (%d distinct), either %d" % [creatures, models, distinct_models.size(), textures, distinct_textures.size(), either]


# What a click picks at the centre of the target's click box and 1.5 m above its feet
# (a body lying on the floor is clicked on the floor, not where it stood).
# --doors=on: one line per door (no picture, so it also runs headless): where it is, what the
# core offers and what a halo would land on. The camera does not move for it.
func _print_doors() -> void:
	var world := _main.get_node("World") as CotoroidWorld
	for i in world.entity_count():
		if world.entity_kind(i) != "door":
			continue
		var holder: Node3D = _main._nodes[i]
		var box: AABB = _main.PICK_HALO.posed_box(holder)
		var meshes: Array = _main.PICK_HALO.surface_meshes(holder)
		print("lighting_shot: door #%d at %s yaw %.1f open=%s click=%s staged=%s model=%s meshes=%d box=%s" % [i, holder.global_position, rad_to_deg(holder.global_rotation.y), world.entity_open(i), world.is_affordance(i), world.entity_is_staged(i), world.entity_model(i), meshes.size(), box])
		if world.is_affordance(i) or world.entity_open(i):
			continue
		# A door that offers nothing: what does a click on its middle reach, from either side?
		var cam: Camera3D = _main.get_node("Camera3D")
		var middle: Vector3 = holder.global_transform * box.get_center()
		var along := holder.global_transform.basis.z.normalized()
		for metres: float in [-13.0, -5.0, 5.0, 13.0]:
			cam.global_position = middle + along * metres
			cam.look_at(middle)
			print("lighting_shot:   from %.0f m along its axis a click on it picks #%d" % [metres, _main.pick_entity(cam.unproject_position(middle))])


# --approach=on: the leader is sent to the target (a click on it, at frame 2); every 15 frames,
# the module, the leader's ground distance to the target and the area-transition panel (which
# door it names and the length of its text: no game text is printed).
func _print_approach() -> void:
	var world := _main.get_node("World") as CotoroidWorld
	var leader: int = world.leader_index()
	var panel = _main.get("_transition_panel")
	var d := -1.0
	if leader >= 0 and _target_index < world.entity_count():
		var a: Vector3 = world.interpolated_position(leader)
		var b: Vector3 = world.interpolated_position(_target_index)
		d = Vector2(a.x - b.x, a.z - b.z).length()
	print("lighting_shot: frame %d module %s leader %.1f m from #%d panel %s door #%d text %d chars" % [_frames, world.module_name(), d, _target_index, panel != null and panel.shown(), panel.door if panel != null else -1, panel.text().length() if panel != null else 0])
	# The nearest named trigger exit at any distance (ADR-0023 amendment 10): the panel names it within 5 m.
	var exit: Dictionary = world.trigger_exit_near(100000.0)
	if not exit.is_empty():
		print("lighting_shot:   nearest trigger exit #%d at %.1f m, text %d chars" % [int(exit["index"]), float(exit["distance"]), String(exit["text"]).length()])


func _print_picks() -> void:
	var holder: Node3D = _main._nodes[_target_index]
	var box: AABB = _main.PICK_HALO.posed_box(holder)
	var cam: Camera3D = _main.get_node("Camera3D")
	var points := {
		"box centre": holder.global_transform * box.get_center(),
		"1.5 m up": holder.global_position + Vector3(0.0, 1.5, 0.0),
	}
	var parts: Array = _main._click_parts(_target_index, holder)
	if box.size.x <= 0.0:
		for k in parts.size():
			points["adopted part %d" % k] = holder.global_transform * (parts[k] as AABB).get_center()
	print("lighting_shot: target #%d box %s (top %.2f m above its feet)" % [_target_index, box, box.end.y])
	for label in points:
		var p: Vector3 = points[label]
		var screen := cam.unproject_position(p)
		print("lighting_shot: pick at %s %s -> #%d" % [label, screen, _main.pick_entity(screen)])


# --materials=on: how each surface of the target's meshes is drawn (the kind of material, its
# blending, whether it writes depth, the texture's name), and the overlay the mesh carries.
func _print_materials() -> void:
	for found in _main._nodes[_target_index].find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi.mesh == null:
			continue
		print("lighting_shot: mesh %s visible=%s skinned=%s box=%s overlay=%s override=%s" % [mi.name, mi.is_visible_in_tree(), mi.skin != null, mi.global_transform * mi.get_aabb(), mi.material_overlay, mi.material_override])
		for s in mi.mesh.get_surface_count():
			var material := mi.get_active_material(s)
			var std := material as BaseMaterial3D
			var sm := material as ShaderMaterial
			if std != null:
				print("lighting_shot:   surface %d standard transparency=%d depth_draw=%d blend=%d cull=%d texture=%s" % [s, std.transparency, std.depth_draw_mode, std.blend_mode, std.cull_mode, std.albedo_texture.resource_name if std.albedo_texture != null else ""])
			elif sm != null and sm.shader != null:
				var modes := ""
				for line in sm.shader.code.split("\n"):
					if line.begins_with("#define "):
						modes += line.substr(8) + " "
					elif line.begins_with("render_mode"):
						modes += line
						break
				print("lighting_shot:   surface %d shader %s vertex=%s" % [s, modes, sm.shader.code.contains("void vertex")])
			else:
				print("lighting_shot:   surface %d %s" % [s, material])
	var world := _main.get_node("World") as CotoroidWorld
	print("lighting_shot: leader at %s" % world.interpolated_position(world.leader_index()))
	for row in world.detected_traps():
		print("lighting_shot: trap #%d at %s laid=%s" % [int(row.get("entity_index", -1)), row.get("center"), row.get("laid", false)])


# --placeables=on: no picture (runs headless). One line per placeable the core offers a click:
# its name, where it stands, its model, how many meshes it shows, its click box (holder space;
# size zero: the fallback sphere) and the room meshes its halo would adopt.
func _print_placeables() -> void:
	var world := _main.get_node("World") as CotoroidWorld
	for i in world.entity_count():
		if world.entity_kind(i) != "placeable" or not world.is_affordance(i):
			continue
		var holder: Node3D = _main._nodes[i]
		var box: AABB = _main.PICK_HALO.posed_box(holder)
		var meshes: Array = _main.PICK_HALO.surface_meshes(holder)
		var all := holder.find_children("*", "MeshInstance3D", true, false)
		print("lighting_shot: placeable #%d at %s model=%s meshes=%d (all %d) box=%s click box=%s pickable=%s" % [i, holder.global_position, world.entity_model(i), meshes.size(), all.size(), box, _main._click_box(i, holder), _main.pickable(i)])


# --near=on: no picture (runs headless). Every entity within 4 m of the target on the ground
# plane: kind, model, click, meshes, and the room meshes within 3 m with their sizes.
func _print_near() -> void:
	var world := _main.get_node("World") as CotoroidWorld
	var at: Vector3 = (_main._nodes[_target_index] as Node3D).global_position
	for i in world.entity_count():
		var holder: Node3D = _main._nodes[i]
		if holder == null or i == _target_index:
			continue
		var d := Vector2(holder.global_position.x - at.x, holder.global_position.z - at.z).length()
		if d <= 4.0:
			print("lighting_shot: near #%d %s %.2f m model=%s click=%s alive=%s pickable=%s meshes=%d" % [i, world.entity_kind(i), d, world.entity_model(i), world.is_affordance(i), world.entity_alive(i), _main.pickable(i), _main.PICK_HALO.surface_meshes(holder).size()])
	for node in _main.get_node("Rooms").find_children("*", "MeshInstance3D", true, false):
		var mi := node as MeshInstance3D
		if mi == null or mi.mesh == null or not mi.is_visible_in_tree():
			continue
		var box := mi.global_transform * mi.get_aabb()
		var c := box.get_center()
		var d := Vector2(c.x - at.x, c.z - at.z).length()
		if d <= 3.0:
			print("lighting_shot: room mesh %s centre %.2f m size %.2f,%.2f,%.2f" % [mi.name, d, box.size.x, box.size.y, box.size.z])
