# SPDX-License-Identifier: GPL-3.0-or-later
#
# Ambient light of an actor that matches the room it stands in.
# (Its surroundings are sampled, not only the floor under it.)
# The rooms are shown by their lightmaps, which hold the authored light; a
# creature has none, so it would be lit by one flat area colour wherever it
# stands. Here the light around each of the nearest actors is sampled: rays from
# its chest (down, up and eight ways round) onto the room's camera collision, the
# triangle's second UV set, the lightmap's colour where each ray lands. The mean
# of those, weighted (see RAYS), is the light that reaches the actor from its
# surroundings, which is what a creature's ambient light should be. (Sampling
# only the floor under the feet: a creature standing on a dark patch of
# floor between two lit walls became a silhouette.) The actor gets that as its
# ambient light, through a ReflectionProbe whose ambient colour replaces the
# environment's inside its box (Godot has no per-object ambient). The probe
# renders nothing (cull mask 0, updated once) and gives no reflection (intensity
# 0): it is only the carrier.
#
# The ambient-only lamps of a lightmapped room are not Godot lights; each adds
# its colour x multiplier x the original's attenuation to the ambient this gives an actor
# (`_target_at`, `area_lighting.ambient_lamp_colour`). An actor with no probe misses them.
#
# Directional room light (effects tier 1 and up, tier 0 is the original flat look).
# The same rays, read by direction, give each probed actor an ambient cube (the side facing a lit
# wall is the lit side), and the actors' fill (area_lighting.gd ActorFill, a light from one fixed
# direction everywhere) follows the room: FILL_KEEP of it stays, the rest comes from the direction
# the room's light comes from, and all of it dims where the actor stands in the dark against the
# rest of the area. The shader side is shaders/actor_ambient.gdshaderinc, in model_fx.gdshader
# and surface.gdshader (AMBIENT_DIR); an actor's plain StandardMaterial3Ds are swapped for their
# model_fx twins per instance (`light_meshes`). At the defaults those draw as Godot's own, so a
# prop, a creature with no probe and the previews are unchanged.
#
# Presentation only: nothing here feeds back into the core. Needs the
# `mesh_instance` meta on the camera collision's shapes (module.gd).
extends Node3D

const MAX_PROBES := 12
# One pass every SAMPLE_SECONDS looks at which actors are near; each pass samples
# the rays of at most SAMPLES_PER_PASS actors (the longest unsampled first), so
# 12 actors are all sampled again about every 0.2 s without a hitch in one frame.
const SAMPLE_SECONDS := 0.07
const SAMPLES_PER_PASS := 4
# The colour moves to its target at this fraction per second (so walking across
# a lightmap's edge does not pop).
const SMOOTH_RATE := 5.0
# Ambient of an actor = the mean of the lightmap colours around it x GAIN, mixed
# with the area's ambient and floored, so a black lightmap texel is not a black
# creature. A room surface shows diffuse x lightmap x the lighting's lightmap
# gain, and light that reaches a creature from such a wall has been through the
# wall's own colour (about 0.7), so GAIN is that gain's share, `lightmap_gain`
# times SURFACE_ALBEDO.
#
# Colour spaces: the room shader decodes the lightmap to linear light and multiplies
# (shaders/room_lightmap.gdshader), and Godot decodes a ReflectionProbe's ambient colour from sRGB
# (measured: a white sphere in a probe of 0.5 grey draws 0.5, not 0.735). So the mean and the area
# mix are taken in linear light (the area's ARE colour is sRGB and is decoded first) and the result
# is encoded to sRGB for the probe. Until then the linear mean went into the sRGB slot and was
# decoded a second time: an actor got about a quarter of the light of the floor it stood on
# (Davik in `tar_m08aa`'s hangar, 0.31 -> 0.076) and looked pasted into bright rooms.
const SURFACE_ALBEDO := 0.75
# How far above and below a point `floor_light` looks for the floor (metres): a room's floor is not exactly the walkmesh.
const FLOOR_REACH := 0.6
const AREA_MIX := 0.25
# The floor of the ambient, per channel: this much of the area's ambient (1: the
# lightmaps only ever add light to the area's own colour, which is what the
# unlit surfaces of the same room get), never below ABSOLUTE_FLOOR.
const FLOOR_OF_AREA := 1.0
const ABSOLUTE_FLOOR := 0.16
# Rays from the chest: [direction, share of the mean, length in metres]. The
# shares sum to 1. A ray that hits nothing (or a surface with no lightmap) counts
# as the area's ambient. Down is the floor's bounce, up the ceiling's, the eight
# round are the walls (a little above level, so they clear the floor's edge).
# The lengths reach the far side of a large room: at 6 m up and 10 m round, 9 of the
# 10 rays of an actor in `tar_m08aa`'s hangar found nothing and its light was the area's alone, the
# same from every side. A ray samples the light coming from its direction, which does not fade
# with distance, so a far wall counts as much as a near one.
const CHEST := 1.0
const RAY_DOWN := 3.3
const FLOOR_SHARE := 0.2
const CEILING_SHARE := 0.2
const WALL_SHARE := 0.6
const CEILING_LENGTH := 25.0
const WALL_LENGTH := 45.0
const WALL_RAYS := 8
const PROBE_SIZE := Vector3(3.0, 3.6, 3.0)

# Directional room light (shaders/actor_ambient.gdshaderinc), from effects tier 1. The
# same rays, read by direction: each face of an ambient cube (+X, -X, +Y, -Y, +Z, -Z, world) is the
# mean of the rays weighted by how far they point its way, mixed with the area's ambient as the
# mean is but not floored. The floor keeps an actor's overall light as it was (most lightmap light
# is under it), so the direction is carried as a ratio: a face is the probe's ambient times how much
# brighter or darker that face's light is than the mean, per channel in linear light (Godot reads
# the probe's ambient colour as sRGB), kept within RATIO_MIN..RATIO_MAX. The shader gets each face's
# change from the probe's ambient, times DIRECTIONAL.
const DIRECTIONAL := 1.0
const RATIO_MIN := 0.45
const RATIO_MAX := 2.0
const FACES: Array[Vector3] = [Vector3.RIGHT, Vector3.LEFT, Vector3.UP, Vector3.DOWN, Vector3.BACK, Vector3.FORWARD]
const FACE_PARAMS: Array[StringName] = [&"amb_xp", &"amb_xn", &"amb_yp", &"amb_yn", &"amb_zp", &"amb_zn"]
# The share of the actors' directional lights (area_lighting.gd ActorFill, a light from a fixed
# direction that stands in for the room's main light) that reaches an actor: by how bright the light
# round it is (the luminance of the lightmap mean before the area mix, plus the ambient-only lamps)
# against the mean of every sample taken in the area so far. All of it from FILL_REL of that mean
# up, less below in proportion, never under FILL_MIN; all of it until FILL_SAMPLES have been taken.
const FILL_REL := 0.6
const FILL_MIN := 0.35
const FILL_SAMPLES := 8
# FILL_KEEP of the fill stays the light from a fixed direction (it keeps a figure's shape the same
# everywhere); the rest comes back from the direction of the room's light (`room_fill`): each face
# of the cube gets it by how bright the room is that way against the brightest way, ROOM_FILL_BASE
# of it whatever the direction.
const FILL_KEEP := 0.5
const ROOM_FILL_BASE := 0.25
# A pushed value changes by at least this much before it is pushed again.
const PUSH_EPSILON := 0.002
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
# On a material made by `light_meshes`.
const LIT_META := &"cot_ambient_dir"
# Plain lit StandardMaterial3D -> its model_fx.gdshader twin with AMBIENT_DIR (or null: none).
static var _lit := {}

var stats := {"probes": 0, "samples": 0, "misses": 0, "late_reads": 0}
var enabled := true
var _actors: Callable
var _camera: Camera3D
var _lighting: Node3D
var _mask := 0
var _tracked := {}
var _meshes := {}
# Lightmap -> its Image, null for one that cannot be read.
var _images := {}
var _timer := 0.0
var _clock := 0.0
var _rays: Array = rays()
var _on := true
var _dir_on := false
var _lum_sum := 0.0
var _lum_count := 0
# `--lighting-dir=0` turns the directional part off, to compare; `--lighting-dir-log` prints each
# sample's light, fill share and biggest face change (for tuning).
var directional_on := not OS.get_cmdline_user_args().has("--lighting-dir=0")
var _log := OS.get_cmdline_user_args().has("--lighting-dir-log")


# `actors` returns the Array of actor Node3Ds (the entity holders); `mask` is the
# physics layer of the room's camera collision.
func setup(actors: Callable, camera: Camera3D, lighting: Node3D, mask: int) -> void:
	_actors = actors
	_camera = camera
	_lighting = lighting
	_mask = mask


func apply_mode(on: bool) -> void:
	_on = on
	if not _on:
		_release_all()


func reset() -> void:
	_release_all()
	forget_meshes()
	_lit.clear()


## Reads what the rays need to know of a room's mesh, its triangles and its lightmap, while the area loads. Both come back
## from the graphics card, which has to finish its frame first: read when a ray first met the mesh, as someone walked
## past it, that held up a frame by 20 to 40 ms.
func learn(mesh: Mesh) -> void:
	_mesh_data(mesh)


## Another area: its rooms are learnt as they are built.
func forget_meshes() -> void:
	_meshes.clear()
	_images.clear()


func _release_all() -> void:
	for id in _tracked:
		var t: Dictionary = _tracked[id]
		if is_instance_valid(t.probe):
			t.probe.queue_free()
		_clear_meshes(t)
	_tracked.clear()
	_lum_sum = 0.0
	_lum_count = 0
	stats.probes = 0


func update(delta: float) -> void:
	if not (_on and enabled) or not _actors.is_valid() or not is_inside_tree():
		if not enabled:
			_release_all()
		return
	# The directional part follows the effects tier (tier 0 is the original look).
	var dir_on := directional_on and MODERN_FX.at_least(MODERN_FX.LOW)
	if dir_on != _dir_on:
		_dir_on = dir_on
		for id in _tracked:
			_clear_meshes(_tracked[id])
			if _dir_on:
				light_meshes(_tracked[id].meshes)
	_clock += delta
	_timer -= delta
	if _timer <= 0.0:
		_timer = SAMPLE_SECONDS
		_resample()
	var step := minf(1.0, delta * SMOOTH_RATE)
	for id in _tracked:
		var t: Dictionary = _tracked[id]
		if is_instance_valid(t.probe):
			t.colour = t.colour.lerp(t.target, step)
			t.probe.ambient_color = t.colour
		if _dir_on:
			for i in FACES.size():
				t.faces[i] = (t.faces[i] as Color).lerp(t.faces_target[i], step)
			t.fill = lerpf(t.fill, t.fill_target, step)
			_push(t)


# The ambient cube and the fill share of `t` onto the meshes of its actor, when they moved enough
# (or the meshes changed) since the last push.
func _push(t: Dictionary) -> void:
	var moved: bool = t.pushed_faces.is_empty() or absf(float(t.fill) - float(t.pushed_fill)) > PUSH_EPSILON
	if not moved:
		for i in FACES.size():
			var a: Color = t.faces[i]
			var b: Color = t.pushed_faces[i]
			if maxf(absf(a.r - b.r), maxf(absf(a.g - b.g), absf(a.b - b.b))) > PUSH_EPSILON:
				moved = true
				break
	if not moved:
		return
	for found in t.meshes:
		# Validity first: casting a freed mesh is itself an error (a body rebuilt under its probe).
		if not is_instance_valid(found):
			continue
		var mi := found as GeometryInstance3D
		if mi == null:
			continue
		for i in FACES.size():
			var c: Color = t.faces[i]
			mi.set_instance_shader_parameter(FACE_PARAMS[i], Vector4(c.r, c.g, c.b, 0.0))
		mi.set_instance_shader_parameter(&"amb_fill", t.fill)
	t.pushed_faces = (t.faces as Array).duplicate()
	t.pushed_fill = t.fill


# Back to the defaults (no change, all of the fill) on the meshes of `t`'s actor.
func _clear_meshes(t: Dictionary) -> void:
	for found in t.get("meshes", []):
		# Validity first: casting a freed mesh is itself an error (a body rebuilt under its probe).
		if not is_instance_valid(found):
			continue
		var mi := found as GeometryInstance3D
		if mi == null:
			continue
		for name in FACE_PARAMS:
			mi.set_instance_shader_parameter(name, Vector4.ZERO)
		mi.set_instance_shader_parameter(&"amb_fill", 1.0)
	unlight_meshes(t.get("meshes", []))
	t["pushed_faces"] = []


# The meshes of `actor` that a push reaches (its body, head, worn and held models).
static func meshes_of(actor: Node) -> Array:
	return actor.find_children("*", "GeometryInstance3D", true, false)


# Gives the surfaces of `meshes` (an actor's) that the importer's plain lit StandardMaterial3D
# draws the same material on model_fx.gdshader with AMBIENT_DIR (scripts/mesh_fx.gd), which takes
# the directional room light. Per instance (a surface override), so the model's other users, such
# as the inventory's preview, keep theirs; a surface that already has an override, or another kind
# of material, is left alone. At the defaults the two draw the same picture
# (smoke/actor_ambient_look.gd). Returns the surfaces swapped.
static func light_meshes(meshes: Array) -> int:
	var swapped := 0
	for found in meshes:
		if not is_instance_valid(found):
			continue
		var mi := found as MeshInstance3D
		if mi == null or mi.mesh == null:
			continue
		for s in mi.mesh.get_surface_count():
			if mi.get_surface_override_material(s) != null:
				continue
			var material := mi.mesh.surface_get_material(s)
			if not (material is StandardMaterial3D):
				continue
			if not _lit.has(material):
				var made: Variant = MESH_FX.lit_from_standard(material as StandardMaterial3D)
				if made is ShaderMaterial:
					(made as ShaderMaterial).set_meta(LIT_META, true)
				_lit[material] = made
			if _lit[material] != null:
				mi.set_surface_override_material(s, _lit[material])
				swapped += 1
	return swapped


# Takes back what `light_meshes` gave.
static func unlight_meshes(meshes: Array) -> void:
	for found in meshes:
		if not is_instance_valid(found):
			continue
		var mi := found as MeshInstance3D
		if mi == null or mi.mesh == null:
			continue
		for s in mi.mesh.get_surface_count():
			var shown := mi.get_surface_override_material(s)
			if shown != null and shown.has_meta(LIT_META):
				mi.set_surface_override_material(s, null)


## A probe that gives whatever stands in it `colour` as its ambient light, and nothing else.
static func make_probe(colour: Color) -> ReflectionProbe:
	var probe := ReflectionProbe.new()
	probe.name = "AmbientProbe"
	probe.size = PROBE_SIZE
	probe.position = Vector3(0.0, PROBE_SIZE.y * 0.5 - 0.3, 0.0)
	probe.interior = true
	probe.cull_mask = 0
	# Full: Godot 4.8 scales the ambient colour by it too (4.7 scaled only the reflection, and this was 0).
	# The probe sees nothing (no layers, interior), so it reflects black as it did then.
	probe.intensity = 1.0
	probe.update_mode = ReflectionProbe.UPDATE_ONCE
	probe.ambient_mode = ReflectionProbe.AMBIENT_COLOR
	probe.ambient_color = colour
	probe.ambient_color_energy = 1.0
	probe.blend_distance = 0.5
	return probe


func _resample() -> void:
	var eye := _camera.global_position
	var near: Array = []
	for found in _actors.call():
		var actor := found as Node3D
		if actor == null or not is_instance_valid(actor) or not actor.is_visible_in_tree():
			continue
		near.append([actor.global_position.distance_squared_to(eye), actor])
	near.sort_custom(func(a, b): return a[0] < b[0])
	var keep := {}
	var due: Array = []
	for i in mini(MAX_PROBES, near.size()):
		var actor: Node3D = near[i][1]
		var id := actor.get_instance_id()
		keep[id] = true
		if not _tracked.has(id):
			# A new actor gets its colour at once.
			var light := _light_at(actor.global_position)
			var target: Color = light.colour
			var probe := make_probe(target)
			actor.add_child(probe)
			_tracked[id] = {
				"probe": probe, "colour": target, "target": target, "stamp": _clock,
				"faces": (light.faces as Array).duplicate(), "faces_target": light.faces,
				"fill": light.fill, "fill_target": light.fill,
				"meshes": meshes_of(actor), "pushed_faces": [], "pushed_fill": 1.0,
			}
			if _dir_on:
				light_meshes(_tracked[id].meshes)
		else:
			due.append([_tracked[id].stamp, actor])
	# The longest unsampled first, a few at a time.
	due.sort_custom(func(a, b): return a[0] < b[0])
	for i in mini(SAMPLES_PER_PASS, due.size()):
		var actor: Node3D = due[i][1]
		var t: Dictionary = _tracked[actor.get_instance_id()]
		var light := _light_at(actor.global_position)
		t.target = light.colour
		t.faces_target = light.faces
		t.fill_target = light.fill
		t.stamp = _clock
		# Worn and held models come and go: a changed mesh list is pushed again in full.
		var meshes := meshes_of(actor)
		if meshes != t.meshes:
			t.meshes = meshes
			t.pushed_faces = []
			if _dir_on:
				light_meshes(meshes)
	for id in _tracked.keys():
		if not keep.has(id):
			var t: Dictionary = _tracked[id]
			if is_instance_valid(t.probe):
				t.probe.queue_free()
			_clear_meshes(t)
			_tracked.erase(id)
	stats.probes = _tracked.size()


# The rays of an actor: [direction, share, length]. Built once.
static func rays() -> Array:
	var out: Array = [
		[Vector3.DOWN, FLOOR_SHARE, RAY_DOWN],
		[Vector3.UP, CEILING_SHARE, CEILING_LENGTH],
	]
	for i in WALL_RAYS:
		var a := TAU * float(i) / float(WALL_RAYS)
		out.append([Vector3(cos(a), 0.15, sin(a)).normalized(), WALL_SHARE / float(WALL_RAYS), WALL_LENGTH])
	return out


# The probe's ambient colour (sRGB, as Godot reads it) from the lightmap colours the rays found:
# `colours` holds a Color (linear lightmap value) or null (no hit, no lightmap there) for each of
# `shares`; `area` is the area's ambient (sRGB). The mixed mean (`mixed_of`), floored per channel.
# Pure.
static func combine(colours: Array, shares: Array, area: Color, gain: float) -> Color:
	var sum := mixed_of(colours, shares, area, gain)
	return Color(maxf(sum.r, floor_of(area.r)), maxf(sum.g, floor_of(area.g)), maxf(sum.b, floor_of(area.b)), 1.0)


# The mean of the rays mixed with the area's ambient at AREA_MIX, in linear light, encoded to sRGB;
# not floored. Pure.
static func mixed_of(colours: Array, shares: Array, area: Color, gain: float) -> Color:
	var mixed := mean_linear(colours, shares, area, gain).lerp(_linear(area), AREA_MIX)
	return _srgb(mixed)


# The weighted mean of the light the rays found, in linear light, before the area mix and the
# floor: a Color (a linear lightmap value, scaled by `gain`) or null (counts as `area`, an sRGB
# colour, decoded) for each of `shares`; the area's when every share is 0. Pure.
static func mean_linear(colours: Array, shares: Array, area: Color, gain: float) -> Color:
	var area_lin := _linear(area)
	var total := 0.0
	var sum := Color(0.0, 0.0, 0.0, 1.0)
	for i in shares.size():
		var share: float = shares[i]
		var c: Color = (colours[i] as Color) * gain if colours[i] is Color else area_lin
		sum.r += c.r * share
		sum.g += c.g * share
		sum.b += c.b * share
		total += share
	if total > 0.0:
		return Color(sum.r / total, sum.g / total, sum.b / total, 1.0)
	return area_lin


# `mean_linear` encoded to sRGB, the space of the area's colour and the probe's. Pure.
static func mean_of(colours: Array, shares: Array, area: Color, gain: float) -> Color:
	return _srgb(mean_linear(colours, shares, area, gain))


# The six faces of the ambient cube (FACES order), sRGB: the mean of the rays weighted by their
# share times how far they point the face's way, mixed with the area's ambient (`mixed_of`), not
# floored. `dirs` are the rays' directions. Pure.
static func faces_of(colours: Array, shares: Array, dirs: Array, area: Color, gain: float) -> Array:
	var out := []
	for face in FACES:
		var weights := []
		for i in shares.size():
			weights.append(float(shares[i]) * maxf(0.0, (dirs[i] as Vector3).dot(face)))
		out.append(mixed_of(colours, weights, area, gain))
	return out


static func _linear(c: Color) -> Color:
	var l := Color(c.r, c.g, c.b, 1.0).srgb_to_linear()
	return Color(l.r, l.g, l.b, 1.0)


# Encodes linear light to sRGB; a channel above 1 is kept (linear_to_srgb clamps it), so a lamp-lit
# room's mean is not cut at white.
static func _srgb(c: Color) -> Color:
	var out := Color(0.0, 0.0, 0.0, 1.0)
	for i in 3:
		var v: float = c[i]
		out[i] = Color(v, v, v).linear_to_srgb().r if v <= 1.0 else pow(v, 1.0 / 2.4) * 1.055 - 0.055
	return out


# What the shader adds per face (see DIRECTIONAL): `probe` (the probe's ambient colour) times the
# ratio of each face to `mean` (the unfloored mean, as faces_of makes them), in linear light, less
# `probe`. Pure.
static func face_deltas(faces: Array, mean: Color, probe: Color) -> Array:
	var m := mean.srgb_to_linear()
	var p := probe.srgb_to_linear()
	var out := []
	for f in faces:
		var c := (f as Color).srgb_to_linear()
		out.append(Color(
				p.r * (_ratio(c.r, m.r) - 1.0) * DIRECTIONAL,
				p.g * (_ratio(c.g, m.g) - 1.0) * DIRECTIONAL,
				p.b * (_ratio(c.b, m.b) - 1.0) * DIRECTIONAL, 0.0))
	return out


static func _ratio(face: float, mean: float) -> float:
	return clampf(face / maxf(mean, 1e-3), RATIO_MIN, RATIO_MAX)


# The part of the fill that comes from the room's direction, per face (FACES order), in linear
# light: `fill_rgb` (the fill as it reaches a surface facing it) x (1 - FILL_KEEP) x `share` x
# (ROOM_FILL_BASE + (1 - ROOM_FILL_BASE) x the face's luminance over the brightest face's). `faces`
# as faces_of makes them. Pure.
static func room_fill(faces: Array, fill_rgb: Color, share: float) -> Array:
	var lums := []
	var brightest := 0.0
	for f in faces:
		var l := _luminance((f as Color).srgb_to_linear())
		lums.append(l)
		brightest = maxf(brightest, l)
	var out := []
	for l in lums:
		var w: float = float(l) / brightest if brightest > 0.0 else 1.0
		var k := (1.0 - FILL_KEEP) * share * (ROOM_FILL_BASE + (1.0 - ROOM_FILL_BASE) * w)
		out.append(Color(fill_rgb.r * k, fill_rgb.g * k, fill_rgb.b * k, 0.0))
	return out


# The share of the fill at a place whose light has luminance `lum`, when the samples of the area so
# far have mean luminance `mean` over `count` samples. Pure.
static func fill_share(lum: float, mean: float, count: int) -> float:
	if count < FILL_SAMPLES or mean <= 0.0:
		return 1.0
	return clampf(lum / (FILL_REL * mean), FILL_MIN, 1.0)


static func _luminance(c: Color) -> float:
	return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b


# The least ambient of a channel whose area value is `area_channel`.
static func floor_of(area_channel: float) -> float:
	return maxf(ABSOLUTE_FLOOR, FLOOR_OF_AREA * area_channel)


# The ambient colour at `at` (world): the mean of the lightmap light the rays from
# its chest find (see RAYS), mixed with the area's ambient; the area's alone when
# nothing around it has a lightmap.
func _target_at(at: Vector3) -> Color:
	return _light_at(at).colour


# The light at `at` (world): {colour: the probe's ambient colour, faces: the ambient cube's changes
# (face_deltas), fill: the fill's share}. With no lightmap round it, the area's ambient, no change
# by direction and all of the fill.
func _light_at(at: Vector3) -> Dictionary:
	var area: Color = _lighting.actor_ambient()
	# The ambient-only lamps of the room add their colour (area_lighting.gd).
	var lamps: Color = _lighting.ambient_lamp_colour(at + Vector3.UP * CHEST) if _lighting.has_method("ambient_lamp_colour") else Color(0, 0, 0, 0)
	var none := []
	for i in FACES.size():
		none.append(Color(0, 0, 0, 0))
	var out := {"colour": Color(area.r + lamps.r, area.g + lamps.g, area.b + lamps.b, 1.0), "faces": none, "fill": 1.0}
	var space := get_world_3d().direct_space_state
	if space == null:
		return out
	var chest := at + Vector3.UP * CHEST
	var colours: Array = []
	var shares: Array = []
	var dirs: Array = []
	var any := false
	for ray in _rays:
		var found: Variant = _ray_colour(space, chest, chest + (ray[0] as Vector3) * float(ray[2]))
		colours.append(found)
		shares.append(ray[1])
		dirs.append(ray[0])
		any = any or found != null
	if not any:
		return out
	var gain: float = float(_lighting.lightmap_gain) * SURFACE_ALBEDO
	var base := combine(colours, shares, area, gain)
	out.colour = Color(base.r + lamps.r, base.g + lamps.g, base.b + lamps.b, 1.0)
	var mixed := mixed_of(colours, shares, area, gain)
	var faces := faces_of(colours, shares, dirs, area, gain)
	out.faces = face_deltas(faces, mixed, base)
	var raw := mean_linear(colours, shares, area, gain)
	var lum := _luminance(Color(raw.r + lamps.r, raw.g + lamps.g, raw.b + lamps.b))
	_lum_sum += lum
	_lum_count += 1
	var share := fill_share(lum, _lum_sum / float(_lum_count), _lum_count)
	# The fill: FILL_KEEP of it stays the fixed light, the rest comes from the room's own direction.
	var fill_rgb: Color = _lighting.fill_light() if _lighting.has_method("fill_light") else Color(0, 0, 0)
	if fill_rgb.r + fill_rgb.g + fill_rgb.b > 0.0:
		var room := room_fill(faces, fill_rgb, share)
		for i in FACES.size():
			var d: Color = out.faces[i]
			var r: Color = room[i]
			out.faces[i] = Color(d.r + r.r, d.g + r.g, d.b + r.b, 0.0)
		out.fill = share * FILL_KEEP
	else:
		out.fill = share
	if _log:
		var spread := 0.0
		for d in out.faces:
			spread = maxf(spread, maxf(absf((d as Color).r), maxf(absf((d as Color).g), absf((d as Color).b))))
		print("lightmap_probes: light lum %.3f ref %.3f fill %.2f mean %s biggest face change %.3f" % [lum, _lum_sum / float(_lum_count), out.fill, out.colour, spread])
	return out


# The lightmap colour (linear) where the ray from `from` to `to` hits the room's
# camera collision, or null.
func _ray_colour(space: PhysicsDirectSpaceState3D, from: Vector3, to: Vector3) -> Variant:
	var query := PhysicsRayQueryParameters3D.create(from, to, _mask)
	var hit := space.intersect_ray(query)
	stats.samples += 1
	if hit.is_empty():
		stats.misses += 1
		return null
	var collider := hit.get("collider") as CollisionObject3D
	var face: int = int(hit.get("face_index", -1))
	if collider == null or face < 0:
		stats.misses += 1
		return null
	var owner_id := collider.shape_find_owner(int(hit.get("shape", 0)))
	var shape_node := collider.shape_owner_get_owner(owner_id) as Node
	var mesh_instance: Variant = shape_node.get_meta("mesh_instance", null) if shape_node != null else null
	if not (mesh_instance is MeshInstance3D) or not is_instance_valid(mesh_instance):
		stats.misses += 1
		return null
	var lm: Variant = _sample(mesh_instance as MeshInstance3D, face, hit["position"])
	if lm == null:
		stats.misses += 1
	return lm


## The baked light (linear) of the floor under `at`, a point on the floor, or null where the floor has no lightmap.
func floor_light(at: Vector3) -> Variant:
	var space := get_world_3d().direct_space_state
	if space == null:
		return null
	return _ray_colour(space, at + Vector3(0.0, FLOOR_REACH, 0.0), at - Vector3(0.0, FLOOR_REACH, 0.0))


## Whether a room's surface is within CEILING_LENGTH above `at` (the feet of an actor).
func under_roof(at: Vector3) -> bool:
	if not is_inside_tree():
		return false
	var space := get_world_3d().direct_space_state
	if space == null:
		return false
	var chest := at + Vector3.UP * CHEST
	return not space.intersect_ray(PhysicsRayQueryParameters3D.create(chest, chest + Vector3.UP * CEILING_LENGTH, _mask)).is_empty()


# The lightmap colour (linear) at the point `world_pos` of triangle `face` of the
# trimesh built from `mi.mesh` (the triangles of all its surfaces, in order), or
# null when it has none there.
func _sample(mi: MeshInstance3D, face: int, world_pos: Vector3) -> Variant:
	if not _meshes.has(mi.mesh):
		stats.late_reads += 1
	var data := _mesh_data(mi.mesh)
	var tri := face
	for surface in data:
		if tri < surface.triangles:
			var local := mi.global_transform.affine_inverse() * world_pos
			return _surface_colour(surface, tri, local)
		tri -= surface.triangles
	return null


func _mesh_data(mesh: Mesh) -> Array:
	if _meshes.has(mesh):
		return _meshes[mesh]
	var out := []
	# A sprite's quad and the like (PrimitiveMesh) have no lightmap.
	for s in mesh.get_surface_count() if mesh is ArrayMesh else 0:
		var arrays := mesh.surface_get_arrays(s)
		var entry := {"triangles": 0, "image": null}
		if mesh.surface_get_primitive_type(s) == Mesh.PRIMITIVE_TRIANGLES and arrays.size() > Mesh.ARRAY_INDEX:
			var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
			var indices: Variant = arrays[Mesh.ARRAY_INDEX]
			var count: int = (indices as PackedInt32Array).size() if indices != null else verts.size()
			entry.triangles = count / 3
			entry.verts = verts
			entry.indices = indices
			var material := mesh.surface_get_material(s)
			# The lightmap is on the first UV set in the variants built with LIGHTMAP_UV1.
			entry.uvs = arrays[Mesh.ARRAY_TEX_UV if _lightmap_on_uv1(material) else Mesh.ARRAY_TEX_UV2]
			entry.image = _lightmap_image(material)
		out.append(entry)
	_meshes[mesh] = out
	return out


func _lightmap_image(material: Material) -> Image:
	var texture: Texture2D = null
	if material is ShaderMaterial:
		texture = material.get_shader_parameter("lightmap_tex")
	elif material is BaseMaterial3D:
		texture = material.ao_texture
	if texture == null:
		return null
	# The surfaces of a room share their lightmaps.
	if not _images.has(texture):
		var image := texture.get_image()
		if image != null:
			image.clear_mipmaps()
			if image.is_compressed():
				image.decompress()
		_images[texture] = image
	return _images[texture]


func _surface_colour(surface: Dictionary, tri: int, local: Vector3) -> Variant:
	var image: Image = surface.image
	var uv2: PackedVector2Array = surface.uvs if surface.uvs != null else PackedVector2Array()
	if image == null or uv2.is_empty():
		return null
	var verts: PackedVector3Array = surface.verts
	var indices: Variant = surface.indices
	var ia := tri * 3
	var ib := ia + 1
	var ic := ia + 2
	if indices != null and (indices as PackedInt32Array).size() > 0:
		var idx: PackedInt32Array = indices
		ia = idx[ia]
		ib = idx[ib]
		ic = idx[ic]
	if maxi(ia, maxi(ib, ic)) >= uv2.size():
		return null
	var w := _barycentric(local, verts[ia], verts[ib], verts[ic])
	var uv := uv2[ia] * w.x + uv2[ib] * w.y + uv2[ic] * w.z
	var px := clampi(int(uv.x * image.get_width()), 0, image.get_width() - 1)
	var py := clampi(int(uv.y * image.get_height()), 0, image.get_height() - 1)
	return image.get_pixel(px, py).srgb_to_linear()


static func _barycentric(p: Vector3, a: Vector3, b: Vector3, c: Vector3) -> Vector3:
	var v0 := b - a
	var v1 := c - a
	var v2 := p - a
	var d00 := v0.dot(v0)
	var d01 := v0.dot(v1)
	var d11 := v1.dot(v1)
	var d20 := v2.dot(v0)
	var d21 := v2.dot(v1)
	var denom := d00 * d11 - d01 * d01
	if absf(denom) < 1e-12:
		return Vector3(1.0, 0.0, 0.0)
	var v := (d11 * d20 - d01 * d21) / denom
	var w := (d00 * d21 - d01 * d20) / denom
	return Vector3(1.0 - v - w, v, w)


# Whether a surface's lightmap is on the first UV set: the room shader variants
# built with LIGHTMAP_UV1 (scripts/area_lighting.gd, surface_materials.gd), or a
# glTF material whose AO texture is not on UV2.
static func _lightmap_on_uv1(material: Material) -> bool:
	if material is ShaderMaterial:
		var shader := (material as ShaderMaterial).shader
		return shader != null and shader.code.contains("#define LIGHTMAP_UV1")
	if material is BaseMaterial3D:
		return not (material as BaseMaterial3D).ao_on_uv2
	return false
