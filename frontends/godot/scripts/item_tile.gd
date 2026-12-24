# SPDX-License-Identifier: GPL-3.0-or-later
#
# A tile (ui_tile.gd) that shows the item tooltip: a styled panel (item_tooltip.gd) instead of the
# default grey box. Set `set_tip` with a Callable that returns the BBCode when the pointer rests
# on the tile (read from the adapter then, so it is current); the plain `tooltip_text` is the
# fallback and keeps the tile hoverable.
extends "res://scripts/ui_tile.gd"

const TIP := preload("res://scripts/item_tooltip.gd")

var _tip: Callable


## `fallback` is the plain text (also what a headless test can read).
func set_tip(builder: Callable, fallback: String) -> void:
	_tip = builder
	tooltip_text = fallback if fallback != "" else " "


func _make_custom_tooltip(for_text: String) -> Object:
	return TIP.panel_for(_tip, for_text)
