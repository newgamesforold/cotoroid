// SPDX-License-Identifier: GPL-3.0-or-later
//
// Clouds and stars over a sky surface (scripts/fx_atmosphere.gd), at tier 2 and up. It is the
// second pass of the sky material that surface_materials.gd builds for a model whose
// material is marked as a sky (`extras.kotor.surface.sky`): the sky texture is drawn as the
// content paints it, and this pass only adds light on top, so a sky with the classic look
// is the sky texture underneath. The pass decides from the texture itself: soft clouds
// that drift and shift with the camera (two layers from tier 3, each a flat layer at its
// own height, which gives the parallax) over the bright parts of the sky, twinkling stars
// over the black parts. Cut-out parts (alpha) get nothing. Presentation only.
shader_type spatial;
render_mode unshaded, blend_add, fog_disabled, depth_draw_never;

global uniform float cot_fx_tier;
#include "res://shaders/fx_time.gdshaderinc"

uniform sampler2D albedo_tex : source_color, filter_linear_mipmap, repeat_enable;
uniform vec4 albedo_color : source_color = vec4(1.0);
uniform float cloud_gain = 0.6;
uniform float star_gain = 2.2;
// Wind of the cloud layers, metres per second.
uniform vec2 wind = vec2(14.0, 6.0);

varying vec3 world_pos;

float hash12(vec2 p) {
	vec3 p3 = fract(vec3(p.xyx) * 0.1031);
	p3 += dot(p3, p3.yzx + 33.33);
	return fract((p3.x + p3.y) * p3.z);
}

float hash13(vec3 p) {
	p = fract(p * 0.1031);
	p += dot(p, p.zyx + 31.32);
	return fract((p.x + p.y) * p.z);
}

float value_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash12(i), hash12(i + vec2(1.0, 0.0)), f.x),
			mix(hash12(i + vec2(0.0, 1.0)), hash12(i + vec2(1.0, 1.0)), f.x), f.y);
}

float fbm(vec2 p) {
	float a = 0.5;
	float s = 0.0;
	for (int i = 0; i < 4; i++) {
		s += a * value_noise(p);
		p = p * 2.03 + 11.7;
		a *= 0.5;
	}
	return s;
}

// A flat layer of cloud at `altitude` metres, seen along `dir`: where the ray meets the layer
// is where the noise is read, so a camera that moves sees the layer slide against the sky.
float cloud_layer(vec3 dir, vec3 eye, float altitude, float cell, float speed) {
	vec2 hit = eye.xz + dir.xz * (altitude / max(dir.y, 0.05));
	float f = fbm(hit / cell + wind * (speed * cot_fx_time / cell));
	return smoothstep(0.46, 0.80, f);
}

float stars(vec3 dir) {
	vec3 p = dir * 70.0;
	vec3 cell = floor(p);
	vec3 local = fract(p) - 0.5;
	float h = hash13(cell);
	if (h < 0.55) {
		return 0.0;
	}
	vec3 centre = (vec3(hash13(cell + 3.1), hash13(cell + 7.7), hash13(cell + 11.3)) - 0.5) * 0.6;
	float d = length(local - centre);
	float radius = 0.09 + 0.07 * hash13(cell + 5.5);
	float point = 1.0 - smoothstep(0.0, radius, d);
	float twinkle = 0.55 + 0.45 * sin(cot_fx_time * (1.5 + 3.0 * hash13(cell + 1.3)) + h * 40.0);
	return point * point * twinkle * (0.4 + 0.6 * h);
}

void vertex() {
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

void fragment() {
	vec4 base = texture(albedo_tex, UV) * albedo_color;
	float luma = dot(base.rgb, vec3(0.299, 0.587, 0.114));
	vec3 eye = CAMERA_POSITION_WORLD;
	vec3 dir = normalize(world_pos - eye);
	vec3 col = vec3(0.0);

	float above = smoothstep(0.02, 0.35, dir.y);
	float bright = smoothstep(0.10, 0.40, luma);
	float c = cloud_layer(dir, eye, 1500.0, 900.0, 1.0);
	if (cot_fx_tier >= 3.0) {
		c = max(c, 0.75 * cloud_layer(dir, eye, 3600.0, 2000.0, 0.6));
	}
	col += base.rgb * c * cloud_gain * above * bright * (1.0 - 0.4 * luma);

	float dark = 1.0 - smoothstep(0.02, 0.07, luma);
	col += vec3(0.85, 0.92, 1.0) * stars(dir) * star_gain * dark * smoothstep(0.0, 0.2, dir.y);

	ALBEDO = col * base.a;
	ALPHA = 1.0;
}
