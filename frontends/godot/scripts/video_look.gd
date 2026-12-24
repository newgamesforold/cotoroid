# SPDX-License-Identifier: GPL-3.0-or-later
#
# The screen look a video effect gives (EnableVideoEffect / DisableVideoEffect, and a conversation
# entry's `CamVidEffect`; effects-gaps ADR-0029 amendment 6). Presentation only.
#
# The effect is a row of `videoeffects.2da`, and the columns say what it does:
#   enablesaturation  1: pull the colour toward grey by `saturation` (1 = unchanged, 0 = grey) and
#                     multiply it by (`modulationred`, `modulationgreen`, `modulationblue`);
#   enablescannoise   1: scan lines, a slow rolling band and a little noise.
# Row 0 (a security camera) is `saturation` 0.15, a (1, 1.4, 2) modulation and scan noise: a washed
# out, blue-green picture with scan lines. The Godot look is the shader below; it reads the 3D scene
# only (the layer sits under the HUD and the panels, and the fade covers it).
#
# Which effect is wanted: the conversation entry's, else the script's; none draws nothing. A row
# the table does not have is counted and warned about, and draws nothing.
#
# PROVISIONAL: the look of the scan noise (line count, band, grain) is Godot's own;
# only the saturation and modulation figures are the table's.
extends ColorRect

const SHADER := """
shader_type canvas_item;
uniform sampler2D screen_tex : hint_screen_texture, filter_linear;
uniform bool use_colour = false;
uniform float saturation = 1.0;
uniform vec3 modulation = vec3(1.0);
uniform bool scan = false;
uniform float clock = 0.0;
uniform float lines = 270.0;

float hash(vec2 p) {
	return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

void fragment() {
	vec3 c = textureLod(screen_tex, SCREEN_UV, 0.0).rgb;
	if (use_colour) {
		float g = dot(c, vec3(0.299, 0.587, 0.114));
		c = mix(vec3(g), c, saturation) * modulation;
	}
	if (scan) {
		float line = 0.5 + 0.5 * sin(SCREEN_UV.y * lines * 6.2831853);
		c *= 0.82 + 0.18 * line;
		float band = smoothstep(0.0, 0.5, 1.0 - abs(fract(SCREEN_UV.y - clock * 0.08) - 0.5) * 2.0);
		c *= 1.0 + 0.10 * band;
		c += (hash(SCREEN_UV * 713.0 + floor(clock * 24.0)) - 0.5) * 0.07;
	}
	COLOR = vec4(clamp(c, 0.0, 1.0), 1.0);
}
"""

## The effect drawn now, -1 for none.
var effect := -1
## Counters: applied, unknown (a row the table lacks), cleared.
var counts := {"applied": 0, "unknown": 0, "cleared": 0}

var _material: ShaderMaterial
## One shader for every look: what effect_rehearsal.gd had compiled serves the scene's own.
static var _shader: Shader


func _init() -> void:
	name = "VideoLook"
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_preset(Control.PRESET_FULL_RECT)
	color = Color(0, 0, 0, 0)
	_material = ShaderMaterial.new()
	if _shader == null:
		_shader = Shader.new()
		_shader.code = SHADER
	_material.shader = _shader
	material = _material
	visible = false


## Drops the shared shader (fx_caches.gd: the game is quitting).
static func release_caches() -> void:
	_shader = null


## The shader settings a table row describes: `{use_colour, saturation, modulation, scan}`.
static func look_of(row: Dictionary) -> Dictionary:
	return {
		"use_colour": int(float(row.get("enablesaturation", "0"))) != 0,
		"saturation": float(row.get("saturation", "1")),
		"modulation": Vector3(float(row.get("modulationred", "1")), float(row.get("modulationgreen", "1")), float(row.get("modulationblue", "1"))),
		"scan": int(float(row.get("enablescannoise", "0"))) != 0,
	}


## Draws effect `id` (`row` is its table row) or, for -1, nothing. A repeat changes nothing.
func set_effect(id: int, row: Dictionary) -> void:
	if id == effect:
		return
	if id < 0:
		effect = -1
		visible = false
		counts["cleared"] += 1
		return
	if row.is_empty():
		counts["unknown"] += 1
		push_warning("video_look: video effect %d has no row in videoeffects.2da" % id)
		effect = id
		visible = false
		return
	var look := look_of(row)
	_material.set_shader_parameter("use_colour", look["use_colour"])
	_material.set_shader_parameter("saturation", look["saturation"])
	_material.set_shader_parameter("modulation", look["modulation"])
	_material.set_shader_parameter("scan", look["scan"])
	effect = id
	visible = true
	counts["applied"] += 1


func _process(_delta: float) -> void:
	if visible:
		_material.set_shader_parameter("clock", float(Time.get_ticks_msec()) / 1000.0)
