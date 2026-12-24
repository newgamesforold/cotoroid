# SPDX-License-Identifier: GPL-3.0-or-later
#
# The galaxy map screen (protocol v25, ADR-0040; the star chart of amendment 2). A workspace
# screen (specs/ui-design-language.md section 6) laid over a drawn galaxy: the planets the core
# reports stand on a star chart as their own models (planetary.2da `model`), where the original
# layout (galaxymap.gui) placed them; a card on the right shows the highlighted planet large, its
# state, the content's description, the course from the current planet and Travel; a strip of
# tiles along the bottom lists the same planets for the keyboard. Presentation only: the core owns
# the screen. It is shown exactly while the core's play context is the galaxy map (a script
# opened it; there is no key for it). Planets the map does not draw (not `available`) are left
# out; a drawn planet that is not `selectable` is dimmed, marked "Locked" and cannot be
# highlighted; the planet the party is at (`here`) is marked "Current" and its Travel button says
# "You are here" and is disabled (travel() still sends the pick, and the core refuses it). Travel
# sends ChoosePlanet for the highlighted planet; Cancel and Esc send CancelGalaxyMap. The core
# validates both: a refusal comes back as the core's words in the footer and nothing else
# changes. The scene holds the core's clock while the panel is open
# (CotoroidWorld.set_hold_clock_for_screens).
#
# The display data (models, layout positions) comes from CotoroidWorld.galaxy_map_layout; the
# models from `model_loader` (module.gd's instance_model). Without either (the interface gallery,
# synthetic content) each planet is a sphere wearing its icon, placed on a ring. The Star Forge has
# no model in the content; it is built in code (STATIONS, star_forge_model.gd).
#
# Layers, back to front: the galaxy (a shader on the workspace backdrop), the chart under the
# planets (rings, the course, halos), the planets (a 3D SubViewport with its own world), the chart
# over them (selection rings, labels), the workspace frame with the card, strip and footer.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const UI := preload("res://scripts/ui_kit.gd")
const STAR_FORGE := preload("res://scripts/star_forge_model.gd")

# Places that are not globes and that the planet table names no model for, by their icon
# (planetary.2da `icon`): the script whose `build` draws them. A model in the table wins.
const STATIONS := {"lbl_strforge": STAR_FORGE}
const STATION_HEIGHT := 1.18  # a station's height, in globe diameters (it stays inside the rings)

# The galaxy: a tilted spiral disc, its core, dust and stars. `centre` and `radius` are pixels.
const GALAXY := """
shader_type canvas_item;
uniform vec2 view = vec2(1920.0, 1080.0);
uniform vec2 centre = vec2(800.0, 500.0);
uniform float radius = 600.0;
uniform float jump = 0.0;

float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float noise(vec2 p) {
	vec2 i = floor(p); vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
}
float fbm(vec2 p) {
	float v = 0.0; float a = 0.5;
	for (int i = 0; i < 5; i++) { v += a * noise(p); p = p * 2.03 + vec2(1.7, 9.2); a *= 0.5; }
	return v;
}
float stars(vec2 px, float cell, float chance, float t) {
	vec2 c = floor(px / cell);
	float h = hash(c);
	if (h < 1.0 - chance) return 0.0;
	vec2 at = (c + vec2(hash(c + 3.1), hash(c + 7.7))) * cell;
	float d = length(px - at);
	float size = mix(0.6, 1.6, hash(c + 1.3));
	float tw = 0.65 + 0.35 * sin(t * mix(0.6, 2.2, hash(c + 5.0)) + h * 40.0);
	return smoothstep(size + 0.8, 0.0, d) * tw;
}
void fragment() {
	vec2 px = UV * view;
	vec2 d = (px - centre) / radius;
	float tilt = -0.21;
	vec2 q = vec2(d.x * cos(tilt) + d.y * sin(tilt), -d.x * sin(tilt) + d.y * cos(tilt));
	q.y /= 0.42;
	float r = length(q);
	float a = atan(q.y, q.x);
	float s = a - 1.9 * log(r + 0.03) - TIME * 0.01;
	float arm = pow(0.5 + 0.5 * cos(2.0 * s), 2.5);
	float lane = pow(0.5 + 0.5 * cos(2.0 * s + 0.7), 8.0);
	float dust = fbm(q * 5.0 + vec2(TIME * 0.004, 0.0));
	float disc = smoothstep(1.05, 0.12, r);
	float body = arm * disc * (0.45 + 0.75 * dust) - lane * disc * 0.35 * dust;
	float core = exp(-r * r * 26.0);
	vec3 cool = vec3(0.42, 0.58, 1.0);
	vec3 warm = vec3(1.0, 0.84, 0.6);
	vec3 col = mix(vec3(0.012, 0.024, 0.047), vec3(0.05, 0.1, 0.2), exp(-r * 1.6) * 0.8);
	col += mix(cool, warm, exp(-r * 3.2)) * max(body, 0.0) * 0.55;
	col += warm * core * 1.1 + vec3(1.0, 0.95, 0.88) * exp(-r * r * 400.0) * 0.8;
	col += vec3(0.25, 0.35, 0.8) * fbm(px / 420.0) * 0.05;
	float st = stars(px, 7.0, 0.03 + 0.25 * clamp(body + core, 0.0, 1.0), TIME);
	st += stars(px + 1000.0, 19.0, 0.18, TIME * 0.7) * 1.3;
	col += mix(vec3(0.8, 0.88, 1.0), vec3(1.0, 0.9, 0.75), hash(floor(px / 7.0))) * st;
	if (jump > 0.0) {
		vec2 v = px - view * 0.5;
		float ang = atan(v.y, v.x);
		float bin = floor(ang * 60.0);
		float len = length(v) / length(view * 0.5);
		float head = fract(hash(vec2(bin, 3.0)) + TIME * 1.6);
		float streak = smoothstep(0.25, 0.0, abs(len - head)) * step(0.55, hash(vec2(bin, 1.0))) * smoothstep(0.0, 0.2, len);
		col = mix(col * (1.0 - 0.6 * jump), vec3(0.85, 0.93, 1.0), streak * jump);
	}
	COLOR = vec4(col, 1.0);
}
"""

# The planets' lights (3D scene colours, not interface tokens).
const AMBIENT := Color(0.32, 0.38, 0.5)
const KEY_LIGHT := Color(1.0, 0.96, 0.9)
const RIM_LIGHT := Color(0.45, 0.7, 1.0)
const FOV := 30.0  # the planet camera's vertical field of view, degrees
const DEPTH := 10.0  # how far in front of the planet camera the planets stand

# A CotoroidWorld (untyped so that the interface gallery can pass a stand-in).
var world
# Makes a fresh copy of a converted model by resref, or null (module.gd instance_model). Unset: spheres.
var model_loader: Callable

var _root: Control
var _galaxy: ColorRect
var _map: Control  # the chart's area inside the workspace body
var _under: Control
var _over: Control
var _view: SubViewport
var _camera: Camera3D
var _here_label: Label
var _strip: HBoxContainer
var _card_view: SubViewport
var _card_pivot: Node3D
var _card_name: Label
var _card_state: Label
var _card_text: Label
var _course_from: Label
var _course_to: Label
var _message: Label
var _travel: Button
var _cancel: Button
var _group := ButtonGroup.new()
var _buttons := {}  # planet row -> strip Button
var _hits := {}  # planet row -> chart Button
var _labels := {}  # planet row -> [name Label, tag Label]
var _pivots := {}  # planet row -> Node3D on the chart
var _planets: Array = []  # the listed planets: {row, name, description, locked, model, icon, x, y, placed}
var _points := {}  # planet row -> chart position (pixels in _map)
var _sizes := {}  # planet row -> drawn diameter, pixels (eases to the target)
var _aspect := 1.0
var _here := -1
var _highlight := -1
var _hover := -1
var _just_highlighted := false
var _seen_serial := -1
# The command whose answer the message line waits for, -1 when none.
var _command := -1
var _jump := 0.0  # 1 after an accepted pick, falling to 0 while the screen fades
var _clock := 0.0
var _icons := {}  # the kit's picture cache, by path
var _row_icons := {}  # planet row -> icon Texture2D (null when none)


func setup(w) -> void:
	world = w
	name = "GalaxyMap"
	# Above the HUD text and the other panels.
	layer = 10
	var made: Dictionary = UI.workspace("Galaxy map", Callable())
	_root = made["root"]
	_root.visible = false
	add_child(_root)
	_galaxy = _root.get_child(0)
	_galaxy.material = UI.shader(GALAXY)
	var frame: Control = made["frame"]
	UI.frame(frame, Color(0, 0, 0, 0), UI.LINE, 1.5, 1.1, 0.0)
	_message = made["message"]
	_here_label = UI.text("", "small")
	_here_label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	made["top"].add_child(_here_label)
	_cancel = UI.button("Cancel", cancel)
	_cancel.name = "Cancel"
	_cancel.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_cancel.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	made["top"].add_child(_cancel)
	UI.key_hints(made["hints"], [[&"ui_leftright", "Choose a planet"], [&"ui_accept", "Travel"], [&"ui_cancel", "Cancel"]])

	var body: VBoxContainer = made["body"]
	var panes := HBoxContainer.new()
	panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(panes, 1.0)
	body.add_child(panes)
	_map = Control.new()
	_map.name = "Chart"
	_map.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_map.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_map.resized.connect(_place)
	panes.add_child(_map)
	_build_chart()
	panes.add_child(_build_card())

	_strip = HBoxContainer.new()
	_strip.name = "Planets"
	UI.gap(_strip, 0.4)
	body.add_child(_strip)

	var previous: Callable = _root.get_meta("ui_on_unit")
	_root.set_meta("ui_on_unit", func() -> void:
		previous.call()
		_place())


func _build_chart() -> void:
	_under = Control.new()
	_under.set_anchors_preset(Control.PRESET_FULL_RECT)
	_under.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_under.draw.connect(_draw_under)
	_map.add_child(_under)
	var holder := SubViewportContainer.new()
	holder.set_anchors_preset(Control.PRESET_FULL_RECT)
	holder.stretch = true
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_map.add_child(holder)
	_view = SubViewport.new()
	_view.own_world_3d = true
	_view.transparent_bg = true
	_view.msaa_3d = Viewport.MSAA_4X
	holder.add_child(_view)
	_camera = Camera3D.new()
	_camera.fov = FOV
	_view.add_child(_camera)
	_add_lights(_view)
	_over = Control.new()
	_over.set_anchors_preset(Control.PRESET_FULL_RECT)
	_over.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_over.draw.connect(_draw_over)
	_map.add_child(_over)


func _build_card() -> Control:
	var card: Array = UI.card()
	var c: Control = card[0]
	UI.min_size(c, 19.0)
	var inner: VBoxContainer = card[1]
	inner.add_child(UI.section("Destination"))
	var holder := SubViewportContainer.new()
	holder.stretch = true
	UI.min_size(holder, 0.0, 3.0)
	holder.size_flags_vertical = Control.SIZE_EXPAND_FILL
	holder.size_flags_stretch_ratio = 1.4
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	inner.add_child(holder)
	_card_view = SubViewport.new()
	_card_view.own_world_3d = true
	_card_view.transparent_bg = true
	_card_view.msaa_3d = Viewport.MSAA_4X
	holder.add_child(_card_view)
	var cam := Camera3D.new()
	cam.fov = FOV
	_card_view.add_child(cam)
	_add_lights(_card_view)
	_card_pivot = Node3D.new()
	_card_pivot.position = Vector3(0, 0, -4.2)
	_card_pivot.rotation_order = EULER_ORDER_XYZ  # leans towards the camera however far it has turned
	_card_view.add_child(_card_pivot)
	_card_name = UI.text("", "name", UI.GOLD, true)
	inner.add_child(_card_name)
	_card_state = UI.section("")
	inner.add_child(_card_state)
	var text_scroll := ScrollContainer.new()
	text_scroll.follow_focus = true
	text_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.min_size(text_scroll, 0.0, 2.0)
	text_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_card_text = UI.text("", "body", UI.TEXT, true)
	_card_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	text_scroll.add_child(_card_text)
	inner.add_child(text_scroll)
	inner.add_child(UI.rule())
	inner.add_child(UI.text("Course", "caption"))
	var course := HBoxContainer.new()
	UI.gap(course, 0.5)
	_course_from = UI.text("", "body", UI.GOLD)
	course.add_child(_course_from)
	course.add_child(UI.text("→", "body", UI.CYAN))
	_course_to = UI.text("", "body", UI.TEXT)
	_course_to.clip_text = true
	_course_to.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_course_to.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	course.add_child(_course_to)
	inner.add_child(course)
	_travel = UI.primary("Travel", travel)
	_travel.name = "Travel"
	_travel.clip_text = true
	_travel.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	inner.add_child(_travel)
	return c


# A key light from the upper left and a little fill, for the planets' own materials.
static func _add_lights(view: SubViewport) -> void:
	var env := WorldEnvironment.new()
	var e := Environment.new()
	e.background_mode = Environment.BG_CLEAR_COLOR
	e.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED   # see area_lighting.gd
	e.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	e.ambient_light_color = AMBIENT
	e.ambient_light_energy = 0.35
	env.environment = e
	view.add_child(env)
	var key := DirectionalLight3D.new()
	key.light_energy = 1.6
	key.light_color = KEY_LIGHT
	key.rotation = Vector3(deg_to_rad(-28.0), deg_to_rad(-50.0), 0.0)
	view.add_child(key)
	var rim := DirectionalLight3D.new()
	rim.light_energy = 0.5
	rim.light_color = RIM_LIGHT
	rim.rotation = Vector3(deg_to_rad(20.0), deg_to_rad(150.0), 0.0)
	view.add_child(rim)


func panel_visible() -> bool:
	return _root != null and _root.visible and _jump <= 0.0


# The planet row that is highlighted, -1 when none.
func highlighted() -> int:
	return _highlight


# The planet rows that are listed, in row order.
func listed_rows() -> Array:
	var rows := _buttons.keys()
	rows.sort()
	return rows


# The row's strip button (null when the planet is not listed).
func row_button(row: int) -> Button:
	return _buttons.get(row)


# Whether the row's planet is marked as the one the party is at.
func row_is_current(row: int) -> bool:
	return row == _here and _buttons.has(row)


# The message line.
func message_text() -> String:
	return _message.text if _message != null else ""


# Highlights a listed, selectable planet (what clicking it does). False when the row is not
# listed or is locked.
func highlight(row: int) -> bool:
	var button: Button = _buttons.get(row)
	if button == null or button.disabled:
		return false
	button.button_pressed = true
	return true


# Sends ChoosePlanet for the highlighted planet; the core decides. Returns the command's id, -1
# when nothing is highlighted.
func travel() -> int:
	if _highlight < 0:
		return -1
	_command = world.choose_planet(_highlight)
	_set_message("Sending...", false)
	return _command


# Sends CancelGalaxyMap; the core decides. Returns the command's id.
func cancel() -> int:
	_command = world.cancel_galaxy_map()
	_set_message("", false)
	return _command


func _process(delta: float) -> void:
	if world == null or not world.has_module():
		return
	_clock += delta
	var open: bool = world.galaxy_map_open()
	if not open:
		_seen_serial = -1
		# After an accepted pick the stars streak for a moment before the screen goes.
		_jump = maxf(_jump - delta / 0.6, 0.0)
		_root.visible = _jump > 0.0
		PAD_HUB.hold(self, false)
		if _root.visible:
			_root.modulate.a = _jump
			(_galaxy.material as ShaderMaterial).set_shader_parameter("jump", 1.0)
		return
	if not _root.visible:
		_root.modulate.a = 1.0
		(_galaxy.material as ShaderMaterial).set_shader_parameter("jump", 0.0)
	PAD_HUB.hold(self, true)
	_root.visible = true
	if world.galaxy_map_serial() != _seen_serial:
		_seen_serial = world.galaxy_map_serial()
		_fill()
	_poll_answer()
	_animate(delta)


# The core's answer to the last command: a refusal is shown in its words, an acceptance needs no
# message (the map closes; a pick starts the jump).
func _poll_answer() -> void:
	if _command < 0:
		return
	var result: Dictionary = world.galaxy_map_result(_command)
	var state: String = result.get("state", "pending")
	if state == "pending":
		return
	var was_pick := _message.text == "Sending..."
	_command = -1
	if state == "accepted":
		_set_message("", false)
		if was_pick:
			_jump = 1.0
		return
	var text: String = result.get("text", "")
	if text == "":
		text = "Refused (%s)." % result.get("reason", state)
	_set_message(text, true)


func _set_message(text: String, error: bool) -> void:
	_message.text = text
	_message.add_theme_color_override("font_color", UI.ERROR if error else UI.DIM)


func _fill() -> void:
	UI.clear(_strip)
	for row in _hits:
		_hits[row].queue_free()
	for row in _labels:
		for l in _labels[row]:
			l.queue_free()
	for row in _pivots:
		_pivots[row].queue_free()
	_buttons.clear()
	_hits.clear()
	_labels.clear()
	_pivots.clear()
	_planets.clear()
	_sizes.clear()
	_icons.clear()
	_row_icons.clear()
	_points.clear()
	_highlight = -1
	_hover = -1
	_command = -1
	_jump = 0.0
	_set_message("", false)
	var view: Dictionary = world.galaxy_map_view()
	var layout: Dictionary = world.galaxy_map_layout() if world.has_method("galaxy_map_layout") else {}
	_aspect = clampf(float(layout.get("aspect", 1.0)), 0.25, 4.0)
	var places: Dictionary = layout.get("planets", {})
	_here = view.get("here", -1)
	var selected: int = view.get("selected", -1)
	var first_open := -1
	for planet in view.get("planets", []):
		var row: int = planet["row"]
		# The map draws the planets the content made available, and always the one the party is
		# at, where every course starts (the content may leave it unavailable, as on Yavin).
		if not planet["available"] and row != _here:
			continue
		var place: Dictionary = places.get(row, {})
		var shown: String = planet["name"] if planet["name"] != "" else "Unnamed planet"
		var p := {
			"row": row, "name": shown, "description": planet.get("description", ""),
			"locked": not planet["selectable"] and row != _here, "model": place.get("model", ""),
			"icon": place.get("icon", ""),
			"placed": place.get("placed", false), "x": place.get("x", 0.5), "y": place.get("y", 0.5),
		}
		_planets.append(p)
		_add_tile(p)
		_add_on_chart(p)
		if first_open < 0 and not p["locked"] and row != _here:
			first_open = row
	_here_label.text = ("Current location: %s" % _name_of(_here)) if _buttons.has(_here) else ""
	if _buttons.is_empty():
		_strip.add_child(UI.empty("No planet is available"))
	_place()
	# Start on the planet the content selected (the map opens with the planet the party is at
	# selected, and that one is refused), else the first one worth going to.
	if selected != _here and _buttons.has(selected) and not _buttons[selected].disabled:
		highlight(selected)
	elif first_open >= 0:
		highlight(first_open)
	else:
		_show(-1)
	_just_highlighted = false
	var focus_target: Control = _buttons.get(_highlight, _cancel)
	Callable(UI, "focus").bind(focus_target).call_deferred()


func _name_of(row: int) -> String:
	for p in _planets:
		if p["row"] == row:
			return p["name"]
	return ""


func _add_tile(p: Dictionary) -> void:
	var row: int = p["row"]
	# The tile: the icon, then the name over the planet's state (Current, Locked), each line
	# shortened on its own so the state is never cut off by a long name.
	var button := UI.tab("", func() -> void: pass)
	button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	button.clip_contents = true
	UI.min_size(button, 0.0, 2.6)
	var pad := MarginContainer.new()
	pad.set_anchors_preset(Control.PRESET_FULL_RECT)
	pad.mouse_filter = Control.MOUSE_FILTER_IGNORE
	pad.set_meta("ui_margin", 0.3)
	button.add_child(pad)
	var line := HBoxContainer.new()
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(line, 0.5)
	pad.add_child(line)
	var icon := UI.row_icon(world, "planet", row, _icons)
	_row_icons[row] = icon
	if icon != null:
		var pic := TextureRect.new()
		pic.texture = icon
		pic.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		pic.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		pic.mouse_filter = Control.MOUSE_FILTER_IGNORE
		pic.modulate.a = 0.45 if p["locked"] else 1.0
		UI.min_size(pic, 1.5, 1.5)
		pic.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		line.add_child(pic)
	var words := VBoxContainer.new()
	words.mouse_filter = Control.MOUSE_FILTER_IGNORE
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	words.alignment = BoxContainer.ALIGNMENT_CENTER
	UI.gap(words, 0.0)
	line.add_child(words)
	var name_label := UI.text(p["name"], "body", UI.DIM if p["locked"] else UI.TEXT)
	name_label.clip_text = true
	name_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	name_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	words.add_child(name_label)
	var state := "Current" if row == _here else ("Locked" if p["locked"] else "")
	if state != "":
		var tag := UI.text(state.to_upper(), "caption", UI.GOLD if row == _here else UI.DIM)
		tag.clip_text = true
		tag.mouse_filter = Control.MOUSE_FILTER_IGNORE
		words.add_child(tag)
	button.set_meta("name_label", name_label)
	button.button_group = _group
	# A locked planet cannot be picked (the core would refuse it).
	button.disabled = p["locked"]
	button.tooltip_text = p["name"]
	button.toggled.connect(_on_row_toggled.bind(row))
	button.pressed.connect(_on_row_pressed.bind(row))
	button.focus_entered.connect(highlight.bind(row))
	_strip.add_child(button)
	_buttons[row] = button


func _add_on_chart(p: Dictionary) -> void:
	var row: int = p["row"]
	var hit := Button.new()
	hit.flat = true
	hit.focus_mode = Control.FOCUS_NONE
	hit.disabled = p["locked"]
	hit.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	hit.add_theme_stylebox_override("normal", StyleBoxEmpty.new())
	hit.add_theme_stylebox_override("hover", StyleBoxEmpty.new())
	hit.add_theme_stylebox_override("pressed", StyleBoxEmpty.new())
	hit.add_theme_stylebox_override("disabled", StyleBoxEmpty.new())
	hit.add_theme_stylebox_override("focus", StyleBoxEmpty.new())
	hit.tooltip_text = p["name"]
	hit.pressed.connect(func() -> void:
		if _highlight == row:
			travel()
		else:
			highlight(row))
	hit.mouse_entered.connect(func() -> void:
		_hover = row)
	hit.mouse_exited.connect(func() -> void:
		if _hover == row:
			_hover = -1)
	_map.add_child(hit)
	_hits[row] = hit
	var name_label := UI.text(String(p["name"]).to_upper(), "caption", UI.DIM if p["locked"] else UI.TEXT)
	name_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	name_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var tag_text := "CURRENT" if row == _here else ("LOCKED" if p["locked"] else "")
	var tag := UI.text(tag_text, "caption", UI.GOLD if row == _here else UI.DIM)
	tag.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	tag.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_over.add_child(name_label)
	_over.add_child(tag)
	_labels[row] = [name_label, tag]
	var pivot := Node3D.new()
	var body := _planet_body(p, 1.0)
	if body != null:
		pivot.add_child(body)
		if p["locked"]:
			_dim(body)
	# The lean towards the camera stays put while it turns (unseen on a globe, not on a station).
	pivot.rotation_order = EULER_ORDER_XYZ
	_view.add_child(pivot)
	_pivots[row] = pivot
	_sizes[row] = 0.0


# The planet's model scaled to a diameter of `diameter` (its largest mesh decides), or a sphere
# wearing the planet's icon when there is no model. A station without a model is built in code.
func _planet_body(p: Dictionary, diameter: float) -> Node3D:
	var model: String = p.get("model", "")
	var inst: Node3D = null
	if model != "" and model_loader.is_valid():
		inst = model_loader.call(model)
	if inst == null and STATIONS.has(p.get("icon", "")):
		return STATIONS[p["icon"]].build(diameter * STATION_HEIGHT)
	if inst == null:
		var mesh := MeshInstance3D.new()
		var sphere := SphereMesh.new()
		sphere.radius = 0.5
		sphere.height = 1.0
		sphere.radial_segments = 48
		sphere.rings = 24
		mesh.mesh = sphere
		var mat := StandardMaterial3D.new()
		var icon: Texture2D = _row_icons.get(p["row"])
		if icon != null:
			mat.albedo_texture = icon
		else:
			mat.albedo_color = Color.from_hsv(fmod(float(p["row"]) * 0.137, 1.0), 0.45, 0.8)
		mat.roughness = 0.85
		mesh.material_override = mat
		var holder := Node3D.new()
		holder.add_child(mesh)
		holder.scale = Vector3.ONE * diameter
		return holder
	var box := _globe_only(inst)
	var size := maxf(box.size.x, maxf(box.size.y, box.size.z))
	var holder := Node3D.new()
	holder.add_child(inst)
	if size > 0.0:
		inst.position = -box.get_center()
		holder.scale = Vector3.ONE * (diameter / size)
	return holder


# Keeps only the mesh with the most vertices (the globe; the planet models also carry a small
# helper mesh that draws as a dark sliver across it) and returns its box in the model's space.
static func _globe_only(root: Node3D) -> AABB:
	var best := AABB()
	var globe: MeshInstance3D = null
	var most := -1
	var meshes := root.find_children("*", "MeshInstance3D", true, false)
	for node in meshes:
		var m := node as MeshInstance3D
		if m.mesh == null:
			continue
		var count := 0
		for s in m.mesh.get_surface_count():
			count += m.mesh.surface_get_array_len(s)
		if count > most:
			most = count
			globe = m
			var rel := Transform3D.IDENTITY
			var n: Node = m
			while n != null and n != root:
				rel = (n as Node3D).transform * rel
				n = n.get_parent()
			best = rel * m.get_aabb()
	for node in meshes:
		if node != globe:
			(node as MeshInstance3D).visible = false
	return best


static func _dim(node: Node) -> void:
	for g in node.find_children("*", "GeometryInstance3D", true, false):
		(g as GeometryInstance3D).transparency = 0.45
	if node is GeometryInstance3D:
		(node as GeometryInstance3D).transparency = 0.45


# Places the planets on the chart: the original layout's box fitted into the chart's area at its
# own aspect, planets the layout does not place on a ring around it.
func _place() -> void:
	if _map == null:
		return
	var area := Rect2(Vector2.ZERO, _map.size)
	if area.size.x < 2.0 or area.size.y < 2.0:
		return
	var u := float(UI.u)
	var inner := area.grow_individual(-2.5 * u, -3.0 * u, -2.5 * u, -4.0 * u)
	var w := inner.size.x
	var h := inner.size.y
	if w / maxf(h, 1.0) > _aspect:
		w = h * _aspect
	else:
		h = w / _aspect
	var fit := Rect2(inner.position + (inner.size - Vector2(w, h)) * 0.5, Vector2(w, h))
	var loose: Array = []
	for p in _planets:
		if p["placed"]:
			_points[p["row"]] = fit.position + Vector2(float(p["x"]) * w, float(p["y"]) * h)
		else:
			loose.append(p["row"])
	# Each unplaced planet takes the spot on a ring round the chart farthest from every planet
	# already there.
	for row in loose:
		var best := fit.get_center()
		var room := -1.0
		for k in 24:
			var a := TAU * float(k) / 24.0
			var spot := fit.get_center() + Vector2(cos(a) * w * 0.45, sin(a) * h * 0.45)
			var nearest := INF
			for other in _points.values():
				nearest = minf(nearest, spot.distance_to(other))
			if nearest > room:
				room = nearest
				best = spot
		_points[row] = best
	var gm := _galaxy.material as ShaderMaterial
	var view_size := _root.get_viewport_rect().size if _root.is_inside_tree() else area.size
	gm.set_shader_parameter("view", view_size)
	gm.set_shader_parameter("centre", _map.global_position + fit.get_center())
	gm.set_shader_parameter("radius", maxf(w, h * 2.0) * 0.62)
	_under.set_meta("fit", fit)


func _base_diameter() -> float:
	return 2.6 * float(UI.u)


func _animate(delta: float) -> void:
	if _map.size.y < 2.0:
		return
	var px_world := 2.0 * DEPTH * tan(deg_to_rad(FOV * 0.5)) / _map.size.y
	var half := _map.size * 0.5
	var base := _base_diameter()
	var u := float(UI.u)
	for p in _planets:
		var row: int = p["row"]
		if not _points.has(row):
			continue
		var at: Vector2 = _points[row]
		var target := base * (1.3 if row == _highlight else 1.0)
		var d: float = _sizes.get(row, 0.0)
		d = target if d <= 0.0 else lerpf(d, target, 1.0 - exp(-delta * 10.0))
		_sizes[row] = d
		var pivot: Node3D = _pivots[row]
		pivot.position = Vector3((at.x - half.x) * px_world, -(at.y - half.y) * px_world, -DEPTH)
		pivot.scale = Vector3.ONE * d * px_world
		pivot.rotation = Vector3(0.3, pivot.rotation.y + delta * 0.25, 0.0)
		var hit: Button = _hits[row]
		var reach := d + 1.2 * u
		hit.position = at - Vector2(reach, reach) * 0.5
		hit.size = Vector2(reach, reach)
		var labels: Array = _labels[row]
		var top := at.y + d * 0.5 + 0.5 * u
		for l in labels:
			var lab := l as Label
			lab.size = Vector2(12.0 * u, lab.get_minimum_size().y)
			lab.position = Vector2(at.x - lab.size.x * 0.5, top)
			top += lab.size.y
			if lab == labels[0]:
				lab.add_theme_color_override("font_color", UI.DIM if p["locked"] else (UI.GOLD if row == _highlight else UI.TEXT))
	_part_labels()
	if _card_pivot.get_child_count() > 0:
		_card_pivot.rotation.y += delta * 0.2
	_under.queue_redraw()
	_over.queue_redraw()


# Moves names that run into each other (the Unknown World's and the Star Forge's) sideways, just
# far enough to part them. The planets stay where the layout puts them.
func _part_labels() -> void:
	var rows := _labels.keys()
	var rects: Array[Rect2] = []
	for row in rows:
		var box := Rect2()
		for l: Label in _labels[row]:
			if l.text == "":
				continue
			var words := l.get_minimum_size()
			var r := Rect2(l.position.x + (l.size.x - words.x) * 0.5, l.position.y, words.x, l.size.y)
			box = r if box.size == Vector2.ZERO else box.merge(r)
		rects.append(box)
	var shifts := label_shifts(rects, 0.5 * float(UI.u))
	for i in rows.size():
		for l: Label in _labels[rows[i]]:
			l.position.x += shifts[i]


# How far each text box moves sideways so that no two overlap, with `gap` between them: each of a
# pair takes half of what is missing. A few rounds settle a row of more than two.
static func label_shifts(rects: Array[Rect2], gap: float) -> PackedFloat32Array:
	var shifts := PackedFloat32Array()
	shifts.resize(rects.size())
	for _round in 8:
		var moved := false
		for i in rects.size():
			for j in range(i + 1, rects.size()):
				var a := rects[i]
				var b := rects[j]
				if a.end.y <= b.position.y or b.end.y <= a.position.y:
					continue
				var apart := (b.get_center().x + shifts[j]) - (a.get_center().x + shifts[i])
				var missing := (a.size.x + b.size.x) * 0.5 + gap - absf(apart)
				if missing <= 0.01:
					continue
				var side := 1.0 if apart >= 0.0 else -1.0
				shifts[i] -= side * missing * 0.5
				shifts[j] += side * missing * 0.5
				moved = true
		if not moved:
			break
	return shifts


func _draw_under() -> void:
	if not _under.has_meta("fit"):
		return
	var fit: Rect2 = _under.get_meta("fit")
	var c := fit.get_center()
	var rx := maxf(fit.size.x, fit.size.y * 2.0) * 0.62
	var faint := Color(UI.LINE, 0.28)
	for k in [0.25, 0.5, 0.75, 1.0]:
		_ellipse(_under, c, rx * k, rx * k * 0.42, -0.21, faint, 1.0, k == 1.0)
	# Halos in each planet's own light, under its globe.
	for p in _planets:
		var row: int = p["row"]
		if not _points.has(row):
			continue
		var at: Vector2 = _points[row]
		var d: float = _sizes.get(row, _base_diameter())
		var tint := Color(UI.CYAN, 0.05) if not p["locked"] else Color(UI.LINE, 0.04)
		for i in 4:
			_under.draw_circle(at, d * (0.55 + 0.12 * i), tint)


# The plotted course from the current planet to the highlighted one: a curve bowed away from the
# galaxy's core, from ring to ring, with dashes and chevrons that flow toward the destination.
# Dashes are cut at exact distances along the curve, so they look the same on every course.
func _draw_course() -> void:
	if _highlight < 0 or _highlight == _here or not _points.has(_here) or not _points.has(_highlight):
		return
	var u := float(UI.u)
	var a: Vector2 = _points[_here]
	var b: Vector2 = _points[_highlight]
	var along := b - a
	if along.length() < 1.0:
		return
	var mid := (a + b) * 0.5
	var core: Vector2 = (_under.get_meta("fit") as Rect2).get_center() if _under.has_meta("fit") else mid
	var side := Vector2(along.y, -along.x).normalized()
	if (mid - core).dot(side) < 0.0:
		side = -side
	var ctrl := mid + side * along.length() * 0.2
	var pts := PackedVector2Array()
	var dist := PackedFloat32Array()
	for i in 129:
		var t := float(i) / 128.0
		pts.append(a.lerp(ctrl, t).lerp(ctrl.lerp(b, t), t))
		dist.append(0.0 if i == 0 else dist[i - 1] + pts[i].distance_to(pts[i - 1]))
	var total := dist[dist.size() - 1]
	var start := float(_sizes.get(_here, _base_diameter())) * 0.5 + 0.7 * u
	var end := total - (float(_sizes.get(_highlight, _base_diameter())) * 0.5 + 1.2 * u)
	if end - start < u:
		return
	var glow := _course_part(pts, dist, start, end)
	_over.draw_polyline(glow, Color(UI.CYAN, 0.10), 0.5 * u, true)
	_over.draw_polyline(glow, Color(UI.CYAN, 0.18), 0.2 * u, true)
	var width := maxf(1.5, 0.08 * u)
	var dash := 0.55 * u
	var period := 0.9 * u
	var flow := fmod(_clock * 1.6 * u, period)
	var s := start + flow - period
	while s < end:
		var s0 := maxf(s, start)
		var s1 := minf(s + dash, end)
		if s1 > s0:
			_over.draw_polyline(_course_part(pts, dist, s0, s1), UI.CYAN, width, true)
		s += period
	# Chevrons pointing at the destination, riding the same flow.
	var step := 3.0 * u
	var arm := 0.32 * u
	var c := start + fmod(_clock * 1.6 * u, step) + 0.5 * step
	while c < end - 0.5 * u:
		var p0 := _course_at(pts, dist, c)
		var p1 := _course_at(pts, dist, c + 1.0)
		var dir := (p1 - p0).normalized()
		var across := Vector2(-dir.y, dir.x)
		var tip := p0 + dir * arm * 0.5
		var fade := clampf(minf(c - start, end - c) / (1.5 * u), 0.0, 1.0)
		_over.draw_polyline(PackedVector2Array([tip - dir * arm + across * arm, tip, tip - dir * arm - across * arm]), Color(UI.CYAN, fade), width + 0.5, true)
		c += step
	# An arrowhead where the course meets the destination's ring.
	var e0 := _course_at(pts, dist, end)
	var ed := (e0 - _course_at(pts, dist, end - 1.0)).normalized()
	var ex := Vector2(-ed.y, ed.x)
	var head := 0.45 * u
	_over.draw_colored_polygon(PackedVector2Array([e0, e0 - ed * head + ex * head * 0.6, e0 - ed * head - ex * head * 0.6]), UI.CYAN)


# The point at distance `s` along the sampled curve.
static func _course_at(pts: PackedVector2Array, dist: PackedFloat32Array, s: float) -> Vector2:
	if s <= 0.0:
		return pts[0]
	for i in range(1, pts.size()):
		if dist[i] >= s:
			var span := dist[i] - dist[i - 1]
			return pts[i - 1].lerp(pts[i], 0.0 if span <= 0.0 else (s - dist[i - 1]) / span)
	return pts[pts.size() - 1]


# The stretch of the sampled curve from distance `s0` to `s1`.
static func _course_part(pts: PackedVector2Array, dist: PackedFloat32Array, s0: float, s1: float) -> PackedVector2Array:
	var out := PackedVector2Array([_course_at(pts, dist, s0)])
	for i in pts.size():
		if dist[i] > s0 and dist[i] < s1:
			out.append(pts[i])
	out.append(_course_at(pts, dist, s1))
	return out


func _draw_over() -> void:
	var u := float(UI.u)
	_draw_course()
	for p in _planets:
		var row: int = p["row"]
		if not _points.has(row):
			continue
		var at: Vector2 = _points[row]
		var d: float = _sizes.get(row, _base_diameter())
		var r := d * 0.5 + 0.4 * u
		if row == _here:
			var t := fmod(_clock / 2.6, 1.0)
			_over.draw_arc(at, r * (1.0 + 0.8 * t), 0.0, TAU, 64, Color(UI.GOLD, 0.8 * (1.0 - t)), 1.0, true)
			# A chevron over the current planet: the party is here.
			var top := at.y - r - 0.5 * u
			var cw := 0.45 * u
			_over.draw_polyline(PackedVector2Array([Vector2(at.x - cw, top - cw), Vector2(at.x, top), Vector2(at.x + cw, top - cw)]), UI.GOLD, 2.0, true)
		if row == _hover and row != _highlight and not p["locked"]:
			_over.draw_arc(at, r, 0.0, TAU, 64, Color(UI.CYAN, 0.25), 5.0, true)
			_over.draw_arc(at, r, 0.0, TAU, 64, UI.CYAN, 1.5, true)
		if row == _highlight:
			_over.draw_arc(at, r, 0.0, TAU, 64, Color(UI.GOLD, 0.25), 5.0, true)
			_over.draw_arc(at, r, 0.0, TAU, 64, UI.GOLD, 1.5, true)
			var outer := r + 0.7 * u
			var spin := _clock * 0.25
			for i in 24:
				var a0 := spin + TAU * float(i) / 24.0
				_over.draw_arc(at, outer, a0, a0 + TAU / 48.0, 4, Color(UI.GOLD, 0.6), 1.0, true)


static func _ellipse(ci: CanvasItem, c: Vector2, rx: float, ry: float, tilt: float, colour: Color, width: float, dashed: bool) -> void:
	var pts := PackedVector2Array()
	for i in 97:
		var a := TAU * float(i) / 96.0
		var v := Vector2(cos(a) * rx, sin(a) * ry).rotated(tilt)
		pts.append(c + v)
	if not dashed:
		ci.draw_polyline(pts, colour, width, true)
		return
	for i in range(0, pts.size() - 1, 2):
		ci.draw_line(pts[i], pts[i + 1], colour, width, true)


func _on_row_toggled(on: bool, row: int) -> void:
	if not on:
		return
	_highlight = row
	_just_highlighted = true
	for r in _buttons:
		var l: Label = _buttons[r].get_meta("name_label")
		var locked: bool = _buttons[r].disabled
		l.add_theme_color_override("font_color", UI.DIM if locked else (UI.GOLD if r == row else UI.TEXT))
	_show(row)
	_set_message("", false)


# Pressing the planet that is already highlighted travels there (Enter on its tile).
func _on_row_pressed(row: int) -> void:
	if _just_highlighted:
		_just_highlighted = false
		return
	if row == _highlight:
		travel()


# The card of planet `row` (-1: none; the card stays, for Cancel).
func _show(row: int) -> void:
	for child in _card_pivot.get_children():
		child.queue_free()
	if row < 0:
		_card_name.text = ""
		_card_state.text = ""
		_card_text.text = "There is no planet to travel to."
		_course_from.text = _name_of(_here)
		_course_to.text = "—"
		_travel.text = "Travel"
		_travel.disabled = true
		return
	var p: Dictionary = {}
	for q in _planets:
		if q["row"] == row:
			p = q
	var body := _planet_body(p, 1.6)
	if body != null:
		_card_pivot.add_child(body)
		_card_pivot.rotation = Vector3(0.3, 0.0, 0.0)
	_card_name.text = p.get("name", "")
	var here := row == _here
	_card_state.text = ("Current location" if here else "Available").to_upper()
	_card_state.add_theme_color_override("font_color", UI.GOLD if here else UI.CYAN)
	var text: String = p.get("description", "")
	_card_text.text = text if text != "" else "No description."
	_course_from.text = _name_of(_here)
	_course_to.text = "—" if here else String(p.get("name", ""))
	_travel.text = "You are here" if here else "Travel to %s" % p.get("name", "")
	_travel.disabled = here


# A on a planet's tile travels there (the pad's Enter: the first press after a focus move would only highlight).
# B presses Cancel when the core allows it.
func _input(event: InputEvent) -> void:
	if not panel_visible() or world == null or not world.galaxy_map_open():
		return
	if PAD_HUB.pad_pressed(event, &"ui_accept"):
		var focused := get_viewport().gui_get_focus_owner()
		for row in _buttons:
			if _buttons[row] == focused and not (focused as Button).disabled:
				_highlight = row
				travel()
				get_viewport().set_input_as_handled()
				return
	elif PAD_HUB.cancel(event):
		if not _cancel.disabled:
			cancel()
		get_viewport().set_input_as_handled()


func _unhandled_key_input(event: InputEvent) -> void:
	if not panel_visible() or not (event is InputEventKey) or not event.pressed:
		return
	if KEYMAP.matches(event, KEYMAP.CLOSE_PANEL):
		get_viewport().set_input_as_handled()
		if not event.echo:
			cancel()
