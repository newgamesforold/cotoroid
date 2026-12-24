# SPDX-License-Identifier: GPL-3.0-or-later
#
# Gamepad glyph labels and colours for hints (ui_kit.gd `pad_cap`, keymap.gd `hint`). Our own
# drawn chips: letters and arrows only, no console art. Xbox naming; the other pads are positional
# (A = the bottom face button).
#
#   PAD_GLYPHS.button_label(button: int) -> String   JOY_BUTTON_* -> "A", "LB", "View", "Up"...
#   PAD_GLYPHS.axis_label(axis: int) -> String       trigger / stick axes -> "LT", "RT", "L Stick"...
#   PAD_GLYPHS.input_label(input: Dictionary) -> String
#                                                    a keymap.gd PAD entry ({button}, {axis}, {chord}, {stick})
#                                                    -> "A", "RT+A", "L Stick"; "" when empty
#   PAD_GLYPHS.is_round(label: String) -> bool       face buttons draw as a round chip, the rest as a pill
#   PAD_GLYPHS.colour(label: String) -> Color        green A, red B, blue X, yellow Y, else neutral grey
#   PAD_GLYPHS.parts(label: String) -> Array         "RT+A" -> ["RT", "A"] (one chip each)
extends RefCounted

const A_COLOUR := Color(0.36, 0.78, 0.45)
const B_COLOUR := Color(0.9, 0.38, 0.36)
const X_COLOUR := Color(0.38, 0.6, 0.95)
const Y_COLOUR := Color(0.95, 0.8, 0.3)
const NEUTRAL := Color(0.55, 0.62, 0.7)

const BUTTONS := {
	JOY_BUTTON_A: "A",
	JOY_BUTTON_B: "B",
	JOY_BUTTON_X: "X",
	JOY_BUTTON_Y: "Y",
	JOY_BUTTON_LEFT_SHOULDER: "LB",
	JOY_BUTTON_RIGHT_SHOULDER: "RB",
	JOY_BUTTON_LEFT_STICK: "L3",
	JOY_BUTTON_RIGHT_STICK: "R3",
	JOY_BUTTON_BACK: "View",
	JOY_BUTTON_START: "Start",
	JOY_BUTTON_DPAD_UP: "↑",
	JOY_BUTTON_DPAD_DOWN: "↓",
	JOY_BUTTON_DPAD_LEFT: "←",
	JOY_BUTTON_DPAD_RIGHT: "→",
}

const AXES := {
	JOY_AXIS_TRIGGER_LEFT: "LT",
	JOY_AXIS_TRIGGER_RIGHT: "RT",
	JOY_AXIS_LEFT_X: "L Stick",
	JOY_AXIS_LEFT_Y: "L Stick",
	JOY_AXIS_RIGHT_X: "R Stick",
	JOY_AXIS_RIGHT_Y: "R Stick",
}

const ROUND := ["A", "B", "X", "Y", "L3", "R3"]


static func button_label(button: int) -> String:
	return String(BUTTONS.get(button, "Btn %d" % button))


static func axis_label(axis: int) -> String:
	return String(AXES.get(axis, "Axis %d" % axis))


## The text of a keymap.gd PAD entry: {button: int}, {axis: int}, {stick: "left"|"right"} or
## {chord: [trigger axis, button]} ("RT+A"); "" for {}.
static func input_label(input: Dictionary) -> String:
	if input.has("chord"):
		var c: Array = input["chord"]
		return "%s+%s" % [axis_label(int(c[0])), button_label(int(c[1]))]
	if input.has("button"):
		return button_label(int(input["button"]))
	if input.has("axis"):
		return axis_label(int(input["axis"]))
	if input.has("stick"):
		return "L Stick" if String(input["stick"]) == "left" else "R Stick"
	return ""


static func is_round(label: String) -> bool:
	return label in ROUND


static func colour(label: String) -> Color:
	match label:
		"A":
			return A_COLOUR
		"B":
			return B_COLOUR
		"X":
			return X_COLOUR
		"Y":
			return Y_COLOUR
	return NEUTRAL


static func parts(label: String) -> Array:
	return Array(label.split("+"))
