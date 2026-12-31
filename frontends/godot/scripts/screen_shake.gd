# SPDX-License-Identifier: GPL-3.0-or-later
#
# Camera shake for the script's rumble patterns (PlayRumblePattern, protocol Presentation `Rumble`,
# effects-gaps ADR-0029 amendment 6). Presentation only: the core sends the pattern
# number and nothing waits on the shake.
#
# A pattern is a row of `rumble.2da`: `lsamples` and `rsamples` keyframes `(time, magnitude)`
# (columns `ltime<n>`/`lmagnitude<n>` and `rtime<n>`/`rmagnitude<n>`) for the left and right motor
# of a controller, in seconds and 0 to 1. There is no controller here (excluded for now), so the
# camera takes the louder motor at each moment: its magnitude is the linear interpolation between
# the two keyframes around the time, and the pattern ends after its last keyframe. A pattern with
# `looping` set runs until StopRumblePattern (capped at LOOP_CAP seconds, counted).
#
# The shake shifts the camera's lens (an off-centre frustum), so the whole picture moves alike, near
# and far. Moving the camera instead shakes who stands before it, such as in a conversation, while
# the walls behind them stand still. The node's transform is untouched: the shake cannot fight the
# conversation camera, the orbit camera or a camera animation, which set it. A shot placed once and
# left alone is still shaken and comes back exactly.
#
# Owner-decided: a toned-down shake is kept though the PC has none. The
# interpolation and the use of the louder motor are ours.
extends RefCounted

## The most patterns that run at once; a further one replaces the oldest (counted).
const MAX_ACTIVE := 8
## A looping pattern that nobody stops ends after this many seconds (counted).
const LOOP_CAP := 60.0
## How far the picture moves at most at magnitude 1, as the tangent of the angle: about 8 pixels at
## 1080p, the same as in the Siloxide frontend. The original PC has no camera rumble; Cotoroid keeps
## a toned-down shake, and the direction is smoothed so it trembles, not jitters.
const AMPLITUDE := 0.008
## Seconds the noise direction takes to close most of the way to a new random one.
const SMOOTH := 0.05
var _noise := Vector2.ZERO

var _active: Array = []
var _rng := RandomNumberGenerator.new()
## Counters: started, stopped, unknown (a pattern the table has no row for), empty (a row with no
## keyframes), replaced (the oldest dropped at the cap), loop_capped.
var counts := {"started": 0, "stopped": 0, "unknown": 0, "empty": 0, "replaced": 0, "loop_capped": 0}


func _init() -> void:
	# Presentation-only noise: never the core's random numbers.
	_rng.seed = 0x5EED


## The keyframes `[[time, magnitude], ...]` of one motor (`side` is "l" or "r") of a table row.
static func keyframes(row: Dictionary, side: String) -> Array:
	var out: Array = []
	var n := clampi(int(row.get(side + "samples", "0")), 0, 16)
	for i in range(1, n + 1):
		var m_key := "%smagnitude%d" % [side, i]
		var t_key := "%stime%d" % [side, i]
		if not row.has(m_key) or not row.has(t_key):
			continue
		out.append([float(row[t_key]), clampf(float(row[m_key]), 0.0, 1.0)])
	out.sort_custom(func(a: Array, b: Array) -> bool: return a[0] < b[0])
	return out


## The magnitude of `frames` at `t`: the first magnitude before the first keyframe, the linear
## interpolation between two, and 0 after the last.
static func level_at(frames: Array, t: float) -> float:
	if frames.is_empty():
		return 0.0
	if t <= float(frames[0][0]):
		return float(frames[0][1])
	for i in range(1, frames.size()):
		var a: Array = frames[i - 1]
		var b: Array = frames[i]
		if t < float(b[0]):
			var span := float(b[0]) - float(a[0])
			return float(a[1]) if span <= 0.0 else lerpf(float(a[1]), float(b[1]), (t - float(a[0])) / span)
	return 0.0


## The pattern a table row describes: `{looping, l, r, length}`; `length` 0 means no keyframes.
static func parse(row: Dictionary) -> Dictionary:
	var l := keyframes(row, "l")
	var r := keyframes(row, "r")
	var length := 0.0
	for frames in [l, r]:
		if not frames.is_empty():
			length = maxf(length, float(frames[frames.size() - 1][0]))
	return {"looping": int(row.get("looping", "0")) != 0, "l": l, "r": r, "length": length}


## Starts `pattern` from `row` (its table row; empty when the table has none).
func play(pattern: int, row: Dictionary) -> void:
	if row.is_empty():
		counts["unknown"] += 1
		push_warning("screen_shake: rumble pattern %d has no row in rumble.2da" % pattern)
		return
	var p := parse(row)
	if p["l"].is_empty() and p["r"].is_empty():
		counts["empty"] += 1
		return
	stop(pattern, false)
	if _active.size() >= MAX_ACTIVE:
		_active.pop_front()
		counts["replaced"] += 1
	p["pattern"] = pattern
	p["age"] = 0.0
	_active.append(p)
	counts["started"] += 1


## Ends `pattern` (StopRumblePattern; nothing to end is not an error).
func stop(pattern: int, counted := true) -> void:
	for i in range(_active.size() - 1, -1, -1):
		if int(_active[i]["pattern"]) == pattern:
			_active.remove_at(i)
			if counted:
				counts["stopped"] += 1


func active_count() -> int:
	return _active.size()


## The strength (0 to 1, the sum of the running patterns, clamped) at this moment.
func strength() -> float:
	var total := 0.0
	for p in _active:
		total += maxf(level_at(p["l"], float(p["age"])), level_at(p["r"], float(p["age"])))
	return clampf(total, 0.0, 1.0)


## Shifts the lens of `cam` by `offset` (see `step`); zero gives the camera its own lens back.
## `near` and `fov` must be this frame's, so call it after the camera has been placed.
static func shift_lens(cam: Camera3D, offset: Vector2) -> void:
	if cam.projection == Camera3D.PROJECTION_ORTHOGONAL:
		return
	if offset == Vector2.ZERO:
		if cam.projection != Camera3D.PROJECTION_PERSPECTIVE:
			cam.projection = Camera3D.PROJECTION_PERSPECTIVE
		return
	var height := 2.0 * cam.near * tan(deg_to_rad(cam.fov) * 0.5)
	cam.set_frustum(height, offset * cam.near, cam.near, cam.far)


## Advances every pattern by `delta` seconds and returns how far the picture moves in this frame, as
## tangents of the angles across and up.
func step(delta: float) -> Vector2:
	var total := 0.0
	for i in range(_active.size() - 1, -1, -1):
		var p: Dictionary = _active[i]
		p["age"] = float(p["age"]) + delta
		var age: float = p["age"]
		if p["looping"]:
			if age >= LOOP_CAP:
				counts["loop_capped"] += 1
				push_warning("screen_shake: looping rumble pattern %d ran %d s without StopRumblePattern; ended" % [int(p["pattern"]), int(LOOP_CAP)])
				_active.remove_at(i)
				continue
			age = fposmod(age, maxf(float(p["length"]), 0.001))
		elif age >= float(p["length"]):
			_active.remove_at(i)
			continue
		total += maxf(level_at(p["l"], age), level_at(p["r"], age))
	if total <= 0.0:
		_noise = Vector2.ZERO
		return Vector2.ZERO
	var level := clampf(total, 0.0, 1.0) * AMPLITUDE
	var want := Vector2(_rng.randf_range(-1.0, 1.0), _rng.randf_range(-1.0, 1.0))
	_noise = _noise.lerp(want, 1.0 - exp(-clampf(delta, 0.0, 0.1) / SMOOTH))
	return _noise * level
