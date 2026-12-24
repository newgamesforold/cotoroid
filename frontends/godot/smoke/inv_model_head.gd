# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the shared preview pieces character creation takes from the inventory screen
# (piece d0 of the character-creation design), on synthetic models written
# to user:// in code; no game content:
# * creature_model.gd: a body with no entity (model, texture, head at `headhook`, a held item),
#   the fallback model, the missing model;
# * inv_model_view.gd: the head framing (the camera aims at the head box, every corner of it is in
#   view, the wheel runs from a face view out to the full body with no stop in between), the
#   body framing as the inventory has it (0.8 to 1.8), the lighting presets, and turning by Q/E,
#   the arrow keys (only with focus, only when enabled) and the right stick; the floor ring that is
#   fitted to a narrow view (the party cards) is whole in it, and is left alone when not asked for;
# * party_panel.gd: every card of a companion not in the area gets its figure, one with no model keeps
#   its portrait. With a renderer the files are read on worker threads: a screen closed meanwhile
#   leaves nothing behind, and the next one has its figures.
# One `inv_model_head: name=pass|FAIL` line per check, `INV_MODEL_HEAD_SMOKE_OK` when all hold.
#   --real  also builds the first party member's body from the cache of a content profile
#           (`--profile=k1-patched --load=<save>` like smoke/inventory_preview.gd) and checks its head
#           framing; `--shots=<prefix>` saves <prefix>-body.png and <prefix>-head.png then.
#   godot --headless --path frontends/godot res://smoke/inv_model_head.tscn
extends Node

const VIEW := preload("res://scripts/inv_model_view.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const ARMOUR_BODIES := preload("res://scripts/armour_bodies.gd")

const DIR := "user://inv_model_head"

var _failed := 0
var _shots := ""


# The calls creature_model.gd makes of a world.
class FakeWorld:
	extends RefCounted
	var dir := ""

	func model_path(resref: String) -> String:
		var path := "%s/models/%s.glb" % [dir, resref]
		return path if FileAccess.file_exists(path) else ""


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--shots="):
			_shots = arg.substr(8)
	_run.call_deferred()


func _check(check_name: String, ok: bool) -> void:
	print("inv_model_head: %s=%s" % [check_name, "pass" if ok else "FAIL"])
	if not ok:
		_failed += 1
		printerr("inv_model_head FAIL: %s" % check_name)


func _settle(frames := 3) -> void:
	for _i in frames:
		await get_tree().process_frame


# ---- synthetic models ----

func _png(resref: String, color: Color) -> void:
	var image := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.save_png("%s/textures/%s.png" % [DIR, resref])


func _box(node_name: String, box_size: Vector3, at: Vector3, color: Color) -> MeshInstance3D:
	var mi := MeshInstance3D.new()
	mi.name = node_name
	var mesh := BoxMesh.new()
	mesh.size = box_size
	mi.mesh = mesh
	mi.position = at
	var image := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	image.fill(color)
	var mat := StandardMaterial3D.new()
	mat.albedo_texture = ImageTexture.create_from_image(image)
	mi.material_override = mat
	return mi


func _write_glb(root: Node3D, resref: String) -> void:
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	doc.append_from_scene(root, state)
	doc.write_to_filesystem(state, "%s/models/%s.glb" % [DIR, resref])
	root.free()


# A body 1.2 m tall with a `headhook` at its neck and a `rhand` hook, a head of about 0.26 m.
func _write_models() -> void:
	DirAccess.make_dir_recursive_absolute(DIR + "/models")
	DirAccess.make_dir_recursive_absolute(DIR + "/textures")
	var body := Node3D.new()
	body.name = "synbody"
	body.add_child(_box("torso", Vector3(0.5, 1.2, 0.3), Vector3(0.0, 0.6, 0.0), Color(1, 0, 0, 1)))
	var hook := Node3D.new()
	hook.name = "headhook"
	hook.position = Vector3(0.0, 1.3, 0.0)
	body.add_child(hook)
	var hand := Node3D.new()
	hand.name = "rhand"
	hand.position = Vector3(0.4, 0.8, 0.0)
	body.add_child(hand)
	_write_glb(body, "synbody")
	var other := Node3D.new()
	other.name = "synbody2"
	other.add_child(_box("torso", Vector3(0.4, 1.0, 0.3), Vector3(0.0, 0.5, 0.0), Color(0, 0, 1, 1)))
	_write_glb(other, "synfallback")
	var head := Node3D.new()
	head.name = "synhead"
	head.add_child(_box("headmesh", Vector3(0.2, 0.26, 0.22), Vector3(0.0, 0.13, 0.0), Color(1, 1, 0, 1)))
	_write_glb(head, "synhead")
	_png("syntex02", Color(0, 1, 0, 1))


# A skinned mesh stored at the floor, whose skin puts it on a neck bone at 1.5 m: its box is where it
# is drawn. One without a skin keeps the place of its node.
func _check_skinned_box() -> void:
	var holder := Node3D.new()
	holder.position = Vector3(2.0, 0.0, 0.0)
	add_child(holder)
	var skeleton := Skeleton3D.new()
	skeleton.add_bone("neck")
	skeleton.set_bone_rest(0, Transform3D(Basis.IDENTITY, Vector3(0.0, 1.5, 0.0)))
	holder.add_child(skeleton)
	var mi := _box("skinned", Vector3(0.2, 0.3, 0.2), Vector3.ZERO, Color.WHITE)
	skeleton.add_child(mi)
	var skin := Skin.new()
	skin.add_named_bind("neck", Transform3D(Basis.IDENTITY, Vector3(0.0, 0.1, 0.0)))
	mi.skin = skin
	mi.skeleton = NodePath("..")
	await _settle(1)
	_check("skinned_box_where_drawn", VIEW.mesh_box(mi).get_center().is_equal_approx(Vector3(2.0, 1.6, 0.0)))
	mi.skin = null
	mi.position = Vector3(0.0, 0.4, 0.0)
	_check("plain_box_at_its_node", VIEW.mesh_box(mi).get_center().is_equal_approx(Vector3(2.0, 0.4, 0.0)))
	holder.queue_free()


func _surface_colour(root: Node, mesh_name: String) -> Color:
	for found in root.find_children(mesh_name, "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		for s in mi.mesh.get_surface_count():
			var mat := mi.get_active_material(s)
			if mat is StandardMaterial3D and (mat as StandardMaterial3D).albedo_texture != null:
				return (mat as StandardMaterial3D).albedo_texture.get_image().get_pixel(0, 0)
	return Color(0, 0, 0, 0)


func _run() -> void:
	await _check_skinned_box()
	_write_models()
	var world := FakeWorld.new()
	world.dir = ProjectSettings.globalize_path(DIR)
	var cm := CREATURE_MODEL.new()
	cm.setup(world)

	# --- a body with no entity ---
	var body: Node3D = cm.build_body("synbody", "syntex02", "synhead", "", {"right": "synhead"})
	_check("body_built", body != null)
	_check("body_has_headhook", ARMOUR_BODIES.find_ci(body, "headhook") != null)
	_check("head_attached_at_headhook", ARMOUR_BODIES.head_on(body) != null)
	_check("head_stats", int(cm.head_stats["wanted"]) == 1 and int(cm.head_stats["attached"]) == 1)
	var rhand := ARMOUR_BODIES.find_ci(body, "rhand")
	_check("held_item_on_rhand", rhand != null and rhand.get_child_count() >= 1)
	_check("texture_applied_to_body", _surface_colour(body, "torso").is_equal_approx(Color(0, 1, 0, 1)))
	_check("texture_not_on_head", _surface_colour(ARMOUR_BODIES.head_on(body), "headmesh").is_equal_approx(Color(1, 1, 0, 1)))
	var plain: Node3D = cm.build_body("synbody")
	_check("no_texture_keeps_the_models_own", _surface_colour(plain, "torso").is_equal_approx(Color(1, 0, 0, 1)))
	_check("no_head_without_a_head_model", plain != null and ARMOUR_BODIES.head_on(plain) == null)
	plain.free()
	var fallback: Node3D = cm.build_body("synmissing", "", "", "synfallback")
	_check("fallback_model_used", fallback != null and _surface_colour(fallback, "torso").is_equal_approx(Color(0, 0, 1, 1)))
	fallback.free()
	_check("missing_model_is_null", cm.build_body("synmissing") == null and cm.build_body("") == null)
	var two: Node3D = cm.build_body("synbody")
	_check("two_bodies_are_separate_copies", two != null and two != body)
	two.free()

	# --- the view ---
	var holder := Control.new()
	holder.size = Vector2(480, 720)
	add_child(holder)
	var view := VIEW.new()
	view.size = Vector2(480, 720)
	holder.add_child(view)
	view.set_active(true)
	await _settle()
	var shown := view.set_subject("syn", func() -> Node3D: return body)
	await _settle()
	_check("view_shows_the_body", shown and view.has_model())
	await _check_view(view, "synthetic")
	await _check_lighting(view)
	await _check_turning(view)
	await _check_built_out_of_tree(cm, holder, view.frame_state()["focus"])
	await _check_ring(cm, holder)
	await _check_party_cards()
	await _check_body_height_and_margins(cm, holder)
	_check_stunt_tracks()

	view.queue_free()
	holder.queue_free()
	await _settle(2)
	if "--real" in OS.get_cmdline_user_args():
		await _real()

	cm.free_templates()
	if _failed == 0:
		print("INV_MODEL_HEAD_SMOKE_OK")
	get_tree().quit(1 if _failed > 0 else 0)


# ---- framing ----

# Are the eight corners of `box` (model space) in the camera's view?
func _box_in_view(view: Node, box: AABB) -> bool:
	var cam: Camera3D = view._cam
	for i in 8:
		var local := box.get_endpoint(i)
		if not cam.is_position_in_frustum(view._model.to_global(local)):
			return false
	return true


func _check_view(view: Node, label: String) -> void:
	var state: Dictionary = view.frame_state()
	_check("%s: body framing by default" % label, view.framing() == "body" and state["framing"] == "body")
	_check("%s: body zoom limits are the inventory's" % label, is_equal_approx(state["zoom_min"], 0.8) and is_equal_approx(state["zoom_max"], 1.8))
	var body_distance: float = state["distance"]
	var head_box: AABB = view.head_bounds()
	_check("%s: the head box is found" % label, head_box.size.y > 0.1 and head_box.size.y < 0.8)
	_check("%s: the body framing keeps the whole body in view" % label, _box_in_view(view, AABB(Vector3(-0.2, 0.0, -0.15), Vector3(0.4, 1.4, 0.3))))

	view.set_framing("head")
	await _settle(1)
	state = view.frame_state()
	var aim_world: Vector3 = state["target"]
	_check("%s: head framing" % label, view.framing() == "head" and state["framing"] == "head")
	_check("%s: the camera aims at the head box" % label, aim_world.distance_to(view._model.to_global(head_box.get_center())) < 0.01)
	_check("%s: the camera is closer than the body framing" % label, float(state["distance"]) < body_distance * 0.6)
	_check("%s: every corner of the head box is in view" % label, _box_in_view(view, head_box))
	_check("%s: the head fills the view (a fit, not a speck)" % label, _head_screen_height(view, head_box) > 0.45)
	_check("%s: the head zoom runs below 1 to a full-body view" % label, float(state["zoom_min"]) < 0.6 and is_equal_approx(state["zoom_max"], 1.8))

	# The wheel: all the way out is the body's distance and aim, all the way in a face view, and
	# every step in between moves the camera a little (no stop).
	var last := float(state["distance"])
	var monotone := true
	var steps := 0
	for _i in 60:
		_wheel(view, MOUSE_BUTTON_WHEEL_DOWN)
		var d := float(view.frame_state()["distance"])
		monotone = monotone and d >= last - 0.0001
		if d > last + 0.0001:
			steps += 1
		last = d
	state = view.frame_state()
	_check("%s: wheel out reaches the full-body view" % label, absf(float(state["distance"]) - body_distance) < body_distance * 0.02)
	_check("%s: wheel out is smooth" % label, monotone and steps > 10)
	var out_target: Vector3 = state["target"]
	_check("%s: at full body the aim is the body's middle" % label, out_target.y > 0.4 and out_target.y < 1.1)
	for _i in 120:
		_wheel(view, MOUSE_BUTTON_WHEEL_UP)
	state = view.frame_state()
	_check("%s: wheel in stops at the face view" % label, is_equal_approx(state["zoom"], state["zoom_max"]))
	_check("%s: the face view is nearer than the head fit" % label, float(state["distance"]) < float(view._head_distance()))
	_check("%s: the face stays in view at the closest" % label, _box_in_view(view, AABB(head_box.get_center() - Vector3(0.04, 0.05, 0.04), Vector3(0.08, 0.1, 0.08))))
	_check("%s: a switch resets the zoom" % label, _reset_zoom(view))

	view.set_framing("body")
	await _settle(1)
	state = view.frame_state()
	_check("%s: back to the body framing at its distance" % label, absf(float(state["distance"]) - body_distance) < 0.001 and is_equal_approx(state["zoom"], 1.0))
	for _i in 60:
		_wheel(view, MOUSE_BUTTON_WHEEL_UP)
	_check("%s: body zoom in stops at 1.8" % label, is_equal_approx(view.frame_state()["zoom"], 1.8))
	for _i in 120:
		_wheel(view, MOUSE_BUTTON_WHEEL_DOWN)
	_check("%s: body zoom out stops at 0.8" % label, is_equal_approx(view.frame_state()["zoom"], 0.8))
	view.set_framing("body")
	view._zoom = 1.0
	view._frame()


# A screen can build its model before its pane is in the tree (the level-up wizard does): the
# view measures it once it enters, so the framing matches a view built in the tree (the head was
# measured at the floor and cut off).
func _check_built_out_of_tree(cm: RefCounted, holder: Control, in_tree_focus: AABB) -> void:
	var late := VIEW.new()
	late.size = Vector2(480, 720)
	late.set_active(true)
	var late_body: Node3D = cm.build_body("synbody", "syntex02", "synhead")
	late.set_subject("late", func() -> Node3D: return late_body)
	holder.add_child(late)
	await _settle()
	var focus: AABB = late.frame_state()["focus"]
	_check("out of tree: the head is measured at the hook", late.head_bounds().position.y > 1.0)
	_check("out of tree: the framing matches one built in the tree", absf(focus.size.y - in_tree_focus.size.y) < 0.001)
	late.queue_free()


# The floor ring of a card (`set_floor_fit`): whole in a narrow view, no smaller than it must be, and
# never bigger than the size set.
func _check_ring(cm: RefCounted, holder: Control) -> void:
	var card := VIEW.new()
	card.size = Vector2(210, 330)
	holder.add_child(card)
	card.set_active(true)
	var body: Node3D = cm.build_body("synbody", "syntex02", "synhead")
	card.set_subject("card", func() -> Node3D: return body)
	await _settle()
	_check("ring: the usual size when not fitted", is_equal_approx(card.floor_size(), VIEW.FLOOR_SIZE) and not _ring_in_view(card, 1.0))
	card.set_floor_fit(true)
	_check("ring: a fitted one is whole in the view", card.floor_size() < VIEW.FLOOR_SIZE and _ring_in_view(card, 1.0))
	_check("ring: a fitted one takes the room there is", not _ring_in_view(card, 1.12))
	card.size = Vector2(90, 330)
	await _settle()
	_check("ring: fitted again when the view changes", _ring_in_view(card, 1.0) and not _ring_in_view(card, 1.12))
	card.set_floor_size(0.2)
	_check("ring: never bigger than the size set", is_equal_approx(card.floor_size(), 0.2))
	card.queue_free()


# Is a circle `grown` times the drawn ring's outer edge whole in the camera's view?
func _ring_in_view(view: Node, grown: float) -> bool:
	var cam: Camera3D = view._cam
	var reach: float = view.floor_size() * VIEW.RING_REACH * grown
	for i in 72:
		var at := Vector3(reach, 0.0, 0.0).rotated(Vector3.UP, TAU * i / 72.0)
		if not cam.is_position_in_frustum(at):
			return false
	return true


# The party selection screen of a world with three companions made from the synthetic models (two of
# them share theirs) and one whose model has no file.
class PartyWorld:
	extends FakeWorld
	var open := true
	var serial := 1

	func has_module() -> bool:
		return true

	func party_screen_open() -> bool:
		return open

	func party_screen_serial() -> int:
		return serial

	func party_screen_max_picks() -> int:
		return 2

	func party_screen_slots() -> Array:
		var out := []
		for t in ["one", "two", "none", "three"]:
			out.append({"npc": out.size(), "template": t, "name": t, "portrait": "", "forced": false,
					"selectable": true, "chosen": false, "entity": -1})
		return out

	func template_body(template: String) -> Dictionary:
		var known := template != "none"
		return {"ok": true, "model": "synbody" if known else "synmissing", "texture": "", "fallback_model": "",
				"head": "synhead" if template == "one" or template == "two" else ""}


func _check_party_cards() -> void:
	var party := PartyWorld.new()
	party.dir = DIR
	var panel: CanvasLayer = load("res://scripts/party_panel.gd").new()
	panel.setup(party)
	add_child(panel)
	await _settle(1)
	var threads: bool = panel._parse_ahead
	_check("party: worker threads only with a renderer", threads == (DisplayServer.get_name() != "headless"))
	if threads:
		# Closed while the files are being read.
		for _i in 3:
			await get_tree().process_frame
		party.open = false
		await _until(func() -> bool: return panel._parses.is_empty())
		_check("party: closed meanwhile, nothing is left", panel._parses.is_empty() and CREATURE_MODEL.prefetched.is_empty())
		party.open = true
		party.serial += 1
		await _settle(2)
	await _until(func() -> bool: return panel._model_queue.is_empty() and panel._parses.is_empty())
	var shown := []
	var whole := true
	for card in panel._boxes:
		shown.append(card.has_model())
		if card.has_model():
			whole = whole and _ring_in_view(card.view, 1.0)
	_check("party: every card with a model has its figure", shown == [true, true, false, true])
	_check("party: the rings are whole", whole)
	_check("party: every file read is used", CREATURE_MODEL.prefetched.is_empty())
	panel.queue_free()
	await _settle(2)


# Frames until `done`, 10 seconds at most.
func _until(done: Callable) -> void:
	var t0 := Time.get_ticks_msec()
	while not done.call() and Time.get_ticks_msec() - t0 < 10000:
		await get_tree().process_frame


# The view's pixel row of the point `y` metres up the figure's axis.
func _row(view: Node, y: float) -> float:
	return view._cam.unproject_position(view._pivot.to_global(Vector3(0.0, y, 0.0))).y


# A body whose own box ends below its head (the large male body) is framed to the head's top, and
# with margins the figure stands between them, whatever the view's shape.
func _check_body_height_and_margins(cm: RefCounted, holder: Control) -> void:
	var view := VIEW.new()
	view.size = Vector2(480, 720)
	holder.add_child(view)
	view.set_active(true)
	# No head model, only the hook at 1.3 m: the head is the cube there, above the 1.2 m torso box.
	var short_box: Node3D = cm.build_body("synbody")
	view.set_subject("short", func() -> Node3D: return short_box)
	await _settle()
	var head_top: float = view.head_bounds().end.y
	_check("short box: the head is above the body's box", head_top > 1.3)
	_check("short box: the framing reaches the head's top", float(view.frame_state()["focus"].end.y) >= head_top)
	_check("short box: the head's top is in view", _row(view, head_top) > 0.0)
	for shape in [Vector2(739, 855), Vector2(463, 855), Vector2(488, 569), Vector2(300, 900)]:
		view.size = shape
		var top := roundf(shape.y * 0.14)
		var bottom := roundf(shape.y * 0.04)
		view.set_margins(top, bottom)
		await _settle(1)
		var label := "margins %dx%d" % [int(shape.x), int(shape.y)]
		_check("%s: the head is below the top text" % label, _row(view, head_top) > top)
		_check("%s: the feet are above the bottom text" % label, _row(view, 0.0) < shape.y - bottom)
	view.size = Vector2(739, 855)
	await _settle(1)
	_check("margins: the figure fills the space between them", _row(view, 0.0) - _row(view, head_top) > (855.0 * 0.82) * 0.85)
	view.queue_free()


# A stunt clip keys bones the actor's model may lack: those tracks are dropped and the rest kept;
# setting the loop mode it already has does not mark the clip changed (which made the mixer
# rebuild its caches every frame).
func _check_stunt_tracks() -> void:
	var root := Node3D.new()
	var skel := Skeleton3D.new()
	skel.name = "Skeleton3D"
	skel.add_bone("neck_g")
	root.add_child(skel)
	var hook := Node3D.new()
	hook.name = "headhook"
	root.add_child(hook)
	var anim := Animation.new()
	for path in ["Skeleton3D:neck_g", "Skeleton3D:lthumbb_g", "headhook", "rootdummy/Skeleton3D:neck_g"]:
		var t := anim.add_track(Animation.TYPE_ROTATION_3D)
		anim.track_set_path(t, NodePath(path))
	var dropped: int = CREATURE_MODEL.drop_unresolved_tracks(anim, root)
	var kept: Array[String] = []
	for t in anim.get_track_count():
		kept.append(String(anim.track_get_path(t)))
	_check("stunt: unresolved tracks dropped", dropped == 2 and kept == ["Skeleton3D:neck_g", "headhook"])
	root.free()
	var changes := [0]
	anim.changed.connect(func() -> void: changes[0] += 1)
	CREATURE_MODEL.set_looping(anim, true)
	CREATURE_MODEL.set_looping(anim, true)
	CREATURE_MODEL.set_looping(anim, true)
	_check("stunt: an unchanged loop mode is not a change", changes[0] == 1 and anim.loop_mode == Animation.LOOP_LINEAR)


func _reset_zoom(view: Node) -> bool:
	view.set_framing("body")
	view.set_framing("head")
	return is_equal_approx(view.frame_state()["zoom"], 1.0)


# The share of the view's height the head box takes when seen from the camera.
func _head_screen_height(view: Node, box: AABB) -> float:
	var cam: Camera3D = view._cam
	var vp: SubViewport = view._vp
	var low := 1.0e9
	var high := -1.0e9
	for i in 8:
		var p := cam.unproject_position(view._model.to_global(box.get_endpoint(i)))
		low = minf(low, p.y)
		high = maxf(high, p.y)
	return (high - low) / maxf(float(vp.size.y), 1.0)


func _wheel(view: Node, button: int) -> void:
	var ev := InputEventMouseButton.new()
	ev.button_index = button
	ev.pressed = true
	view._on_input(ev)


# ---- lighting ----

func _check_lighting(view: Node) -> void:
	var key: DirectionalLight3D = view._key_light
	var rim: DirectionalLight3D = view._rim_light
	var env: Environment = view._env
	var stage_key := key.light_color
	var stage_energy := key.light_energy
	var stage_rim := rim.light_energy
	_check("lighting: stage by default", view.lighting_name() == "stage" and is_equal_approx(stage_energy, 1.35) and is_equal_approx(stage_rim, 1.1))
	view.set_lighting("neutral")
	_check("lighting: neutral is white", key.light_color == Color(1, 1, 1) and rim.light_color == Color(1, 1, 1) and env.ambient_light_color == Color(1, 1, 1))
	_check("lighting: neutral is even (the fill is not a rim)", view.lighting_name() == "neutral" and rim.light_energy < key.light_energy and rim.light_energy < stage_rim)
	view.set_lighting("stage")
	_check("lighting: stage comes back unchanged", key.light_color == stage_key and is_equal_approx(key.light_energy, stage_energy) and is_equal_approx(rim.light_energy, stage_rim) and view.lighting_name() == "stage")


# ---- turning ----

func _key(code: Key) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	return ev


func _check_turning(view: Node) -> void:
	var yaw0: float = view._yaw
	view._on_input(_key(KEY_Q))
	_check("turn: keys do nothing unless enabled", is_equal_approx(view._yaw, yaw0) and view.focus_mode == Control.FOCUS_CLICK)
	view.set_turn_keys(true)
	_check("turn: enabled makes the view focusable", view.focus_mode == Control.FOCUS_ALL)
	view._on_input(_key(KEY_Q))
	_check("turn: no focus, no turn", is_equal_approx(view._yaw, yaw0))
	view.grab_focus()
	await _settle(1)
	_check("turn: the view took focus", view.has_focus())
	view._on_input(_key(KEY_Q))
	var after_q: float = view._yaw
	_check("turn: Q turns left", after_q > yaw0)
	view._on_input(_key(KEY_E))
	_check("turn: E turns back", is_equal_approx(view._yaw, yaw0))
	view._on_input(_key(KEY_LEFT))
	view._on_input(_key(KEY_LEFT))
	_check("turn: the left arrow turns left", is_equal_approx(view._yaw, yaw0 + 2.0 * after_q - 2.0 * yaw0))
	view._on_input(_key(KEY_RIGHT))
	view._on_input(_key(KEY_RIGHT))
	_check("turn: the right arrow turns right", is_equal_approx(view._yaw, yaw0))
	_check("turn: the model follows", is_equal_approx(view._pivot.rotation.y, PI + yaw0))
	view._on_input(_key(KEY_A))
	_check("turn: other keys are ignored", is_equal_approx(view._yaw, yaw0))
	# The right stick (polled each frame while the view is on screen).
	var stick := InputEventJoypadMotion.new()
	stick.device = 0
	stick.axis = JOY_AXIS_RIGHT_X
	stick.axis_value = 0.9
	Input.parse_input_event(stick)
	await _settle(4)
	var tilted: float = view._yaw
	stick.axis_value = 0.0
	Input.parse_input_event(stick)
	await _settle(2)
	_check("turn: the right stick turns the model", tilted < yaw0 - 0.01)
	var rest: float = view._yaw
	await _settle(3)
	_check("turn: the stick at rest holds still", is_equal_approx(view._yaw, rest))
	view.set_turn_keys(false)
	_check("turn: switched off again", view.focus_mode == Control.FOCUS_CLICK)
	# Drag still works.
	var drag := InputEventMouseMotion.new()
	drag.button_mask = MOUSE_BUTTON_MASK_LEFT
	drag.relative = Vector2(50, 0)
	var before: float = view._yaw
	view._on_input(drag)
	_check("turn: drag still turns", view._yaw < before)


# ---- real content ----

func _real() -> void:
	var main: Node3D = load("res://scenes/module.tscn").instantiate()
	add_child(main)
	for _i in 40:
		await get_tree().physics_frame
	if not main.get("loaded"):
		_check("real: the module loaded", false)
		return
	var holder := Control.new()
	holder.size = Vector2(480, 720)
	add_child(holder)
	var view := VIEW.new()
	view.size = Vector2(480, 720)
	holder.add_child(view)
	view.set_active(true)
	await _settle()
	view.set_subject("real", func() -> Node3D: return main.build_preview_body(0))
	await _settle(4)
	_check("real: a body is shown", view.has_model())
	if view.has_model():
		var box: AABB = view.head_bounds()
		_check("real: the head box is found", box.size.y > 0.1 and box.size.y < 0.8)
		print("inv_model_head: real_head_box=%s" % [box])
		print("inv_model_head: real_body_frame=%s" % [view.frame_state()])
		await _shoot(view, "body")
		view.set_framing("head")
		view.set_lighting("neutral")
		await _settle(4)
		box = view.head_bounds()
		print("inv_model_head: real_head_frame=%s" % [view.frame_state()])
		_check("real: every corner of the head box is in view", _box_in_view(view, box))
		_check("real: the head fills the view", _head_screen_height(view, box) > 0.45)
		await _shoot(view, "head")
	view.queue_free()
	holder.queue_free()


func _shoot(view: Node, step: String) -> void:
	await _settle(4)
	await RenderingServer.frame_post_draw
	if _shots != "":
		view._vp.get_texture().get_image().save_png("%s-%s.png" % [_shots, step])
