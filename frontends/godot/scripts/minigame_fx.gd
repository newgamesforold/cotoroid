# SPDX-License-Identifier: GPL-3.0-or-later
#
# Effects and sound of the real minigames (protocol v36, ADR-0049; specs/minigame.md section 10). Presentation only:
# every cue is an event the core sent (shot, bullet ended, damaged, follower died), drawn and heard with what the
# content names for it (the bank's fire and collision sounds, the follower's Death sound, the bullet's own "explode"
# and the fighter's own "die" clips). Nothing here decides an outcome or reaches the core.
#
# Tiers (scripts/modern_fx.gd):
#   0  the original look: the content's clips and sounds only (a bullet's "explode", a fighter's "die");
#   1+ the same, plus Godot's effects through the existing scripts: a spark burst (fx_combat_vfx.gd) where a bullet
#      hits, an explosion (explosion_fx.gd) where a craft is destroyed, a widened field of view with the speed
#      (the core's speed blur) and a short flash when the player's craft is hit.
# The effects follow the game clock: while the core holds it, they stand still.
extends Node3D

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const FX_VFX := preload("res://scripts/fx_combat_vfx.gd")

const MAX_LIVE := 16
## The sparks where a bullet hits: a small warm burst (the spec shape of fx_combat_vfx.gd `classify_small`).
const HIT_SPEC := {"kind": "burst", "peak": 1.0, "radius": 0.9, "colour": Color(1.0, 0.7, 0.35), "count": 6, "light": true, "life": 0.8, "loops": false}
## Widest field of view the speed adds, in degrees, at the full speed blur.
const SPEED_FOV_DEG := 12.0

var world: Object
var audio: Node
var camera: Camera3D
var _live: Array = []
var _flash: ColorRect
var _flash_left := 0.0
var _blur_smooth := 0.0
var counts := {"sounds": 0, "hits": 0, "explosions": 0, "flashes": 0}


func setup(world_: Object, camera_: Camera3D, audio_: Node) -> void:
	world = world_
	camera = camera_
	audio = audio_
	var layer := CanvasLayer.new()
	layer.layer = 5
	add_child(layer)
	_flash = ColorRect.new()
	_flash.set_anchors_preset(Control.PRESET_FULL_RECT)
	_flash.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_flash.color = Color(1.0, 0.25, 0.15, 0.0)
	layer.add_child(_flash)


## Plays a content sound at a place (the audio frontend's positional combat cue); an empty name is silence.
func sound(resref: String, at: Vector3) -> void:
	if resref == "" or audio == null or not audio.has_method("play_combat_cue"):
		return
	if audio.play_combat_cue(resref, at):
		counts["sounds"] += 1


## A bullet hit something at `at`: the bank's collision sound, sparks at tier 1 and up.
func hit(at: Vector3, collision_sound: String) -> void:
	sound(collision_sound, at)
	counts["hits"] += 1
	if not MODERN_FX.at_least(MODERN_FX.LOW) or _live.size() >= MAX_LIVE:
		return
	var fx := FX_VFX.new()
	fx.build(HIT_SPEC)
	_add(fx, at, float(HIT_SPEC.life))


## A craft was destroyed at `at`: its Death sound, an explosion at tier 1 and up. `radius_m` is the craft's size.
func destroyed(at: Vector3, death_sound: String, radius_m: float) -> void:
	sound(death_sound, at)
	counts["explosions"] += 1
	if not MODERN_FX.at_least(MODERN_FX.LOW) or _live.size() >= MAX_LIVE:
		return
	var fx := EXPLOSION.new()
	fx.build(EXPLOSION.default_spec(clampf(radius_m * 0.35, 1.0, 9.0)))
	_add(fx, at, float(fx.life))


## The player's craft was hit: a short red flash at tier 1 and up.
func player_hit() -> void:
	if not MODERN_FX.at_least(MODERN_FX.LOW):
		return
	_flash_left = 0.25
	counts["flashes"] += 1


func _add(fx: Node3D, at: Vector3, life: float) -> void:
	fx.top_level = true
	add_child(fx)
	fx.global_position = at
	_live.append({"node": fx, "left": life})


## One frame. `view` is the moving state, `delta` real seconds (0 while the clock is held).
func step(view: Dictionary, delta: float, base_fov: float) -> void:
	var held: bool = world != null and bool(world.audio_clock_held())
	var dt := 0.0 if held else delta
	for i in range(_live.size() - 1, -1, -1):
		var e: Dictionary = _live[i]
		var node: Node3D = e.node
		if not is_instance_valid(node):
			_live.remove_at(i)
			continue
		if node.has_method("set_held"):
			node.set_held(held)
		e["left"] = float(e.left) - dt
		var over: bool = float(e.left) <= 0.0
		if node.has_method("advance"):
			over = not node.advance(dt) or over
		if over:
			node.queue_free()
			_live.remove_at(i)
	if _flash != null:
		_flash_left = maxf(0.0, _flash_left - dt)
		_flash.color.a = clampf(_flash_left / 0.25, 0.0, 1.0) * 0.28
	_speed(view, dt, base_fov)


# The core's speed blur (in thousandths, -1 for none) widens the field of view while it lasts.
func _speed(view: Dictionary, dt: float, base_fov: float) -> void:
	if camera == null:
		return
	var blur := float(int(view.get("speed_blur_milli", -1))) / 1000.0
	var want := 0.0
	if MODERN_FX.at_least(MODERN_FX.LOW) and blur > 0.0:
		want = clampf(blur, 0.0, 1.0)
	_blur_smooth = lerpf(_blur_smooth, want, clampf(dt * 4.0, 0.0, 1.0))
	camera.fov = base_fov + SPEED_FOV_DEG * _blur_smooth
