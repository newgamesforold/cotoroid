# SPDX-License-Identifier: GPL-3.0-or-later
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")

## What the party gained or lost, named: "Received: Lightsaber Crystal", "Lost: Datapad",
## "Received 50 credits", and (KotOR II, ADR-0066) "Influence gained: Name" / "Influence lost: Name" (no figure, as in the original), and "Bonus Force points gained: 10" / "Bonus Force points lost: 10". The original shows small item-received, item-lost and credits icons
## over the HUD (KotOR.js `UINotificationManager`); this shows the item's name instead.
##
## The lines come from `world.take_item_notices()`: the adapter tallies what the party holds after
## each item change the core reports and words the difference (stepper/inventory.rs). Presentation
## only. A line shows for SHOW_SECONDS and fades; at most MAX_LINES show at once.
##
## The HUD takes notices only when it is free (no conversation, cutscene, panel or menu has the
## screen, `blocked_of`) and no line already waits for room. Whatever changed meanwhile stays with
## the adapter, which hands it over folded: one line per item, one for credits, and one grouped
## line ("Lost 30 items: ...") for four or more different items. A capture that strips the party
## is one line, not thirty.

const SHOW_SECONDS := 4.0
const FADE_SECONDS := 0.6
const MAX_LINES := 4
## Units below the top of the screen: under the hint and toast chips (actions_panel.gd).
const DROP := 12.5
const RECEIVED := Color(1.0, 0.8, 0.36)
const LOST := Color(0.9, 0.55, 0.5)

var world: Object
## `func() -> bool`: true while the HUD is hidden (a conversation, a panel, a menu).
var blocked_of: Callable = Callable()

var _root: Control
var _column: VBoxContainer
var _waiting: Array = []
## Shown lines: {chip, label, left}.
var _shown: Array = []
var _counters := {"taken": 0, "shown": 0}


func setup(w: Object) -> void:
	world = w
	layer = 9
	_root = Control.new()
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_root)
	var outer := UI.margin(0.6)
	outer.set_anchors_preset(Control.PRESET_FULL_RECT)
	outer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(outer)
	var page := VBoxContainer.new()
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(page, 0.0)
	outer.add_child(page)
	var space := Control.new()
	space.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.min_size(space, 0.0, DROP)
	page.add_child(space)
	_column = VBoxContainer.new()
	_column.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_column.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	UI.gap(_column, 0.25)
	page.add_child(_column)
	UI.adopt(_root)


func update(delta: float) -> void:
	if world == null:
		return
	var blocked: bool = blocked_of.is_valid() and bool(blocked_of.call())
	_root.visible = not blocked
	if blocked:
		return
	if _waiting.is_empty() and world.has_method("take_item_notices"):
		for n in world.take_item_notices():
			_waiting.append(n)
			_counters["taken"] += 1
	for n in range(_shown.size() - 1, -1, -1):
		var row: Dictionary = _shown[n]
		row["left"] = float(row["left"]) - delta
		var chip: Control = row["chip"]
		chip.modulate.a = clampf(float(row["left"]) / FADE_SECONDS, 0.0, 1.0)
		if float(row["left"]) <= 0.0:
			chip.queue_free()
			_shown.remove_at(n)
	while not _waiting.is_empty() and _shown.size() < MAX_LINES:
		_show(_waiting.pop_front())


## The lines on screen now, oldest first (what the smoke reads).
func lines() -> Array:
	var out: Array = []
	for row in _shown:
		out.append((row["label"] as Label).text)
	return out


## The lines still waiting for the screen.
func waiting() -> int:
	return _waiting.size()


func counters() -> Dictionary:
	return _counters.duplicate()


func _show(n: Dictionary) -> void:
	var kind := String(n.get("kind", ""))
	var lost := kind == "lost" or kind == "lost_many" or kind == "credits_lost" or kind == "influence_lost" or kind == "bonus_force_points_lost"
	var label := UI.as_role(Label.new(), String(n.get("line", "")), "body", LOST if lost else RECEIVED)
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var chip := PanelContainer.new()
	chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	chip.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	UI.frame(chip, UI.DEEP, UI.LINE, 1.0, 0.45, 0.5)
	chip.add_child(label)
	_column.add_child(chip)
	UI.apply_unit(chip)
	_shown.append({"chip": chip, "label": label, "left": SHOW_SECONDS + FADE_SECONDS})
	_counters["shown"] += 1
