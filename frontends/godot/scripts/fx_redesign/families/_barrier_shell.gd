# SPDX-License-Identifier: GPL-3.0-or-later
#
# The body shell of the Force barriers (families/barrier.gd): the content's own Force-shield look,
# drawn for the whole time the barrier stands. The content gives these powers a procedural shell
# (`progfx`: the creature's meshes drawn again a hair larger in an effect texture, additive,
# scrolling; scripts/prog_fx.gd); the pre-redesign looks showed it for 1.5 s at the cast, and the owner
# preferred it to the redesign's rim (brief 11.8). So the redesign draws that same shell, from the
# same data (the texture the effect row names), but holds it for the barrier's life, a little
# stronger (`gain` is the 0.85 of the original times 1.25 or more, a larger `grow` than the
# original's 1 cm), fades it in over 0.3 s and out over 0.4 s, dips it when a hit lands and flares
# it when the barrier turns an attack.
# Same interface the barrier's other shell (status_look.gd) has: `set_held`, `flare`, `begin_end`,
# `advance(dt) -> bool` (false once it has faded out), plus `set_dip`.
extends Node3D

const PROG := preload("res://scripts/prog_fx.gd")

const IN_S := 0.3
const OUT_S := 0.4
const BREATH_HZ := 0.4
const BREATH := 0.06             # the shell breathes by 6 % of its brightness
const FLARE_BOOST := 0.6         # a turned attack brightens it by 60 % ...
const FLARE_S := 0.3             # ... falling back over this long

var gain := 1.06                 # brightness while idle (the original: 0.85)
var phase := "in"                # in, idle, out
var shell: Node3D                # the prog_fx.gd node
var held := false
var _t := 0.0                    # seconds in the current phase
var _age := 0.0
var _flare := 0.0
var _dip := 1.0
var _twins := 0


## Draws the shell on `body` with `texture`. Returns how many meshes got a twin.
func attach(body: Node3D, texture: Texture2D, style: Dictionary) -> int:
	gain = float(style.get("gain", gain))
	shell = PROG.new()
	add_child(shell)
	_twins = int(shell.attach(body, texture))
	if _twins > 0:
		shell.material.grow_amount = float(style.get("grow", 0.014))
		_apply(0.0)
	return _twins


func twin_count() -> int:
	return _twins


func set_held(value: bool) -> void:
	held = value


## The barrier turned an attack: the shell brightens and falls back over 0.3 s.
func flare() -> void:
	_flare = 1.0


## The rim's brightness factor (1 normally; 0.15 right after a landed hit, see barrier.gd).
func set_dip(factor: float) -> void:
	_dip = factor


## The barrier ends: the shell fades out. Returns the seconds it takes.
func begin_end() -> float:
	if phase != "out":
		phase = "out"
		_t = 0.0
	return OUT_S


## The brightness the material shows now: gain x fade x dip x breath x flare.
func level() -> float:
	var fade := 1.0
	if phase == "in":
		fade = clampf(_t / IN_S, 0.0, 1.0)
		fade = 1.0 - (1.0 - fade) * (1.0 - fade)
	elif phase == "out":
		fade = clampf(1.0 - _t / OUT_S, 0.0, 1.0)
	var breath := 1.0 + BREATH * sin(_age * TAU * BREATH_HZ)
	return gain * fade * _dip * breath * (1.0 + FLARE_BOOST * _flare)


func advance(dt: float) -> bool:
	var step := 0.0 if held else maxf(dt, 0.0)
	_t += step
	_age += step
	_flare = maxf(_flare - step / FLARE_S, 0.0)
	if shell == null or not is_instance_valid(shell):
		return false
	if not shell.advance(step):
		return false
	if phase == "in" and _t >= IN_S:
		phase = "idle"
		_t = 0.0
	_apply(step)
	return not (phase == "out" and _t >= OUT_S)


func _apply(_step: float) -> void:
	var l := level()
	var mat: StandardMaterial3D = shell.material
	mat.albedo_color = Color(l, l, l, 1.0)
