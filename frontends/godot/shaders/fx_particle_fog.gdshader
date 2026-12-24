// SPDX-License-Identifier: GPL-3.0-or-later
//
// The haze body of fill smoke (scripts/fx_particles.gd `_make_haze`): a box FogVolume where an emitter of fill smoke
// (`is_fill`: a corridor full of fumes, a haze) stands, drawn into Godot's volumetric fog at tiers 3 and
// 4. It is the air the puffs billow in, so it must read as haze you stand in, never as a shape:
//   - the density is low-frequency noise (features of 2 m and more, because a froxel is about a metre and wipes out anything
//     finer) bent by a second noise field, a domain warp;
//   - it churns on its own clock. Stationary smoke barely moves, so a field that flows at the emitter's speed froze: two warp layers and a second density layer scroll in different directions at 0.1 to 0.2 m/s
//     whatever the emitter does, so the shapes never hold and never slide as one piece either;
//   - it falls to zero at every face of the box (a smooth fade over `edge` of the half-size, not an ellipsoid core), so no box
//     and no ball shows; a little denser low down, as haze lies;
//   - it lights up in the scene's lights (the fog's albedo) and has a faint light of its own (`emission_level`), so a dark
//     corridor still shows the grey of the puffs.
// Presentation only.
shader_type fog;

#include "res://shaders/fx_time.gdshaderinc"

uniform float density = 0.1;
uniform vec4 albedo : source_color = vec4(0.7, 0.7, 0.72, 1.0);
uniform float emission_level = 0.14;
uniform sampler3D noise : repeat_enable;
// Noise texture periods per metre (the texture holds about 2.5 cells, so a feature is 1 / scale / 2.5 metres).
uniform float scale = 0.14;
// Metres per second: the emitter's own flow, then the minimum churn that two layers always have.
uniform vec3 flow = vec3(0.04, 0.1, 0.03);
uniform vec3 drift_warp = vec3(0.13, 0.02, 0.07);
uniform vec3 drift_layer = vec3(-0.09, 0.05, -0.16);
uniform float warp = 0.9;
// The density's contrast: below `lo` is the thin air between the billows, above `hi` the thick of them.
uniform float lo = 0.3;
uniform float hi = 0.7;
uniform float thin = 0.25;
// How much of the half-size of the box fades to zero at its sides, and at its top.
uniform float edge = 0.5;
uniform float edge_top = 0.6;
// Written by the script when a clip keys the emitter (0 to 1).
uniform float level = 1.0;

void fog() {
	float t = cot_fx_time;
	vec3 here = WORLD_POSITION;
	// The warp field: three offsets of one noise read, scrolling its own way.
	vec3 wp = (here - drift_warp * t) * scale * 0.7;
	vec3 bend = vec3(
		texture(noise, wp).r,
		texture(noise, wp + vec3(0.37, 0.11, 0.71)).r,
		texture(noise, wp + vec3(0.83, 0.52, 0.19)).r) - 0.5;
	// The main layer rides the emitter's flow; the second goes its own way and a little finer: the two never move as one.
	float n1 = texture(noise, (here - flow * t) * scale + bend * warp).r;
	float n2 = texture(noise, (here - drift_layer * t) * scale * 1.6 + vec3(0.2, 0.6, 0.4) + bend.zxy * warp * 0.6).r;
	float billows = smoothstep(lo, hi, n1 * 0.65 + n2 * 0.35);
	float body = mix(thin, 1.0, billows);
	// One at the middle of the box, zero at each side; the floor face is mostly under the floor, so it fades fast.
	vec3 u = 1.0 - abs(UVW * 2.0 - 1.0);
	float sides = smoothstep(0.0, edge, u.x) * smoothstep(0.0, edge, u.z);
	float below = smoothstep(0.0, 0.12, UVW.y);
	float above = smoothstep(0.0, edge_top, 1.0 - UVW.y);
	float foot = mix(1.35, 0.55, UVW.y);
	DENSITY = density * level * body * sides * below * above * foot;
	ALBEDO = albedo.rgb;
	EMISSION = albedo.rgb * emission_level;
}
