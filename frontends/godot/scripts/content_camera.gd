# SPDX-License-Identifier: GPL-3.0-or-later
#
# Places the camera from content while the core says content owns it (protocol
# v11, ADR-0029 amendment 1; specs/presentation.md section 8). The core emits
# one DialogueCamera directive per conversation entry; CotoroidWorld resolves
# it (crates/cotoroid-frontend/src/camera.rs, dialog_camera.rs) into one of
#   static    a camera of the area (GIT CameraList): position, orientation,
#             pitch and field of view as the file stores them;
#   animated  a clip of the conversation's camera model (the opening's flyby):
#             the model's `camerahook` node is the camera;
#   speakers  a shot around the speaker and the listener.
# This script only moves the Camera3D, plays the clip at the time the core
# gives (the core's tick, not Godot's playback clock: Godot never decides when
# a node ends), and draws the letterbox bars of a cinematic conversation.
# Presentation only: no outcome comes from here.
extends CanvasLayer

const CLIP_SHARE := preload("res://scripts/clip_share.gd")

# The orbit camera's field of view, restored when content gives the camera back.
const DEFAULT_FOV := 75.0
# The near clip plane while content owns the camera. A static camera of the
# area can sit inside a console or a wall, and the lip of that geometry falls inside the
# default 0.05 m near plane and blocks the face of the shot. The orbit camera's own near
# plane (read at set-up) comes back with the camera.
const CONTENT_NEAR := 0.25
# The bars' height as a fraction of the screen.
const BAR_FRACTION := 0.12
# How long the bars take to slide in from the edges, and back out: half a
# second, Cotoroid's own presentation choice.
const BAR_SLIDE_SECONDS := 0.5
# Kotor's local camera axes (X right, Y up, Z back) in the converted model's
# frame: the converter maps core (x, y, z) to glTF (x, z, -y), so a node's
# rotation is conjugated by that map. The camera's basis is the hook's basis
# times this matrix (see camera.rs and specs/presentation.md section 8).
const KOTOR_TO_GLTF := Basis(Vector3(1, 0, 0), Vector3(0, 0, -1), Vector3(0, 1, 0))

var world: CotoroidWorld
var camera: Camera3D
var host: Node3D
# The camera's near plane when the orbit camera has it.
var _orbit_near := 0.05
# The scene's entity holders (module.gd keeps the array alive across module
# changes) and its model loader (a Callable taking a model resref, returning a
# fresh Node3D or null).
var nodes: Array[Node3D]
var loader: Callable

var _bars: Array[ColorRect] = []
# How far the bars have slid in, 0 (off screen) to 1 (in place), and where the
# core wants them. Wall-clock: the slide is presentation only.
var _bar_amount := 0.0
var _bar_wanted := false
var _serial := 0
var _taking := false
var _camera_models := {}
# What the last frame did, for the headless checks and the HUD.
var stats := {"shots": 0, "static": 0, "animated": 0, "speakers": 0, "fallback": 0}
var last_kind := ""
# Whether the debug dots of entities without a model are shown outside
# content shots (module.gd, Ctrl+6). A shot always hides them.
var markers_allowed := false
# The entity indices the current shot is framed on, [speaker, listener] (-1 for none): the
# core swaps them for the reply-wait cut and keeps the running pair for a held angle 3.
var participants := PackedInt32Array([-1, -1])
# Entity holder instance id -> its `camerahook` node (or null), so the model tree is walked once.
var _hooks := {}


func setup(w: CotoroidWorld, cam: Camera3D, root: Node3D, entity_nodes: Array[Node3D], model_loader: Callable) -> void:
	world = w
	camera = cam
	_orbit_near = cam.near
	host = root
	nodes = entity_nodes
	loader = model_loader
	# Under the HUD and the panels, with the fade: the bars are scene.
	layer = 0
	# The slide keeps running while the game is paused (a menu over a
	# conversation), so the bars never stop half way.
	process_mode = Node.PROCESS_MODE_ALWAYS
	for i in 2:
		var bar := ColorRect.new()
		bar.color = Color.BLACK
		bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
		bar.anchor_left = 0.0
		bar.anchor_right = 1.0
		bar.visible = false
		add_child(bar)
		_bars.append(bar)
	_bar_amount = 0.0
	_place_bars()


# Slides the bars toward where the core wants them.
func _process(delta: float) -> void:
	var target := 1.0 if _bar_wanted else 0.0
	if _bar_amount == target:
		return
	_bar_amount = move_toward(_bar_amount, target, delta / BAR_SLIDE_SECONDS)
	_place_bars()


# How far the bars have slid in, 0 to 1 (the headless checks).
func bar_amount() -> float:
	return _bar_amount


# Places both bars for the current slide: each moves in from its own edge,
# eased at both ends, and is hidden when fully out.
func _place_bars() -> void:
	if _bars.size() != 2:
		return
	var h := BAR_FRACTION * smoothstep(0.0, 1.0, _bar_amount)
	_bars[0].anchor_top = h - BAR_FRACTION
	_bars[0].anchor_bottom = h
	_bars[1].anchor_top = 1.0 - h
	_bars[1].anchor_bottom = 1.0 - h + BAR_FRACTION
	for bar in _bars:
		bar.offset_top = 0.0
		bar.offset_bottom = 0.0
		bar.visible = _bar_amount > 0.0


# Called every frame by the module scene before it places its own camera.
# Returns true when the content camera was placed (the scene then leaves the
# camera alone).
func update() -> bool:
	if world == null:
		return false
	_bar_wanted = world.content_letterbox()
	var kind: String = world.content_shot_kind()
	last_kind = kind
	if kind == "":
		if _taking:
			_taking = false
			camera.fov = DEFAULT_FOV
			camera.near = _orbit_near
			_show_markers(true)
		return false
	var serial: int = world.content_shot_serial()
	if serial != _serial:
		_serial = serial
		_hooks.clear()
		stats["shots"] += 1
		stats[kind] += 1
		print("content_camera: shot serial=%d kind=%s model=%s clip=%s" % [serial, kind, world.content_shot_model(), world.content_shot_clip()])
	participants = world.content_frame_begin()
	var bodies := _blocker_bodies()
	var speaker := anchors_of(participants[0])
	var listener := anchors_of(participants[1])
	if kind == "animated" and not _place_animated():
		# No usable camera model or clip in the cache: the dialogue camera
		# takes over (reone and KotOR.js do the same).
		stats["fallback"] += 1
		_place_pose(speaker, listener, bodies, true)
	elif kind != "animated":
		_place_pose(speaker, listener, bodies, false)
	camera.near = CONTENT_NEAR
	if not _taking:
		# The debug dots of entities without a model are not scene.
		_show_markers(false)
	_taking = true
	return true


# [eye, target, up] of a static or speakers shot. `fallback` frames an animated shot whose camera
# model is missing as the dynamic angle 2. An empty pose is a held shot (angle 5):
# the camera stays exactly where it is.
func _place_pose(speaker: PackedVector3Array, listener: PackedVector3Array, bodies: Array, fallback: bool) -> void:
	var pose: PackedVector3Array
	if fallback:
		pose = world.content_fallback_pose(speaker, listener, camera.global_position, bodies)
		camera.fov = world.content_fallback_fov()
	else:
		pose = world.content_shot_pose(speaker, listener, camera.global_position, bodies)
		camera.fov = world.content_shot_fov() if pose.size() == 3 else camera.fov
	if pose.size() != 3:
		return
	var up: Vector3 = pose[2]
	var dir: Vector3 = pose[1] - pose[0]
	if dir.length() < 0.001:
		# An eye clamped onto its target (a wall right behind the speaker): keep the last pose.
		return
	if absf(dir.normalized().dot(up.normalized())) > 0.9999:
		up = Vector3.UP if absf(dir.normalized().dot(Vector3.UP)) < 0.9999 else Vector3.RIGHT
	camera.look_at_from_position(pose[0], pose[1], up)


# Plays the camera model's clip at the core's time and puts the camera at the
# model's `camerahook`. A shot with no clip shows the model as it stands. False when the model
# or the clip is not available.
func _place_animated() -> bool:
	var model_name: String = world.content_shot_model()
	var clip: String = world.content_shot_clip()
	var model := _camera_model(model_name)
	if model == null:
		return false
	var hook := _find_node_ci(model, "camerahook")
	if not (hook is Node3D):
		return false
	if clip != "":
		var players := model.find_children("*", "AnimationPlayer", true, false)
		if players.is_empty():
			return false
		var player: AnimationPlayer = players[0]
		if not player.has_animation(clip):
			return false
		var animation := player.get_animation(clip)
		clip = CLIP_SHARE.for_looping(player, clip, false)
		var t := minf(world.content_shot_time(), animation.length)
		if player.assigned_animation != clip:
			player.assigned_animation = clip
		player.seek(t, true)
	var transform: Transform3D = (hook as Node3D).global_transform
	camera.global_transform = Transform3D(
		transform.basis.orthonormalized() * KOTOR_TO_GLTF, transform.origin
	)
	camera.fov = world.content_shot_fov()
	return true


# The camera model's scene, added to the module root at the origin (the
# model's animation is in area space). Cached by resref; null when the cache
# has no such model.
func _camera_model(model_name: String) -> Node3D:
	if model_name == "":
		return null
	if not _camera_models.has(model_name):
		var node: Node3D = loader.call(model_name)
		if node != null:
			node.name = "CameraModel_" + model_name
			host.add_child(node)
		_camera_models[model_name] = node
	return _camera_models[model_name]


# The anchors of a participant for the dynamic shots: [model root] and, when
# the model has one, its `camerahook` node. An entity with no placed model gives an empty array: the
# shot waits for it rather than deciding its side and obstruction on a wrong position.
func anchors_of(index: int) -> PackedVector3Array:
	var out := PackedVector3Array()
	if index < 0 or index >= nodes.size() or nodes[index] == null or not nodes[index].is_inside_tree():
		return out
	var holder := nodes[index]
	out.append(holder.global_position)
	var hook := _camera_hook(holder)
	if hook != null:
		out.append(hook.global_position)
	return out


# The holders of the entities whose models can block the view (the core picks them,
# the camera tests their meshes). Untyped: the call takes a plain Array.
func _blocker_bodies() -> Array:
	var out := []
	for i in world.content_blocker_slots():
		if i < nodes.size() and nodes[i] != null and nodes[i].is_inside_tree():
			out.append(nodes[i])
	return out


func _camera_hook(holder: Node3D) -> Node3D:
	var key := holder.get_instance_id()
	if _hooks.has(key):
		var cached: Variant = _hooks[key]
		if cached == null:
			return null
		if is_instance_valid(cached):
			return cached as Node3D
	var found := _find_node_ci(holder, "camerahook")
	# A model without one is remembered too (until the next shot), so the tree is walked once.
	_hooks[key] = found if found is Node3D else null
	return found as Node3D if found is Node3D else null


func _show_markers(shown: bool) -> void:
	for marker in get_tree().get_nodes_in_group("entity_markers"):
		if marker is Node3D:
			(marker as Node3D).visible = shown and markers_allowed


func _find_node_ci(root: Node, wanted: String) -> Node:
	var stack: Array[Node] = [root]
	while not stack.is_empty():
		var n: Node = stack.pop_back()
		if String(n.name).to_lower() == wanted:
			return n
		stack.append_array(n.get_children())
	return null
