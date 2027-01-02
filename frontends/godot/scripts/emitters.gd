# SPDX-License-Identifier: GPL-3.0-or-later
#
# Particle emitters of converted KotOR models (ADR-0004 §7). The converter
# keeps each emitter as a plain node with its parameters in
# `extras.kotor.emitter` and `extras.kotor.static_controllers`, and converts
# its particle texture into the cache (`emitter.texture_uri`, relative to the
# glb). `apply` gives every `fountain` emitter a CPUParticles3D that follows
# those parameters the way reone draws them (9417f636,
# src/libs/scene/node/emitter.cpp and particle.cpp): a particle is born at a
# random point of the emitter's xsize x ysize rectangle (centimetres), flies
# along the emitter's local +Z (glTF +Y) inside the spread cone at velocity +
# random(0, randvel), lives lifeexp seconds, and blends size, colour and alpha
# start -> mid -> end with the midpoint at half its life; the texture is an
# x_grid x y_grid flipbook played from framestart to frameend (over the life,
# or at fps when fps is set). Particles are unlit camera-facing billboards in the `normal` render
# mode; the other modes turn as the `single` sprites do (`_SHEET_PARTICLE_SHADER`).
#
# Without this the smoke that fills the dark dead ends of the end_m01aa
# corridors is missing, and the walls behind it, which the lightmaps bake to
# black, show as black panels.
#
# `apply` also draws every `single` emitter as one sprite (the
# section "single emitters in every model" below) and gives the emitters that an
# animation keys their switches (`bind`, `update`, `drive`). It draws
# `explosion` emitters as bursts that an animation event fires (`detonate`,
# scripts/fx_burst.gd), and chunk fountains and lightning through their own
# scripts. It counts as skipped the emitters with no texture, birth rate, life
# or size. The `single` and `explosion` emitters of the blaster-bolt and
# muzzle-flash models are drawn by `fx_attach` (end of this file), which
# combat_fx.gd calls on instances that have had their sprites stripped.
# Behind `FX.research_v04`: `mass` pulls particles of every render mode with its sign,
# `drag` acts on point-to-point attraction emitters only and exponentially, `particlerot` spins in radians a second,
# `linked` emitters are ribbons (fx_ribbon.gd), a bolt's `motion_blur` streak grows from the muzzle.
# Presentation only: nothing here decides an outcome.
extends RefCounted

const CLIP_SHARE := preload("res://scripts/clip_share.gd")
const FX := preload("res://scripts/fx_particles.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")
const LIGHTNING_FX := preload("res://scripts/fx_lightning.gd")
const CHUNKS_FX := preload("res://scripts/fx_particles_chunks.gd")
const BURST_FX := preload("res://scripts/fx_burst.gd")
const RIBBON_FX := preload("res://scripts/fx_ribbon.gd")
const CLOCK := preload("res://scripts/fx_clock.gd")
const FLAGS := preload("res://scripts/emitter_flags.gd")
const MAX_PARTICLES := 1024

static var _textures := {}
static var _traits := {}


# Adds particles under every emitter node below `model_root`, a scene
# generated from the .glb at `glb_path`, and a sprite for every `single` one.
# If `model_root` carries `TRACKS_META` (`read_tracks`), emitters that a clip
# keys are drawn so that `update` can switch them. Returns counts: emitters
# found, drawn and skipped, and the sprite counts of `_new_sprite_stats`. With
# `moves` false the model's clips are never played (a room with its loops off:
# `ROOM_LOOPS.sprites_follow`), so a sprite whose parents a clip moves is still a fixed one.
static func apply(model_root: Node, glb_path: String, moves := true) -> Dictionary:
	var stats := _new_sprite_stats()
	var tracks: Dictionary = model_root.get_meta(TRACKS_META, {}) if model_root.has_meta(TRACKS_META) else {}
	var keyed := _keyed(tracks)
	var nodes := _emitter_nodes(model_root)
	var has_single := false
	for node in nodes:
		if str(_kotor(node).get("emitter", {}).get("update", "")) == "single":
			has_single = true
			break
	var animated := _animated_nodes(model_root) if has_single and moves else {}
	var groups := {}
	for node in nodes:
		stats["emitters"] += 1
		var kind := str(_kotor(node).get("emitter", {}).get("update", ""))
		stats["fields_unread"] += _unread_fields(_kotor(node).get("emitter", {}))
		FLAGS.count(_kotor(node).get("emitter", {}), stats)
		var drawn := false
		if kind == "single":
			drawn = _add_sprite(node, model_root, glb_path, tracks, keyed, animated, groups, stats)
		elif kind == "lightning":
			drawn = _add_lightning(node)
		elif kind == "fountain" and str(_kotor(node).get("emitter", {}).get("chunk", "")) != "":
			drawn = _add_chunks(node, glb_path, tracks)
		elif kind == "explosion":
			drawn = _add_burst(node, glb_path, tracks, stats, model_root)
		else:
			drawn = _add_particles(node, glb_path, tracks, stats)
		if drawn:
			stats["drawn"] += 1
			if keyed.has(String(node.name).to_lower()):
				stats["tracked"] += 1
		else:
			stats["skipped"] += 1
	_build_groups(model_root, groups, stats)
	return stats


# Audit C10: which of an emitter's exported fields are acted
# on, and which are not and why.
#   render_order        acted on for the `single` sprites: their render priority (see _ordered).
#   two_sided           nothing to do: every emitter sprite is already drawn with culling off.
#   flags               read from its place since converter v18 (the old word was the bytes of the
#                       depth texture name, "NULL"); acted on: `random` (random first frame of a
#                       flipbook) and `inherit` (particles ride the emitter); the rest counted by bit in
#                       `flag_seen.<name>`, with what was acted on in `flag_acted.<name>` (flat integer keys, added up by creature_model.gd) (see emitter_flags.gd).
#   loop, spawn_type, blast_radius, blast_length, dead_space
#                       not acted on yet (the K1CP models carry them on 8, 29, 8, 5 and 82 emitters of
#                       8,870): counted in `fields_unread` so they are not lost silently.
#   control_point_smoothing  an integer 1 read as a float (1.4e-45) on 25 lightning emitters: no value.
# Provisional until a research spec covers the emitter header (no spec does).
static func _unread_fields(e: Variant) -> int:
	if not (e is Dictionary):
		return 0
	var seen: bool = int(e.get("loop", 0)) != 0 or int(e.get("spawn_type", 0)) != 0
	seen = seen or (float(e.get("blast_radius", 0.0)) > 0.0 and float(e.get("blast_length", 0.0)) > 0.0)
	seen = seen or (float(e.get("dead_space", 0.0)) > 0.0 and str(e.get("render", "")) == "aligned_to_particle_dir")
	return 1 if seen else 0


# A copy of `material` that draws over the materials of lower `order` (the emitter's `render_order`,
# 0 to 8 in the K1CP models; higher is drawn later, as in KotOR.js), on top of the particles' own
# priority (`FX.OVER_WATER_PRIORITY`). `material` itself when the order is 0. Shared per material and order.
static var _ordered_materials := {}


static func _ordered(material: Material, order: int) -> Material:
	if order <= 0 or material == null:
		return material
	var key := "%d|%d" % [material.get_instance_id(), order]
	if not _ordered_materials.has(key):
		var copy := material.duplicate() as Material
		copy.render_priority = clampi(material.render_priority + order, mini(material.render_priority, 0), 127)
		_ordered_materials[key] = copy
	return _ordered_materials[key]


static func _kotor(node: Node) -> Dictionary:
	if not node.has_meta("extras"):
		return {}
	var extras: Variant = node.get_meta("extras", null)
	if not (extras is Dictionary):
		return {}
	var kotor: Variant = extras.get("kotor", null)
	return kotor if kotor is Dictionary else {}


static func _emitter_nodes(node: Node) -> Array:
	var out := []
	if node is Node3D and _kotor(node).get("type", "") == "emitter":
		out.append(node)
	for child in node.get_children():
		out.append_array(_emitter_nodes(child))
	return out


# A static controller's first value (the converter writes them as arrays).
static func _value(controllers: Dictionary, key: String, fallback: float) -> float:
	var v: Variant = controllers.get(key, null)
	if v is Array and not v.is_empty():
		return float(v[0])
	return fallback


static func _colour(controllers: Dictionary, key: String, alpha: float) -> Color:
	var v: Variant = controllers.get(key, null)
	if v is Array and v.size() >= 3:
		return Color(float(v[0]), float(v[1]), float(v[2]), alpha)
	return Color(1.0, 1.0, 1.0, alpha)


static func _texture(path: String) -> Texture2D:
	if not _textures.has(path):
		# No mipmaps asked (a v18 PNG is uploaded as it is; a v19 DDS always carries its chain).
		var tex := CACHE_TEXTURES.texture(path, false)
		_textures[path] = tex
		_traits[path] = FX.texture_traits(CACHE_TEXTURES.image(path)) if tex != null else {}
	return _textures[path]


# What the modern classes read of a texture (`_texture` must have loaded it).
static func _texture_traits(path: String) -> Dictionary:
	return _traits.get(path, {})


# A lightning emitter: a bolt ribbon (fx_lightning.gd); nothing at tier 0.
static func _add_lightning(node: Node3D) -> bool:
	var kotor := _kotor(node)
	var view := LIGHTNING_FX.make(kotor.get("emitter", {}), kotor.get("static_controllers", {}),
		hash(String(node.name)) & 0x7fffffff)
	if view == null:
		return false
	node.add_child(view)
	FX.register_extra(view, FX.LIGHTNING)
	return true


# A chunk fountain: mesh particles of the emitter's chunk model (fx_particles_chunks.gd).
static func _add_chunks(node: Node3D, glb_path: String, tracks: Dictionary) -> bool:
	if glb_path == "":
		return false
	var kotor := _kotor(node)
	var birthrate := _tracked_max(tracks, String(node.name).to_lower(), "birthrate", 0.0)
	var view := CHUNKS_FX.make(kotor.get("emitter", {}), kotor.get("static_controllers", {}), glb_path,
		hash(String(node.name)) & 0x7fffffff, birthrate)
	if view == null:
		return false
	node.add_child(view)
	FX.register_extra(view, FX.CHUNK)
	return true


# An `explosion` emitter: a burst of its birth-rate particles, fired by a `detonate` event of a
# clip (`detonate`) or by `fx_attach` (chunks only), drawn by scripts/fx_burst.gd.
static func _add_burst(node: Node3D, glb_path: String, tracks: Dictionary, stats: Dictionary, root: Node) -> bool:
	var kotor := _kotor(node)
	var e: Dictionary = kotor.get("emitter", {})
	if str(e.get("chunk", "")) != "":
		var birthrate := _tracked_max(tracks, String(node.name).to_lower(), "birthrate", 0.0)
		return BURST_FX.add_chunks(node, e, kotor.get("static_controllers", {}), glb_path, birthrate, stats, root)
	return _add_particles(node, glb_path, tracks, stats, true, root)


static func _add_particles(node: Node3D, glb_path: String, tracks: Dictionary = {}, stats: Dictionary = {}, burst := false, root: Node = null) -> bool:
	var kotor := _kotor(node)
	var e: Dictionary = kotor.get("emitter", {})
	var c: Dictionary = kotor.get("static_controllers", {})
	if e.get("update", "") != ("explosion" if burst else "fountain") or str(e.get("chunk", "")) != "":
		return false
	var uri := str(e.get("texture_uri", ""))
	# An emitter that a clip switches on is built for the highest rate it reaches.
	var birthrate := maxf(_value(c, "birthrate", 0.0), _tracked_max(tracks, String(node.name).to_lower(), "birthrate", 0.0))
	var life := _value(c, "lifeexp", 0.0)
	var sizes := [_value(c, "sizestart", 0.0), _value(c, "sizemid", 0.0), _value(c, "sizeend", 0.0)]
	var size_max: float = sizes.max()
	if uri == "" or birthrate <= 0.0 or life <= 0.0 or size_max <= 0.0:
		return false
	var texture := _texture(glb_path.get_base_dir().path_join(uri).simplify_path())
	if texture == null:
		return false
	# A `linked` emitter that no clip switches is a ribbon, at every tier: N live particles
	# draw N - 1 joined segments (fx_ribbon.gd), not N sprites. One a clip keys keeps its sprites (the switch, colour
	# and size reach CPUParticles3D only).
	if FX.research_v04 and not burst and str(e.get("render", "")) == "linked" and not _keyed(tracks).has(String(node.name).to_lower()):
		var ribbon := RIBBON_FX.make(e, c, texture, birthrate, hash(String(node.name)) & 0x7fffffff)
		if ribbon != null:
			node.add_child(ribbon)
			return true

	var p := CPUParticles3D.new()
	p.name = BURST_FX.NAME if burst else "Particles"
	p.amount = clampi(ceili(birthrate * life), 1, MAX_PARTICLES)
	p.lifetime = life
	p.preprocess = life
	if burst:
		# All the birth-rate particles at once, when the event fires; nothing before it.
		p.amount = clampi(ceili(birthrate), 1, BURST_FX.MAX_BURST)
		p.preprocess = 0.0
		p.one_shot = true
		p.explosiveness = 1.0
		p.emitting = false
	# INHERIT in the normal render mode: the particles ride the emitter (emitter_flags.gd).
	p.local_coords = FLAGS.rides(e)
	if p.local_coords:
		FLAGS.acted(stats, "inherit")
	p.draw_order = CPUParticles3D.DRAW_ORDER_VIEW_DEPTH
	# Emitters are ordered against each other by where they stand, not by the centre of their bounds: those bounds move as
	# puffs are born and die, so two overlapping emitters swapped order and a whole sheet of puffs jumped in front for a
	# few frames.
	p.sorting_use_aabb_center = false
	if "use_fixed_seed" in p:
		p.use_fixed_seed = true
		p.seed = hash(String(node.name)) & 0x7fffffff
	# Born on the emitter's rectangle: KotOR local x and y (centimetres) are
	# glTF local x and -z.
	p.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
	p.emission_box_extents = Vector3(
		0.005 * _value(c, "xsize", 0.0), 0.0, 0.005 * _value(c, "ysize", 0.0))
	p.direction = Vector3.UP
	p.spread = clampf(rad_to_deg(0.5 * _value(c, "spread", 0.0)), 0.0, 180.0)
	# `mass` pulls every particle down, in every render mode and update kind (each step
	# `vel.z -= dt * mass * 9.81`, KotOR Z being glTF Y): positive falls, negative lifts, 0 none. Before v0.4.0 only a
	# sheet (render mode 1-3) fell, with `mass` clamped to 0..3 (the Hidden Bek base's drips).
	p.gravity = Vector3(0.0, -FX.sheet_pull(e, c), 0.0)
	var velocity := _value(c, "velocity", 0.0)
	p.initial_velocity_min = velocity
	p.initial_velocity_max = velocity + maxf(0.0, _value(c, "randvel", 0.0))
	# `drag`: only a point-to-point attraction emitter applies it, `velocity *= pow(drag, dt)` each step, which
	# Godot's linear damping makes exactly with a decaying curve at the mean launch speed (FX.drag_profile). A standard
	# emitter or a bezier one ignores it. With FX.research_v04 off: the old even slowing of every emitter.
	var drag := FX.drag_profile(e, c, life)
	if not drag.is_empty():
		p.initial_velocity_min = float(drag["speed"])
		p.initial_velocity_max = p.initial_velocity_min
		p.damping_min = float(drag["damping"])
		p.damping_max = p.damping_min
		p.damping_curve = drag["curve"]
		FLAGS.acted(stats, "p2p")
	elif not FX.research_v04:
		p.damping_min = FX.drag_damping(c, life)
		p.damping_max = p.damping_min
	# `particlerot`, radians a second, spins the quad about its own normal (about the view axis for a camera-facing
	# one); `aligned_to_particle_dir` keeps the orientation it was born with.
	var turn := FX.spin_degrees(e, c)
	p.angular_velocity_min = turn
	p.angular_velocity_max = turn

	var mode := FX.render_mode(e)
	var heights := FX.sheet_heights(e, c)
	if heights.is_empty():
		p.scale_amount_curve = FX.size_curve(sizes, size_max)
	else:
		# A sheet with its own height: Y scale is the height, X and Z the width.
		size_max = maxf(size_max, float(heights.max()))
		p.split_scale = true
		p.scale_curve_x = FX.size_curve(sizes, size_max)
		p.scale_curve_y = FX.size_curve(heights, size_max)
		p.scale_curve_z = FX.size_curve(sizes, size_max)
	var ramp := Gradient.new()
	ramp.offsets = PackedFloat32Array([0.0, 0.5, 1.0])
	ramp.colors = PackedColorArray([
		_colour(c, "colorstart", _value(c, "alphastart", 1.0)),
		_colour(c, "colormid", _value(c, "alphamid", 1.0)),
		_colour(c, "colorend", _value(c, "alphaend", 1.0)),
	])
	p.color_ramp = ramp

	var h := maxi(int(e.get("x_grid", 1)), 1)
	var v := maxi(int(e.get("y_grid", 1)), 1)
	var frames := h * v
	var fps := _value(c, "fps", 0.0)
	if frames > 1:
		var first := clampi(int(_value(c, "framestart", 0.0)), 0, frames - 1)
		var last := clampi(int(_value(c, "frameend", float(frames - 1))), first, frames - 1)
		var per_life := fps * life if fps > 0.0 else float(last - first + 1)
		p.anim_offset_min = float(first) / frames
		p.anim_offset_max = p.anim_offset_min
		if FLAGS.random_start(e) and last > first:
			# RANDOM: each particle starts at a random frame of the playback range.
			p.anim_offset_max = clampf(float(last + 1) / frames, p.anim_offset_min, 1.0)
			FLAGS.acted(stats, "random")
		p.anim_speed_min = per_life / frames
		p.anim_speed_max = p.anim_speed_min

	var material: Material
	if mode != 0 or str(e.get("blend", "")).begins_with("punch"):
		material = _sheet_particle_material(texture, mode, str(e.get("blend", "")), Vector2(h, v), fps > 0.0)
	else:
		var std := StandardMaterial3D.new()
		std.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		std.billboard_mode = BaseMaterial3D.BILLBOARD_PARTICLES
		std.particles_anim_h_frames = h
		std.particles_anim_v_frames = v
		std.particles_anim_loop = fps > 0.0
		std.vertex_color_use_as_albedo = true
		std.vertex_color_is_srgb = true
		std.albedo_texture = texture
		std.cull_mode = BaseMaterial3D.CULL_DISABLED
		std.render_priority = FX.OVER_WATER_PRIORITY
		match str(e.get("blend", "")):
			"lighten":
				std.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
				std.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
				# Fog is mixed into a fragment before the blend, so an additive quad would add the fog over its black part too.
				std.disable_fog = true
			_:
				std.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		material = std
	var quad := QuadMesh.new()
	quad.size = Vector2(size_max, size_max)
	quad.material = material
	p.mesh = quad
	node.add_child(p)
	# The modern views of the same emitter (tier 1 and up; tier 0 keeps drawing `p`).
	var traits := _texture_traits(glb_path.get_base_dir().path_join(uri).simplify_path())
	if burst:
		BURST_FX.attach(node, p, e, c, texture, traits, float(p.amount), stats, root)
	else:
		FX.attach(node, p, e, c, texture, traits, birthrate, stats)
	return true


# The original particles of a fountain or explosion whose render mode is not `normal` (the
# update mode changes motion and spawning, not orientation): the quad turns as a `single` sprite of that mode does
# (`_SPRITE_SHADER`), built from the particle's own transform. Mode 1 takes the particle's basis, which is the
# emitter's at the particle's birth (or the emitter's now, for one whose particles ride it); mode 2 ignores the
# emitter's rotation; mode 4 (`aligned_to_particle_dir`) takes the particle's birth basis too, X wide and the
# launch axis Z (glTF Y) high, so the quad runs along the travel and never turns to the camera.
# The particle's X scale is the width and its Y scale the height (`split_scale`). Otherwise
# as the StandardMaterial3D the `normal` ones keep: unlit, vertex colour in sRGB, the flipbook of BaseMaterial3D's
# particle animation, and its proximity fade from tier 1 (`soft_distance`, fx_particles.gd `set_soft`), except for a sheet
# that lies in a plane (modes 1 and 2): it has no fade and is drawn SHEET_LIFT nearer the camera, or the floor it lies
# on hides or fades it.
static var _sheet_shaders := {}

const _SHEET_PARTICLE_SHADER := """
shader_type spatial;
render_mode unshaded, cull_disabled, %s;

uniform sampler2D tex : source_color, filter_linear_mipmap;
uniform int mode = 1;
uniform vec2 grid = vec2(1.0);
uniform bool anim_loop = false;
uniform float soft_distance = 0.0;
const float SHEET_LIFT = 0.04;
%s

void vertex() {
	COLOR.rgb = mix(pow((COLOR.rgb + vec3(0.055)) * (1.0 / 1.055), vec3(2.4)), COLOR.rgb * (1.0 / 12.92),
		lessThan(COLOR.rgb, vec3(0.04045)));
	float sx = length(MODEL_MATRIX[0].xyz);
	float sy = length(MODEL_MATRIX[1].xyz);
	mat4 world = mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], INV_VIEW_MATRIX[2], MODEL_MATRIX[3]);
	if (mode == 1) {
		// The emitter's X-Y plane: KotOR X wide, Y (glTF -Z) high, Z (glTF Y) the normal.
		world = mat4(vec4(normalize(MODEL_MATRIX[0].xyz), 0.0), vec4(-normalize(MODEL_MATRIX[2].xyz), 0.0),
			vec4(normalize(MODEL_MATRIX[1].xyz), 0.0), MODEL_MATRIX[3]);
	} else if (mode == 2) {
		// Flat in the world's horizontal plane, facing up: world X wide, KotOR Y (glTF -Z) high.
		world = mat4(vec4(1.0, 0.0, 0.0, 0.0), vec4(0.0, 0.0, -1.0, 0.0), vec4(0.0, 1.0, 0.0, 0.0), MODEL_MATRIX[3]);
	} else if (mode == 3) {
		// Upright on the world's vertical, turning about it to face the camera.
		vec3 up_w = vec3(0.0, 1.0, 0.0);
		vec3 side = cross(up_w, INV_VIEW_MATRIX[3].xyz - MODEL_MATRIX[3].xyz);
		float l = length(side);
		vec3 right_w = l > 0.0001 ? side / l : normalize(INV_VIEW_MATRIX[0].xyz);
		world = mat4(vec4(right_w, 0.0), vec4(up_w, 0.0), vec4(cross(right_w, up_w), 0.0), MODEL_MATRIX[3]);
	} else if (mode == 4) {
		// Along the particle's travel: its birth X wide, Z (glTF Y, the way it is launched) high, fixed.
		world = mat4(vec4(normalize(MODEL_MATRIX[0].xyz), 0.0), vec4(normalize(MODEL_MATRIX[1].xyz), 0.0),
			vec4(normalize(MODEL_MATRIX[2].xyz), 0.0), MODEL_MATRIX[3]);
	}
	float a = INSTANCE_CUSTOM.x;
	world = world * mat4(vec4(cos(a) * sx, -sin(a) * sx, 0.0, 0.0), vec4(sin(a) * sy, cos(a) * sy, 0.0, 0.0),
		vec4(0.0, 0.0, sx, 0.0), vec4(0.0, 0.0, 0.0, 1.0));
	MODELVIEW_MATRIX = VIEW_MATRIX * world;
	if (mode == 1 || mode == 2) {
		// A sheet that lies in a plane (a ripple on the floor, a mark on a wall) is drawn SHEET_LIFT nearer the camera, so
		// the surface it lies on does not hide it: the drips of the Hidden Bek base sit at the floor's height.
		vec3 c_v = MODELVIEW_MATRIX[3].xyz;
		MODELVIEW_MATRIX[3].xyz = c_v * max(1.0 - SHEET_LIFT / max(length(c_v), 0.001), 0.0);
	}
	MODELVIEW_NORMAL_MATRIX = mat3(MODELVIEW_MATRIX);
	float frames = grid.x * grid.y;
	float f = floor(INSTANCE_CUSTOM.z * frames);
	f = anim_loop ? mod(f, frames) : clamp(f, 0.0, frames - 1.0);
	UV /= grid;
	UV += vec2(mod(f, grid.x) / grid.x, floor((f + 0.5) / grid.x) / grid.y);
}

void fragment() {
	vec4 t = texture(tex, UV);
	ALBEDO = t.rgb * COLOR.rgb;
	ALPHA = t.a * COLOR.a;
	%s
}
"""

const _SHEET_SOFT := """if (soft_distance > 0.0) {
		float d = textureLod(depth_tex, SCREEN_UV, 0.0).r;
		vec4 p = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, d, 1.0);
		p.xyz /= p.w;
		ALPHA *= clamp(1.0 - smoothstep(p.z + soft_distance, p.z, VERTEX.z), 0.0, 1.0);
	}"""


# What is behind, moved along the slope of the picture's blurred dots. The same numbers as in the Siloxide frontend
# (`sprite.wgsl`): how far it bends at most (metres), and the mip level of the dots.
const _BEND_HEAD := """uniform sampler2D screen_tex : hint_screen_texture, repeat_disable, filter_linear;
const float BENDS = 0.15;
const float DOTS = 3.0;
float dots(sampler2D t, vec2 uv) {
	return textureLod(t, uv, DOTS).a;
}"""
const _BEND := """
	{
		vec2 stride = exp2(DOTS) / vec2(textureSize(tex, 0));
		vec2 slope = vec2(dots(tex, UV + vec2(stride.x, 0.0)) - dots(tex, UV - vec2(stride.x, 0.0)),
			dots(tex, UV + vec2(0.0, stride.y)) - dots(tex, UV - vec2(0.0, stride.y)));
		// The fade beside something solid, without the picture's own alpha.
		float amount = t.a > 0.0 ? ALPHA / t.a : COLOR.a;
		vec2 metre = vec2(PROJECTION_MATRIX[0][0], abs(PROJECTION_MATRIX[1][1])) * 0.5 / max(-VERTEX.z, 0.5);
		ALBEDO = textureLod(screen_tex, SCREEN_UV + slope * amount * BENDS * metre, 0.0).rgb;
		ALPHA = smoothstep(0.0, 0.02, length(slope) * amount);
	}"""


## The sheet shader for an emitter `blend` (`lighten` adds; `punch`, `punchthrough` and the models' own `punch-through` are
## not seen themselves and bend the picture behind them, as hot air does; any other mixes).
static func _sheet_particle_shader(blend: String) -> Shader:
	var kind := "add" if blend == "lighten" else ("punch" if blend.begins_with("punch") else "mix")
	if not _sheet_shaders.has(kind):
		var shader := Shader.new()
		if kind == "punch":
			shader.code = _SHEET_PARTICLE_SHADER % ["depth_draw_never, blend_mix, fog_disabled",
				"uniform sampler2D depth_tex : hint_depth_texture, filter_nearest;\n" + _BEND_HEAD, _SHEET_SOFT + _BEND]
		else:
			shader.code = _SHEET_PARTICLE_SHADER % ["depth_draw_never, blend_" + kind + (", fog_disabled" if kind == "add" else ""),
				"uniform sampler2D depth_tex : hint_depth_texture, filter_nearest;", _SHEET_SOFT]
		_sheet_shaders[kind] = shader
	return _sheet_shaders[kind]


static func _sheet_particle_material(texture: Texture2D, mode: int, blend: String, grid: Vector2, loop: bool) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.shader = _sheet_particle_shader(blend)
	material.set_shader_parameter("tex", texture)
	material.set_shader_parameter("mode", mode)
	material.set_shader_parameter("grid", grid)
	material.set_shader_parameter("anim_loop", loop)
	# The screen texture holds solid things only. Drawn first, bent air does not wipe out a shadow, smoke or water behind it.
	material.render_priority = RenderingServer.MATERIAL_RENDER_PRIORITY_MIN if blend.begins_with("punch") else FX.OVER_WATER_PRIORITY
	return material


# ---- single emitters in every model, and the switches of their clips ----
#
# The original draws a model's particle emitters whenever the model is shown,
# unless an animation keeps one off. A `single` emitter is one particle held at
# the emitter. Behaviour read from the same reone commit as above (the particle
# and emitter scene nodes); the code is original.
#
#   look        texture (the flipbook's first frame, `framestart`), the colour
#               and alpha at the particle's birth (`colorstart`, `alphastart`),
#               the size (`sizestart` wide and `sizestart_y` high when set, else
#               square; metres), and no lifetime (all but 22 of the 6,524 single
#               emitters of the K1CP stack have `lifeexp` -1). Nothing moves.
#   render      (fountains and explosions the same)
#               normal: a camera-facing quad;
#               billboard_to_local_z: lies in the emitter's own X-Y plane (its
#               local Z, glTF +Y, is the normal) and does not turn;
#               billboard_to_world_z: lies flat in the world's horizontal plane,
#               facing up, and does not turn;
#               aligned_to_world_z: stands upright and turns about the
#               world's vertical to face the camera, its height axis fixed to
#               the world's vertical (EQUIVALENT, medium; the
#               hologram pedestals' figures). Width is the plane's X, height
#               its Y (KotOR.js, reone swaps them).
#               aligned_to_particle_dir: lies fixed in the emitter's X-Z
#               plane, KotOR X wide and Z (glTF +Y, the launch axis) high,
#               and does not turn (low confidence; a fountain's
#               particle takes the emitter's basis at its birth).
#               Any other value is drawn camera-facing.
#   blend       lighten additive (texture colour x tint, texture alpha ignored);
#               anything else alpha-blended.
#   off         birthrate 0, alpha 0 or size 0 (statically: not drawn at all
#               unless some clip keys the emitter, then drawn and switched).
#
# Drawing. An emitter that no clip keys and whose parents no clip moves is a
# fixed quad: all of those with the same texture, mode, blend and frame share
# one MultiMeshInstance3D, each instance carrying its own colour, alpha and size
# (the three big models, with about 1,500 sprites each, become a handful of
# draw calls). The others get
# their own one-instance MultiMeshInstance3D under the emitter node (so they
# follow it when a clip moves it), with a material shared by texture, mode,
# blend and frame and per-instance uniforms for the tint and size, so a
# duplicate of the model can show another clip. MultiMeshInstance3D, not
# MeshInstance3D: the camera collision, the entity bounds and the projectile
# bounds all look at MeshInstance3D and must not see sprites.
#
# Tracks. The converter (version 11) writes each clip's keyed emitter
# controllers as `extras.kotor.emitter_tracks` (ADR-0004 section 15). Godot's
# importer drops animation extras, so `read_tracks(state)` takes them from the
# document JSON, and the caller sets the result as `TRACKS_META` on the model
# root before `apply`. `bind(instance)` lists the instance's emitters that a
# clip keys; `update(instance, clip, time)` samples that clip's tracks (linear
# between keys, held outside them; alpha clamped to [0, 1]) and switches,
# colours and sizes them: a sprite from `birthrate`, `alphastart`,
# `colorstart`, `sizestart`, `sizestart_y`; a fountain from `birthrate` (it
# stops emitting; particles in flight finish), and its alpha, colour and size
# as ratios of the current values to the static ones. A controller the clip
# does not key keeps its static value; no tracks (a cache of version 10) is the
# static look. `drive(instance, player, clock)` chooses the clip and the time:
# the clip the model's AnimationPlayer has assigned, at the player's position
# (so it freezes when the player is paused by the clock hold); with no clip
# assigned, the model's `default` clip looped at `clock` (the caller's
# presentation clock, held with the world's).

const TRACKS_META := "cotoroid_emitter_tracks"   # {clip -> {"length", "nodes": {name -> {controller -> track}}}}
const BOUND_META := "cotoroid_emitter_bound"      # on an instance: the emitters `update` drives
const SPRITE_META := "cotoroid_sprite"            # on a sprite node: "batched" or "dynamic"
const ROWS_META := "cotoroid_sprite_rows"          # on a batch: origins, colours (linear), sizes, offsets
const SPRITE_GROUP := "model_sprites"             # every sprite node, for the setting
const DEFAULT_CLIP := "default"                   # shown when nothing drives the model

## Whether new sprites start visible, and what `set_sprites_visible` last set.
static var sprites_visible := true

static var _sprite_shaders := {}
static var _sprite_materials := {}
static var _unit_mesh: QuadMesh

const _MODES := {
	"normal": 0, "billboard_to_local_z": 1, "billboard_to_world_z": 2, "aligned_to_world_z": 3, "aligned_to_particle_dir": 4,
}

# Same vertex idea as _FX_SHADER (the quad's basis is rebuilt in view space so
# it always faces the camera as asked), with four modes and a size.
const _SPRITE_SHADER := """
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, %s;

global uniform float cot_fx_time;
uniform sampler2D tex : source_color, filter_linear;
%s
uniform vec4 frame = vec4(1.0, 1.0, 0.0, 0.0);
uniform int mode = 0;
// A flipbook that plays: how many frames, from the one `frame` names, and how many a second (0: still).
uniform vec2 flip = vec2(1.0, 0.0);
varying float v_phase;

void vertex() {
	vec3 right_v = vec3(1.0, 0.0, 0.0);
	vec3 up_v = vec3(0.0, 1.0, 0.0);
	if (mode == 1) {
		// The emitter's own X-Y plane (KotOR X wide, Y high; glTF X and -Z): fixed, no turning.
		right_v = normalize((MODELVIEW_MATRIX * vec4(1.0, 0.0, 0.0, 0.0)).xyz);
		up_v = normalize((MODELVIEW_MATRIX * vec4(0.0, 0.0, -1.0, 0.0)).xyz);
	} else if (mode == 2) {
		// Flat in the world's horizontal plane, facing up (world X wide, Y high).
		right_v = normalize((VIEW_MATRIX * vec4(1.0, 0.0, 0.0, 0.0)).xyz);
		up_v = normalize((VIEW_MATRIX * vec4(0.0, 0.0, -1.0, 0.0)).xyz);
	} else if (mode == 3) {
		// Upright on the world's vertical, turning about it to face the camera.
		up_v = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
		vec3 side = cross(up_v, normalize(-MODELVIEW_MATRIX[3].xyz));
		float l = length(side);
		right_v = l > 0.0001 ? side / l : right_v;
	} else if (mode == 4) {
		// Along the emitter's launch axis: KotOR X wide, Z (glTF Y) high, fixed.
		right_v = normalize((MODELVIEW_MATRIX * vec4(1.0, 0.0, 0.0, 0.0)).xyz);
		up_v = normalize((MODELVIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
	}
	MODELVIEW_MATRIX = mat4(vec4(right_v, 0.0), vec4(up_v, 0.0),
		vec4(cross(right_v, up_v), 0.0), MODELVIEW_MATRIX[3]);
	%s
}

void fragment() {
	vec2 offv = %s;
	if (flip.x > 1.0 && flip.y > 0.0) {
		vec2 cells = 1.0 / frame.xy;
		float first = round(offv.y * cells.y) * cells.x + round(offv.x * cells.x);
		float idx = first + floor(mod(cot_fx_time * flip.y + v_phase * flip.x, flip.x));
		offv = vec2(mod(idx, cells.x), floor(idx / cells.x)) * frame.xy;
	}
	vec4 t = texture(tex, UV * frame.xy + offv);
	ALBEDO = t.rgb * %s.rgb;
	ALPHA = %s;
}
"""


static func _new_sprite_stats() -> Dictionary:
	return {
		"emitters": 0, "drawn": 0, "skipped": 0,
		"sprites": 0,            # single emitters drawn
		"sprites_batched": 0,    # ... as an instance of a shared MultiMesh
		"sprites_dynamic": 0,    # ... as their own node (keyed, or under a moving parent)
		"sprite_groups": 0,      # MultiMeshInstance3D nodes made for the batched ones
		"sprites_off": 0,        # single emitters not drawn: off statically and keyed by no clip
		"sprites_unusable": 0,   # single emitters not drawn: chunk, no texture, no size
		"tracked": 0,            # drawn emitters (any kind) that some clip keys
		"render_ordered": 0,     # sprites drawn with their emitter's `render_order` as render priority (C10)
		"fields_unread": 0,      # emitters with a `loop`, `spawn_type`, blast or dead-space value this build does not act on (C10)
		"flags_old_cache": 0,    # emitters of a cache older than converter v18: the word is wrong, unread
	}


## The clips' keyed emitter controllers of a converted model, from the
## document JSON of `state` (a GLTFState after `append_from_file`):
## {clip -> {"length": seconds, "nodes": {lowercase node name -> {controller ->
## {"c": floats per key, "t": times, "v": values, row after row}}}}}. Empty
## when the cache has no tracks (converter version 10 or older). Malformed
## entries are skipped.
static func read_tracks(state: GLTFState) -> Dictionary:
	var out := {}
	var animations: Variant = state.get_json().get("animations", [])
	if not animations is Array:
		return out
	for a in animations:
		if not a is Dictionary or not a.has("name"):
			continue
		var extras: Variant = a.get("extras", {})
		var kotor: Variant = extras.get("kotor", {}) if extras is Dictionary else {}
		if not kotor is Dictionary:
			continue
		var list: Variant = kotor.get("emitter_tracks", null)
		if not list is Array:
			continue
		var by_node := {}
		var length := float(kotor.get("length", 0.0))
		for t in list:
			var track := _make_track(t)
			if track.is_empty():
				continue
			var times: PackedFloat32Array = track["t"]
			length = maxf(length, times[times.size() - 1])
			var node_name := str(t["name"]).to_lower()
			if not by_node.has(node_name):
				by_node[node_name] = {}
			by_node[node_name][str(t["controller"]).to_lower()] = track
		if not by_node.is_empty():
			out[String(a["name"])] = {"length": length, "nodes": by_node}
	return out


static func _make_track(t: Variant) -> Dictionary:
	if not t is Dictionary or not (t.has("name") and t.has("controller")):
		return {}
	var columns := int(t.get("columns", 0))
	var times: Variant = t.get("times", null)
	var values: Variant = t.get("values", null)
	if columns < 1 or columns > 4 or not times is Array or not values is Array:
		return {}
	if times.is_empty() or values.size() != times.size() * columns:
		return {}
	return {"c": columns, "t": PackedFloat32Array(times), "v": PackedFloat32Array(values)}


# The lowercase names of the emitters that some clip keys.
static func _keyed(tracks: Dictionary) -> Dictionary:
	var out := {}
	for clip in tracks:
		for node_name in tracks[clip]["nodes"]:
			out[node_name] = true
	return out


# The highest value that any clip gives `controller` of emitter `node_name`
# (the first column), or `fallback` when none keys it.
static func _tracked_max(tracks: Dictionary, node_name: String, controller: String, fallback: float) -> float:
	var best := -INF
	for clip in tracks:
		var track: Variant = tracks[clip]["nodes"].get(node_name, {}).get(controller, null)
		if track == null:
			continue
		var cols: int = track["c"]
		var v: PackedFloat32Array = track["v"]
		for i in range(0, v.size(), cols):
			best = maxf(best, v[i])
	return best if best > -INF else fallback


# One column of a track at `time` (clip seconds): linear between keys, the
# first or last key outside them.
static func _track_at(track: Dictionary, time: float, column: int) -> float:
	var times: PackedFloat32Array = track["t"]
	var cols: int = track["c"]
	var v: PackedFloat32Array = track["v"]
	var n := times.size()
	var col := mini(column, cols - 1)
	if time <= times[0]:
		return v[col]
	if time >= times[n - 1]:
		return v[(n - 1) * cols + col]
	var hi := times.bsearch(time)
	var lo := hi - 1
	var span := times[hi] - times[lo]
	var f := (time - times[lo]) / span if span > 0.0 else 1.0
	return lerpf(v[lo * cols + col], v[hi * cols + col], f)


# A controller's value now: the clip's track if it keys it, else the static one.
static func _now(c: Dictionary, tr: Dictionary, key: String, fallback: float, time: float) -> float:
	if tr.has(key):
		return _track_at(tr[key], time, 0)
	return _value(c, key, fallback)


static func _now_colour(c: Dictionary, tr: Dictionary, key: String, time: float) -> Color:
	if tr.has(key):
		var track: Dictionary = tr[key]
		return Color(_track_at(track, time, 0), _track_at(track, time, 1), _track_at(track, time, 2), 1.0)
	return _colour(c, key, 1.0)


## What a sprite shows now: {"on", "tint" (colour and alpha), "size"}.
static func _sprite_state(c: Dictionary, tr: Dictionary, time: float) -> Dictionary:
	var birth := _now(c, tr, "birthrate", 1.0, time)
	var alpha := clampf(_now(c, tr, "alphastart", 1.0, time), 0.0, 1.0)
	var rgb := _now_colour(c, tr, "colorstart", time)
	var w := _now(c, tr, "sizestart", 0.0, time)
	var h := _now(c, tr, "sizestart_y", 0.0, time)
	return {
		"on": birth > 0.0 and alpha >= MIN_VISIBLE_ALPHA and w > 0.0,
		"tint": Color(rgb.r, rgb.g, rgb.b, alpha),
		"size": Vector2(w, h if h > 0.0 else w),
	}


# The nodes (instance ids) that some clip of a player below `root` moves.
static func _animated_nodes(root: Node) -> Dictionary:
	var out := {}
	var seen := {}
	for found in root.find_children("*", "AnimationPlayer", true, false):
		var player := found as AnimationPlayer
		var base: Node = player.get_node_or_null(player.root_node)
		if base == null:
			base = root
		for lib_name in player.get_animation_library_list():
			var lib := player.get_animation_library(lib_name)
			for anim_name in lib.get_animation_list():
				var anim := lib.get_animation(anim_name)
				for t in anim.get_track_count():
					var type := anim.track_get_type(t)
					if type != Animation.TYPE_POSITION_3D and type != Animation.TYPE_ROTATION_3D \
							and type != Animation.TYPE_SCALE_3D:
						continue
					var path := String(anim.track_get_path(t))
					if seen.has(path) or ":" in path:
						continue
					seen[path] = true
					var target := base.get_node_or_null(path)
					if target != null:
						out[target.get_instance_id()] = true
	return out


static func _unit_quad() -> QuadMesh:
	if _unit_mesh == null:
		_unit_mesh = QuadMesh.new()
	return _unit_mesh


static func _sprite_shader(additive: bool, batched: bool) -> Shader:
	var key := "%s:%s" % [additive, batched]
	if not _sprite_shaders.has(key):
		var shader := Shader.new()
		# Colours are linear: the script converts. A batch has each sprite's
		# colour and alpha in the MultiMesh's instance colour and its size in the
		# custom data (with the flipbook frame's offset); a lone sprite has them as
		# instance uniforms.
		var tint := "v_tint" if batched else "tint"
		var offset := "v_off"
		var declare := "varying vec4 v_tint;\nvarying vec2 v_off;"
		var size := "v_tint = COLOR;\n\tv_off = INSTANCE_CUSTOM.zw;\n\tVERTEX.xy *= INSTANCE_CUSTOM.xy;"
		if not batched:
			offset = "frame.zw"
			declare = "instance uniform vec4 tint = vec4(1.0);\ninstance uniform vec2 sprite_size = vec2(1.0);\ninstance uniform float sprite_seed = 0.0;"
			size = "VERTEX.xy *= sprite_size;\n	v_phase = sprite_seed;"
		else:
			size += "
	v_phase = fract(sin(dot(MODEL_MATRIX[3].xyz, vec3(12.9898, 78.233, 37.719))) * 43758.5453);"
		shader.code = _SPRITE_SHADER % [
			"blend_add, fog_disabled" if additive else "blend_mix", declare, size, offset, tint,
			tint + ".a" if additive else "t.a * " + tint + ".a"]
		_sprite_shaders[key] = shader
	return _sprite_shaders[key]


# The shared material of a texture, mode, blend and frame, for a batch of fixed
# sprites (`batched`) or for lone ones.
static func _sprite_material(tex_path: String, texture: Texture2D, mode: int, additive: bool,
		frame: Vector4, batched: bool, flip := Vector2(1.0, 0.0)) -> ShaderMaterial:
	var key := "%s|%d|%s|%s|%s|%s" % [tex_path, mode, additive, frame, batched, flip]
	if not _sprite_materials.has(key):
		var material := ShaderMaterial.new()
		material.shader = _sprite_shader(additive, batched)
		material.set_shader_parameter("tex", texture)
		material.set_shader_parameter("mode", mode)
		material.set_shader_parameter("frame", frame)
		material.set_shader_parameter("flip", flip)
		material.render_priority = FX.OVER_WATER_PRIORITY
		_sprite_materials[key] = material
	return _sprite_materials[key]


# The transform of `node` relative to `root` (root's own is not included).
static func _xf_in(node: Node3D, root: Node) -> Transform3D:
	var t := Transform3D.IDENTITY
	var n: Node = node
	while n != null and n != root and n is Node3D:
		t = (n as Node3D).transform * t
		n = n.get_parent()
	return t


# Draws one `single` emitter: queues it in `groups` (batched) or gives it its
# own sprite node (dynamic). False when nothing is drawn.
static func _add_sprite(node: Node3D, root: Node, glb_path: String, tracks: Dictionary,
		keyed: Dictionary, animated: Dictionary, groups: Dictionary, stats: Dictionary) -> bool:
	var kotor := _kotor(node)
	var e: Dictionary = kotor.get("emitter", {})
	var c: Dictionary = kotor.get("static_controllers", {})
	var uri := str(e.get("texture_uri", ""))
	if str(e.get("chunk", "")) != "" or uri == "" or glb_path == "":
		stats["sprites_unusable"] += 1
		return false
	var tex_path := glb_path.get_base_dir().path_join(uri).simplify_path()
	var texture := _texture(tex_path)
	if texture == null:
		stats["sprites_unusable"] += 1
		return false
	var node_name := String(node.name).to_lower()
	var is_keyed := keyed.has(node_name)
	var look := _sprite_state(c, {}, 0.0)
	var biggest := maxf(look["size"].x, look["size"].y)
	if is_keyed:
		biggest = maxf(biggest, maxf(_tracked_max(tracks, node_name, "sizestart", 0.0),
			_tracked_max(tracks, node_name, "sizestart_y", 0.0)))
	if biggest <= 0.0:
		stats["sprites_unusable"] += 1
		return false
	if not is_keyed and not look["on"]:
		stats["sprites_off"] += 1
		return false

	var mode: int = _MODES.get(str(e.get("render", "normal")), 0)
	var order := clampi(int(e.get("render_order", 0)), 0, 8)
	var additive := str(e.get("blend", "")) == "lighten"
	var h := maxi(int(e.get("x_grid", 1)), 1)
	var v := maxi(int(e.get("y_grid", 1)), 1)
	var first := clampi(int(_value(c, "framestart", 0.0)), 0, h * v - 1)
	# An alpha-cut card (crowd, bird, leaf) is drawn cut, not blended, by the modern shader.
	var card := FX.is_card(e, c, _texture_traits(tex_path))
	var frame := Vector4(1.0 / h, 1.0 / v, float(first % h) / h, float(floori(float(first) / h)) / v)
	# A flipbook with a frame rate plays (the birds flap): from `framestart` to `frameend` at `fps`.
	var flip := Vector2(1.0, 0.0)
	var fps := _value(c, "fps", 0.0)
	var last := clampi(int(_value(c, "frameend", float(first))), first, h * v - 1)
	if fps > 0.0 and last > first:
		# A card's own rate is far too fast (the birds read as stylised).
		flip = Vector2(float(last - first + 1), fps * (CARD_FLIP_RATE if card else 1.0))

	var dynamic := is_keyed
	var n: Node = node
	while not dynamic and n != null and n != root:
		dynamic = animated.has(n.get_instance_id())
		n = n.get_parent()
	stats["sprites"] += 1
	if dynamic:
		var multi := MultiMesh.new()
		multi.transform_format = MultiMesh.TRANSFORM_3D
		multi.mesh = _unit_quad()
		multi.instance_count = 1
		multi.set_instance_transform(0, Transform3D.IDENTITY)
		var sprite := MultiMeshInstance3D.new()
		sprite.name = "ModelSprite"
		sprite.multimesh = multi
		sprite.material_override = _ordered(_sprite_material(tex_path, texture, mode, additive, frame, false, flip), order)
		FX.tag_sprite(sprite, sprite.material_override,
			_ordered(FX.sprite_material(tex_path, texture, mode, additive, card, frame, false, flip), order))
		stats["render_ordered"] += 1 if order > 0 else 0
		sprite.set_instance_shader_parameter("tint", look["tint"].srgb_to_linear())
		sprite.set_instance_shader_parameter("sprite_size", look["size"])
		# Not from its place: a clip moves this sprite, and a phase read from there is a new pose every frame.
		sprite.set_instance_shader_parameter("sprite_seed", float(hash(String(node.name)) & 0xffff) / 65536.0)
		sprite.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		sprite.extra_cull_margin = biggest
		sprite.visible = sprites_visible and look["on"]
		sprite.set_meta(SPRITE_META, "dynamic")
		sprite.add_to_group(SPRITE_GROUP)
		node.add_child(sprite)
		stats["sprites_dynamic"] += 1
	else:
		var key := "%s|%d|%s|%s|%s|%s|%d" % [tex_path, mode, additive, card, Vector2(frame.x, frame.y), flip, order]
		if not groups.has(key):
			groups[key] = {
				"material": _ordered(_sprite_material(tex_path, texture, mode, additive, Vector4(frame.x, frame.y, 0.0, 0.0), true, flip), order),
				"modern": _ordered(FX.sprite_material(tex_path, texture, mode, additive, card, Vector4(frame.x, frame.y, 0.0, 0.0), true, flip), order),
				"transforms": [], "colours": [], "sizes": [], "offsets": [], "margin": 0.0,
			}
		var group: Dictionary = groups[key]
		group["transforms"].append(_xf_in(node, root))
		group["colours"].append(look["tint"].srgb_to_linear())
		group["sizes"].append(look["size"])
		group["offsets"].append(Vector2(frame.z, frame.w))
		group["margin"] = maxf(group["margin"], biggest)
		stats["sprites_batched"] += 1
		stats["render_ordered"] += 1 if order > 0 else 0
	return true


# One MultiMeshInstance3D under `root` per batch of fixed sprites.
static func _build_groups(root: Node, groups: Dictionary, stats: Dictionary) -> void:
	for key in groups:
		var group: Dictionary = groups[key]
		var transforms: Array = group["transforms"]
		var multi := MultiMesh.new()
		multi.transform_format = MultiMesh.TRANSFORM_3D
		multi.mesh = _unit_quad()
		multi.use_colors = true
		multi.use_custom_data = true
		multi.instance_count = transforms.size()
		for i in transforms.size():
			multi.set_instance_transform(i, transforms[i])
			multi.set_instance_color(i, group["colours"][i])
			var size: Vector2 = group["sizes"][i]
			var offset: Vector2 = group["offsets"][i]
			multi.set_instance_custom_data(i, Color(size.x, size.y, offset.x, offset.y))
		var sprites := MultiMeshInstance3D.new()
		sprites.name = "ModelSprites%d" % stats["sprite_groups"]
		sprites.multimesh = multi
		sprites.material_override = group["material"]
		FX.tag_sprite(sprites, group["material"], group["modern"])
		sprites.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		sprites.extra_cull_margin = float(group["margin"])
		sprites.visible = sprites_visible
		sprites.set_meta(SPRITE_META, "batched")
		# What went into the MultiMesh, in instance order (the buffer cannot be read
		# back from a headless renderer; the checks read this).
		var origins := PackedVector3Array()
		for t in transforms:
			origins.append(t.origin)
		sprites.set_meta(ROWS_META, {
			"origins": origins, "colours": PackedColorArray(group["colours"]),
			"sizes": PackedVector2Array(group["sizes"]), "offsets": PackedVector2Array(group["offsets"]),
		})
		sprites.add_to_group(SPRITE_GROUP)
		root.add_child(sprites)
		stats["sprite_groups"] += 1


## Shows or hides every sprite in the scene tree (the setting). A keyed sprite
## is shown only while its clip has it on; `update` decides that again.
static func set_sprites_visible(tree: SceneTree, on: bool) -> void:
	sprites_visible = on
	for sprite in tree.get_nodes_in_group(SPRITE_GROUP):
		(sprite as Node3D).visible = on


## Hides the sprites of `model_root`, an instance made from a template that was
## built while they were shown, when the setting is off.
static func sync_visibility(model_root: Node) -> void:
	if sprites_visible:
		return
	for found in model_root.find_children("*", "MultiMeshInstance3D", true, false):
		if found.has_meta(SPRITE_META):
			found.visible = false


## Frees the sprites of `model_root`, an instance: for a model used as a
## projectile or a flash, whose `single` emitters `fx_attach` draws itself.
static func strip_sprites(model_root: Node) -> int:
	var stripped := 0
	for found in model_root.find_children("*", "MultiMeshInstance3D", true, false):
		if found.has_meta(SPRITE_META):
			found.get_parent().remove_child(found)
			found.free()
			stripped += 1
	model_root.remove_meta(BOUND_META)
	return stripped


## Frees every effect view below `model_root`, an instance shown as a still portrait (the party
## screen's cards): original and modern particles, haze bodies, fire lights, sprites, lightning,
## chunks and bursts. They are freed, not hidden, because the watcher (fx_particles_watch.gd) runs
## `FX.apply_all` when new views enter the tree, and on every tier change, and that shows a hidden
## one again. A light of the model itself stays. Returns how many nodes were freed (not counting
## their children).
static func strip_effects(model_root: Node) -> int:
	var groups := [FX.GROUP, FX.EXTRA_GROUP, FX.FOG_GROUP, FX.LIGHT_GROUP, SPRITE_GROUP, BURST_FX.GROUP]
	var found := []
	for node in model_root.find_children("*", "", true, false):
		var effect: bool = node is CPUParticles3D or node is GPUParticles3D or node is FogVolume \
			or node is MultiMeshInstance3D
		for group in groups:
			effect = effect or node.is_in_group(group)
		if effect:
			found.append(node)
	var stripped := 0
	# Parents come before their children, so a child freed with its parent is skipped.
	for node in found:
		if is_instance_valid(node):
			node.get_parent().remove_child(node)
			node.free()
			stripped += 1
	model_root.remove_meta(BOUND_META)
	return stripped


## Lists the emitters of `root` (an instance, not yet or already in the tree)
## that some clip keys and that were drawn, and keeps the list for `update`.
## Returns the list: {"emitter", "view" (the sprite or the particles), "name",
## "single", "c" (static controllers)}. Empty for a model without tracks.
static func bind(root: Node) -> Array:
	var out := []
	var tracks: Dictionary = root.get_meta(TRACKS_META, {}) if root.has_meta(TRACKS_META) else {}
	if tracks.is_empty():
		return out
	var keyed := _keyed(tracks)
	for node in _emitter_nodes(root):
		var node_name := String(node.name).to_lower()
		if not keyed.has(node_name):
			continue
		var single: Node = node.get_node_or_null("ModelSprite")
		var view: Node = single if single != null else node.get_node_or_null("Particles")
		if view == null:
			view = node.get_node_or_null("Lightning")
		if view == null:
			view = node.get_node_or_null("Chunks")
		if view == null:
			continue
		out.append({
			"emitter": node, "view": view, "name": node_name, "single": single != null,
			"c": _kotor(node).get("static_controllers", {}),
		})
	root.set_meta(BOUND_META, out)
	return out


## The length of `clip` of `root` in seconds (0 when it has no tracks).
static func clip_length(root: Node, clip: String) -> float:
	var tracks: Dictionary = root.get_meta(TRACKS_META, {}) if root.has_meta(TRACKS_META) else {}
	return float(tracks.get(clip, {}).get("length", 0.0))


## Switches, colours and sizes the bound emitters of `root` as `clip` has them
## at `time` seconds. A clip with no tracks (or none for an emitter) leaves
## that emitter at its static look. Returns the number of emitters driven.
static func update(root: Node, clip: String, time: float) -> int:
	if not root.has_meta(BOUND_META):
		return 0
	var bound: Array = root.get_meta(BOUND_META)
	var clips: Dictionary = root.get_meta(TRACKS_META, {})
	var by_node: Dictionary = clips.get(clip, {}).get("nodes", {})
	var driven := 0
	for b in bound:
		if not is_instance_valid(b["view"]):
			continue
		var tr: Dictionary = by_node.get(b["name"], {})
		if b["single"]:
			_drive_sprite(b["view"], b["c"], tr, time, b)
		else:
			_drive_particles(b["view"], b["c"], tr, time, b)
		driven += 1
	return driven


## Chooses the clip and time for `root` and calls `update`: the clip `player`
## (the model's AnimationPlayer, or null) has assigned, at its position; else
## the `default` clip looped at `clock`. Returns the clip used ("" if none).
static func drive(root: Node, player: AnimationPlayer, clock: float) -> String:
	if not root.has_meta(BOUND_META):
		return ""
	var clip := DEFAULT_CLIP
	var time := clock
	if player != null and player.assigned_animation != "":
		clip = CLIP_SHARE.clip_name(player.assigned_animation)
		time = player_time(player)
	else:
		var length := clip_length(root, clip)
		if length > 0.0:
			time = fposmod(clock, length)
	update(root, clip, time)
	return clip


## Where `player` is in its assigned clip, in seconds. A paused or finished clip
## is not current but keeps its position (a finished one reads its end). A
## stopped clip has none: Godot logs an error for it and returns 0, and no call
## tells it apart without that error, so one quiet probe does, and a stopped clip
## holds at its end, the pose the model keeps.
static func player_time(player: AnimationPlayer) -> float:
	if player.current_animation != "":
		return player.current_animation_position
	var loud := Engine.print_error_messages
	Engine.print_error_messages = false
	var has_clip := player.get_section_start_time() >= 0.0
	var pos := player.current_animation_position if has_clip else 0.0
	Engine.print_error_messages = loud
	if has_clip:
		return pos
	var clip := player.assigned_animation
	if clip != "" and player.has_animation(clip):
		return player.get_animation(clip).length
	return 0.0


## The clips `players` play, as [clip, seconds] pairs, then the `default` clip on
## `clock` last (so what no playing clip keys looks as `drive` shows a model no
## player drives). A room plays several looping clips at once, one per player.
static func loop_pairs(root: Node, players: Array, clock: float, tracks_meta := TRACKS_META) -> Array:
	var pairs := []
	for p in players:
		var player := p as AnimationPlayer
		if is_instance_valid(player) and player.assigned_animation != "":
			pairs.append([CLIP_SHARE.clip_name(player.assigned_animation), player_time(player)])
	var tracks: Dictionary = root.get_meta(tracks_meta, {}) if root.has_meta(tracks_meta) else {}
	var length := float(tracks.get(DEFAULT_CLIP, {}).get("length", 0.0))
	pairs.append([DEFAULT_CLIP, fposmod(clock, length) if length > 0.0 else clock])
	return pairs


## The track set that the first of `pairs` ([clip, seconds]) to key `node_name`
## has in `section` ("nodes" for emitters, "meshes" and "lights" for mesh_fx),
## with that pair's time: [tracks, seconds]; [{}, 0.0] when no clip keys it.
static func pick_keyed(clips: Dictionary, pairs: Array, section: String, node_name: String) -> Array:
	for pair in pairs:
		var tr: Dictionary = clips.get(pair[0], {}).get(section, {}).get(node_name, {})
		if not tr.is_empty():
			return [tr, pair[1]]
	return [{}, 0.0]


## `update` for several clips at once: each bound emitter follows the first of
## `pairs` ([clip, seconds], see `loop_pairs`) that keys it, at that time; one no
## clip keys stays at its static look. Returns the number of emitters driven.
static func update_loops(root: Node, pairs: Array) -> int:
	if not root.has_meta(BOUND_META):
		return 0
	var bound: Array = root.get_meta(BOUND_META)
	var clips: Dictionary = root.get_meta(TRACKS_META, {})
	var driven := 0
	for b in bound:
		if not is_instance_valid(b["view"]):
			continue
		var picked := pick_keyed(clips, pairs, "nodes", b["name"])
		if b["single"]:
			_drive_sprite(b["view"], b["c"], picked[0], picked[1], b)
		else:
			_drive_particles(b["view"], b["c"], picked[0], picked[1], b)
		driven += 1
	return driven


## `drive` for a model that several looping clips play at once (a room): `players`
## are the AnimationPlayers, each on its own clip. Returns the pairs used.
static func drive_loops(root: Node, players: Array, clock: float) -> Array:
	if not root.has_meta(BOUND_META):
		return []
	var pairs := loop_pairs(root, players, clock)
	update_loops(root, pairs)
	return pairs


# `bound`, the emitter's entry in BOUND_META: where the state of a clip that keys nothing of the
# emitter is kept, as it depends only on the emitter's own values.
static func _drive_sprite(sprite: MultiMeshInstance3D, c: Dictionary, tr: Dictionary, time: float, bound := {}) -> void:
	var state: Dictionary
	if tr.is_empty() and bound.has("static_sprite"):
		state = bound["static_sprite"]
	else:
		state = _sprite_state(c, tr, time)
		if tr.is_empty():
			bound["static_sprite"] = state
	var on: bool = state["on"] and sprites_visible
	if sprite.visible != on:
		sprite.visible = on
	if state["on"]:
		sprite.set_instance_shader_parameter("tint", state["tint"].srgb_to_linear())
		sprite.set_instance_shader_parameter("sprite_size", state["size"])
	sprite.set_meta("cotoroid_sprite_state", state)


# A fountain follows its clip as a switch (birthrate, or no visible alpha) and
# as ratios of the current alpha, colour and size to the static ones, which are
# what its particles' gradient and curve were built from.
static func _drive_particles(view: Node, c: Dictionary, tr: Dictionary, time: float, bound := {}) -> void:
	# A clip that keys nothing of the emitter, or keys it with values that never change (most
	# tracks hold one key), gives the same state at every time: it is worked out once.
	var st: Array = []
	if tr.is_empty():
		st = bound.get("static_particles", [])
		if st.is_empty():
			st = _particles_state(c, tr, time)
			bound["static_particles"] = st
	elif _constant_for(bound, tr):
		st = bound.get("tr_state", [])
		if st.is_empty():
			st = _particles_state(c, tr, time)
			bound["tr_state"] = st
	else:
		st = _particles_state(c, tr, time)
	var on: bool = st[0]
	var tint: Color = st[1]
	var scale: float = st[2]
	view.set_meta("cotoroid_sprite_state", {"on": on, "tint": tint, "size": scale})
	if view is CPUParticles3D:
		var p := view as CPUParticles3D
		# The original particles (tier 0, or an emitter with no modern view) switch here; with a
		# modern view showing they stay off and `FX.drive` switches that one.
		if p.visible and p.emitting != on:
			p.emitting = on
		p.color = tint
		p.scale_amount_min = scale
		p.scale_amount_max = scale
		FX.drive(p, on, tint, scale)
	elif view is MeshInstance3D:
		LIGHTNING_FX.drive(view, on, tint, scale)
	elif view is GPUParticles3D:
		CHUNKS_FX.drive(view, on, scale)


# Whether the clip tracks `tr` of the emitter `bound` hold the same values at every time; noted
# in `bound` for the tracks last seen (a new clip asks again).
static func _constant_for(bound: Dictionary, tr: Dictionary) -> bool:
	if not is_same(bound.get("tr_seen"), tr):
		bound["tr_seen"] = tr
		bound["tr_const"] = _tracks_constant(tr)
		bound["tr_state"] = []
	return bound["tr_const"]


## Whether every track of `tr` ({controller: {"c", "t", "v"}}) holds one value at every time:
## one key, or keys whose values are all equal (`_track_at` then gives that value, exactly).
static func _tracks_constant(tr: Dictionary) -> bool:
	for key in tr:
		var track: Variant = tr[key]
		if not track is Dictionary or not (track as Dictionary).has("v"):
			continue
		var cols := maxi(int(track["c"]), 1)
		var v: PackedFloat32Array = track["v"]
		for k in range(cols, v.size()):
			if v[k] != v[k % cols]:
				return false
	return true


# What a fountain shows now: [on, tint, size scale] (`_drive_particles`).
static func _particles_state(c: Dictionary, tr: Dictionary, time: float) -> Array:
	var a_now := 0.0
	var a_static := 0.0
	for key in ["alphastart", "alphamid", "alphaend"]:
		a_now = maxf(a_now, clampf(_now(c, tr, key, 1.0, time), 0.0, 1.0))
		a_static = maxf(a_static, clampf(_value(c, key, 1.0), 0.0, 1.0))
	var s_now := 0.0
	var s_static := 0.0
	for key in ["sizestart", "sizemid", "sizeend"]:
		s_now = maxf(s_now, _now(c, tr, key, 0.0, time))
		s_static = maxf(s_static, _value(c, key, 0.0))
	var on := _now(c, tr, "birthrate", 1.0, time) > 0.0 and a_now >= MIN_VISIBLE_ALPHA
	var rgb := _now_colour(c, tr, "colorstart", time)
	var rgb0 := _colour(c, "colorstart", 1.0)
	var tint := Color(
		rgb.r / rgb0.r if rgb0.r > 0.0 else 1.0,
		rgb.g / rgb0.g if rgb0.g > 0.0 else 1.0,
		rgb.b / rgb0.b if rgb0.b > 0.0 else 1.0,
		clampf(a_now / a_static, 0.0, 1.0) if a_static > 0.0 else 1.0)
	var scale := s_now / s_static if s_static > 0.0 else 1.0
	return [on, tint, scale]


# ---- explosion emitters: the `detonate` event ----
#
# An `explosion` emitter draws nothing until a clip detonates it: 777 `detonate` events sit in
# clips of the converted models (die, impact, weld, the mine states ...; the cache keeps each
# clip's events as `extras.kotor.events`, [time, name] pairs). `read_detonations` takes the
# times from the document JSON (the importer drops animation extras) and the caller sets the
# result as `DETONATE_META` on the model root. scripts/detonation.gd watches the entity clips
# and calls `detonate` when playback crosses one. The ordinal of the event among the clip's
# `detonate` events picks the emitter among the model's `explosion` emitters, in node order,
# wrapping round (KotOR.js' reading; reone fires every emitter at every event): in 64 of the
# 103 clips that hold the event the two counts are equal, which a clip that fires one emitter
# per key would give. Which of the two the original does is not known.

const DETONATE_META := "cotoroid_detonate_events"   # {clip -> PackedFloat32Array of times, stored order}
const DETONATE_EVENT := "detonate"
const CARD_FLIP_RATE := 0.1   # a flock's 16 poses take about 5 s, not 0.5 s (a designed reading)


## {clip -> PackedFloat32Array of the times of its `detonate` events, stored order} from the
## document JSON of `state`; only clips that have one.
static func read_detonations(state: GLTFState) -> Dictionary:
	var out := {}
	var animations: Variant = state.get_json().get("animations", [])
	if not animations is Array:
		return out
	for a in animations:
		if not a is Dictionary or not a.has("name"):
			continue
		var extras: Variant = a.get("extras", {})
		var kotor: Variant = extras.get("kotor", {}) if extras is Dictionary else {}
		var events: Variant = kotor.get("events", []) if kotor is Dictionary else []
		if not events is Array:
			continue
		var times := PackedFloat32Array()
		for ev in events:
			if ev is Array and ev.size() >= 2 and String(ev[1]).to_lower() == DETONATE_EVENT:
				times.append(float(ev[0]))
		if not times.is_empty():
			out[String(a["name"])] = times
	return out


## The `explosion` emitter nodes of `root` in node order.
static func explosion_nodes(root: Node) -> Array:
	var out := []
	for node in _emitter_nodes(root):
		if str(_kotor(node).get("emitter", {}).get("update", "")) == "explosion":
			out.append(node)
	return out


## Fires the burst of the `ordinal`-th `explosion` emitter of `root` (wrapping round; a negative
## ordinal fires them all). Returns how many bursts were fired (an emitter that drew nothing
## fires nothing).
static func detonate(root: Node, ordinal := -1) -> int:
	var nodes := explosion_nodes(root)
	if nodes.is_empty():
		return 0
	var fired := 0
	for i in nodes.size():
		if ordinal >= 0 and i != ordinal % nodes.size():
			continue
		if BURST_FX.fire(nodes[i].get_node_or_null(BURST_FX.NAME)):
			fired += 1
	return fired


# ---- projectiles and flashes ----
#
# `fx_attach` is the second entry point, used by scripts/combat_fx.gd for the
# blaster-bolt and muzzle-flash models (and only there: `apply` and the area and
# placeable models are unchanged). Those models have no meshes; their look is a
# few `single` and `explosion` emitters (plus the `fountain` trail `apply`
# already draws). Behaviour read from reone (same commit as above,
# `EmitterSceneNode::init`, `spawnParticles`, `detonate`, `renderLeafs` and
# `ParticleSceneNode::updateAnimation`); the code here is original:
#
#   single      one particle at the emitter, held for the effect's life
#   explosion   its birth-rate particles (at least one) fired once, when the
#               bolt launches or the flash plays, held for the effect's life
#               (reone fires the same emitter when an animation event detonates
#               it; nothing in these models animates, so launch is the moment)
#   motion_blur the quad is stretched along the direction of travel.
#               (FX.research_v04): the quad's tail is a lagging anchor that closes
#               on the head by dt / blurlength each tick, so the streak grows
#               from the muzzle, size + speed x blurlength x (1 - e^(-age / blurlength)),
#               up to size + speed x blurlength (the shader's `blur`); a blurlength
#               of 0 (or less) is no blur, the plain quad (no division by it).
#               Before v0.4.0: size + blurlength x speed at once (reone: a constant
#               5 x size when blurlength is 0 or the unset 10).
#   billboard_to_local_z  the quad turns about the emitter's local Z (glTF +Y,
#               the flight axis of a bolt) to face the camera
#   other renders         a camera-facing quad
#   blend lighten additive (texture colour x tint, texture alpha ignored, as the
#               reone shader takes luma for alpha); anything else alpha-blended
#
# Size, colour and alpha are sampled once, at the middle of the part of the
# particle's life the effect shows (start -> mid -> end with the midpoint at half
# the life), so nothing is animated per frame: a particle with velocity,
# spread or a flipbook is drawn still, on its first frame. Quads share one mesh
# and one material per emitter, cached; a spawn only creates the MeshInstance3D
# nodes. Not drawn, counted as skipped: other update kinds (fountain is `apply`'s;
# lightning; chunks), no texture (or none loaded), no size, an invisible alpha.
# Sizes are clamped to MAX_FX_SIZE and streaks to MAX_FX_LENGTH; the clamps are
# counted (`fx_clamped`).

const FX_META := "cotoroid_glb_path"      # set by module.gd on a loaded model
const MAX_FX_SIZE := 1.0                   # metres, a particle's width
const MAX_FX_LENGTH := 1.5                 # metres, a stretched particle
const MAX_FX_BURST := 4                    # quads of one explosion
const BLUR_UNSET := 10.0                   # blurlength the tools write when unused
const BLUR_FALLBACK_FACTOR := 5.0          # reone: 1 + 0.25 * 16
const MIN_VISIBLE_ALPHA := 0.01
const FX_GLOW_BOOST := 1.6                # a bolt's additive pass is HDR, so the scene glow blooms it
const FX_CORE_ALPHA := 1.0                 # strength of a bolt's blended pass

## Specs built over the lifetime of the process whose size or length was clamped.
static var fx_clamped := 0

static var _fx_specs := {}
static var _fx_shaders := {}

const _FX_SHADER := """
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, %s;

uniform sampler2D tex : source_color, filter_linear;
uniform vec4 tint : source_color = vec4(1.0);
uniform vec4 frame = vec4(1.0, 1.0, 0.0, 0.0);
uniform bool axis_aligned = false;
uniform float boost = 1.0;
// A motion-blur streak (original behaviour): x is the lag (`blurlength`, seconds; 0 draws the fixed quad), y the
// reach the streak grows to, z its length at launch, `length_full` the quad's own length. The lagging anchor closes on
// the head by dt / blurlength a tick, so the gap grows as reach * (1 - e^(-age / lag)) from the muzzle; `born` is the
// effect clock (cot_fx_time) when the quad was spawned.
global uniform float cot_fx_time;
uniform vec3 blur = vec3(0.0);
uniform float length_full = 1.0;
instance uniform float born = 0.0;

void vertex() {
	if (blur.x > 0.0) {
		float now_len = min(length_full, blur.z + blur.y * (1.0 - exp(-max(cot_fx_time - born, 0.0) / blur.x)));
		// The head stays at the quad's front edge (+Y, the way it flies); the tail trails it by now_len.
		VERTEX.y = 0.5 * length_full - (0.5 - VERTEX.y / length_full) * now_len;
	}
	vec3 right_v = vec3(1.0, 0.0, 0.0);
	vec3 up_v = vec3(0.0, 1.0, 0.0);
	if (axis_aligned) {
		// Y is the object's axis; the quad turns about it to face the camera.
		up_v = normalize((MODELVIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
		vec3 side = cross(up_v, normalize(-MODELVIEW_MATRIX[3].xyz));
		float l = length(side);
		right_v = l > 0.0001 ? side / l : right_v;
	}
	MODELVIEW_MATRIX = mat4(vec4(right_v, 0.0), vec4(up_v, 0.0),
		vec4(cross(right_v, up_v), 0.0), MODELVIEW_MATRIX[3]);
}

void fragment() {
	vec4 t = texture(tex, UV * frame.xy + frame.zw);
	ALBEDO = %s;
	ALPHA = %s;
}
"""


## Whether `model_root` has an emitter `fx_attach` would draw for a bolt that
## lives `life_seconds` and flies at `speed` m/s.
static func fx_drawable(model_root: Node, life_seconds: float, speed: float, legible: bool = false, size_scale: float = 1.0) -> bool:
	for node in _emitter_nodes(model_root):
		if _fx_spec(model_root, node, life_seconds, speed, legible, size_scale).has("mesh"):
			return true
	return false


## Adds quads for the `single` and `explosion` emitters under `model_root` (an
## instance of a converted model; its travel is -Z of the node it is parented
## under). Returns counts: emitters found, drawn and skipped, the quads added,
## the clamps hit and the longest quad (`length`, metres).
## `size_scale` multiplies every quad's width and length (a bolt is drawn at
## 1.5; a flash at 1) before the clamps, which grow with it above 1.
static func fx_attach(model_root: Node, life_seconds: float, speed: float, legible: bool = false, size_scale: float = 1.0) -> Dictionary:
	var stats := {"emitters": 0, "drawn": 0, "skipped": 0, "quads": 0, "clamped": 0, "length": 0.0, "life": 0.0}
	for node in _emitter_nodes(model_root):
		stats["emitters"] += 1
		# A chunk burst (rock hits, debris) is not a quad: `apply` built it, and an effect that
		# is fired at once lets it go now.
		if str(_kotor(node).get("emitter", {}).get("update", "")) == "explosion" \
				and str(_kotor(node).get("emitter", {}).get("chunk", "")) != "":
			if BURST_FX.fire(node.get_node_or_null(BURST_FX.NAME)):
				stats["drawn"] += 1
				stats["bursts"] = int(stats.get("bursts", 0)) + 1
			else:
				stats["skipped"] += 1
			continue
		var spec := _fx_spec(model_root, node, life_seconds, speed, legible, size_scale)
		if not spec.has("mesh"):
			stats["skipped"] += 1
			continue
		stats["drawn"] += 1
		stats["clamped"] += int(spec["clamped"])
		stats["length"] = maxf(stats["length"], float(spec["length"]))
		stats["life"] = maxf(stats["life"], float(spec["life"]))
		var basis: Basis = spec["basis"]
		for at in spec["positions"]:
			var quad := MeshInstance3D.new()
			quad.name = "ProjectileFx%d" % stats["quads"]
			quad.mesh = spec["mesh"]
			quad.material_override = spec["material"]
			if spec.has("glow"):
				quad.material_overlay = spec["glow"]
			quad.transform = Transform3D(basis, at)
			quad.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			quad.extra_cull_margin = float(spec["length"])
			if spec.has("blur"):
				quad.set_instance_shader_parameter("born", CLOCK.time)
			node.add_child(quad)
			stats["quads"] += 1
	return stats


# The cached spec of one emitter node ({"skip": why} when it draws nothing).
# Keyed by the model file, the node's path from the root, the life (to 0.05 s)
# and the speed.
static func _fx_spec(root: Node, node: Node3D, life_seconds: float, speed: float, legible: bool = false, size_scale: float = 1.0) -> Dictionary:
	var glb_path := str(root.get_meta(FX_META)) if root.has_meta(FX_META) else ""
	var steps := roundi(life_seconds * 20.0)
	var key := "%s:%s:%d:%d:%s:%d:%s" % [glb_path, root.get_path_to(node), steps, roundi(speed), legible, roundi(size_scale * 1000.0), FX.research_v04]
	if not _fx_specs.has(key):
		var spec := _build_fx_spec(root, node, glb_path, float(steps) / 20.0, speed, legible, size_scale)
		if int(spec.get("clamped", 0)) > 0:
			fx_clamped += 1
		_fx_specs[key] = spec
	return _fx_specs[key]


static func _sample(a: float, b: float, c: float, f: float) -> float:
	return lerpf(a, b, f * 2.0) if f < 0.5 else lerpf(b, c, (f - 0.5) * 2.0)


static func _sample_colour(c: Dictionary, f: float) -> Color:
	var s := _colour(c, "colorstart", 1.0)
	var m := _colour(c, "colormid", 1.0) if c.has("colormid") else s
	var e := _colour(c, "colorend", 1.0) if c.has("colorend") else m
	return Color(_sample(s.r, m.r, e.r, f), _sample(s.g, m.g, e.g, f), _sample(s.b, m.b, e.b, f), 1.0)


static func _fx_shader(kind: String) -> Shader:
	if not _fx_shaders.has(kind):
		var shader := Shader.new()
		var parts: Array
		match kind:
			"add":
				parts = ["blend_add, fog_disabled", "t.rgb * tint.rgb * boost", "tint.a"]
			"core":
				# The same streak in its own colour at full strength, blended (not added), so
				# it stands out against a bright wall where an additive one washes out.
				parts = ["blend_mix", "tint.rgb / max(max(tint.r, tint.g), max(tint.b, 0.001))", "clamp(max(t.r, max(t.g, t.b)) * tint.a * boost, 0.0, 1.0)"]
			_:
				parts = ["blend_mix", "t.rgb * tint.rgb", "t.a * tint.a"]
		shader.code = _FX_SHADER % parts
		_fx_shaders[kind] = shader
	return _fx_shaders[kind]


static func _build_fx_spec(root: Node, node: Node3D, glb_path: String, life: float, speed: float, legible: bool = false, size_scale: float = 1.0) -> Dictionary:
	var kotor := _kotor(node)
	var e: Dictionary = kotor.get("emitter", {})
	var c: Dictionary = kotor.get("static_controllers", {})
	var update := str(e.get("update", ""))
	if update != "single" and update != "explosion":
		return {"skip": "update"}
	if str(e.get("chunk", "")) != "":
		return {"skip": "chunk"}
	var uri := str(e.get("texture_uri", ""))
	if uri == "" or glb_path == "":
		return {"skip": "texture"}
	var texture := _texture(glb_path.get_base_dir().path_join(uri).simplify_path())
	if texture == null:
		return {"skip": "texture"}

	# Where in its life the particle is, taken at the middle of the part of its
	# life the effect shows: it lives lifeexp seconds (the whole effect if that is
	# unset), the effect lasts `life`.
	var lifeexp := _value(c, "lifeexp", 0.0)
	var shown := minf(life, lifeexp) if lifeexp > 0.0 else life
	var f := 0.5 * clampf(life / lifeexp, 0.0, 1.0) if lifeexp > 0.0 else 0.0
	var size_start := _value(c, "sizestart", 0.0)
	var size_mid := _value(c, "sizemid", size_start)
	var size_end := _value(c, "sizeend", size_mid)
	var size := _sample(size_start, size_mid, size_end, f)
	var alpha_start := _value(c, "alphastart", 1.0)
	var alpha_mid := _value(c, "alphamid", alpha_start)
	var alpha_end := _value(c, "alphaend", alpha_mid)
	var alpha := _sample(alpha_start, alpha_mid, alpha_end, f)
	if size <= 0.0:
		return {"skip": "size"}
	if alpha < MIN_VISIBLE_ALPHA:
		return {"skip": "alpha"}
	var clamped := 0
	if size > MAX_FX_SIZE:
		size = MAX_FX_SIZE
		clamped += 1

	var render := str(e.get("render", "normal"))
	var length := size
	var axis_aligned := false
	var basis := Basis.IDENTITY
	var blur_lag := 0.0
	var blur_reach := 0.0
	if render == "motion_blur":
		var blur := _value(c, "blurlength", 0.0)
		if FX.research_v04:
			# Grows from the muzzle to size + blurlength x speed; no blur (blurlength 0) is the plain quad.
			if blur > 0.0:
				blur_lag = blur
				blur_reach = blur * speed
				length = size + blur_reach
		else:
			length = size + blur * speed if blur > 0.0 and blur < BLUR_UNSET else size * BLUR_FALLBACK_FACTOR
		axis_aligned = true
		# The model's travel (-Z of the node it hangs under) in the emitter's frame.
		var xf := Transform3D.IDENTITY
		var n: Node = node
		while n != null and n is Node3D:
			xf = (n as Node3D).transform * xf
			if n == root:
				break
			n = n.get_parent()
		basis = _axis_basis(xf.basis.inverse() * Vector3.FORWARD)
	elif render == "billboard_to_local_z":
		axis_aligned = true
	# The scale goes into the quad itself: the shader rebuilds the model-view
	# matrix, so a node's scale never reaches the screen. The clamps grow with it, so
	# a bigger bolt is not cut back to the old size; a scale of 1 or less keeps them.
	var launch_length := size * size_scale
	size *= size_scale
	length *= size_scale
	blur_reach *= size_scale
	var limit := maxf(size_scale, 1.0)
	if size > MAX_FX_SIZE * limit:
		size = MAX_FX_SIZE * limit
		clamped += 1
	if length > MAX_FX_LENGTH * limit:
		length = MAX_FX_LENGTH * limit
		clamped += 1

	var h := maxi(int(e.get("x_grid", 1)), 1)
	var v := maxi(int(e.get("y_grid", 1)), 1)
	var first := clampi(int(_value(c, "framestart", 0.0)), 0, h * v - 1)
	var additive := str(e.get("blend", "")) == "lighten"
	var colour := _sample_colour(c, f)
	colour.a = alpha
	var frame := Vector4(1.0 / h, 1.0 / v, float(first % h) / h, float(floori(float(first) / h)) / v)
	var material := _fx_material(_fx_shader("add" if additive else "mix"), texture, colour, axis_aligned, frame, FX_GLOW_BOOST if legible and additive else 1.0)
	var glow: ShaderMaterial = null
	if legible and additive:
		# The streak of a bolt reads against a bright wall too: its own colour, blended,
		# under the additive glow (one quad, two passes).
		glow = material
		material = _fx_material(_fx_shader("core"), texture, colour, axis_aligned, frame, FX_CORE_ALPHA)
	var mesh := QuadMesh.new()
	mesh.size = Vector2(size, length)
	var blur := {}
	if blur_lag > 0.0 and length > launch_length:
		# The streak grows from its launch length to the (clamped) length: the shader reads these.
		blur = {"lag": blur_lag, "reach": blur_reach, "launch": launch_length, "length": length}
		for m in [material, glow]:
			if m != null:
				m.set_shader_parameter("blur", Vector3(blur_lag, blur_reach, launch_length))
				m.set_shader_parameter("length_full", length)

	var count := 1
	if update == "explosion":
		count = clampi(ceili(_value(c, "birthrate", 0.0)), 1, MAX_FX_BURST)
	var positions: Array[Vector3] = []
	for i in count:
		positions.append(_spot(i, count, _value(c, "xsize", 0.0), _value(c, "ysize", 0.0)))
	var spec := {
		"mesh": mesh, "material": material, "basis": basis, "positions": positions,
		"length": length, "clamped": clamped, "life": shown,
	}
	if not blur.is_empty():
		spec["blur"] = blur
	if glow != null:
		spec["glow"] = glow
	return spec


static func _fx_material(shader: Shader, texture: Texture2D, colour: Color, axis_aligned: bool, frame: Vector4, boost: float) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.shader = shader
	material.set_shader_parameter("tex", texture)
	material.set_shader_parameter("tint", colour)
	material.set_shader_parameter("axis_aligned", axis_aligned)
	material.set_shader_parameter("frame", frame)
	material.set_shader_parameter("boost", boost)
	return material


# Where burst particle `i` of `count` is born on the emitter's xsize x ysize
# rectangle (centimetres; KotOR x and y are glTF x and -z): the first at the
# centre, the rest on a fixed low-discrepancy sequence (no RNG).
static func _spot(i: int, count: int, xsize: float, ysize: float) -> Vector3:
	if i == 0 or count <= 1:
		return Vector3.ZERO
	var u := fposmod(0.5 + i * 0.7548776662466927, 1.0) - 0.5
	var w := fposmod(0.5 + i * 0.5698402909980532, 1.0) - 0.5
	return Vector3(0.01 * xsize * u, 0.0, 0.01 * ysize * w)


# A basis whose Y axis is `dir`.
static func _axis_basis(dir: Vector3) -> Basis:
	var d := dir.normalized()
	if d.is_equal_approx(Vector3.UP):
		return Basis.IDENTITY
	if d.is_equal_approx(Vector3.DOWN):
		return Basis(Vector3.RIGHT, PI)
	return Basis(Quaternion(Vector3.UP, d))


# ---- the default bolt ----
#
# A bolt whose model draws nothing (or none could be loaded) is the same kind of
# thing as one that does: a streak quad, a blended pass in the colour under an
# additive glow pass, made by `_fx_material`. Only its data differ: a generated
# soft streak texture, `width` and `length` metres, `colour`. The quad lies along
# the flight (-Z of the node it hangs under), like the quads of `fx_attach`.

static var _streak_texture: Texture2D
static var _default_streaks := {}


static func _make_streak_texture() -> Texture2D:
	if _streak_texture == null:
		var w := 16
		var h := 64
		var image := Image.create(w, h, false, Image.FORMAT_RGBA8)
		for y in h:
			var along := float(y) / float(h - 1)
			var ends := clampf(minf(along, 1.0 - along) * 6.0, 0.0, 1.0)
			for x in w:
				var across := 1.0 - absf(2.0 * float(x) / float(w - 1) - 1.0)
				var v := pow(across, 1.2) * ends
				image.set_pixel(x, y, Color(v, v, v, 1.0))
		_streak_texture = ImageTexture.create_from_image(image)
	return _streak_texture


## One quad: a bolt of `colour`, `width` by `length` metres, along -Z.
static func fx_default_streak(colour: Color, width: float, length: float) -> MeshInstance3D:
	var key := "%s:%.3f:%.3f" % [colour.to_html(false), width, length]
	if not _default_streaks.has(key):
		var tint := Color(colour.r, colour.g, colour.b, 1.0)
		var frame := Vector4(1.0, 1.0, 0.0, 0.0)
		var mesh := QuadMesh.new()
		mesh.size = Vector2(width, length)
		_default_streaks[key] = {
			"mesh": mesh,
			"core": _fx_material(_fx_shader("core"), _make_streak_texture(), tint, true, frame, FX_CORE_ALPHA),
			"glow": _fx_material(_fx_shader("add"), _make_streak_texture(), tint, true, frame, FX_GLOW_BOOST),
		}
	var spec: Dictionary = _default_streaks[key]
	var quad := MeshInstance3D.new()
	quad.name = "ProjectileFx0"
	quad.mesh = spec["mesh"]
	quad.material_override = spec["core"]
	quad.material_overlay = spec["glow"]
	quad.transform = Transform3D(_axis_basis(Vector3.FORWARD), Vector3.ZERO)
	quad.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	quad.extra_cull_margin = length
	return quad


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_textures.clear()
	_traits.clear()
	_sprite_shaders.clear()
	_sprite_materials.clear()
	_unit_mesh = null
	_fx_specs.clear()
	_fx_shaders.clear()
	_streak_texture = null
	_default_streaks.clear()
