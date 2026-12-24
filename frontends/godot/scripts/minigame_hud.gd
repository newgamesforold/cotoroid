# SPDX-License-Identifier: GPL-3.0-or-later
#
# The HUD of the real minigames (protocol v36, ADR-0049; specs/ui-design-language.md). Presentation
# only: hit points, speed, speed-ups taken and (turret only) the clock are the core's numbers as the view
# reports them. A race draws its own clock and start lights on its camera model (ADR-0049 amendment 5), so
# this one is not shown there. A turret game draws no crosshair of its own: the cockpit model's gunsight plate (`target`) is the only mark
# (ADR-0049 amendment 13), and its radar and hull gauge are content models in the cockpit
# (minigame_view.gd).
# Notices (damage, a fighter down) appear for a moment. Shown by minigame_view.gd while a session is open.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const TICKS_PER_SECOND := 60.0
const NOTICE_SECONDS := 1.6

var world: Object

var _root: Control
var _hull: Control
var _hull_text: Label
var _speed: Label
var _raises: Label
var _clock: Label
var _notice: Label
var _notice_until := 0
var _kind := ""
var _gunned := {}  # follower index -> true for a craft with gun banks (a fighter, not a race pad)
var _box: Control


func _init() -> void:
	layer = 4
	_root = Control.new()
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.visible = false
	add_child(_root)
	_root.set_meta("ui_on_unit", _place)
	UI.adopt(_root)
	var box := VBoxContainer.new()
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	# On a plate: the cockpit of a race model reaches under the corner, and the words were lost on it.
	_box = UI.frame(PanelContainer.new())
	_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_box.add_child(box)
	_root.add_child(_box)
	_hull_text = UI.text("Hull", "body", UI.STEEL)
	box.add_child(_hull_text)
	_hull = UI.meter(1.0, UI.HP)
	UI.min_size(_hull, 11.0, 0.5)
	box.add_child(_hull)
	_speed = UI.text("", "body", UI.TEXT)
	box.add_child(_speed)
	_raises = UI.text("", "body", UI.TEXT)
	box.add_child(_raises)
	_clock = UI.text("", "body", UI.DIM)
	box.add_child(_clock)
	_notice = UI.text("", "value", UI.WARN)
	_notice.set_anchors_preset(Control.PRESET_CENTER_TOP)
	_notice.visible = false
	_root.add_child(_notice)
	_place()


# The corner box and the notice keep their distances in units of the interface.
func _place() -> void:
	if _box == null or _notice == null:
		return
	_box.position = Vector2(1.2, 1.1) * float(UI.u)
	_notice.position.y = 3.5 * float(UI.u)


func begin(scene: Dictionary) -> void:
	_kind = str(scene.get("kind", ""))
	_gunned.clear()
	for f in scene.get("followers", []):
		if not (f.get("banks", []) as Array).is_empty():
			_gunned[int(f["index"])] = true
	_root.visible = true


func hide_all() -> void:
	_root.visible = false
	_notice.visible = false


func show_view(view: Dictionary) -> void:
	_root.visible = true
	var craft: Dictionary = view["craft"]
	var hp := int(craft["hit_points"])
	var most := maxi(1, int(craft["max_hit_points"]))
	UI.set_meter(_hull, clampf(float(hp) / float(most), 0.0, 1.0))
	_hull_text.text = "Hull  %d / %d%s" % [hp, most, "  (shielded)" if bool(craft["invulnerable"]) else ""]
	_speed.visible = _kind == "race"
	_raises.visible = _kind == "race"
	_speed.text = "Speed  %.0f" % (float(craft["speed_milli"]) / 1000.0)
	_raises.text = "Speed-ups  %d" % int(craft["raises"])
	_clock.visible = _kind != "race"
	var secs := float(int(view["clock_ticks"])) / TICKS_PER_SECOND
	_clock.text = "%d:%02d" % [floori(secs / 60.0), int(secs) % 60]
	# A race and a turret game show different lines: the plate is as tall as the lines it holds.
	_box.reset_size()
	if _notice.visible and Time.get_ticks_msec() > _notice_until:
		_notice.visible = false


# A short line for the events a player should notice: damage to the craft and fighters downed.
func notice(event: Dictionary) -> void:
	var line := ""
	match str(event["type"]):
		"damaged":
			if int(event["follower"]) == 0 and int(event["change"]) < 0:
				line = "Hit  %d" % int(event["change"])
		"died":
			# A race pad "dies" each time it is used (its own script): no notice for a follower without guns.
			var i := int(event["follower"])
			if i == 0:
				line = "Craft destroyed"
			elif _gunned.has(i):
				line = "Fighter down"
	if line == "":
		return
	_notice.text = line
	_notice.visible = true
	_notice_until = Time.get_ticks_msec() + int(NOTICE_SECONDS * 1000.0)
