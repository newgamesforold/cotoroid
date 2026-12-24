# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the explosion emitters (scripts/fx_burst.gd, the detonate section of
# scripts/emitters.gd, scripts/detonation.gd): synthetic model scenes (emitter nodes with their
# parameters in `extras.kotor`, as the converter writes them), a texture and a one-box chunk model
# written to user://, no game content. Checks:
#   - `apply` draws an `explosion` sprite emitter as an idle one-shot burst "Burst" (the birth
#     rate is the particle count, all at once, none before the event), no "Particles" fountain,
#     and gives the sprite classes a modern view "BurstGpu"; a chunk emitter gets the chunk
#     model as the particle mesh, and its modern chunk particles; emitters with no texture, no
#     chunk file or no life are counted as skipped
#   - the tier picks the view (0 and 1 the CPU one, 2 and up the GPU one, tier 2 thins it), and
#     tier 1 gives the CPU quads a soft edge
#   - `detonate` fires one burst by the ordinal of the event among the model's explosion
#     emitters, wraps round, and all of them for a negative ordinal; it fires the view of the
#     current tier
#   - `read_detonations` reads the events of the document JSON in stored order
#   - `fx_attach` lets a chunk burst go and leaves the others
#   - detonation.gd delivers the events of a playing clip once, in order, on small steps, not on
#     a seek, a clip change or a held clock
# Prints FX_BURST_SMOKE_OK.
extends Node

const EMITTERS := preload("res://scripts/emitters.gd")
const BURST := preload("res://scripts/fx_burst.gd")
const BLAST := preload("res://scripts/fx_blast.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const DETONATION := preload("res://scripts/detonation.gd")
const DIR := "user://fx_burst_smoke"

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_burst_smoke FAIL: %s" % what)


func _write_texture(file: String) -> void:
	var image := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	image.fill(Color(1.0, 0.6, 0.3, 1.0))
	_check(image.save_png(DIR + "/" + file) == OK, "wrote " + file)


func _write_chunk(file: String) -> void:
	var root := Node3D.new()
	var mi := MeshInstance3D.new()
	mi.name = "Box"
	mi.mesh = BoxMesh.new()
	root.add_child(mi)
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	_check(doc.append_from_scene(root, state) == OK, "exported the chunk model")
	_check(doc.write_to_filesystem(state, ProjectSettings.globalize_path(DIR + "/" + file)) == OK, "wrote " + file)
	root.free()


func _emitter(node_name: String, c: Dictionary, chunk := "", uri := "fx.png", blend := "lighten", render := "normal") -> Node3D:
	var n := Node3D.new()
	n.name = node_name
	n.set_meta("extras", {"kotor": {
		"type": "emitter",
		"emitter": {"update": "explosion", "render": render, "blend": blend, "chunk": chunk,
			"texture_uri": uri, "x_grid": 1, "y_grid": 1},
		"static_controllers": c,
	}})
	return n


func _controllers(extra := {}) -> Dictionary:
	var c := {
		"birthrate": [10.0], "lifeexp": [1.5], "xsize": [100.0], "ysize": [100.0], "spread": [3.0],
		"velocity": [4.0], "randvel": [1.0], "mass": [0.5],
		"sizestart": [0.3], "sizemid": [0.3], "sizeend": [0.3],
		"alphastart": [1.0], "alphamid": [1.0], "alphaend": [0.0],
		"colorstart": [1.0, 0.7, 0.3], "colormid": [1.0, 0.5, 0.2], "colorend": [0.3, 0.2, 0.2],
	}
	c.merge(extra, true)
	return c


func _model(children: Array) -> Node3D:
	var root := Node3D.new()
	root.name = "Model"
	for child in children:
		root.add_child(child)
	return root


func _run() -> void:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR))
	_write_texture("fx.png")
	_write_chunk("rubble.glb")
	var glb := ProjectSettings.globalize_path(DIR + "/model.glb")
	MODERN_FX.tier = MODERN_FX.OFF

	# ---- apply ----
	var root := _model([
		_emitter("spark", _controllers(), "", "fx.png", "lighten"),
		_emitter("rocks", _controllers({"birthrate": [6.0]}), "Rubble"),
		_emitter("nofile", _controllers(), "Missing"),
		_emitter("notex", _controllers(), "", ""),
		_emitter("nolife", _controllers({"lifeexp": [0.0]})),
	])
	add_child(root)
	var stats: Dictionary = EMITTERS.apply(root, glb, true)
	_check(int(stats.get("emitters", 0)) == 5 and int(stats.get("drawn", 0)) == 2 and int(stats.get("skipped", 0)) == 3,
		"two of five explosion emitters are drawn: %s" % [stats])
	_check(int(stats.get("bursts", 0)) == 2, "two bursts counted")
	var spark: Node = root.get_node("spark")
	var burst := spark.get_node_or_null("Burst") as CPUParticles3D
	_check(burst != null, "a sprite burst is a CPUParticles3D named Burst")
	_check(not spark.has_node("Particles"), "an explosion emitter is no fountain")
	if burst != null:
		_check(burst.one_shot and is_equal_approx(burst.explosiveness, 1.0), "one shot, all at once")
		_check(burst.amount == 10, "the birth rate is the particle count (%d)" % burst.amount)
		_check(is_equal_approx(burst.lifetime, 1.5), "the life is the emitter's")
		_check(not burst.emitting, "idle until the event")
		_check(burst.mesh is QuadMesh and (burst.mesh as QuadMesh).size.x > 0.0, "quads")
		_check(burst.visible, "tier 0 shows the original view")
	var gpu := spark.get_node_or_null("BurstGpu") as GPUParticles3D
	_check(gpu != null, "a spark-sized additive burst has a modern view")
	if gpu != null:
		_check(gpu.one_shot and is_equal_approx(gpu.explosiveness, 1.0) and not gpu.emitting, "the modern view is idle, one shot")
		_check(not gpu.visible, "tier 0 hides the modern view")
	var rocks: Node = root.get_node("rocks")
	var chunks := rocks.get_node_or_null("Burst") as CPUParticles3D
	_check(chunks != null and chunks.mesh != null and not (chunks.mesh is QuadMesh), "a chunk burst throws the chunk model")
	if chunks != null:
		_check(chunks.amount == 6 and chunks.one_shot and not chunks.emitting, "chunk count %d, one shot, idle" % chunks.amount)
		_check(chunks.gravity.y < 0.0 and chunks.initial_velocity_max >= chunks.initial_velocity_min, "gravity and a throw")
	var chunk_gpu := rocks.get_node_or_null("BurstGpu") as GPUParticles3D
	_check(chunk_gpu != null and chunk_gpu.one_shot and chunk_gpu.amount == 6 and not chunk_gpu.emitting, "chunk particles for the modern tiers")
	_check(not root.get_node("nofile").has_node("Burst"), "a missing chunk model draws nothing")
	_check(not root.get_node("notex").has_node("Burst") and not root.get_node("nolife").has_node("Burst"), "no texture and no life draw nothing")
	if burst == null or gpu == null or chunks == null or chunk_gpu == null:
		printerr("fx_burst_smoke FAIL: the bursts were not built, stopping")
		get_tree().quit(1)
		return

	# ---- tiers ----
	BURST.apply_tier(burst, 1)
	_check(burst.visible and not gpu.visible, "tier 1 keeps the original view")
	var material := (burst.mesh as QuadMesh).material as StandardMaterial3D
	_check(material != null and material.proximity_fade_enabled, "tier 1 softens the quads' edge")
	BURST.apply_tier(burst, 0)
	_check(not material.proximity_fade_enabled, "tier 0 does not")
	BURST.apply_tier(burst, 2)
	_check(not burst.visible and gpu.visible, "tier 2 shows the modern view")
	_check(is_equal_approx(gpu.amount_ratio, 0.7), "tier 2 thins the sprites")
	BURST.apply_tier(chunks, 2)
	_check(is_equal_approx(chunk_gpu.amount_ratio, 0.5), "tier 2 draws half the chunks")
	BURST.apply_tier(chunks, 3)
	_check(is_equal_approx(chunk_gpu.amount_ratio, 1.0) and chunk_gpu.visible and not chunks.visible, "tier 3 draws all of them")
	BURST.apply_tier(burst, 3)
	_check(is_equal_approx(gpu.amount_ratio, 1.0), "tier 3 draws every sprite")

	# ---- detonate ----
	MODERN_FX.tier = 0
	BURST.apply_tier(burst, 0)
	BURST.apply_tier(chunks, 0)
	_check(EMITTERS.explosion_nodes(root).size() == 5, "five explosion emitters in node order")
	_check(EMITTERS.detonate(root, 0) == 1 and burst.emitting and not chunks.emitting, "event 0 fires the first emitter's original view")
	_check(not gpu.emitting, "the modern view stays idle at tier 0")
	burst.emitting = false
	_check(EMITTERS.detonate(root, 1) == 1 and chunks.emitting and not burst.emitting, "event 1 fires the second")
	chunks.emitting = false
	_check(EMITTERS.detonate(root, 5) == 1 and burst.emitting, "events wrap round the five emitters")
	burst.emitting = false
	_check(EMITTERS.detonate(root, 2) == 0, "an emitter that drew nothing fires nothing")
	_check(EMITTERS.detonate(root) == 2 and burst.emitting and chunks.emitting, "a negative ordinal fires all")
	burst.emitting = false
	chunks.emitting = false
	MODERN_FX.tier = 3
	BURST.apply_tier(burst, 3)
	BURST.apply_tier(chunks, 3)
	_check(EMITTERS.detonate(root, 0) == 1 and gpu.emitting and not burst.emitting, "at tier 3 the modern view goes")
	gpu.emitting = false

	_run_blast(glb)

	# ---- fx_attach lets chunk bursts go ----
	MODERN_FX.tier = 0
	BURST.apply_tier(chunks, 0)
	root.set_meta(EMITTERS.FX_META, glb)
	var fx: Dictionary = EMITTERS.fx_attach(root, 1.0, 0.0)
	_check(int(fx.get("bursts", 0)) == 1 and chunks.emitting, "fx_attach fired the chunk burst: %s" % [fx])
	_check(not burst.emitting, "and left the sprite burst alone (its quad is drawn by fx_attach)")
	root.free()

	# ---- read_detonations ----
	var state := GLTFState.new()
	state.set_json({"animations": [
		{"name": "die", "extras": {"kotor": {"length": 2.0, "events": [[0.5, "snd_footstep"], [0.9, "Detonate"], [0.3, "detonate"]]}}},
		{"name": "walk", "extras": {"kotor": {"events": [[0.1, "snd_footstep"]]}}},
		{"name": "bad", "extras": {"kotor": {"events": "nope"}}},
		{"extras": {}},
	]})
	var table := EMITTERS.read_detonations(state)
	_check(table.keys() == ["die"], "only the clip with a detonate event: %s" % [table.keys()])
	var times: PackedFloat32Array = table.get("die", PackedFloat32Array())
	_check(times.size() == 2 and is_equal_approx(times[0], 0.9) and is_equal_approx(times[1], 0.3), "stored order, name case ignored")
	var none := GLTFState.new()
	none.set_json({"nodes": []})
	_check(EMITTERS.read_detonations(none).is_empty(), "no animations: no events")

	# ---- the watcher ----
	_run_watcher(glb)

	if _failures == 0:
		print("FX_BURST_SMOKE_OK")
	get_tree().quit(1 if _failures > 0 else 0)


# Tier 2 and up: the grenade's parts in place of the emitters' own views.
func _run_blast(glb: String) -> void:
	var cloud := {"sizestart": [2.0], "sizemid": [4.0], "sizeend": [6.0], "velocity": [0.0]}
	var dark := _controllers(cloud)
	dark["colorstart"] = [0.2, 0.2, 0.2]
	dark["birthrate"] = [10.0]
	_check(BLAST.kind_of({"chunk": "x"}, {}) == BLAST.CHUNK, "a chunk emitter")
	_check(BLAST.kind_of({"render": "motion_blur"}, _controllers()) == BLAST.SPARKS, "a motion-blurred emitter is sparks")
	_check(BLAST.kind_of({"blend": "lighten"}, _controllers(cloud)) == BLAST.FIRE, "a big additive one is fire")
	_check(BLAST.kind_of({"blend": "normal"}, _controllers(cloud).merged({"birthrate": [2.0]}, true)) == BLAST.FIRE, "so are a few bright sprites that stay")
	_check(BLAST.kind_of({"blend": "normal"}, dark) == BLAST.SMOKE, "a dark cloud is smoke")
	_check(BLAST.kind_of({"blend": "normal"}, _controllers()) == BLAST.KEEP, "a small sprite keeps its view")

	var hot := _model([_emitter("rocks", _controllers(), "Rubble"), _emitter("sparks", _controllers(), "", "fx.png", "lighten", "motion_blur"),
		_emitter("fire", _controllers(cloud)), _emitter("fire2", _controllers(cloud)), _emitter("smoke", dark, "", "fx.png", "normal")])
	add_child(hot)
	EMITTERS.apply(hot, glb, true)
	var info: Dictionary = BLAST.survey(hot)
	_check(bool(info["hot"]) and is_equal_approx(float(info["radius"]), 1.4), "hot, radius from the largest cloud: %s" % [info])
	var shard := hot.get_node("rocks/BurstGpu") as GPUParticles3D
	_check(shard != null and shard.draw_pass_1.surface_get_material(0) is ShaderMaterial, "a hot model throws the grenade's shards")
	var streak := hot.get_node("sparks/BurstGpu") as GPUParticles3D
	_check(streak != null and streak.draw_pass_1 is QuadMesh and (streak.process_material as ParticleProcessMaterial).particle_flag_align_y, "and its streaks")
	_check(not hot.has_node("fire/BurstGpu"), "a fire emitter has no sprite view")
	var fire_burst := hot.get_node("fire/Burst")
	MODERN_FX.tier = 3
	BURST.apply_tier(fire_burst, 3)
	_check(not (fire_burst as CPUParticles3D).visible, "tier 3 hides its sprites")
	var before := get_child_count()
	_check(EMITTERS.detonate(hot) > 0, "the model fires")
	_check(get_child_count() == before + 1, "three clouds at one place and time are one blast (%d)" % [get_child_count() - before])
	var blast := get_child(get_child_count() - 1)
	_check(blast.name == &"Blast" and blast.find_child("Fire", true, false) != null and blast.find_child("Flash", true, false) != null, "fire and flash")
	_check(blast.find_child("Sparks", true, false) == null and blast.find_child("Debris", true, false) == null, "the blast throws nothing of its own")
	BLAST.clock_held = true
	var age := float(blast.get_child(0).age)
	blast._process(1.0)
	_check(is_equal_approx(float(blast.get_child(0).age), age), "a held clock holds the blast")
	BLAST.clock_held = false
	blast._process(99.0)
	_check(blast.is_queued_for_deletion(), "it ends by itself")
	hot.free()

	var cold := _model([_emitter("rocks", _controllers(), "Rubble"), _emitter("dust", dark, "", "fx.png", "normal")])
	add_child(cold)
	EMITTERS.apply(cold, glb, true)
	_check(not bool(BLAST.survey(cold)["hot"]), "rocks and dust are cold")
	var rock := cold.get_node("rocks/BurstGpu") as GPUParticles3D
	_check(rock != null and not (rock.draw_pass_1.surface_get_material(0) is ShaderMaterial), "a cold model throws its chunk model")
	EMITTERS.detonate(cold)
	var dust_blast := get_child(get_child_count() - 1)
	_check(dust_blast.find_child("Fire", true, false) != null and dust_blast.find_child("Flash", true, false) == null, "its blast is dust with no flash")
	dust_blast.free()
	cold.free()
	MODERN_FX.tier = 0


func _run_watcher(glb: String) -> void:
	var holder := _model([_emitter("a", _controllers()), _emitter("b", _controllers({"birthrate": [4.0]}))])
	holder.set_meta(EMITTERS.DETONATE_META, {"die": PackedFloat32Array([0.3, 0.6])})
	add_child(holder)
	EMITTERS.apply(holder, glb, true)
	var player := AnimationPlayer.new()
	var die := Animation.new()
	die.length = 1.0
	var other := Animation.new()
	other.length = 1.0
	var lib := AnimationLibrary.new()
	lib.add_animation("die", die)
	lib.add_animation("idle", other)
	player.add_animation_library("", lib)
	holder.add_child(player)
	var a := holder.get_node("a/Burst") as CPUParticles3D
	var b := holder.get_node("b/Burst") as CPUParticles3D
	var watcher := DETONATION.new()
	player.play("idle")
	player.pause()
	watcher.step_player(1, player, 0.016, false)
	player.play("die")
	player.seek(0.0, true)
	watcher.step_player(1, player, 0.016, false)   # re-bases on the clip change
	_check(watcher.delivered == 0, "a clip change delivers nothing")
	var t := 0.0
	var step := 0.016
	var seen: Array = []
	while t < 0.75:
		t += step
		player.seek(t, true)
		watcher.step_player(1, player, step, false)
		if a.emitting and not seen.has("a"):
			seen.append("a")
			_check(t >= 0.3 - 0.001 and t < 0.3 + step + 0.001, "first event delivered as playback crosses 0.3 (t=%f)" % t)
		if b.emitting and not seen.has("b"):
			seen.append("b")
			_check(t >= 0.6 - 0.001 and t < 0.6 + step + 0.001, "second event delivered as playback crosses 0.6 (t=%f)" % t)
	_check(seen == ["a", "b"], "the events fired the emitters in order: %s" % [seen])
	_check(watcher.delivered == 2 and watcher.fired == 2, "each event once (%d, %d)" % [watcher.delivered, watcher.fired])
	# A seek is no playback.
	a.emitting = false
	player.seek(0.0, true)
	watcher.step_player(1, player, step, false)
	player.seek(0.7, true)
	watcher.step_player(1, player, step, false)
	_check(watcher.delivered == 2, "a seek delivers nothing")
	# A held clock delivers nothing.
	player.seek(0.0, true)
	watcher.step_player(1, player, step, true)
	player.seek(0.31, true)
	watcher.step_player(1, player, step, true)
	_check(watcher.delivered == 2, "a held clock delivers nothing")
	# A stopped clip keeps its assigned name but has no current animation, and reading its position is an
	# engine error each frame (11 ms a frame once, in a conversation with a droid): it delivers nothing and
	# reads nothing (the Rust test fails on the error line).
	player.play("idle")
	player.stop()
	for _k in 3:
		watcher.step_player(1, player, step, false)
	_check(watcher.delivered == 2, "a stopped clip delivers nothing")

	holder.free()

	# An event at the start of a clip fires when the clip begins; a cue's own clock reaches events
	# past the end of the glTF clip.
	var cue_holder := _model([_emitter("a", _controllers()), _emitter("b", _controllers({"birthrate": [4.0]}))])
	cue_holder.set_meta(EMITTERS.DETONATE_META, {"boom": PackedFloat32Array([0.0, 1.4])})
	add_child(cue_holder)
	EMITTERS.apply(cue_holder, glb, true)
	var cue_player := AnimationPlayer.new()
	var boom := Animation.new()
	boom.length = 1.0
	var cue_lib := AnimationLibrary.new()
	cue_lib.add_animation("boom", boom)
	cue_lib.add_animation("idle", other.duplicate())
	cue_player.add_animation_library("", cue_lib)
	cue_holder.add_child(cue_player)
	var ca := cue_holder.get_node("a/Burst") as CPUParticles3D
	var cb := cue_holder.get_node("b/Burst") as CPUParticles3D
	var cue_watcher := DETONATION.new()
	cue_player.play("idle")
	cue_player.pause()
	cue_watcher.step_player(2, cue_player, step, false)
	cue_player.play("boom")
	cue_player.seek(0.0, true)
	cue_watcher.step_player(2, cue_player, step, false, 0.0, 1)
	_check(ca.emitting and not cb.emitting, "an event at time 0 fires as the clip begins")
	t = 0.0
	while t < 1.5:
		t += step
		cue_player.seek(minf(t, 1.0), true)
		cue_watcher.step_player(2, cue_player, step, false, t, 1)
	_check(cb.emitting, "the cue's clock reaches an event after the glTF clip's end")
	_check(cue_watcher.delivered == 2, "both delivered once (%d)" % cue_watcher.delivered)
	cue_holder.free()
