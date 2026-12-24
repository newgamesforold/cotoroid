# SPDX-License-Identifier: GPL-3.0-or-later
#
# The title backdrop's shot table: one
# hand-picked view per planet or place, optionally one per region, drawn behind the main menu
# for the area of the newest save. Presentation data only: nothing here reaches the core.
#
# The table is res://data/title_shots.json, {"shots": [shot, ...]}. A shot:
#
#   id       a name ("taris")
#   module   the module drawn (it need not be the save's: the Leviathan's shot is a cutscene set)
#   regions  module names it is the shot for, exactly (optional)
#   covers   module name prefixes it is the fallback for ("tar_"); a region's own shot wins
#   kind     "area" (everything the module draws) or "sky" (only the sky box and what is far away)
#   eye      [x, y, z]: the camera, Godot metres in the module's space
#   subject  [x, y, z]: what the shot is of; the camera turns so it sits in the free part of the
#            window (beside the menu), whatever the window's shape
#   span     degrees: the subject's half-width seen from the eye; the view widens to keep it in
#   height   where the subject sits vertically, -1 (bottom) .. 1 (top) of the picture; 0 centre
#   fov      the vertical field of view in degrees at 16:9
#   menu     "right" (default) or "left": the side the menu column goes
#   add      models drawn into the shot: [{"model", "at": [x,y,z], "scale", "rot": [p,y,r]}]
#
# Framing (`frame`): the subject goes to the middle of the free part of the window, the part the
# menu column leaves. The vertical field of view is the shot's, except that the horizontal one
# never exceeds HFOV_MAX (very wide windows), and the view widens up to VFOV_MAX when the subject's
# span would not fit beside the menu (narrow windows). The column comes from `menu_column`, the
# same arithmetic title.gd lays the menu out with.
extends RefCounted

const TABLE := "res://data/title_shots.json"
const HFOV_MAX := 100.0
const VFOV_MAX := 75.0
const FOV_DEFAULT := 50.0
## Space kept between the subject's span and the edges of the free part (share of its width).
const SPAN_MARGIN := 1.1
## The window shapes a shot is checked at (title_shot_check.gd, the picker).
const ASPECTS := [["4:3", 4.0 / 3.0], ["16:10", 1.6], ["16:9", 16.0 / 9.0], ["21:9", 64.0 / 27.0], ["32:9", 32.0 / 9.0]]


## The table's shots (an empty list when the file is missing or broken).
static func load_table(path := TABLE) -> Array:
	if path == "" or not FileAccess.file_exists(path):
		return []
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(path))
	if not parsed is Dictionary or not (parsed as Dictionary).get("shots") is Array:
		return []
	var shots: Array = []
	for s in (parsed as Dictionary)["shots"]:
		if s is Dictionary and valid(s):
			shots.append(s)
	return shots


## Writes `shots` back as the table (the picker); true on success.
static func save_table(shots: Array, path := TABLE) -> bool:
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file == null:
		return false
	file.store_string(JSON.stringify({"shots": shots}, "\t", false) + "\n")
	return true


static func valid(shot: Dictionary) -> bool:
	return String(shot.get("module", "")) != "" and _vec(shot.get("eye")) != null \
		and _vec(shot.get("subject")) != null


## The shot for a save in `module`: a shot that names it as a region (or draws it), else the
## shot whose `covers` prefix matches (the longest), else {}.
static func find(module: String, shots: Array) -> Dictionary:
	var m := module.to_lower()
	if m == "":
		return {}
	for s in shots:
		if m in (s.get("regions", []) as Array) or String(s.get("module", "")) == m:
			return s
	var best := {}
	var best_len := 0
	for s in shots:
		for prefix in (s.get("covers", []) as Array):
			var p := String(prefix)
			if p != "" and m.begins_with(p) and p.length() > best_len:
				best = s
				best_len = p.length()
	return best


static func by_id(id: String, shots: Array) -> Dictionary:
	for s in shots:
		if String(s.get("id", "")) == id:
			return s
	return {}


static func vec(value: Variant, fallback := Vector3.ZERO) -> Vector3:
	var v: Variant = _vec(value)
	return v if v != null else fallback


static func _vec(value: Variant) -> Variant:
	if value is Vector3:
		return value
	if value is Array and (value as Array).size() == 3:
		return Vector3(float(value[0]), float(value[1]), float(value[2]))
	return null


static func to_array(v: Vector3) -> Array:
	return [snappedf(v.x, 0.01), snappedf(v.y, 0.01), snappedf(v.z, 0.01)]


## The menu column's left and right edges in pixels for a window of `size` (title.gd `_layout`).
static func menu_column(size: Vector2, left_side := false) -> Vector2:
	var stack := clampf(size.y * 0.62, 300.0, size.x * 0.45)
	var centre := minf(size.x * 0.5 + size.y * 0.24, size.x - stack * 0.5 - size.x * 0.03)
	if left_side:
		centre = size.x - centre
	return Vector2(centre - stack * 0.5, centre + stack * 0.5)


## The part of the window beside the menu, as shares of its width: (from, to).
static func free_area(size: Vector2, left_side := false) -> Vector2:
	var col := menu_column(size, left_side)
	var w := maxf(size.x, 1.0)
	if left_side:
		return Vector2(clampf(col.y / w, 0.0, 0.9), 1.0)
	return Vector2(0.0, clampf(col.x / w, 0.1, 1.0))


## The camera for `shot` in a window of `aspect` (width / height) whose free part is `free`
## (shares of the width): {"yaw", "pitch" (radians, Basis.from_euler order), "fov" (vertical
## degrees), "fits" (the span fits beside the menu)}.
static func frame(shot: Dictionary, aspect: float, free: Vector2) -> Dictionary:
	var eye := vec(shot.get("eye"))
	var to := vec(shot.get("subject"), eye + Vector3.FORWARD) - eye
	if to.length() < 0.001:
		to = Vector3.FORWARD
	to = to.normalized()
	var yaw0 := atan2(-to.x, -to.z)
	var pitch0 := asin(clampf(to.y, -1.0, 1.0))
	var span := deg_to_rad(float(shot.get("span", 10.0)))
	var vfov := clampf(float(shot.get("fov", FOV_DEFAULT)), 10.0, VFOV_MAX)
	vfov = minf(vfov, _vfov_for_h(HFOV_MAX, aspect))
	var target := (free.x + free.y) - 1.0  # the middle of the free part, -1 .. 1
	var fits := false
	var off := 0.0
	while true:
		var t := tan(deg_to_rad(vfov) * 0.5) * aspect
		off = atan(target * t)
		var lo := atan((free.x * 2.0 - 1.0) * t)
		var hi := atan((free.y * 2.0 - 1.0) * t)
		fits = minf(off - lo, hi - off) >= span * SPAN_MARGIN
		var cap := minf(VFOV_MAX, _vfov_for_h(HFOV_MAX, aspect))
		if fits or vfov >= cap - 0.01:
			break
		vfov = minf(vfov + 1.0, cap)
	# The subject's direction in the camera's space when it sits at the wanted spot, then the
	# pitch and yaw (Basis.from_euler, no roll) that turn that direction onto the subject's.
	var height := clampf(float(shot.get("height", 0.0)), -1.0, 1.0)
	var tv := tan(deg_to_rad(vfov) * 0.5)
	var c := Vector3(target * tv * aspect, height * tv, -1.0).normalized()
	var r := sqrt(c.y * c.y + c.z * c.z)
	var phi := atan2(-c.z, c.y)
	var swing := acos(clampf(to.y / maxf(r, 0.0001), -1.0, 1.0))
	var pitch := phi - swing
	if absf(phi + swing - pitch0) < absf(pitch - pitch0):
		pitch = phi + swing
	var turned := Vector3(c.x, 0.0, c.y * sin(pitch) + c.z * cos(pitch))
	var yaw := yaw0 - atan2(-turned.x, -turned.z)
	return {"yaw": yaw, "pitch": pitch, "fov": vfov, "fits": fits, "off": off}


static func _vfov_for_h(hfov: float, aspect: float) -> float:
	return rad_to_deg(2.0 * atan(tan(deg_to_rad(hfov) * 0.5) / maxf(aspect, 0.01)))
