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
# `pitch` and `viewangle` of the row are not used: the orbit camera aims at its target and keeps
# its field of view (`viewangle` 55 against the camera's own 75 would change the look the owner
# reviewed).
#
# The player still rotates and zooms as before. The row is applied on entering an area and
# when the camera is put behind the leader after a conversation. A leader switch keeps yaw,
# pitch and distance, so it never calls this.
extends RefCounted

# module.gd's orbit target: the leader's feet plus this.
const TARGET_HEIGHT := 1.2
# KotOR.js `followeeHeight`: where a creature's camera sits above its feet. PROVISIONAL.
const CREATURE_CAMERA_HEIGHT := 1.6
# The nearest and farthest the orbit radius may be as a default (the wheel's own range is
# module.gd's: 2 m to 80 m).
const MIN_DISTANCE := 1.2
const MAX_DISTANCE := 80.0
# The orbit pitch's range (module.gd's drag clamp).
const MIN_PITCH := -1.5
const MAX_PITCH := -0.1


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
