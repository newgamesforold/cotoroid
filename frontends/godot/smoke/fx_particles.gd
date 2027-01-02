# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the modern particles and sprites (scripts/fx_particles.gd,
# fx_particles_watch.gd, scripts/emitters.gd): synthetic emitter nodes with their data in
# `extras.kotor`, textures written to user://, no game content. Checks:
#   - texture_traits reads tint, brightness and coverage of a texture
#   - classify gives each class (smoke, steam, cloud, fire, sparks, glow, chunk, lightning,
#     foliage, other) from the data alone, and `stationary` for smoke that stays put
#   - apply builds the original particles and, for the classes that have one, a GPU view; a
#     stationary smoke also a fog volume, fire a light; unclassified emitters only the original;
#     the GPU view keeps the original's placement (box, spread, speed, life, ramp, size curve)
#   - tier 0 draws the original unchanged, 1 adds soft edges, 2 swaps in the GPU view, 3 swaps
#     stationary smoke for the fog volume when the Environment has volumetric fog, 4 lights
#     smoke; a tier change reaches new copies through the watcher; `strip_effects` frees a
#     copy's effect views so that neither the watcher nor a tier change shows them again
#   - keyed emitters follow their clips on whichever view shows (switch, colour, size), and two
#     copies of a model can show different clips
#   - single emitters get the modern sprite material from tier 1 (glow additive, alpha-cut card,
#     plain) and the original's at tier 0, and still batch into one MultiMesh per kind
#   - lightning and chunk emitters are drawn (chunks need their model: none here, so skipped)
#   - the particle budget thins the views of a crowded scene; at most MAX_FIRE_LIGHTS lights
# Prints FX_PARTICLES_SMOKE_OK.
extends Node

const EMITTERS := preload("res://scripts/emitters.gd")
const FX := preload("res://scripts/fx_particles.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const SMOKE_MAPS := preload("res://scripts/fx_smoke_maps.gd")
const SETTINGS_GFX := preload("res://scripts/settings_graphics.gd")
const DIR := "user://fx_particles_smoke"
const MODEL := DIR + "/model.glb"

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_particles_smoke FAIL: %s" % what)


func _near(a: float, b: float) -> bool:
	return absf(a - b) < 0.001


# ---- builders ----

func _write_textures() -> void:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR))
	var opaque := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	opaque.fill(Color(1.0, 1.0, 1.0, 1.0))
	_check(opaque.save_png(DIR + "/opaque.png") == OK, "wrote opaque.png")
	# A grey puff: opaque in the middle, clear at the edges (mean alpha well under 0.7).
	var soft := Image.create(16, 16, false, Image.FORMAT_RGBA8)
	for y in 16:
		for x in 16:
			var d := Vector2(x - 7.5, y - 7.5).length() / 7.5
			soft.set_pixel(x, y, Color(0.8, 0.8, 0.8, clampf(1.0 - d, 0.0, 1.0) * 0.8))
	_check(soft.save_png(DIR + "/soft.png") == OK, "wrote soft.png")
	# An orange glow on black, no alpha channel.
	var orange := Image.create(8, 8, false, Image.FORMAT_RGB8)
	orange.fill(Color(1.0, 0.5, 0.1))
	_check(orange.save_png(DIR + "/orange.png") == OK, "wrote orange.png")
	# Grit: a few opaque specks on clear (sand, about 3 percent of the square, like the game's `fx_sand`).
	var grit := Image.create(16, 16, false, Image.FORMAT_RGBA8)
	grit.fill(Color(0.8, 0.7, 0.5, 0.0))
	for k in 8:
		grit.set_pixel((k * 5) % 16, (k * 7) % 16, Color(0.8, 0.7, 0.5, 1.0))
	_check(grit.save_png(DIR + "/grit.png") == OK, "wrote grit.png")


func _emitter(node_name: String, update: String, render: String, blend: String, c: Dictionary,
		at := Vector3.ZERO, uri := "opaque.png", grid := Vector2i(1, 1), chunk := "") -> Node3D:
	var n := Node3D.new()
	n.name = node_name
	n.position = at
	n.set_meta("extras", {"kotor": {
		"type": "emitter",
		"emitter": {"update": update, "render": render, "blend": blend, "chunk": chunk,
			"texture_uri": uri, "x_grid": grid.x, "y_grid": grid.y},
		"static_controllers": c,
	}})
	return n


# A fountain with the controllers a class needs, overridden by `c`.
func _fountain(node_name: String, c: Dictionary, blend := "normal", render := "normal", uri := "opaque.png",
		at := Vector3.ZERO, grid := Vector2i(1, 1)) -> Node3D:
	var full := {
		"birthrate": [10.0], "lifeexp": [2.0], "sizestart": [0.5], "sizemid": [1.0], "sizeend": [1.5],
		"alphastart": [0.5], "alphamid": [0.5], "alphaend": [0.0], "colorstart": [0.5, 0.5, 0.5],
		"colormid": [0.5, 0.5, 0.5], "colorend": [0.5, 0.5, 0.5], "velocity": [0.2], "randvel": [0.1],
		"spread": [0.5], "xsize": [20.0], "ysize": [10.0], "mass": [0.0],
	}
	full.merge(c, true)
	return _emitter(node_name, "fountain", render, blend, full, at, uri, grid)


# Sets the flags word of an emitter node (and the depth_texture key that says the cache wrote it from its place).
func _flag(e: Node3D, word: int) -> Node3D:
	var emitter: Dictionary = e.get_meta("extras")["kotor"]["emitter"]
	emitter["flags"] = word
	emitter["depth_texture"] = "NULL"
	return e


# v0.4.0: drag only on point-to-point attraction emitters and exponential, the switch.
func _billboard_v04() -> void:
	_check(FX.research_v04, "the v0.4.0 switch is on by default")
	_check(_near(FX.drag_velocity(10.0, 0.6, 2.0), 3.6) and FX.drag_velocity(10.0, 0.0, 1.0) == 10.0 and FX.drag_velocity(10.0, 1.0, 5.0) == 10.0,
		"drag_velocity is v * pow(drag, dt); a drag of 0 or 1 leaves it")
	var ctl := {"drag": [0.6], "velocity": [10.0], "randvel": [2.0], "lifeexp": [8.0]}
	var kinds := {"dragstd": 0x000, "dragp2p": 0x001, "dragbez": 0x003, "dragsel": 0x002}
	var nodes := []
	for n in kinds:
		nodes.append(_flag(_fountain(n, ctl), kinds[n]))
	var no_flags := _fountain("dragold", ctl)    # a cache of converter v17: no flags word at all
	nodes.append(no_flags)
	var dragged_root := _model(nodes)
	EMITTERS.apply(dragged_root, MODEL)
	var k := -log(0.6)
	for n in ["dragstd", "dragbez", "dragsel", "dragold"]:
		var q := dragged_root.get_node(n + "/Particles") as CPUParticles3D
		_check(q.damping_min == 0.0 and q.damping_curve == null, "%s: a standard or bezier emitter ignores drag" % n)
		_check(_near(q.initial_velocity_min, 10.0) and _near(q.initial_velocity_max, 12.0), n + " keeps its speed scatter")
	var dp := dragged_root.get_node("dragp2p/Particles") as CPUParticles3D
	_check(_near(dp.damping_min, k * 11.0) and _near(dp.damping_max, dp.damping_min), "a point-to-point emitter's particles feel drag (%s)" % dp.damping_min)
	_check(_near(dp.initial_velocity_min, 11.0) and _near(dp.initial_velocity_max, 11.0), "launched at the mean speed")
	# Integrated as Godot does (the speed loses damping x curve a step), the speed follows pow(drag, t), not a straight line.
	var v := dp.initial_velocity_min
	var dt := 1.0 / 240.0
	var t := 0.0
	var halves := []
	while t < 8.0 - 1e-6:
		v -= dp.damping_min * dp.damping_curve.sample(t / 8.0) * dt
		t += dt
		if absf(t - 1.0) < dt * 0.5 or absf(t - 4.0) < dt * 0.5:
			halves.append(v)
	_check(absf(float(halves[0]) - 11.0 * pow(0.6, 1.0)) < 0.1 and absf(float(halves[1]) - 11.0 * pow(0.6, 4.0)) < 0.05,
		"the speed after 1 s and 4 s is v0 * 0.6^t (%s)" % [halves])
	_check(absf(v - 11.0 * pow(0.6, 8.0)) < 0.02 and v > 0.0, "and is not zero at the end of the life (%s)" % v)
	var dg := dragged_root.get_node_or_null("dragp2p/ParticlesGpu") as GPUParticles3D
	if dg != null:
		var gpm := dg.process_material as ParticleProcessMaterial
		_check(_near(gpm.damping_min, dp.damping_min) and gpm.damping_curve != null, "the modern view feels the same drag")
	dragged_root.free()
	# The switch off restores the even slowing of every emitter.
	FX.research_v04 = false
	var old_root := _model([_fountain("dragold2", ctl)])
	EMITTERS.apply(old_root, MODEL)
	var oq := old_root.get_node("dragold2/Particles") as CPUParticles3D
	_check(_near(oq.damping_min, 0.6 * 11.0 / 8.0) and oq.damping_curve == null, "research_v04 off: the old even slowing on any emitter (%s)" % oq.damping_min)
	old_root.free()
	FX.research_v04 = true
	_check(FX.drag_profile({"flags": 1, "depth_texture": "NULL"}, {"drag": [0.5], "velocity": [0.0]}, 2.0).is_empty(),
		"no launch speed, nothing to slow")


func _model(children: Array, tracks := {}) -> Node3D:
	var root := Node3D.new()
	root.name = "Model"
	if not tracks.is_empty():
		root.set_meta(EMITTERS.TRACKS_META, tracks)
	for child in children:
		root.add_child(child)
	return root


func _track(times: Array, values: Array, columns := 1) -> Dictionary:
	return {"c": columns, "t": PackedFloat32Array(times), "v": PackedFloat32Array(values)}


func _clip(length: float, nodes: Dictionary) -> Dictionary:
	return {"length": length, "nodes": nodes}


func _ctl(e: Node3D) -> Dictionary:
	return e.get_meta("extras")["kotor"]["static_controllers"]


func _kind_of(e: Node3D) -> String:
	var kotor: Dictionary = e.get_meta("extras")["kotor"]
	var traits := {}
	return FX.classify(kotor["emitter"], kotor["static_controllers"], traits)["kind"]


# ---- the run ----

func _run() -> void:
	# No baked smoke set here (smoke/fx_sixway.gd tests that path): tier 4 smoke is the vertex-lit one, whatever the lab has.
	SMOKE_MAPS.use_dir(DIR + "/no_fx_smoke_set")
	_write_textures()
	MODERN_FX.tier = MODERN_FX.FULL
	_run_traits()
	_run_classes()
	_run_build()
	await _run_tiers()
	_run_grit()
	_run_hold_frame()
	_run_keyed()
	_run_sprites()
	_run_extras()
	await _run_budget_and_lights()

	if _failures == 0:
		print("FX_PARTICLES_SMOKE_OK")
	get_tree().quit(0 if _failures == 0 else 1)


func _run_traits() -> void:
	var white := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	white.fill(Color.WHITE)
	var t := FX.texture_traits(white)
	_check(not t["alpha"] and _near(t["coverage"], 1.0) and _near(t["luma"], 1.0), "white opaque: %s" % t)
	var tinted := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	tinted.fill(Color(1.0, 0.5, 0.0, 0.5))
	t = FX.texture_traits(tinted)
	_check(t["alpha"] and absf(t["coverage"] - 0.5) < 0.01, "half alpha: %s" % t)
	var tint: Color = t["tint"]
	_check(_near(tint.r, 1.0) and tint.g > 0.45 and tint.g < 0.55 and _near(tint.b, 0.0), "tint (%s)" % tint)
	_check(FX.texture_traits(null)["coverage"] == 1.0, "no image reads as opaque white")
	_check(not FX.is_sparse({"alpha": true, "coverage": 0.2}) and FX.is_sparse({"alpha": true, "coverage": 0.04}), "a puff is not sparse, grit is")
	_check(not FX.is_sparse({"alpha": false, "coverage": 0.04}) and not FX.is_sparse({}), "no alpha channel or no traits: not sparse")
	_check(_near(FX.coverage_share({"alpha": true, "coverage": 0.5}), 1.0) and _near(FX.coverage_share({"alpha": true, "coverage": 0.04}), 0.04 / FX.PUFF_COVERAGE)
		and _near(FX.coverage_share({}), 1.0), "coverage share: 1 for a puff or more, in proportion below it")


func _run_classes() -> void:
	var warm := {"tint": Color(1.0, 0.5, 0.1), "alpha": false, "coverage": 1.0, "luma": 0.1}
	var puff := {"tint": Color.WHITE, "alpha": true, "coverage": 0.2, "luma": 0.3}
	var grey := {"colormid": [0.5, 0.5, 0.5], "lifeexp": [4.0], "sizestart": [0.5], "sizemid": [1.0], "sizeend": [2.0],
		"velocity": [0.4], "randvel": [0.2]}
	var e_normal := {"update": "fountain", "blend": "normal", "render": "normal", "chunk": ""}
	var e_add := {"update": "fountain", "blend": "lighten", "render": "normal", "chunk": ""}
	var info := FX.classify(e_normal, grey, puff)
	_check(info["kind"] == FX.SMOKE and info["stationary"], "slow grey puff is stationary smoke: %s" % info)
	var rising := grey.duplicate()
	rising["velocity"] = [2.0]
	info = FX.classify(e_normal, rising, puff)
	_check(info["kind"] == FX.SMOKE and not info["stationary"], "a fast one travels, so it is not stationary: %s" % info)
	var buoyant := grey.duplicate()
	buoyant["velocity"] = [0.3]
	buoyant["mass"] = [-0.03]
	buoyant["lifeexp"] = [5.0]
	info = FX.classify(e_normal, buoyant, puff)
	_check(info["kind"] == FX.SMOKE and not info["stationary"], "a slow puff that buoyancy lifts rises, so it is not stationary: %s" % info)
	var heavy := grey.duplicate()
	heavy["mass"] = [0.005]
	info = FX.classify(e_normal, heavy, puff)
	_check(info["kind"] == FX.SMOKE and info["stationary"], "a little mass over a short life keeps it in place: %s" % info)
	var steam := {"colormid": [1.0, 1.0, 1.0], "lifeexp": [1.5], "sizestart": [0.3], "sizemid": [0.6], "sizeend": [1.0],
		"velocity": [2.0], "randvel": [0.5]}
	_check(FX.classify(e_normal, steam, puff)["kind"] == FX.STEAM, "bright, fast, short is steam")
	var haze := {"colormid": [0.8, 0.8, 0.8], "lifeexp": [10.0], "sizestart": [8.0], "sizemid": [9.0], "sizeend": [10.0],
		"velocity": [0.1], "randvel": [0.0]}
	_check(FX.classify(e_normal, haze, puff)["kind"] == FX.CLOUD, "big, slow, long is cloud")
	var flame := {"colormid": [1.0, 1.0, 1.0], "lifeexp": [1.0], "sizestart": [0.4], "sizemid": [0.6], "sizeend": [0.2],
		"velocity": [0.3]}
	_check(FX.classify(e_add, flame, warm)["kind"] == FX.FIRE, "additive and warm is fire")
	_check(FX.classify(e_add, flame, {"tint": Color(0.3, 0.5, 1.0), "alpha": false, "coverage": 1.0})["kind"] == FX.GLOW,
		"additive and cold is glow")
	var spark := {"colormid": [1.0, 1.0, 1.0], "lifeexp": [0.7], "sizestart": [0.02], "sizemid": [0.02], "sizeend": [0.01],
		"velocity": [3.0], "mass": [1.0]}
	_check(FX.classify({"update": "fountain", "blend": "lighten", "render": "motion_blur", "chunk": ""}, spark, {})["kind"] == FX.SPARKS,
		"tiny, short, falling is sparks")
	_check(FX.classify({"update": "fountain", "blend": "normal", "render": "aligned_to_particle_dir", "chunk": ""}, haze, puff)["kind"] == FX.OTHER,
		"a sheet along its travel is other")
	_check(FX.classify({"update": "fountain", "blend": "punch-through", "render": "normal", "chunk": ""}, grey, puff)["kind"] == FX.OTHER,
		"punch-through is other")
	_check(FX.classify({"update": "fountain", "blend": "normal", "render": "normal", "chunk": "x"}, grey, puff)["kind"] == FX.CHUNK, "a chunk")
	_check(FX.classify({"update": "lightning", "blend": "lighten", "render": "linked", "chunk": ""}, grey, {})["kind"] == FX.LIGHTNING, "lightning")
	var e_single := {"update": "single", "blend": "normal", "render": "normal", "chunk": ""}
	_check(FX.classify(e_single, {"sizestart": [1.0]}, puff)["kind"] == FX.FOLIAGE, "an alpha-cut single is foliage")
	_check(FX.classify(e_single, {"sizestart": [1.0]}, {})["kind"] == FX.OTHER, "an opaque single is other")
	_check(FX.classify({"update": "single", "blend": "lighten", "render": "normal", "chunk": ""}, {"sizestart": [1.0]}, {})["kind"] == FX.GLOW,
		"an additive single is glow")


# What apply builds for each class.
func _build_all() -> Node3D:
	var kids := [
		_fountain("smoke_move", {"velocity": [2.0]}, "normal", "normal", "soft.png"),
		_fountain("smoke_still", {"lifeexp": [4.0], "velocity": [0.2]}, "normal", "normal", "soft.png", Vector3(2, 0, 0)),
		_fountain("steam", {"colormid": [1.0, 1.0, 1.0], "colorstart": [1.0, 1.0, 1.0], "colorend": [1.0, 1.0, 1.0],
			"velocity": [2.0], "randvel": [0.5], "lifeexp": [1.5], "sizestart": [0.3]}, "normal", "normal", "soft.png", Vector3(4, 0, 0)),
		_fountain("cloud", {"sizestart": [8.0], "sizemid": [9.0], "sizeend": [10.0], "lifeexp": [10.0], "velocity": [0.1],
			"birthrate": [3.0]}, "normal", "normal", "soft.png", Vector3(6, 0, 0)),
		_fountain("fire", {"lifeexp": [1.0], "sizestart": [0.4], "sizemid": [0.6], "sizeend": [0.2], "velocity": [0.3],
			"colorstart": [1.0, 1.0, 1.0], "colormid": [1.0, 1.0, 1.0], "birthrate": [10.0]}, "lighten", "normal", "orange.png", Vector3(8, 0, 0)),
		_fountain("sparks", {"lifeexp": [0.7], "sizestart": [0.02], "sizemid": [0.02], "sizeend": [0.01], "velocity": [3.0],
			"mass": [1.0], "birthrate": [20.0]}, "lighten", "motion_blur", "opaque.png", Vector3(10, 0, 0)),
		_fountain("glow", {"colorstart": [0.3, 0.5, 1.0], "colormid": [0.3, 0.5, 1.0], "lifeexp": [1.0], "sizestart": [0.3]},
			"lighten", "normal", "opaque.png", Vector3(12, 0, 0)),
		_fountain("other", {}, "punch-through", "normal", "opaque.png", Vector3(14, 0, 0)),
	]
	return _model(kids)


func _run_build() -> void:
	var root := _build_all()
	var stats := EMITTERS.apply(root, MODEL)
	_check(stats["drawn"] == 8 and stats["skipped"] == 0, "eight fountains drawn: %s" % stats)
	for k in ["smoke", "steam", "cloud", "fire", "sparks", "glow", "other"]:
		_check(int(stats.get("kind_" + k, 0)) >= 1, "class %s counted: %s" % [k, stats])
	_check(int(stats.get("kind_smoke", 0)) == 2, "two smokes: %s" % stats)
	for n in ["smoke_move", "smoke_still", "steam", "cloud", "fire", "sparks", "glow"]:
		_check(root.get_node(n + "/Particles") is CPUParticles3D, n + " keeps the original particles")
		if n == "smoke_still":
			_check(not root.get_node(n).has_node("ParticlesGpu"), "stationary smoke has no GPU view: it keeps the original")
		else:
			_check(root.get_node(n + "/ParticlesGpu") is GPUParticles3D, n + " has a GPU view")
	_check(not root.get_node("other").has_node("ParticlesGpu"), "an unclassified emitter has no GPU view")
	_check(not root.get_node("smoke_still").has_node("ParticlesFog"), "stationary smoke has no haze body")
	_check(root.get_node("cloud").has_node("ParticlesFog"), "a big long-lived cloud (fill) has a haze body")
	_check(not root.get_node("smoke_move").has_node("ParticlesFog"), "moving smoke (not fill) has none")
	_check(not root.get_node("steam").has_node("ParticlesFog") and not root.get_node("fire").has_node("ParticlesFog"), "steam and fire have none")
	var body := root.get_node("smoke_still/ParticlesFog") as FogVolume
	_check(body.shape == RenderingServer.FOG_VOLUME_SHAPE_BOX, "the haze body is a box, not an ellipsoid")
	_check(body.size.x >= FX.HAZE_MIN.x and body.size.y >= FX.HAZE_MIN.y and body.size.x <= FX.HAZE_MAX.x, "the haze body's size is within its limits (%s)" % body.size)
	_check((body.material as ShaderMaterial).shader.code.contains("shader_type fog"), "the haze body has the fog shader")
	_check(root.get_node("fire").has_node("ParticlesLight"), "fire has a light")
	var light := root.get_node("fire/ParticlesLight") as OmniLight3D
	_check(not light.shadow_enabled and light.light_specular == 0.0, "the fire light casts no shadow")
	# The GPU view keeps the original's placement.
	for n in ["smoke_move", "steam", "glow"]:
		var p := root.get_node(n + "/Particles") as CPUParticles3D
		var g := root.get_node(n + "/ParticlesGpu") as GPUParticles3D
		var pm := g.process_material as ParticleProcessMaterial
		# Smoke, steam and cloud are drawn as more, smaller puffs (FX.PUFF); the others as many as the original.
		var puff: Array = FX.PUFF.get(str(p.get_meta(FX.KIND_META, "")), [1.0, 1.0])
		_check(absi(g.amount - ceili(float(p.amount) * float(puff[0]) / (1.0 - 0.5 * FX.LIFE_SPREAD))) <= 1 and _near(g.lifetime, p.lifetime), n + " amount (%d vs %d x %s, raised for the shorter lives) and life" % [g.amount, p.amount, puff[0]])
		# The draw shader's per-particle number is the random lifetime factor: it must be on.
		_check(_near(pm.lifetime_randomness, FX.LIFE_SPREAD), n + " gives each particle a random lifetime factor (the shader's seed)")
		_check(pm.emission_box_extents.x == p.emission_box_extents.x and pm.emission_box_extents.z == p.emission_box_extents.z,
			n + " emission rectangle (%s vs %s)" % [pm.emission_box_extents, p.emission_box_extents])
		_check(_near(pm.spread, p.spread) and _near(pm.initial_velocity_min, p.initial_velocity_min)
			and _near(pm.initial_velocity_max, p.initial_velocity_max), n + " spread and velocity")
		_check(pm.direction == Vector3.UP and not g.local_coords, n + " direction and world coordinates")
		var curve := (pm.scale_curve as CurveTexture).curve
		_check(_near(curve.sample(1.0), 1.0) and _near(curve.sample(0.0), p.scale_amount_curve.sample(0.0)),
			n + " size curve")
	_check((root.get_node("sparks/ParticlesGpu").process_material as ParticleProcessMaterial).gravity.y < -9.0, "sparks fall")
	# `drag` 0.5 on steam (velocity 2 + randvel 0.5, life 1.5): it loses half its mean launch speed, 2.25, over its life.
	var drag_c := {"drag": [0.5], "velocity": [2.0], "randvel": [0.5]}
	_check(_near(FX.drag_damping(drag_c, 1.5), 0.5 * 2.25 / 1.5), "drag: half the mean launch speed lost over the life")
	_check(FX.drag_damping({"velocity": [2.0]}, 1.5) == 0.0 and FX.drag_damping({"drag": [3.0], "velocity": [2.0]}, 1.0) == 2.0,
		"no drag, no slowing; drag above 1 stops a particle at its end, not before")
	_billboard_v04()
	_check(_near((root.get_node("smoke_move/Particles") as CPUParticles3D).damping_min, 0.0), "smoke with no drag is not slowed")
	_check((root.get_node("smoke_move/ParticlesGpu").process_material as ParticleProcessMaterial).gravity == Vector3.ZERO,
		"smoke with no mass has no gravity")
	root.free()


func _gpu(root: Node, n: String) -> GPUParticles3D:
	return root.get_node(n + "/ParticlesGpu") as GPUParticles3D


func _orig(root: Node, n: String) -> CPUParticles3D:
	return root.get_node(n + "/Particles") as CPUParticles3D


func _run_tiers() -> void:
	var root := _build_all()
	EMITTERS.apply(root, MODEL)
	add_child(root)
	var tree := get_tree()
	# Tier 0: the original, nothing else.
	FX.apply_all(tree, 0)
	_check(_orig(root, "smoke_move").visible and _orig(root, "smoke_move").emitting, "tier 0 draws the original")
	_check(not _gpu(root, "smoke_move").visible and not _gpu(root, "smoke_move").emitting, "tier 0 hides the GPU view")
	var material := (_orig(root, "smoke_move").mesh as QuadMesh).material as StandardMaterial3D
	_check(not material.proximity_fade_enabled, "tier 0 has no soft edges")
	# Tier 1: the original with soft edges.
	FX.apply_all(tree, 1)
	_check(_orig(root, "smoke_move").visible and material.proximity_fade_enabled, "tier 1: original with soft edges")
	_check(_orig(root, "other").visible and ((_orig(root, "other").mesh as QuadMesh).material as ShaderMaterial).get_shader_parameter("soft_distance") > 0.0,
		"tier 1: bent air fades near something solid")
	# Tier 2: GPU particles; the original is off.
	FX.apply_all(tree, 2)
	_check(_gpu(root, "smoke_move").visible and _gpu(root, "smoke_move").emitting, "tier 2 draws the GPU view")
	_check(not _orig(root, "smoke_move").visible and not _orig(root, "smoke_move").emitting, "tier 2 hides the original")
	_check(_orig(root, "other").visible, "an unclassified emitter stays the original at tier 2")
	for t in [2, 3, 4]:
		FX.apply_all(tree, t)
		_check(_orig(root, "smoke_still").visible and _orig(root, "smoke_still").emitting
			and ((_orig(root, "smoke_still").mesh as QuadMesh).material as StandardMaterial3D).proximity_fade_enabled,
			"tier %d: stationary smoke draws the original with soft edges" % t)
	FX.apply_all(tree, 2)
	_check(_near(_gpu(root, "smoke_move").amount_ratio, 0.7), "tier 2 draws 70 percent (%f)" % _gpu(root, "smoke_move").amount_ratio)
	# Tier 3 with no volumetric fog: fill smoke stays puffs, all of them. With it: a haze body and fewer puffs.
	FX.renderer_override = 1   # headless has no Forward+ to ask
	FX.apply_all(tree, 3)
	_check(_gpu(root, "cloud").visible and not (root.get_node("cloud/ParticlesFog") as FogVolume).visible,
		"tier 3 without volumetric fog keeps the puffs")
	var full_ratio := _gpu(root, "cloud").amount_ratio
	FX.apply_all(tree, 2)
	_check(not (root.get_node("cloud/ParticlesFog") as FogVolume).visible, "tier 2 shows no haze body")
	var world := WorldEnvironment.new()
	world.environment = Environment.new()
	world.environment.volumetric_fog_enabled = true
	add_child(world)
	FX.forget_environment()
	FX.apply_all(tree, 3)
	var still_body := root.get_node("cloud/ParticlesFog") as FogVolume
	_check(still_body.visible, "tier 3 with volumetric fog: fill smoke shows its haze body")
	_check(_gpu(root, "cloud").visible and _gpu(root, "cloud").emitting, "the puffs ride on the body")
	var haze_ratio := _gpu(root, "cloud").amount_ratio
	_check(haze_ratio < full_ratio or _near(haze_ratio, 0.02), "with a body the puff ratio drops (%f from %f)" % [haze_ratio, full_ratio])
	_check(_gpu(root, "smoke_move").visible and _near(_gpu(root, "smoke_move").amount_ratio, 1.0), "moving smoke stays puffs, all of them")
	# Not Forward+: the body is never shown and the puffs stay as they were.
	FX.renderer_override = 0
	FX.apply_all(tree, 3)
	_check(not still_body.visible and _near(_gpu(root, "cloud").amount_ratio, full_ratio), "without Forward+ the puffs stay as they were")
	FX.renderer_override = 1
	FX.apply_all(tree, 3)
	# Gallery switch: a root told not to show haze keeps its puffs.
	FX.allow_haze(root, false)
	_check(not still_body.visible and _near(_gpu(root, "cloud").amount_ratio, full_ratio), "allow_haze(false) keeps puffs only")
	FX.allow_haze(root, true)
	_check(still_body.visible, "allow_haze(true) shows the body again")
	# Tier 4: lit smoke.
	FX.apply_all(tree, 4)
	var shader: Shader = (_gpu(root, "smoke_move").material_override as ShaderMaterial).shader
	_check(shader.code.contains("#define LIT"), "tier 4 lights the smoke")
	var fire_shader: Shader = (_gpu(root, "fire").material_override as ShaderMaterial).shader
	_check(not fire_shader.code.contains("#define LIT") and fire_shader.code.contains("#define ADDITIVE"), "fire stays additive and unlit")
	FX.apply_all(tree, 3)
	_check(not (( _gpu(root, "smoke_move").material_override as ShaderMaterial).shader.code.contains("#define LIT")), "back to unlit at tier 3")

	# The watcher: a tier change reaches the views with no call from here.
	world.queue_free()
	FX.forget_environment()
	MODERN_FX.tier = 0
	MODERN_FX.version += 1
	for i in 4:
		await get_tree().process_frame
	_check(get_tree().root.has_node("FxParticlesWatch"), "the watcher exists")
	_check(_orig(root, "smoke_move").visible and not _gpu(root, "smoke_move").visible, "the watcher applied tier 0")
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	for i in 4:
		await get_tree().process_frame
	_check(_gpu(root, "smoke_move").visible and not _orig(root, "smoke_move").visible, "the watcher applied tier 3")
	# A copy made now picks up the tier when it enters the tree.
	MODERN_FX.tier = 0
	MODERN_FX.version += 1
	await get_tree().process_frame
	await get_tree().process_frame
	var copy: Node3D = root.duplicate()
	MODERN_FX.tier = 2
	MODERN_FX.version += 1
	add_child(copy)
	for i in 20:
		await get_tree().process_frame
	_check(_gpu(copy, "steam").visible and not _orig(copy, "steam").visible, "a copy added after a tier change follows it")
	copy.free()
	# A stripped copy (the party screen's cards): its effects are gone, so neither the watcher nor a tier change
	# shows them again. Hiding them was not enough (a droid companion smoked on its card). A light of the model stays.
	var still: Node3D = root.duplicate()
	var own_light := OmniLight3D.new()
	own_light.name = "ModelLight"
	still.add_child(own_light)
	var stripped := EMITTERS.strip_effects(still)
	_check(stripped > 0, "strip_effects freed the effect views (%d)" % stripped)
	add_child(still)
	for i in 20:
		await get_tree().process_frame
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	for i in 4:
		await get_tree().process_frame
	var left := 0
	for node in still.find_children("*", "", true, false):
		if node is CPUParticles3D or node is GPUParticles3D or node is FogVolume or node is MultiMeshInstance3D \
				or (node is OmniLight3D and node != own_light):
			left += 1
	_check(left == 0, "a stripped copy keeps no effect views after the watcher and a tier change (%d left)" % left)
	_check(still.has_node("ModelLight"), "a stripped copy keeps the model's own light")
	still.free()
	root.free()
	FX.renderer_override = -1
	MODERN_FX.tier = MODERN_FX.FULL


func _run_keyed() -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	var smoke := _fountain("vent", {}, "normal", "normal", "soft.png")
	var spark := _fountain("zap", {"lifeexp": [0.7], "sizestart": [0.02], "sizemid": [0.02], "sizeend": [0.01], "velocity": [3.0],
		"mass": [1.0], "birthrate": [0.0]}, "lighten", "motion_blur")
	var tracks := {
		"on": _clip(1.0, {
			"vent": {"birthrate": _track([0.0], [10.0]), "sizeend": _track([0.0], [3.0]),
				"colorstart": _track([0.0], [1.0, 0.25, 0.125], 3)},
			"zap": {"birthrate": _track([0.0], [3.0])},
		}),
		"off": _clip(1.0, {"vent": {"birthrate": _track([0.0], [0.0])}, "zap": {"birthrate": _track([0.0], [0.0])}}),
	}
	var template := _model([smoke, spark], tracks)
	EMITTERS.apply(template, MODEL)
	var a: Node3D = template.duplicate()
	var b: Node3D = template.duplicate()
	add_child(a)
	add_child(b)
	FX.apply_all(get_tree(), 3)
	EMITTERS.bind(a)
	EMITTERS.bind(b)
	EMITTERS.update(a, "off", 0.0)
	EMITTERS.update(b, "on", 0.0)
	_check(not _gpu(a, "vent").emitting and _gpu(b, "vent").emitting, "two copies show different clips (GPU view)")
	_check(not _orig(a, "vent").emitting and not _orig(b, "vent").emitting, "the hidden original stays off in both")
	_check(_gpu(b, "zap").emitting, "on starts the sparks that started off")
	var material := _gpu(b, "vent").material_override as ShaderMaterial
	var tint_mul: Color = material.get_shader_parameter("tint_mul")
	_check(_near(tint_mul.r, 2.0) and _near(tint_mul.g, 0.5) and _near(tint_mul.b, 0.25), "colour ratio goes to the GPU view (%s)" % tint_mul)
	var vent_spread: Vector2 = _gpu(b, "vent").get_meta("fx_scale_spread", Vector2.ONE)
	var vent_k: float = float(_gpu(b, "vent").get_meta("fx_scale_k", 1.0))   # fill smoke is also bigger by the tier
	_check(_near((_gpu(b, "vent").process_material as ParticleProcessMaterial).scale_min, 2.0 * vent_k * vent_spread.x)
		and _near((_gpu(b, "vent").process_material as ParticleProcessMaterial).scale_max, 2.0 * vent_k * vent_spread.y), "size ratio 2 goes to the GPU view")
	EMITTERS.update(a, "on", 0.0)
	_check(_gpu(a, "vent").emitting, "a switches on again")
	# The switch follows a tier change: at tier 0 the original takes over (style switching).
	MODERN_FX.tier = 0
	FX.apply_all(get_tree(), 0)
	EMITTERS.update(a, "off", 0.0)
	_check(not _orig(a, "vent").emitting and not _gpu(a, "vent").emitting, "tier 0: off")
	EMITTERS.update(a, "on", 0.0)
	_check(_orig(a, "vent").emitting and _orig(a, "vent").visible, "tier 0: the original follows the clip")
	MODERN_FX.tier = 3
	FX.apply_all(get_tree(), 3)
	_check(_gpu(a, "vent").emitting and not _orig(a, "vent").emitting, "tier 3: the GPU view follows it again")
	a.free()
	b.free()
	template.free()


func _run_sprites() -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	var c := {"birthrate": [1.0], "alphastart": [1.0], "sizestart": [0.5], "colorstart": [1.0, 1.0, 1.0]}
	var glow := _emitter("glow", "single", "normal", "lighten", c, Vector3(1, 0, 0), "orange.png")
	var card := _emitter("card", "single", "billboard_to_local_z", "normal", c, Vector3(2, 0, 0), "soft.png")
	var plain := _emitter("plain", "single", "normal", "normal", c, Vector3(3, 0, 0), "opaque.png")
	var glow2 := _emitter("glow2", "single", "normal", "lighten", c, Vector3(4, 0, 0), "orange.png")
	var root := _model([glow, card, plain, glow2])
	var tree_root := root
	var stats := EMITTERS.apply(root, MODEL)
	_check(stats["sprites"] == 4 and stats["sprites_batched"] == 4 and stats["sprite_groups"] == 3,
		"the two glows share a batch; card and plain have their own: %s" % stats)
	add_child(root)
	var codes := {}
	for g in root.find_children("*", "MultiMeshInstance3D", true, false):
		var m := g.material_override as ShaderMaterial
		codes[g.name] = m.shader.code
		_check(m.shader.code.contains("cot_fx_tier"), "tier 3 draws the modern sprite shader")
	var joined := "\n".join(codes.values())
	_check(joined.contains("#define ADDITIVE") and joined.contains("#define CARD") and joined.contains("#define BATCHED"),
		"glow, card and batched variants exist")
	FX.apply_all(get_tree(), 0)
	for g in root.find_children("*", "MultiMeshInstance3D", true, false):
		_check(not (g.material_override as ShaderMaterial).shader.code.contains("cot_fx_tier"), "tier 0 draws the original sprite shader")
	FX.apply_all(get_tree(), 1)
	for g in root.find_children("*", "MultiMeshInstance3D", true, false):
		_check((g.material_override as ShaderMaterial).shader.code.contains("cot_fx_tier"), "tier 1 draws the modern sprite shader")
	root.free()
	# A flock's flipbook plays slower than its own rate; a glow's does not.
	var flipbook := c.merged({"fps": [30.0], "framestart": [0.0], "frameend": [15.0]}, true)
	var bird := _emitter("bird", "single", "normal", "normal", flipbook, Vector3.ZERO, "soft.png")
	var conjure := _emitter("conjure", "single", "normal", "lighten", flipbook, Vector3(1, 0, 0), "orange.png")
	for flip_node in [bird, conjure]:
		flip_node.get_meta("extras")["kotor"]["emitter"].merge({"x_grid": 4, "y_grid": 4}, true)
	var flock := _model([bird, conjure])
	EMITTERS.apply(flock, MODEL)
	add_child(flock)
	var rates := {}
	for g in flock.find_children("*", "MultiMeshInstance3D", true, false):
		var m := g.material_override as ShaderMaterial
		rates["card" if m.shader.code.contains("#define CARD") else "glow"] = (m.get_shader_parameter("flip") as Vector2).y
	_check(_near(float(rates.get("card", 0.0)), 30.0 * EMITTERS.CARD_FLIP_RATE), "a card's flipbook is slowed: %s" % [rates])
	_check(_near(float(rates.get("glow", 0.0)), 30.0), "a glow's keeps its rate: %s" % [rates])
	flock.free()
	# A keyed sprite is its own node and still has both materials.
	var keyed := _emitter("lamp", "single", "normal", "lighten", c, Vector3.ZERO, "orange.png")
	var tracks := {"off": _clip(1.0, {"lamp": {"alphastart": _track([0.0], [0.0])}}),
		"on": _clip(1.0, {"lamp": {"alphastart": _track([0.0], [1.0])}})}
	var model := _model([keyed], tracks)
	stats = EMITTERS.apply(model, MODEL)
	_check(stats["sprites_dynamic"] == 1, "a keyed sprite is dynamic")
	add_child(model)
	FX.apply_all(get_tree(), 3)
	EMITTERS.bind(model)
	var sprite := model.get_node("lamp/ModelSprite") as MultiMeshInstance3D
	_check((sprite.material_override as ShaderMaterial).shader.code.contains("instance uniform"), "dynamic variant uses instance uniforms")
	var phase: float = sprite.get_instance_shader_parameter("sprite_seed")
	_check((sprite.material_override as ShaderMaterial).shader.code.contains("v_seed = sprite_seed") and phase > 0.0 and phase < 1.0, "a moving sprite has its own seed (%f)" % phase)
	EMITTERS.update(model, "off", 0.0)
	_check(not sprite.visible, "the clip switches the sprite off")
	EMITTERS.update(model, "on", 0.0)
	_check(sprite.visible, "and on")
	model.free()


func _run_extras() -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	var bolt := _emitter("bolt", "lightning", "linked", "lighten", {
		"sizestart": [0.1], "sizemid": [0.1], "alphastart": [1.0], "lightningsubdiv": [3.0], "lightningzigzag": [10.0],
		"lightningradius": [0.3], "lightningdelay": [0.08], "colorstart": [0.6, 0.8, 1.0],
	}, Vector3.ZERO, "opaque.png")
	var chunks := _emitter("rocks", "fountain", "normal", "normal", {"birthrate": [2.0], "lifeexp": [2.0], "sizestart": [1.0]},
		Vector3.ZERO, "opaque.png", Vector2i(1, 1), "missing_chunk_model")
	var root := _model([bolt, chunks])
	var stats := EMITTERS.apply(root, MODEL)
	_check(root.get_node("bolt").has_node("Lightning"), "a lightning emitter is drawn")
	_check(not root.get_node("rocks").has_node("Chunks"), "a chunk emitter whose model is missing is not drawn")
	_check(stats["drawn"] == 1 and stats["skipped"] == 1, "counts: %s" % stats)
	var bolt_view := root.get_node("bolt/Lightning") as Node3D
	add_child(root)
	FX.apply_all(get_tree(), 0)
	_check(not bolt_view.visible, "tier 0 draws no lightning")
	FX.apply_all(get_tree(), 3)
	_check(bolt_view.visible, "tier 3 draws it")
	root.free()


func _run_budget_and_lights() -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	var kids := []
	for i in 40:
		kids.append(_fountain("s%d" % i, {"birthrate": [40.0], "lifeexp": [2.0], "velocity": [2.0]}, "normal", "normal", "soft.png",
			Vector3(i, 0, 0)))
	for i in 12:
		kids.append(_fountain("f%d" % i, {"lifeexp": [1.0], "sizestart": [0.4], "sizemid": [0.6], "sizeend": [0.2], "velocity": [0.3],
			"colorstart": [1.0, 1.0, 1.0], "colormid": [1.0, 1.0, 1.0], "birthrate": [10.0]}, "lighten", "normal", "orange.png",
			Vector3(i * 2, 0, 5)))
	var root := _model(kids)
	var stats := EMITTERS.apply(root, MODEL)
	_check(int(stats.get("lights", 0)) <= FX.LIGHTS_PER_MODEL, "lights per model are capped (%s)" % stats.get("lights", 0))
	add_child(root)
	var camera := Camera3D.new()
	add_child(camera)
	camera.make_current()
	FX.apply_all(get_tree(), 3)
	var total := FX.enforce_budget(get_tree())
	_check(total <= FX.MAX_TOTAL, "budget total is capped (%d)" % total)
	var shown := 0.0
	for i in 40:
		shown += _gpu(root, "s%d" % i).amount * _gpu(root, "s%d" % i).amount_ratio
	_check(shown <= FX.MAX_TOTAL * 1.02, "drawn particles are within the budget (%f)" % shown)
	# More fire models than lights: the watcher lights at most MAX_FIRE_LIGHTS.
	var more := []
	for m in 8:
		var model := _model([_fountain("g%d" % m, {"lifeexp": [1.0], "sizestart": [0.4], "sizemid": [0.6], "sizeend": [0.2],
			"velocity": [0.3], "colorstart": [1.0, 1.0, 1.0], "colormid": [1.0, 1.0, 1.0], "birthrate": [10.0]},
			"lighten", "normal", "orange.png", Vector3(m, 0, 10))])
		EMITTERS.apply(model, MODEL)
		model.position = Vector3(m * 3, 0, 0)
		add_child(model)
		more.append(model)
	for i in 100:
		await get_tree().process_frame
	var lit := 0
	var total_lights := 0
	for node in get_tree().get_nodes_in_group(FX.LIGHT_GROUP):
		total_lights += 1
		if (node as Node3D).visible:
			lit += 1
	_check(total_lights > FX.MAX_FIRE_LIGHTS, "there are more fire lights than the cap (%d)" % total_lights)
	_check(lit > 0 and lit <= FX.MAX_FIRE_LIGHTS, "at most %d fire lights are lit (%d)" % [FX.MAX_FIRE_LIGHTS, lit])
	for m in more:
		m.free()
	camera.free()
	root.free()


# A still puff on a smoke sheet with a random start and no frame rate keeps its random frame for its whole life; a
# moving one, and a still one whose puffs all start on one frame, still step through the sheet over their life.
func _run_hold_frame() -> void:
	var still := {"lifeexp": [4.0], "velocity": [0.2], "framestart": [0.0], "frameend": [15.0]}
	var moving := still.duplicate()
	moving["velocity"] = [2.0]
	var root := _model([
		_flag(_fountain("held", still, "normal", "normal", "soft.png", Vector3.ZERO, Vector2i(4, 4)), 0x020),
		_flag(_fountain("moves", moving, "normal", "normal", "soft.png", Vector3(4, 0, 0), Vector2i(4, 4)), 0x020),
		_fountain("one_start", still, "normal", "normal", "soft.png", Vector3(8, 0, 0), Vector2i(4, 4)),
	])
	EMITTERS.apply(root, MODEL)
	var held := _orig(root, "held")
	_check(held.anim_offset_max > held.anim_offset_min and is_zero_approx(held.anim_speed_max), "a still random-start puff holds one random frame (%f..%f, speed %f)" % [held.anim_offset_min, held.anim_offset_max, held.anim_speed_max])
	_check(_orig(root, "moves").anim_speed_max > 0.0, "a moving puff still steps through the sheet")
	_check(_orig(root, "one_start").anim_speed_max > 0.0, "a still puff with no random start still steps through the sheet")
	var ramp := held.color_ramp
	var peak := 0.0
	for c in ramp.colors:
		peak = maxf(peak, c.a)
	_check(ramp.get_point_count() == FX.EVEN_FADE_STEPS + 1 and is_zero_approx(ramp.sample(1.0).a) and _near(peak, 0.5),
		"a still puff fades to nothing and keeps its peak (%d points, end %f, peak %f)" % [ramp.get_point_count(), ramp.sample(1.0).a, peak])
	_check(_near(ramp.sample(0.875).a, 0.5 * pow(0.25, FX.EVEN_FADE_POWER)), "its fade is bent by the display gamma (%f)" % ramp.sample(0.875).a)
	_check(_orig(root, "moves").color_ramp.get_point_count() == 3, "a moving puff keeps the content's ramp")
	_check(not held.sorting_use_aabb_center, "emitters are ordered by where they stand, not by their moving bounds")
	root.free()


# Grit (a sparse texture such as sand) in a fill emitter: the haze body is thinner in proportion to the texture's coverage,
# and the puffs keep their own texture, count, size and alpha at tiers 3 and 4 (a cantina interior was a wall of dust).
func _run_grit() -> void:
	var cloud := {"sizestart": [8.0], "sizemid": [9.0], "sizeend": [10.0], "lifeexp": [10.0], "velocity": [0.1], "birthrate": [3.0]}
	var root := _model([
		_fountain("puffs", cloud, "normal", "normal", "soft.png"),
		_fountain("grit", cloud, "normal", "normal", "grit.png", Vector3(20, 0, 0)),
	])
	EMITTERS.apply(root, MODEL)
	add_child(root)
	var puffs := _gpu(root, "puffs")
	var grit := _gpu(root, "grit")
	_check(not bool(puffs.get_meta("fx_sparse", true)) and bool(grit.get_meta("fx_sparse", false)), "the grit view is sparse, the puff view is not")
	_check(FX._six_maps(grit).is_empty(), "grit never draws the baked smoke")
	var dens_puffs := float((root.get_node("puffs/ParticlesFog").material as ShaderMaterial).get_shader_parameter("density"))
	var dens_grit := float((root.get_node("grit/ParticlesFog").material as ShaderMaterial).get_shader_parameter("density"))
	_check(dens_grit < 0.3 * dens_puffs, "the grit's haze is much thinner than the puffs' (%f vs %f)" % [dens_grit, dens_puffs])
	FX.renderer_override = 1
	FX.apply_all(get_tree(), 4)
	var gain_puffs := float((puffs.material_override as ShaderMaterial).get_shader_parameter("gain"))
	var gain_grit := float((grit.material_override as ShaderMaterial).get_shader_parameter("gain"))
	_check(_near(gain_puffs, SETTINGS_GFX.fill_gain(4)) and _near(gain_grit, 1.0), "tier 4: puffs thickened, grit at its own alpha (%f, %f)" % [gain_puffs, gain_grit])
	_check(_near(float(puffs.get_meta("fx_scale_k")), SETTINGS_GFX.fill_scale(4)) and _near(float(grit.get_meta("fx_scale_k")), 1.0), "tier 4: puffs bigger, grit its own size")
	_check(grit.amount_ratio < puffs.amount_ratio, "tier 4: grit is not drawn denser (%f vs %f)" % [grit.amount_ratio, puffs.amount_ratio])
	root.queue_free()
