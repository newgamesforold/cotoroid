# SPDX-License-Identifier: GPL-3.0-or-later
#
# What a module change in play costs the player. Loads
# scenes/module.tscn with the user args of the module smoke (--profile=<p> --module=<m>, or a save
# start), waits for the scene, lists the doors and triggers that lead to another module, then sends
# the leader through one and measures the change. Counts, times and resrefs only, never text:
#   module_change_exit: index=<i> kind=<k> to=<module> metres=<d>   one per exit of the start module
#   module_change: from=<m> to=<m> ticks_to_change=<n> hp_bars_max=<n> (health bars on screen on the way: a fight)
#   module_change_frames: core_ms=<n> follow_ms=<n> gap_ms=<n> frozen_frames=<n> frames_under_veil=<n>
#   module_change_ready_ms: <n>   from the change to the scene built and the veil lifted (or none)
#   load_profile: <phase>=<ms> n=<count>   the phases of the change (scripts/load_profile.gd)
#   module_change_mem: static_mib=<n> video_mib=<n> when=<before|after|back>
#   module_change_tick_during_cover: <n>   core ticks run while the scene was not built (must be 0)
# Options:
#   --exit=<module>    go through the exit to this module (default: the nearest door to another module)
#   --back=1           then go back through an exit of the new module that leads to the first one
#   --approach=<s>     with --exit, first stand near the exit for this many seconds (the door prefetch)
#   --settle=<frames>  frames to run after the start before the walk (default 60)
# Run in a window (`-w --resolution 1280x720`) to see the loading screen; headless there is none.
extends Node

const LOAD_PROFILE := preload("res://scripts/load_profile.gd")
const PHASES := [
	"mc_follow", "mc_teardown", "mc_prefetch_wait", "mc_build_rooms", "mc_build_entities", "mc_overlays",
	"template_total", "gltf_append", "gltf_generate", "copy_of", "prefetched", "prefetch_unused",
	"door_prefetch_peek", "door_prefetch_parse", "door_prefetch_models", "door_prefetch_used", "templates_evicted",
]

var _main: Node3D
var _world: CotoroidWorld
var _exit_to := ""
var _back := false
var _approach := 0.0
var _settle := 60
var _last_usec := 0
var _deltas: Array = []
## With --autosave-wait=<frames> (and --autosave=1, read by scripts/autosave.gd), after each change wait
## up to that many frames for the autosave and print
##   module_change_autosave: when=<after|back> written=<name or none> before_change=<n> pending=<reason>
var _autosave_wait := 0
var _autosaves_seen := 0


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--exit="):
			_exit_to = arg.substr(7).to_lower()
		elif arg == "--back=1":
			_back = true
		elif arg.begins_with("--approach="):
			_approach = arg.substr(11).to_float()
		elif arg.begins_with("--settle="):
			_settle = arg.substr(9).to_int()
		elif arg.begins_with("--autosave-wait="):
			_autosave_wait = arg.substr(16).to_int()
	get_tree().process_frame.connect(_on_frame)
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_world = _main.get_node("World")
	var started := Time.get_ticks_msec()
	while not _main.get("loaded") and Time.get_ticks_msec() - started < 120000:
		await get_tree().process_frame
	if not _main.get("loaded"):
		printerr("module_change_profile: module did not load")
		get_tree().quit(3)
		return
	for i in _settle:
		await get_tree().process_frame
	# Let any opening veil lift first.
	while _main.get("_loading_cover") != null and Time.get_ticks_msec() - started < 120000:
		await get_tree().process_frame
	_autosaves_seen = _written().size()
	var first := _world.module_name()
	_mem("before")
	var exit := _pick_exit(_exit_to, true)
	if "--list-only" in OS.get_cmdline_user_args():
		print("module_change_start: module=%s tick=%d suspended=%s hostiles_fighting=%s" % [first, _world.tick(), _world.input_suspended(), _world.call("combat_active") if _world.has_method("combat_active") else "?"])
		get_tree().quit(0)
		return
	if exit < 0:
		printerr("module_change_profile: no exit")
		get_tree().quit(4)
		return
	if _approach > 0.0:
		await _walk_near(exit, _approach)
	if not await _go_through(exit, first):
		get_tree().quit(5)
		return
	_mem("after")
	await _report_autosave("after")
	if _back:
		var back := _pick_exit(first, false)
		if back < 0:
			printerr("module_change_profile: no exit back to %s" % first)
			get_tree().quit(6)
			return
		if _approach > 0.0:
			await _walk_near(back, _approach)
		if not await _go_through(back, _world.module_name()):
			get_tree().quit(7)
			return
		_mem("back")
		await _report_autosave("back")
	get_tree().quit(0)


func _on_frame() -> void:
	var now := Time.get_ticks_usec()
	if _last_usec != 0:
		_deltas.append(now - _last_usec)
	_last_usec = now


func _mem(when: String) -> void:
	print("module_change_mem: static_mib=%.0f video_mib=%.0f when=%s" % [
		float(OS.get_static_memory_usage()) / 1048576.0,
		Performance.get_monitor(Performance.RENDER_VIDEO_MEM_USED) / 1048576.0, when])


# The exit to `to` (any other module when empty) nearest to the leader; prints them all when `list`.
func _pick_exit(to: String, list: bool) -> int:
	var leader: int = _main.call("_focus")
	var at := _world.interpolated_position(leader)
	var best := -1
	var best_d := INF
	for i in _world.entity_count():
		var m := String(_world.entity_link_module(i))
		if m == "" or m == _world.module_name():
			continue
		var kind := String(_world.entity_kind(i))
		var d := at.distance_to(_world.interpolated_position(i))
		if list:
			print("module_change_exit: index=%d kind=%s to=%s metres=%.1f" % [i, kind, m, d])
		if to != "" and m != to:
			continue
		# A door is acted on; a trigger is walked into. Doors first at equal distance.
		var score := d + (0.0 if kind == "door" else 0.5)
		if score < best_d:
			best_d = score
			best = i
	return best


# Walks the leader to a few metres from the exit and waits there.
func _walk_near(exit: int, seconds: float) -> void:
	var leader: int = _main.call("_focus")
	var target := _world.interpolated_position(exit)
	var from := _world.interpolated_position(leader)
	var stop := target + (from - target).normalized() * 4.0
	_world.move_to(leader, stop)
	var t0 := Time.get_ticks_msec()
	while Time.get_ticks_msec() - t0 < int(seconds * 1000.0):
		await get_tree().process_frame


func _go_through(exit: int, from: String) -> bool:
	var serial := _world.module_serial()
	var kind := String(_world.entity_kind(exit))
	var to := String(_world.entity_link_module(exit))
	var start_tick := _world.tick()
	LOAD_PROFILE.enable()
	var t0 := Time.get_ticks_msec()
	var attempt := 0
	var bars := 0
	while _world.module_serial() == serial and Time.get_ticks_msec() - t0 < 180000:
		attempt += 1
		if "--verbose" in OS.get_cmdline_user_args():
			print("module_change_attempt: n=%d tick=%d suspended=%s metres=%.1f result=%s" % [attempt, _world.tick(),
				_world.input_suspended(), _world.interpolated_position(_main.call("_focus")).distance_to(_world.interpolated_position(exit)),
				_world.last_result()])
		if not _world.input_suspended():
			var leader: int = _main.call("_focus")
			if kind == "door":
				_world.interact(exit)
			else:
				_world.move_to(leader, _world.interpolated_position(exit))
		var target := _world.tick() + 240
		while _world.tick() < target and _world.module_serial() == serial and Time.get_ticks_msec() - t0 < 180000:
			bars = maxi(bars, _world.hp_bars().size())
			if _world.dialogue_awaiting_reply():
				# The last reply: somebody on the way may start a talk, and a
				# merchant's first reply leads back to the same list for ever.
				_world.select_reply(maxi(_world.dialogue_reply_count() - 1, 0))
			_deltas.clear()
			await get_tree().process_frame
	if _world.module_serial() == serial:
		printerr("module_change_profile: no change through %d to %s" % [exit, to])
		return false
	# This frame's time holds the physics step in which the core changed module; the next ones
	# hold the scene's rebuild (in this frame's _process, or under the loading screen).
	var changed_at := Time.get_ticks_usec()
	var core_us: int = _deltas[-1] if not _deltas.is_empty() else 0
	_deltas.clear()
	var tick_at_change := _world.tick()
	var ticks_during := 0
	var under_veil := 0
	while Time.get_ticks_usec() - changed_at < 60000000:
		await get_tree().process_frame
		var rebuilding: bool = _main.get("_module_rebuilding") == true
		if rebuilding:
			under_veil += 1
			ticks_during = maxi(ticks_during, _world.tick() - tick_at_change)
		elif _main.get("_nodes").size() == _world.entity_count():
			break
	var built_us := Time.get_ticks_usec() - changed_at
	# Until the cover is gone (when there is one), then a few frames.
	while _main.get("_loading_cover") != null and Time.get_ticks_usec() - changed_at < 60000000:
		await get_tree().process_frame
	var ready_us := Time.get_ticks_usec() - changed_at
	for i in 10:
		await get_tree().process_frame
	var follow_us: int = _deltas[0] if not _deltas.is_empty() else 0
	var gap: int = core_us
	var frozen := 0
	for d in _deltas:
		gap = maxi(gap, d)
		if d > 100000:
			frozen += 1
	print("module_change: from=%s to=%s ticks_to_change=%d hp_bars_max=%d" % [from, _world.module_name(), tick_at_change - start_tick, bars])
	print("module_change_frames: core_ms=%.0f follow_ms=%.0f gap_ms=%.0f frozen_frames=%d frames_under_veil=%d built_ms=%.0f" % [
		core_us / 1000.0, follow_us / 1000.0, gap / 1000.0, frozen, under_veil, built_us / 1000.0])
	print("module_change_ready_ms: %.0f" % (ready_us / 1000.0))
	print("module_change_tick_during_cover: %d" % ticks_during)
	LOAD_PROFILE.report(PHASES)
	return true


# The autosave policy's names written so far (scripts/autosave.gd), empty without it.
func _written() -> Array:
	var policy: Variant = _main.get("_autosave")
	return policy.written if policy != null else []


func _report_autosave(when: String) -> void:
	if _autosave_wait <= 0:
		return
	var before := _autosaves_seen
	for i in _autosave_wait:
		if _written().size() > _autosaves_seen:
			break
		await get_tree().process_frame
	var names := _written()
	var name: String = names[-1] if names.size() > _autosaves_seen else "none"
	_autosaves_seen = names.size()
	var policy: Variant = _main.get("_autosave")
	print("module_change_autosave: when=%s written=%s before_change=%d pending=%s" % [when, name.replace(" ", "_"), before, policy.pending() if policy != null else "?"])
