# SPDX-License-Identifier: GPL-3.0-or-later
#
# One lightning bolt (see fx_lightning.gd for what the data means): builds a jagged polyline on
# the CPU by recursive midpoint displacement, at the emitter's own restrike rate, and hands the
# ribbons to shaders/fx_lightning.gdshader, which turns them to face the camera.
#
#   path      emitter origin -> the emitter's reference child node (its target), else a default
#             length straight along +Y
#   shape     `levels` rounds of midpoint displacement (the first offset follows lightningradius,
#             each round 0.55 of the one before); the coarse rounds come from a slow seed that
#             changes every few restrikes, the fine rounds from a fresh one each restrike, so a
#             sustained bolt keeps its outline while it crackles
#   branches  up to branch_count (at most 8) forks from the main path, 20 to 40 degrees off,
#             half width, one level of sub-branches
#   strands   tier 3 and up: thinner bolts with the same ends and other seeds (force lightning)
#   restrike  every `delay` seconds; 1 in 6 is a dim miss that keeps the old shape; the first
#             restrike after the bolt is switched on is a bright flash
#   light     tier 3 and up: one OmniLight3D at the middle, eased, no shadow
#
# Concurrency is capped (MAX_BOLTS draw, MAX_LIGHTS light). The RNG is seeded, not the wall
# clock. Presentation only.
extends MeshInstance3D

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const CLOCK := preload("res://scripts/fx_clock.gd")

const MAX_BOLTS := 12
const MAX_LIGHTS := 4
const MAX_BRANCHES := 8
const SLOW_LEVELS := 3
const SLOW_PERIOD := 4
const BEAM_TICK := 0.03     # a beam bolt re-rolls its pieces on this tick (1 to 3 ticks each)
const GHOST_TICKS := 3

static var _active: Array = []
# Bolts of the redesigned powers (`designed`, scripts/fx_redesign/families/lightning.gd) have a
# budget of their own, so a two-handed Force Lightning is not hidden by the scene's emitters.
static var _designed_active: Array = []
const MAX_DESIGNED := 24
# Bolts of a standing beam (`standing`: scenery arcing from object to object for as long as the area
# is there, scripts/beam_fx.gd) have a budget of their own too, and are cheap: they restrike at the
# emitter's own delay, with few forks, and not at all while nothing of them is in view.
static var _standing_active: Array = []
const MAX_STANDING := 40
const STANDING_FORKS := 3
const STANDING_NEAR := 10.0      # metres: a bolt this near is always built (its ends may be off screen)
const STANDING_LIGHT_END := 30.0 # metres: its light has faded out by here

# Set by fx_lightning.gd `make`.
var seed_value := 0
var fallback_length := 3.0
var radius := 0.0
var halo_width := 0.3
var zigzag := 0
var subdiv := 2
var delay := 0.066
var branch_cap := 0
var base: Color = Color(0.6, 0.75, 1.0, 1.0)
var wscale := 1.0
var tier := 3
# Script-beam look (scripts/beam_fx.gd sets it; every other caller keeps the default look): a wide
# bloom, the path re-rolled piece by piece every 1 to 3 ticks, many short-lived forks, an
# afterglow of the last paths, arcs crawling over the target end and a light from `light_tier`.
var beam_mode := false
var light_tier := 3
var core_white := 0.8
var bloom_k := 0.0
var crawl_count := 0     # arcs round the end point (beam mode; 0 none)
var last_forks := 0
var last_crawl := 0
var last_ghosts := 0
# Redesign (all default to today's look): `designed` bolts count against MAX_DESIGNED; `via` bends
# the path through a point (bolt space) so a channel can splay off a hand and converge on the
# target; `fork_slots` fixes the beam mode's fork count (-1: by tier); `crawl_enabled` false
# draws no arcs round the end point.
var designed := false
var standing := false
var lit := true             # a standing bolt with a light (one per beam)
var via := Vector3.INF
var fork_slots := -1
var crawl_enabled := true
var _target := Vector3.ZERO
var _resolved := false
var _clock := 0.0
var _roll := 0
var _on := true
var _fresh := true
var _flash := 0.0
var _energy := 1.0
var _flicker := 1.0
var _share := 1.0
var _light: OmniLight3D = null
var _light_energy := 0.0
var _rng := RandomNumberGenerator.new()
var _slow := RandomNumberGenerator.new()
var _ghosts: Array = []   # {pts, age}: the paths of the last ticks, fading

# The ribbons of one build.
var _pos := PackedVector3Array()
var _c0 := PackedFloat32Array()
var _c1 := PackedFloat32Array()
var _c2 := PackedFloat32Array()
var _uv := PackedVector2Array()
var _uv2 := PackedVector2Array()
var _idx := PackedInt32Array()


func _enter_tree() -> void:
	var list := _list()
	if not list.has(self):
		list.append(self)
	_fresh = true


func _exit_tree() -> void:
	_active.erase(self)
	_designed_active.erase(self)
	_standing_active.erase(self)
	if _light != null:
		_light.queue_free()
		_light = null


# A clip keyed the bolt on or off. Switching on arms the first-frame flash.
func set_on(on: bool) -> void:
	if on and not _on:
		_fresh = true
	_on = on


func _find_target() -> void:
	_resolved = true
	var parent := get_parent()
	# Bolts of one model add up where they share a path; each dims by the square root of how many.
	var mates := 1
	if parent != null and parent.get_parent() != null:
		mates = 0
		for sib in parent.get_parent().get_children():
			if sib.get_node_or_null("Lightning") != null:
				mates += 1
	_share = 1.0 / sqrt(float(maxi(mates, 1)))
	if parent != null:
		for child in parent.get_children():
			var n := child as Node3D
			if n == null or n == self or not n.has_meta("extras"):
				continue
			var extras: Variant = n.get_meta("extras", null)
			if extras is Dictionary and extras.get("kotor", null) is Dictionary:
				var kotor: Dictionary = extras["kotor"]
				if kotor.has("reference") or str(kotor.get("type", "")) == "reference":
					_target = n.position
					return
	_target = Vector3(0.0, fallback_length, 0.0)


## A beam (scripts/beam_fx.gd) points the bolt at its target, in the bolt's own space.
func set_target(local: Vector3) -> void:
	if not _resolved:
		_find_target()
	_target = local


## The end of the bolt in its own space (for the smoke).
func target() -> Vector3:
	if not _resolved:
		_find_target()
	return _target


func _process(delta: float) -> void:
	delta = CLOCK.step(delta)
	var live := _slot()
	var show := _on and tier >= 1 and live >= 0 and live < _cap()
	if not show:
		if mesh != null and mesh.get_surface_count() > 0:
			mesh.clear_surfaces()
		_set_light(0.0, delta)
		return
	if not _resolved:
		_find_target()
	_clock += delta
	if standing and not _in_view():
		return
	var interval := delay if delay >= 0.04 else 0.066
	interval = clampf(interval, 0.04, 0.12)
	if beam_mode and not standing:
		interval = BEAM_TICK
	_flash = maxf(_flash - delta * 9.0, 0.0)
	if _fresh or _clock >= interval or mesh == null or mesh.get_surface_count() == 0:
		_clock = 0.0
		_restrike()
	var energy := _flicker * (1.0 + _flash * 1.6) * _share
	set_instance_shader_parameter("energy", energy)
	_set_light(energy, delta)


func _slot() -> int:
	return _list().find(self)


func _list() -> Array:
	return _designed_active if designed else (_standing_active if standing else _active)


func _cap() -> int:
	return MAX_DESIGNED if designed else (MAX_STANDING if standing else MAX_BOLTS)


# Whether a standing bolt may be seen: near the camera, or an end or the middle in its view.
func _in_view() -> bool:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return true
	var a := global_position
	var b := to_global(_target)
	var mid := (a + b) * 0.5
	return camera.global_position.distance_to(mid) < STANDING_NEAR + a.distance_to(b) * 0.5 \
		or camera.is_position_in_frustum(a) or camera.is_position_in_frustum(b) or camera.is_position_in_frustum(mid)


## Bolts the caps hide right now (scene bolts past MAX_BOLTS, designed ones past MAX_DESIGNED,
## standing ones past MAX_STANDING).
static func over_cap() -> int:
	return maxi(_active.size() - MAX_BOLTS, 0) + maxi(_designed_active.size() - MAX_DESIGNED, 0) \
		+ maxi(_standing_active.size() - MAX_STANDING, 0)


func _restrike() -> void:
	_roll += 1
	var miss := false
	if _fresh:
		_flash = 1.0
		_flicker = 1.1
	else:
		_rng.seed = hash(Vector2i(seed_value, _roll * 7919 + 13))
		miss = _rng.randi() % 6 == 0
		_flicker = 0.3 if miss else _rng.randf_range(0.6, 1.2)
		if beam_mode and not miss and _rng.randi() % 5 == 0:
			_flash = maxf(_flash, 0.8)     # a strike: the light flares with it
	_fresh = false
	if miss and mesh != null and mesh.get_surface_count() > 0:
		return
	_build()


func _build() -> void:
	_pos.clear()
	_c0.clear()
	_c1.clear()
	_c2.clear()
	_uv.clear()
	_uv2.clear()
	_idx.clear()
	_rng.seed = hash(Vector2i(seed_value, _roll * 104729 + 7))
	_slow.seed = hash(Vector2i(seed_value, (_roll / SLOW_PERIOD) * 15485863 + 3))
	var a := Vector3.ZERO
	var b := _target
	var length := maxf(a.distance_to(b), 0.05)
	var levels := clampi(ceili(log(float(maxi(zigzag, 20))) / log(2.0)), 3, 5)
	if tier <= 1:
		levels = maxi(2, levels - 2)
	# The first offset: the data's radius, kept between 5 and 15 percent of the length. A
	# radius of nothing (a ray) still crackles a little.
	var amp := clampf(radius, 0.05 * length, 0.15 * length)
	if radius <= 0.0:
		amp = 0.07 * length
	# A short bolt gets a narrower ribbon, so a metre-long ray is a line, not a blob.
	var halo := minf(halo_width, 0.045 * length + 0.03)
	var core_w := clampf(halo * 0.12, 0.012, 0.03)
	var hw := 0.5 * halo * wscale * (0.6 + 0.4 * _share)
	var cr := clampf(core_w / maxf(halo, 0.01), 0.04, 0.4)

	if beam_mode:
		# A wide bloom round a thin white-hot core: the ribbon is wider, the core keeps its width.
		hw *= 1.7
		cr /= 1.7
		set_instance_shader_parameter("bloom", bloom_k)
		set_instance_shader_parameter("whiteness", core_white)
	var main: PackedVector3Array
	if via.is_finite() and via.distance_to(a) > 0.01 and via.distance_to(b) > 0.01:
		# Two legs through `via`, each with the finer rounds of a bolt half its length.
		var l2 := maxi(levels - 1, 2)
		var first: PackedVector3Array
		var second: PackedVector3Array
		if beam_mode:
			first = _polyline_pieces(a, via, l2, amp * 0.6)
			second = _polyline_pieces(via, b, l2, amp * 0.6)
		else:
			first = _polyline(a, via, l2, amp * 0.6, _slow, _rng, SLOW_LEVELS)
			second = _polyline(via, b, l2, amp * 0.6, _slow, _rng, SLOW_LEVELS)
		main = first
		for i in range(1, second.size()):
			main.append(second[i])
	elif beam_mode and levels >= 3:
		main = _polyline_pieces(a, b, levels, amp)
	else:
		main = _polyline(a, b, levels, amp, _slow, _rng, SLOW_LEVELS)
	last_ghosts = 0
	if beam_mode:
		_afterglow(main, hw, cr)
	_strip(main, hw, cr, 1.0, 0.0)

	if tier >= 3:
		var strands := 0
		if radius > 0.0 and zigzag >= 20 and _share > 0.6:
			strands = 2 if tier >= 4 else 1
		for s in strands:
			var r2 := RandomNumberGenerator.new()
			r2.seed = hash(Vector2i(seed_value + 31 * (s + 1), _roll * 31 + s))
			var r3 := RandomNumberGenerator.new()
			r3.seed = hash(Vector2i(seed_value + 57 * (s + 1), (_roll / 2) * 17 + s))
			var strand := _polyline(a, b, levels, amp * 0.8, r3, r2, SLOW_LEVELS)
			_strip(strand, hw * 0.55, cr * 1.2, 0.6, 0.0)
	last_forks = 0
	last_crawl = 0
	if beam_mode:
		if tier >= 2:
			_forks(main, length, hw, cr)
			if crawl_enabled:
				_crawl(b, hw, cr)
	elif tier >= 2 and branch_cap > 0:
		_branches(main, length, amp, hw, cr)
	if not beam_mode and tier >= 3 and radius > 0.0:
		_spikes(b, length, hw, cr)
	_commit(length)


# Recursive midpoint displacement from a to b; coarse rounds draw from `slow`, fine from `fast`.
func _polyline(a: Vector3, b: Vector3, levels: int, amp: float,
		slow: RandomNumberGenerator, fast: RandomNumberGenerator, slow_levels: int) -> PackedVector3Array:
	var pts := PackedVector3Array([a, b])
	var off := amp
	var kink := 0.3
	for level in levels:
		var r := slow if level < slow_levels else fast
		var next := PackedVector3Array()
		for i in pts.size() - 1:
			var p := pts[i]
			var q := pts[i + 1]
			var d := (q - p)
			var mid := (p + q) * 0.5
			if d.length() > 0.0001:
				mid += _perp(d.normalized(), r.randf() * TAU) * (minf(off, d.length() * kink) * r.randf_range(-1.0, 1.0))
			next.append(p)
			next.append(mid)
		next.append(pts[pts.size() - 1])
		pts = next
		off *= 0.7
	return pts


# Beam mode: the path in four coarse pieces (slow seed, so the outline holds) and each piece
# re-rolled on its own: every 1 to 3 ticks, offset from its neighbours, so the bolt changes
# piece by piece, not all at once. The joints between pieces are the coarse points.
func _polyline_pieces(a: Vector3, b: Vector3, levels: int, amp: float) -> PackedVector3Array:
	var coarse := _polyline(a, b, 2, amp, _slow, _slow, 0)
	var out := PackedVector3Array([coarse[0]])
	var r := RandomNumberGenerator.new()
	for p in coarse.size() - 1:
		var per := 1 + posmod(hash(Vector2i(seed_value, p * 131 + 5)), 3)
		var epoch := (_roll + p * 2) / per
		r.seed = hash(Vector2i(seed_value + p * 977, epoch * 7919 + 1))
		var piece := _polyline(coarse[p], coarse[p + 1], levels - 2, amp * 0.5, r, r, 0)
		for i in range(1, piece.size()):
			out.append(piece[i])
	return out


# Beam mode: the paths of the last GHOST_TICKS ticks stay as a dim thin trace that fades.
func _afterglow(main: PackedVector3Array, hw: float, cr: float) -> void:
	for g in _ghosts:
		g.age += 1
	_ghosts = _ghosts.filter(func(g: Dictionary) -> bool: return g.age <= GHOST_TICKS)
	for g in _ghosts:
		_strip(g.pts, hw * 0.55, minf(cr * 1.6, 0.6), 0.2 * (1.0 - float(g.age) / float(GHOST_TICKS + 1)), 0.0)
		last_ghosts += 1
	_ghosts.append({"pts": main, "age": 0})


# Beam mode: many short forks. Each slot lives 1 to 3 ticks, then draws somewhere else on the
# channel (or rests): a flickering crown of short branches, not a fixed tree.
func _forks(main: PackedVector3Array, length: float, hw: float, cr: float) -> void:
	var n := main.size()
	if n < 6:
		return
	var slots := fork_slots if fork_slots >= 0 else 6 + 4 * (clampi(tier, 2, 4) - 2)
	var r := RandomNumberGenerator.new()
	for f in slots:
		var life := 1 + posmod(hash(Vector2i(seed_value, f * 71 + 3)), 3)
		var epoch := (_roll + f * 2) / life
		var age := (_roll + f * 2) % life
		r.seed = hash(Vector2i(seed_value + f * 613, epoch * 1327 + 9))
		if r.randf() > 0.6:
			continue
		var i := r.randi_range(maxi(1, n / 10), n - 3)
		var t := (main[i + 1] - main[i - 1]).normalized()
		var ang := deg_to_rad(r.randf_range(25.0, 60.0))
		var dir := (t * cos(ang) + _perp(t, r.randf() * TAU) * sin(ang)).normalized()
		var bl := length * r.randf_range(0.06, 0.2)
		var pts := _polyline(main[i], main[i] + dir * bl, 3, bl * 0.35, r, r, 0)
		_strip(pts, hw * 0.45, minf(cr * 2.2, 0.6), 0.9 - 0.25 * float(age), 0.9)
		last_forks += 1


# Beam mode: short local bolts crawling over the target at the contact end. Each lives 1 or 2
# ticks, heads away from the channel and sags a little (they run over a body, not through air).
func _crawl(at: Vector3, hw: float, cr: float) -> void:
	var count := crawl_count if crawl_count > 0 else (3 if tier < 3 else 5)
	var back := (-_target).normalized()
	var r := RandomNumberGenerator.new()
	for c in count:
		var life := 1 + posmod(hash(Vector2i(seed_value, c * 53 + 1)), 2)
		var epoch := (_roll + c) / life
		r.seed = hash(Vector2i(seed_value + c * 389, epoch * 4001 + 17))
		if r.randf() > 0.75:
			continue
		var dir := (back * 0.35 + _perp(back, r.randf() * TAU) * 0.9 + Vector3(0.0, -0.25, 0.0)).normalized()
		var sl := r.randf_range(0.22, 0.5)
		var pts := _polyline(at, at + dir * sl, 3, sl * 0.3, r, r, 0)
		_strip(pts, hw * 0.4, minf(cr * 2.5, 0.6), 0.85, 0.8)
		last_crawl += 1


static func _perp(dir: Vector3, angle: float) -> Vector3:
	var helper := Vector3.UP if absf(dir.y) < 0.9 else Vector3.RIGHT
	var u := dir.cross(helper).normalized()
	var v := dir.cross(u)
	return u * cos(angle) + v * sin(angle)


# One ribbon along `pts`, as one quad per segment (4 vertices each). Every vertex carries both
# ends of its segment, the bisector plane at each end and the brightness at each end; the shader
# draws the distance to the segment (a capsule), clipped at the bisectors, so joints are round,
# no wedge exists at any angle, and no pixel is drawn by two segments. `fade_root` > 0 tapers
# from the root to the tip (a branch), 0 tapers only the last tenth at each end (the main path).
func _strip(pts: PackedVector3Array, hw: float, cr: float, bright: float, fade_root: float) -> void:
	var n := pts.size()
	if n < 2:
		return
	var w := PackedFloat32Array()
	var br := PackedFloat32Array()
	for i in n:
		var t := float(i) / float(n - 1)
		var f := 1.0
		if fade_root > 0.0:
			f = 1.0 - fade_root * t
		else:
			f = sqrt(clampf(minf(minf(t, 1.0 - t) / 0.1, 1.0), 0.0, 1.0))
		w.append(hw * (0.35 + 0.65 * f))
		br.append(bright * (0.45 + 0.55 * f))
	for i in n - 1:
		var a := pts[i]
		var b := pts[i + 1]
		# The neighbours: the shader finds the bisector planes from them in image space. A strip end
		# has none (the point itself), so it is a round cap that is not clipped.
		var pa := pts[i - 1] if i > 0 else a
		var nb := pts[i + 2] if i + 2 < n else b
		var k := _pos.size()
		for corner in 4:
			var u := float(corner / 2)
			var side := -1.0 if corner % 2 == 0 else 1.0
			_pos.append(a)
			_uv.append(Vector2(u, side))
			_uv2.append(Vector2(br[i], br[i + 1]))
			_c0.append_array([b.x, b.y, b.z, w[i]])
			_c1.append_array([pa.x, pa.y, pa.z, cr])
			_c2.append_array([nb.x, nb.y, nb.z, w[i + 1]])
		_idx.append_array([k, k + 1, k + 2, k + 1, k + 3, k + 2])


# Forks from the main path: from the third round on (every vertex past the first eighth),
# probability 0.12 each, at most branch_cap (and 8), 20 to 40 degrees off the path, a fifth to a
# third of its length, half width; the first fork may carry a sub-branch.
func _branches(main: PackedVector3Array, length: float, amp: float, hw: float, cr: float) -> void:
	var count := 0
	var cap := mini(branch_cap, MAX_BRANCHES)
	var n := main.size()
	var guard := 0
	while count < cap and guard < 3:
		guard += 1
		for i in range(maxi(2, n / 8), n - 2):
			if count >= cap:
				break
			if _rng.randf() > 0.12 * float(guard):
				continue
			var t := (main[i + 1] - main[i - 1]).normalized()
			var ang := deg_to_rad(_rng.randf_range(20.0, 40.0))
			var dir := (t * cos(ang) + _perp(t, _rng.randf() * TAU) * sin(ang)).normalized()
			var bl := length * _rng.randf_range(0.25, 0.4)
			var tip := main[i] + dir * bl
			var bamp := amp * (bl / length) * 1.5
			var br := _polyline(main[i], tip, 3, bamp, _rng, _rng, 0)
			_strip(br, hw * 0.5, minf(cr * 2.0, 0.6), 0.8, 0.9)
			count += 1
			if count == 1 or _rng.randf() < 0.25:
				var j := br.size() / 2
				if j > 0 and j < br.size() - 1:
					var bt := (br[j + 1] - br[j - 1]).normalized()
					var sdir := (bt * cos(ang) + _perp(bt, _rng.randf() * TAU) * sin(ang)).normalized()
					var sub := _polyline(br[j], br[j] + sdir * bl * 0.4, 2, bamp * 0.5, _rng, _rng, 0)
					_strip(sub, hw * 0.3, minf(cr * 3.0, 0.7), 0.6, 0.9)


# Short spikes where the bolt strikes its target.
func _spikes(at: Vector3, length: float, hw: float, cr: float) -> void:
	var back := (-_target).normalized()
	for i in 3:
		var dir := (back * 0.5 + _perp(back, _rng.randf() * TAU) * 0.9).normalized()
		var sl := clampf(length * _rng.randf_range(0.04, 0.09), 0.12, 0.45)
		var pts := _polyline(at, at + dir * sl, 2, sl * 0.25, _rng, _rng, 0)
		_strip(pts, hw * 0.4, minf(cr * 2.5, 0.6), 0.8, 0.9)


func _commit(length: float) -> void:
	if _pos.is_empty():
		return
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = _pos
	arrays[Mesh.ARRAY_TEX_UV] = _uv
	arrays[Mesh.ARRAY_TEX_UV2] = _uv2
	arrays[Mesh.ARRAY_CUSTOM0] = _c0
	arrays[Mesh.ARRAY_CUSTOM1] = _c1
	arrays[Mesh.ARRAY_CUSTOM2] = _c2
	arrays[Mesh.ARRAY_INDEX] = _idx
	var am: ArrayMesh = mesh as ArrayMesh
	if am == null:
		am = ArrayMesh.new()
		mesh = am
	am.clear_surfaces()
	am.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {},
		(Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
		| (Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM1_SHIFT)
		| (Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM2_SHIFT))
	extra_cull_margin = maxf(length * 0.2, 1.0)


# The light follows the flicker, eased: rises fast, falls slowly, never strobes to black.
func _set_light(energy: float, delta: float) -> void:
	var live := _slot()
	var wanted := 0.0
	if tier >= light_tier and _on and live >= 0 and (lit if standing else live < MAX_LIGHTS):
		wanted = (2.2 if beam_mode else 1.6) * energy * clampf(_target.length() / 4.0, 0.3, 1.0)
	if beam_mode and tier < light_tier and _light != null:
		_light.free()     # the effects tier dropped: no light
		_light = null
		_light_energy = 0.0
	var k := 1.0 - exp(-delta * (30.0 if wanted > _light_energy else (16.0 if beam_mode else 8.0)))
	_light_energy = lerpf(_light_energy, wanted, k)
	if _light == null:
		if _light_energy < 0.05 and not (beam_mode and tier >= light_tier and _on):
			return
		_light = OmniLight3D.new()
		_light.name = "BoltLight"
		_light.shadow_enabled = false
		_light.omni_range = 6.0
		_light.light_specular = 0.2
		if standing:
			_light.distance_fade_enabled = true
			_light.distance_fade_begin = STANDING_LIGHT_END * 0.6
			_light.distance_fade_length = STANDING_LIGHT_END * 0.4
		add_child(_light)
	_light.position = _target * 0.5
	_light.light_color = base.lerp(Color.WHITE, 0.3)
	_light.light_energy = _light_energy
	_light.visible = _light_energy > 0.03


## The light of a beam bolt, or null (none yet, or the effects tier is below `light_tier`).
func light() -> OmniLight3D:
	return _light


## The tier changed: make or drop the light at once (a beam bolt), without waiting for a frame.
func sync_light() -> void:
	if beam_mode:
		_set_light(0.0, 0.0)
