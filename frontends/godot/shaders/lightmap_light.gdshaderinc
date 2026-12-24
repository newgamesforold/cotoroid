// SPDX-License-Identifier: GPL-3.0-or-later
//
// How a surface takes baked light (`baked_light`), for the rooms and props that have a lightmap
// (lightmap_sample.gdshaderinc) and the grass that takes the floor's (fx_grass.gdshader). A little screen-space
// noise breaks up the banding of an 8-bit gradient, except at tier 0.
global uniform float cot_fx_tier;
// The area's sun (area_lighting.gd `_set_area_sun`): its ambient and diffuse colours as stored values, black in an area
// without one, and the direction toward it in the world.
global uniform vec3 cot_sun_ambient;
global uniform vec3 cot_sun_diffuse;
global uniform vec3 cot_sun_dir;

// Noise of about one 8-bit step, different per pixel, added to the stored lightmap value.
vec3 lightmap_dither(vec2 screen_px) {
	if (cot_fx_tier < 0.5) {
		return vec3(0.0);
	}
	float n = fract(52.9829189 * fract(dot(screen_px, vec2(0.06711056, 0.00583715))));
	return vec3((n - 0.5) / 255.0);
}

vec3 stored_value(vec3 c) {
	return mix(c * 12.92, 1.055 * pow(max(c, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c));
}

vec3 linear_light(vec3 c) {
	return mix(c / 12.92, pow((max(c, vec3(0.0)) + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), c));
}

// The light that a surface of the linear colour `base` takes from the linear lightmap colour `baked`: multiply
// `base` by it. The original multiplies the two stored 8-bit values, and the lightmaps were painted for that.
// Multiplying linear light instead is nearly the same in the light but far too dark in the dark, where the sRGB curve
// is a straight line: 0.2 of a 0.2 texture showed as 0.014 and not 0.04 (ADR-0039 amendment 8).
// The area's sun falls on top, by the surface's normal `n` in the world, before the product.
vec3 baked_light(vec3 base, vec3 baked, vec3 n, vec2 screen_px) {
	vec3 b = max(base, vec3(0.00001));
	vec3 sun = cot_sun_ambient + cot_sun_diffuse * max(dot(n, cot_sun_dir), 0.0);
	vec3 light = clamp(stored_value(baked) + sun + lightmap_dither(screen_px), vec3(0.0), vec3(1.0));
	return linear_light(stored_value(b) * light) / b;
}
