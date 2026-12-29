# SPDX-License-Identifier: GPL-3.0-or-later
#
# The real swoop race and turret game (protocol v36, ADR-0049, specs/minigame.md). Presentation
# only: the core owns the session, the craft, the followers, the bullets and every outcome. The node
# is shown exactly while the core's play context is a minigame, and draws what the core reports:
#
#   * the module's own rooms are the track (they are in the scene already); this node adds the
#     models of the followers and of the obstacles from `minigame_scene()` (a model is the
#     converted cache's, never `res://`), a model per bullet, and its own camera;
#   * every tick the craft, the followers and the bullets are placed from `minigame_view()` with
#     the same interpolation as the world (the previous tick's place, the current one's, and
#     `alpha()`); a follower the core says is gone is hidden;
#   * race: a chase camera behind the craft, A/D or the arrow keys steer, Space or the left mouse
#     button fire, and the drawn craft leans into the steer (a roll the core does not hold); turret: the camera sits on the craft and looks along the aim the core holds, the
#     mouse turns the aim (the setting "minigames/aim_sensitivity" degrees per pixel);
#   * input goes to the core as held intent, sent on change only (`minigame_set_input`), and aim
#     deltas (`minigame_aim`). The HUD (minigame_hud.gd) shows hit points, speed and the clock.
#
# Camera numbers are provisional: the real camera model is a research
# question. The effects tier switch (modern_fx.gd) keeps
# the bullet glow and the speed blur cheap on the low tier.
extends Node3D

const KEYMAP := preload("res://scripts/keymap.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const HUD := preload("res://scripts/minigame_hud.gd")
const FX := preload("res://scripts/minigame_fx.gd")
const MATERIAL_FIXUPS := preload("res://scripts/material_fixups.gd")

## Seconds a destroyed craft stays drawn so its own "die" clip and the explosion can be seen.
const DEATH_VISIBLE_S := 1.6
## A clip shorter than one core tick is a pose (the converted model gives a zero-length clip a token length).
const POSE_CLIP_S := 1.0 / 60.0
## Race camera: metres behind and above the craft, and how far ahead of it the camera looks.
const CHASE_BACK_M := 7.0
const CHASE_UP_M := 2.6
const CHASE_AHEAD_M := 8.0
## Turret camera: metres above the craft's position, when the scene's camera model has no camera hook to read.
const TURRET_UP_M := 1.4
## The camera-frame models are authored for the original's 4:3 picture: the content parks a readout part it is not
## showing just past that picture's edge (a speed-meter chevron 2 m left of the eye at 1.6 m ahead). A wider
## screen sees past the edge, so a readout mesh whose centre lies outside the 4:3 picture, by more than this
## fraction of its half-width or half-height, is not drawn.
const AUTHORED_ASPECT := 4.0 / 3.0
const AUTHORED_SLACK := 1.1
## Bullet stand-in when the bank names no model (or the cache has none).
const BULLET_RADIUS_M := 0.12
## Race: the drawn craft leans into the turn the player steers, rolled about its own forward axis by up to this
## many degrees at full steer. Presentation only: the core's rotation has no roll and the lean decides nothing.
const BANK_MAX_DEG := 22.0
## How fast the lean follows the steer (per second, exponential): about a fifth of a second to settle.
const BANK_RATE := 8.0

var world: Object
var camera: Camera3D
## Callable(model: String) -> Node3D (a fresh copy of the converted model, or null).
var instance: Callable

var _hud: CanvasLayer
var _rig: Node3D  # the camera-frame models (readouts); a child of the camera
var _cam_offset := Transform3D.IDENTITY  # the camera node's move from its rest, for the next _camera (_pin_rides)
var _fx: Node3D
var _module: Object
var _info := {}  # follower index -> its scene dictionary
var _dying := {}  # follower index -> seconds left drawn
var _fading: Array = []  # [{node, left}] exploding bullets
var _serial := -1
var _scene := {}
var _craft: Node3D
var _nodes := {}  # follower index -> Node3D
var _obstacles: Array = []
var _bullets := {}  # bullet id -> Node3D
var _guns := {}  # [follower, bank] -> the bank's gun model on its hook
var _aim_parts: Array = []  # the craft's models that turn with the aim (the gun mount and its readouts)
var _prev := {}  # key -> previous position (Vector3)
var _cur := {}  # key -> current position (Vector3)
var _last_tick := -1
var _saved_fov := 0.0
var _saved_near := 0.05
var _base_fov := 65.0
var _had_camera := false
var _eye := Transform3D(Basis.IDENTITY, Vector3(0.0, TURRET_UP_M, 0.0))  # the turret camera's frame on the craft
var _eye_in_aim := false  # false: _eye is a world-up lift (no hook in the camera model)
var _steer_left := false
var _steer_right := false
var _fire_key := false
var _fire_mouse := false
var _jump_key := false
var _steer_sent := 0  # the steer last sent to the core, -1000..1000 (the race craft's lean follows it)
var _bank := 0.0  # the race craft's drawn lean, radians, positive to the right (_lean)
## The pad: a Callable returning {"steer": -1..1, "aim": Vector2, "fire": bool}; null-callable reads the first connected pad (left stick X, either stick, A or RT). Tests set it.
var pad_source := Callable()
var _pad_context := false
const PAD_DEADZONE := 0.25
## A stick at full tilt turns a turret's guns like the mouse moved by so many pixels a second (gamepad.gd LOOK_PIXELS).
const PAD_AIM_PIXELS := 700.0
var _batch := 0  # one per batch of events taken from the core (clip lanes, _sweep_lanes)
var _touched := {}  # model AnimationPlayer -> true when a clip was played on it in this batch


func setup(world_: Object, camera_: Camera3D, instance_: Callable, module_: Object = null) -> void:
	world = world_
	camera = camera_
	instance = instance_
	_module = module_
	_fx = FX.new()
	_fx.setup(world, camera, null)
	add_child(_fx)
	_hud = HUD.new()
	_hud.world = world
	add_child(_hud)


func _enter_tree() -> void:
	if not RenderingServer.frame_pre_draw.is_connected(_pin_rides):
		RenderingServer.frame_pre_draw.connect(_pin_rides)


func _exit_tree() -> void:
	# A load while a session is open replaces this view (module.gd `_after_restore`) without the session
	# closing first: its readouts ride the module's camera, not this node, and stayed on it, frozen, over every
	# later race. Leaving the tree ends the drawing as a closed session does.
	if _serial != -1:
		_end()
	_hold_pad_context(false)
	if RenderingServer.frame_pre_draw.is_connected(_pin_rides):
		RenderingServer.frame_pre_draw.disconnect(_pin_rides)


## Whether a session is being drawn (the module leaves its camera and clicks alone then).
func active() -> bool:
	return world != null and world.has_module() and world.minigame_open()


func _process(delta: float) -> void:
	if not active():
		if _serial != -1:
			_end()
		return
	if world.minigame_serial() != _serial:
		_begin()
	_hold_pad_context(true)
	var view: Dictionary = world.minigame_view()
	if view.is_empty():
		return
	_effects(world.minigame_take_events())
	_lean(view, delta)
	_place(view)
	_tick_timers(delta)
	_stage_clip(view)
	_camera(view)
	_fx.audio = _audio()
	_fx.step(view, delta, _base_fov)
	_send_input(str(view["kind"]) == "turret", delta)
	_hud.show_view(view)


func _begin() -> void:
	_clear()
	_serial = world.minigame_serial()
	_scene = world.minigame_scene()
	_info.clear()
	_dying.clear()
	_prev.clear()
	_cur.clear()
	_last_tick = -1
	if camera != null and not _had_camera:
		_saved_fov = camera.fov
		_saved_near = camera.near
		_had_camera = true
	if _scene.is_empty():
		return
	if camera != null:
		_rig = Node3D.new()
		_rig.name = "MinigameRig"
		camera.add_child(_rig)
	var followers: Array = _scene["followers"]
	for f in followers:
		_info[int(f["index"])] = f
		var node := _model_node(f["models"], int(f["role"]) == 0)
		add_child(node)
		_mount_guns(int(f["index"]), node, f.get("banks", []))
		if int(f["role"]) == 0:
			_craft = node
		else:
			_nodes[int(f["index"])] = node
	for o in _scene["obstacles"]:
		var node := _model_node([o["model"]], false)
		add_child(node)
		node.position = _to_godot(o["position"])
		_obstacles.append(node)
	if camera != null:
		_base_fov = maxf(20.0, float(_scene["camera_view_angle_milli"]) / 1000.0)
		camera.fov = _base_fov
	_read_eye(str(_scene.get("camera", "")))
	_hud.begin(_scene)


func _end() -> void:
	_hold_pad_context(false)
	_clear()
	_stage_clip({})
	_serial = -1
	if camera != null and _had_camera:
		camera.fov = _saved_fov
		camera.near = _saved_near
	_had_camera = false
	_set_input(0, false, false, true)
	_hud.hide_all()


# The stage declares how far it is drawn (`Far_Clip`, 40 km for the races): the camera's far plane may go that
# far for the sky box (area_lighting.gd keeps it only as far as the farthest huge mesh). An empty view restores
# the ordinary ceiling.
func _stage_clip(view: Dictionary) -> void:
	var lighting: Variant = _module.get("lighting") if _module != null else null
	if lighting == null:
		return
	var ceiling: float = lighting.MAX_CAMERA_FAR
	if view.has("clip_mm"):
		var clip: PackedInt64Array = view["clip_mm"]
		ceiling = maxf(ceiling, float(clip[1]) / 1000.0)
	lighting.far_limit = ceiling


func _clear() -> void:
	if _rig != null and is_instance_valid(_rig):
		_rig.queue_free()
	_rig = null
	_cam_offset = Transform3D.IDENTITY
	for c in get_children():
		if c != _hud and c != _fx:
			c.queue_free()
	_craft = null
	_nodes.clear()
	_obstacles.clear()
	_bullets.clear()
	_guns.clear()
	_aim_parts.clear()
	_fading.clear()


# A node holding the first model that loads from the cache, else a small marker so a
# follower is never invisible for want of a model. The models are built when the session opens, after the module's
# own pass of material_fixups.gd, so they get theirs here: an additive glow (the Ebon Hawk's engine exhaust, the
# turret's gunsight) is otherwise drawn as an opaque panel (ADR-0049 amendment 9).
func _model_node(models: Array, all: bool) -> Node3D:
	var holder := Node3D.new()
	var loaded := 0
	for m in models:
		if str(m) == "":
			continue
		if all and (str(m).contains("hud") or str(m).contains("camera")):
			# The content's readout and camera models are authored in the camera's frame: they ride the camera.
			var ride: Node3D = instance.call(str(m))
			if ride != null and _rig != null:
				_mark_rest(ride)
				if _camera_node(ride) == null:
					# Authored in the craft's frame, not the camera's: the turret's radar and hull gauge sit in the
					# gun cockpit's two instrument housings, so they ride the craft and turn with the guns (amendment 8).
					_aim_part(ride)
					holder.add_child(ride)
					loaded += 1
					continue
				ride.transform = _camera_frame(ride).affine_inverse()
				if _camera_node(ride) != null:
					ride.set_meta("camera_rest", _camera_frame(ride))
				MATERIAL_FIXUPS.apply(ride)
				_rig.add_child(ride)
				_ready_clips(_rig)
			continue
		var inst: Node3D = instance.call(str(m))
		if inst != null:
			_mark_rest(inst)
			if all and not inst.find_children("gunbank*", "Node3D", true, false).is_empty():
				# The model that holds the gun hooks is the gun mount (the Ebon Hawk's gun cockpit): in a turret game it
				# turns with the aim, while the craft's other models (the Hawk's hull and engines) stay (amendment 11).
				_aim_part(inst)
			holder.add_child(inst)
			loaded += 1
			if not all:
				break
	if loaded > 0:
		_ready_clips(holder)
		MATERIAL_FIXUPS.apply(holder)
		return holder
	var mesh := MeshInstance3D.new()
	var sphere := SphereMesh.new()
	sphere.radius = 0.4
	sphere.height = 0.8
	mesh.mesh = sphere
	holder.add_child(mesh)
	return holder


# The turret camera's frame on the craft, from the scene's camera model: the deepest node named "camera…" (the hook
# and the view under it), relative to the model's origin, as a Godot camera (the node looks along its converted -Y
# with -Z up, as `_camera_frame` reads it), applied in the aim's frame. For the Ebon Hawk that is 0.55 m up and
# 0.6 m back inside the gun cockpit, looking 3 degrees down. Without one it stays a lift of TURRET_UP_M.
func _read_eye(model: String) -> void:
	_eye = Transform3D(Basis.IDENTITY, Vector3(0.0, TURRET_UP_M, 0.0))
	_eye_in_aim = false
	if model == "" or not instance.is_valid():
		return
	var cam_model: Node3D = instance.call(model)
	if cam_model == null:
		return
	var best: Node3D = null
	var best_depth := -1
	for n in cam_model.find_children("*", "Node3D", true, false):
		if not String(n.name).to_lower().begins_with("camera"):
			continue
		var depth := 0
		var p := n.get_parent()
		while p != null and p != cam_model:
			depth += 1
			p = p.get_parent()
		if depth > best_depth:
			best = n as Node3D
			best_depth = depth
	if best != null:
		var t := best.transform
		var p := best.get_parent()
		while p != null and p != cam_model:
			if p is Node3D:
				t = (p as Node3D).transform * t
			p = p.get_parent()
		var b := t.basis.orthonormalized()
		_eye = Transform3D(Basis(b.x, -b.z, b.y), t.origin)
		_eye_in_aim = true
	cam_model.free()


## The turret camera's place on the craft (tests).
func turret_eye() -> Transform3D:
	return _eye


# A camera-frame model is authored round its own `camera` node: the readouts (start lights, clock, gears) stand
# about 1.5 m in front of it, and the node is metres away from the model's origin. The frame of that node as a
# Godot camera, relative to the model, so the model can be placed with the node on the real camera
# (ADR-0049 amendment 5). The node looks along the original's local -Z with +Y up; after the converter's axis
# change (x, z, -y) that is its local -Y with -Z up, so the camera's columns are (X, -Z, Y). A model with no such
# node keeps its origin on the camera.
static func _camera_frame(model: Node3D) -> Transform3D:
	var node := _camera_node(model)
	if node == null:
		return Transform3D.IDENTITY
	var t := node.transform
	var p := node.get_parent()
	while p != null and p != model:
		if p is Node3D:
			t = (p as Node3D).transform * t
		p = p.get_parent()
	var b := t.basis.orthonormalized()
	return Transform3D(Basis(b.x, -b.z, b.y), t.origin)


static func _camera_node(model: Node3D) -> Node3D:
	for n in model.find_children("*", "Node3D", true, false):
		if String(n.name).to_lower() == "camera":
			return n as Node3D
	return null


# The content's clips move the camera node together with the readouts: `camerahook` carries both, and the
# `camshake*` clips shake it and `boost` pulls it back (a speed pad). In the original the view is that camera, so the
# readouts hold still on the screen and the world shakes or falls back. Once the frame's clips have posed the
# models (RenderingServer.frame_pre_draw), each camera-frame model is placed with its camera node on the real
# camera again, and the node's move from its rest is kept for the camera (`_camera` applies it next frame), so
# the race view shakes and pulls back as the content keys it (ADR-0049 amendment 6).
func _pin_rides() -> void:
	_cam_offset = Transform3D.IDENTITY
	if _rig == null or not is_instance_valid(_rig):
		return
	var found := false
	for c in _rig.get_children():
		var ride := c as Node3D
		if ride == null or not ride.has_meta("camera_rest"):
			continue
		var now := _camera_frame(ride)
		ride.transform = now.affine_inverse()
		if not found:
			var rest: Transform3D = ride.get_meta("camera_rest")
			_cam_offset = rest.affine_inverse() * now
			found = true
	_frame_rides(_rig, _base_fov)


# Hides each camera-frame mesh whose centre the clips have put outside the original's 4:3 picture (the content's
# parking place for a readout part it is not showing; seen on a wider screen), and shows again one a clip brings
# back in. The rig is the camera's child with no transform of its own, so its space is the camera's (-Z ahead).
# Only meshes this hid are shown again: one hidden for another reason stays hidden.
static func _frame_rides(rig: Node3D, fov_deg: float) -> void:
	var half_h := tan(deg_to_rad(fov_deg) * 0.5) * AUTHORED_SLACK
	var half_w := half_h * AUTHORED_ASPECT
	var to_rig := rig.global_transform.affine_inverse()
	for n in rig.find_children("*", "MeshInstance3D", true, false):
		var mi := n as MeshInstance3D
		if mi.mesh == null:
			continue
		var c := to_rig * (mi.global_transform * mi.mesh.get_aabb().get_center())
		var ahead := -c.z
		var outside := ahead <= 0.01 or absf(c.x) > half_w * ahead or absf(c.y) > half_h * ahead
		if outside and mi.visible:
			mi.visible = false
			mi.set_meta("outside_frame", true)
		elif not outside and mi.has_meta("outside_frame"):
			mi.visible = true
			mi.remove_meta("outside_frame")


# Core millimetres [x, y, z] to the frontend's metres (x, z, -y), as the world does.
static func _to_godot(p: PackedInt64Array) -> Vector3:
	return Vector3(float(p[0]), float(p[2]), -float(p[1])) / 1000.0


# A core quaternion [x, y, z, w] in Q30 to the frontend's axes.
static func _quat(q: PackedInt32Array) -> Quaternion:
	var s := 1.0 / 1073741824.0
	return Quaternion(float(q[0]) * s, float(q[2]) * s, -float(q[1]) * s, float(q[3]) * s).normalized()


func _place(view: Dictionary) -> void:
	var tick := int(view["clock_ticks"])
	if tick != _last_tick:
		for k in _cur:
			_prev[k] = _cur[k]
		_last_tick = tick
	var alpha: float = clampf(world.minigame_alpha(), 0.0, 1.0)
	var craft: Dictionary = view["craft"]
	_track("craft", _to_godot(craft["position"]))
	if _craft != null:
		_craft.position = _lerp("craft", alpha)
		_craft.quaternion = _quat(craft["rotation_q30"])
		if str(view["kind"]) == "race" and _bank != 0.0:
			# Roll about the craft's forward axis (-Z): a lean to the right dips its right (+X) side.
			_craft.quaternion = _craft.quaternion * Quaternion(Vector3.BACK, -_bank)
		if str(view["kind"]) == "turret":
			# The gun mount and its readouts turn with the aim about the craft's origin; the camera sits in the mount
			# (_camera). The craft's other models keep the craft's own rotation.
			var aim := Transform3D(_aim_basis(craft), Vector3.ZERO)
			for part in _aim_parts:
				if is_instance_valid(part):
					(part as Node3D).transform = aim * (part as Node3D).get_meta("aim_rest")
		_craft.visible = true
	var gone: PackedInt32Array = view["gone"]
	for f in view["followers"]:
		var i := int(f["index"])
		_track(i, _to_godot(f["position"]))
		if _nodes.has(i):
			var n: Node3D = _nodes[i]
			n.position = _lerp(i, alpha)
			n.quaternion = _quat(f["rotation_q30"])
			n.visible = not gone.has(i) or _dying.has(i)
	var live := {}
	for b in view["bullets"]:
		var id := int(b["id"])
		live[id] = true
		_track("b%d" % id, _to_godot(b["position"]))
		if not _bullets.has(id):
			_bullets[id] = _bullet_node(int(b["shooter"]), int(b["bank"]))
			(_bullets[id] as Node3D).set_meta("shooter", int(b["shooter"]))
			(_bullets[id] as Node3D).set_meta("bank", int(b["bank"]))
			add_child(_bullets[id])
		(_bullets[id] as Node3D).position = _lerp("b%d" % id, alpha)
		_face_flight(_bullets[id] as Node3D, "b%d" % id, int(b["shooter"]))
	for id in _bullets.keys():
		if not live.has(id):
			(_bullets[id] as Node3D).queue_free()
			_bullets.erase(id)
			_prev.erase("b%d" % id)
			_cur.erase("b%d" % id)


# A bolt model is drawn along its own -Z (the Ebon Hawk's is a red ribbon 10 m long in its local YZ plane): it faces
# the way it flies. The view gives positions only, and a bolt flies straight, so the way is its last move; before it
# has moved, its shooter's aim (the player in a turret game) or facing. It is also rolled about that line so the
# ribbon's face (its local X) turns to the camera: from the gunner's seat a bolt flies nearly along the line of sight
# and an unrolled ribbon is seen edge-on (ADR-0049 amendment 12). The roll is presentation only.
func _face_flight(node: Node3D, key: String, shooter: int) -> void:
	var way := Vector3.ZERO
	if _cur.has(key) and _prev.has(key):
		way = (_cur[key] as Vector3) - (_prev[key] as Vector3)
	if way.length() >= 0.0001:
		way = way.normalized()
		node.set_meta("way", way)
	elif node.has_meta("way"):
		way = node.get_meta("way")
	else:
		if shooter == 0 and camera != null and str(_scene.get("kind", "")) == "turret":
			way = -camera.global_basis.z
		else:
			var from := _node_of(shooter)
			way = -from.global_basis.z if from != null else Vector3.FORWARD
		way = way.normalized()
		node.set_meta("way", way)
	var z := -way
	var face := Vector3.ZERO
	if camera != null:
		var to_cam := camera.global_position - node.global_position
		face = to_cam - way * way.dot(to_cam)
	if face.length() < 0.0001:
		var up := Vector3.UP if absf(way.dot(Vector3.UP)) < 0.99 else Vector3.BACK
		node.basis = Basis.looking_at(way, up)
		return
	var x := face.normalized()
	node.basis = Basis(x, z.cross(x), z)


# The model of a craft's gun bank (`gun_model`: the Ebon Hawk's barrels, a fighter's `mgg_null`) on the hook named
# `gunbank<n>` in the craft's models, so the barrels stand on the gun mount and turn with it. It plays its `fire`
# clip when its bank fires (_effects_in). A bank with no such hook, or no model, shows none.
func _mount_guns(follower: int, holder: Node3D, banks: Array) -> void:
	for i in banks.size():
		var model := str((banks[i] as Dictionary).get("gun_model", ""))
		if model == "":
			continue
		var hook := holder.find_child("gunbank%d" % i, true, false) as Node3D
		if hook == null:
			continue
		var gun: Node3D = instance.call(model)
		if gun == null:
			continue
		_mark_rest(gun)
		MATERIAL_FIXUPS.apply(gun)
		hook.add_child(gun)
		_ready_clips(gun)
		_guns[[follower, i]] = gun


## The gun model on a bank's hook (tests), or null.
func gun_of(follower: int, bank: int) -> Node3D:
	return _guns.get([follower, bank]) as Node3D


func _aim_part(part: Node3D) -> void:
	part.set_meta("aim_rest", part.transform)
	_aim_parts.append(part)


func _track(key: Variant, p: Vector3) -> void:
	if not _cur.has(key):
		_prev[key] = p
	_cur[key] = p


func _lerp(key: Variant, alpha: float) -> Vector3:
	var a: Vector3 = _prev.get(key, _cur[key])
	return a.lerp(_cur[key], alpha)


func _bullet_node(shooter: int, bank: int) -> Node3D:
	var model := ""
	for f in _scene.get("followers", []):
		if int(f["index"]) == shooter and bank < (f["banks"] as Array).size():
			model = str(f["banks"][bank]["bullet_model"])
	var holder := Node3D.new()
	if model != "":
		var inst: Node3D = instance.call(model, false)
		if inst != null:
			_strip_emitters(inst)
			MATERIAL_FIXUPS.apply(inst)
			holder.add_child(inst)
			_ready_clips(holder)
			return holder
	var mesh := MeshInstance3D.new()
	var sphere := SphereMesh.new()
	sphere.radius = BULLET_RADIUS_M
	sphere.height = BULLET_RADIUS_M * 2.0
	mesh.mesh = sphere
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.albedo_color = Color(1.0, 0.5, 0.25)
	mesh.material_override = mat
	holder.add_child(mesh)
	return holder


func _audio() -> Node:
	if _module != null and _module.get("_audio") != null:
		return _module.get("_audio")
	return null


# The clips the content keeps a thing in while it waits: a bullet's or a craft's "ready" (or "ready_01"),
# looped. Without them a model draws every emitter it has (a bullet's explosion sprites among them).
func _ready_clips(holder: Node3D) -> void:
	for ap in holder.find_children("*", "AnimationPlayer", true, false):
		var player := ap as AnimationPlayer
		for clip in ["ready", "ready_01"]:
			if player.has_animation(clip):
				player.get_animation(clip).loop_mode = Animation.LOOP_LINEAR
				player.play(clip)
				break


# Plays the clip the content asked for (`SWMG_PlayAnimation`) or the engine's own (a death) on every
# model of the node that has it. Clip names are the model's, lower case.
func _play_clip(holder: Node3D, clip: String, looping: bool) -> bool:
	var played := false
	var name := clip.to_lower()
	for ap in _base_players(holder):
		var player := ap as AnimationPlayer
		if player.has_animation(name):
			var anim := player.get_animation(name)
			var lane := _lane_for(player, name)
			if anim.length < POSE_CLIP_S:
				# A pose (a clock digit): its keys are set on the nodes now. The content changes the milliseconds digits
				# every step, and a lane handed a new clip every frame never applied one, so those digits were never drawn.
				lane.stop(true)
				_apply_pose(player, anim)
			else:
				anim.loop_mode = Animation.LOOP_LINEAR if looping else Animation.LOOP_NONE
				lane.play(name)
			played = true
	return played


# Sets each node a pose clip moves to the clip's first key (transform tracks, and value tracks on a property).
static func _apply_pose(player: AnimationPlayer, anim: Animation) -> void:
	var root := player.get_node_or_null(player.root_node)
	if root == null:
		return
	for t in anim.get_track_count():
		if anim.track_get_key_count(t) == 0:
			continue
		var path := anim.track_get_path(t)
		var node := root.get_node_or_null(NodePath(String(path.get_concatenated_names())))
		if node == null:
			continue
		match anim.track_get_type(t):
			Animation.TYPE_POSITION_3D:
				(node as Node3D).position = anim.position_track_interpolate(t, 0.0)
			Animation.TYPE_ROTATION_3D:
				(node as Node3D).quaternion = anim.rotation_track_interpolate(t, 0.0)
			Animation.TYPE_SCALE_3D:
				(node as Node3D).scale = anim.scale_track_interpolate(t, 0.0)
			Animation.TYPE_VALUE:
				var prop := String(path.get_concatenated_subnames())
				if prop != "":
					node.set_indexed(NodePath(prop), anim.value_track_interpolate(t, 0.0))


# The models' own animation players under a node (and the camera-frame models for the craft), not the lanes.
func _base_players(holder: Node3D) -> Array:
	var roots: Array = [holder]
	if holder == _craft and _rig != null:
		roots.append(_rig)
	var players: Array = []
	for r in roots:
		for ap in (r as Node).find_children("*", "AnimationPlayer", true, false):
			if not (ap as Node).has_meta("lane_of"):
				players.append(ap)
	return players


# The content runs many clips on one model at once (ADR-0049 amendment 5): the race's camera model holds the
# start lights, the gear lights and six clock digits, each its own clip, played every step as overlays. One
# AnimationPlayer holds one clip, so each clip runs on a "lane", a player of its own beside the model's: the lane
# whose clip moves any of the same nodes (that clip is replaced, as one digit's next value replaces the last), else
# a new lane. A lane's library holds only the clip it plays now, so it never writes a node another lane moves: the
# mixer writes every track of every clip in its libraries (an idle one at its first value), so a freed lane reused
# for another place kept writing its old clip's digits and two lanes fought over them (the clock dropped or doubled
# a digit);
# the lanes run after the model's own player, which keeps its waiting clip ("ready"). A lane that stopped keeps its
# pose, as a finished clip does.
func _lane_for(base: AnimationPlayer, clip: String) -> AnimationPlayer:
	var lanes: Array = base.get_meta("lanes", [])
	var nodes := _clip_nodes(base, clip)
	var chosen: AnimationPlayer = null
	for l in lanes:
		var lane := l as AnimationPlayer
		var held := str(lane.get_meta("clip", ""))
		if held == "" or not (held == clip or _overlaps(nodes, _clip_nodes(base, held))):
			continue
		if chosen == null:
			chosen = lane
		else:
			_free_lane(lane)
	if chosen == null:
		for l in lanes:
			if str((l as AnimationPlayer).get_meta("clip", "")) == "":
				chosen = l
				break
	if chosen == null:
		chosen = AnimationPlayer.new()
		chosen.set_meta("lane_of", true)
		chosen.add_animation_library("", AnimationLibrary.new())
		base.get_parent().add_child(chosen)
		chosen.root_node = chosen.get_path_to(base.get_node(base.root_node))
		lanes.append(chosen)
		base.set_meta("lanes", lanes)
	var before := str(chosen.get_meta("clip", ""))
	if before != "" and before != clip:
		# The replaced clip's nodes that the new one leaves alone go back to rest (one digit value's mesh away).
		var keep := nodes
		var gone := {}
		for k in _clip_nodes(base, before):
			if not keep.has(k):
				gone[k] = true
		_to_rest(base, gone)
	var lib := chosen.get_animation_library("")
	if before != "" and before != clip:
		chosen.stop(true)
	for old in lib.get_animation_list():
		if String(old) != clip:
			lib.remove_animation(old)
	if not lib.has_animation(clip):
		lib.add_animation(clip, base.get_animation(clip))
	chosen.set_meta("clip", clip)
	chosen.set_meta("seen", _batch)
	_touched[base] = true
	return chosen


# A clip with no length (shorter than a tick) is a pose the content plays again every step it should hold (the race clock's digits;
# a "0" digit is the model's rest and its clip moves nothing). A lane whose zero-length clip was not played again
# in a batch that played clips on its model goes back to rest, so the last digit does not stay drawn under the 0.
func _sweep_lanes() -> void:
	for b in _touched:
		var base := b as AnimationPlayer
		if not is_instance_valid(base):
			continue
		for l in base.get_meta("lanes", []):
			var lane := l as AnimationPlayer
			var clip := str(lane.get_meta("clip", ""))
			if clip == "" or int(lane.get_meta("seen", -1)) == _batch:
				continue
			if not base.has_animation(clip) or base.get_animation(clip).length >= POSE_CLIP_S:
				continue
			_free_lane(lane)
			_to_rest(base, _clip_nodes(base, clip))
	_touched.clear()


# Puts the named nodes (track paths under the model player's root) back at the pose they had when loaded.
func _to_rest(base: AnimationPlayer, paths: Dictionary) -> void:
	var root := base.get_node_or_null(base.root_node)
	if root == null:
		return
	for p in paths:
		var n := root.get_node_or_null(NodePath(str(p))) as Node3D
		if n != null and n.has_meta("rest"):
			n.transform = n.get_meta("rest")


# Records every node's loaded pose before any clip moves it (for _to_rest).
static func _mark_rest(model: Node) -> void:
	for n in model.find_children("*", "Node3D", true, false):
		n.set_meta("rest", (n as Node3D).transform)


# The nodes a clip moves (its tracks' node paths), cached on the model's player.
func _clip_nodes(base: AnimationPlayer, clip: String) -> Dictionary:
	var cache: Dictionary = base.get_meta("clip_nodes", {})
	if cache.has(clip):
		return cache[clip]
	var nodes := {}
	if base.has_animation(clip):
		var a := base.get_animation(clip)
		for i in a.get_track_count():
			nodes[String(a.track_get_path(i).get_concatenated_names())] = true
	cache[clip] = nodes
	base.set_meta("clip_nodes", cache)
	return nodes


static func _overlaps(a: Dictionary, b: Dictionary) -> bool:
	var small := a if a.size() <= b.size() else b
	var large := b if small == a else a
	for k in small:
		if large.has(k):
			return true
	return false


func _node_of(follower: int) -> Node3D:
	return _craft if follower == 0 else (_nodes.get(follower) as Node3D)


func _bank_of(shooter: int, bank: int) -> Dictionary:
	var f: Dictionary = _info.get(shooter, {})
	var banks: Array = f.get("banks", [])
	return banks[bank] if bank >= 0 and bank < banks.size() else {}


func _sound_of(follower: int, name: String) -> String:
	for pair in (_info.get(follower, {}) as Dictionary).get("sounds", []):
		if str(pair[0]) == name:
			return str(pair[1])
	return ""


# The session's events: sounds and effects, with what the content names for each (minigame_fx.gd).
# Run before the nodes are placed, so a bullet that ended this tick still has its node.
func _effects(events: Array) -> void:
	_batch += 1
	_effects_in(events)
	_sweep_lanes()


func _effects_in(events: Array) -> void:
	for e in events:
		_hud.notice(e)
		match str(e["type"]):
			"shot":
				var bank := _bank_of(int(e["shooter"]), int(e["bank"]))
				var gun := _guns.get([int(e["shooter"]), int(e["bank"])]) as Node3D
				if gun != null and is_instance_valid(gun):
					_play_clip(gun, "fire", false)
				var at := Vector3.ZERO
				var shooter := _node_of(int(e["shooter"]))
				if shooter != null:
					at = shooter.global_position
				_fx.sound(str(bank.get("fire_sound", "")), at)
			"bullet_ended":
				var id := int(e["bullet"])
				var node := _bullets.get(id) as Node3D
				if node == null:
					continue
				_bullets.erase(id)
				_prev.erase("b%d" % id)
				_cur.erase("b%d" % id)
				var hit := int(e["hit"])
				if hit >= 0:
					var bank := _bank_of(int(node.get_meta("shooter")), int(node.get_meta("bank")))
					_fx.hit(node.global_position, str(bank.get("collision_sound", "")))
				node.queue_free()
			"damaged":
				if int(e["follower"]) == 0 and int(e["change"]) < 0:
					_fx.player_hit()
					var n := _node_of(0)
					if n != null:
						_play_clip(n, "damage", false)
				elif int(e["change"]) < 0:
					var n := _node_of(int(e["follower"]))
					if n != null:
						_play_clip(n, "damage", false)
			"died":
				var i := int(e["follower"])
				var n := _node_of(i)
				if n == null:
					continue
				_play_clip(n, "die", false)
				_dying[i] = DEATH_VISIBLE_S
				var f: Dictionary = _info.get(i, {})
				# Only a craft with guns explodes. A race pad "dies" each time it is used (the content's own pad
				# script), so it keeps just its own die clip and Death sound (ADR-0049 amendment 4).
				if (f.get("banks", []) as Array).is_empty():
					_fx.sound(_sound_of(i, "Death"), n.global_position)
				else:
					_fx.destroyed(n.global_position, _sound_of(i, "Death"), float(f.get("radius_mm", 2000)) / 1000.0)
			"animation":
				var n := _node_of(int(e["follower"]))
				if n != null:
					_play_clip(n, str(e["animation"]), int(e["looping"]) != 0)
			"animation_removed":
				var n := _node_of(int(e["follower"]))
				if n != null:
					for ap in _base_players(n):
						for l in [ap] + (ap as AnimationPlayer).get_meta("lanes", []):
							if (l as AnimationPlayer).current_animation == str(e["animation"]).to_lower():
								(l as AnimationPlayer).stop()


# Real-time timers: how long a destroyed craft stays drawn and an exploding bullet stays up.
func _tick_timers(delta: float) -> void:
	var held: bool = world.audio_clock_held()
	var dt := 0.0 if held else delta
	for i in _dying.keys():
		_dying[i] = float(_dying[i]) - dt
		if float(_dying[i]) <= 0.0:
			_dying.erase(i)
			var n := _node_of(int(i))
			if n != null:
				n.visible = false
	for k in range(_fading.size() - 1, -1, -1):
		_fading[k]["left"] = float(_fading[k]["left"]) - dt
		if float(_fading[k]["left"]) <= 0.0:
			if is_instance_valid(_fading[k]["node"]):
				(_fading[k]["node"] as Node3D).queue_free()
			_fading.remove_at(k)


# The race craft's lean eases toward the steer last sent (full steer, BANK_MAX_DEG), and holds while the clock is
# held (a pause). A turret, or the end of the session, has none.
func _lean(view: Dictionary, delta: float) -> void:
	if str(view["kind"]) != "race":
		_bank = 0.0
		return
	if world.audio_clock_held():
		return
	var target := deg_to_rad(BANK_MAX_DEG) * float(_steer_sent) / 1000.0
	_bank = lerpf(_bank, target, 1.0 - exp(-BANK_RATE * delta))
	if absf(_bank) < 1.0e-4 and target == 0.0:
		_bank = 0.0


func _camera(view: Dictionary) -> void:
	if camera == null or _craft == null:
		return
	var craft: Dictionary = view["craft"]
	var q := _quat(craft["rotation_q30"])
	var here := _lerp("craft", clampf(world.minigame_alpha(), 0.0, 1.0))
	if str(view["kind"]) == "turret":
		# The area's own near clip (0.1; the far plane is lifted to the stage's, _stage_clip).
		if view.has("clip_mm"):
			camera.near = maxf(0.01, float((view["clip_mm"] as PackedInt64Array)[0]) / 1000.0)
		var b := Basis(q) * _aim_basis(craft)
		if _eye_in_aim:
			camera.global_transform = Transform3D(b, here) * _eye
		else:
			camera.global_transform = Transform3D(b, here + _eye.origin)
		camera.global_transform = camera.global_transform * _cam_offset
		return
	var forward := (q * Vector3(0.0, 0.0, -1.0)).normalized()
	var from := here - forward * CHASE_BACK_M + Vector3(0.0, CHASE_UP_M, 0.0)
	camera.look_at_from_position(from, here + forward * CHASE_AHEAD_M, Vector3.UP)
	camera.global_transform = camera.global_transform * _cam_offset


# The aim the core holds: degrees, pitch up first, then yaw (0 looks along core +y, positive turns toward -x).
static func _aim_basis(craft: Dictionary) -> Basis:
	var off: PackedInt64Array = craft["offset_micro"]
	return Basis(Vector3.UP, deg_to_rad(float(off[2]) / 1.0e6)) * Basis(Vector3.RIGHT, deg_to_rad(float(off[0]) / 1.0e6))


func _unhandled_input(event: InputEvent) -> void:
	if not active():
		return
	if event is InputEventKey and not event.echo:
		var used := false
		if KEYMAP.matches(event, KEYMAP.MINIGAME_STEER_LEFT):
			_steer_left = event.pressed
			used = true
		elif KEYMAP.matches(event, KEYMAP.MINIGAME_STEER_RIGHT):
			_steer_right = event.pressed
			used = true
		elif KEYMAP.matches(event, KEYMAP.MINIGAME_FIRE):
			_fire_key = event.pressed
			used = true
		elif KEYMAP.matches(event, KEYMAP.MINIGAME_JUMP):
			_jump_key = event.pressed
			used = true
		if used:
			get_viewport().set_input_as_handled()
	elif event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		_fire_mouse = event.pressed
		get_viewport().set_input_as_handled()
	elif event is InputEventMouseMotion and world.minigame_kind() == "turret":
		var per_px := float(SETTINGS.get_value(SETTINGS.MINIGAME_AIM_SENSITIVITY))
		# The first aim axis is pitch (up is positive), the second is yaw.
		world.minigame_aim(-event.relative.y * per_px, -event.relative.x * per_px)
		get_viewport().set_input_as_handled()


func _send_input(turret: bool, delta: float) -> void:
	var steer := 0
	if _steer_left:
		steer -= 1000
	if _steer_right:
		steer += 1000
	var pad := _pad_state()
	steer += int(round(float(pad["steer"]) * 1000.0))
	if turret and not world.audio_clock_held():
		_aim_with_pad(pad.get("aim", Vector2.ZERO), delta)
	_set_input(clampi(steer, -1000, 1000), _fire_key or _fire_mouse or bool(pad["fire"]), _jump_key or bool(pad.get("jump", false)), false)


# Turns the guns by a stick: fine near the middle and quick at the edge, as the right stick turns the camera.
func _aim_with_pad(stick: Vector2, delta: float) -> void:
	if stick.length() <= PAD_DEADZONE:
		return
	var turned := stick * stick.length() * PAD_AIM_PIXELS * delta * float(SETTINGS.get_value(SETTINGS.MINIGAME_AIM_SENSITIVITY))
	world.minigame_aim(-turned.y, -turned.x)


func _set_input(steer: int, fire: bool, jump: bool, release: bool) -> void:
	if release:
		_steer_left = false
		_steer_right = false
		_fire_key = false
		_fire_mouse = false
		_jump_key = false
		_steer_sent = 0
		_bank = 0.0
		return
	_steer_sent = steer
	world.minigame_set_input(steer, fire, jump)



# A bullet keeps its meshes and loses its emitters (sprites and particles at any tier): they are drawn for a
# model the size of a creature and swamp a bullet seen from a turret. The hit is the effect of minigame_fx.gd.
func _strip_emitters(model: Node) -> void:
	for type in ["MultiMeshInstance3D", "GPUParticles3D", "CPUParticles3D"]:
		for n in model.find_children("*", type, true, false):
			n.get_parent().remove_child(n)
			n.free()


# A lane no clip runs on: it keeps its pose and holds no clip, so its mixer writes nothing until it is used again.
static func _free_lane(lane: AnimationPlayer) -> void:
	lane.stop(true)
	lane.set_meta("clip", "")
	var lib := lane.get_animation_library("")
	for old in lib.get_animation_list():
		lib.remove_animation(old)


# ---- the gamepad (controller interface): the left stick steers, either stick aims, A or RT fires or shifts gear, X jumps ----

# Takes or gives back the pad for the MINIGAME context (pad_input.gd), so gamepad.gd presses nothing
# in the world while a session runs.
func _hold_pad_context(on: bool) -> void:
	if on == _pad_context:
		return
	_pad_context = on
	var pad := get_node_or_null("/root/PadInput")
	if pad == null:
		return
	if on:
		pad.push_context(pad.MINIGAME, self)
	else:
		pad.pop_context(self)


# {"steer": -1..1, "aim": Vector2, "fire": bool, "jump": bool} from the pad: the left stick's X beyond a dead zone,
# the stick that is pushed further, A or the right trigger, X.
func _pad_state() -> Dictionary:
	if pad_source.is_valid():
		return pad_source.call()
	var pads := Input.get_connected_joypads()
	if pads.is_empty():
		return {"steer": 0.0, "aim": Vector2.ZERO, "fire": false, "jump": false}
	var d := int(pads[0])
	var left := Vector2(Input.get_joy_axis(d, JOY_AXIS_LEFT_X), Input.get_joy_axis(d, JOY_AXIS_LEFT_Y))
	var right := Vector2(Input.get_joy_axis(d, JOY_AXIS_RIGHT_X), Input.get_joy_axis(d, JOY_AXIS_RIGHT_Y))
	var x := left.x
	if absf(x) < PAD_DEADZONE:
		x = 0.0
	var fire := Input.is_joy_button_pressed(d, JOY_BUTTON_A) or Input.get_joy_axis(d, JOY_AXIS_TRIGGER_RIGHT) > 0.5
	return {"steer": x, "aim": left if left.length() > right.length() else right, "fire": fire, "jump": Input.is_joy_button_pressed(d, JOY_BUTTON_X)}
