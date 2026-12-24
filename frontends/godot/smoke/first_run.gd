# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the first-run screen (scripts/first_run.gd) and the Game files page
# (scripts/game_files_page.gd): the pages are walked with a stand-in setup that answers like
# CotoroidSetup, so no game files are needed, and the real CotoroidSetup is asked once whether a
# machine with nothing configured needs the setup (under a throw-away --setup-root). One
# `first_run: name=value` line per observation.
#   godot --headless --path frontends/godot res://smoke/first_run.tscn -- --setup-root=<empty temp dir> --first-run
extends Node

const FIRST_RUN := preload("res://scripts/first_run.gd")
const GAME_FILES_PAGE := preload("res://scripts/game_files_page.gd")
const TITLE := preload("res://scripts/title.gd")


class FakeSetup:
	extends RefCounted
	var chosen := false
	## K1CP is in the game folder (the player ran its installer); how often the folders were read.
	var k1cp_in := false
	var looks := 0
	var built_games: Array = []
	var imported_paths := PackedStringArray()
	var import_polls := 0
	## The override summary; the empty case sets {"present": true, "total": 0}.
	var override := {"present": true, "used": 12, "ignored_by_game": 3, "unsupported": 2, "in_subfolders": 1, "long_names": 1, "case_duplicates": 0, "total": 18}
	## No original save found.
	var no_saves := false

	func needs_setup() -> bool:
		return true

	func requirements() -> Dictionary:
		return {"windows": true, "bits64": true, "data_root": "X:/Cotoroid", "saves_dir": "X:/Saves", "identities_note": ""}

	func scan() -> Dictionary:
		return {"candidates": [
			{"path": "C:/Games/KotOR", "found_by_text": "Steam library C:/Games", "check": {"ok": true},
				"identity": {"edition": "Steam", "language": "English", "k1cp": {"state": "missing"}}},
			{"path": "D:/GOG/KotOR", "found_by_text": "GOG", "check": {"ok": true},
				"identity": {"edition": null, "language": "French", "k1cp": {"state": "found", "version": "1.10.0", "hotfix": "1.10.1"}}},
		], "suggested": 1}

	func pick_folder(path: String) -> Dictionary:
		if path.contains("bad"):
			return {"error": "missing chitin.key"}
		return {"path": path, "found_by_text": "Picked by hand", "check": {"ok": true}, "identity": {"edition": null, "language": null, "k1cp": {"state": "missing"}}}

	func choose(path: String) -> Dictionary:
		chosen = true
		return {"chosen": true, "root": path}

	func install() -> Dictionary:
		return {"chosen": chosen, "root": "C:/Games/KotOR", "found_by_text": "Steam", "edition": "Steam", "profile": "k1-vanilla"}

	func setup_patches() -> Dictionary:
		looks += 1
		var k1 := {"patch": "k1cp", "title": "K1CP", "url": "https://deadlystream.com/files/file/1258-kotor-1-community-patch/",
			"state": "installed" if k1cp_in else "missing", "version": "1.10.1" if k1cp_in else null, "why": "Fixes many bugs."}
		if takes_download:
			k1["add"] = not k1cp_in
			k1["by_cotoroid"] = k1cp_in
		var games: Array = [{"game": "k1", "title": "KotOR I", "root": "C:/Games/KotOR", "problem": null, "patches": [k1]}]
		games.append_array(k2_games())
		var missing := 0
		var blocked := false
		for g in games:
			blocked = blocked or g["problem"] != null
			for p in g["patches"]:
				if p["state"] != "installed":
					missing += 1
		return {"games": games, "missing": missing, "blocked": blocked}

	## K1CP comes from its download, as on Linux; the files given, and how that job ends.
	var takes_download := false
	var added: Array = []
	var add_end := "done"
	var add_polls := 0

	func add_patch(patch: String, files: PackedStringArray) -> bool:
		added.append([patch, files])
		add_polls = 2
		return true

	func k2_games() -> Array:
		return []

	func built(game: String) -> Dictionary:
		built_games.append(game)
		return {}

	func paths_file() -> String:
		return "X:/Cotoroid/config/paths.toml"

	func override_summary() -> Dictionary:
		return override

	func space() -> Dictionary:
		return {"cache_root": "X:/Cotoroid/caches", "free_bytes": 5 << 30, "estimate_bytes": 30 << 30, "enough": false, "known": true}

	## How the next game data build ends ("done", "cancelled"); how many were started.
	var build_end := "done"
	var builds := 0
	var k1_polls := 0

	func start_build() -> bool:
		builds += 1
		k1_polls = 2
		return true

	func cancel() -> void:
		pass

	func poll() -> Dictionary:
		if add_polls > 0:
			add_polls -= 1
			if add_polls > 0:
				return {"state": "running", "step": "Working"}
			k1cp_in = add_end == "done"
			return {"state": add_end, "message": "" if k1cp_in else "K1CP was not applied: not K1CP", "result": {}}
		if k1_polls > 0:
			k1_polls -= 1
			return {"state": "running" if k1_polls > 0 else build_end, "step": "Working", "result": {}}
		if import_polls > 0:
			import_polls -= 1
			return {"state": "done", "result": {"imported": [{"path": imported_paths[0], "name": "KotOR 000003 Before the boss", "file": "x.cotsav", "not_applied": 2}],
				"failed": [{"path": "p", "name": "KotOR 000001 QUICKSAVE", "reason": "SAVEGAME.sav: bad header"}], "skipped": []}}
		return {"state": "idle"}

	func original_saves() -> Dictionary:
		if no_saves:
			return {"folders": [{"path": "C:/Games/KotOR/saves", "source": "game_folder", "exists": false}], "notes": [], "saves": []}
		var done := not imported_paths.is_empty()
		return {"folders": [{"path": "C:/Games/KotOR/saves", "source": "game_folder", "exists": true}], "notes": [], "saves": [
			{"path": "C:/Games/KotOR/saves/000003 - Game2", "folder_name": "000003 - Game2", "name": "Before the boss", "area": "Test Plaza", "module": "syn_m02aa",
				"time_played_seconds": 22000, "kind": "game", "readable": true, "reason": "", "import_name": "KotOR 000003 Before the boss", "imported": done},
			{"path": "C:/Games/KotOR/saves/000002 - AUTOSAVE", "folder_name": "000002 - AUTOSAVE", "name": "Autosave", "area": "Test Ship", "module": "syn_m01aa",
				"time_played_seconds": 1500, "kind": "auto", "readable": true, "reason": "", "import_name": "KotOR 000002 Autosave", "imported": true},
			{"path": "C:/Games/KotOR/saves/000001 - QUICKSAVE", "folder_name": "000001 - QUICKSAVE", "name": "Quicksave", "area": "", "module": "",
				"time_played_seconds": 0, "kind": "quick", "readable": false, "reason": "SAVEGAME.sav: bad header", "import_name": "KotOR 000001 Quicksave", "imported": false},
		]}

	func start_import(paths: PackedStringArray) -> bool:
		imported_paths = paths
		import_polls = 1
		return true

	func last_error() -> String:
		return ""

	func game_files() -> Dictionary:
		return {"root": "C:/Games/KotOR", "found_by_text": "Steam", "edition": "Steam", "language": "English", "k1cp": {"state": "missing", "via": null},
			"profile": "k1-vanilla", "cache_root": "X:/Cotoroid/caches", "still_valid": true,
			"override": {"present": true, "used": 12, "ignored_by_game": 3},
			"unused": {"unsupported": [{"name": "weird.xyz", "size": 3, "type": "xyz"}], "in_subfolders": [], "long_names": [], "case_duplicates": [["A.tga", "a.TGA"]]},
			"report": "Cotoroid game files report\n  weird.xyz [xyz] 3 bytes\n"}

	func rescan() -> Dictionary:
		return game_files()

	func cache_size() -> Dictionary:
		return {"exists": true, "bytes": 3 << 30}


func _say(name: String, value: Variant) -> void:
	print("first_run: %s=%s" % [name, value])


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	# The real adapter, on a machine with nothing configured.
	if ClassDB.class_exists("CotoroidSetup"):
		var real: Object = ClassDB.instantiate("CotoroidSetup")
		_say("real_needs_setup", real.needs_setup())
		_say("real_reason", real.reason())
		_say("real_requirements_windows", real.requirements().get("windows"))
	else:
		_say("real_needs_setup", "no adapter")
	# The screen, on the stand-in.
	var fake := FakeSetup.new()
	var screen: Control = FIRST_RUN.new()
	add_child(screen)
	var opened: Array = []
	var urls: Array = []
	screen.open_url = func(url: String) -> void: urls.append(url)
	screen.setup_with(fake, null)
	_say("step_welcome", screen.current_step())
	# A pad: the primary button has the focus, and A on it advances the step.
	for i in 3:
		await get_tree().process_frame
	_expect("welcome_focus_button", get_viewport().gui_get_focus_owner() is Button, true)
	for pressed in [true, false]:
		var press := InputEventJoypadButton.new()
		press.button_index = JOY_BUTTON_A
		press.pressed = pressed
		Input.parse_input_event(press)
		await get_tree().process_frame
	await get_tree().process_frame
	_expect("pad_a_advances_welcome", screen.current_step() == "find", true)
	if screen.current_step() == "welcome":
		screen.advance()
	_say("step_find", screen.current_step())
	await _quit_question(screen, fake)
	for i in 4:
		await get_tree().process_frame
	_say("candidates", screen.candidate_count())
	_say("summary_0", FIRST_RUN.candidate_summary(fake.scan()["candidates"][0]))
	_say("summary_1", FIRST_RUN.candidate_summary(fake.scan()["candidates"][1]))
	screen.pick_folder("D:/bad")
	_say("candidates_after_bad_pick", screen.candidate_count())
	screen.pick_folder("E:/Picked")
	_say("candidates_after_pick", screen.candidate_count())
	screen.choose_candidate(0)
	_say("chosen", fake.chosen)
	_expect("step_patches", screen.current_step(), "patches")
	_expect("patches_intro", _has_label(screen, "K1CP: not installed"), true)
	_expect("patches_no_ready_line", screen.find_child("patches_ready", true, false) == null, true)
	_expect("patches_intro_missing", FIRST_RUN.patches_intro(fake.setup_patches()).contains("Install the missing one now"), true)
	await _shot(screen, "first-run-patches-missing")
	var open := screen.find_child("open_k1cp", true, false) as Button
	_expect("has_open_k1cp", open != null and open.text == "Get K1CP", true)
	if open != null:
		open.pressed.emit()
	_expect("opened_url", urls, ["https://deadlystream.com/files/file/1258-kotor-1-community-patch/"])
	var copied_folders: Array = []
	screen.copy_text = func(text: String) -> void: copied_folders.append(text)
	var copy := screen.find_child("copy_folder_k1", true, false) as Button
	if copy != null:
		copy.pressed.emit()
	_expect("copied_folder", copied_folders, ["C:/Games/KotOR"])
	_expect("continue_without", (screen.find_child("continue_button", true, false) as Button).text, "Continue without it")
	_expect("no_download_button", screen.find_child("add_k1cp", true, false) == null, true)
	# On Linux Cotoroid applies K1CP from its download: no installer, no folder to copy.
	fake.takes_download = true
	screen.refresh_patches_now()
	_expect("linux_add_button", screen.find_child("add_k1cp", true, false) != null and screen.find_child("open_k1cp", true, false) != null, true)
	_expect("linux_no_installer_steps", screen.find_child("copy_folder_k1", true, false) == null and screen.find_child("installed_button", true, false) == null, true)
	await _shot(screen, "first-run-patches-linux")
	fake.add_end = "failed"
	screen.add_download(PackedStringArray(["C:/Downloads/wrong.zip"]))
	await _until_idle(screen)
	_expect("linux_add_failed", _has_label(screen, "K1CP was not applied: not K1CP") and _has_label(screen, "K1CP: not installed"), true)
	fake.add_end = "done"
	screen.add_download(PackedStringArray(["C:/Downloads/K1.zip", "C:/Downloads/fix.zip"]))
	await _until_idle(screen)
	_expect("linux_added", fake.added[1], ["k1cp", PackedStringArray(["C:/Downloads/K1.zip", "C:/Downloads/fix.zip"])])
	_expect("linux_applied", _has_label(screen, "K1CP: applied by Cotoroid (1.10.1)") and screen.find_child("add_k1cp", true, false) == null, true)
	_expect("linux_goes_on", (screen.find_child("continue_button", true, false) as Button).text, "Continue")
	_expect("linux_not_in_the_folder", FIRST_RUN.installed_patch_titles(fake.setup_patches()), [])
	await _shot(screen, "first-run-patches-linux-in")
	fake.takes_download = false
	fake.k1cp_in = false
	screen.refresh_patches_now()
	# The player runs K1CP's installer: the page notices it by itself, without a click.
	fake.k1cp_in = true
	var looks_before := fake.looks
	for i in 240:
		await get_tree().process_frame
		if _has_label(screen, "K1CP: installed (1.10.1)"):
			break
	_expect("looked_again", fake.looks > looks_before, true)
	_expect("noticed_install", _has_label(screen, "K1CP: installed (1.10.1)"), true)
	# Everything in: the page says so and asks for nothing.
	_expect("patches_ready_line", _has_label(screen, "K1CP is installed"), true)
	_expect("patches_nothing_to_install", _has_label(screen, FIRST_RUN.patches_intro(fake.setup_patches())) and FIRST_RUN.patches_intro(fake.setup_patches()).contains("You have nothing to install: choose Continue."), true)
	_expect("patches_no_copy_when_in", screen.find_child("copy_folder_k1", true, false) == null, true)
	_expect("patches_no_installed_button_when_in", screen.find_child("installed_button", true, false) == null, true)
	var all_in := {"games": [{"patches": [{"title": "K1CP", "state": "installed"}]}, {"patches": [{"title": "TSLRCM", "state": "installed"}, {"title": "K2CP", "state": "unknown_version"}]}], "missing": 0, "blocked": false}
	_expect("patches_ready_three", FIRST_RUN.patches_ready_text(all_in), "K1CP, TSLRCM and K2CP are installed")
	all_in["blocked"] = true
	_expect("patches_blocked_not_ready", FIRST_RUN.patches_ready_text(all_in) == "" and not FIRST_RUN.patches_intro(all_in).contains("nothing to install"), true)
	await _shot(screen, "first-run-patches-in")
	_expect("continue_after_install", (screen.find_child("continue_button", true, false) as Button).text, "Continue")
	_expect("state_text_waiting", FIRST_RUN.patch_state_text({"state": "waiting"}), "not installed (install TSLRCM first)")
	screen.advance()
	_say("step_mods", screen.current_step())
	_expect("step_mods", screen.current_step(), "mods")
	# Mods: what is read and how many skipped; the breakdown only on request.
	_expect("mods_read", _has_label(screen, "12 files from your patches and mods are in use in Cotoroid"), true)
	_expect("mods_in_use_one", FIRST_RUN.mods_in_use_text(1), "1 file from your patches and mods is in use in Cotoroid")
	await _shot(screen, "first-run-mods")
	_expect("mods_title", _has_label(screen, "PATCHES AND MODS IN YOUR GAME FOLDER"), true)
	_expect("mods_source_names_patch", _has_label(screen, "From K1CP and any mods you have added."), true)
	_expect("source_without_patch", FIRST_RUN.override_source_text([]), "From the mods you have added.")
	_expect("patch_titles_k1_only", FIRST_RUN.installed_patch_titles({"games": [{"game": "k1", "patches": [{"title": "K1CP", "state": "unknown_version"}]}, {"game": "k2", "patches": [{"title": "TSLRCM", "state": "installed"}]}]}), ["K1CP"])
	_expect("mods_skipped", _has_label(screen, "3 files are skipped."), true)
	_expect("mods_no_breakdown_yet", _has_label(screen, "Types Cotoroid does not read"), false)
	var detail := screen.find_child("skipped_detail", true, false) as Button
	_expect("mods_detail_button", detail != null, true)
	if detail != null:
		detail.pressed.emit()
	_expect("mods_breakdown", _has_label(screen, "Types Cotoroid does not read") and _has_label(screen, "In subfolders (not read)"), true)
	_expect("mods_detail_button_gone", screen.find_child("skipped_detail", true, false) == null, true)
	screen.advance()
	# The original saves: one to import, one already imported, one unreadable (listed with its reason).
	_expect("step_saves", screen.current_step(), "saves")
	_expect("save_count", screen.save_count(), 3)
	# Nothing ticked: the main button imports all that can be.
	var all_button := screen.find_child("import_all", true, false) as Button
	_expect("import_all_button", all_button != null and all_button.text == "Import all 1 save", true)
	_expect("importable", screen.importable_saves(), PackedStringArray(["C:/Games/KotOR/saves/000003 - Game2"]))
	_expect("saves_summary", FIRST_RUN.saves_summary(fake.original_saves()["saves"]), "3 saves found: 1 can be imported, 1 already imported, 1 cannot be read.")
	_expect("unreadable_reason_shown", _has_label(screen, "Cannot be read: SAVEGAME.sav: bad header"), true)
	screen.select_save("C:/Games/KotOR/saves/000002 - AUTOSAVE", true)
	screen.select_save("C:/Games/KotOR/saves/000001 - QUICKSAVE", true)
	_expect("not_importable_ignored", screen.selected_saves().size(), 0)
	screen.select_save("C:/Games/KotOR/saves/000003 - Game2", true)
	_expect("selected", screen.selected_saves(), PackedStringArray(["C:/Games/KotOR/saves/000003 - Game2"]))
	_expect("import_button", screen.find_child("import_button", true, false) != null, true)
	await _shot(screen, "first-run-saves")
	screen.import_selected()
	_expect("busy_importing", screen.busy(), true)
	_expect("import_asked", fake.imported_paths, PackedStringArray(["C:/Games/KotOR/saves/000003 - Game2"]))
	await get_tree().process_frame
	await get_tree().process_frame
	_expect("import_done_step", screen.current_step(), "saves")
	_expect("import_count_line", _has_label(screen, "Imported 1 save into Load Game."), true)
	_expect("import_failure_line", _has_label(screen, "KotOR 000001 QUICKSAVE: SAVEGAME.sav: bad header"), true)
	_expect("after_import_all_done", FIRST_RUN.saves_summary(fake.original_saves()["saves"]).contains("2 already imported"), true)
	await _shot(screen, "first-run-saves-imported")
	_expect("format_played", "%s %s" % [FIRST_RUN.format_played(2400), FIRST_RUN.format_played(43500)], "40 min 12 h 05 min")
	screen.advance()
	_say("step_space", screen.current_step())
	_expect("step_space", screen.current_step(), "space")
	await get_tree().process_frame
	# The build cannot be skipped, only started or left for an earlier step; a cancelled one stays here.
	_expect("build_no_skip", screen.find_child("skip_build", true, false) == null, true)
	_expect("build_back", screen.find_child("build_back", true, false) != null, true)
	_expect("build_needed_line", _has_label(screen, "This has to be done once before you can play."), true)
	await _shot(screen, "first-run-build")
	fake.build_end = "cancelled"
	screen.advance()
	# Asked during the build: it goes on behind the question, and its end does not take the focus.
	screen.ask_quit()
	_expect("quit_words_build", _has_label(screen, FIRST_RUN.quit_text("build", true, false)), true)
	for i in 4:
		await get_tree().process_frame
	var held := get_viewport().gui_get_focus_owner()
	_expect("quit_keeps_focus", held != null and held.name == &"quit_stay", true)
	screen.stay()
	await get_tree().process_frame
	await get_tree().process_frame
	held = get_viewport().gui_get_focus_owner()
	_expect("quit_gives_focus_back", held != null and held.name == &"build_button", true)
	_expect("build_cancelled_stays", screen.current_step() == "space" and fake.builds == 1 and fake.built_games.is_empty(), true)
	_expect("build_cancelled_no_skip", screen.find_child("skip_build", true, false) == null, true)
	fake.build_end = "done"
	# Graphics: an integrated card is offered the light preset; the player's change is what is stored.
	var stored: Array = []
	screen.store_preset = func(p: String) -> void: stored.append(p)
	var updates_stored: Array = []
	screen.store_updates = func(on: bool) -> void: updates_stored.append(on)
	screen.gpu_info = {"adapter": "Intel(R) UHD Graphics 770", "vendor": "Intel", "type": 1, "type_name": "integrated", "method": "forward_plus", "driver": "vulkan", "api": "1.3", "headless": false}
	screen.advance()
	for i in 4:
		await get_tree().process_frame
	_expect("build_done", fake.built_games, ["k1"])
	_expect("step_graphics", screen.current_step(), "graphics")
	_expect("recommended_integrated", screen.chosen_preset(), "low")
	_expect("preset_buttons", screen.find_child("preset_ultra", true, false) != null, true)
	await _shot(screen, "first-run-graphics")
	screen.set_preset("medium")
	_expect("changed_preset", screen.chosen_preset(), "medium")
	_expect("not_recommended_warning", _has_label(screen, "Recommended for this card: Low. Medium may run slower or look plainer than it could."), true)
	screen.advance()
	_expect("stored_preset", stored, ["medium"])
	_say("step_done", screen.current_step())
	_expect("step_done", screen.current_step(), "done")
	_expect("done_shows_graphics", _has_label(screen, "Medium"), true)
	_expect("done_shows_mods", _has_label(screen, "Patches and mods in your game folder") and _has_label(screen, "12 files in use, 3 skipped"), true)
	_expect("done_shows_saves", _has_label(screen, "Saved games") and _has_label(screen, "2 of 3 imported"), true)
	var keep := screen.find_child("updates_auto", true, false) as CheckBox
	_expect("done_has_updates_tick", keep != null and keep.text == "Keep Cotoroid up to date automatically", true)
	_expect("updates_tick_on_by_default", keep != null and keep.button_pressed and screen.updates_auto(), true)
	_expect("updates_nothing_stored_yet", updates_stored, [])
	if keep != null:
		keep.button_pressed = false
	_expect("updates_off_stored", updates_stored, [false])
	_expect("updates_off_state", screen.updates_auto(), false)
	screen.set_updates_auto(true)
	_expect("updates_on_stored", updates_stored, [false, true])
	_expect("updates_tick_follows", (screen.find_child("updates_auto", true, false) as CheckBox).button_pressed, true)
	_expect("mods_text_none", FIRST_RUN.mods_text({"present": false}), "None")
	_expect("mods_text_clean", FIRST_RUN.mods_text({"present": true, "total": 1, "used": 1}), "1 file in use")
	_expect("saves_text_none", FIRST_RUN.saves_text({"saves": []}), "None found")
	await _revisits(screen)
	_say("format_bytes", "%s %s %s" % [FIRST_RUN.format_bytes(1 << 31), FIRST_RUN.format_bytes(5 << 20), FIRST_RUN.format_bytes(10)])
	screen.queue_free()
	await get_tree().process_frame
	# The Game files page.
	var holder := VBoxContainer.new()
	holder.set_anchors_preset(Control.PRESET_FULL_RECT)
	add_child(holder)
	var page := GAME_FILES_PAGE.new()
	var copied: Array = []
	page.copy = func(t: String) -> void: copied.append(t)
	fake.imported_paths = PackedStringArray()
	var first: Control = page.build(holder, fake, func() -> void: pass, {"general": func() -> void: pass, "gamefiles": func() -> void: pass})
	await get_tree().process_frame
	await get_tree().process_frame
	_say("page_first", first != null)
	_say("page_root", page.model.get("root"))
	page.copy_report()
	_say("copied", copied.size())
	_say("page_has_unsupported_row", holder.find_children("*", "Label", true, false).any(func(l: Node) -> bool: return (l as Label).text == "weird.xyz"))
	_expect("page_importable", page.importable_saves(), PackedStringArray(["C:/Games/KotOR/saves/000003 - Game2"]))
	_expect("page_import_button", holder.find_child("import_saves", true, false) != null, true)
	_expect("page_unreadable_row", _has_label(holder, "SAVEGAME.sav: bad header"), true)
	await page.import_saves()
	_expect("page_import_asked", fake.imported_paths, PackedStringArray(["C:/Games/KotOR/saves/000003 - Game2"]))
	_expect("page_import_button_gone", holder.find_child("import_saves", true, false) == null, true)
	holder.queue_free()
	await _empty_pages_left_out()
	await _kotor_ii_step()
	await _kotor_ii_turned_on_in_setup()
	await _kotor_ii_added_later()
	await _kotor_ii_patches_on_linux()
	await _game_files_adds_kotor_ii()
	await _game_files_switches_kotor_ii()
	await _title_follows_kotor_ii_switch()
	await _title_hosted_click()
	await _title_offers_kotor_ii_found()
	if _failures.is_empty():
		print("FIRST_RUN_OK")
		get_tree().quit(0)
	else:
		print("FIRST_RUN_FAILED: %s" % ", ".join(_failures))
		get_tree().quit(1)


var _failures: PackedStringArray = []


# The Ready page's lines open their steps, whose Continue comes back to it; choosing the game again
# runs the steps after it. One of them is a real mouse click on the line.
func _revisits(screen: Control) -> void:
	for target in ["mods", "saves", "graphics", "patches"]:
		var line := screen.find_child("revisit_%s" % target, true, false) as Button
		_expect("revisit_%s_line" % target, line != null, true)
		if line == null:
			continue
		line.pressed.emit()
		_expect("revisit_%s_opens" % target, screen.current_step(), target)
		screen.advance()
		_expect("revisit_%s_returns" % target, screen.current_step(), "done")
	# A real click: the line is a button over the whole row.
	var size_before := get_window().size
	get_window().size = Vector2i(1280, 720)
	for i in 3:
		await get_tree().process_frame
	var mods_line := screen.find_child("revisit_mods", true, false) as Button
	if mods_line != null:
		var at := mods_line.get_global_rect().get_center()
		var move := InputEventMouseMotion.new()
		move.position = at
		move.global_position = at
		Input.parse_input_event(move)
		for pressed in [true, false]:
			var click := InputEventMouseButton.new()
			click.button_index = MOUSE_BUTTON_LEFT
			click.pressed = pressed
			click.position = at
			click.global_position = at
			Input.parse_input_event(click)
			await get_tree().process_frame
		await get_tree().process_frame
		_expect("revisit_click_opens_mods", screen.current_step(), "mods")
		var cont := screen.find_child("continue_button", true, false) as Button
		if cont != null:
			cont.pressed.emit()
		_expect("revisit_click_returns", screen.current_step(), "done")
	get_window().size = size_before
	# Another game: the steps after it run again, in order.
	var game := screen.find_child("revisit_find", true, false) as Button
	_expect("revisit_find_line", game != null, true)
	if game != null:
		game.pressed.emit()
		_expect("revisit_find_opens", screen.current_step(), "find")
		for i in 4:
			await get_tree().process_frame
		screen.choose_candidate(0)
		_expect("revisit_find_patches", screen.current_step(), "patches")
		screen.advance()
		_expect("revisit_find_runs_on", screen.current_step(), "mods")
	# A line with nothing behind it is not a button.
	var empty := FakeSetup.new()
	empty.override = {"present": false}
	empty.no_saves = true
	var other: Control = FIRST_RUN.new()
	add_child(other)
	other.setup_with(empty, null)
	other._show_step("done")
	_expect("no_mods_line_button", other.find_child("revisit_mods", true, false) == null, true)
	_expect("no_saves_line_button", other.find_child("revisit_saves", true, false) == null, true)
	other.queue_free()
	await get_tree().process_frame


# An empty override folder and no original saves: both pages are left out, Patches goes on to the space page.
func _empty_pages_left_out() -> void:
	var fake := FakeSetup.new()
	fake.override = {"present": true, "used": 0, "ignored_by_game": 0, "unsupported": 0, "in_subfolders": 0, "long_names": 0, "case_duplicates": 0, "total": 0}
	fake.no_saves = true
	var screen: Control = FIRST_RUN.new()
	add_child(screen)
	screen.setup_with(fake, null)
	screen.advance()
	for i in 4:
		await get_tree().process_frame
	screen.choose_candidate(0)
	_expect("empty_step_patches", screen.current_step(), "patches")
	screen.advance()
	_expect("empty_pages_left_out", screen.current_step(), "space")
	var absent := FakeSetup.new()
	absent.override = {"present": false}
	var second: Control = FIRST_RUN.new()
	add_child(second)
	second.setup_with(absent, null)
	second.advance()
	for i in 4:
		await get_tree().process_frame
	second.choose_candidate(0)
	second.advance()
	_expect("no_override_left_out", second.current_step(), "saves")
	screen.queue_free()
	second.queue_free()
	await get_tree().process_frame



# KotOR II (ADR-0064), behind its switch: a "k2" step after the KotOR I folder offers what was found,
# refuses a partly patched install with the patch problem (nothing stored), stores a good one, and
# the Patches page then lists its patches; a folder that fails its patch check holds Continue. With
# a setup that cannot turn it on, the step does not exist (every other test here).
class FakeSetupK2:
	extends FakeSetup
	var stored := ""
	var tried: Array = []
	var k2_problem: Variant = null

	func k2_enabled() -> bool:
		return true

	func scan_k2() -> Dictionary:
		return {"candidates": [
			{"path": "C:/Games/KotOR2-half", "found_by_text": "Steam", "check": {"ok": true},
				"identity": {"edition": "Steam", "language": "English"}, "patched": false,
				"patches": "partly patched", "patch_problem": "this KotOR II install is partly patched (TSLRCM: 1.8.6; K2CP: not found)"},
			{"path": "C:/Games/KotOR2", "found_by_text": "Steam", "check": {"ok": true},
				"identity": {"edition": "Steam", "language": "English"}, "patched": true,
				"patches": "TSLRCM and K2CP", "patch_problem": null},
		], "suggested": 1}

	func pick_folder_k2(path: String) -> Dictionary:
		if path.contains("kotor1"):
			return {"error": "no swkotor2.exe"}
		return {"path": path, "found_by_text": "Picked by hand", "check": {"ok": true}, "identity": {"edition": null, "language": null}, "patched": false, "patches": "not patched", "patch_problem": null}

	func choose_k2(path: String) -> Dictionary:
		tried.append(path)
		if path.contains("half"):
			return {"error": "this KotOR II install is partly patched (TSLRCM: 1.8.6; K2CP: not found)"}
		stored = path
		return {"chosen": true, "root": path, "profile": "k2-patched"}

	func k2_games() -> Array:
		if stored == "":
			return []
		return [{"game": "k2", "title": "KotOR II", "root": stored, "problem": k2_problem, "patches": [
			{"patch": "tslrcm", "title": "TSLRCM", "url": "u1", "state": "installed", "version": "1.8.6", "why": ""},
			{"patch": "k2cp", "title": "K2CP", "url": "u2", "state": "missing", "version": null, "why": ""}]}]

	func install_k2() -> Dictionary:
		if stored == "":
			return {"chosen": false}
		return {"chosen": true, "root": stored, "profile": "k2-patched", "found_by_text": "Steam"}


# KotOR II added after the first run (ADR-0064 amendment 12): KotOR I is set up, KotOR II is not.
class FakeSetupAddK2:
	extends FakeSetupK2
	var patches_for: Array = []
	var k2_builds := 0
	var build_polls := 0
	var dismissed := false

	func needs_setup() -> bool:
		return false

	var k2_on := true
	var k2_locked := ""
	var k2_refuse := ""
	var k2_lost := ""

	func k2_enabled() -> bool:
		return k2_on

	func k2_setting() -> Dictionary:
		return {"on": k2_on, "can_change": k2_locked == "", "why": k2_locked, "ready": k2_on and stored != "",
			"problem": "no usable install" if k2_on and stored == "" else "", "lost": k2_lost if k2_on else ""}

	func set_k2_enabled(on: bool) -> Dictionary:
		if k2_refuse != "":
			return {"error": k2_refuse}
		k2_on = on
		return k2_setting()

	func game_switch() -> Dictionary:
		return {"available": k2_on and stored != "", "k2_enabled": k2_on, "current": "k1", "other": "k2",
			"other_title": "KotOR II", "profile": "k2-patched", "reason": ""}

	func k2_addable() -> bool:
		return k2_on and stored == ""

	func k2_found() -> Dictionary:
		if not k2_on:
			return {"offer": false, "path": null, "reason": ""}
		if dismissed or stored != "":
			return {"offer": false, "path": null, "reason": "the notice was turned off"}
		return {"offer": true, "path": "C:/Games/KotOR2", "reason": ""}

	func dismiss_k2_found() -> Dictionary:
		dismissed = true
		return {}

	func setup_patches_for(game: String) -> Dictionary:
		patches_for.append(game)
		var games := k2_games()
		return {"games": games, "missing": 1, "blocked": false}

	func space_k2() -> Dictionary:
		return {"cache_root": "X:/Cotoroid/caches", "free_bytes": 50 << 30, "estimate_bytes": 20 << 30, "enough": true, "known": true}

	func start_build() -> bool:
		# Adding KotOR II never builds KotOR I.
		built_games.append("k1-build-started")
		return true

	func start_build_k2() -> bool:
		k2_builds += 1
		build_polls = 1
		return true

	func poll() -> Dictionary:
		if build_polls > 0:
			build_polls -= 1
			return {"state": "done", "result": {}}
		return super.poll()


# KotOR II on Linux (ADR-0061 amendment 12): Steam's native build, TSLRCM's installer under Wine, and
# K2CP taken from its download once TSLRCM is in.
class FakeSetupLinuxK2:
	extends FakeSetupAddK2
	const ROOT := "/home/deck/.local/share/Steam/steamapps/common/Knights of the Old Republic II/steamassets"
	const WINE_ROOT := "Z:\\home\\deck\\.local\\share\\Steam\\steamapps\\common\\Knights of the Old Republic II\\steamassets"
	var tslrcm_in := false
	var k2cp_in := false

	func setup_patches_for(game: String) -> Dictionary:
		patches_for.append(game)
		var state := "installed" if k2cp_in else ("missing" if tslrcm_in else "waiting")
		return {"missing": (0 if tslrcm_in else 1) + (0 if k2cp_in else 1), "blocked": false, "games": [
			{"game": "k2", "title": "KotOR II", "root": ROOT, "installer_root": WINE_ROOT, "wine": true, "problem": null, "patches": [
				{"patch": "tslrcm", "title": "TSLRCM", "url": "u1", "state": "installed" if tslrcm_in else "missing", "version": "1.8.6" if tslrcm_in else null,
					"by_cotoroid": false, "by_download": false, "add": false, "why": "Restores the content cut from KotOR II and fixes many bugs."},
				{"patch": "k2cp", "title": "K2CP", "url": "u2", "state": state, "version": "1.6.3" if k2cp_in else null,
					"by_cotoroid": k2cp_in, "by_download": true, "add": state == "missing", "why": "Fixes bugs that remain with TSLRCM."}]}]}

	func poll() -> Dictionary:
		if add_polls > 0:
			add_polls -= 1
			if add_polls > 0:
				return {"state": "running", "step": "Working"}
			k2cp_in = add_end == "done"
			return {"state": add_end, "message": "" if k2cp_in else "K2CP was not applied: not K2CP", "result": {}}
		return super.poll()


func _kotor_ii_patches_on_linux() -> void:
	var fake := FakeSetupLinuxK2.new()
	fake.stored = FakeSetupLinuxK2.ROOT
	var screen: Control = FIRST_RUN.new()
	add_child(screen)
	screen.add_k2_with(fake)
	screen._show_step("patches")
	await get_tree().process_frame
	var says := func(words: String) -> bool:
		return screen.find_children("*", "Label", true, false).any(func(l: Node) -> bool: return (l as Label).text.contains(words))
	var copied: Array = []
	screen.copy_text = func(text: String) -> void: copied.append(text)
	# TSLRCM first: its installer is a Windows program, and gets the folder as Wine names it.
	_expect("linux_k2_wine_words", says.call("run it with Wine or Protontricks"), true)
	_expect("linux_k2_waits", says.call("K2CP can be added once TSLRCM is in.") and screen.find_child("add_k2cp", true, false) == null, true)
	_expect("linux_k2_installed_button", screen.find_child("installed_button", true, false) != null, true)
	var copy := screen.find_child("copy_folder_k2", true, false) as Button
	_expect("linux_k2_copy_button", copy != null, true)
	if copy != null:
		copy.pressed.emit()
	_expect("linux_k2_copies_wine_path", copied, [FakeSetupLinuxK2.WINE_ROOT])
	await _shot(screen, "linux-k2-tslrcm")
	# TSLRCM in: K2CP is taken from its download, and nothing is left for an installer.
	fake.tslrcm_in = true
	screen.refresh_patches_now()
	var add := screen.find_child("add_k2cp", true, false) as Button
	_expect("linux_k2cp_add", add != null, true)
	_expect("linux_k2cp_no_installer_steps", screen.find_child("copy_folder_k2", true, false) == null and screen.find_child("installed_button", true, false) == null and not says.call("Wine"), true)
	_expect("linux_k2cp_words", says.call("K2CP: choose \"Get K2CP\" and download it"), true)
	await _shot(screen, "linux-k2-k2cp")
	screen._download_patch = ["k2cp", "K2CP"]
	fake.add_end = "failed"
	screen.add_download(PackedStringArray(["/home/deck/Downloads/wrong.zip"]))
	await _until_idle(screen)
	_expect("linux_k2cp_failed", says.call("K2CP was not applied: not K2CP"), true)
	fake.add_end = "done"
	screen.add_download(PackedStringArray(["/home/deck/Downloads/K2CP_v1.6.3.zip"]))
	await _until_idle(screen)
	_expect("linux_k2cp_asked", fake.added[-1], ["k2cp", PackedStringArray(["/home/deck/Downloads/K2CP_v1.6.3.zip"])])
	_expect("linux_k2cp_applied", _has_label(screen, "K2CP: applied by Cotoroid (1.6.3)") and _has_label(screen, "TSLRCM and K2CP are installed"), true)
	screen.advance()
	_expect("linux_k2_goes_on", screen.current_step(), "space")
	screen.queue_free()
	await get_tree().process_frame
	# Both games' downloads at once are named together.
	var both := {"games": [
		{"wine": true, "patches": [{"title": "K1CP", "state": "missing", "by_download": true, "add": true}]},
		{"wine": true, "patches": [{"title": "TSLRCM", "state": "missing"}, {"title": "K2CP", "state": "waiting", "by_download": true}]}], "missing": 3}
	_expect("linux_both_downloads", FIRST_RUN.downloads_text(both).begins_with("K1CP and K2CP: choose \"Get\" beside each"), true)
	_expect("linux_both_by_hand", FIRST_RUN.patches_by_hand(both), 1)


func _kotor_ii_added_later() -> void:
	var fake := FakeSetupAddK2.new()
	var screen: Control = FIRST_RUN.new()
	add_child(screen)
	var left := [0]
	screen.finished.connect(func() -> void: left[0] += 1)
	screen.add_k2_with(fake)
	_expect("add_k2_mode", screen.adding_k2(), true)
	_expect("add_k2_step", screen.current_step(), "k2")
	_expect("add_k2_no_quit_button", screen.find_child("quit_button", true, false) == null, true)
	for i in 4:
		await get_tree().process_frame
	_expect("add_k2_candidates", screen.k2_candidate_count(), 2)
	# Nothing chosen yet: Continue waits, and there is no Skip.
	_expect("add_k2_continue_waits", (screen.find_child("k2_continue", true, false) as Button).disabled, true)
	screen.advance()
	_expect("add_k2_advance_waits", screen.current_step(), "k2")
	# Cancel leaves the screen; nothing was stored.
	(screen.find_child("k2_back", true, false) as Button).pressed.emit()
	_expect("add_k2_cancel_leaves", left[0], 1)
	_expect("add_k2_cancel_stores_nothing", fake.stored, "")
	screen.queue_free()
	await get_tree().process_frame
	# Again, to the end.
	screen = FIRST_RUN.new()
	add_child(screen)
	screen.finished.connect(func() -> void: left[0] += 1)
	screen.add_k2_with(fake)
	for i in 4:
		await get_tree().process_frame
	screen.choose_k2_candidate(1)
	_expect("add_k2_stored", fake.stored, "C:/Games/KotOR2")
	_expect("add_k2_patches", screen.current_step(), "patches")
	_expect("add_k2_patches_for_k2_only", fake.patches_for.has("k2") and fake.looks == 0, true)
	_expect("add_k2_no_k1_folder", screen.find_child("copy_folder_k1", true, false) == null, true)
	_expect("add_k2_k2_folder", screen.find_child("copy_folder_k2", true, false) != null, true)
	screen.advance()
	_expect("add_k2_skips_mods_and_saves", screen.current_step(), "space")
	_expect("add_k2_space_heading", _has_label(screen, "Prepare KotOR II's game data".to_upper()) or _has_label(screen, "Prepare KotOR II's game data"), true)
	(screen.find_child("build_button", true, false) as Button).pressed.emit()
	_expect("add_k2_builds_k2", fake.k2_builds, 1)
	for i in 3:
		await get_tree().process_frame
	_expect("add_k2_added", screen.current_step(), "added")
	_expect("add_k2_built_recorded", fake.built_games, ["k2"])
	_expect("add_k2_no_unbuilt_warning", _has_label(screen, "Its game data is not prepared yet. Once you switch to KotOR II, the main menu offers to prepare it before you play."), false)
	await _shot(screen, "add_k2_added")
	screen.advance()
	_expect("add_k2_finished", left[0], 2)
	screen.queue_free()
	await get_tree().process_frame
	# Build later: the last page says the build is still to come.
	var later := FakeSetupAddK2.new()
	screen = FIRST_RUN.new()
	add_child(screen)
	screen.add_k2_with(later)
	for i in 4:
		await get_tree().process_frame
	screen.choose_k2_candidate(1)
	screen.advance()
	(screen.find_child("skip_build", true, false) as Button).pressed.emit()
	_expect("add_k2_later_added", screen.current_step(), "added")
	_expect("add_k2_later_warns", _has_label(screen, "Its game data is not prepared yet. Once you switch to KotOR II, the main menu offers to prepare it before you play."), true)
	_expect("add_k2_later_built_nothing", later.built_games.is_empty() and later.k2_builds == 0, true)
	screen.queue_free()
	await get_tree().process_frame


# Quit is on every page, Escape opens and closes the question, and only its Quit ends Cotoroid.
func _quit_question(screen: Control, fake: FakeSetup) -> void:
	var quits := [0]
	screen.quit_app = func() -> void: quits[0] += 1
	var button := screen.find_child("quit_button", true, false) as Button
	_expect("quit_button", button != null and button.is_visible_in_tree(), true)
	for pressed_to in [true, false]:
		var key := InputEventKey.new()
		key.keycode = KEY_ESCAPE
		key.physical_keycode = KEY_ESCAPE
		key.pressed = true
		Input.parse_input_event(key)
		for i in 3:
			await get_tree().process_frame
		_expect("escape_quit_question_%s" % pressed_to, screen.quitting(), pressed_to)
		key = key.duplicate()
		key.pressed = false
		Input.parse_input_event(key)
		await get_tree().process_frame
	if button != null:
		button.pressed.emit()
	_expect("quit_asks_first", screen.quitting() and quits[0] == 0, true)
	_expect("quit_words_start", _has_label(screen, FIRST_RUN.quit_text("", fake.chosen, false)), true)
	for i in 2:
		await get_tree().process_frame
	# Over the whole window, so the box is centred and the page under it dimmed.
	var cover := (screen.find_child("QuitQuestion", true, false) as Control).get_global_rect()
	_expect("quit_covers_window", cover, get_viewport().get_visible_rect())
	await _shot(screen, "first-run-quit")
	(screen.find_child("quit_confirm", true, false) as Button).pressed.emit()
	_expect("quit_confirmed", quits[0], 1)
	screen.stay()
	_expect("quit_step_kept", screen.current_step(), "find")
	await get_tree().process_frame


# The Game files page offers "Add KotOR II" only while it can be added.
func _game_files_adds_kotor_ii() -> void:
	var fake := FakeSetupAddK2.new()
	var asked := [0]
	for addable in [true, false]:
		if not addable:
			fake.stored = "C:/Games/KotOR2"
		var holder := VBoxContainer.new()
		add_child(holder)
		var page := GAME_FILES_PAGE.new()
		page.add_k2 = func() -> void: asked[0] += 1
		page.build(holder, fake, func() -> void: pass, {"general": func() -> void: pass, "gamefiles": func() -> void: pass})
		await get_tree().process_frame
		var b := holder.find_child("add_k2", true, false) as Button
		_expect("game_files_add_k2_%s" % addable, b != null, addable)
		if b != null:
			b.pressed.emit()
		holder.queue_free()
		await get_tree().process_frame
	_expect("game_files_add_k2_pressed", asked[0], 1)


# The KotOR II switch of the Game files page: off, then on with "Add KotOR II" under it; a refusal
# puts the tick back; locked, it is dimmed with the reason. It also shows when the page has no
# install to describe.
func _game_files_switches_kotor_ii() -> void:
	var fake := FakeSetupAddK2.new()
	fake.k2_on = false
	var changed := [0]
	var holder := VBoxContainer.new()
	add_child(holder)
	var page := GAME_FILES_PAGE.new()
	page.add_k2 = func() -> void: pass
	page.k2_changed = func() -> void: changed[0] += 1
	page.build(holder, fake, func() -> void: pass, {"general": func() -> void: pass, "gamefiles": func() -> void: pass})
	await get_tree().process_frame
	var box := func() -> CheckBox: return holder.find_child("k2_enabled", true, false) as CheckBox
	_expect("k2_switch_off", box.call() != null and not box.call().button_pressed and not box.call().disabled, true)
	_expect("k2_switch_experimental", _has_label(holder, "KotOR II (experimental)") or _has_label(holder, "KOTOR II (EXPERIMENTAL)"), true)
	_expect("k2_switch_off_no_add", holder.find_child("add_k2", true, false) == null, true)
	box.call().button_pressed = true
	for i in 3:
		await get_tree().process_frame
	_expect("k2_switched_on", fake.k2_on and box.call().button_pressed, true)
	_expect("k2_switched_on_add", holder.find_child("add_k2", true, false) != null, true)
	_expect("k2_switched_on_told", changed[0], 1)
	fake.k2_lost = "D:/Old/KotOR2"
	page._render()
	_expect("k2_lost_said", _has_label(holder, "KotOR II is no longer in D:/Old/KotOR2. Add it again from where it is now; your saves are kept.") and holder.find_child("add_k2", true, false) != null, true)
	fake.k2_lost = ""
	page._render()
	await get_tree().process_frame
	fake.k2_refuse = "cannot write"
	box.call().button_pressed = false
	for i in 3:
		await get_tree().process_frame
	_expect("k2_refused_tick_back", box.call().button_pressed, true)
	_expect("k2_refused_said", _has_label(holder, "cannot write"), true)
	_expect("k2_refused_not_told", changed[0], 1)
	fake.k2_locked = "Set by COTOROID_K2 in the environment."
	page._render()
	await get_tree().process_frame
	_expect("k2_locked", box.call().disabled and _has_label(holder, fake.k2_locked), true)
	page.model = {"error": "no install"}
	page._render()
	await get_tree().process_frame
	_expect("k2_switch_without_install", box.call() != null, true)
	holder.queue_free()
	await get_tree().process_frame


# On the title: Switch game comes and goes with the switch, without a reload.
func _title_follows_kotor_ii_switch() -> void:
	var fake := FakeSetupAddK2.new()
	fake.k2_on = false
	fake.stored = "C:/Games/KotOR2"
	var title: Node = TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.setup_override = fake
	add_child(title)
	for i in 30:
		await get_tree().process_frame
		if title.is_armed():
			break
	var offered := func() -> bool: return title._items.any(func(i: Dictionary) -> bool: return i["id"] == "switch_game")
	_expect("title_k2_off", offered.call(), false)
	for on in [true, false]:
		title.open_page("gamefiles")
		await get_tree().process_frame
		var box := title.find_child("k2_enabled", true, false) as CheckBox
		_expect("title_k2_box_%s" % on, box != null, true)
		if box != null:
			box.button_pressed = on
		for i in 3:
			await get_tree().process_frame
		title.close_pages()
		await get_tree().process_frame
		_expect("title_switch_game_%s" % on, offered.call(), on)
	for p in title.find_children("*", "AudioStreamPlayer", true, false):
		(p as AudioStreamPlayer).stop()
		(p as AudioStreamPlayer).stream = null
	title.queue_free()
	for i in 5:
		await get_tree().process_frame


# The title, with KotOR I set up and a KotOR II found: the card offers it, its button opens the
# screen on KotOR II alone, and "Don't show again" turns the card off.
func _title_offers_kotor_ii_found() -> void:
	var fake := FakeSetupAddK2.new()
	var title: Node = TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.setup_override = fake
	add_child(title)
	for i in 30:
		await get_tree().process_frame
		if title.is_armed():
			break
	_expect("title_k2_found_offered", title.k2_found_offered(), true)
	var card := title.find_child("PatchCard", true, false)
	_expect("title_k2_card", card != null and _has_label(card, "KotOR II found"), true)
	title.add_k2()
	await get_tree().process_frame
	var screen := title.find_child("FirstRun", true, false) as Control
	_expect("title_add_k2_opens", screen != null and screen.adding_k2(), true)
	if screen != null:
		for i in 4:
			await get_tree().process_frame
		(screen.find_child("k2_back", true, false) as Button).pressed.emit()
		await get_tree().process_frame
		await get_tree().process_frame
	_expect("title_add_k2_cancel_closes", title.find_child("FirstRun", true, false) == null, true)
	var off := title.find_child("card_dismiss", true, false) as Button
	_expect("title_k2_card_dismiss", off != null, true)
	if off != null:
		off.pressed.emit()
		await get_tree().process_frame
	_expect("title_k2_dismissed", fake.dismissed and not title.k2_found_offered(), true)
	# The menu music plays by now: stopped first, or its playback can outlive the quit.
	for p in title.find_children("*", "AudioStreamPlayer", true, false):
		(p as AudioStreamPlayer).stop()
		(p as AudioStreamPlayer).stream = null
	title.queue_free()
	for i in 5:
		await get_tree().process_frame


# The step while KotOR II is off: a tick that is off, and Continue without it; ticked, the search
# starts on the same step; a refusal puts the tick back. Back on the page, unticked, it is off again.
func _kotor_ii_turned_on_in_setup() -> void:
	var fake := FakeSetupAddK2.new()
	fake.k2_on = false
	var screen: Control = FIRST_RUN.new()
	add_child(screen)
	screen.setup_with(fake, null)
	screen.advance()
	for i in 4:
		await get_tree().process_frame
	screen.choose_candidate(0)
	_expect("k2_off_step", screen.current_step(), "k2")
	var tick := func() -> CheckBox: return screen.find_child("k2_enabled", true, false) as CheckBox
	_expect("k2_off_tick", tick.call() != null and not tick.call().button_pressed and not tick.call().disabled, true)
	_expect("k2_off_no_search", screen.find_child("k2_candidates", true, false) == null and screen.find_child("choose_folder", true, false) == null, true)
	await _shot(screen, "first-run-k2-off")
	screen.advance()
	_expect("k2_off_goes_on", screen.current_step(), "patches")
	screen._show_step("k2")
	fake.k2_refuse = "cannot write"
	tick.call().button_pressed = true
	for i in 6:
		await get_tree().process_frame
	_expect("k2_setup_refused", not tick.call().button_pressed and _has_label(screen, "cannot write"), true)
	fake.k2_refuse = ""
	tick.call().button_pressed = true
	for i in 6:
		await get_tree().process_frame
	_expect("k2_turned_on", fake.k2_on and tick.call().button_pressed and screen.current_step() == "k2", true)
	_expect("k2_turned_on_searches", screen.k2_candidate_count(), 2)
	_expect("k2_turned_on_no_old_error", _has_label(screen, "cannot write"), false)
	await _shot(screen, "first-run-k2-on")
	tick.call().button_pressed = false
	for i in 6:
		await get_tree().process_frame
	_expect("k2_turned_off_again", not fake.k2_on and screen.find_child("k2_candidates", true, false) == null, true)
	# From the Ready page: the line says Off, and Continue goes back there.
	screen._show_step("done")
	_expect("done_k2_off", _has_label(screen, "Off"), true)
	screen.revisit("k2")
	screen.advance()
	_expect("k2_off_back_to_done", screen.current_step(), "done")
	# Turned on and chosen from there: back on the Ready page, which says the build is still to come.
	var unbuilt := "KotOR II's game data is not prepared yet. Once you switch to KotOR II, the main menu offers to prepare it before you play."
	_expect("done_no_build_note", _has_label(screen, unbuilt), false)
	screen.revisit("k2")
	screen.set_k2(true)
	for i in 6:
		await get_tree().process_frame
	screen.choose_k2_candidate(1)
	_expect("k2_from_done_patches", screen.current_step(), "patches")
	screen.advance()
	_expect("k2_from_done_returns", screen.current_step(), "done")
	_expect("done_build_note", _has_label(screen, unbuilt), true)
	fake.stored = ""
	fake.k2_on = false
	screen.queue_free()
	await get_tree().process_frame
	# It cannot be turned on here: the step is left out.
	fake.k2_locked = "Set by COTOROID_K2 in the environment."
	screen = FIRST_RUN.new()
	add_child(screen)
	screen.setup_with(fake, null)
	screen.advance()
	for i in 4:
		await get_tree().process_frame
	screen.choose_candidate(0)
	_expect("k2_locked_left_out", screen.current_step(), "patches")
	screen.queue_free()
	await get_tree().process_frame


func _kotor_ii_step() -> void:
	var fake := FakeSetupK2.new()
	var screen: Control = FIRST_RUN.new()
	add_child(screen)
	screen.setup_with(fake, null)
	screen.advance()
	for i in 4:
		await get_tree().process_frame
	screen.choose_candidate(0)
	_expect("k2_step", screen.current_step(), "k2")
	for i in 4:
		await get_tree().process_frame
	_expect("k2_candidates", screen.k2_candidate_count(), 2)
	_say("k2_summary_1", FIRST_RUN.k2_summary(fake.scan_k2()["candidates"][1]))
	_expect("k2_problem_shown", _has_label(screen, "this KotOR II install is partly patched (TSLRCM: 1.8.6; K2CP: not found)"), true)
	_expect("k2_unusable_button", (screen.find_child("use_k2_0", true, false) as Button).disabled, true)
	# The refusal also holds when the choice is forced: nothing is stored, the step stays.
	screen.choose_k2_candidate(0)
	_expect("k2_refused_stays", screen.current_step(), "k2")
	_expect("k2_refused_nothing_stored", fake.stored, "")
	screen.pick_folder_k2("E:/kotor1")
	_expect("k2_pick_error_stays", screen.current_step(), "k2")
	screen.pick_folder_k2("E:/Picked2")
	_expect("k2_pick_added", screen.k2_candidate_count(), 3)
	screen.choose_k2_candidate(1)
	_expect("k2_stored", fake.stored, "C:/Games/KotOR2")
	_expect("k2_step_goes_on", screen.current_step(), "patches")
	_expect("k2_patches_listed", _has_label(screen, "TSLRCM: installed (1.8.6)") and screen.find_child("open_k2cp", true, false) != null, true)
	_expect("k2_folder_copy", screen.find_child("copy_folder_k2", true, false) != null, true)
	fake.k2_problem = "part of TSLRCM is missing"
	screen.refresh_patches_now()
	_expect("k2_problem_holds", (screen.find_child("continue_button", true, false) as Button).disabled, true)
	screen.advance()
	_expect("k2_problem_stays", screen.current_step(), "patches")
	fake.k2_problem = null
	screen.refresh_patches_now()
	screen.advance()
	_expect("k2_patches_go_on", screen.current_step(), "mods")
	screen.queue_free()
	await get_tree().process_frame

# The screen as the title hosts it, before the menu is armed: a real mouse click on "Find my game"
# and a real Enter must both reach the screen (the title once swallowed them until armed).
func _title_hosted_click() -> void:
	# A headless window is 64 px square: the button would lie outside it, where no click lands.
	get_window().size = Vector2i(1280, 720)
	var title: Node = TITLE.new()
	title.use_cmdline = false
	title.setup_override = FakeSetup.new()
	add_child(title)
	var screen: Control = null
	for i in 10:
		await get_tree().process_frame
		screen = title.find_child("FirstRun", true, false) as Control
		if screen != null:
			break
	_expect("title_hosts_first_run", screen != null, true)
	if screen == null:
		title.queue_free()
		return
	for i in 3:
		await get_tree().process_frame
	_expect("title_not_armed", title.is_armed(), false)
	var button := screen.find_child("find_button", true, false) as Button
	_expect("title_find_button", button != null, true)
	if button == null:
		title.queue_free()
		return
	var at := button.get_global_rect().get_center()
	var move := InputEventMouseMotion.new()
	move.position = at
	move.global_position = at
	Input.parse_input_event(move)
	await get_tree().process_frame
	for pressed in [true, false]:
		var click := InputEventMouseButton.new()
		click.button_index = MOUSE_BUTTON_LEFT
		click.pressed = pressed
		click.position = at
		click.global_position = at
		Input.parse_input_event(click)
		await get_tree().process_frame
	await get_tree().process_frame
	_expect("title_click_finds", screen.current_step(), "find")
	# The keyboard: Enter on the welcome page's focused button.
	screen._show_step("welcome")
	for i in 3:
		await get_tree().process_frame
	for pressed in [true, false]:
		var key := InputEventKey.new()
		key.keycode = KEY_ENTER
		key.physical_keycode = KEY_ENTER
		key.pressed = pressed
		Input.parse_input_event(key)
		await get_tree().process_frame
	await get_tree().process_frame
	_expect("title_enter_finds", screen.current_step(), "find")
	title.queue_free()
	await get_tree().process_frame


# Waits for the screen's job to end.
func _until_idle(screen: Node) -> void:
	for i in 60:
		if not screen.busy():
			return
		await get_tree().process_frame


func _expect(name: String, got: Variant, want: Variant) -> void:
	var same: bool = typeof(got) == typeof(want) and got == want
	if not same:
		_failures.append(name)
		print("first_run: FAIL %s: got %s, want %s" % [name, str(got), str(want)])


func _has_label(root: Node, text: String) -> bool:
	return root.find_children("*", "Label", true, false).any(func(l: Node) -> bool: return (l as Label).text == text)


# With `-- --shots=<folder>` (a windowed run), saves the screen as <folder>/<name>.png.
func _shot(screen: Control, name: String) -> void:
	var dir := ""
	for a in OS.get_cmdline_user_args():
		if a.begins_with("--shots="):
			dir = a.trim_prefix("--shots=")
	if dir == "" or DisplayServer.get_name() == "headless":
		return
	for i in 3:
		await get_tree().process_frame
	await RenderingServer.frame_post_draw
	var img := get_viewport().get_texture().get_image()
	img.save_png(dir.path_join(name + ".png"))
	print("first_run: shot=%s" % name)
