# SPDX-License-Identifier: GPL-3.0-or-later
#
# The area's camera style as the orbit camera's default framing (PROVISIONAL until
# the original's use of a
# `camerastyle.2da` row is known).
#
# An ARE's `CameraStyle` names a row of camerastyle.2da (distance, height, pitch, viewangle).
# reone puts the camera `distance` metres behind its target and `height` above it and looks at
# the target (game/object/camera/thirdperson.cpp); KotOR.js puts it at the followee's camera
# height (1.6 m) plus `height` and tilts it by `pitch` (engine/FollowerCamera.ts). The orbit
# camera of module.gd looks at a point 1.2 m above the leader's feet, so the row is turned into
# its two numbers: how far away the camera sits and how far it looks down.
#
#   rise     = height + (1.6 - 1.2)        metres the camera sits above the orbit target
#   distance = hypot(row distance, rise)   the orbit radius
#   pitch    = -atan2(rise, row distance)  the orbit pitch (module.gd: negative looks down)
#
# `viewangle` is the vertical field of view while the player has the camera. `pitch` (90 is level,
# less looks down) does not aim the camera, which looks at its target, but it says how far down the
# player may look.
#
# The player rotates and zooms within limits that go with the row (ADR-0039 amendment 10), so
# that the camera stays under most ceilings: no further out than ZOOM_OUT times the row's own
# distance, and no further down than LOOK_DOWN below the row's `pitch`. Where the screen centre
# points at things (Mouse look, a gamepad) they may look at the floor before the leader's feet, and
# the camera comes nearer in place of going higher (`reach`).
#
# The row is applied on entering an area and when the camera is put behind the leader after a
# conversation. A leader switch keeps yaw, pitch and distance, so it never calls this.
extends RefCounted

# module.gd's orbit target: the leader's feet plus this.
const TARGET_HEIGHT := 1.2
# KotOR.js `followeeHeight`: where a creature's camera sits above its feet. PROVISIONAL.
const CREATURE_CAMERA_HEIGHT := 1.6
# The nearest and farthest the orbit radius may be as a default.
const MIN_DISTANCE := 1.2
const MAX_DISTANCE := 80.0
# The orbit pitch's range (module.gd's drag clamp).
const MIN_PITCH := -1.5
const MAX_PITCH := -0.1
# The field of view, in degrees, of an area without a usable `viewangle`: the table's usual one.
const DEFAULT_FOV := 55.0
# A `viewangle` outside this is not one to look through.
const MIN_FOV := 20.0
const MAX_FOV := 120.0
# How far the wheel zooms out, as a multiple of the area's own distance.
const ZOOM_OUT := 1.25
# How far below the row's `pitch` the player may look, in degrees: `fl_lookdown` of the table's
# default row.
const LOOK_DOWN := 20.0
# The `pitch` of an area without a usable one: the table's default row.
const DEFAULT_ROW_PITCH := 83.0


## The vertical field of view of `style` in degrees.
static func field_of_view(style: Dictionary) -> float:
	var angle := float(style.get("view_angle", 0.0))
	return angle if angle >= MIN_FOV and angle <= MAX_FOV else DEFAULT_FOV


## The farthest the player may zoom out where the camera is usually `distance` away.
static func farthest(distance: float) -> float:
	return minf(MAX_DISTANCE, distance * ZOOM_OUT)


## The pitch furthest down that the player may turn to in an area of `style`, where the camera is
## usually at `usual`: never above that.
static func lowest_pitch(style: Dictionary, usual: float) -> float:
	var row := float(style.get("pitch", 0.0))
	if not (row > 0.0 and row <= 90.0):
		row = DEFAULT_ROW_PITCH
	return clampf(deg_to_rad(row - 90.0 - LOOK_DOWN), MIN_PITCH, usual)


## How far away the camera sits at `pitch` when it is wanted at `distance`: below `lowest` so much
## nearer that it is no higher than at `lowest`.
static func reach(distance: float, pitch: float, lowest: float) -> float:
	return distance * sin(lowest) / sin(pitch) if pitch < lowest else distance


## The framing of `style` (`world.area_camera_style()`): {"pitch", "distance", "clamped"}. Empty
## when the area has no style (an empty dictionary, a missing key or a non-finite number): the
## caller keeps the fallback framing. `clamped` is true when the row asked for more than the
## camera allows (the 100 m "Highview" row) and the numbers were cut to the range.
static func framing(style: Dictionary) -> Dictionary:
	if style.is_empty() or not style.has("distance") or not style.has("height"):
		return {}
	var run := float(style["distance"])
	var rise := float(style["height"]) + (CREATURE_CAMERA_HEIGHT - TARGET_HEIGHT)
	if not is_finite(run) or not is_finite(rise) or run < 0.0 or rise < 0.0:
		return {}
	var radius := sqrt(run * run + rise * rise)
	var pitch := -atan2(rise, maxf(run, 0.0001))
	var out_radius := clampf(radius, MIN_DISTANCE, MAX_DISTANCE)
	var out_pitch := clampf(pitch, MIN_PITCH, MAX_PITCH)
	return {
		"pitch": out_pitch,
		"distance": out_radius,
		"clamped": not is_equal_approx(out_radius, radius) or not is_equal_approx(out_pitch, pitch),
	}
