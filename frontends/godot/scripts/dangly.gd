# SPDX-License-Identifier: GPL-3.0-or-later
#
# Swaying danglymeshes. Hair, robes, cloth, lekku, banners and
# plants in KotOR are danglymeshes: a mesh whose vertices carry a "constraint"
# (how free each is to move; the converter writes it as the vertex weight
# TEXCOORD_2, which Godot's glTF importer puts in CUSTOM0.x: 0 pinned, 1 fully
# free) and three numbers for the whole mesh (`displacement`, `tightness`,
# `period`, in `extras.kotor.mesh.dangly`). The original wobbles the free vertices
# by a fixed pattern. This hangs a damped spring on each mesh and lets the world
# move it. Presentation only: nothing here decides an outcome.
#
# How it works. scripts/mesh_fx.gd (`prepare`, called by module.gd for every model
# it builds) puts the mesh into the group GROUP, remembers where its free end is
# (`anchor`, the centroid of the free vertices, in the mesh's own space) and gives
# its materials the vertex displacement of shaders/model_fx.gdshaderinc. Every
# frame `update` finds the meshes of the group, takes the world position of each
# one's anchor, and runs a spring on the offset of the free end from where it
# would hang at rest:
#
#   offset'' = -k accel(anchor) - 2 zeta w (1 - drag) v(anchor) - w^2 offset - 2 zeta w offset'
#
# so a mesh trails behind when its parent moves (walking, running, a turn of the
# head, the clip of a parent bone), swings back, overshoots and settles. A mesh
# whose parent stands still stands still too: there is no idle wind (owner
# Bastila's hair kept oscillating while she stood still). The offset is held within
# `displacement` (times `--dangly-gain`), moved into the mesh's own space, and
# handed to the shader as the instance uniform `fx_sway`; the shader moves each
# vertex by that offset times its weight (eased toward its square: a strand
# bends more toward its free end) and adds a small travelling flutter while it
# swings (its strength follows the spring's speed, so it dies away as the mesh
# settles). Nothing is
# done per vertex on the CPU; per mesh, a few vector operations. The materials
# are shared by every creature that uses the model. The shadow pass uses the same
# vertex function, so shadows sway too.
#
# Meshes farther than MAX_DISTANCE from the camera, or hidden, stand still. While
# the world's clock is held the springs and the flutter stop.
#
# `--dangly=0|1` (default 1; F3) and `--dangly-gain=<n>` (default 3: the content's
# `displacement` is 1.5 to 2.5 cm for hair and cloth, which on a model a few metres from the camera is
# hardly seen; 1 is the content's number as it is).
extends RefCounted

const GROUP := "cotoroid_dangly"
const SWAY := "fx_sway"
const FLUTTER := "fx_flutter"

const DEFAULT_GAIN := 3.0           # the content swings 1.5 to 2.5 cm; modern look, see --dangly-gain
const MAX_DISTANCE := 40.0        # metres from the camera
const MAX_RADIUS := 0.6           # metres, the largest swing ever allowed
const MIN_RADIUS := 0.004         # below this the mesh is not worth moving
const MAX_STEP := 0.05            # seconds, the largest frame the spring integrates (a longer one is a hitch: no swing)
const ACCEL_SMOOTHING := 0.05     # seconds, the time constant of the parent's acceleration (frames of unequal length make it noisy)
const SUBSTEP := 1.0 / 90.0
const DRAG_FOLLOW := 0.93         # the share of the parent's velocity the damper follows
const MAX_ACCEL := 60.0           # metres per second squared, a clamp on the parent's acceleration
const FORCE_SCALE := 0.2           # the share of the parent's acceleration that reaches the free end (hair is not a free mass)
const HARD_LIMIT := 1.5           # times the radius: the spring never runs further; what is shown is limited softly to the radius
const TELEPORT_SPEED := 25.0      # metres per second; faster is a jump, not a move
const FLUTTER_SHARE := 0.05       # the flutter amplitude at full swing, as a share of the swing radius
const FLUTTER_FULL := 0.25        # the spring speed, in radius x omega, at which the flutter is at full strength
const FLUTTER_SMOOTHING := 0.3    # seconds, the time constant of the flutter's strength
const FLUTTER_OFF := 0.01         # below this strength the flutter is sent as zero
const FLUTTER_SPEED := 3.1        # radians per second
const FLUTTER_SCALE := 9.0        # radians per metre of the mesh

## The setting (`--dangly`, F3).
var enabled := true
## Scales every mesh's `displacement` (`--dangly-gain`).
var gain := DEFAULT_GAIN

# Counts for the HUD and the checks.
var stats := {"meshes": 0, "moving": 0, "far": 0}

var _state := {}


## Reads `--dangly=` and `--dangly-gain=`; returns the arguments it did not take.
func parse_args(args: PackedStringArray) -> PackedStringArray:
	var rest := PackedStringArray()
	for arg in args:
		if arg.begins_with("--dangly-gain="):
			gain = clampf(arg.substr(14).to_float(), 0.0, 10.0)
		elif arg.begins_with("--dangly="):
			var value := arg.substr(9)
			if value == "0":
				enabled = false
			elif value == "1":
				enabled = true
			else:
				printerr("unknown --dangly value: %s" % value)
		else:
			rest.append(arg)
	return rest


func set_enabled(on: bool, tree: SceneTree = null) -> void:
	if enabled == on:
		return
	enabled = on
	if not on:
		_state.clear()
		if tree != null:
			for found in tree.get_nodes_in_group(GROUP):
				_rest(found as GeometryInstance3D)
		stats["moving"] = 0


func toggle(tree: SceneTree) -> void:
	set_enabled(not enabled, tree)


func text() -> String:
	return "dangly %s: meshes %d, moving %d, far %d (gain %.2f)" % [
		"on" if enabled else "off", stats.meshes, stats.moving, stats.far, gain]


## The swing parameters of a danglymesh with these numbers (`extras.kotor.mesh.dangly`).
## Provisional: `period` and `tightness` are read as they were found to be used in
## other engines, loosely; a mesh swings between about 1 and 3.5 times a second and
## is underdamped. {radius (metres), omega (radians per second), zeta (damping ratio)}
static func spring_for(displacement: float, tightness: float, period: float, gain_: float) -> Dictionary:
	var tight := clampf(tightness, 0.0, 12.0)
	var per := clampf(period, 0.0, 12.0)
	var hz := clampf(0.9 + 0.22 * tight + 0.12 * per, 1.0, 3.5)
	return {
		"radius": clampf(displacement * gain_, 0.0, MAX_RADIUS),
		"omega": TAU * hz,
		"zeta": clampf(0.28 + 0.035 * tight, 0.28, 0.7),
	}


## One frame. `camera` culls by distance; `held` is the world's clock hold.
func update(tree: SceneTree, camera: Camera3D, delta: float, held: bool) -> void:
	var meshes := tree.get_nodes_in_group(GROUP)
	stats["meshes"] = meshes.size()
	if not enabled:
		stats["moving"] = 0
		return
	var eye := camera.global_position if camera != null else Vector3.ZERO
	var step := delta if delta <= MAX_STEP else 0.0
	var moving := 0
	var far := 0
	var seen := {}
	for found in meshes:
		var mi := found as MeshInstance3D
		if mi == null or not mi.is_inside_tree() or not mi.is_visible_in_tree():
			continue
		var info: Dictionary = mi.get_meta("cotoroid_fx", {})
		var spec: Dictionary = info.get("dangly", {})
		if spec.is_empty():
			continue
		var id := mi.get_instance_id()
		seen[id] = true
		var xf := mi.global_transform
		var anchor_world := xf * (spec["anchor"] as Vector3)
		if camera != null and anchor_world.distance_to(eye) > MAX_DISTANCE:
			far += 1
			if _state.has(id):
				_rest(mi)
				_state.erase(id)
			continue
		var st: Dictionary = _state.get(id, {})
		if st.is_empty():
			st = _new_state(id, anchor_world, spec)
			_state[id] = st
		var radius: float = st["radius"]
		if radius < MIN_RADIUS:
			continue
		if not held and step > 0.0:
			_step(st, anchor_world, step)
		else:
			# Held, or a frame too long to trust: follow the parent without a swing.
			st["anchor"] = anchor_world
			st["vel"] = Vector3.ZERO
			st["accel"] = Vector3.ZERO
		moving += 1
		_send(mi, st, xf)
	for id in _state.keys():
		if not seen.has(id):
			_state.erase(id)
	stats["moving"] = moving
	stats["far"] = far


func _new_state(id: int, anchor_world: Vector3, spec: Dictionary) -> Dictionary:
	var sp := spring_for(float(spec["displacement"]), float(spec["tightness"]), float(spec["period"]), gain)
	var s := float(hash(id) & 0xffff) / 65535.0
	return {
		"radius": sp["radius"], "omega": sp["omega"], "zeta": sp["zeta"],
		"anchor": anchor_world, "vel": Vector3.ZERO, "accel": Vector3.ZERO,
		"d": Vector3.ZERO, "vd": Vector3.ZERO, "shown": Vector3.ZERO,
		"flutter": s * TAU, "activity": 0.0,
		"sent": Vector4(INF, 0.0, 0.0, 0.0), "sent_flutter": Vector4(INF, 0.0, 0.0, 0.0),
	}


# Advances the spring of one mesh by `dt` seconds with its anchor now at `anchor_world`.
func _step(st: Dictionary, anchor_world: Vector3, dt: float) -> void:
	var prev: Vector3 = st["anchor"]
	var vel_prev: Vector3 = st["vel"]
	var vel := (anchor_world - prev) / dt
	if vel.length() > TELEPORT_SPEED:
		# A jump (a teleport, a module change): no swing.
		st["anchor"] = anchor_world
		st["vel"] = Vector3.ZERO
		st["d"] = Vector3.ZERO
		st["accel"] = Vector3.ZERO
		st["vd"] = Vector3.ZERO
		st["shown"] = Vector3.ZERO
		st["activity"] = 0.0
		return
	var raw := (vel - vel_prev) / dt
	if raw.length() > MAX_ACCEL:
		raw = raw.normalized() * MAX_ACCEL
	var accel: Vector3 = (st["accel"] as Vector3).lerp(raw, 1.0 - exp(-dt / ACCEL_SMOOTHING))
	st["accel"] = accel
	st["anchor"] = anchor_world
	st["vel"] = vel
	var radius: float = st["radius"]
	var w: float = st["omega"]
	var z: float = st["zeta"]
	var d: Vector3 = st["d"]
	var vd: Vector3 = st["vd"]
	st["flutter"] = fmod(float(st["flutter"]) + FLUTTER_SPEED * dt, TAU * 50.0)
	var drag := 2.0 * z * w * (1.0 - DRAG_FOLLOW) * vel
	var n := maxi(1, ceili(dt / SUBSTEP))
	var h := dt / float(n)
	for i in n:
		var acc := -accel * FORCE_SCALE - drag - w * w * d - 2.0 * z * w * vd
		vd += acc * h
		d += vd * h
		var l := d.length()
		if l > radius * HARD_LIMIT:
			var dir := d / l
			d = dir * radius * HARD_LIMIT
			var out := vd.dot(dir)
			if out > 0.0:
				vd -= dir * (out * 1.3)   # a soft stop that gives a little back
	st["d"] = d
	st["vd"] = vd
	# The flutter's strength follows how fast the spring moves: none at rest.
	var target := clampf(vd.length() / (FLUTTER_FULL * radius * w), 0.0, 1.0) if radius > 0.0 else 0.0
	st["activity"] = lerpf(float(st["activity"]), target, 1.0 - exp(-dt / FLUTTER_SMOOTHING))
	# What is shown: the offset, limited softly to the radius (tanh), so a hard run does not pin it.
	var len := d.length()
	st["shown"] = d * (radius * tanh(len / radius) / len) if len > 0.00001 else Vector3.ZERO


# Hands the state to the shader: the offset in the mesh's own space and the flutter.
func _send(mi: GeometryInstance3D, st: Dictionary, xf: Transform3D) -> void:
	var local := xf.basis.inverse() * (st["shown"] as Vector3)
	var sway := Vector4(local.x, local.y, local.z, 1.0)
	var sent: Vector4 = st["sent"]
	if absf(sent.x - sway.x) + absf(sent.y - sway.y) + absf(sent.z - sway.z) + absf(sent.w - sway.w) > 0.00002:
		mi.set_instance_shader_parameter(SWAY, sway)
		st["sent"] = sway
	var radius: float = st["radius"]
	var activity: float = st["activity"]
	var amplitude := radius * FLUTTER_SHARE * activity if activity >= FLUTTER_OFF else 0.0
	var flutter := Vector4(amplitude, FLUTTER_SCALE, float(st["flutter"]), 0.0)
	var sent_f: Vector4 = st["sent_flutter"]
	if (amplitude > 0.0 and absf(sent_f.z - flutter.z) > 0.001) or absf(sent_f.x - flutter.x) > 0.00001:
		mi.set_instance_shader_parameter(FLUTTER, flutter)
		st["sent_flutter"] = flutter


# Back to the pose the model was authored in.
func _rest(mi: GeometryInstance3D) -> void:
	if mi == null or not is_instance_valid(mi):
		return
	mi.set_instance_shader_parameter(SWAY, Vector4(0.0, 0.0, 0.0, 0.0))
	mi.set_instance_shader_parameter(FLUTTER, Vector4(0.0, 0.0, 0.0, 0.0))


## The offset of the free end last sent for `mi`, in world space (zero if none), for the checks.
func offset_of(mi: Node) -> Vector3:
	var st: Dictionary = _state.get(mi.get_instance_id(), {})
	return st.get("shown", Vector3.ZERO)


## The sway last sent to the shader for `mi` (w = 1 when on), for the checks.
func sent_of(mi: Node) -> Vector4:
	var st: Dictionary = _state.get(mi.get_instance_id(), {})
	var v: Vector4 = st.get("sent", Vector4(INF, 0.0, 0.0, 0.0))
	return v if v.x != INF else Vector4.ZERO


## The flutter last sent to the shader for `mi` (x is its amplitude in metres), for the checks.
func flutter_of(mi: Node) -> Vector4:
	var st: Dictionary = _state.get(mi.get_instance_id(), {})
	var v: Vector4 = st.get("sent_flutter", Vector4(INF, 0.0, 0.0, 0.0))
	return v if v.x != INF else Vector4.ZERO
