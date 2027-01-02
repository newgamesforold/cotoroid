// SPDX-License-Identifier: GPL-3.0-or-later
//
// Grass tufts (scripts/grass.gd, effects-gaps audit D1). One MultiMesh per chunk of floor, every
// instance a few crossed, vertically divided quads; the area's `Grass_TexName` is a 2x2 atlas of
// tuft pictures and the instance's custom data picks the quarter. Presentation only.
//
// reone (scene/node/grass.cpp, glsl/v_grass.glsl, f_rtr_grass.glsl, commit 9417f636) turns a flat
// camera-facing quad toward the ground with distance and multiplies it by the room lightmap. Here
// the tufts are crossed quads that bend in the wind (`WindPower`), lean away from
// the party and shrink into the ground at the far edge. The light is the ground's: the instance's colour is the
// lightmap of the floor under the tuft (scripts/grass.gd), drawn as room_lightmap.gdshader draws the floor, with
// real-time light on top and an upward normal like the ground's.
shader_type spatial;
render_mode cull_disabled, specular_disabled, ambient_light_disabled, diffuse_lambert;

#include "res://shaders/lightmap_light.gdshaderinc"
#include "res://shaders/fx_time.gdshaderinc"

uniform sampler2D atlas : source_color, filter_linear_mipmap, repeat_disable;
// As in room_lightmap.gdshader.
uniform float lightmap_gain = 1.0;
uniform float classic = 0.0;
// The colour the area gives its grass (`Grass_Emissive`), as stored; black where it gives none. It takes the place of
// the floor's light (ADR-0039 amendment 11).
uniform vec3 own_colour = vec3(0.0);
// How far the tops bend at full wind, as a share of the tuft's height; 0 switches the sway off.
uniform float sway_amount = 0.0;
// Gust travel direction on the ground, and its speed in metres per second.
uniform vec2 wind_dir = vec2(0.8, 0.6);
uniform float wind_speed = 2.5;
// Party members that push the grass aside: xyz position, w radius (0 = unused).
uniform vec4 pushers[4];
// Tufts shrink into the ground between these distances from the camera.
uniform float fade_start = 22.0;
uniform float fade_end = 32.0;
// The darkest share at the root of a tuft, where blades overlap and the ground shades them.
uniform float root_shade = 0.55;

varying vec2 atlas_uv;
varying float height01;
varying vec3 floor_light;

void vertex() {
	// INSTANCE_CUSTOM: x quarter of the atlas (0 UL, 1 UR, 2 LL, 3 LR), y phase, z, w unused.
	float quarter = floor(INSTANCE_CUSTOM.x + 0.5);
	atlas_uv = UV * 0.5 + vec2(0.5 * mod(quarter, 2.0), 0.5 * floor(quarter * 0.5));
	height01 = 1.0 - UV.y;
	floor_light = COLOR.rgb;

	vec3 base = MODEL_MATRIX[3].xyz;
	vec3 world = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	float rise = world.y - base.y;
	float h = height01;

	// Wind: a gust front that travels across the floor, a slower swell, and a per-tuft flutter.
	float t = cot_fx_time;
	float front = sin(dot(base.xz, normalize(wind_dir)) * 0.45 - t * wind_speed);
	float swell = sin(dot(base.xz, vec2(-wind_dir.y, wind_dir.x)) * 0.21 + t * 0.7);
	float flutter = sin(t * 4.3 + INSTANCE_CUSTOM.y * 6.2831);
	float bend = (0.55 * front + 0.3 * swell + 0.15 * flutter + 0.35) * sway_amount * h * h;
	world.xz += normalize(wind_dir) * bend * rise;

	// Party members: lean away from them, more at the top, and flatten a little.
	for (int i = 0; i < 4; i++) {
		vec4 p = pushers[i];
		if (p.w > 0.0) {
			vec2 away = base.xz - p.xz;
			float d = length(away);
			float k = clamp(1.0 - d / p.w, 0.0, 1.0);
			k *= k;
			world.xz += (away / max(d, 0.05)) * k * h * h * rise * 0.9;
			world.y -= k * h * h * rise * 0.35;
		}
	}

	// Far edge: shrink toward the root.
	float dist = length(base - CAMERA_POSITION_WORLD);
	float grow = 1.0 - smoothstep(fade_start, fade_end, dist);
	world.y = base.y + (world.y - base.y) * grow;

	NORMAL = (VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz;
	POSITION = PROJECTION_MATRIX * (VIEW_MATRIX * vec4(world, 1.0));
}

void fragment() {
	vec4 c = texture(atlas, atlas_uv);
	ALPHA = c.a;
	// Hashed, not cut: the blades are a pixel or two wide, and the mip levels average them into a faint
	// alpha that a cut-off would throw away. The hash keeps the coverage.
	ALPHA_HASH_SCALE = 1.0;
	float shade = mix(root_shade, 1.0, smoothstep(0.0, 0.7, height01));
	vec3 base = c.rgb * shade;
	ALBEDO = base * (1.0 - classic);
	if (any(greaterThan(own_colour, vec3(0.0)))) {
		EMISSION = linear_light(stored_value(base) * own_colour) * lightmap_gain;
	} else {
		EMISSION = base * baked_light(base, floor_light, vec3(0.0, 1.0, 0.0), FRAGCOORD.xy) * lightmap_gain;
	}
	ROUGHNESS = 1.0;
	NORMAL = (VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz;
}
