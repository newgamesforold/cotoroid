# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the beam looks (scripts/beam_fx.gd, scripts/fx_beam_styles.gd): `style_of`
# maps VFX_* names to a kind; every kind builds between two ends (with and without a source
# model, at effects tier 0 and 3), follows a moved end, runs its clock, follows a tier change,
# and frees cleanly. Headless has no renderer, so the shaders are checked by the cargo test
# `shaders_compile_smoke`. Prints BEAM_STYLES_OK.
extends Node

const BEAM := preload("res://scripts/beam_fx.gd")
const MODERN := preload("res://scripts/modern_fx.gd")
const STYLES := ["lightning", "flame", "cold", "ion", "stun", "drain"]

var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("beam_styles FAIL: %s" % what)


func _ready() -> void:
	var names := {
		"VFX_BEAM_FLAME_SPRAY": "flame", "VFX_BEAM_COLD_RAY": "cold", "VFX_BEAM_ION_RAY_01": "ion",
		"VFX_BEAM_ION_RAY_02": "ion", "VFX_BEAM_STUN_RAY": "stun", "VFX_BEAM_DROID_STUN": "stun",
		"VFX_BEAM_DRAIN_LIFE": "drain", "VFX_BEAM_DEATH_FIELD": "drain",
		"VFX_BEAM_LIGHTNING_S": "lightning", "VFX_BEAM_STORM": "lightning", "VFX_BEAM_SHOCK": "lightning",
		"VFX_FNF_MOTION": "lightning", "": "lightning", "vfx_beam_flame_spray": "flame"}
	for n in names:
		_check(BEAM.style_of(n) == names[n], "style_of(%s) is %s, got %s" % [n, names[n], BEAM.style_of(n)])

	var was_tier: int = MODERN.tier
	for tier in [0, 3]:
		MODERN.tier = tier
		MODERN.version += 1
		for style in STYLES:
			for with_model in [false, true]:
				_one(style, with_model, tier)
	# A tier change on a live beam adds and removes the particles.
	MODERN.tier = 0
	MODERN.version += 1
	var b: Node3D = BEAM.new()
	b.build(null, 5, "flame")
	add_child(b)
	b.set_ends(Vector3.ZERO, Vector3(5, 1, 0))
	_check(not b._look.has_particles(), "flame at tier 0 has no particles")
	MODERN.tier = 3
	MODERN.version += 1
	b.advance(0.016)
	_check(b._look.has_particles(), "a tier change to 3 adds the particles")
	b.set_ends(Vector3.ZERO, Vector3(5, 1, 0))
	MODERN.tier = 1
	MODERN.version += 1
	b.advance(0.016)
	_check(not b._look.has_particles(), "a tier change to 1 removes them")
	b.free()
	MODERN.tier = was_tier

	if _failures == 0:
		print("BEAM_STYLES_OK: style_of, six looks at tier 0 and 3, follow, tier change")
		get_tree().quit(0)
	else:
		get_tree().quit(1)


func _one(style: String, with_model: bool, tier: int) -> void:
	var tag := "%s model=%s tier=%d" % [style, with_model, tier]
	var model: Node3D = null
	if with_model:
		model = Node3D.new()
		model.add_child(MeshInstance3D.new())
	var beam: Node3D = BEAM.new()
	beam.build(model, 11, style)
	add_child(beam)
	_check(beam.style() == style, "%s: style() is %s" % [tag, beam.style()])
	if with_model and style != "lightning":
		_check(not is_instance_valid(model), "%s: the source model is freed" % tag)
	var a := Vector3(0, 1, 0)
	var z := Vector3(6, 1, 0)
	beam.set_ends(a, z)
	beam.advance(0.016)
	beam.set_held(false)
	_check((beam.ends()[1] as Vector3).is_equal_approx(z), "%s: ends() keeps the target" % tag)
	_check(beam.position.is_equal_approx(a) or style == "lightning", "%s: the beam sits at the source" % tag)
	if style != "lightning":
		var look: RefCounted = beam._look
		_check(look.ribbon.scale.z > 5.9 and look.ribbon.scale.z < 6.1, "%s: the ribbon is the beam's length" % tag)
		_check(look.has_particles() == (tier >= 2), "%s: particles only from tier 2" % tag)
		_check(look.light == null or look.light.visible == (tier >= 1), "%s: the light follows the tier" % tag)
	_structure(beam, style, tier, with_model)
	# Move both ends: the look follows.
	var z2 := Vector3(0, 2, -8)
	beam.set_ends(Vector3(1, 1, 1), z2)
	beam.advance(0.016)
	if style != "lightning":
		var l: float = beam._look.ribbon.scale.z
		_check(absf(l - (z2 - Vector3(1, 1, 1)).length()) < 0.01, "%s: the ribbon follows both ends (%f)" % [tag, l])
		_check(beam._look.glow.position.is_equal_approx(Vector3(0, 0, -l)) or style == "drain", "%s: the glow sits at the far end" % tag)
	# Held: the clock stands still.
	beam.set_held(true)
	beam.advance(1.0)
	beam.set_held(false)
	beam.advance(0.5)
	# Zero length does not break it.
	beam.set_ends(Vector3(2, 2, 2), Vector3(2, 2, 2))
	beam.advance(0.016)
	beam.free()


# The review's structure: lightning layers, the ion's packets and no core, the stun's
# volume, the drain's wisps and no solid beam.
func _structure(beam: Node3D, style: String, tier: int, with_model: bool) -> void:
	var tag := "%s model=%s tier=%d" % [style, with_model, tier]
	match style:
		"lightning":
			_check(beam.bolt_count() >= 1, "%s: the lightning has a bolt" % tag)
			var forks := 0
			var crawl := 0
			var ghosts := 0
			var lit := false
			for bolt in beam.bolts:
				_check(bolt.beam_mode, "%s: the bolt is the modern one" % tag)
				for i in 12:
					bolt._process(0.04)
					forks += bolt.last_forks
					crawl += bolt.last_crawl
					ghosts += bolt.last_ghosts
				lit = lit or bolt.light() != null
			if tier >= 2:
				_check(forks > 0, "%s: forks drawn (%d)" % [tag, forks])
				_check(crawl > 0, "%s: arcs crawl over the target (%d)" % [tag, crawl])
				_check(lit, "%s: a real light is present" % tag)
			else:
				_check(forks == 0 and crawl == 0, "%s: no forks or crawl at a low tier" % tag)
				_check(not lit, "%s: no light at a low tier" % tag)
			_check(ghosts > 0, "%s: an afterglow follows the channel (%d)" % [tag, ghosts])
		"ion":
			var look: RefCounted = beam._look
			_check(look.packet_count() > 0, "%s: the ion ray has packets" % tag)
			_check(not look.has_core(), "%s: the ion ray has no core" % tag)
			_check(look.ring != null and look.crawl.size() > 0, "%s: an EMP ring and crawling filaments" % tag)
			_check(beam.bolt_count() == 0, "%s: no lightning bolt in the ion ray" % tag)
			_check(look.ION_COLOUR.is_equal_approx(Color(0.3, 0.95, 0.9)), "%s: ION_COLOUR" % tag)
			beam.advance(1.0)     # the packets have crossed: the ring opens, the filaments crawl
			var on := 0
			for c in look.crawl:
				on += 1 if c._on else 0
			_check((on > 0) == (tier >= 1), "%s: the filaments follow the tier (%d on)" % [tag, on])
		"stun":
			_check(beam._look.is_volume(), "%s: the stun ray is a tube" % tag)
			_stun_direction(tag)
		"drain":
			var look: RefCounted = beam._look
			_check(not look.has_core(), "%s: the drain has no core" % tag)
			if tier >= 2:
				_check(look.wisp_count() > 0, "%s: wisps stream to the caster" % tag)
				_check(look.ribbon_opacity() <= 0.2, "%s: at most a faint thread (%f)" % [tag, look.ribbon_opacity()])
				_check(look.wisps_are_streaks(), "%s: the wisps are stretched streaks, not dots" % tag)
			else:
				_check(look.wisp_count() == 0, "%s: no wisps at a low tier" % tag)


# The stun ray's pulses run from the caster to the victim only and slowly: the travel slope stays
# positive for the whole life of the beam (the clock is never reset, so look far ahead), at about
# half the old speed or less, and the shader draws the travel as one bounded function of the clock
# (not a clock times a drifting speed, whose slope goes negative as the clock grows).
func _stun_direction(tag: String) -> void:
	var styles = preload("res://scripts/fx_beam_styles.gd")
	var lo := 1e9
	var hi := -1e9
	var t := 0.0
	while t < 3000.0:
		var s: float = styles.stun_pulse_speed(t)
		lo = minf(lo, s)
		hi = maxf(hi, s)
		t += 0.05
	_check(lo > 0.3, "%s: every stun pulse runs toward the target (slowest %f cells/s)" % [tag, lo])
	_check(hi < 1.7, "%s: the stun pulses are slow (fastest %f cells/s; it was 3.9)" % [tag, hi])
	var code: String = (styles.TUBE_SHADER as Shader).code
	_check(code.contains("float travel =") and not code.contains("t * speed"), "%s: the tube shader's pulses follow a monotonic travel" % tag)
