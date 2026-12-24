# SPDX-License-Identifier: GPL-3.0-or-later
#
# The mini-map (ADR-0048, specs/area-map.md): a piece of the HUD at the top right, the area map
# around the leader, north as the map draws it. Presentation only. The scene (module.gd) says when
# it may show; an area with no map shows nothing.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const VIEW := preload("res://scripts/area_map_view.gd")

## The frame's side, in units.
const SIDE := 10.0
## Below the level-up mark, which also sits at the top right, in units.
const DROP := 3.6
## How much of the map's width the frame shows to begin with, and the wheel's range and step.
const SHOWN_UNITS := 120.0
const SHOWN_MIN := 0.12
const SHOWN_MAX := 0.6
const ZOOM_STEP := 0.85
const REFRESH_SECONDS := 0.25

var world
var _root: Control
var _frame: PanelContainer
var _clip: Control
var _view: Control
var _wait := 0.0
var _map: Dictionary = {}
var _icons := {}
var _picture: Texture2D = null
## How much of the map's width the frame shows now; kept for the session. 0 until the first map says its domain: the
## frame starts at 120 map units of it.
var _shown := 0.0
## Per party member, from the last refresh: the map spot and the world metres it was read at.
var _bases := {}


func setup(w) -> void:
	world = w
	name = "MiniMap"
	# With the HUD: under every screen.
	layer = 5
	_root = Control.new()
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_root)
	UI.adopt(_root)
	_frame = PanelContainer.new()
	_frame.name = "Frame"
	_frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.frame(_frame, UI.DEEP, UI.LINE, 1.0, 0.45, 0.2)
	_root.add_child(_frame)
	_clip = Control.new()
	_clip.clip_contents = true
	_clip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_frame.add_child(_clip)
	_view = VIEW.new()
	_view.name = "MapView"
	_view.mark_scale = 0.6
	_clip.add_child(_view)
	_frame.visible = false


## Called each frame by the scene; `allowed` is whether the HUD may show now.
func update(delta: float, allowed: bool) -> void:
	if not allowed:
		_frame.visible = false
		_wait = 0.0
		return
	_wait -= delta
	if _wait <= 0.0:
		_wait = REFRESH_SECONDS
		_refresh()
	_frame.visible = _map.get("ok", false)
	if _frame.visible:
		# Every frame: the party where the scene draws it (the picture, fog and notes wait for the refresh).
		_view.show_map(live_map(), _picture)
		_place()


func shown() -> bool:
	return _frame.visible


func _place() -> void:
	var side := float(UI.u) * SIDE
	var margin := float(UI.u) * 0.6
	_frame.size = Vector2(side, side)
	_frame.position = Vector2(_root.size.x - side - margin, float(UI.u) * DROP)
	var inner := _clip.size
	# The map keeps its proportions: the frame shows _shown of its width.
	var domain := VIEW.domain_of(_map)
	if _shown <= 0.0:
		_shown = SHOWN_UNITS / domain.x
	var whole := Vector2(inner.x / _shown, inner.x / _shown * domain.y / domain.x)
	_view.size = whole
	for member: Dictionary in _view.data.get("party", []):
		if member["leader"]:
			_view.position = inner * 0.5 - whole * Vector2(member["x"], member["y"])


# The slow part: the whole map from the world, and where each member stood when it was read.
func _refresh() -> void:
	_map = world.area_map()
	if not _map.get("ok", false):
		return
	_picture = UI.picture(str(_map.get("picture", "")), _icons)
	_bases.clear()
	for member: Dictionary in _map.get("party", []):
		_bases[member["entity"]] = {"map": Vector2(member["x"], member["y"]), "world": _world_xy(member["entity"])}
	_view.show_map(_map, _picture)


# A member's place in world metres (x, y) as the scene draws it this frame: the interpolated
# position, Godot's (x, up, -y). Zero when the world cannot say.
func _world_xy(entity: int) -> Vector2:
	if not world.has_method("interpolated_position"):
		return Vector2.ZERO
	var p: Vector3 = world.interpolated_position(entity)
	return Vector2(p.x, -p.z)


## The last map with the party moved to where it is now. The map is affine in the world's x and y
## (`east` and `north` are what a metre along each is on the map), so the refresh's spot plus the
## metres walked since gives the exact spot, with no smoothing and no lag.
func live_map() -> Dictionary:
	var live := _map.duplicate()
	var party: Array = []
	for member: Dictionary in _map.get("party", []):
		var m := member.duplicate()
		var base: Dictionary = _bases.get(member["entity"], {})
		if not base.is_empty():
			var walked: Vector2 = _world_xy(member["entity"]) - base["world"]
			var at: Vector2 = base["map"] + member["east"] * walked.x + member["north"] * walked.y
			m["x"] = at.x
			m["y"] = at.y
			if world.has_method("entity_yaw"):
				# Core facing 0 looks along +Y; the map's facing 0 is along +X.
				m["facing"] = float(world.entity_yaw(member["entity"])) + PI * 0.5
		party.append(m)
	live["party"] = party
	return live


## The shown fraction after one wheel step: `into` zooms in. Within SHOWN_MIN..SHOWN_MAX.
static func zoomed(shown_now: float, into: bool) -> float:
	return clampf(shown_now * ZOOM_STEP if into else shown_now / ZOOM_STEP, SHOWN_MIN, SHOWN_MAX)


## Whether a wheel button press at `at` belongs to the mini-map (it is showing and the pointer is on
## its frame). Clicks are not touched: they still reach the world.
func takes_wheel(event: InputEvent) -> bool:
	if not (event is InputEventMouseButton and event.pressed):
		return false
	if event.button_index != MOUSE_BUTTON_WHEEL_UP and event.button_index != MOUSE_BUTTON_WHEEL_DOWN:
		return false
	return _frame.visible and _frame.get_global_rect().has_point(event.position)


# The wheel over the frame zooms the map and goes no further, so the game camera does not zoom too.
# (The frame ignores the mouse so that a click on it still reaches the world.)
func _input(event: InputEvent) -> void:
	if takes_wheel(event):
		_shown = zoomed(_shown, event.button_index == MOUSE_BUTTON_WHEEL_UP)
		get_viewport().set_input_as_handled()
