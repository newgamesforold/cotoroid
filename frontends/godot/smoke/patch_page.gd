# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the community patch notice (scripts/title.gd) and its page
# (scripts/patch_page.gd, ADR-0064 amendment 9, ADR-0061 amendment 8): nothing goes online. The
# page opens the mod's own page in the browser (checked through `open_url`) and shows the game
# folder for the patch's own installer, for K1CP, TSLRCM and K2CP alike; no button downloads
# anything, and only a notice that says `add` (K1CP on Linux) takes an archive. A stand-in
# setup answers like CotoroidSetup, so no game files are needed. One `patch_page: name=value` line
# per observation, PATCH_PAGE_OK at the end.
#   godot --headless --path frontends/godot res://smoke/patch_page.tscn -- --work=<empty temp dir> --settings=<file>
extends Node

const TITLE := preload("res://scripts/title.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const BASE := "https://mods.example/files/"

var _failures := 0


class FakeSetup:
	extends RefCounted
	var status := {}
	var dismissed := ""
	var rebuilt := false
	var job := ""
	var polls := 0

	func patch_status() -> Dictionary:
		return status

	func dismiss_patch_notice(key: String) -> Dictionary:
		dismissed = key
		status["notice"] = null
		return {}

	func start_rebuild() -> bool:
		job = "build"
		polls = 2
		return true

	var added: Array = []

	func add_patch(patch: String, files: PackedStringArray) -> bool:
		if files.is_empty():
			return false
		added.append([patch, files])
		job = "patch"
		polls = 2
		return true

	func rebuild_done() -> Dictionary:
		rebuilt = true
		status["rebuild"] = false
		return {}

	func poll() -> Dictionary:
		if job == "":
			return {"state": "idle"}
		polls -= 1
		return {"state": "running" if polls > 0 else "done", "kind": job, "step": "Working", "fraction": 0.5, "result": {}}

	func cancel() -> void:
		pass

	func last_error() -> String:
		return ""

	func needs_setup() -> bool:
		return false

	func paths_file() -> String:
		return ""


func _say(key: String, value: Variant) -> void:
	print("patch_page: %s=%s" % [key, value])


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("patch_page FAILED: ", what)


func _ready() -> void:
	SETTINGS.parse_args(OS.get_cmdline_user_args())
	_run.call_deferred()


func _run() -> void:
	await _pages()
	print("PATCH_PAGE_OK" if _failures == 0 else "PATCH_PAGE_FAILED %d" % _failures)
	get_tree().quit(0 if _failures == 0 else 1)


# ---- the title and its page ----

func _status(kind: String, patch: String, installer: bool) -> Dictionary:
	var k1 := patch == "k1cp"
	return {
		"game": "k1" if k1 else "k2", "root": "X:/K1" if k1 else "X:/K2", "rebuild": false,
		"patches": [{"patch": patch, "title": patch.to_upper(), "in_folder": false, "in_mod_list": false, "version": null}],
		"notice": {"key": "get:" + patch, "kind": kind, "patch": patch, "title": patch.to_upper(), "label": "Get " + patch.to_upper(), "heading": patch.to_upper() + " is not installed", "short": "Recommended.",
			"url": _page_url(patch), "installer": installer, "text": "Why."},
	}


func _page_url(patch: String) -> String:
	return BASE + patch


func _fake() -> FakeSetup:
	return FakeSetup.new()


func _title(fake: FakeSetup) -> Node:
	var t := TITLE.new()
	t.use_cmdline = false
	t.change_scene = false
	t.assume_usable = true
	t.new_game_override = "syn_m01aa"
	t.profile = "k2-patched"
	t.fade_in = 0.0
	t.setup_override = fake
	t.startup_movies_force = 0
	add_child(t)
	while not t.is_armed():
		await get_tree().process_frame
	return t


func _press(t: Node, button: String) -> void:
	var b := t.patch_page.find_child(button, true, false) as Button
	_check(b != null, "the button %s" % button)
	if b != null:
		b.pressed.emit()
	await get_tree().process_frame


func _has(t: Node, button: String) -> bool:
	return t.patch_page.find_child(button, true, false) != null


# No button of the page (or of the card) offers a download.
func _no_download_button(t: Node, what: String) -> void:
	var roots: Array = [t.patch_page]
	if t.patch_card() != null:
		roots.append(t.patch_card())
	for root: Node in roots:
		_check(root.find_child("download", true, false) == null, "%s: no download node" % what)
		for b in root.find_children("*", "Button", true, false):
			var text: String = (b as Button).text
			_check(not text.begins_with("Download") and not text.contains("Download and"), "%s: no download button (%s)" % [what, text])


func _open(t: Node, urls: Array) -> void:
	t.activate("patch")
	await get_tree().process_frame
	_check(t.page() == "patch", "the page opens")
	t.patch_page.open_url = func(url: String) -> void: urls.append(url)


func _pages() -> void:
	# TSLRCM, an installer: the card, the page with the folder, the mod page, and looking again.
	var fake := _fake()
	fake.status = _status("get", "tslrcm", true)
	var t := await _title(fake)
	_check(not "patch" in t.item_ids(), "no menu item")
	var card: Control = t.patch_card()
	_check(card != null and card.visible, "the card")
	await _card_is_clear(t)
	await _card_keys(t)
	_check(t.item_enabled("new"), "the game can be played without it")
	_say("card", (t.patch_card().find_child("Heading", true, false) as Label).text)
	var events: Array = []
	t.started.connect(func(kind: String) -> void: events.append(kind))
	var urls: Array = []
	await _open(t, urls)
	_check(not t.patch_card().visible, "a page hides the card")
	_no_download_button(t, "tslrcm")
	var open_page := t.patch_page.find_child("open_page", true, false) as Button
	_check(open_page != null and open_page.text == "Get TSLRCM", "Get TSLRCM is offered")
	await _press(t, "open_page")
	_check(urls == [_page_url("tslrcm")], "it opens the mod's page: %s" % [urls])
	var folder := t.patch_page.find_child("Folder", true, false) as Label
	_check(folder != null and folder.text == "X:/K2", "the game folder is shown")
	var folder_text := folder.text if folder != null else ""
	var copied: Array = []
	t.patch_page.copy_text = func(text: String) -> void: copied.append(text)
	var copy := t.patch_page.find_child("copy_folder", true, false) as Button
	_check(copy != null and copy.text == "Copy KotOR path", "Copy KotOR path is offered")
	await _press(t, "copy_folder")
	_check(copied == ["X:/K2"], "the folder path is copied: %s" % [copied])
	_check(not _has(t, "add_archive"), "no archive to add")
	_check(not t.patch_page.is_busy(), "nothing was started")
	var installed := t.patch_page.find_child("installed", true, false) as Button
	_check(installed != null and installed.text == "I have installed it", "I have installed it")
	await _press(t, "installed")
	_check(events == ["reload"], "looks again: %s" % [events])
	_say("tslrcm", "folder=%s urls=%d" % [folder_text, urls.size()])
	t.queue_free()
	# A damaged TSLRCM is the same page.
	fake = _fake()
	fake.status = _status("problem", "tslrcm", true)
	fake.status["notice"]["key"] = ""
	t = await _title(fake)
	await _open(t, urls)
	_check(_has(t, "installed") and _has(t, "copy_folder") and _has(t, "open_page"), "the problem page")
	_check(not _has(t, "dismiss"), "a problem cannot be turned off")
	_no_download_button(t, "problem")
	t.queue_free()
	# Turned off for good.
	fake = _fake()
	fake.status = _status("get", "tslrcm", true)
	t = await _title(fake)
	t.activate("patch")
	await get_tree().process_frame
	await _press(t, "dismiss")
	_check(fake.dismissed == "get:tslrcm" and t.page() == "" and t.patch_card() == null, "dismissed")
	t.queue_free()
	# K1CP and K2CP are installed the same way: the mod page, the game folder, I have installed it.
	for patch in ["k1cp", "k2cp"]:
		fake = _fake()
		fake.status = _status("get", patch, true)
		t = await _title(fake)
		urls = []
		await _open(t, urls)
		_no_download_button(t, patch)
		await _press(t, "open_page")
		_check(urls == [_page_url(patch)], "%s opens its page: %s" % [patch, urls])
		_check(not _has(t, "add_archive"), "%s: no archive to add" % patch)
		var where := t.patch_page.find_child("Folder", true, false) as Label
		var want := "X:/K1" if patch == "k1cp" else "X:/K2"
		_check(where != null and where.text == want, "%s: its game folder is shown" % patch)
		_check(_has(t, "copy_folder") and _has(t, "installed"), "%s: the installer steps" % patch)
		var game_line := "Run its installer on your %s folder:" % ("KotOR I" if patch == "k1cp" else "KotOR II")
		_check(t.patch_page.find_children("*", "Label", true, false).any(func(l: Node) -> bool: return (l as Label).text == game_line), "%s: %s" % [patch, game_line])
		_say(patch, "folder=%s" % (where.text if where != null else ""))
		t.queue_free()
	# K1CP where Cotoroid applies it from its download (Linux): the file, no installer steps.
	fake = _fake()
	fake.status = _status("get", "k1cp", false)
	fake.status["notice"]["add"] = true
	t = await _title(fake)
	events.clear()
	t.started.connect(func(kind: String) -> void: events.append(kind))
	urls = []
	await _open(t, urls)
	await _press(t, "open_page")
	_check(urls == [_page_url("k1cp")], "k1cp download: its page")
	_check(_has(t, "add_download") and not _has(t, "copy_folder") and not _has(t, "installed"), "k1cp download: the file is asked for, not the installer")
	await _shot("menu-k1cp-download")
	t.patch_page.add_download(PackedStringArray())
	_check(t.patch_page.note().contains("was not added") and not t.patch_page.is_busy(), "k1cp download: a refusal is shown")
	t.patch_page.add_download(PackedStringArray(["X:/dl/K1.zip"]))
	_check(t.patch_page.job() == "patch", "k1cp download: it is applied")
	while events.is_empty():
		await get_tree().process_frame
	_check(fake.added == [["k1cp", PackedStringArray(["X:/dl/K1.zip"])]] and not fake.rebuilt and events == ["reload"], "k1cp download: applied, then the title looks again and asks for the build")
	_say("k1cp_download", events)
	t.queue_free()
	# K1CP put in on the Mods page: once that page closes, the menu stops asking for it.
	fake = _fake()
	fake.status = _status("get", "k1cp", false)
	t = await _title(fake)
	_check(t.patch_card() != null, "mods page: the card before")
	t.open_page("mods")
	fake.status = _status("get", "k1cp", false)
	fake.status["notice"] = null
	t._on_mods_state_changed()
	t.close_pages()
	_check(t.patch_card() == null and t.patch_notice().is_empty(), "mods page: the card goes once K1CP is in the mod list")
	_say("k1cp_mods_page", t.patch_card() == null)
	t.queue_free()
	# K2CP the same way; TSLRCM's installer gets the folder as Wine names it.
	fake = _fake()
	fake.status = _status("get", "k2cp", false)
	fake.status["notice"]["add"] = true
	t = await _title(fake)
	await _open(t, [])
	t.patch_page.add_download(PackedStringArray(["X:/dl/K2CP_v1.6.3.zip"]))
	_check(fake.added == [["k2cp", PackedStringArray(["X:/dl/K2CP_v1.6.3.zip"])]], "k2cp download: K2CP is what is applied")
	t.queue_free()
	fake = _fake()
	fake.status = _status("get", "tslrcm", true)
	fake.status["wine"] = true
	fake.status["installer_root"] = "Z:\\home\\deck\\K2"
	t = await _title(fake)
	await _open(t, [])
	var wine_folder := t.patch_page.find_child("Folder", true, false) as Label
	_check(wine_folder != null and wine_folder.text == "Z:\\home\\deck\\K2", "tslrcm on Linux: the folder as Wine names it")
	var wine_copied: Array = []
	t.patch_page.copy_text = func(text: String) -> void: wine_copied.append(text)
	t.patch_page.copy_folder()
	_check(wine_copied == ["Z:\\home\\deck\\K2"], "tslrcm on Linux: and copied so")
	await _shot("menu-tslrcm-linux")
	t.queue_free()
	await get_tree().process_frame
	# The game folder changed: the page opens by itself and the game waits.
	fake = _fake()
	fake.status = _status("get", "k2cp", false)
	fake.status["rebuild"] = true
	t = await _title(fake)
	events.clear()
	t.started.connect(func(kind: String) -> void: events.append(kind))
	_check(t.page() == "patch", "the rebuild page opens by itself")
	_check(not t.item_enabled("new"), "no new game before the rebuild")
	await _press(t, "later")
	_check(t.patch_card() != null and t.patch_card().visible, "Later leaves the card")
	t.activate("patch")
	await get_tree().process_frame
	await _press(t, "update_now")
	while events.is_empty():
		await get_tree().process_frame
	_check(fake.rebuilt and events == ["reload"], "rebuilt, then looks again")
	_say("rebuild", fake.rebuilt)
	t.queue_free()
	await get_tree().process_frame
	# No game data at all: the page and the card say it has to be built, and the card starts it.
	fake = _fake()
	fake.status = _status("get", "k1cp", false)
	fake.status["rebuild"] = true
	fake.status["unbuilt"] = true
	t = await _title(fake)
	events.clear()
	t.started.connect(func(kind: String) -> void: events.append(kind))
	_check(t.page() == "patch" and t.game_data_unbuilt(), "the build page opens by itself")
	_check(not t.item_enabled("new") and not t.item_enabled("load"), "nothing to play before the build")
	_check(t.item_enabled("settings") and t.item_enabled("quit"), "the rest of the menu works")
	var build := t.patch_page.find_child("update_now", true, false) as Button
	_check(build != null and build.text == "Build now", "Build now on the page")
	await _shot("menu-build-page")
	await _press(t, "later")
	var heading := t.patch_card().find_child("Heading", true, false) as Label
	_check(heading != null and heading.text == "Game data not built yet", "the card says what is missing")
	var card_go := t.patch_card().find_child("card_open", true, false) as Button
	_check(card_go != null and card_go.text == "Build now", "Build now on the card")
	await _shot("menu-build-card")
	card_go.pressed.emit()
	_check(t.page() == "patch" and t.patch_page.job() == "build", "the card starts the build")
	while events.is_empty():
		await get_tree().process_frame
	_check(fake.rebuilt and events == ["reload"], "built, then the menu loads again")
	t.queue_free()
	await get_tree().process_frame


# A picture of the window for a person to look at (`--shots=<folder>`, not headless).
func _shot(shot: String) -> void:
	for a in OS.get_cmdline_user_args():
		if a.begins_with("--shots=") and DisplayServer.get_name() != "headless":
			for i in 30:
				await get_tree().process_frame
			await RenderingServer.frame_post_draw
			get_viewport().get_texture().get_image().save_png(a.trim_prefix("--shots=").path_join(shot + ".png"))


# The card lies on the screen and over none of the items, in wide, old and small windows.
func _card_is_clear(t: Node) -> void:
	var window := get_window()
	var before := window.size
	for size in [Vector2i(1920, 1080), Vector2i(1280, 960), Vector2i(1280, 720), Vector2i(5120, 1440)]:
		window.size = size
		for n in 4:
			await get_tree().process_frame
		var box: Rect2 = t.patch_card().get_global_rect()
		var column: Rect2 = t.get_node("UI/Column").get_global_rect()
		var screen := get_viewport().get_visible_rect()
		_check(screen.encloses(box) and box.size.x > 50.0, "%s: the card is on the screen: %s of %s" % [size, box, screen])
		_check(not box.intersects(column), "%s: the card %s is clear of the items %s" % [size, box, column])
	window.size = before
	await get_tree().process_frame


func _key(code: Key) -> void:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	Input.parse_input_event(ev)
	await get_tree().process_frame
	ev = InputEventKey.new()
	ev.keycode = code
	ev.pressed = false
	Input.parse_input_event(ev)
	await get_tree().process_frame


# Left and right reach the card without a mouse; up or down goes back to the items.
func _card_keys(t: Node) -> void:
	_check(not t.card_focused(), "the items have the focus first")
	await _key(KEY_LEFT)
	_check(t.card_focused(), "left reaches the card")
	var item: String = t.focused_id()
	await _key(KEY_DOWN)
	_check(not t.card_focused() and t.focused_id() == item, "down goes back to the same item")
	await _key(KEY_DOWN)
	_check(t.focused_id() != item, "then down moves on")
	await _key(KEY_RIGHT)
	await _key(KEY_ENTER)
	_check(t.page() == "patch", "Enter on the card opens the page")
	_check(t.creator == null, "and presses no item behind it")
	t.close_pages()
	await get_tree().process_frame


