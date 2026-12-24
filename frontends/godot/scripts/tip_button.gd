# SPDX-License-Identifier: GPL-3.0-or-later
#
# A plain button that can show the item tooltip (item_tooltip.gd), as item_tile.gd does for the
# item screens' drawn tiles. Without `set_tip` it is an ordinary button with the default tooltip.
extends Button

const TIP := preload("res://scripts/item_tooltip.gd")

var _tip: Callable


## `builder` returns the BBCode when the pointer rests on the button (read from the adapter then,
## so it is current). `tooltip_text` must not be empty: it keeps the button hoverable.
func set_tip(builder: Callable) -> void:
	_tip = builder


func _make_custom_tooltip(for_text: String) -> Object:
	return TIP.panel_for(_tip, for_text)
