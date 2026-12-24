# SPDX-License-Identifier: GPL-3.0-or-later
#
# The combat and script-effect stations of the effects gallery (smoke/effects_gallery.gd): bolts,
# muzzle flash, hit sparks, wall scorch, glances, the saber, grenades and the Force or buff
# classes. The effects are the game's own scripts (combat_fx.gd, visual_fx.gd, fx_combat_saber.gd)
# driven by a stub world and module (smoke/effects_gallery_synth.gd), as smoke/fx_combat_smoke.gd
# does. The bolt, muzzle flash, saber, grenade and Force classes take a real converted model when
# the cache has one; hits, the wall scorch and glances have no content model and are synthetic.
extends RefCounted

const COMBAT_FX := preload("res://scripts/combat_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const FX_SABER := preload("res://scripts/fx_combat_saber.gd")
const SYNTH := preload("res://smoke/effects_gallery_synth.gd")
const EX_SMOKE := preload("res://smoke/explosion_fx.gd")
const COMBAT_SMOKE := preload("res://smoke/fx_combat_smoke.gd")
const ROOM_LAYER := 1 << 19
const GAP := 8.0
const START := 10.0

var _saber: Dictionary = {}
var _sabers: Array[Dictionary] = []
var _camera: Camera3D


## A fighter's world that stands `lane_y` higher: bolts of several lanes fly side by side.
class LaneWorld extends "res://smoke/effects_gallery_synth.gd".CombatWorld:
	var lane_y := 0.0

	func interpolated_position(index: int) -> Vector3:
		return Vector3(gap * index, lane_y, 0.0)


## `--name=value` among the gallery's options, or "" (the measuring layouts below).
static func _arg(name: String) -> String:
	for a in OS.get_cmdline_user_args():
		if a.begins_with("--%s=" % name):
			return a.substr(name.length() + 3)
	return ""


## The resrefs of `--models=a,b,c` (sabers) or `--bolts=a,b,c`, empty when it is not given.
static func _models(option := "models") -> Array:
	var text := _arg(option)
	return Array(text.split(",")) if text != "" else []


## Put back what a station changed outside the stage (called before the stage is cleared).
func cleanup() -> void:
	if not _saber.is_empty():
		FX_SABER.detach(_saber)
		_saber = {}
	for rec in _sabers:
		FX_SABER.detach(rec)
	_sabers.clear()
	if _camera != null and is_instance_valid(_camera):
		_camera.projection = Camera3D.PROJECTION_PERSPECTIVE
	_camera = null


func build(g: Node, id: String) -> Dictionary:
	match id:
		"bolt", "muzzle", "hit", "scorch", "glance":
			return _combat(g, id)
		"saber":
			return _saber_station(g)
		"grenade", "force_burst", "force_aura", "force_spiral":
			return _script_effect(g, id)
	return {}


# ---- combat_fx.gd ----

static func _attack(start: int, hit_tick: int, hit: bool, extra := {}) -> Array:
	var attacker := {"index": 0, "generation": 0}
	var target := {"index": 1, "generation": 0}
	var shot := {"tick": start, "action": start, "attacker": attacker, "target": target, "round": 1,
		"hit": hit, "threat": false, "critical": false, "weapon": "Unarmed",
		"hit_tick": hit_tick, "round_end": start + 180, "shots": [start], "roll_shot": 0}
	var visual := {"tick": start, "action": start, "attacker": attacker, "target": target, "round": 1,
		"attacker_wield": 5, "defender_wield": 2, "attack_clip": "b5a1", "attack_ticks": 40,
		"hit_tick": hit_tick, "reaction": null, "paired": false}
	visual.merge(extra, true)
	return [{"AttackResolved": shot}, {"CombatRoundVisual": visual}]


func _combat(g: Node, id: String) -> Dictionary:
	if id == "bolt" and _arg("measure") != "" and not _models("bolts").is_empty():
		return _bolt_measure(g, _models("bolts"))
	var world := SYNTH.CombatWorld.new()
	world.gap = GAP
	var source := "synthetic"
	var note := "stub fighters, the game's combat effects"
	var cand: Dictionary = g.candidate(id) if id == "bolt" or id == "muzzle" else {}
	if not cand.is_empty():
		var probe: Node3D = g.model(str(cand.resref), true)
		if probe != null:
			probe.free()
			source = "real"
			note = "%s  (%s)" % [cand.resref, cand.note]
			if id == "bolt":
				world.projectile = str(cand.resref)
			else:
				world.flash = str(cand.resref)
	g.stage.add_child(world)
	var module := SYNTH.CombatModule.new()
	module.loader = func(resref: String) -> Node3D: return g.model(resref, true)
	g.stage.add_child(module)
	module.add_entity(0, GAP)
	module.add_entity(1, GAP)
	var fx: Node = COMBAT_FX.new()
	g.stage.add_child(fx)
	fx.set_process(false)
	fx.setup(world, module)
	var moments := [12, 26, 40]
	var hit_tick := int(START) + 34
	match id:
		"bolt":
			fx.tick_frame(int(START) + 1, 0.0, false)
			fx.ingest(_attack(int(START), hit_tick, true))
			# Side-on at the distance of play, the bolt flying across the frame; dark behind so its colour reads.
			g.shade_backdrop(Color(0.12, 0.12, 0.14), Color(0.06, 0.06, 0.08))
			g.aim(Vector3(GAP * 0.5, 1.3, 0.0), 5.2, 4.0, 5.0)
			moments = [14, 22, 30]
		"muzzle":
			fx.tick_frame(int(START) + 1, 0.0, false)
			fx.ingest(_attack(int(START), hit_tick, true))
			g.aim(Vector3(0.4, 1.3, 0.0), 2.4, 70.0, 6.0)
			moments = [2, 4, 9]
		"hit":
			fx.tick_frame(int(START) + 1, 0.0, false)
			fx.ingest(_attack(int(START), hit_tick, true))
			g.aim(Vector3(GAP, 1.3, 0.0), 3.4, 55.0, 8.0)
			moments = [35, 40, 52]
		"glance":
			fx.tick_frame(int(START) + 1, 0.0, false)
			fx.ingest(_attack(int(START), hit_tick, false, {"reaction": {"kind": "Parry"}}))
			g.aim(Vector3(GAP, 1.3, 0.0), 3.4, 55.0, 8.0)
			moments = [35, 42, 56]
		"scorch":
			_wall(g, module)
			fx.tick_frame(int(START) + 1, 0.0, false)
			fx.ingest(_attack(int(START), hit_tick, false))
			g.aim(Vector3(12.6, 1.8, 0.0), 6.0, -60.0, 10.0)
			moments = [34, 50, 100]
	var clock := {"t": START}
	var step := func(dt: float, _frame: int) -> void:
		clock.t += 60.0 * dt
		var t: float = clock.t
		fx.tick_frame(int(floor(t)) + 1, t - floor(t), false)
	return {"source": source, "note": note, "step": step, "moments": moments, "repeat": 3.5}


# A wall behind the target that the missed bolt hits: a mesh and a collider on the room layer.
func _wall(g: Node, parent: Node3D) -> void:
	var mesh := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(0.5, 6.0, 20.0)
	box.material = g.call("_flat", Color(0.82, 0.82, 0.8))
	mesh.mesh = box
	var body := StaticBody3D.new()
	body.collision_layer = ROOM_LAYER
	var shape := CollisionShape3D.new()
	var bs := BoxShape3D.new()
	bs.size = box.size
	shape.shape = bs
	body.add_child(shape)
	body.add_child(mesh)
	parent.add_child(body)
	body.global_position = Vector3(13.0, 3.0, 0.0)


# ---- the saber ----

func _saber_station(g: Node) -> Dictionary:
	if _arg("measure") != "" and not _models().is_empty():
		return _saber_measure(g, _models(), float(_arg("measure")))
	var source := "synthetic"
	var note := "a box blade with a generated texture"
	var weapon: Node3D = null
	var cand: Dictionary = g.candidate("saber")
	if not cand.is_empty():
		weapon = g.model(str(cand.resref), false, false)
		if weapon != null:
			source = "real"
			note = "%s  (%s)" % [cand.resref, cand.note]
	if weapon == null:
		var helper: Node = COMBAT_SMOKE.new()
		weapon = helper._saber_weapon()
		helper.free()
	var pivot := Node3D.new()
	pivot.position = Vector3(0.0, 1.3, 0.0)
	g.stage.add_child(pivot)
	var holder := Node3D.new()
	# The blade runs from the hilt along -Z; turn it to point up.
	holder.rotation_degrees = Vector3(90.0, 0.0, 0.0)
	holder.add_child(weapon)
	pivot.add_child(holder)
	_saber = FX_SABER.attach(weapon)
	if _saber.is_empty():
		note += "  | no saber node found in this model"
	g.aim(Vector3(0.0, 1.5, 0.0), 3.2, 25.0, 8.0)
	var rec := _saber
	var step := func(dt: float, frame: int) -> void:
		var t := float(frame) / 60.0
		pivot.rotation = Vector3(0.0, sin(t * 2.4) * 1.1, sin(t * 1.7) * 0.5)
		if not rec.is_empty():
			FX_SABER.update(rec, true, dt, false)
	return {"source": source, "note": note, "step": step, "moments": [30, 60, 100]}


# ---- visual_fx.gd: grenade, Force and buff classes ----

func _script_effect(g: Node, id: String) -> Dictionary:
	var source := "synthetic"
	var note := "built in code"
	var scene := Callable()
	var cand: Dictionary = g.candidate(id)
	if not cand.is_empty():
		var probe: Node3D = g.model(str(cand.resref), true)
		if probe != null:
			probe.free()
			source = "real"
			note = "%s  (%s)" % [cand.resref, cand.note]
			scene = func() -> Node3D: return g.model(str(cand.resref), true)
	if not scene.is_valid():
		scene = _synthetic_scene(id)
	var world := EX_SMOKE.StubWorld.new()
	world.models = {1: "gallery"}
	var module := EX_SMOKE.StubModule.new()
	module.scenes = {"gallery": scene}
	var vfx: Node = VISUAL_FX.new()
	g.stage.add_child(vfx)
	vfx.set_process(false)
	vfx.setup(world, module)
	var ticks := 0 if id == "grenade" or id == "force_burst" else 300
	vfx.ingest([{"Presentation": {"change": {"VisualEffectAtLocation": {
		"effect": 1, "position": {"x_mm": 0, "y_mm": 0, "z_mm": 0}, "ticks": ticks, "permanent": false}}}}])
	# Something to stand beside, for scale.
	var mannequin := MeshInstance3D.new()
	var capsule := CapsuleMesh.new()
	capsule.radius = 0.28
	capsule.height = 1.8
	capsule.material = g.call("_flat", Color(0.45, 0.5, 0.6))
	mannequin.mesh = capsule
	# The game attaches a Force or buff effect to the body: stand the figure in the effect (the
	# grenade stays beside it, for scale).
	mannequin.position = Vector3(1.6, 0.9, 0.0) if id == "grenade" else Vector3(0.0, 0.9, 0.0)
	g.stage.add_child(mannequin)
	if id == "grenade":
		g.aim(Vector3(0.0, 1.0, 0.0), 8.0, 25.0, 20.0)
	else:
		g.aim(Vector3(0.0, 1.0, 0.0), 4.2, 25.0, 14.0)
	var step := func(dt: float, _frame: int) -> void:
		vfx.step(dt)
	var moments := [20, 45, 90] if id == "grenade" else [15, 40, 90]
	return {"source": source, "note": note, "step": step, "moments": moments, "repeat": 6.0 if id == "grenade" else 5.0}


func _synthetic_scene(id: String) -> Callable:
	match id:
		"grenade":
			return EX_SMOKE.grenade_like
		"force_burst":
			return EX_SMOKE.flash_like
		"force_aura":
			return func() -> Node3D:
				var m := Node3D.new()
				COMBAT_SMOKE._fountain(m, "glow", "lighten", 1.2, [0.3, 0.8, 1.0], 0.1, 20.0)
				return m
	return func() -> Node3D:
		var m := Node3D.new()
		COMBAT_SMOKE._fountain(m, "stream", "lighten", 0.8, [0.9, 0.3, 1.0], 3.0, 10.0)
		return m


# ---- measuring layouts (`--measure=<n>` with `--models=a,b,c` sabers, `--bolts=a,b,c` bolts; for numbers, not for looking) ----
# An orthographic camera, so a pixel is the same number of metres everywhere and at every tier, and
# every model of the list at once: `--measure=<yaw degrees>` for the sabers, any value for the bolts.

const MEASURE_HEIGHT := 1.9        # metres the orthographic view covers, top to bottom (the sabers)
const SABER_PITCH := 0.46          # metres between two blades
const LANE := 0.26                 # metres between two bolts' lanes
const BOLT_VIEW := 1.7


func _ortho(g: Node, target: Vector3, size: float) -> void:
	g.aim(target, 6.0, 0.0, 0.0)
	_camera = g.camera
	_camera.projection = Camera3D.PROJECTION_ORTHOGONAL
	_camera.size = size


func _saber_measure(g: Node, models: Array, yaw: float) -> Dictionary:
	g.shade_backdrop(Color(0.02, 0.02, 0.03), Color(0.01, 0.01, 0.015))
	var n := models.size()
	for i in n:
		var weapon: Node3D = g.model(str(models[i]), false, false)
		if weapon == null:
			continue
		var pivot := Node3D.new()
		pivot.position = Vector3((float(i) - float(n - 1) * 0.5) * SABER_PITCH, 0.15, 0.0)
		pivot.rotation_degrees = Vector3(0.0, yaw, 0.0)
		g.stage.add_child(pivot)
		var holder := Node3D.new()
		holder.rotation_degrees = Vector3.ZERO   # a converted blade runs along +Y
		holder.add_child(weapon)
		pivot.add_child(holder)
		_sabers.append(FX_SABER.attach(weapon))
	_ortho(g, Vector3(0.0, 0.75, 0.0), MEASURE_HEIGHT)
	var recs := _sabers
	var step := func(dt: float, _frame: int) -> void:
		for rec in recs:
			if not rec.is_empty():
				FX_SABER.update(rec, true, dt, false)
	return {"source": "real", "note": "measuring layout: %s, yaw %.0f" % [",".join(PackedStringArray(models)), yaw], "step": step, "moments": [30]}


func _bolt_measure(g: Node, models: Array) -> Dictionary:
	g.shade_backdrop(Color(0.02, 0.02, 0.03), Color(0.01, 0.01, 0.015))
	var fxs: Array = []
	for i in models.size():
		var world := LaneWorld.new()
		world.gap = GAP
		world.lane_y = float(i) * LANE
		world.projectile = str(models[i])
		g.stage.add_child(world)
		var module := SYNTH.CombatModule.new()
		module.loader = func(resref: String) -> Node3D: return g.model(resref, true)
		g.stage.add_child(module)
		module.add_entity(0, GAP)
		module.add_entity(1, GAP)
		for k in 2:
			(module.nodes[k] as Node3D).global_position.y = world.lane_y
		var fx: Node = COMBAT_FX.new()
		g.stage.add_child(fx)
		fx.set_process(false)
		fx.setup(world, module)
		fx.tick_frame(int(START) + 1, 0.0, false)
		fx.ingest(_attack(int(START), int(START) + 34, true))
		fxs.append(fx)
	var top := float(models.size() - 1) * LANE
	_ortho(g, Vector3(GAP * 0.62, 1.3 + top * 0.5, 0.0), BOLT_VIEW)
	var clock := {"t": START}
	var step := func(dt: float, _frame: int) -> void:
		clock.t += 60.0 * dt
		var t: float = clock.t
		for fx in fxs:
			fx.tick_frame(int(floor(t)) + 1, t - floor(t), false)
	return {"source": "real", "note": "measuring layout: %s" % ",".join(PackedStringArray(models)), "step": step, "moments": [22], "repeat": 3.5}
