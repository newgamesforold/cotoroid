# SPDX-License-Identifier: GPL-3.0-or-later
#
# Smoke test of the Godot explosion (scripts/explosion_fx.gd, used by
# scripts/visual_fx.gd for explosion-class script effects). Synthetic model
# scenes (emitter nodes with their parameters in `extras.kotor`, as the
# converter writes them), a stub world and module, no game content. Checks:
#   - classify: a grenade-sized additive explosion emitter model is an explosion
#     (radius, fire colour taken from the tinted emitter, white cores skipped,
#     sparks, chunks, light, life from the longest non-chunk lifeexp); a black
#     normal-blend explosion emitter is a scorch; a cluster of small additive
#     fire sprites set about a body, with a debris emitter, is an explosion whose
#     radius reaches the farthest sprite (without debris it is not); a small flash, a heal, a model
#     with a mesh and a model with no emitters are neither
#   - visual_fx plays the explosion for a VisualEffectAtLocation event: one root
#     with the Flash, Glare, Fire (the volume), Sparks, Debris and Dust nodes (two
#     particle systems; the Shockwave only from tier 4), no content model left, and everything is freed after
#     its life; a scorch is a single flat node that lives longer
#   - a held clock freezes the effect (no age, particles at speed 0) and release
#     lets it finish
#   - the classic setting keeps the content model path
# Optional, windowed (never headless):
#   --shot=<png>          render the explosion at three moments (<png minus .png>_<n>.png)
#   --classic-glb=<glb>   also load a converted model and draw it the content way
#                         (fx_attach) beside, to see the old look (supplied at run time)
# Prints EXPLOSION_FX_SMOKE_OK.
extends Node

const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

var _failures := 0
var _shot := ""
var _classic_glb := ""


class StubWorld:
	extends RefCounted
	signal step_events(json: String)
	var models := {}
	var held := false

	func visual_effect_model(effect: int) -> String:
		return models.get(effect, "")

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	func entity_alive(_i: int) -> bool:
		return false

	func audio_clock_held() -> bool:
		return held


class StubModule:
	extends RefCounted
	var scenes := {}
	var built := 0

	func instance_model(resref: String) -> Node3D:
		if not scenes.has(resref):
			return null
		built += 1
		return scenes[resref].call()


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--shot="):
			_shot = arg.substr(7)
		elif arg.begins_with("--classic-glb="):
			_classic_glb = arg.substr(14)
	# The original drawing (tier 0 of modern_fx.gd); the modern classes and leftovers are checked by
	# smoke/fx_combat_smoke.gd.
	MODERN_FX.tier = MODERN_FX.OFF
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("explosion_fx_smoke FAIL: %s" % what)


# ---- builders ----

static func emitter(parent: Node3D, node_name: String, update: String, blend: String, render: String,
		controllers: Dictionary, chunk := "") -> void:
	var n := Node3D.new()
	n.name = node_name
	n.set_meta("extras", {"kotor": {
		"type": "emitter", "emitter": {"update": update, "blend": blend, "render": render, "chunk": chunk,
			"texture": "t", "texture_uri": "", "x_grid": 1, "y_grid": 1},
		"static_controllers": controllers}})
	parent.add_child(n)


static func controllers(size: float, colour: Array, life: float, start := []) -> Dictionary:
	return {
		"sizestart": [size], "sizemid": [size], "sizeend": [size], "lifeexp": [life],
		"colormid": colour, "colorstart": start if not start.is_empty() else colour,
		"colorend": colour, "alphastart": [1.0], "alphamid": [1.0], "alphaend": [0.0],
	}


static func grenade_like() -> Node3D:
	var root := Node3D.new()
	emitter(root, "smoke", "fountain", "normal", "normal", controllers(2.0, [0.4, 0.4, 0.4], 4.0))
	emitter(root, "smoke02", "explosion", "normal", "normal", controllers(3.0, [0.7, 0.7, 0.7], 2.0))
	emitter(root, "parts", "explosion", "normal", "normal", controllers(0.0, [1, 1, 1], 9.0), "chunkmodel")
	emitter(root, "spark", "fountain", "lighten", "motion_blur", controllers(0.1, [1, 1, 1], 0.7))
	emitter(root, "flare", "explosion", "lighten", "billboard_to_local_z", controllers(14.0, [1, 1, 1], 1.0))
	emitter(root, "fire", "explosion", "lighten", "normal", controllers(10.0, [0.2, 0.55, 1.0], 0.2))
	var light := Node3D.new()
	light.name = "light"
	light.set_meta("extras", {"kotor": {"type": "light"}})
	root.add_child(light)
	return root


## A death burst: small fire sprites (size 2.5, below EXPLOSION_MIN_SIZE) set up to 1.4 m
## about the axis under a parent, a fountain and, with `debris`, a chunk emitter.
static func cluster_like(debris := true) -> Node3D:
	var root := Node3D.new()
	var hub := Node3D.new()
	hub.name = "hub"
	hub.position = Vector3(0.0, -0.05, 0.0)
	root.add_child(hub)
	var places := [Vector3(0.0, 1.6, 0.4), Vector3(-0.8, 1.3, 0.4), Vector3(1.4, 1.1, 0.0)]
	for i in places.size():
		emitter(hub, "fire%d" % i, "explosion", "lighten", "billboard_to_local_z", controllers(2.5 - 0.5 * i, [1, 1, 1], 1.0))
		(hub.get_child(i) as Node3D).position = places[i]
	emitter(root, "spray", "fountain", "lighten", "normal", controllers(1.0, [1, 1, 1], 2.0))
	if debris:
		emitter(root, "parts", "explosion", "normal", "normal", controllers(0.0, [1, 1, 1], 9.0), "chunkmodel")
	return root


static func scorch_like() -> Node3D:
	var root := Node3D.new()
	emitter(root, "mark", "explosion", "normal", "billboard_to_local_z", controllers(7.0, [0, 0, 0], -1.0))
	return root


static func flash_like() -> Node3D:
	var root := Node3D.new()
	emitter(root, "flash", "explosion", "lighten", "normal", controllers(1.0, [1, 0.8, 0.4], 0.1))
	return root


static func meshy() -> Node3D:
	var root := grenade_like()
	root.add_child(MeshInstance3D.new())
	return root


func _stage() -> Array:
	var world := StubWorld.new()
	world.models = {1: "boom", 2: "mark", 3: "pop"}
	var module := StubModule.new()
	module.scenes = {"boom": grenade_like, "mark": scorch_like, "pop": flash_like}
	var fx := VISUAL_FX.new()
	add_child(fx)
	fx.setup(world, module)
	return [fx, world, module]


func _event(effect: int) -> Array:
	return [{"Presentation": {"change": {"VisualEffectAtLocation": {
		"effect": effect, "position": {"x_mm": 1000, "y_mm": 2000, "z_mm": 0}, "ticks": 0, "permanent": false}}}}]


# ---- checks ----

func _classify(build: Callable) -> Dictionary:
	var model: Node3D = build.call()
	var spec: Dictionary = EXPLOSION.classify(model)
	model.free()
	return spec


func _classification() -> void:
	var spec: Dictionary = _classify(grenade_like)
	_check(str(spec.get("kind", "")) == "explosion", "grenade-like is an explosion")
	_check(absf(float(spec.radius) - 1.9) < 0.01, "radius from the largest size (%s)" % spec.get("radius"))
	var fire: Color = spec.fire
	_check(fire.b > fire.r and absf(fire.b - 1.0) < 0.01, "fire colour is the tinted emitter's, normalised (%s)" % fire)
	_check(bool(spec.sparks) and bool(spec.chunks) and bool(spec.light), "sparks, chunks and light noted")
	_check(absf(float(spec.life) - 2.0) < 0.01 or float(spec.life) == EXPLOSION.MIN_LIFE or float(spec.life) <= EXPLOSION.MAX_LIFE,
		"life within bounds (%s)" % spec.get("life"))
	_check(absf(float(spec.life) - 4.0) > 0.01 and float(spec.life) <= EXPLOSION.MAX_LIFE, "life clamped, chunk lifeexp 9 ignored")
	var smoke: Color = spec.smoke
	_check(maxf(smoke.r, maxf(smoke.g, smoke.b)) <= 0.45 + 0.001, "smoke tint is held dark")
	var scorch: Dictionary = _classify(scorch_like)
	_check(str(scorch.get("kind", "")) == "scorch" and bool(scorch.scorch), "black normal explosion emitter is a scorch")
	var cluster: Dictionary = _classify(cluster_like)
	_check(str(cluster.get("kind", "")) == "explosion" and bool(cluster.get("cluster", false)),
		"small fire sprites with debris are an explosion (%s)" % cluster)
	_check(absf(float(cluster.get("radius", 0.0)) - (1.4 + EXPLOSION.CLUSTER_REACH * 2.5)) < 0.01,
		"a cluster's radius reaches its farthest sprite (%s)" % cluster.get("radius"))
	_check(not bool(spec.get("cluster", true)), "a grenade is not a cluster")
	_check(_classify(cluster_like.bind(false)).is_empty(), "small fire sprites without debris are not ours")
	_check(_classify(flash_like).is_empty(), "a small flash is not ours")
	_check(_classify(meshy).is_empty(), "a model with a mesh is not ours")
	_check(_classify(func() -> Node3D: return Node3D.new()).is_empty(), "a model with no emitters is not ours")
	_check(EXPLOSION.classify(null).is_empty(), "null is not ours")


func _node_names(root: Node) -> Array:
	var out := []
	for c in root.get_children():
		out.append(c.name)
	return out


func _play() -> void:
	var s := _stage()
	var fx: Node = s[0]
	var world: StubWorld = s[1]
	var module: StubModule = s[2]
	fx.ingest(_event(1))
	var st: Dictionary = fx.stats()
	_check(int(st.spawned) == 1 and int(st.explosions) == 1 and int(st.live) == 1, "one explosion spawned (%s)" % st)
	var root: Node3D = fx._live[0].node
	var names := _node_names(root)
	for want in ["Flash", "Glare", "Fire", "Sparks", "Debris", "Dust"]:
		_check(names.has(want), "root has %s (%s)" % [want, names])
	_check(root.get_child_count() == 9, "nine nodes under the root (%d)" % root.get_child_count())
	_check(root.find_children("*", "GPUParticles3D", true, false).size() == 5, "five particle systems (sparks, low sparks, small, big and skimming debris)")
	_check(root.find_children("*", "MeshInstance3D", true, false).size() == 3, "the glare, the fire volume and the dust ring are the only meshes")
	_check(root.get_script() == EXPLOSION, "the root is the explosion node")
	_check(module.built == 1, "the model was instanced once, for its data")
	var life := float(root.life)
	_check(life >= EXPLOSION.MIN_LIFE and life <= EXPLOSION.MAX_LIFE, "life %s" % life)
	_check(absf(root.global_position.x - 1.0) < 0.001 and absf(root.global_position.z + 2.0) < 0.001, "placed at the event")

	# Held: nothing moves.
	world.held = true
	fx.step(0.5, true)
	_check(absf(float(root.age)) < 0.0001, "a held effect does not age (%s)" % root.age)
	var p: GPUParticles3D = root.get_node("Sparks")
	_check(p.speed_scale == 0.0, "held particles run at speed 0")
	world.held = false
	fx.step(1.0 / 60.0, false)
	_check(float(root.age) > 0.0 and p.speed_scale == 1.0, "released, it moves again")

	# Runs out and is freed.
	var t := 0.0
	var steps := 0
	while is_instance_valid(root) and fx.stats().live > 0 and steps < 1000:
		fx.step(1.0 / 60.0, false)
		t += 1.0 / 60.0
		steps += 1
	_check(fx.stats().live == 0, "the effect ended")
	_check(not is_instance_valid(root), "the root was freed")
	_check(absf(t - (life - 1.0 / 60.0)) < 0.1, "it lasted its life: %.2f of %.2f" % [t, life])
	_check(fx.get_child_count() == 0, "nothing left under visual_fx (%d)" % fx.get_child_count())

	# A scorch.
	fx.ingest(_event(2))
	st = fx.stats()
	_check(int(st.scorches) == 1 and int(st.live) == 1, "a scorch spawned")
	var mark: Node3D = fx._live[0].node
	_check(mark.get_child_count() == 1 and mark.get_node_or_null("Scorch") != null, "a scorch is one flat node")
	_check(float(mark.life) == EXPLOSION.SCORCH_LIFE, "the scorch outlasts the explosion")
	fx.reset()
	_check(fx.get_child_count() == 0 and fx.stats().live == 0, "reset frees the scorch")

	# A flash is not ours: the content path keeps its model.
	fx.ingest(_event(3))
	_check(int(fx.stats().explosions) == 1 and int(fx.stats().spawned) == 3, "the flash took the content path (%s)" % fx.stats())
	_check(fx._live[0].node.get_script() != EXPLOSION, "the content path has no explosion node")
	fx.reset()

	# Classic keeps the content model for an explosion too.
	fx.classic = true
	fx.ingest(_event(1))
	var classic_root: Node3D = fx._live[0].node
	_check(classic_root.get_script() != EXPLOSION and classic_root.get_child_count() == 1, "classic draws the content model")
	fx.reset()
	_check(fx.get_child_count() == 0, "everything freed")
	fx.free()


func _run() -> void:
	_classification()
	_play()
	if _shot != "":
		await _photograph()
	if _failures == 0:
		print("EXPLOSION_FX_SMOKE_OK")
	get_tree().quit(1 if _failures > 0 else 0)


# ---- the photograph (windowed) ----

func _photograph() -> void:
	if DisplayServer.get_name() == "headless":
		print("explosion_fx_smoke: headless, no photograph")
		return
	var stage := Node3D.new()
	add_child(stage)
	var env := Environment.new()
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color(0.05, 0.06, 0.08)
	env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	env.ambient_light_color = Color(0.35, 0.37, 0.42)
	env.tonemap_mode = Environment.TONE_MAPPER_AGX
	env.glow_enabled = true
	env.glow_hdr_threshold = 0.95
	env.glow_intensity = 0.55
	env.glow_strength = 1.0
	var we := WorldEnvironment.new()
	we.environment = env
	stage.add_child(we)
	var floor_mesh := MeshInstance3D.new()
	var plane := PlaneMesh.new()
	plane.size = Vector2(40, 40)
	floor_mesh.mesh = plane
	var mat := StandardMaterial3D.new()
	mat.albedo_color = Color(0.32, 0.31, 0.3)
	mat.roughness = 0.9
	floor_mesh.material_override = mat
	stage.add_child(floor_mesh)
	var wall := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(40, 8, 0.5)
	wall.mesh = box
	wall.position = Vector3(0, 4, -6)
	wall.material_override = mat
	stage.add_child(wall)
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-55, 30, 0)
	sun.light_energy = 0.5
	stage.add_child(sun)
	var cam := Camera3D.new()
	cam.position = Vector3(0, 2.4, 7.5)
	cam.current = true
	stage.add_child(cam)
	cam.look_at(Vector3(0, 1.0, 0))
	var spec: Dictionary = EXPLOSION.default_spec(2.0)
	var fxs: Array = []
	var one: Node3D = EXPLOSION.new()
	one.build(spec)
	one.position = Vector3(0, 0, 0)
	stage.add_child(one)
	var mark: Node3D = EXPLOSION.new()
	mark.build(_classify(scorch_like))
	stage.add_child(mark)
	fxs.append(one)
	fxs.append(mark)
	if _classic_glb != "":
		var doc := GLTFDocument.new()
		var state := GLTFState.new()
		if doc.append_from_file(_classic_glb, state) == OK:
			var model: Node = doc.generate_scene(state)
			if model is Node3D:
				model.set_meta(EMITTERS.FX_META, _classic_glb)
				var holder := Node3D.new()
				holder.position = Vector3(-6, 0, 0)
				holder.add_child(model)
				stage.add_child(holder)
				print("explosion_fx_smoke: classic ", EMITTERS.fx_attach(model, 2.0, 0.0, true))
				one.position = Vector3(2.5, 0, 0)
				mark.position = Vector3(2.5, 0, 0)
	var times := [0.12, 0.45, 1.1]
	var done := 0.0
	var n := 0
	for target in times:
		while done < float(target):
			await get_tree().process_frame
			var dt := 1.0 / 60.0
			for f in fxs:
				f.advance(dt)
			done += dt
		await RenderingServer.frame_post_draw
		var image := get_viewport().get_texture().get_image()
		var path := "%s_%d.png" % [_shot.trim_suffix(".png"), n]
		print("explosion_fx_smoke: saved %s err=%d" % [path, image.save_png(path)])
		n += 1
	stage.queue_free()
