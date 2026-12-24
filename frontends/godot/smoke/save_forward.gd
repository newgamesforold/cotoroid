# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the "other content" modal (scripts/save_forward.gd, ADR-0031 amendment 26).
# No game files and no world: a stand-in answers check_saved and save_from_other_content with the
# dictionaries the adapter gives. One `save_forward: name=value` line per observation; the Rust
# test (godot_headless_save_forward_modal) reads them.
#   godot --headless --path frontends/godot res://smoke/save_forward.tscn
extends Node

const SAVE_FORWARD := preload("res://scripts/save_forward.gd")
const SAVE_CHECK := preload("res://scripts/save_check.gd")
const START_VEIL := preload("res://scripts/start_veil.gd")
const LAUNCH := preload("res://scripts/launch.gd")
const UI := preload("res://scripts/ui_kit.gd")


class FakeWorld:
	extends RefCounted
	var other := true
	var answer: Dictionary = {}
	var checks := 0

	func save_from_other_content(_profile, _file) -> bool:
		return other

	func check_saved(_profile, _file) -> Dictionary:
		checks += 1
		return answer


# One whose check runs on a worker, for as long as the smoke says.
class SlowWorld:
	extends FakeWorld
	var running := false
	var cancels := 0
	var forgets := 0

	func check_saved_start(_profile, _file) -> bool:
		running = true
		return true

	func check_saved_done() -> bool:
		return not running

	func check_saved_progress() -> float:
		return 0.5

	func check_saved_finish() -> Dictionary:
		checks += 1
		return answer

	func check_saved_cancel() -> void:
		cancels += 1

	func check_saved_forget() -> void:
		forgets += 1


func _say(name: String, value: Variant) -> void:
	print("save_forward: %s=%s" % [name, value])


func _ready() -> void:
	_run.call_deferred()


func _forward(own: bool) -> Dictionary:
	return {
		"fit": "forward", "summary": "talk table, 12 conversations, 3 scripts", "count": 14,
		"saved_with": "k1-patched", "current": "k1-modded, mod set 0123456789abcdef", "own": own,
		"own_label": "k1-patched" if own else "", "own_reason": "" if own else "no asset cache",
		"why": "", "changed": [], "unsafe": [],
	}


func _unsafe(own: bool) -> Dictionary:
	return {
		"fit": "unsafe", "summary": "", "count": 0, "saved_with": "k1-patched",
		"current": "k1-modded, mod set 0123456789abcdef", "own": own,
		"why": "You saved during a conversation that the current content changes.",
		"own_reason": "" if own else "the save's content has no asset cache", "changed": [], "unsafe": [],
	}


func _labels(w: Dictionary) -> String:
	var out: Array = []
	for pair in w["buttons"]:
		out.append(String(pair[0]))
	return ",".join(out)


func _buttons(modal: Node) -> String:
	var names: Array = []
	for b in modal.find_children("*", "Button", true, false):
		names.append(String(b.name))
	return ",".join(names)


func _run() -> void:
	# The words.
	var w: Dictionary = SAVE_FORWARD.words(_forward(true))
	_say("forward_buttons", _labels(w))
	_say("forward_text", String(w["text"]))
	_say("forward_no_own", _labels(SAVE_FORWARD.words(_forward(false))))
	var modded := _forward(true)
	modded["saved_with"] = "k1-modded, mod set fedcba9876543210"
	_say("modded_own_label", _labels(SAVE_FORWARD.words(modded)))
	w = SAVE_FORWARD.words(_unsafe(true))
	_say("unsafe_buttons", _labels(w))
	_say("unsafe_says_why", String(w["text"]).contains("during a conversation"))
	w = SAVE_FORWARD.words(_unsafe(false))
	_say("unsafe_no_own", _labels(w))
	_say("unsafe_no_own_reason", String(w["text"]).contains("no asset cache"))

	# A save whose header names the content in use loads exactly, unchecked.
	var world := FakeWorld.new()
	world.other = false
	var chosen: Array = []
	var modal: Node = SAVE_FORWARD.check_then(self, world, "k1-modded", "a.cotsav", func(m: String) -> void: chosen.append(m))
	_say("same_content", "modal=%s chosen=%s checks=%d" % [modal != null, chosen, world.checks])

	# Another profile, and the trial restore says it fits: no modal.
	world.other = true
	world.answer = {"fit": "exact"}
	chosen.clear()
	modal = SAVE_FORWARD.check_then(self, world, "k1-modded", "a.cotsav", func(m: String) -> void: chosen.append(m))
	_say("other_but_exact", "modal=%s chosen=%s checks=%d" % [modal != null, chosen, world.checks])

	# Another profile, and it can be brought forward: the modal asks, Bring forward has the focus.
	world.answer = _forward(true)
	chosen.clear()
	modal = SAVE_FORWARD.check_then(self, world, "k1-modded", "a.cotsav", func(m: String) -> void: chosen.append(m))
	await get_tree().process_frame
	await get_tree().process_frame
	_say("forward_modal", "modal=%s chosen=%s buttons=%s focus=%s" % [
		modal != null, chosen, _buttons(modal), String(get_viewport().gui_get_focus_owner().name) if get_viewport().gui_get_focus_owner() != null else ""])
	(modal.find_child("Own", true, false) as Button).pressed.emit()
	await get_tree().process_frame
	_say("forward_own_chosen", "chosen=%s freed=%s" % [chosen, not is_instance_valid(modal)])

	# Esc cancels: nothing is chosen.
	chosen.clear()
	modal = SAVE_FORWARD.check_then(self, world, "k1-modded", "a.cotsav", func(m: String) -> void: chosen.append(m))
	await get_tree().process_frame
	modal.cancel_modal()
	await get_tree().process_frame
	_say("cancelled", "chosen=%s freed=%s" % [chosen, not is_instance_valid(modal)])

	# Bring forward.
	modal = SAVE_FORWARD.check_then(self, world, "k1-modded", "a.cotsav", func(m: String) -> void: chosen.append(m))
	await get_tree().process_frame
	(modal.find_child("Forward", true, false) as Button).pressed.emit()
	await get_tree().process_frame
	_say("forward_chosen", "chosen=%s" % [chosen])

	# After an exact load failed: another refusal keeps the load's own reason.
	world.answer = {"fit": "refused", "reason": "protocol"}
	var failed: Array = []
	modal = SAVE_FORWARD.after_failure(self, world, "k1-patched", "a.cotsav", func(m: String) -> void: chosen.append(m), func() -> void: failed.append(true))
	_say("failure_refused", "modal=%s failed=%s" % [modal != null, failed])
	world.answer = _unsafe(true)
	failed.clear()
	modal = SAVE_FORWARD.after_failure(self, world, "k1-patched", "a.cotsav", func(m: String) -> void: chosen.append(m), func() -> void: failed.append(true))
	await get_tree().process_frame
	_say("failure_unsafe", "modal=%s failed=%s buttons=%s" % [modal != null, failed, _buttons(modal)])
	modal.cancel_modal()
	await get_tree().process_frame

	# The hand-off: the title's request carries the mode, and a choice survives the way back.
	LAUNCH.request_load("k1-modded", "a.cotsav", "forward")
	_say("request_mode", String(LAUNCH.take_request().get("mode", "")))
	LAUNCH.set_choice("a.cotsav", _unsafe(true))
	var choice: Dictionary = LAUNCH.take_choice()
	_say("choice", "file=%s fit=%s again=%s" % [choice.get("file", ""), choice["check"]["fit"], LAUNCH.take_choice().is_empty()])

	# (ADR-0031 amendment 34) The kept modules failed to build after an exact load: the run ends
	# with the load's words, and the title gets the choice when the save can be brought forward.
	world.answer = _forward(true)
	var checks_before := world.checks
	var backs: Array = []
	var notice: String = SAVE_FORWARD.after_kept_failure(self, world, "k1-modded", {"reason": "the content differs (content:program)", "file": "pt.cotsav"}, func() -> void: backs.append(true))
	choice = LAUNCH.take_choice()
	_say("kept_forward", "back=%s checked=%d file=%s fit=%s notice=%s taken=%s" % [
		backs, world.checks - checks_before, choice.get("file", ""), choice.get("check", {}).get("fit", ""),
		notice, LAUNCH.take_notice()])
	# Refused for another reason: the words only, no choice.
	world.answer = {"fit": "refused", "reason": "thread"}
	backs.clear()
	SAVE_FORWARD.after_kept_failure(self, world, "k1-modded", {"reason": "the kept modules' thread did not start", "file": "pt.cotsav"}, func() -> void: backs.append(true))
	_say("kept_refused", "back=%s choice=%s notice=%s" % [backs, not LAUNCH.take_choice().is_empty(), LAUNCH.take_notice()])
	# No save name (a tool's path): not checked, the words only.
	checks_before = world.checks
	backs.clear()
	SAVE_FORWARD.after_kept_failure(self, world, "k1-modded", {"reason": "x", "file": ""}, func() -> void: backs.append(true))
	_say("kept_no_file", "back=%s checked=%d choice=%s" % [backs, world.checks - checks_before, not LAUNCH.take_choice().is_empty()])
	LAUNCH.take_notice()
	await _run_notice()
	print("SAVE_FORWARD_OK")
	get_tree().quit(0)


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _modal() -> Node:
	return get_node_or_null("SaveForward")


# A check on its worker: the notice is up from the first frame until it ends.
func _run_notice() -> void:
	SAVE_CHECK.force = true
	var world := SlowWorld.new()
	world.answer = _forward(true)
	var chosen: Array = []
	var proceed := func(m: String) -> void: chosen.append(m)
	var notice: Node = SAVE_FORWARD.check_then(self, world, "k1-modded", "a.cotsav", proceed)
	await _frames(3)
	var fill := notice.find_child("Fill", true, false) as ColorRect
	_say("notice_up", "name=%s buttons=%s bar=%.1f modal=%s checks=%d" % [
		notice.name, _buttons(notice), fill.anchor_right, _modal() != null, world.checks])
	world.running = false
	await _frames(3)
	_say("notice_then_modal", "notice=%s modal=%s chosen=%s" % [is_instance_valid(notice), _modal() != null, chosen])
	_modal().cancel_modal()
	await _frames(2)
	_say("cancel_forgets", world.forgets)

	# Bring forward keeps what the check restored, for the load.
	SAVE_FORWARD.check_then(self, world, "k1-modded", "a.cotsav", proceed)
	world.running = false
	await _frames(3)
	_modal().choose("forward")
	await _frames(2)
	_say("forward_keeps", "chosen=%s forgets=%d" % [chosen, world.forgets])
	chosen.clear()

	# Cancelled: the check is told, and its answer goes nowhere.
	notice = SAVE_FORWARD.check_then(self, world, "k1-modded", "a.cotsav", proceed)
	await _frames(2)
	(notice.find_child("Cancel", true, false) as Button).pressed.emit()
	world.running = false
	await _frames(3)
	_say("notice_cancelled", "notice=%s modal=%s chosen=%s cancels=%d" % [is_instance_valid(notice), _modal() != null, chosen, world.cancels])

	# One that fits after all loads by itself.
	world.answer = {"fit": "exact"}
	SAVE_FORWARD.check_then(self, world, "k1-modded", "a.cotsav", proceed)
	world.running = false
	await _frames(3)
	_say("notice_exact", "modal=%s chosen=%s" % [_modal() != null, chosen])

	# The run whose kept modules failed is paused meanwhile, and cannot be gone back to.
	world.answer = _forward(true)
	var backs: Array = []
	SAVE_FORWARD.after_kept_failure(self, world, "k1-modded", {"reason": "x", "file": "pt.cotsav"}, func() -> void: backs.append(true))
	await _frames(2)
	var during := "paused=%s buttons=%s back=%s" % [get_tree().paused, _buttons(get_node("SaveCheck")), backs]
	world.running = false
	await _frames(3)
	_say("notice_kept", "%s then paused=%s back=%s choice=%s" % [during, get_tree().paused, backs, not LAUNCH.take_choice().is_empty()])
	LAUNCH.take_notice()

	# Under the loading screen, which says what it waits for.
	var veil: CanvasLayer = START_VEIL.new()
	add_child(veil)
	veil.cover()
	var got: Array = []
	var ask := func() -> void: got.append(await SAVE_CHECK.under(veil, get_tree(), world, "k1-modded", "a.cotsav"))
	ask.call()
	await _frames(2)
	var words := (veil.find_child("Note", true, false) as Label)
	during = "note=%s bar=%s got=%d" % [words != null and words.text == SAVE_CHECK.TEXT, veil.progress.value() > 0.0, got.size()]
	world.running = false
	await _frames(3)
	_say("notice_veil", "%s then fit=%s" % [during, got[0]["fit"] if got.size() == 1 else ""])
	veil.queue_free()
	SAVE_CHECK.force = false
