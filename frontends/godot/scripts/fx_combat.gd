# SPDX-License-Identifier: GPL-3.0-or-later
#
# The modern drawing of the combat effects (graphics programme, group B). Presentation
# only: scripts/combat_fx.gd and scripts/visual_fx.gd decide what happens and when, from
# the core's events; this builds what it looks like at tier 1 and above of
# scripts/modern_fx.gd (tier 0 keeps the original quads). Nothing here names a module,
# tag or effect: sizes, colours and lengths come from the weapon's and the model's data.
#
#   Bolt        one real mesh (a sphere reshaped by shaders/fx_combat_bolt_*.gdshader into
#               a short thin streak pointed at both ends): a blended body in the weapon's
#               colour with a white-hot HDR centre line under a narrow halo (the two-part read
#               on a bright wall), and one very dim moving unshadowed light on at most
#               MAX_BOLT_LIGHTS bolts at a time. Its size is the original bolt model's own
#               size: the emitter's quad is `sizestart` wide and
#               `sizestart + blurlength * speed` long, and the bolt texture's measured profile
#               (`texture_profile`) says how much of that quad is the bright bar and how much
#               the soft edge. No number in the bar's size is chosen here.
#   Flash       a pooled camera-facing quad with a random angle per flash
#               (shaders/fx_combat_flash.gdshader); the muzzle flash adds wisps of smoke.
#   Sparks      pooled GPUParticles3D, one-shot (tier 2 and up); one process material
#               per kind, the node is turned to point the spray.
#   Scorch      a Decal on the wall or floor where a bolt ends in a surface, at most
#               MAX_DECALS at once, fading out over its last seconds (tier 2 and up).
#
# Pools: a pooled node is built the first time it is needed and reused, so a fight
# allocates nothing per shot. `release_all()` and `clear()` hand them back or free them.
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")

const BOLT_CORE := preload("res://shaders/fx_combat_bolt_core.gdshader")
const BOLT_GLOW := preload("res://shaders/fx_combat_bolt_glow.gdshader")
const FLASH := preload("res://shaders/fx_combat_flash.gdshader")
const SPARK := preload("res://shaders/fx_combat_spark.gdshader")

const MAX_BOLT_LIGHTS := 4
const MAX_FLASH_POOL := 24
const MAX_SPARK_POOL := 14
const MAX_WISP_POOL := 8
const MAX_DECALS := 20
const DECAL_LIFE := 1500.0       # ticks (25 s) a scorch stays before it fades
const DECAL_FADE := 240.0        # ticks (4 s) it takes to fade out
const BOLT_SPEED_DEFAULT := 42.0   # m/s, the core's flight speed; the blur length is read against it
const BLUR_UNSET := 10.0           # blurlength the tools write when unused (emitters.gd)
const BLUR_FALLBACK_FACTOR := 5.0  # quad length over its width when blurlength is unset (emitters.gd, reone)
const BOLT_CORE_HALF := 0.5        # the bright bar is where the texture is above this share of its peak
const BOLT_EDGE := 0.1             # the soft edge reaches out to this share of the peak
const MIN_BOLT_WIDTH := 0.004      # metres: a quad too thin to see stays this wide
const BOLT_CORE_WIDEN := 1.8       # the drawn bar is this much wider than the model's bright bar (the last pass, at 1.0, read too thin in a fight; the first pass drew 0.08-0.12 m, about 4x)
const BOLT_GLOW_WIDEN := 2.4       # the soft glow is the texture's edge width times this (1.8 beside a 1.0 core read thin; 3.0 would be about the first pass)
const BOLT_HOT := 2.4              # the centre line's HDR energy (the scene's glow blooms it)
## A bolt model with no readable texture takes the blaster bolt model's numbers: the quad it has
## (`sizestart` and `blurlength` of the 'Blaster' ammunition type) and the profile of the texture
## all five bolt models share, measured once. Used for the default streak only.
const BOLT_DEFAULT_SIZE := 0.09
const BOLT_DEFAULT_BLUR := 0.01
const BOLT_DEFAULT_PROFILE := {"w_core": 0.1875, "w_edge": 0.328, "l_core": 0.578, "l_edge": 0.719}

## Spark kinds: amount, lifetime (s), speed range (m/s), spread (degrees), gravity, streak length (m).
const SPARK_KINDS := {
	"hit": {"amount": 12, "life": 0.4, "v": Vector2(2.0, 5.0), "spread": 75.0, "gravity": -7.0, "len": 0.14},
	"crit": {"amount": 26, "life": 0.5, "v": Vector2(2.5, 7.0), "spread": 85.0, "gravity": -7.0, "len": 0.17},
	"miss": {"amount": 6, "life": 0.3, "v": Vector2(1.5, 3.5), "spread": 60.0, "gravity": -6.0, "len": 0.1},
	"deflect": {"amount": 16, "life": 0.35, "v": Vector2(4.0, 9.0), "spread": 16.0, "gravity": -4.0, "len": 0.2},
	"wall": {"amount": 10, "life": 0.4, "v": Vector2(1.5, 4.5), "spread": 55.0, "gravity": -8.0, "len": 0.12},
}

var parent: Node

var _rng := RandomNumberGenerator.new()
var _flash_pool: Array[MeshInstance3D] = []
var _flash_free: Array[MeshInstance3D] = []
var _spark_pool: Array[GPUParticles3D] = []
var _spark_free: Array[GPUParticles3D] = []
var _spark_materials := {}
var _wisp_pool: Array[GPUParticles3D] = []
var _wisp_free: Array[GPUParticles3D] = []
var _wisp_material: ParticleProcessMaterial
var _bolt_lights := 0
var _decals: Array[Dictionary] = []
var _quad: QuadMesh
var _sphere: SphereMesh
var _bolt_materials := {}
var _spark_quads := {}

const GLB_META := "cotoroid_glb_path"   # set by module.gd on a loaded model (emitters.gd FX_META)

static var _decal_textures := {}
static var _profiles := {}
static var _puff_shader: Shader


## `owner_node` holds the decals (a node in the scene; combat_fx.gd passes its effects root).
func _init(owner_node: Node = null) -> void:
	parent = owner_node
	_rng.seed = 91
	_quad = QuadMesh.new()
	_quad.size = Vector2.ONE
	_sphere = SphereMesh.new()
	_sphere.radius = 0.5
	_sphere.height = 1.0
	_sphere.radial_segments = 12
	_sphere.rings = 24


## Whether the modern drawing is on (tier 1 and up).
static func modern() -> bool:
	return MODERN_FX.at_least(MODERN_FX.LOW)


## Whether GPU particles and decals are on (tier 2 and up).
static func gpu() -> bool:
	return MODERN_FX.at_least(MODERN_FX.FAST)


# ---- data: what a model says about the look of its bolt or flash ----

## {"colour": Color or null, "width": float (metres, the content quad), "length": float (metres, the
## quad's long side), "profile": Dictionary (`texture_profile`, empty when the texture is unreadable),
## "found": bool} from the `single` and `explosion` emitters of an instance of a converted model.
## The colour is the brightest tinted `colormid` (white says nothing), the width the largest size,
## the length the longest quad (`size + blurlength * speed`, or 5 sizes when blurlength is unset:
## the drawing of emitters.gd), the profile that of the widest emitter's texture.
static func model_look(model: Node, speed := BOLT_SPEED_DEFAULT) -> Dictionary:
	var out := {"colour": null, "width": 0.0, "length": 0.0, "profile": {}, "found": false}
	var sum := Color(0, 0, 0, 0)
	var weight := 0.0
	var widest := 0.0
	var glb_path := str(model.get_meta(GLB_META)) if model.has_meta(GLB_META) else ""
	var stack: Array[Node] = [model]
	while not stack.is_empty():
		var n: Node = stack.pop_back()
		stack.append_array(n.get_children())
		if not n.has_meta("extras"):
			continue
		var extras: Variant = n.get_meta("extras", null)
		var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
		if not (kotor is Dictionary) or str(kotor.get("type", "")) != "emitter" or not (kotor.get("emitter") is Dictionary):
			continue
		var update := str(kotor.emitter.get("update", ""))
		if update != "single" and update != "explosion":
			continue
		var c: Dictionary = kotor.get("static_controllers", {}) if kotor.get("static_controllers") is Dictionary else {}
		var size := maxf(_first(c, "sizestart"), maxf(_first(c, "sizemid"), _first(c, "sizeend")))
		out["found"] = true
		out["width"] = maxf(float(out.width), size)
		out["length"] = maxf(float(out.length), quad_length(size, _first(c, "blurlength"), speed, str(kotor.emitter.get("render", "")) == "motion_blur"))
		if size > widest:
			var uri := str(kotor.emitter.get("texture_uri", ""))
			if uri != "" and glb_path != "":
				var prof := texture_profile_of(glb_path.get_base_dir().path_join(uri).simplify_path())
				if not prof.is_empty():
					out["profile"] = prof
					widest = size
		var v: Variant = c.get("colormid", c.get("colorstart", null))
		if v is Array and v.size() >= 3:
			var col := Color(float(v[0]), float(v[1]), float(v[2]))
			if minf(col.r, minf(col.g, col.b)) < 0.9 and maxf(col.r, maxf(col.g, col.b)) > 0.05:
				var m := maxf(col.r, maxf(col.g, col.b))
				sum += Color(col.r / m, col.g / m, col.b / m) * maxf(size, 0.1)
				weight += maxf(size, 0.1)
	if weight > 0.0:
		out["colour"] = Color(sum.r / weight, sum.g / weight, sum.b / weight)
	return out


## The long side of a particle quad: `size + blurlength * speed` for a motion-blur emitter with a
## blur length, five sizes when it is unset (0 or the tools' 10), the size itself otherwise.
static func quad_length(size: float, blurlength: float, speed: float, motion_blur: bool) -> float:
	if not motion_blur:
		return size
	if blurlength > 0.0 and blurlength < BLUR_UNSET:
		return size + blurlength * speed
	return size * BLUR_FALLBACK_FACTOR


static func _first(c: Dictionary, key: String) -> float:
	var v: Variant = c.get(key, null)
	return float(v[0]) if v is Array and not v.is_empty() else 0.0


## How a bolt texture divides its quad. `image`'s columns are across the bolt and its rows along it
## (the quad is `size` wide and as long as the bolt). Returns the share of the width and of the
## length where the brightest value of the column or row is at least BOLT_CORE_HALF of the peak
## ("w_core", "l_core": the bright bar) and at least BOLT_EDGE ("w_edge", "l_edge": where the
## soft edge ends); {} for an empty or black image.
static func texture_profile(image: Image) -> Dictionary:
	if image == null or image.is_empty():
		return {}
	var img := image
	if img.is_compressed():
		img = image.duplicate()
		img.decompress()
	var w := img.get_width()
	var h := img.get_height()
	var cols := PackedFloat32Array()
	cols.resize(w)
	var rows := PackedFloat32Array()
	rows.resize(h)
	var peak := 0.0
	for y in h:
		for x in w:
			var c := img.get_pixel(x, y)
			var v := maxf(c.r, maxf(c.g, c.b))
			cols[x] = maxf(cols[x], v)
			rows[y] = maxf(rows[y], v)
			peak = maxf(peak, v)
	if peak <= 0.001:
		return {}
	return {
		"w_core": _share(cols, peak * BOLT_CORE_HALF), "w_edge": _share(cols, peak * BOLT_EDGE),
		"l_core": _share(rows, peak * BOLT_CORE_HALF), "l_edge": _share(rows, peak * BOLT_EDGE),
	}


static func _share(values: PackedFloat32Array, level: float) -> float:
	var first := -1
	var last := -1
	for i in values.size():
		if values[i] >= level:
			if first < 0:
				first = i
			last = i
	return float(last - first + 1) / float(values.size()) if first >= 0 else 0.0


## `texture_profile` of the image file at `path` (cached; {} when it cannot be read).
static func texture_profile_of(path: String) -> Dictionary:
	if not _profiles.has(path):
		var image := CACHE_TEXTURES.image(path)
		_profiles[path] = texture_profile(image) if image != null else {}
	return _profiles[path]


## The bolt's drawn size from its quad (`quad_width` by `quad_length` metres) and the texture's
## profile (`BOLT_DEFAULT_PROFILE` when empty): the bright bar's width, the edge's width and the
## tip-to-tip length. Pure; the numbers are the model's, nothing here picks a size.
static func bolt_dims(quad_width: float, quad_length: float, profile: Dictionary) -> Dictionary:
	var p: Dictionary = profile if not profile.is_empty() else BOLT_DEFAULT_PROFILE
	var core := maxf(quad_width * clampf(float(p.w_core), 0.02, 1.0), MIN_BOLT_WIDTH)
	var edge := maxf(quad_width * clampf(float(p.w_edge), 0.02, 1.0), core * 1.2)
	var length := maxf(quad_length * clampf(float(p.l_edge), 0.05, 1.0), edge)
	return {"core": core, "edge": edge, "length": length}


# ---- bolts ----

## A bolt of `colour` for a quad `quad_width` by `quad_length` metres (the emitter's: see
## `model_look`) whose texture has `profile`. Returns a Node3D whose origin is the middle of the
## bolt's body (the head is at -length/2 along -Z), like a mesh model; `bolt_dims` says how big.
func bolt(colour: Color, quad_width: float, quad_length: float, with_light := true, profile := {}) -> Node3D:
	var root := Node3D.new()
	root.name = "BoltFx"
	var dims := bolt_dims(quad_width, quad_length, profile)
	var width: float = float(dims.core) * BOLT_CORE_WIDEN
	var total: float = dims.length
	var spread := maxf(float(dims.edge) * BOLT_GLOW_WIDEN / width, 1.5)
	root.set_meta("bolt_dims", dims)
	var body := MeshInstance3D.new()
	body.name = "ProjectileFx0"
	body.mesh = _sphere
	var key := "%s:%.4f:%.4f:%.3f" % [colour.to_html(false), width, total, spread]
	if not _bolt_materials.has(key):
		var core := ShaderMaterial.new()
		core.shader = BOLT_CORE
		var glow := ShaderMaterial.new()
		glow.shader = BOLT_GLOW
		var tint := Color(colour.r, colour.g, colour.b, 1.0)
		var variant := float(_bolt_materials.size() % 5)
		for m: ShaderMaterial in [core, glow]:
			m.set_shader_parameter("tint", tint)
			m.set_shader_parameter("body_length", total)
			m.set_shader_parameter("width", width)
			m.set_shader_parameter("seed", variant)
		glow.set_shader_parameter("spread", spread)
		core.set_shader_parameter("hot", BOLT_HOT)
		_bolt_materials[key] = {"core": core, "glow": glow}
	var mats: Dictionary = _bolt_materials[key]
	body.material_override = mats.core
	body.material_overlay = mats.glow
	body.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	# The vertex stage reshapes the sphere, so the bounds are given by hand.
	var reach := float(dims.edge) * BOLT_GLOW_WIDEN * 0.5 * 1.6
	body.custom_aabb = AABB(Vector3(-reach, -reach, -total * 0.5), Vector3(reach * 2.0, reach * 2.0, total))
	body.position = Vector3.ZERO
	root.add_child(body)
	if with_light and _bolt_lights < MAX_BOLT_LIGHTS:
		var light := OmniLight3D.new()
		light.name = "BoltLight"
		light.light_color = colour
		light.light_energy = 0.25
		light.omni_range = 2.0
		light.omni_attenuation = 1.6
		light.light_specular = 0.0
		light.shadow_enabled = false
		light.light_volumetric_fog_energy = 0.0
		light.position = Vector3(0.0, 0.0, 0.0)
		root.add_child(light)
		root.set_meta("fxc_light", true)
		_bolt_lights += 1
	return root


## Tells the pool a bolt (built by `bolt`) is gone, so its light frees a place.
func bolt_gone(root: Node) -> void:
	if root != null and is_instance_valid(root) and root.has_meta("fxc_light"):
		root.remove_meta("fxc_light")
		_bolt_lights = maxi(_bolt_lights - 1, 0)


# ---- flashes ----

## A pooled flash quad of `size` metres and `colour` placed (not yet parented) with a random
## angle; null when the pool is spent. Give it back with `give_back`.
func flash_quad(colour: Color, size: float, energy := 2.6) -> MeshInstance3D:
	var mi: MeshInstance3D = null
	if not _flash_free.is_empty():
		mi = _flash_free.pop_back()
	elif _flash_pool.size() < MAX_FLASH_POOL:
		mi = MeshInstance3D.new()
		mi.name = "FlashFx"
		mi.mesh = _quad
		var m := ShaderMaterial.new()
		m.shader = FLASH
		mi.material_override = m
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		mi.set_meta("fxc_pool", "flash")
		_flash_pool.append(mi)
	if mi == null:
		return null
	var mat := mi.material_override as ShaderMaterial
	mat.set_shader_parameter("tint", Color(colour.r, colour.g, colour.b, 1.0))
	mat.set_shader_parameter("angle", _rng.randf() * TAU)
	mat.set_shader_parameter("rays", float(_rng.randi_range(4, 6)))
	mat.set_shader_parameter("energy", energy)
	mat.set_shader_parameter("progress", 0.0)
	mi.scale = Vector3.ONE * size
	return mi


func set_flash_progress(mi: MeshInstance3D, p: float) -> void:
	(mi.material_override as ShaderMaterial).set_shader_parameter("progress", clampf(p, 0.0, 1.0))


# ---- sparks ----

## A pooled one-shot spray of `kind` (SPARK_KINDS) starting at `at`, pointing along `dir`,
## in `colour`. Returns the particle node (already restarted, in `parent_node`), or null when
## GPU particles are off or the pool is spent.
func sparks(kind: String, parent_node: Node3D, at: Vector3, dir: Vector3, colour: Color) -> GPUParticles3D:
	if not gpu() or not SPARK_KINDS.has(kind):
		return null
	var p: GPUParticles3D = null
	if not _spark_free.is_empty():
		p = _spark_free.pop_back()
	elif _spark_pool.size() < MAX_SPARK_POOL:
		p = GPUParticles3D.new()
		p.name = "SparksFx"
		p.one_shot = true
		p.explosiveness = 0.95
		p.local_coords = false
		p.fixed_fps = 0
		p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		p.visibility_aabb = AABB(Vector3(-4, -4, -4), Vector3(8, 8, 8))
		var sm := ShaderMaterial.new()
		sm.shader = SPARK
		p.set_meta("fxc_pool", "spark")
		p.set_meta("fxc_material", sm)
		_spark_pool.append(p)
	if p == null:
		return null
	var spec: Dictionary = SPARK_KINDS[kind]
	p.amount = int(spec.amount)
	p.lifetime = float(spec.life)
	p.process_material = _spark_process(kind)
	p.draw_pass_1 = _spark_quad(float(spec.len))
	var sm2: ShaderMaterial = p.get_meta("fxc_material")
	sm2.set_shader_parameter("tint", Color(colour.r, colour.g, colour.b, 1.0))
	(p.draw_pass_1 as QuadMesh).material = sm2
	parent_node.add_child(p)
	p.global_position = at
	var d := dir.normalized() if dir.length() > 0.001 else Vector3.UP
	var up := Vector3.UP if absf(d.y) < 0.99 else Vector3.RIGHT
	# The process material emits along +Z of the node; look_at turns -Z onto the target,
	# so the node looks away from the spray.
	p.global_transform = Transform3D(Basis.looking_at(-d, up), at)
	p.restart()
	p.emitting = true
	return p


func _spark_quad(length: float) -> QuadMesh:
	var key := roundi(length * 1000.0)
	if not _spark_quads.has(key):
		var q := QuadMesh.new()
		q.size = Vector2(0.018, length)
		_spark_quads[key] = q
	return _spark_quads[key]


func _spark_process(kind: String) -> ParticleProcessMaterial:
	if _spark_materials.has(kind):
		return _spark_materials[kind]
	var spec: Dictionary = SPARK_KINDS[kind]
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
	m.emission_sphere_radius = 0.03
	m.direction = Vector3(0, 0, 1)
	m.spread = float(spec.spread)
	m.initial_velocity_min = (spec.v as Vector2).x
	m.initial_velocity_max = (spec.v as Vector2).y
	m.gravity = Vector3(0, float(spec.gravity), 0)
	m.damping_min = 1.0
	m.damping_max = 2.5
	m.particle_flag_align_y = true
	m.scale_min = 0.6
	m.scale_max = 1.2
	var g := Gradient.new()
	g.offsets = PackedFloat32Array([0.0, 0.5, 1.0])
	g.colors = PackedColorArray([Color(1, 1, 1, 1), Color(1, 1, 1, 0.7), Color(1, 1, 1, 0)])
	var t := GradientTexture1D.new()
	t.gradient = g
	t.width = 32
	m.color_ramp = t
	_spark_materials[kind] = m
	return m


# ---- smoke wisps (the muzzle flash) ----

## A pooled puff of 3 small smoke wisps at `at` rising a little, lasting about half a second;
## null at tier 1 or when the pool is spent.
func wisps(parent_node: Node3D, at: Vector3, dir: Vector3) -> GPUParticles3D:
	if not gpu():
		return null
	var p: GPUParticles3D = null
	if not _wisp_free.is_empty():
		p = _wisp_free.pop_back()
	elif _wisp_pool.size() < MAX_WISP_POOL:
		p = GPUParticles3D.new()
		p.name = "WispsFx"
		p.amount = 3
		p.lifetime = 0.55
		p.one_shot = true
		p.explosiveness = 0.9
		p.local_coords = false
		p.fixed_fps = 0
		p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		p.visibility_aabb = AABB(Vector3(-2, -2, -2), Vector3(4, 4, 4))
		p.process_material = _wisp_process()
		var quad := QuadMesh.new()
		quad.size = Vector2.ONE
		quad.material = _wisp_mat()
		p.draw_pass_1 = quad
		p.set_meta("fxc_pool", "wisp")
		_wisp_pool.append(p)
	if p == null:
		return null
	parent_node.add_child(p)
	var d := dir.normalized() if dir.length() > 0.001 else Vector3.FORWARD
	var up := Vector3.UP if absf(d.y) < 0.99 else Vector3.RIGHT
	p.global_transform = Transform3D(Basis.looking_at(-d, up), at)
	p.restart()
	p.emitting = true
	return p


func _wisp_mat() -> ShaderMaterial:
	# The soft puff shader of the explosion (a camera-facing quad that fades at surfaces).
	if _puff_shader == null:
		_puff_shader = load("res://scripts/explosion_fx.gd")._puff_material(false, 0.8, 0.7).shader
	var m := ShaderMaterial.new()
	m.shader = _puff_shader
	m.set_shader_parameter("softness", 0.8)
	m.set_shader_parameter("churn", 0.6)
	m.set_shader_parameter("depth_fade", 0.3)
	return m


func _wisp_process() -> ParticleProcessMaterial:
	if _wisp_material != null:
		return _wisp_material
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
	m.emission_sphere_radius = 0.04
	m.direction = Vector3(0, 0, 1)
	m.spread = 25.0
	m.initial_velocity_min = 0.25
	m.initial_velocity_max = 0.9
	m.damping_min = 1.2
	m.damping_max = 2.0
	m.gravity = Vector3(0, 0.35, 0)
	m.angle_min = -180.0
	m.angle_max = 180.0
	m.scale_min = 0.08
	m.lifetime_randomness = 0.2   # the puff shader's seed (explosion_fx.gd PUFF_LIFE_SPREAD)
	m.scale_max = 0.14
	var c := Curve.new()
	c.add_point(Vector2(0.0, 0.4))
	c.add_point(Vector2(1.0, 2.2))
	var ct := CurveTexture.new()
	ct.curve = c
	m.scale_curve = ct
	var g := Gradient.new()
	g.offsets = PackedFloat32Array([0.0, 0.2, 1.0])
	g.colors = PackedColorArray([Color(0.7, 0.66, 0.6, 0.0), Color(0.62, 0.58, 0.54, 0.4), Color(0.4, 0.38, 0.36, 0.0)])
	var t := GradientTexture1D.new()
	t.gradient = g
	t.width = 32
	m.color_ramp = t
	_wisp_material = m
	return m


# ---- pools ----

## Hands a pooled node back (detaches it); other nodes are left alone. True when it was pooled.
func give_back(node: Node) -> bool:
	if node == null or not is_instance_valid(node) or not node.has_meta("fxc_pool"):
		return false
	var kind := str(node.get_meta("fxc_pool"))
	if node.get_parent() != null:
		node.get_parent().remove_child(node)
	if node is GPUParticles3D:
		(node as GPUParticles3D).emitting = false
		(node as GPUParticles3D).speed_scale = 1.0
	match kind:
		"flash":
			_flash_free.append(node)
		"spark":
			_spark_free.append(node)
		"wisp":
			_wisp_free.append(node)
	return true


## Hands back every pooled node under `root` (call before freeing an effect's root).
func give_back_under(root: Node) -> void:
	if root == null or not is_instance_valid(root):
		return
	for child in root.get_children():
		if child.has_meta("fxc_pool"):
			give_back(child)


## Freezes (or releases) the pooled particles under `root`: the game clock is held.
static func hold_under(root: Node, on: bool) -> void:
	for child in root.get_children():
		if child is GPUParticles3D:
			(child as GPUParticles3D).speed_scale = 0.0 if on else 1.0


## Frees the pools and the decals (the owner leaves the scene or is reset).
func clear() -> void:
	for list in [_flash_pool, _spark_pool, _wisp_pool]:
		for n in list:
			if is_instance_valid(n):
				if n.get_parent() != null:
					n.get_parent().remove_child(n)
				n.free()
	_flash_pool.clear()
	_flash_free.clear()
	_spark_pool.clear()
	_spark_free.clear()
	_wisp_pool.clear()
	_wisp_free.clear()
	clear_decals()
	_bolt_lights = 0


func stats() -> Dictionary:
	return {
		"flashes": _flash_pool.size(), "flashes_free": _flash_free.size(),
		"sparks": _spark_pool.size(), "sparks_free": _spark_free.size(),
		"wisps": _wisp_pool.size(), "bolt_lights": _bolt_lights, "decals": _decals.size(),
	}


# ---- scorch decals ----

## A scorch on the surface at `point` whose normal is `normal`, `diameter` metres wide, born at
## `now` (ticks). The oldest goes when MAX_DECALS are up. Returns the Decal, or null (tier 0/1).
## `reveal` is the ticks it takes to grow in from nothing (0: there at once); an explosion's burn is
## made at detonation and revealed as the fireball clears.
func scorch(point: Vector3, normal: Vector3, diameter: float, now: float, life := DECAL_LIFE, reveal := 0.0) -> Decal:
	if not gpu() or parent == null or not parent.is_inside_tree():
		return null
	while _decals.size() >= MAX_DECALS:
		var oldest: Dictionary = _decals.pop_front()
		if is_instance_valid(oldest.node):
			(oldest.node as Node).queue_free()
	var d := Decal.new()
	d.name = "ScorchDecal"
	d.size = Vector3(diameter, 0.6, diameter)
	d.texture_albedo = scorch_texture(false)
	d.texture_emission = scorch_texture(true)
	d.emission_energy = 3.0
	d.albedo_mix = 1.0
	d.upper_fade = 0.4
	d.lower_fade = 0.4
	d.distance_fade_enabled = true
	d.distance_fade_begin = 25.0
	d.distance_fade_length = 10.0
	if reveal > 0.0:
		d.modulate = Color(1, 1, 1, 0)
	parent.add_child(d)
	var n := normal.normalized() if normal.length() > 0.001 else Vector3.UP
	# A decal projects along its own -Y: turn -Y onto the surface (opposite to the normal).
	var up_hint := Vector3.FORWARD if absf(n.y) > 0.95 else Vector3.UP
	var x := up_hint.cross(n).normalized()
	var z := x.cross(n).normalized()
	var turn := Basis(x, n, z).rotated(n, _rng.randf() * TAU)
	d.global_transform = Transform3D(turn, point + n * 0.15)
	_decals.append({"node": d, "born": now, "life": life, "reveal": reveal})
	return d


## Ages the scorches to `now` (ticks): the old ones fade and go. Cheap when there are none.
func update_decals(now: float) -> void:
	for n in range(_decals.size() - 1, -1, -1):
		var rec: Dictionary = _decals[n]
		var d: Decal = rec.node
		if not is_instance_valid(d):
			_decals.remove_at(n)
			continue
		var age := now - float(rec.born)
		var left := float(rec.life) - age
		if left <= 0.0:
			d.queue_free()
			_decals.remove_at(n)
			continue
		# Embers cool in the first second; the mark fades over its last DECAL_FADE ticks.
		var shown := 1.0
		var reveal := float(rec.get("reveal", 0.0))
		if reveal > 0.0:
			var x := clampf(age / reveal, 0.0, 1.0)
			shown = x * x * (3.0 - 2.0 * x)
		d.emission_energy = 3.0 * clampf(1.0 - age / 60.0, 0.0, 1.0) * shown
		var a := clampf(left / DECAL_FADE, 0.0, 1.0) * shown
		if not is_equal_approx(d.modulate.a, a):
			d.modulate = Color(1, 1, 1, a)


func clear_decals() -> void:
	for rec in _decals:
		if is_instance_valid(rec.node):
			(rec.node as Node).queue_free()
	_decals.clear()


func decal_count() -> int:
	return _decals.size()


## The scorch's texture (made once): a ragged dark mark, or its ember glow.
static func scorch_texture(emission: bool) -> ImageTexture:
	if _decal_textures.has(emission):
		return _decal_textures[emission]
	var size := 64
	var image := Image.create(size, size, false, Image.FORMAT_RGBA8)
	var noise := FastNoiseLite.new()
	noise.seed = 7
	noise.frequency = 0.09
	for y in size:
		for x in size:
			var p := Vector2(float(x) + 0.5, float(y) + 0.5) / float(size) * 2.0 - Vector2.ONE
			var r := p.length()
			var n := noise.get_noise_2d(x, y) * 0.5
			var mark := clampf(1.0 - smoothstep(0.25, 0.95, r + n * 0.9), 0.0, 1.0)
			if emission:
				var heat := clampf(1.0 - smoothstep(0.0, 0.5, r + n * 0.5), 0.0, 1.0)
				image.set_pixel(x, y, Color(heat, heat * 0.35, heat * 0.08, 1.0))
			else:
				image.set_pixel(x, y, Color(0.02, 0.018, 0.016, mark * 0.92))
	var tex := ImageTexture.create_from_image(image)
	_decal_textures[emission] = tex
	return tex


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_decal_textures.clear()
	_puff_shader = null
	_profiles.clear()
