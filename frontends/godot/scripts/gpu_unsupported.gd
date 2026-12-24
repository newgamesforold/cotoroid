# SPDX-License-Identifier: GPL-3.0-or-later
#
# The screen shown instead of the menu when the graphics cannot run the game (title.gd, via
# scripts/gpu_preset.gd): what is missing, what to do, and a Quit button. Presentation only.
# Test hooks (smoke/gpu_unsupported.gd): `quit_button`, `body_text()`, `quit_requested` signal
# (emitted instead of quitting when `quit_on_press` is false).
extends Control

const UI := preload("res://scripts/ui_kit.gd")
const GPU_PRESET := preload("res://scripts/gpu_preset.gd")

const CARD_WIDTH := 44.0

signal quit_requested

var quit_on_press := true
var quit_button: Button
var _texts: Array = []


func setup_with(info: Dictionary) -> void:
	name = "GpuUnsupported"
	set_anchors_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_STOP
	var work: Dictionary = UI.workspace("Graphics not supported", Callable())
	work["root"].name = "Workspace"
	add_child(work["root"])
	var centre := CenterContainer.new()
	centre.size_flags_vertical = Control.SIZE_EXPAND_FILL
	work["body"].add_child(centre)
	var made: Array = UI.card()
	UI.min_size(made[0], CARD_WIDTH)
	centre.add_child(made[0])
	var card: VBoxContainer = made[1]
	var text: Dictionary = GPU_PRESET.problem_text(info)
	card.add_child(UI.section(String(text["title"])))
	card.add_child(UI.rule())
	_texts.append(String(text["title"]))
	_add(card, String(text["body"]))
	for step in text["steps"]:
		_add(card, "- " + String(step))
	card.add_child(UI.rule())
	quit_button = UI.primary("Quit", _on_quit)
	var row := HBoxContainer.new()
	row.alignment = BoxContainer.ALIGNMENT_END
	row.add_child(quit_button)
	card.add_child(row)
	UI.focus(quit_button)


func _add(card: VBoxContainer, content: String) -> void:
	_texts.append(content)
	card.add_child(UI.text(content, "body", Color(0, 0, 0, 0), true))


func body_text() -> String:
	return "\n".join(_texts)


func _on_quit() -> void:
	quit_requested.emit()
	if quit_on_press:
		get_tree().quit(1)
