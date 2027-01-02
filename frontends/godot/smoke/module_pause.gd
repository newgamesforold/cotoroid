# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the pause menu, the message log and the level-up switch in
# the real module scene. Loads scenes/module.tscn with the same
# user args as the other module smokes (--content=<dir> --cache=<dir>
# --module=<m>, or --profile=<p> --module=<m>), always with --hold-clock=1 and
# --level-up=auto, sends real key events through the viewport (Input.parse_input_event,
# so the order of the panels' own Esc handling and module.gd's is the engine's),
# and prints one `pause_smoke: name=value` line per observation:
#   level_up_auto     the core's automatic level-up policy is on (--level-up=auto)
#   hold              the clock hold for screens is on
#   esc_opens         Esc with no panel open opens the pause menu
#   held_ticks        core ticks that passed in 60 frames with the menu open (0)
#   esc_closes        Esc closes it, and the clock runs again (running_again)
#   inventory_first   with the inventory open Esc closes the inventory, not the menu
#   esc_then_menu     the next Esc opens the menu
#   log_opens         L opens the message log (holding the clock); Esc closes it
#   name_refused      a name with a path is refused (the adapter's words)
#   saved             a bare name is saved (empty: yes, "exists": the name was taken)
#   overwrite_asked   the same name again asks before overwriting
#   listed_first      the new save is first in the list, with its module, area and tick
#   load_refusal      a file that is not a listed save name is refused, nothing changes
#   missing_load      a save that does not exist fails and the running world is intact
#   report_written    a report with a save writes a zip holding the save and report.txt, and
#                     adds no save to the list (ADR-0069)
#   loaded            (with --profile) the save is loaded by name: the tick and the
#                     snapshot hash equal the saved ones, the menus were rebuilt
#   level_up_after    the policy is on again after the load
#   lazy_labels       no name tag exists at the load, one per unstaged entity once the labels are on,
#                     none shown when off, none made twice
# `--save-name=<bare name>` (default s44b-smoke) names the save; it is written to
# the configured Cotoroid saves folder (by the tooling, never by this script).
extends Node

var _main: Node3D
var _world: CotoroidWorld
var _save_name := "s44b-smoke"
var _profile := ""


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--save-name="):
			_save_name = arg.substr(12)
		elif arg.begins_with("--profile="):
			_profile = arg.get_slice("=", 1)
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("pause_smoke: %s=%s" % [name, value])


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _tap(code: Key) -> void:
	var down := InputEventKey.new()
	down.keycode = code
	down.pressed = true
	Input.parse_input_event(down)
	await _frames(2)
	var up := InputEventKey.new()
	up.keycode = code
	up.pressed = false
	Input.parse_input_event(up)
	await _frames(2)


func _run() -> void:
	await _frames(3)
	# Windowed, a start under the loading screen is built over frames: wait for it (60 s at most).
	var start_frames := 0
	while (not _main.get("loaded") or _main.get("_module_rebuilding")) and start_frames < 3600:
		await _frames(1)
		start_frames += 1
	if not _main.get("loaded"):
		printerr("module_pause: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	_say("level_up_auto", _world.level_up_auto())
	_say("hold", _world.hold_clock_for_screens())

	# Esc with nothing else open opens the pause menu, which holds the clock.
	await _tap(KEY_ESCAPE)
	var pause = _main._pause
	_say("esc_opens", pause.is_open())
	var start := _world.tick()
	await _frames(60)
	_say("held_ticks", _world.tick() - start)
	await _tap(KEY_ESCAPE)
	_say("esc_closes", not pause.is_open())
	start = _world.tick()
	await _frames(30)
	_say("running_again", _world.tick() > start)

	# An open panel takes Esc first; the next Esc opens the menu. (A conversation
	# keeps the inventory and the log shut, as in the game: the real module opens
	# on a cutscene, the synthetic one does not.)
	var talking := _world.dialogue_active()
	_say("conversation", talking)
	if not talking:
		await _tap(KEY_I)
		var inventory_shown: bool = _main._inventory.inventory_visible()
		await _tap(KEY_ESCAPE)
		_say("inventory_first", "shown=%s closed=%s menu=%s" % [
			inventory_shown, not _main._inventory.inventory_visible(), pause.is_open()
		])
		await _tap(KEY_ESCAPE)
		_say("esc_then_menu", pause.is_open())
		await _tap(KEY_ESCAPE)

		# The message log: L opens it, the clock stands still, Esc closes it.
		await _tap(KEY_L)
		var log_open: bool = _main._log.is_open()
		start = _world.tick()
		await _frames(30)
		var log_ticks := _world.tick() - start
		await _tap(KEY_ESCAPE)
		_say("log_opens", "open=%s ticks_while_open=%d closed_by_esc=%s menu=%s" % [
			log_open, log_ticks, not _main._log.is_open(), pause.is_open()
		])

	# Saving by name. The world is held while the menu is open.
	await _tap(KEY_ESCAPE)
	_say("name_refused", "'%s'" % pause.try_save("../x", true))
	var run_before := _world.current_run()
	var quick_before: bool = _world.restore_named(_profile, "quicksave")
	var first: String = pause.try_save(_save_name, false)
	_say("saved", "'%s'" % first)
	_say("overwrite_asked", "'%s'" % pause.try_save(_save_name, false))
	_say("overwrite", "'%s'" % pause.try_save(_save_name, true))
	var saved_tick := _world.tick()
	var saved_hash := _world.snapshot_hash()
	var rows := _world.list_saves(_profile)
	var head: Dictionary = rows[0] if not rows.is_empty() else {}
	_say("listed_first", "name_ok=%s module_ok=%s tick=%s of %d tick_ok=%s loadable=%s reason_empty=%s" % [
		head.get("name", "") == _save_name,
		head.get("module", "") == _world.module_name(),
		head.get("tick", -1), saved_tick, head.get("tick", -1) == saved_tick,
		head.get("loadable", "?"), head.get("reason", "?") == "",
	])
	_say("rows", rows.size())
	_say("current_save", rows.filter(func(r): return r["current"]).map(func(r): return r["name"] == _save_name))
	_say("area_named", "readable=%s" % [str(head.get("area_name", "")) not in ["", head.get("area", "")]])

	# Report a problem (ADR-0069): a report with a save writes a zip with the save and the text,
	# and adds no save to the run. Only on synthetic content (its lab is a temporary folder): a
	# run on an install would leave a report in the lab's logs.
	if _profile == "":
		_report_check(rows.size())

	# Loading is by listed file name only, and a failed load changes nothing.
	var before := _world.tick()
	var path_ok: bool = _world.load_saved(_profile, "../x.cotsav")
	var msg_path: String = _world.last_error()
	var missing_ok: bool = _world.load_saved(_profile, "s44b-no-such-save.cotsav")
	_say("load_refusal", "path_refused=%s ('%s') missing_failed=%s tick_same=%s" % [
		not path_ok, msg_path.substr(0, 40), not missing_ok, _world.tick() == before
	])
	_say("missing_load", "'%s'" % _world.last_error().substr(0, 60))

	_runs(run_before, quick_before, str(head.get("file", "")))

	# The debug name tags are made when the labels are turned on, not for every entity at the load.
	var tags_at_load := _count_tags()
	_main.set_overlays(false, false, true, false)
	var wanted := 0
	for e in _world.entity_count():
		if not _world.entity_is_staged(e):
			wanted += 1
	var tags_on := _count_tags()
	var visible_on := _count_tags(true)
	_main.set_overlays(false, false, false, false)
	var visible_off := _count_tags(true)
	_main.set_overlays(false, false, true, false)
	var tags_again := _count_tags()
	_main.set_overlays(false, false, false, false)
	_say("lazy_labels", "at_load=%d on=%d wanted=%d visible_on=%d visible_off=%d again=%d array_len_ok=%s" % [
		tags_at_load, tags_on, wanted, visible_on, visible_off, tags_again, _main._labels.size() == _main._nodes.size(),
	])

	if _profile != "":
		# A real profile loads what it saved.
		await _frames(1)
		var old_pause = pause
		var layers_before := _count_layers()
		pause.show_page("load")
		# The tick and the hash are read when the menu says `loaded` (the scene has not run since the
		# restore): at once headless, after the worker windowed (threaded_load.gd).
		var at_load := {}
		pause.loaded.connect(func() -> void:
			at_load["tick"] = _world.tick() == saved_tick
			at_load["hash"] = _world.snapshot_hash() == saved_hash)
		var load_start := Time.get_ticks_usec()
		var loaded: bool = pause.load_file(str(head["file"]))
		var load_call_ms := (Time.get_ticks_usec() - load_start) / 1000.0
		await _frames(3)
		# Windowed, the scene is rebuilt over several frames under the loading screen (the tree
		# paused) and the menus are made new at its end: wait for that, at most 20 s.
		var waited := 0
		var longest := load_call_ms
		var last := Time.get_ticks_usec()
		while (get_tree().paused or _main._pause == old_pause or at_load.is_empty()) and waited < 1200:
			await _frames(1)
			waited += 1
			var now := Time.get_ticks_usec()
			longest = maxf(longest, (now - last) / 1000.0)
			last = now
		# Times only: the load call itself, the frames until the scene is rebuilt and the longest of them.
		_say("load_timing", "call_ms=%.0f total_ms=%.0f frames=%d longest_ms=%.0f" % [
			load_call_ms, (Time.get_ticks_usec() - load_start) / 1000.0, waited, longest,
		])
		_say("loaded", "ok=%s tick_equal=%s hash_equal=%s menus_rebuilt=%s menu_closed=%s" % [
			loaded, at_load.get("tick", false), at_load.get("hash", false), _main._pause != old_pause, not _main._pause.is_open(),
		])
		# The panels and screens are made new, not added to: as many layers after the load as before.
		# A loading screen still fading out is freed on its own: wait for it (2 s at most).
		var settle := 0
		while _count_layers() > layers_before and settle < 120:
			await _frames(1)
			settle += 1
		_say("layers_kept", "same=%s" % [_count_layers() == layers_before])
		_say("level_up_after", _world.level_up_auto())
		_say("hold_after", _world.hold_clock_for_screens())
		# The restored scene still answers Esc.
		await _tap(KEY_ESCAPE)
		_say("esc_after_load", _main._pause.is_open())
		await _tap(KEY_ESCAPE)
	get_tree().quit(0)


# The canvas layers (panels, screens, the HUD) directly under the module scene.
func _count_layers() -> int:
	var n := 0
	for c in _main.get_children():
		if c is CanvasLayer and not c.is_queued_for_deletion():
			n += 1
	return n


# The name tags (Label3D) on the entity nodes; with `only_visible` those that are shown.
func _count_tags(only_visible := false) -> int:
	var n := 0
	for tag in _main.get_node("Entities").find_children("*", "Label3D", true, false):
		if not only_visible or (tag as Label3D).visible:
			n += 1
	return n


# Runs (ADR-0067) on the real adapter: the first save made one, its name can change under the running
# game, and a folder that went away outside the game (--saves-dir=) stops saving instead of being made
# again. Everything is put back.
func _runs(before: String, quick_before: bool, file: String) -> void:
	var run := _world.current_run()
	_say("run_made", "before='%s' quick_before=%s run='%s' file_in_run=%s" % [before, quick_before, run, file == "%s/%s.cotsav" % [run, _save_name]])
	var renamed: bool = _world.rename_run(_profile, run, "Other name")
	var follows := _world.current_run()
	var saved: bool = _world.save_named(_save_name)
	_say("run_renamed", "ok=%s current='%s' saves=%s rows=%d" % [renamed, follows, saved, _world.list_saves(_profile).size()])
	var dir := ""
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--saves-dir="):
			dir = arg.substr(12)
	if dir != "":
		DirAccess.rename_absolute(dir.path_join("Other name"), dir.path_join("Moved"))
		var lost: bool = _world.save_named(_save_name)
		var words := _world.last_error().contains("put it back")
		var auto := _world.autosave()
		var made_again := DirAccess.dir_exists_absolute(dir.path_join("Other name"))
		DirAccess.rename_absolute(dir.path_join("Moved"), dir.path_join("Other name"))
		_say("run_folder_gone", "saved=%s words=%s auto='%s' made_again=%s after=%s" % [lost, words, auto, made_again, _world.save_named(_save_name)])
	var back: bool = _world.rename_run(_profile, "Other name", run)
	_say("run_back", "ok=%s current='%s'" % [back, _world.current_run()])

func _report_check(rows_before: int) -> void:
	var report: Dictionary = _world.prepare_report(
		_profile, {"title": "smoke", "kind": "Other", "what": "w"}, {"OS": "smoke"}, true, PackedByteArray(), true)
	var reader := ZIPReader.new()
	var zip_open := reader.open(str(report.get("zip", ""))) == OK
	var save_bytes := 0
	var text := ""
	if zip_open:
		for f in reader.get_files():
			if f.ends_with(".cotsav"):
				save_bytes = reader.read_file(f).size()
			elif f == "report.txt":
				text = reader.read_file(f).get_string_from_utf8()
		reader.close()
	_say("report_written", "error='%s' zip=%s save=%s module_line=%s os_line=%s shot='%s' listed_same=%s url=%s" % [
		report.get("error", ""), zip_open, save_bytes > 1000, text.contains("Module: %s" % _world.module_name()),
		text.contains("OS: smoke"), report.get("screenshot", "?"), _world.list_saves(_profile).size() == rows_before,
		str(report.get("url", "")).begins_with("https://github.com/newgamesforold/cotoroid/issues/new?template=in-game-report.yml"),
	])
