# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the self-updater (scripts/updater.gd, the card and the footer note in
# scripts/title.gd; ADR-0061 amendment 7). Nothing goes online: a stand-in `fetch` answers the HTTP
# calls from signed files the test made (`--fixtures=<dir>` with good/ and tampered/ holding the
# package, SHA256SUMS.txt and SHA256SUMS.txt.sig for 0.9.1; the start-up arguments
# `--update-version=0.9.0` and `--update-key=<hex>` stand in for the build's version and key). The
# real CotoroidUpdate decides, verifies and remembers, each scenario in a folder of its own
# (`layout_root`). One `updater: name=value` line per observation, UPDATER_OK at the end.
#   godot --headless --path frontends/godot res://smoke/updater.tscn -- --fixtures=<dir> --work=<dir> --update-version=0.9.0 --update-key=<hex>
extends Node

const TITLE := preload("res://scripts/title.gd")
const UPDATER := preload("res://scripts/updater.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const NOTES_URL := "https://fake.example/releases/v0.9.1"
const T0 := 1900000000

var _failures := 0
var _fixtures := ""
var _work := ""


## The HTTP stand-in: answers the release list and serves the files of `files_dir`.
class FakeNet:
	extends RefCounted
	var files_dir := ""
	var tampered_dir := ""
	var tamper := false
	var list_version := "0.9.1"
	var etag := "W/\"abc\""
	var status := 200
	var fail := ""
	var log: Array = []
	var installs := 0
	var install_answer := {"ok": true}
	var package_name := ""

	func release_json() -> String:
		var assets := []
		for n in [package_name, "SHA256SUMS.txt", "SHA256SUMS.txt.sig"]:
			assets.append({"name": n, "browser_download_url": "https://fake.example/dl/" + n, "size": 10})
		return JSON.stringify([
			{"tag_name": "v" + list_version, "draft": false, "prerelease": false, "body": "Fixes things.", "html_url": "https://fake.example/releases/v" + list_version, "assets": assets},
			{"tag_name": "v0.9.0", "draft": false, "prerelease": false, "body": "", "html_url": "", "assets": []},
		])

	func fetch(url: String, headers: PackedStringArray, file: String) -> Dictionary:
		log.append({"url": url, "headers": headers, "file": file})
		if fail != "":
			return {"error": fail}
		if file == "":
			if status == 304:
				return {"code": 304, "headers": {}, "body": ""}
			if status != 200:
				return {"code": status, "headers": {}, "body": ""}
			return {"code": 200, "headers": {"etag": etag}, "body": release_json()}
		var name := url.get_file()
		var from := tampered_dir if tamper and name == package_name else files_dir
		var bytes := FileAccess.get_file_as_bytes(from.path_join(name))
		var out := FileAccess.open(file, FileAccess.WRITE)
		out.store_buffer(bytes)
		out.close()
		return {"code": 200, "headers": {}, "body": ""}

	func install() -> Dictionary:
		installs += 1
		return install_answer


class FakeSetup:
	extends RefCounted
	var status := {}

	func patch_status() -> Dictionary:
		return status

	func dismiss_patch_notice(_key: String) -> Dictionary:
		return {}

	func poll() -> Dictionary:
		return {"state": "idle"}

	func cancel() -> void:
		pass

	func last_error() -> String:
		return ""

	func needs_setup() -> bool:
		return false

	func paths_file() -> String:
		return ""


func _say(key: String, value: Variant) -> void:
	print("updater: %s=%s" % [key, value])


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("updater FAILED: ", what)


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--fixtures="):
			_fixtures = arg.substr(11)
		elif arg.begins_with("--work="):
			_work = arg.substr(7)
	_run.call_deferred()


func _run() -> void:
	if not ClassDB.class_exists("CotoroidUpdate"):
		print("UPDATER_FAILED no CotoroidUpdate")
		get_tree().quit(1)
		return
	await _updater_scenarios()
	await _title_scenarios()
	print("UPDATER_OK" if _failures == 0 else "UPDATER_FAILED %d" % _failures)
	get_tree().quit(0 if _failures == 0 else 1)


func _net() -> FakeNet:
	var n := FakeNet.new()
	n.files_dir = _fixtures.path_join("good")
	n.tampered_dir = _fixtures.path_join("tampered")
	for f in DirAccess.get_files_at(n.files_dir):
		if not f.begins_with("SHA256SUMS"):
			n.package_name = f
	return n


func _api(scenario: String) -> Object:
	var api: Object = ClassDB.instantiate("CotoroidUpdate")
	api.layout_root = _work.path_join(scenario)
	return api


# Runs one updater to its end; returns what it said.
func _run_once(api: Object, net: FakeNet, now: int, prereleases := false) -> Dictionary:
	var seen := {"ready": null, "failed": "", "up_to_date": false}
	var u := UPDATER.new()
	u.api = api
	u.fetch = net.fetch
	u.now_override = now
	u.prereleases = prereleases
	u.ready_changed.connect(func(info: Dictionary) -> void: seen["ready"] = info)
	u.failed.connect(func(problem: String) -> void: seen["failed"] = problem)
	u.up_to_date.connect(func() -> void: seen["up_to_date"] = true)
	add_child(u)
	await u.start()
	u.queue_free()
	return seen


func _updater_scenarios() -> void:
	_check(bool(_api("probe").available().get("ok", false)), "the build counts as a release build: %s" % [_api("probe").available()])
	# A newer release: signature, sums, then the package; verified; ready.
	var net := _net()
	var api := _api("offer")
	var seen := await _run_once(api, net, T0)
	_check(seen["failed"] == "", "no problem: %s" % seen["failed"])
	_check(seen["ready"] is Dictionary and String(seen["ready"]["version"]) == "0.9.1", "ready is 0.9.1: %s" % [seen["ready"]])
	_check(String(seen["ready"]["page_url"]) == NOTES_URL, "the notes page is kept")
	_check(String(seen["ready"]["notes"]) == "Fixes things.", "the notes are kept")
	_check(net.log.size() == 4, "one list and three downloads: %d" % net.log.size())
	var order := []
	for e in net.log:
		order.append(String(e["url"]).get_file() if String(e["file"]) != "" else "list")
	_check(order == ["list", "SHA256SUMS.txt.sig", "SHA256SUMS.txt", net.package_name], "the package comes last: %s" % [order])
	var list_headers: PackedStringArray = net.log[0]["headers"]
	_check("Accept: application/vnd.github+json" in list_headers and "User-Agent: Cotoroid-updater" in list_headers and "X-GitHub-Api-Version: 2022-11-28" in list_headers, "the list's headers: %s" % [list_headers])
	_check(not list_headers.has("If-None-Match: W/\"abc\""), "no ETag yet")
	_check(String(net.log[0]["url"]) == String(api.releases_url()), "the list's address")
	var state: Dictionary = api.state()
	_check(state["ready"] != null and FileAccess.file_exists(String(state["ready"]["file"])), "the state remembers the package")
	_check(String(api.etag()) == "W/\"abc\"", "the ETag is kept after a good check")
	_say("offer", "ready=%s requests=%d" % [seen["ready"]["version"], net.log.size()])
	# The next launch: the waiting package is announced at once, nothing is fetched.
	var before := net.log.size()
	seen = await _run_once(api, net, T0 + 5 * 86400)
	_check(seen["ready"] is Dictionary and net.log.size() == before, "a waiting update is announced without a request")
	# A package that does not match the signed sums is refused and deleted.
	net = _net()
	net.tamper = true
	api = _api("tampered")
	seen = await _run_once(api, net, T0)
	_check(seen["ready"] == null and String(seen["failed"]) != "", "a tampered package is refused: %s" % [seen])
	state = api.state()
	_check(state["ready"] == null and String(state["last_error"]) != "", "the refusal is remembered")
	_check(not FileAccess.file_exists(String(api.updates_dir()).path_join(net.package_name)), "the refused package is deleted")
	_check(String(api.etag()) == "", "a failed check keeps no ETag, so the next one fetches again")
	_say("tampered", seen["failed"])
	# Up to date: the ETag is kept, the next check on the same day does nothing, the day after asks
	# with If-None-Match and a 304 is "up to date".
	net = _net()
	net.list_version = "0.9.0"
	api = _api("etag")
	seen = await _run_once(api, net, T0)
	_check(seen["up_to_date"] and seen["ready"] == null and net.log.size() == 1, "up to date")
	_check(String(api.etag()) == "W/\"abc\"", "the ETag is recorded")
	seen = await _run_once(api, net, T0 + 100)
	_check(net.log.size() == 1, "not due again within a day")
	net.status = 304
	seen = await _run_once(api, net, T0 + 2 * 86400)
	_check(net.log.size() == 2 and (net.log[1]["headers"] as PackedStringArray).has("If-None-Match: W/\"abc\""), "the second check is conditional")
	_check(seen["up_to_date"] and seen["failed"] == "", "304 is up to date")
	# A network error and a rate limit are plain-words problems, remembered, and not retried at once.
	net = _net()
	net.fail = "no answer from the server (no connection)"
	api = _api("offline")
	seen = await _run_once(api, net, T0)
	_check(seen["failed"] == net.fail and String(api.state()["last_error"]) == net.fail, "a network error is reported and remembered")
	_check(not bool(api.check_due(T0 + 10)), "a failed check waits for the next day")
	net = _net()
	net.status = 403
	seen = await _run_once(_api("limit"), net, T0)
	_check(String(seen["failed"]).contains("limiting"), "a 403 says GitHub is limiting requests: %s" % seen["failed"])
	_say("errors", "ok")


func _title(setup: Object, net: FakeNet, api: Object) -> Node:
	var t := TITLE.new()
	t.use_cmdline = false
	t.change_scene = false
	t.assume_usable = true
	t.new_game_override = "syn_m01aa"
	t.profile = "k1-patched"
	t.fade_in = 0.0
	t.setup_override = setup
	t.startup_movies_force = 0
	t.updater_force = true
	t.updater_api = api
	t.updater_fetch = net.fetch
	t.updater_install = net.install
	add_child(t)
	while not t.is_armed():
		await get_tree().process_frame
	return t


func _until(done: Callable) -> void:
	for i in 600:
		if done.call():
			return
		await get_tree().process_frame
	_check(false, "timed out waiting")


func _title_scenarios() -> void:
	# Ready update beside a patch notice: both cards, the update one above, none over the menu.
	var net := _net()
	var setup := FakeSetup.new()
	setup.status = {"game": "k1", "root": "X:/K1", "rebuild": false, "patches": [], "notice": {"key": "get:k1cp", "kind": "get", "patch": "k1cp", "title": "K1CP", "label": "Get K1CP", "heading": "K1CP is not installed", "short": "Recommended.", "url": "https://mods.example/k1cp", "installer": false, "text": "Why."}}
	var t := await _title(setup, net, _api("title_ready"))
	await _until(func() -> bool: return t.update_card() != null)
	for i in 4:
		await get_tree().process_frame
	var card: Control = t.update_card()
	_check(card != null and card.visible, "the update card shows")
	_check((card.find_child("Heading", true, false) as Label).text == "Cotoroid 0.9.1 is ready", "the heading names the version")
	for b in ["update_install", "update_notes", "update_later"]:
		_check(card.find_child(b, true, false) is Button, "the button %s" % b)
	_check((card.find_child("update_install", true, false) as Button).text == "Install and restart", "Install and restart")
	_say("card", (card.find_child("Heading", true, false) as Label).text)
	var patch: Control = t.patch_card()
	_check(patch != null and patch.visible, "the patch card stays")
	_check(card.get_global_rect().end.y <= patch.get_global_rect().position.y + 0.5, "the update card is above the patch card")
	var column := t.find_child("Column", true, false) as Control
	_check(not card.get_global_rect().intersects(column.get_global_rect()), "the update card does not cover the menu items")
	_check(t.update_problem() == "", "no failure note")
	# Keys: the card's buttons are reached like the patch card's.
	(card.find_child("update_install", true, false) as Button).grab_focus()
	_check(t.card_focused(), "the pad is on the card")
	var right := InputEventAction.new()
	right.action = &"ui_right"
	right.pressed = true
	t._card_nav(right)
	_check(get_viewport().gui_get_focus_owner() == card.find_child("update_notes", true, false), "right goes to Release notes")
	t._card_nav(right)
	t._card_nav(right)
	_check(get_viewport().gui_get_focus_owner() == patch.find_child("card_open", true, false), "right goes on to the patch card")
	get_viewport().gui_release_focus()
	# Release notes open the release page.
	var urls: Array = []
	t.open_url = func(url: String) -> void: urls.append(url)
	(card.find_child("update_notes", true, false) as Button).pressed.emit()
	_check(urls == [NOTES_URL], "the notes page opens: %s" % [urls])
	# An install that does not start says why, in the card; nothing quits.
	net.install_answer = {"error": "the installer did not start: refused"}
	(card.find_child("update_install", true, false) as Button).pressed.emit()
	await get_tree().process_frame
	var problem := card.find_child("Problem", true, false) as Label
	_check(net.installs == 1 and problem != null and problem.visible and problem.text.contains("refused"), "the refusal is shown")
	net.install_answer = {"ok": true}
	(card.find_child("update_install", true, false) as Button).pressed.emit()
	_check(net.installs == 2, "Install and restart asks for the install")
	# Later hides the card for this launch only.
	(card.find_child("update_later", true, false) as Button).pressed.emit()
	await get_tree().process_frame
	_check(t.update_card() == null and t.patch_card() != null, "Later hides the update card, not the patch card")
	t.queue_free()
	await get_tree().process_frame
	# A tampered package: no card, a short note in the footer, the reason in the log.
	net = _net()
	net.tamper = true
	var api := _api("title_failed")
	t = await _title(null, net, api)
	await _until(func() -> bool: return t.update_problem() != "")
	await get_tree().process_frame
	var footer := t.find_child("FooterLeft", true, false) as Label
	_check(t.update_card() == null, "no card after a refusal")
	_check(footer.text.ends_with("update check failed"), "the footer says so: %s" % footer.text)
	_say("footer", footer.text)
	t.queue_free()
	await get_tree().process_frame
	# Off: no updater, no request.
	DirAccess.make_dir_recursive_absolute(_work)
	SETTINGS.path = _work.path_join("settings.cfg")
	SETTINGS.load_file()
	_check(SETTINGS.set_value(SETTINGS.UPDATES_AUTO, false) == "", "the setting is written")
	net = _net()
	t = await _title(null, net, _api("title_off"))
	for i in 10:
		await get_tree().process_frame
	_check(t.updater == null and net.log.is_empty(), "automatic updates off: nothing goes online")
	t.queue_free()
	SETTINGS.set_value(SETTINGS.UPDATES_AUTO, true)
	SETTINGS.path = SETTINGS.DEFAULT_PATH
	await get_tree().process_frame
