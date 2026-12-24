# SPDX-License-Identifier: GPL-3.0-or-later
#
# The particle and sprite stations of the effects gallery (smoke/effects_gallery.gd): smoke,
# steam, cloud, fire, sparks, glow sprites, cut-out cards, lightning and chunks. The real source
# is a converted model whose emitters the particle classifier (scripts/fx_particles.gd `classify`)
# puts in the station's class, picked by smoke/effects_gallery_pick.gd; the synthetic one is an
# emitter model built in code (smoke/effects_gallery_synth.gd). Both go through scripts/emitters.gd
# `apply`, as module.gd does, so the tier switch reaches them the same way.
extends RefCounted

const ROOM_LOOPS := preload("res://scripts/room_loops.gd")
const PICK := preload("res://smoke/effects_gallery_pick.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const DETONATION := preload("res://scripts/detonation.gd")
const FX := preload("res://scripts/fx_particles.gd")
const SMOKE_MAPS := preload("res://scripts/fx_smoke_maps.gd")
const SETTINGS_GFX := preload("res://scripts/settings_graphics.gd")
## An emitter whose particles fly further than this is framed as if they stopped here.
const REACH_CAP := 25.0


## {"source", "note", "step"} for the station `id`.
func build(g: Node, id: String) -> Dictionary:
	# "smoke_six" shows the smoke station's emitter twice, today's look on the left and the six-way lit baked smoke on the right.
	# "haze" shows a fill emitter twice, puffs only on the left and a haze body with fewer puffs on the right; its real source
	# is the cloud's (stationary smoke keeps the original and has no haze body), its synthetic one is its own.
	var base_id := "smoke" if id == "smoke_six" else ("cloud" if id == "haze" else id)
	var made := _source(g, base_id, id)
	var node: Node3D = made.get("node")
	var source: String = made.get("source", "synthetic")
	var note: String = made.get("note", "built in code")
	if node == null:
		return {}
	g.stage.add_child(node)
	var twin: Node3D = null
	if id == "smoke_six" or id == "haze":
		twin = _source(g, base_id, id).get("node")
		if twin == null:
			return {}
		g.stage.add_child(twin)
	if id == "chunks" or id == "cards":
		note += _play_clips(node)
	var reach := _reach(g, node)
	var box: AABB = reach.box
	var floor_y: float = reach.floor_y
	# A room round the emitter hides it from a camera that looks at the emitter: show the effect on its own.
	var mesh_box: AABB = g.box_of(node)
	if maxf(mesh_box.size.x, maxf(mesh_box.size.y, mesh_box.size.z)) > 8.0:
		for each in [node, twin]:
			if each == null:
				continue
			for found in each.find_children("*", "MeshInstance3D", true, false):
				# Not `visible`: emitters are children of mesh nodes, and a hidden parent hides them.
				(found as MeshInstance3D).transparency = 1.0
		note += "  | the model's own room is hidden"
	if id == "cards":
		# A flock or a field is spread over hundreds of metres: frame its densest cluster.
		var cluster := _cluster(node, 30.0)
		if cluster.size != Vector3.ZERO:
			box = cluster
			floor_y = box.position.y - 2.0
	if id in ["smoke", "smoke_six", "smoke_still", "haze", "steam", "cloud", "fire"] and maxf(box.size.x, maxf(box.size.y, box.size.z)) > 14.0:
		# Emitters scattered over a hall: frame the nearest group, with room for what they throw up.
		var group := _cluster(node, 8.0, "fountain")
		if group.size != Vector3.ZERO:
			box = group.grow(2.0)
			box.size.y = maxf(box.size.y, 6.0)
			floor_y = group.position.y - 1.0
	if twin != null:
		# Side by side, a little over the width of the smoke apart; the box is both.
		var apart := maxf(box.size.x, 2.5)
		if id == "haze":
			apart = maxf(1.3 * box.size.x, 7.0)   # a body is wider than the rectangle it comes from
		node.position.x -= 0.5 * apart
		twin.position.x += 0.5 * apart
		if id == "haze":
			FX.allow_haze(node, false)
			FX.allow_haze(twin, true)
		else:
			FX.allow_sixway(node, false)
			FX.allow_sixway(twin, true)
		# Their first particles were made where the emitters stood before they moved: start them over.
		for each in [node, twin]:
			for found in each.find_children("*", "GPUParticles3D", true, false):
				(found as GPUParticles3D).restart()
		box = box.merge(AABB(box.position + Vector3(apart, 0.0, 0.0), box.size))
		box.position.x -= 0.5 * apart
		if id == "haze":
			note += "  | LEFT: puffs only; RIGHT: a haze body (box fog volume) and %d percent of the puffs (tiers 3 and 4, Forward+; the area has no fog of its own)" % roundi(100.0 * SETTINGS_GFX.haze_puffs(g.tier))
			if g.tier < 3:
				note += "  | tier %d: below tier 3 both sides draw puffs only" % g.tier
			elif not FX.haze_supported():
				note += "  | NOT FORWARD+: both sides draw puffs only"
		else:
			note += "  | LEFT: today's smoke (the content's texture); RIGHT: the baked six-way lit smoke (tiers 3 and 4)"
			var stats := SMOKE_MAPS.stats()
			if not SMOKE_MAPS.available():
				note += "  | NO fx-smoke SET (%s): both sides draw today's smoke; run `cotoroid-cli assets smoke-bake`" % str(stats.get("reason", "?"))
			elif g.tier < 3:
				note += "  | tier %d: below tier 3 both sides draw today's smoke" % g.tier
			else:
				note += "  | fx-smoke set: %d variants" % int(stats.get("variants", 0))
	g.place_backdrop(floor_y, box.get_center(), box.size.length() / 12.0)
	# Dark behind, so pale smoke and steam read, and glows show against it.
	var fill := 0.45
	g.shade_backdrop(Color(0.2, 0.2, 0.22), Color(0.1, 0.1, 0.12))
	if id == "sparks":
		# Bright streaks read against something near black.
		g.shade_backdrop(Color(0.03, 0.03, 0.035), Color(0.02, 0.02, 0.025))
		fill = 0.4
	elif id == "cards":
		# The cards are dark silhouettes (birds): a pale backdrop.
		g.shade_backdrop(Color(0.7, 0.72, 0.75), Color(0.82, 0.86, 0.92))
		fill = 0.55
	elif id == "chunks":
		# Slabs fall from above and rubble spreads: the whole of it.
		fill = 1.1
	elif id == "burst":
		# The bursts are small (a bike or a crate, a few metres): stand close.
		fill = 0.4
	elif id == "lightning":
		# Lightning is thin and its glow wide: stand close.
		fill = 0.4
	g.frame_box(box, 25.0, 12.0, fill)
	if id == "burst":
		# Close on the middle of the emitters: what the bursts throw is a few metres across.
		var spots := EMITTERS.explosion_nodes(node)
		if not spots.is_empty():
			var middle := Vector3.ZERO
			for spot in spots:
				middle += (spot as Node3D).global_position
			g.aim(middle / float(spots.size()) + Vector3(0.0, 0.7, 0.0), 7.0, 25.0, 12.0)
	if id == "smoke_still":
		note += "  | the original quads at every tier, soft-edged from tier 1: puffs that stand, turn and fade, each playing the content's flipbook"
		g.set_area({"fog_on": true, "fog_near": 5.0, "fog_far": 400.0, "fog_color": Color(0.35, 0.37, 0.42)})
	# What the gallery's check hides to see what the effect draws: the particles, fog volumes and
	# sprites of the model, not the model (a door with a steam vent is not the steam).
	var probe := func() -> Array:
		var out: Array = []
		var roots: Array = [node] if twin == null else [node, twin]
		for found in roots.reduce(func(all: Array, root: Node) -> Array: return all + root.find_children("*", "Node3D", true, false), []):
			if found is CPUParticles3D or found is GPUParticles3D or found is FogVolume or found is MultiMeshInstance3D or found is OmniLight3D:
				out.append(found)
		return out
	var result := {"source": source, "note": note, "moments": [40, 100], "probe": probe}
	if id == "burst":
		var driver := _burst_driver(node)
		result["note"] = note + driver.note
		result["step"] = driver.step
		# The burst is over before the camera could settle: the frames after the last event.
		result["moments"] = [45, 110]
	return result


# The source of a station's emitter: {"node", "source", "note"}: the picked real model, else the synthetic one built in code.
func _source(g: Node, id: String, synth_id := "") -> Dictionary:
	var cand: Dictionary = g.candidate(id)
	var node: Node3D = null
	var source := "synthetic"
	var note := "built in code"
	if not cand.is_empty():
		node = g.model(str(cand.resref))
		if node != null:
			source = "real"
			note = "%s  (%s)" % [cand.resref, cand.note]
			var kind: String = PICK.model_type(str(cand.resref))
			if kind != "":
				note += "
The model is " + kind
	if node == null:
		node = g.synth.emitter_model(synth_id if synth_id != "" else id)
	return {"node": node, "source": source, "note": note}


# Plays the longest clip of each animation player of `node`, looped, since some debris (a rockfall) is
# thrown only while a clip keys its emitters on. Returns a note.
func _play_clips(node: Node3D) -> String:
	var played := ""
	for found in node.find_children("*", "AnimationPlayer", true, false):
		var player := found as AnimationPlayer
		var best := ""
		for clip in player.get_animation_list():
			if best == "" or player.get_animation(clip).length > player.get_animation(best).length:
				best = clip
		if best != "":
			player.get_animation(best).loop_mode = Animation.LOOP_LINEAR
			player.play(best)
			player.speed_scale = ROOM_LOOPS.flock_rate(player, best)
			played = "  | clip \"%s\" plays, %d clips" % [best, player.get_animation_list().size()]
	return played

# The box round the densest group of single-sprite emitters (a flock or a field of cards): the
# emitter with the most others within `radius` metres, and those that are. Empty when there are none.
func _cluster(node: Node3D, radius: float, update := "single") -> AABB:
	var points: Array = []
	for e in node.find_children("*", "Node3D", true, false):
		var extras: Variant = e.get_meta("extras", null) if e.has_meta("extras") else null
		var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
		if kotor is Dictionary and kotor.get("emitter") is Dictionary and (update == "" or str(kotor.emitter.get("update", "")) == update):
			points.append((e as Node3D).global_position)
	if points.is_empty():
		return AABB()
	var best := 0
	var best_n := -1
	for i in points.size():
		var n := 0
		for q in points:
			if (q as Vector3).distance_to(points[i]) <= radius:
				n += 1
		if n > best_n:
			best_n = n
			best = i
	var box := AABB(points[best], Vector3.ZERO)
	for q in points:
		if (q as Vector3).distance_to(points[best]) <= radius:
			box = box.expand(q)
	return box.grow(4.0)

# The box the emitters' particles fill, where they really are (the origins of their nodes, the way
# they fly, how far in their life, the cone and the size), and the height of the floor under them.
# A model with a small mesh of its own (a placeable) is part of the box; a room is not: the
# camera looks at the emitter, not at the room.
func _reach(g: Node, node: Node3D) -> Dictionary:
	var box := AABB()
	var first := true
	var floor_y := INF
	for e in node.find_children("*", "Node3D", true, false):
		var extras: Variant = e.get_meta("extras", null) if e.has_meta("extras") else null
		var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
		if not (kotor is Dictionary) or str(kotor.get("type", "")) != "emitter" or not (kotor.get("emitter") is Dictionary):
			continue
		var c: Dictionary = kotor.get("static_controllers", {}) if kotor.get("static_controllers") is Dictionary else {}
		var at: Vector3 = (e as Node3D).global_position
		var b: AABB = PICK.emitter_reach(kotor.emitter, c, at, (e as Node3D).global_basis.y.normalized(), REACH_CAP)
		box = b if first else box.merge(b)
		first = false
		floor_y = minf(floor_y, at.y)
	if first:
		box = AABB(Vector3(-0.5, 0.0, -0.5), Vector3(1.0, 1.5, 1.0))
		floor_y = 0.0
	var mesh: AABB = g.box_of(node)
	if mesh.size != Vector3.ZERO and maxf(mesh.size.x, maxf(mesh.size.y, mesh.size.z)) <= 8.0:
		box = box.merge(mesh)
		floor_y = minf(floor_y, mesh.position.y)
	# Particles of a tall plume rise from the floor: the box never reaches below it.
	var span := maxf(box.size.x, maxf(box.size.y, box.size.z))
	if box.size.y < 0.3 * span:
		box.size.y = 0.3 * span
	return {"box": box, "floor_y": floor_y}


# Fires the explosion emitters of `node` every four seconds, the way the game does: through the
# clip that carries `detonate` events when the model has one (scripts/detonation.gd watches the
# player, and a new play of the clip is a new cue), else all at once. Returns {"step", "note"}.
func _burst_driver(node: Node3D) -> Dictionary:
	var nodes := EMITTERS.explosion_nodes(node)
	var table: Dictionary = node.get_meta(EMITTERS.DETONATE_META, {}) if node.has_meta(EMITTERS.DETONATE_META) else {}
	var player: AnimationPlayer = null
	var clip := ""
	for found in node.find_children("*", "AnimationPlayer", true, false):
		var candidate := found as AnimationPlayer
		for name in table:
			if candidate.has_animation(name) and (clip == "" or (table[name] as PackedFloat32Array).size() > (table[clip] as PackedFloat32Array).size()):
				player = candidate
				clip = name
	var watcher: RefCounted = DETONATION.new()
	# As in the game, the clock of the cue: `die` is shorter than a frame or two, and its event can lie past the glTF clip's end.
	var cue := {"serial": 0, "elapsed": 0.0}
	var note := "  | %d explosion emitters" % nodes.size()
	if player != null:
		note += ", clip \"%s\" with %d detonate events fires them (as an entity's cue does)" % [clip, (table[clip] as PackedFloat32Array).size()]
	else:
		note += ", no clip with a detonate event: all fire at once"
	var step := func(dt: float, frame: int) -> void:
		var phase := frame % 240
		if phase == 10:
			if player != null:
				cue["serial"] = int(cue["serial"]) + 1
				cue["elapsed"] = 0.0
				player.play(clip)
				player.seek(0.0, true)
			else:
				EMITTERS.detonate(node)
		if player != null and is_instance_valid(player):
			cue["elapsed"] = float(cue["elapsed"]) + dt
			watcher.step_player(0, player, dt, false, float(cue["elapsed"]), int(cue["serial"]))
	return {"step": step, "note": note}
