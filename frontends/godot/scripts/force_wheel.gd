# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Force wheel (controller interface, piece 2): hold LT and push the right stick and the leader's
# power lines appear as segments round the screen centre, up to eight to a page (`BAR.power_lines`, the
# only grouping there is, of `BAR.bar_powers`). After them comes Stealth, while the bar has its button (`hud.stealth_offered`), so the
# wheel opens for a leader who knows no power too. Presentation and input only; gamepad.gd makes it, opens it and feeds it:
#
#   open()                    LT held + right stick past 0.5 (context WHEEL taken, clock held if the setting is on)
#   feed_stick(v)             the right stick: its direction picks a segment, centred picks none
#   press(button)             B cancels; LB / RB step the picked line's tier down / up (the line's default on
#                             the bar, `hud.choose_power_default`); D-pad left / right turn the page
#   release_trigger()         LT let go: casts the picked line's default tier (a hostile power arms its aim
#                             exactly as the bar does, any other casts on the leader), nothing picked cancels
#
# The setting "Pause when a wheel opens" (settings.gd COMBAT_PAUSE_WHEEL, default on) holds the tactical
# pause while the wheel is open and puts back whatever it was. The camera is never touched.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const BAR := preload("res://scripts/combat_bar.gd")
const SETTINGS := preload("res://scripts/settings.gd")

const PER_PAGE := 8
## The line id of the Stealth segment; the lines of powers have ids from 0.
const STEALTH_LINE := -2
## The stick picks a segment beyond this and lets go of it below SELECT_OFF.
const SELECT_ON := 0.5
const SELECT_OFF := 0.3

var world
var hud
var actions

var _view: Control
var _open := false
var _lines: Array = []
var _page := 0
var _selected := -1
var _pause_set := false
var _pause_before := false
var _u := 16.0


func _ready() -> void:
	layer = 8
	_view = Control.new()
	_view.name = "Disc"
	_view.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_view.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_view.visible = false
	_view.draw.connect(_paint)
	add_child(_view)


func _exit_tree() -> void:
	if _open:
		close()


func is_open() -> bool:
	return _open


## What the wheel offers now: the leader's power lines, then Stealth while the leader has what it takes or sneaks.
static func offered(world_: Object, hud_: Object) -> Array:
	var out: Array = BAR.power_lines(BAR.bar_powers(world_))
	if hud_ != null and hud_.stealth_offered():
		var st: Dictionary = hud_.stealth_state()
		var on := bool(st.get("stealthed", false))
		out.append({"line": STEALTH_LINE, "members": [{"spell": -1, "label": "Leave stealth" if on else "Stealth",
			"icon": hud_.stealth_icon_path(), "hostile": false, "affordable": true,
			"blocked": "" if on else str(st.get("refusal", ""))}]})
	return out


## Opens on what it offers; false when that is nothing.
func open() -> bool:
	if _open:
		return true
	if world == null:
		return false
	_lines = offered(world, hud)
	if _lines.is_empty():
		return false
	_open = true
	_page = 0
	_selected = -1
	_pause_set = false
	if bool(SETTINGS.get_value(SETTINGS.COMBAT_PAUSE_WHEEL)):
		_pause_before = bool(world.tactical_pause())
		world.set_tactical_pause(true)
		_pause_set = true
	var pad := get_node_or_null("/root/PadInput")
	if pad != null:
		pad.push_context(pad.WHEEL, self)
	if _view == null:
		_ready()
	_u = float(UI.current_unit(get_viewport()))
	_view.visible = true
	_view.queue_redraw()
	if hud != null:
		hud.wake()
	return true


## Closes without casting, giving back the pad and the pause.
func close() -> void:
	if not _open:
		return
	_open = false
	_selected = -1
	if _view != null:
		_view.visible = false
	var pad := get_node_or_null("/root/PadInput")
	if pad != null:
		pad.pop_context(self)
	if _pause_set and world != null:
		world.set_tactical_pause(_pause_before)
	_pause_set = false


# ---- what is shown ----

func page() -> int:
	return _page


func page_count() -> int:
	return maxi(1, ceili(float(_lines.size()) / float(PER_PAGE)))


## The lines on this page, in segment order (clockwise from the top).
func page_lines() -> Array:
	return _lines.slice(_page * PER_PAGE, mini((_page + 1) * PER_PAGE, _lines.size()))


## The picked segment (0-based on this page), or -1.
func selected() -> int:
	return _selected


## The picked line's id, or -1.
func selected_line() -> int:
	var here := page_lines()
	return int(here[_selected]["line"]) if _selected >= 0 and _selected < here.size() else -1


## The index into a line's members (lowest tier first) of the tier a cast would use.
func default_index(line: Dictionary) -> int:
	var members: Array = line["members"]
	var want := -1
	if hud != null:
		want = hud.bar.power_default(BAR.character_key(hud.leader_row()), int(line["line"]))
	for i in members.size():
		if int(members[i]["spell"]) == want:
			return i
	return members.size() - 1


# ---- input ----

## The right stick: past SELECT_ON its direction picks the segment nearest it (the top one is
## first, clockwise); under SELECT_OFF it picks none.
func feed_stick(v: Vector2) -> void:
	if not _open:
		return
	var was := _selected
	var n := page_lines().size()
	if v.length() >= SELECT_ON and n > 0:
		var turn := fposmod(atan2(v.y, v.x) + PI * 0.5, TAU)
		_selected = int(round(turn / (TAU / float(n)))) % n
	elif v.length() < SELECT_OFF:
		_selected = -1
	if _selected != was and _view != null:
		_view.queue_redraw()


## A button while the wheel owns the pad.
func press(button: int) -> void:
	if not _open:
		return
	match button:
		JOY_BUTTON_B:
			close()
		JOY_BUTTON_LEFT_SHOULDER:
			step_tier(-1)
		JOY_BUTTON_RIGHT_SHOULDER:
			step_tier(1)
		JOY_BUTTON_DPAD_LEFT:
			turn_page(-1)
		JOY_BUTTON_DPAD_RIGHT:
			turn_page(1)


## Moves the picked line's default tier by `direction` (clamped), stored on the bar like a click on the column.
func step_tier(direction: int) -> void:
	var here := page_lines()
	if _selected < 0 or _selected >= here.size() or hud == null:
		return
	var line: Dictionary = here[_selected]
	var members: Array = line["members"]
	if int(line["line"]) == STEALTH_LINE:
		return
	var to := clampi(default_index(line) + direction, 0, members.size() - 1)
	hud.choose_power_default(int(line["line"]), int(members[to]["spell"]))
	_view.queue_redraw()


func turn_page(direction: int) -> void:
	var count := page_count()
	if count < 2:
		return
	_page = posmod(_page + direction, count)
	_selected = -1
	_view.queue_redraw()


## LT came up: cast the picked line, or just close.
func release_trigger() -> void:
	if not _open:
		return
	var here := page_lines()
	var pick: Dictionary = here[_selected] if _selected >= 0 and _selected < here.size() else {}
	close()
	if pick.is_empty():
		return
	if int(pick["line"]) == STEALTH_LINE:
		hud.wake()
		hud.toggle_stealth()
		return
	var members: Array = pick["members"]
	var m: Dictionary = members[default_index(pick)]
	if hud != null:
		hud.wake()
	if not bool(m.get("affordable", true)) or str(m.get("blocked", "")) != "":
		if hud != null:
			hud.show_notice("Not available now", true)
		return
	if bool(m.get("hostile", false)):
		if actions != null:
			actions.arm("power", int(m["spell"]), str(m["label"]), "", "order")
		elif hud != null:
			hud.show_notice("Pick a target", true)
	else:
		var id: int = world.cast_power(int(m["spell"]), -1)
		if actions != null and id >= 0:
			actions.watch_sent(id)


# ---- drawing (ui_kit look) ----

func _paint() -> void:
	var c := _view.size * 0.5
	var u := _u
	_view.draw_rect(Rect2(Vector2.ZERO, _view.size), Color(0.0, 0.0, 0.0, 0.5))
	var here := page_lines()
	var n := here.size()
	var r_out := u * 9.0
	var r_in := u * 3.4
	var font := UI.font(600.0)
	var small := UI.font(500.0)
	for i in n:
		var line: Dictionary = here[i]
		var members: Array = line["members"]
		var di := default_index(line)
		var m: Dictionary = members[di]
		var hot := i == _selected
		var step := TAU / float(n)
		var mid := -PI * 0.5 + float(i) * step
		var gap := 0.025 if n > 1 else 0.0
		var a0 := mid - step * 0.5 + gap
		var a1 := mid + step * 0.5 - gap
		var pts := PackedVector2Array()
		var arcs := 10 if n > 1 else 48
		for k in arcs + 1:
			pts.append(c + Vector2.from_angle(lerpf(a0, a1, float(k) / float(arcs))) * r_out)
		for k in range(arcs, -1, -1):
			pts.append(c + Vector2.from_angle(lerpf(a0, a1, float(k) / float(arcs))) * r_in)
		_view.draw_colored_polygon(pts, UI.CHOSEN_FILL if hot else UI.DEEP)
		var edge := pts.duplicate()
		edge.append(pts[0])
		_view.draw_polyline(edge, UI.GOLD if hot else UI.LINE, 2.5 if hot else 1.5, true)
		var at := c + Vector2.from_angle(mid) * (r_in + r_out) * 0.5
		var ok := bool(m.get("affordable", true)) and str(m.get("blocked", "")) == ""
		var ink: Color = UI.TEXT if ok else UI.WARN
		var picture: Texture2D = hud.icon_texture(str(m.get("icon", ""))) if hud != null else null
		var top := at.y - u * 1.2
		if picture != null:
			_view.draw_texture_rect(picture, Rect2(at.x - u * 1.0, at.y - u * 2.3, u * 2.0, u * 2.0), false)
			top = at.y + u * 0.2
		var w := u * 4.6
		_view.draw_string(font, Vector2(at.x - w * 0.5, top + u * 0.6), _fit(font, str(m["label"]), int(u * 0.62), w),
			HORIZONTAL_ALIGNMENT_CENTER, w, int(u * 0.62), ink)
		var sub := "Force %d" % int(m.get("cost", 0))
		if int(line["line"]) == STEALTH_LINE:
			sub = "Skill" if ok else "Not now"
		elif members.size() > 1:
			sub = "Tier %d/%d  -  %s" % [di + 1, members.size(), sub]
		_view.draw_string(small, Vector2(at.x - w * 0.5, top + u * 1.35), sub, HORIZONTAL_ALIGNMENT_CENTER, w, int(u * 0.5), UI.DIM if ok else UI.WARN)
	# The hub: the picked line, or what to do.
	_view.draw_circle(c, r_in - u * 0.4, UI.DEEP)
	_view.draw_arc(c, r_in - u * 0.4, 0.0, TAU, 48, UI.LINE, 1.5, true)
	var head := "Release LT to cancel"
	if _selected >= 0 and _selected < n:
		head = "Release LT to use" if selected_line() == STEALTH_LINE else "Release LT to cast"
	var cw := (r_in - u * 0.8) * 2.0
	_view.draw_string(font, Vector2(c.x - cw * 0.5, c.y - u * 0.2), head, HORIZONTAL_ALIGNMENT_CENTER, cw, int(u * 0.6), UI.GOLD if _selected >= 0 else UI.DIM)
	if page_count() > 1:
		_view.draw_string(small, Vector2(c.x - cw * 0.5, c.y + u * 0.7), "Page %d/%d" % [_page + 1, page_count()], HORIZONTAL_ALIGNMENT_CENTER, cw, int(u * 0.5), UI.DIM)
	var hint := "LB / RB  tier      D-pad  page      B  cancel" if page_count() > 1 else "LB / RB  tier      B  cancel"
	var hw := u * 24.0
	_view.draw_string(small, Vector2(c.x - hw * 0.5, c.y + r_out + u * 1.6), hint, HORIZONTAL_ALIGNMENT_CENTER, hw, int(u * 0.6), UI.DIM)


# `text` cut with an ellipsis until it fits `width` at `size`.
static func _fit(font: Font, text: String, size: int, width: float) -> String:
	var out := text
	while out.length() > 1 and font.get_string_size(out, HORIZONTAL_ALIGNMENT_LEFT, -1, size).x > width:
		out = out.substr(0, out.length() - 1)
		text = out + "..."
		if font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, size).x <= width:
			return text
	return out
