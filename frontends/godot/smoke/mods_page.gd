# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the Mods page (scripts/mods_page.gd, opened from the main menu, scripts/title.gd)
# against the real CotoroidMods adapter and a synthetic mods folder. No game files: the Rust test
# (godot_headless_mods_page) makes a temporary work folder holding only the smallest install the
# resource stack opens (an empty KEY file), and this script builds plain-folder mods, a
# configuration and the mod list inside it, so nothing outside it is read or written. One
# `mods_page: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/mods_page.tscn -- --work=<dir> --settings=<file>
extends Node

const TITLE := preload("res://scripts/title.gd")
const SETTINGS := preload("res://scripts/settings.gd")

var _work := ""
var _config := ""
var _mods_dir := ""


func _say(name: String, value: Variant) -> void:
	print("mods_page: %s=%s" % [name, value])


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			_work = arg.substr(7)
	SETTINGS.parse_args(OS.get_cmdline_user_args())
	_run.call_deferred()


func _write(path: String, body: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	var f := FileAccess.open(path, FileAccess.WRITE)
	f.store_string(body)
	f.close()


# The synthetic lab: a configuration inside the work folder, and the mods folder with four plain
# folders: a plain mod, a plain mod that shares a file with it, two variants of which one must be
# chosen (folders that share a file name), and a mod with a readme.
func _build_fixture() -> void:
	_mods_dir = _work.path_join("modlib")
	_config = _work.path_join("local.paths.toml")
	_write(_config, "lab_root = '%s'\nvanilla_reference = '%s'\ncache_root = '%s'\nmanifest_root = '%s'\nmod_list = '%s'\ncotoroid_saves = '%s'\ncontent_profile = \"k1-patched\"\n" % [
		_work, _work.path_join("base"), _work.path_join("cache"), _work.path_join("manifests"),
		_work.path_join("mods.toml"), _work.path_join("saves"),
	])
	_write(_mods_dir.path_join("001 alpha/Override/alpha.tga"), "a")
	_write(_mods_dir.path_join("001 alpha/Override/shared.tga"), "from alpha")
	_write(_mods_dir.path_join("002 beta/Override/beta.tga"), "b")
	_write(_mods_dir.path_join("003 variants/A/same.tga"), "variant a")
	_write(_mods_dir.path_join("003 variants/B/same.tga"), "variant b")
	_write(_mods_dir.path_join("004 gamma/Override/gamma.tga"), "g")
	_write(_mods_dir.path_join("004 gamma/Override/shared.tga"), "from gamma")
	_write(_mods_dir.path_join("004 gamma/readme.txt"), "Gamma readme line one.")


func _title(mods: Object) -> Node:
	var title := TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.assume_usable = true
	title.new_game_override = "module"
	title.config_path = _config
	title.fade_in = 0.05
	title.mods_override = mods
	add_child(title)
	return title


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _armed(title: Node) -> void:
	for i in 1200:
		if title.is_armed():
			return
		await get_tree().process_frame


# Waits until the page has no job running and its conflict check is current (about 60 s at most).
func _settled(page: Node) -> void:
	var start := Time.get_ticks_msec()
	while not page.settled() and Time.get_ticks_msec() - start < 60000:
		await get_tree().process_frame
	await _frames(2)


func _names(page: Node) -> String:
	return ",".join(page.names())


func _run() -> void:
	SETTINGS.load_file()
	_build_fixture()
	var mods: Object = ClassDB.instantiate("CotoroidMods")
	mods.config_file = _config
	var title := _title(mods)
	await _armed(title)
	_say("armed_after_startup_scan", title.is_armed())
	_say("title_items", ",".join(title.item_ids()))

	# 1. No folder chosen: the page opens on the choose-a-folder step.
	title.activate("mods")
	var page: Node = title.mods_page
	page.plan_delay = 0.0
	_say("page_open", "page=%s page_node=%s" % [title.page(), page != null])
	await _settled(page)
	_say("no_folder", "picker=%s folder=%s apply_enabled=%s" % [page.picker_step_visible(), page.folder_text(), page.apply_enabled()])
	var open_button := page.find_child("open_folder", true, false) as Button
	_say("open_folder_unchosen", "disabled=%s" % open_button.disabled)
	page.pick_folder()
	_say("folder_dialog", page.folder_dialog_info())

	# 1b. The explanation, the suggested folder (a development checkout: <lab>/mods, not created), the
	# release default (a mods folder next to the executable), and the How mods work panel.
	_say("suggestion", "%s exists=%s" % [page.suggestion_text().replace("\\", "/").replace(_work.replace("\\", "/"), "<work>"), DirAccess.dir_exists_absolute(_work.path_join("mods"))])
	page.release_dir = _work.path_join("game")
	_say("release_default", page.suggested_folder().replace("\\", "/").replace(_work.replace("\\", "/"), "<work>"))
	page.release_dir = ""
	_say("not_created_unasked", "dev=%s release=%s" % [DirAccess.dir_exists_absolute(_work.path_join("mods")), DirAccess.dir_exists_absolute(_work.path_join("game/mods"))])
	_say("howto_default", "open=%s lines=%d" % [page.howto_open(), page.howto_line_count()])
	page.toggle_howto()
	_say("howto_closed", "open=%s setting=%s" % [page.howto_open(), SETTINGS.get_value(SETTINGS.MODS_HOWTO)])
	title.close_pages()
	title.activate("mods")
	page = title.mods_page
	page.plan_delay = 0.0
	await _settled(page)
	_say("howto_remembered", "open=%s" % page.howto_open())
	page.toggle_howto()
	_say("howto_reopened", "open=%s setting=%s" % [page.howto_open(), SETTINGS.get_value(SETTINGS.MODS_HOWTO)])
	# Confirming the suggestion creates the folder; it is empty, and the page says where to put mods.
	page.use_suggested_folder()
	await _settled(page)
	_say("suggested_confirmed", "created=%s picker=%s" % [DirAccess.dir_exists_absolute(_work.path_join("mods")), page.picker_step_visible()])
	_say("empty_folder", page.empty_text().replace("\\", "/").replace(_work.replace("\\", "/"), "<work>"))
	_say("empty_apply_enabled", page.apply_enabled())

	# 2. A folder: the list in name order, with its badges.
	page.choose_folder(_mods_dir)
	await _settled(page)
	_say("folder_chosen", "picker=%s folder_set=%s" % [page.picker_step_visible(), page.folder_text().replace("\\", "/") == _mods_dir.replace("\\", "/")])
	# Open folder shows that folder in the file manager.
	var opened: Array = []
	page.show_folder = func(path: String) -> void: opened.append(path.replace("\\", "/") == _mods_dir.replace("\\", "/"))
	open_button = page.find_child("open_folder", true, false) as Button
	open_button.pressed.emit()
	_say("open_folder", "%s disabled=%s shown=%s" % [open_button.text, open_button.disabled, opened])
	_say("list_by_name", _names(page))
	_say("list_enabled", "%s,%s,%s,%s" % [page.is_enabled("001 alpha"), page.is_enabled("002 beta"), page.is_enabled("003 variants"), page.is_enabled("004 gamma")])
	_say("badge_variants", ",".join(page.badges_of("003 variants")))
	_say("badge_alpha", ",".join(page.badges_of("001 alpha")))
	_say("status_after_folder", "%s needed=%s" % [page.status_text(), page.apply_needed()])
	_say("conflicts_after_folder", page.conflict_count())

	# 3. Needs choice: enabling is refused with the reason; choosing an option clears the badge.
	page.toggle("003 variants")
	_say("needs_choice_refused", "enabled=%s says=%s" % [page.is_enabled("003 variants"), "needs a choice" in page.message_text()])
	page.choose_option("003 variants", "B")
	var chosen: Array = []
	for o in page.options_of("003 variants"):
		chosen.append("%s=%s" % [o["id"], o["chosen"]])
	_say("option_chosen", ",".join(chosen))
	_say("badge_variants_after_choice", ",".join(page.badges_of("003 variants")))
	page.choose_option("003 variants", "A")
	chosen = []
	for o in page.options_of("003 variants"):
		chosen.append("%s=%s" % [o["id"], o["chosen"]])
	_say("radio_replaces", ",".join(chosen))
	page.toggle("003 variants")
	_say("variants_enabled", page.is_enabled("003 variants"))

	# 4. Toggle and reorder: the up button, and a drop below another row.
	page.toggle("002 beta")
	_say("beta_off", page.is_enabled("002 beta"))
	page.toggle("002 beta")
	page.move_up("002 beta")
	_say("order_up", _names(page))
	page.drop_mod("001 alpha", "003 variants", true)
	_say("order_drop_after", _names(page))
	page.drop_mod("004 gamma", "002 beta", false)
	_say("order_drop_before", _names(page))
	var rows_ok := true
	for n in page.names():
		rows_ok = rows_ok and page.row_node(n) != null
	_say("rows_drawn", rows_ok)
	# The drag handlers a mouse would reach: a row can be dragged, and can take a drop from another.
	var row: Control = page.row_node("001 alpha")
	var drag: Variant = page._get_drag(Vector2.ZERO, "001 alpha")
	_say("drag_data", drag)
	_say("can_drop_other", page._can_drop(Vector2.ZERO, drag, "002 beta", page.row_node("002 beta")))
	_say("cannot_drop_on_self", not page._can_drop(Vector2.ZERO, drag, "001 alpha", row))
	await _settled(page)
	_say("conflicts_shown", "count=%d" % page.conflict_count())

	# 5. Refresh picks up a new mod in the folder.
	_write(_mods_dir.path_join("000 zero/Override/zero.tga"), "z")
	page.refresh()
	await _settled(page)
	_say("refresh_new", "%s badges=%s" % [_names(page), ",".join(page.badges_of("000 zero"))])

	# 6. Apply: New Game and Load are greyed while it runs; the empty install gives an empty cache.
	_say("before_apply", "needed=%s status=%s" % [page.apply_needed(), page.status_text()])
	page.apply()
	_say("apply_busy", "busy=%s new_enabled=%s load_enabled=%s" % [page.is_busy(), title.item_enabled("new"), title.item_enabled("load")])
	_say("close_refused_while_busy", "page=%s" % [(func() -> String:
		title.close_pages()
		return title.page()).call()])
	await _settled(page)
	_say("after_apply", "needed=%s status=%s busy=%s new_enabled=%s says=%s" % [page.apply_needed(), page.status_text(), page.is_busy(), title.item_enabled("new"), page.message_text().begins_with("Applied")])
	_say("badge_zero_after_apply", ",".join(page.badges_of("000 zero")))
	page.cancel()
	_say("cancel_when_idle_is_nothing", not page.is_busy())

	# 7. Any change makes it stale again, and putting it back clears that.
	page.toggle("001 alpha")
	_say("stale_after_toggle", "needed=%s" % page.apply_needed())
	page.toggle("001 alpha")
	_say("stale_cleared_by_undo", "needed=%s" % page.apply_needed())
	await _settled(page)

	# 8. A readme is shown as plain text.
	page.select("004 gamma")
	await _frames(2)
	var readme_button := page.find_child("readme_readme_txt", true, false) as Button
	_say("readme_button", readme_button != null)
	if readme_button != null:
		readme_button.pressed.emit()
		await _frames(2)
		var shown := page.find_child("ReadmeText", true, false) as Label
		_say("readme_text", shown.text if shown != null else "")

	# 9. Play with mods: the applied set with its assets is the content when the switch is on.
	_say("profile_off", "profile='%s'" % title.profile)
	page.set_play_with_mods(true)
	_say("profile_on", "profile='%s' note=%s" % [title.profile, "Play with mods is on" in title.message_text()])
	page.set_play_with_mods(false)
	_say("profile_off_again", "profile='%s'" % title.profile)
	# Nothing applied any more: the switch is on, the game keeps the configured content, and says so.
	DirAccess.remove_absolute(_work.path_join("cache/mods/resolved/APPLIED"))
	page.set_play_with_mods(true)
	_say("profile_on_unapplied", "profile='%s' note=%s" % [title.profile, "Play with mods is on" in title.message_text()])
	page.set_play_with_mods(false)

	# 10. The menu note: a stale set shows on the Mods item; closing keeps the model.
	page.toggle("002 beta")
	title.close_pages()
	_say("closed", "page='%s' mods_sub=%s" % [title.page(), title.item_sub("mods")])

	# 11. A slow scan: two zips are unpacked (the test hook makes each checkpoint of the archive tool
	# wait), so the progress strip, its step line, the bar and Cancel can be watched. Nothing here
	# touches the game or the player's folders: the work folder only.
	title.activate("mods")
	page = title.mods_page
	page.plan_delay = 0.0
	await _settled(page)
	_zip(_mods_dir.path_join("010 pack one.zip"), "Override/p1.tga", "p1")
	_zip(_mods_dir.path_join("011 pack two.zip"), "Override/p2.tga", "p2")
	mods.set_test_scan_delay(400)
	page.refresh()
	_say("strip_at_start", "job=%s strip=%s cancel=%s" % [page.job(), page.strip_visible(), page.cancel_visible()])
	var seen := await _watch_job(page, 30000)
	_say("scan_steps", "unpacking=%s counted=%s detail=%s" % [seen["unpacking"], seen["counted"], seen["detail"]])
	_say("scan_bar", "monotonic=%s max=%s" % [seen["monotonic"], seen["max"] > 0.0])
	_say("scan_ended", "job='%s' strip=%s names=%s" % [page.job(), page.strip_visible(), "010 pack one.zip" in _names(page)])
	_say("scan_message_clear", page.message_text() == "")

	# 11a. Mods that wait for the .7z/.rar tool: a notice above the list, whose button copies the
	# command; none without them. The model is given, as this system has the tool.
	_say("unpacker_none", page.find_child("UnpackerNotice", true, false) == null)
	var copied: Array = []
	page.copy_text = func(text: String) -> void: copied.append(text)
	page.model["unpacker"] = {"mods": ["a", "b"], "text": "2 mods wait.", "command": "install it"}
	page._render()
	var notice: Node = page.find_child("UnpackerNotice", true, false)
	notice.find_child("copy_unpacker", true, false).pressed.emit()
	_say("unpacker_notice", "first=%s command=%s copied=%s" % [notice.get_index() == 0, notice.find_child("UnpackerCommand", true, false).text, copied])
	page.model["unpacker"] = {"mods": ["a"], "text": "1 mod waits.", "command": null}
	page._render()
	_say("unpacker_no_command", page.find_child("copy_unpacker", true, false) == null)
	page.model["unpacker"] = null
	page._render()

	# 11b. Cancel in the middle of an unpacking: the old list stays and no .partial is left behind.
	# The archive tool is held at its checkpoint until the cancel (which releases it): waiting a
	# number of frames for the unpacking to show missed it on a loaded machine.
	_rm_rf(_work.path_join("cache/mods/extract"))
	mods.set_test_scan_hold(true)
	page.refresh()
	# The strip of the scan before ended full; this one starts empty, before its first reading.
	_say("strip_starts_empty", "strip=%s step=%s detail='%s' fill=%s" % [page.strip_visible(), page.progress_text(), page.detail_text(), page.meter_fill()])
	var unpacking_by := Time.get_ticks_msec() + 60000
	while Time.get_ticks_msec() < unpacking_by:
		await get_tree().process_frame
		if "Unpacking" in page.progress_text():
			break
	_say("cancel_sees_unpacking", "Unpacking" in page.progress_text())
	page.cancel()
	_say("cancelling_text", page.progress_text())
	await _settled(page)
	_say("cancelled", "job='%s' strip=%s says=%s partial=%s" % [page.job(), page.strip_visible(), page.message_text().begins_with("Cancelled"), _has_partial()])
	mods.set_test_scan_delay(0)
	page.refresh()
	await _settled(page)
	_say("rescan_after_cancel", "strip=%s names=%s" % [page.strip_visible(), "011 pack two.zip" in _names(page)])

	# 11b2. Asked for while the rescan runs (the title does, after a patch download): it waits, then applies.
	page.refresh()
	page.apply_when_ready()
	_say("apply_waits", "job=%s" % page.job())
	while page.job() == "refresh":
		await get_tree().process_frame
	await get_tree().process_frame
	_say("apply_follows", "job=%s" % page.job())
	await _settled(page)
	_say("apply_followed", "ok=%s" % page.last_apply_ok())

	# 11c. Apply shows its steps too (the zips are unpacked again, slowly, as part of resolving).
	_rm_rf(_work.path_join("cache/mods/extract"))
	mods.set_test_scan_delay(250)
	page.apply()
	_say("apply_strip", "strip=%s cancel=%s" % [page.strip_visible(), page.cancel_visible()])
	seen = await _watch_job(page, 60000)
	_say("apply_steps", "unpacking=%s counted=%s" % [seen["unpacking"], seen["counted"]])
	_say("apply_ended", "busy=%s strip=%s says=%s" % [page.is_busy(), page.strip_visible(), page.message_text().begins_with("Applied")])
	mods.set_test_scan_delay(0)
	page.toggle("002 beta")
	title.close_pages()
	title.queue_free()
	await _frames(2)

	# 12. The menu does not wait for the start-up scan: a second launch with the cache cleared and a
	# slow archive tool. The menu arms while the scan runs, says so on its status line and on the Mods
	# item, New Game stays usable, and the Mods page opened meanwhile shows the same scan.
	# Two races made this flaky under load, both fixed here. The toggle above lets the dropped page
	# start a plan on the first controller, which unpacks the archives again: run alongside, it could
	# refill the cache after it was cleared, so the start-up scan had nothing to unpack and ended
	# before the menu armed. Wait for that job to end first. And the archive tool is held at its
	# checkpoint (not slowed by a fixed delay) until the page has been checked, so the scan cannot
	# end before the test has looked, however busy the machine is.
	var idle_by := Time.get_ticks_msec() + 60000
	while String(mods.poll()["state"]) == "running" and Time.get_ticks_msec() < idle_by:
		await get_tree().process_frame
	_say("first_controller_idle", String(mods.poll()["state"]) != "running")
	_rm_rf(_work.path_join("cache/mods/extract"))
	var mods2: Object = ClassDB.instantiate("CotoroidMods")
	mods2.config_file = _config
	mods2.set_test_scan_hold(true)
	var title2 := _title(mods2)
	var scan_seen_at_arm := false
	var line := ""
	var sub := ""
	var armed_seen := false
	var deadline := Time.get_ticks_msec() + 60000
	while Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
		if not title2.is_armed():
			continue
		if not armed_seen:
			armed_seen = true
			scan_seen_at_arm = title2.mods_scan_running()
		# The line gets its count once the scan has listed the folder, which can be after the
		# menu arms: read it then, while the held scan still runs.
		if not title2.mods_scan_running():
			break
		line = title2.mods_status_text()
		sub = title2.item_sub("mods")
		if line.contains("("):
			break
	_say("armed_while_scanning", "armed=%s scanning=%s" % [title2.is_armed(), scan_seen_at_arm])
	_say("startup_line", "%s sub=%s new_enabled=%s load_enabled=%s" % [line.substr(0, 21), sub, title2.item_enabled("new"), title2.item_enabled("load")])
	title2.activate("mods")
	var page2: Node = title2.mods_page
	page2.plan_delay = 0.0
	_say("page_adopts_scan", "job=%s strip=%s" % [page2.job(), page2.strip_visible()])
	mods2.set_test_scan_hold(false)
	await _settled(page2)
	_say("scan_finished", "scanning=%s job='%s' strip=%s names=%d" % [title2.mods_scan_running(), page2.job(), page2.strip_visible(), page2.names().size()])
	title2.close_pages()
	_say("after_scan", "line='%s' sub=%s" % [title2.mods_status_text(), title2.item_sub("mods")])

	# 13. A .7z mod on a system without the tool that opens it: hidden from this process for one
	# rescan, the adapter reports it and the page shows the notice; found again, a rescan clears it.
	_write(_mods_dir.path_join("012 packed.7z"), "not opened")
	var hidden := "SystemRoot" if OS.get_name() == "Windows" else "PATH"
	var kept := OS.get_environment(hidden)
	OS.set_environment(hidden, _work.path_join("nowhere"))
	title2.activate("mods")
	page2 = title2.mods_page
	page2.plan_delay = 0.0
	page2.refresh()
	await _settled(page2)
	OS.set_environment(hidden, kept)
	_say("tool_missing", "mods=%s notice=%s" % [page2.model["unpacker"]["mods"], page2.find_child("UnpackerNotice", true, false) != null])
	DirAccess.remove_absolute(_mods_dir.path_join("012 packed.7z"))
	page2.refresh()
	await _settled(page2)
	_say("tool_not_needed", "notice=%s" % (page2.find_child("UnpackerNotice", true, false) != null))
	title2.queue_free()
	await _frames(2)
	get_tree().quit(0)


# ---- helpers for the slow-scan sections ----

func _zip(path: String, entry: String, body: String) -> void:
	var z := ZIPPacker.new()
	z.open(path)
	z.start_file(entry)
	z.write_file(body.to_utf8_buffer())
	z.close_file()
	z.close()


func _rm_rf(path: String) -> void:
	if not DirAccess.dir_exists_absolute(path):
		return
	for sub in DirAccess.get_directories_at(path):
		_rm_rf(path.path_join(sub))
	for f in DirAccess.get_files_at(path):
		DirAccess.remove_absolute(path.path_join(f))
	DirAccess.remove_absolute(path)


func _has_partial() -> bool:
	var dir := _work.path_join("cache/mods/extract")
	for sub in DirAccess.get_directories_at(dir):
		if sub.ends_with(".partial"):
			return true
	return false


# Watches a running job frame by frame until the page is settled: which steps it showed, whether the
# count in "(n of N)" showed, the detail line, and whether the bar only ever grew.
func _watch_job(page: Node, limit_ms: int) -> Dictionary:
	var seen := {"unpacking": false, "counted": false, "detail": false, "monotonic": true, "max": 0.0}
	var last := 0.0
	var start := Time.get_ticks_msec()
	while not page.settled() and Time.get_ticks_msec() - start < limit_ms:
		await get_tree().process_frame
		if not page.strip_visible():
			continue
		var step: String = page.progress_text()
		if "Unpacking" in step:
			seen["unpacking"] = true
			if page.detail_text() != "":
				seen["detail"] = true
		if " of " in step and step.ends_with(")"):
			seen["counted"] = true
		var fill: float = page.meter_fill()
		# The scan stage (checking, unpacking, reading) is one counted bar that must not fall; the listing
		# before it and the later stages, which sweep or count anew, are left out.
		var scan_stage := step.begins_with("Checking") or step.begins_with("Unpacking") or step.begins_with("Reading")
		if scan_stage:
			if fill + 0.0001 < last:
				seen["monotonic"] = false
			last = fill
		seen["max"] = maxf(float(seen["max"]), fill)
	await _frames(2)
	return seen
