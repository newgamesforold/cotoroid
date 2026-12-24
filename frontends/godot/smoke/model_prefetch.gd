# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the module load's two speed-ups: the models
# parsed on worker threads (scripts/model_prefetch.gd, creature_model.gd `parse` and `finish`)
# and the clips every copy shares (`copy_of`). Synthetic models only: glTF
# files written to user:// with a few nodes and clips (no game content). It checks:
#   - a prefetched model gives the same template as `load_template` of the same file: node count,
#     clip names and track counts, the document metadata, and is taken once (the next
#     `load_template` parses again); a file that does not load gives a null node, never an error
#   - the models prefetch hands over are exactly those asked for, and `drop_prefetched` frees
#     what nobody took and says how many
#   - every `copy_of` plays the template's clips, which carry their transition time and give a node a
#     clip keys only by position its rotation key; two copies play one clip with different loop
#     modes (scripts/clip_share.gd), and a copy made with its own clips shares none
#   - `clone_clip` equals `Animation.duplicate` on tracks, keys and settings
#   - a stunt library (`parse_stunt`, `stunt_library`, the worker prefetch with `stunt`) equals the one
#     the old `_extract_animation_library` made with `Animation.duplicate`, sets made ahead are used
#     up first, an actor's clips are its own, unresolved tracks are dropped
# Prints MODEL_PREFETCH_SMOKE_OK.
extends Node

const CLIP_SHARE := preload("res://scripts/clip_share.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const MODEL_PREFETCH := preload("res://scripts/model_prefetch.gd")
const EMITTERS := preload("res://scripts/emitters.gd")

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("model_prefetch_smoke FAIL: %s" % what)


# A glTF with nodes Root > A, B and `clips` clips, each moving A from 0 to (i, 1, 0) over i+1 s
# (the times and values are in a data URI). Clip i carries a transition time of i * 0.25.
func _gltf(clips: int) -> Dictionary:
	var buf := PackedByteArray()
	var views := []
	var accessors := []
	var animations := []
	for i in clips:
		var t := PackedFloat32Array([0.0, float(i + 1)])
		var v := PackedFloat32Array([0.0, 0.0, 0.0, float(i), 1.0, 0.0])
		views.append({"buffer": 0, "byteOffset": buf.size(), "byteLength": 8})
		buf.append_array(t.to_byte_array())
		views.append({"buffer": 0, "byteOffset": buf.size(), "byteLength": 24})
		buf.append_array(v.to_byte_array())
		accessors.append({"bufferView": views.size() - 2, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [float(i + 1)]})
		accessors.append({"bufferView": views.size() - 1, "componentType": 5126, "count": 2, "type": "VEC3"})
		animations.append({"name": "clip%02d" % i,
			"channels": [{"sampler": 0, "target": {"node": 1, "path": "translation"}}],
			"samplers": [{"input": accessors.size() - 2, "output": accessors.size() - 1, "interpolation": "LINEAR"}],
			"extras": {"kotor": {"transition": 0.25 * i, "length": float(i + 1)}}})
	return {
		"asset": {"version": "2.0"},
		"scene": 0, "scenes": [{"nodes": [0]}],
		"nodes": [{"name": "Root", "children": [1, 2]}, {"name": "A"}, {"name": "B", "translation": [0.0, 2.0, 0.0]}],
		"animations": animations,
		"buffers": [{"byteLength": buf.size(), "uri": "data:application/octet-stream;base64," + Marshalls.raw_to_base64(buf)}],
		"bufferViews": views,
		"accessors": accessors,
	}


func _write(name: String, clips: int) -> String:
	var path := "user://%s.gltf" % name
	var f := FileAccess.open(path, FileAccess.WRITE)
	f.store_string(JSON.stringify(_gltf(clips)))
	f.close()
	return ProjectSettings.globalize_path(path)


func _clips(root: Node) -> Dictionary:
	var out := {}
	var players := root.find_children("*", "AnimationPlayer", true, false)
	if players.is_empty():
		return out
	var lib: AnimationLibrary = players[0].get_animation_library("")
	for n in lib.get_animation_list():
		out[n] = lib.get_animation(n)
	return out


func _node_count(root: Node) -> int:
	return root.find_children("*", "", true, false).size() + 1


func _has_suffix(paths: Dictionary, suffix: String) -> bool:
	for k in paths:
		if String(k).ends_with(suffix):
			return true
	return false


func _run() -> void:
	var twelve := _write("prefetch_twelve", 12)
	var three := _write("prefetch_three", 3)
	var other := _write("prefetch_other", 5)
	var missing := ProjectSettings.globalize_path("user://prefetch_missing.gltf")

	# A prefetched model is the model `load_template` makes.
	var plain: Dictionary = CREATURE_MODEL.load_template(twelve, null, true, null)
	var node: Node3D = plain["node"]
	_check(node != null, "load_template makes a node")
	_check(plain["transitions"].size() == 12 and is_equal_approx(plain["transitions"]["clip04"], 1.0), "transitions read from the document (%s)" % [plain["transitions"]])
	_check(node.has_meta(EMITTERS.FX_META) and node.get_meta(EMITTERS.FX_META) == twelve, "the file is noted on the node")

	var prefetch = MODEL_PREFETCH.new()
	prefetch.start(PackedStringArray([twelve, three, missing]))
	prefetch.finish()
	_check(CREATURE_MODEL.prefetched.size() == 3, "all three results handed over (%d)" % CREATURE_MODEL.prefetched.size())
	var taken: Dictionary = CREATURE_MODEL.load_template(twelve, null, true, null)
	_check(not CREATURE_MODEL.prefetched.has(twelve), "a prefetched model is taken once")
	var pre: Node3D = taken["node"]
	_check(pre != null and _node_count(pre) == _node_count(node), "same node count")
	var a := _clips(node)
	var b := _clips(pre)
	_check(a.keys() == b.keys() and a.size() == 12, "same clip names (%d)" % b.size())
	for n in a:
		_check(a[n].get_track_count() == b[n].get_track_count() and is_equal_approx(a[n].length, b[n].length), "same clip %s" % n)
	_check(taken["transitions"] == plain["transitions"], "same transitions")
	_check(pre.has_meta(EMITTERS.FX_META) and pre.has_meta(EMITTERS.TRACKS_META), "metadata set on a prefetched model")
	var none: Dictionary = CREATURE_MODEL.load_template(missing, null, true, null)
	_check(none["node"] == null and none["transitions"] == {}, "a model that does not load gives a null node")
	_check(CREATURE_MODEL.prefetched.size() == 1, "the failed model's result was taken")
	var again: Dictionary = CREATURE_MODEL.load_template(twelve, null, true, null)
	_check(again["node"] != null and again["node"] != pre, "a model taken once is parsed again")
	CREATURE_MODEL.prefetched[other] = CREATURE_MODEL.parse(other)
	var dropped: int = CREATURE_MODEL.drop_prefetched()
	_check(dropped == 2 and CREATURE_MODEL.prefetched.is_empty(), "drop_prefetched frees what is left (%d)" % dropped)

	# copy_of: every copy plays the clips of the template, which `load_template` completed: each has its
	# transition time, and node A, keyed by position only in the file, has a rotation key too.
	var three_node: Node3D = CREATURE_MODEL.load_template(three, null, true, null)["node"]
	for template_pair in [[pre, 12], [three_node, 3]]:
		var tpl: Node3D = template_pair[0]
		var one := CREATURE_MODEL.copy_of(tpl)
		var two := CREATURE_MODEL.copy_of(tpl)
		var src := _clips(tpl)
		var c1 := _clips(one)
		_check(c1.size() == template_pair[1] and c1 == src and _clips(two) == src, "the copies share the template's clips (%d)" % c1.size())
		for k in template_pair[1]:
			var n := "clip%02d" % k
			var c: Animation = c1[n]
			_check(is_equal_approx(float(c.get_meta(CREATURE_MODEL.TRANSITION_META, -1.0)), 0.25 * k), "%s: transition time" % n)
			_check(is_equal_approx(c.length, k + 1.0) and c.loop_mode == Animation.LOOP_NONE, "%s: settings" % n)
			var paths := {}
			for t in c.get_track_count():
				paths["%s:%d" % [String(c.track_get_path(t)), c.track_get_type(t)]] = t
			_check(c.get_track_count() == 2 and paths.size() == 2 and _has_suffix(paths, "A:%d" % Animation.TYPE_ROTATION_3D), "%s: a rotation key added, no track twice" % n)
			for key in paths:
				if key.ends_with("A:%d" % Animation.TYPE_POSITION_3D):
					var at: int = paths[key]
					var last := c.track_get_key_count(at) - 1
					_check(last > 0 and absf(c.track_get_key_time(at, last) - (k + 1.0)) < 1.0e-5 and (c.track_get_key_value(at, last) as Vector3).is_equal_approx(Vector3(k, 1.0, 0.0)), "%s: keys kept" % n)
		_check_loop_modes(one, two, src)
		# A copy asked for its own clips (the mini-games change theirs) shares none.
		var own := CREATURE_MODEL.copy_of(tpl, true)
		var third := CREATURE_MODEL.copy_of(tpl, true)
		var mine := _clips(own)
		_check(mine.keys() == src.keys(), "an own copy has every clip")
		for n in src:
			var s: Animation = src[n]
			var c: Animation = mine[n]
			_check(c != s and c != _clips(third)[n], "%s: its own clip" % n)
			_check(c.get_track_count() == s.get_track_count() and c.loop_mode == s.loop_mode and is_equal_approx(c.length, s.length) and c.step == s.step and c.get_meta(CREATURE_MODEL.TRANSITION_META) == s.get_meta(CREATURE_MODEL.TRANSITION_META), "%s: equal to the template's" % n)
		var player: AnimationPlayer = own.find_children("*", "AnimationPlayer", true, false)[0]
		_check(CLIP_SHARE.for_looping(player, "clip01", true) == "clip01" and mine["clip01"].loop_mode == Animation.LOOP_LINEAR and src["clip01"].loop_mode == Animation.LOOP_NONE, "its loop mode is set on its own clip")
		for made in [one, two, own, third]:
			made.free()

	# clone_clip equals duplicate.
	var base: Animation = _clips(pre)["clip05"]
	var cl := CREATURE_MODEL.clone_clip(base)
	var du := base.duplicate() as Animation
	_check(cl.get_track_count() == du.get_track_count() and cl.length == du.length and cl.loop_mode == du.loop_mode, "clone_clip settings match duplicate")
	for t in du.get_track_count():
		_check(cl.track_get_path(t) == du.track_get_path(t) and cl.track_get_type(t) == du.track_get_type(t) and cl.track_get_key_count(t) == du.track_get_key_count(t) and cl.track_get_interpolation_type(t) == du.track_get_interpolation_type(t), "clone_clip track %d matches" % t)

	# Stunt variants (ADR-0033): `parse_stunt` + `stunt_library` make what the old
	# `_extract_animation_library` (Animation.duplicate, one parse a call) made.
	var target_tpl: Node3D = CREATURE_MODEL.load_template(twelve, null, true, null)["node"]
	var target_player: AnimationPlayer = target_tpl.find_children("*", "AnimationPlayer", true, false)[0]
	var target_root: Node3D = target_player.get_node_or_null(target_player.root_node) as Node3D
	var old_lib := _old_stunt_library(twelve, target_root)
	var parsed: Dictionary = CREATURE_MODEL.parse_stunt(twelve, 2)
	_check(parsed["ok"] and parsed["clips"].size() == 12 and parsed["ready"].size() == 2, "parse_stunt: 12 clips, 2 sets ahead")
	var got: Array = []
	for n in 3:
		got.append(CREATURE_MODEL.stunt_library(parsed, target_root))
	_check(parsed["ready"].is_empty(), "the sets made ahead are used up, the third is made on the spot")
	for n in 3:
		var lib: AnimationLibrary = got[n]
		_check(lib.get_animation_list() == old_lib.get_animation_list(), "stunt library %d has the old clip names" % n)
		for name in old_lib.get_animation_list():
			var o: Animation = old_lib.get_animation(name)
			var g: Animation = lib.get_animation(name)
			_check(g != o and g.get_track_count() == o.get_track_count() and is_equal_approx(g.length, o.length) and g.loop_mode == o.loop_mode, "stunt %d clip %s settings" % [n, name])
			_check(is_equal_approx(float(g.get_meta(CREATURE_MODEL.TRANSITION_META, -1.0)), float(o.get_meta(CREATURE_MODEL.TRANSITION_META, -2.0))), "stunt %d clip %s transition" % [n, name])
			for t in o.get_track_count():
				_check(g.track_get_path(t) == o.track_get_path(t) and g.track_get_type(t) == o.track_get_type(t) and g.track_get_key_count(t) == o.track_get_key_count(t), "stunt %d clip %s track %d" % [n, name, t])
				for kk in o.track_get_key_count(t):
					_check(absf(g.track_get_key_time(t, kk) - o.track_get_key_time(t, kk)) < 1.0e-6 and g.track_get_key_value(t, kk) == o.track_get_key_value(t, kk), "stunt %d clip %s key" % [n, name])
	_check(got[0].get_animation("clip00") != got[1].get_animation("clip00"), "each actor's stunt clips are its own")
	got[0].get_animation("clip00").loop_mode = Animation.LOOP_LINEAR
	_check(parsed["clips"]["clip00"].loop_mode == Animation.LOOP_NONE and got[1].get_animation("clip00").loop_mode == Animation.LOOP_NONE, "changing one actor's clip leaves the source and the others alone")
	# A target that lacks the node: the tracks that resolve to nothing are dropped.
	var bare := Node3D.new()
	var bare_lib: AnimationLibrary = CREATURE_MODEL.stunt_library(parsed, bare)
	_check(bare_lib.get_animation("clip03").get_track_count() == 0, "tracks that resolve to nothing under the target are dropped")
	bare.free()
	# The workers: one file parsed there is kept for the actors; a missing file is not kept.
	CREATURE_MODEL.drop_stunts()
	var stunt_prefetch = MODEL_PREFETCH.new()
	stunt_prefetch.start(PackedStringArray([twelve, missing]), {twelve: 2}, false, true)
	stunt_prefetch.finish()
	_check(CREATURE_MODEL.stunt_prefetched.has(twelve) and not CREATURE_MODEL.stunt_prefetched.has(missing), "the stunt prefetch keeps a parsed file, not a missing one")
	_check(CREATURE_MODEL.stunt_prefetched[twelve]["ready"].size() == 2 and CREATURE_MODEL.prefetched.is_empty(), "its sets are ahead, and no model result was mixed in")
	CREATURE_MODEL.drop_stunts()
	_check(CREATURE_MODEL.stunt_prefetched.is_empty(), "drop_stunts forgets them")
	target_tpl.free()

	_check_worker_budget(twelve, three, other)

	pre.free()
	node.free()
	three_node.free()
	again["node"].free()
	if _failures == 0:
		print("MODEL_PREFETCH_SMOKE_OK")
		get_tree().quit(0)
	else:
		get_tree().quit(1)


# Two copies of one model play the same clip with different loop modes: the shared clip stays as it
# is, the looping copy plays its twin, which every other looping copy plays too.
func _check_loop_modes(one: Node3D, two: Node3D, src: Dictionary) -> void:
	var p1: AnimationPlayer = one.find_children("*", "AnimationPlayer", true, false)[0]
	var p2: AnimationPlayer = two.find_children("*", "AnimationPlayer", true, false)[0]
	_check(CLIP_SHARE.for_looping(p1, "clip01", false) == "clip01", "a clip played once is the model's own")
	var looped := CLIP_SHARE.for_looping(p1, "clip01", true)
	var twin := p1.get_animation(looped)
	_check(looped != "clip01" and CLIP_SHARE.clip_name(looped) == "clip01" and CLIP_SHARE.clip_name("clip01") == "clip01", "a looped one has a name that gives the model's (%s)" % looped)
	_check(twin.loop_mode == Animation.LOOP_LINEAR and src["clip01"].loop_mode == Animation.LOOP_NONE and p2.get_animation("clip01").loop_mode == Animation.LOOP_NONE, "looping it changes nobody else's")
	_check(twin.get_track_count() == src["clip01"].get_track_count() and is_equal_approx(twin.length, src["clip01"].length) and twin.get_meta(CREATURE_MODEL.TRANSITION_META) == src["clip01"].get_meta(CREATURE_MODEL.TRANSITION_META), "the twin is the clip but for that")
	_check(CLIP_SHARE.for_looping(p1, "clip01", true) == looped and p2.get_animation(CLIP_SHARE.for_looping(p2, "clip01", true)) == twin, "one twin serves every copy")
	_check(CLIP_SHARE.for_looping(p1, "no such clip", true) == "no such clip", "a clip the model lacks is left to the caller")


# The worker budget (deadlock): the parses running at once never take every worker, a
# second start gets what the first left (at least one task), and finishing or dropping a start
# gives its share back.
func _check_worker_budget(a: String, b: String, c: String) -> void:
	var budget: int = MODEL_PREFETCH.worker_budget()
	var cores := OS.get_processor_count()
	_check(budget == maxi(1, cores - MODEL_PREFETCH.RESERVED_WORKERS), "budget is the pool less the reserve (%d of %d)" % [budget, cores])
	_check(MODEL_PREFETCH.busy_workers() == 0 and not MODEL_PREFETCH.any_running(), "nothing running before a start")
	# Many paths: a load's start wants the whole budget.
	var many := PackedStringArray()
	for i in 40:
		many.append([a, b, c][i] if i < 3 else ProjectSettings.globalize_path("user://budget_missing_%02d.gltf" % i))
	var first = MODEL_PREFETCH.new()
	first.start(many)
	_check(MODEL_PREFETCH.any_running(), "a start is running")
	_check(MODEL_PREFETCH.busy_workers() == budget, "the first start takes the budget (%d)" % MODEL_PREFETCH.busy_workers())
	_check(cores <= 2 or MODEL_PREFETCH.busy_workers() < cores, "a start never takes every worker")
	var second = MODEL_PREFETCH.new()
	second.start(PackedStringArray([ProjectSettings.globalize_path("user://budget_other.gltf")]), {}, false, true)
	_check(MODEL_PREFETCH.busy_workers() == budget + 1, "a second start still gets one task (%d)" % MODEL_PREFETCH.busy_workers())
	var empty = MODEL_PREFETCH.new()
	empty.start(PackedStringArray())
	_check(MODEL_PREFETCH.busy_workers() == budget + 1, "an empty start takes nothing")
	empty.finish()
	first.finish()
	_check(MODEL_PREFETCH.busy_workers() == 1, "finish gives the share back (%d)" % MODEL_PREFETCH.busy_workers())
	# A start dropped without finish gives its share back too.
	second = null
	_check(MODEL_PREFETCH.busy_workers() == 0 and not MODEL_PREFETCH.any_running(), "a dropped start gives its share back (%d)" % MODEL_PREFETCH.busy_workers())
	# Dropped while its workers are certainly inside a parse, again and again (hang): a
	# worker must not end up with the last reference, or the wait for the tasks runs in one of them.
	# Files that load: a missing one prints an error, and that many of them take longer than the test.
	var real := PackedStringArray()
	for i in 16:
		real.append(_write("drop_%02d" % i, 12))
	var stuck := 0
	for i in 40:
		var dropped = MODEL_PREFETCH.new()
		dropped.start(real)
		if i % 2 == 0:
			OS.delay_usec(200 * (i % 8))
		dropped = null
		if MODEL_PREFETCH.busy_workers() != 0:
			stuck += 1
	_check(stuck == 0, "a start dropped in the middle of a parse is waited for by the thread that drops it (%d of 40 were not)" % stuck)
	var background = MODEL_PREFETCH.new()
	background.start(many, {}, true)
	_check(MODEL_PREFETCH.busy_workers() == mini(MODEL_PREFETCH.BACKGROUND_THREADS, budget), "a background start takes at most BACKGROUND_THREADS (%d)" % MODEL_PREFETCH.busy_workers())
	background.finish()
	_check(MODEL_PREFETCH.busy_workers() == 0, "all given back")
	CREATURE_MODEL.drop_prefetched()
	CREATURE_MODEL.drop_stunts()


# The stunt library as module.gd made it before the worker parse: one parse, Animation.duplicate.
func _old_stunt_library(path: String, target_root: Node3D) -> AnimationLibrary:
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	doc.append_from_file(path, state)
	var inst := doc.generate_scene(state)
	var transitions := CREATURE_MODEL.read_transitions(state)
	var source_player: AnimationPlayer = inst.find_children("*", "AnimationPlayer", true, false)[0]
	var new_lib := AnimationLibrary.new()
	for lib_name in source_player.get_animation_library_list():
		var orig_lib: AnimationLibrary = source_player.get_animation_library(lib_name)
		for anim_name in orig_lib.get_animation_list():
			var anim: Animation = orig_lib.get_animation(anim_name).duplicate() as Animation
			if transitions.has(anim_name):
				anim.set_meta(CREATURE_MODEL.TRANSITION_META, transitions[anim_name])
			if target_root != null:
				CREATURE_MODEL.drop_unresolved_tracks(anim, target_root)
			var has_pos := {}
			var has_rot := {}
			for t in range(anim.get_track_count()):
				var p := String(anim.track_get_path(t))
				if anim.track_get_type(t) == Animation.TYPE_POSITION_3D:
					has_pos[p] = true
				elif anim.track_get_type(t) == Animation.TYPE_ROTATION_3D:
					has_rot[p] = true
			for t in range(anim.get_track_count()):
				var p := String(anim.track_get_path(t))
				if ":" in p:
					continue
				var target_node: Node3D = target_root.get_node_or_null(p) as Node3D if target_root != null else null
				if target_node == null:
					continue
				if not has_pos.get(p, false):
					var tr := anim.add_track(Animation.TYPE_POSITION_3D)
					anim.track_set_path(tr, p)
					anim.position_track_insert_key(tr, 0.0, target_node.position)
					has_pos[p] = true
				if not has_rot.get(p, false):
					var tr := anim.add_track(Animation.TYPE_ROTATION_3D)
					anim.track_set_path(tr, p)
					anim.rotation_track_insert_key(tr, 0.0, target_node.quaternion)
					has_rot[p] = true
			new_lib.add_animation(anim_name, anim)
	inst.free()
	return new_lib
