# SPDX-License-Identifier: GPL-3.0-or-later
#
# The self-updater's fetching half (ADR-0061 amendment 7). A Node the title adds when an installed
# release build has `updates/auto` on. The decisions, the checks of the download and the install
# are CotoroidUpdate's (Rust, update_api.rs); this node only does the HTTP calls, in the background,
# and tells the menu what happened:
#
#   start()            tidy; a download already waiting -> `ready_changed` at once; else, when the
#                      once-a-day check is due, GET the release list (If-None-Match with the last
#                      ETag), `decide`, and for an offer download the signature, the sums and last
#                      the package into the updates folder, then `verify` (which also records the
#                      ready update and deletes a refused package) -> `ready_changed(info)`.
#   failed(problem)    a plain-words reason, also recorded (the check is tried again the next day)
#                      and printed. A refused download is never kept.
#   install()          CotoroidUpdate.install(); on {ok: true} the caller quits at once.
#   stop()             cancels requests (the title calls it when it is freed mid-download).
#
# The ETag of a list is stored only after the whole check went through, so a failed download is
# retried on the next check instead of being answered by "not modified".
#
# Test hooks (smoke/updater.gd): `fetch` replaces the HTTP calls: a Callable (url, headers, file)
# that may await and returns {error: text} or {code, headers (lower-case names), body}; with a
# `file` it writes the body there instead. `install_fn` replaces CotoroidUpdate.install(),
# `now_override` the clock (Unix seconds).
extends Node

## A downloaded, verified update is waiting: `{version, notes, page_url, file}`.
signal ready_changed(info: Dictionary)
## The check or a download did not go through; the text is plain words.
signal failed(problem: String)
## Nothing newer than this build exists (after a check that went through).
signal up_to_date

## The CotoroidUpdate (or a stand-in with the same calls).
var api: Object = null
var fetch := Callable()
var install_fn := Callable()
var prereleases := false
var now_override := -1

var _http: Array = []
var _stopped := false
var _running := false


func _now() -> int:
	return now_override if now_override >= 0 else int(Time.get_unix_time_from_system())


## Runs the check (once; a second call while it runs does nothing).
func start() -> void:
	if _running or api == null:
		return
	_running = true
	await _run()
	_running = false


## Cancels the requests in flight (the node is going away).
func stop() -> void:
	_stopped = true
	for h: Variant in _http:
		if is_instance_valid(h):
			(h as HTTPRequest).cancel_request()
			(h as Node).queue_free()
	_http = []


func _exit_tree() -> void:
	stop()


## Installs the waiting update. `{ok: true}`: quit now. `{error}`: nothing changed.
func install() -> Dictionary:
	if install_fn.is_valid():
		return install_fn.call()
	return api.install()


func _run() -> void:
	api.tidy()
	var state: Dictionary = api.state()
	if state.has("error"):
		_problem(String(state["error"]), -1)
		return
	var ready: Variant = state.get("ready")
	if ready is Dictionary:
		ready_changed.emit(ready)
		return
	var now := _now()
	if not bool(api.check_due(now)):
		return
	var headers := PackedStringArray([
		"Accept: application/vnd.github+json",
		"User-Agent: Cotoroid-updater",
		"X-GitHub-Api-Version: 2022-11-28",
	])
	var tag := String(api.etag())
	if tag != "":
		headers.append("If-None-Match: %s" % tag)
	var listed: Dictionary = await _fetch_one(String(api.releases_url()), headers, "")
	if _stopped:
		return
	if listed.has("error"):
		_problem(String(listed["error"]), now)
		return
	var code := int(listed.get("code", 0))
	if code == 304:
		api.record_check(now, "", "")
		up_to_date.emit()
		return
	if code != 200:
		_problem(_code_text(code), now)
		return
	var etag := String((listed.get("headers", {}) as Dictionary).get("etag", ""))
	var offer: Dictionary = api.decide(String(listed.get("body", "")), prereleases)
	if offer.has("error"):
		_problem(String(offer["error"]), now)
		return
	if String(offer.get("state", "")) != "offer":
		api.record_check(now, etag, "")
		up_to_date.emit()
		return
	var dir := String(api.updates_dir())
	if dir == "":
		_problem("there is no folder for the update", now)
		return
	var files := {}
	for part: String in ["signature", "sums", "package"]:
		var f: Dictionary = offer[part]
		var target := dir.path_join(String(f["name"]))
		var got: Dictionary = await _fetch_one(String(f["url"]), PackedStringArray(["User-Agent: Cotoroid-updater", "Accept: application/octet-stream"]), target)
		if _stopped:
			return
		var why := ""
		if got.has("error"):
			why = String(got["error"])
		elif int(got.get("code", 0)) != 200:
			why = _code_text(int(got.get("code", 0)))
		if why != "":
			DirAccess.remove_absolute(target)
			_problem(why, now)
			return
		files[part] = target
	var made: Dictionary = api.verify(files["package"], String((offer["package"] as Dictionary)["name"]), files["sums"], files["signature"], String(offer["version"]), String(offer.get("notes", "")), String(offer.get("page_url", "")))
	if made.has("error"):
		_problem(String(made["error"]), now)
		return
	api.record_check(now, etag, "")
	var info: Variant = made.get("ready")
	ready_changed.emit(info if info is Dictionary else {"version": offer["version"], "notes": offer.get("notes", ""), "page_url": offer.get("page_url", "")})


# A problem in plain words: the log gets it, the state remembers it (when `now` is known), the menu
# is told (it shows a note in the footer, never a card).
func _problem(text: String, now: int) -> void:
	print("updates: ", text)
	push_warning("updates: %s" % text)
	if now >= 0:
		api.record_check(now, "", text)
	else:
		api.record_problem(text)
	failed.emit(text)


static func _code_text(code: int) -> String:
	if code == 403 or code == 429:
		return "GitHub is limiting requests right now (answer %d)" % code
	if code == 404:
		return "the release was not found (answer 404)"
	return "the server answered %d" % code


func _fetch_one(url: String, headers: PackedStringArray, file: String) -> Dictionary:
	if fetch.is_valid():
		return await fetch.call(url, headers, file)
	return await _http_get(url, headers, file)


# The real call: an HTTPRequest on a thread; GitHub sends a download to another host, so redirects
# are followed. A file goes straight to disk.
func _http_get(url: String, headers: PackedStringArray, file: String) -> Dictionary:
	var http := HTTPRequest.new()
	http.use_threads = true
	http.max_redirects = 8
	http.timeout = 900.0 if file != "" else 60.0
	if file != "":
		http.download_file = file
	add_child(http)
	_http.append(http)
	var err := http.request(url, headers)
	if err != OK:
		_http.erase(http)
		http.queue_free()
		return {"error": "the request could not start (%s)" % error_string(err)}
	var done: Array = await http.request_completed
	_http.erase(http)
	http.queue_free()
	if int(done[0]) != HTTPRequest.RESULT_SUCCESS:
		return {"error": "no answer from the server (%s)" % _result_text(int(done[0]))}
	var seen := {}
	for line: String in done[2]:
		var at := line.find(":")
		if at > 0:
			seen[line.substr(0, at).strip_edges().to_lower()] = line.substr(at + 1).strip_edges()
	return {"code": int(done[1]), "headers": seen, "body": (done[3] as PackedByteArray).get_string_from_utf8() if file == "" else ""}


static func _result_text(result: int) -> String:
	match result:
		HTTPRequest.RESULT_CANT_CONNECT, HTTPRequest.RESULT_CANT_RESOLVE, HTTPRequest.RESULT_CONNECTION_ERROR:
			return "no connection"
		HTTPRequest.RESULT_TLS_HANDSHAKE_ERROR:
			return "a secure connection could not be made"
		HTTPRequest.RESULT_TIMEOUT:
			return "it took too long"
		HTTPRequest.RESULT_DOWNLOAD_FILE_CANT_OPEN, HTTPRequest.RESULT_DOWNLOAD_FILE_WRITE_ERROR:
			return "the file could not be written"
		HTTPRequest.RESULT_REDIRECT_LIMIT_REACHED:
			return "too many redirects"
	return "error %d" % result
