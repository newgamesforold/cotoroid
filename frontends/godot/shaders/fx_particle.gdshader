// SPDX-License-Identifier: GPL-3.0-or-later
//
// The draw shader of the modern GPU particles of fountain emitters (scripts/fx_particles.gd).
// One text, built into variants by the script, which puts defines in front of it:
//   ADDITIVE  blend add (the emitter's `lighten` blend), else blend mix
//   STREAK    the quad is long and turns about its own Y axis (the particle's travel
//             direction; the process material aligns Y to the velocity) to face the camera: sparks
//   LIT       tier 4: smoke is lit by the scene's lights (wrapped diffuse from a fake sphere
//             normal) on top of a faint glow of its own, instead of unshaded. Lit per vertex
//             (`vertex_lighting`, the puff's nine octagon vertices) and with the area's ambient colour
//             added here (`ambient_light_disabled`): per pixel, the lights, the shadows and the walk over
//             the actors' reflection probes cost up to 75 ms of GPU with the camera in fill smoke
//   SIXWAY    tiers 3 and 4, smoke and cloud, when the baked smoke set is there (scripts/fx_smoke_maps.gd, ADR-0004
//             section 30): the quad draws a frame of Cotoroid's own simulated smoke, lit from six sides, instead of the
//             content's texture. See the SIXWAY notes below the list of what this adds.
// What it adds to the original's flat camera-facing quad:
// * Soft edges: the alpha fades where the quad meets a surface (the depth texture), and where
//   the camera is inside or very near the particle (a puff of smoke never fills the screen).
// * A flipbook that blends between two frames, so the eight or sixteen frames of a smoke
//   texture do not tick over; the frame comes from the particle's animation phase.
// * HDR colour: `hdr` at birth falling to `hdr_end` at death, so fire and sparks are brighter
//   than white at first and the scene's glow blooms them; `flicker` is a fast brightness jitter
//   per particle.
// * Erosion: a drifting noise eats the particle's alpha as it ages, so a smoke puff breaks into
//   wisps instead of fading as a whole (tier 2 and up, stronger at 3 and up).
// * PUFF (smoke, steam, cloud: `puff` 1): the texture lookup is bent by a slow noise so no two puffs
//   share a round outline, the alpha is multiplied by an envelope that reaches zero before the
//   quad's edge (no square or disc cut-off), by a fade in at birth and out at death (no pop), and
//   the fade where the quad meets a surface is smooth (zero slope at the surface) and as long as
//   a share of the puff's own size, so it meets a floor in a haze and not in a line.
// * Screen-size thinning (puffs): of the puffs that are big on screen only a share is drawn, thicker, so fill
//   smoke the camera stands near does not pile hundreds of layers on every pixel (SCREEN_LOD_RADIUS).
// * SIXWAY (smoke, cloud, option B): the texture is a baked simulation, 8 x 8 frames that
//   are one puff's whole life (frame 0 at birth), in two lightmaps: what the smoke scatters toward the camera when a
//   unit light shines on it from +X, +Y, +Z (`map_pos` rgb) and from -X, -Y, -Z (`map_neg` rgb), and its coverage
//   (`map_pos` a); and a motion map (`map_mv`) with how far the smoke moves from each frame to the next. The key light
//   (`cot_fx_key_dir`, area_lighting.gd) is turned into the quad's own frame once per puff, in the vertex stage, and
//   its squared components weigh the six lightmap channels: a lit side, a dense dark core, a bright rim when the puff
//   is lit from behind, and the whole turns with the puff as it spins. The area's ambient is the mean of the six
//   channels. The frame blends with the next along the motion map (the smoke is warped forward and the next frame
//   backward, then mixed), so 64 frames play smoothly over the puff's life. It stays unshaded, no light() function:
//   per pixel lights walked the reflection probes and cost up to 75 ms (see LIT). The noise warp, erosion and edge
//   envelope of the content path are not used: the simulation carries the detail and its coverage is zero at the
//   frame's edge. The maps are data and linear: no `source_color`. Soft depth fade, near-camera fade, birth and
//   death fades, the screen-size thinning and the tint stay.
// All values come from the emitter's data (colour, alpha and size ramps are in the particle
// itself; the rest are uniforms the script sets from the controllers). Presentation only.
shader_type spatial;

global uniform float cot_fx_tier;
// The area's ambient colour (area_lighting.gd sets it): lit smoke adds it itself instead of taking the engine's.
global uniform vec4 cot_fx_ambient;
// SIXWAY: the key light (area_lighting.gd): the direction in the world, toward the light, and its colour.
global uniform vec3 cot_fx_key_dir;
global uniform vec4 cot_fx_key_color;
#include "res://shaders/fx_time.gdshaderinc"

#ifdef SIXWAY
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix;
#elif defined(LIT)
render_mode cull_disabled, depth_draw_never, blend_mix, specular_disabled, vertex_lighting, ambient_light_disabled;
#elif defined(ADDITIVE)
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;
#else
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix;
#endif

// The share of its life a particle may lose (scripts/fx_particles.gd `LIFE_SPREAD` sets the same).
const float LIFE_SPREAD = 0.2;

uniform sampler2D tex : source_color, filter_linear, repeat_disable;
uniform sampler2D noise_tex : filter_linear, repeat_enable;
uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;

uniform vec2 grid = vec2(1.0);
uniform float frame_last = 0.0;
uniform bool frame_loop = false;
uniform bool blend_frames = true;
// Written by the script when a clip keys the emitter: colour and alpha multiplier.
uniform vec4 tint_mul : source_color = vec4(1.0);
// Metres over which the alpha fades in from a surface behind the quad (0: off).
uniform float soft = 0.5;
// The most a puff's fade at a surface may reach (metres): the fade grows with the puff, so a big fill puff against a corridor's end wall faded away over its whole radius.
uniform float soft_max = 100.0;
// The camera is inside the particle when it is nearer than this many sizes; fades from 0.3 to 1.
uniform float near_sizes = 0.8;
uniform float hdr = 1.0;
uniform float hdr_end = 1.0;
uniform float flicker = 0.0;
uniform float erode = 0.0;
uniform float puff = 0.0;
// A puff view of fill smoke thickens its puffs by this (settings_graphics.gd FILL_ALPHA); 1 leaves them as they were.
uniform float gain = 1.0;
// Where a puff's alpha starts to fall towards its quad's edge (as a share of the radius); fill smoke holds it further out.
uniform float edge_start = 0.45;
// The emitter's render mode (scripts/emitters.gd `_MODES`): 0 faces the camera; 1
// (`billboard_to_local_z`) lies in the plane the emitter had when the particle was born (its KotOR X wide, Y high);
// 2 (`billboard_to_world_z`) lies flat in the world's horizontal plane, facing up, whatever the emitter's rotation;
// 3 (`aligned_to_world_z`) stands upright and turns about the world's vertical to face the camera, its height axis the
// world's vertical (v0.4.0); 4
// (`aligned_to_particle_dir`, low confidence) lies fixed in the particle's birth X-Z plane, its KotOR X wide and
// Z (glTF Y, the way it is launched) high, so it runs along its travel and does not turn to the camera. Not streaks.
uniform int mode = 0;
// How much nearer the camera a sheet lying in a plane (mode 1 or 2) is drawn, metres.
const float SHEET_LIFT = 0.04;
uniform float lit_glow = 0.35;

#ifdef SIXWAY
// The baked set (scripts/fx_smoke_maps.gd). Linear data, mips on, no repeat: a frame never borrows from the next sheet edge.
uniform sampler2D map_pos : filter_linear_mipmap, repeat_disable;
uniform sampler2D map_neg : filter_linear_mipmap, repeat_disable;
uniform sampler2D map_mv : filter_linear_mipmap, repeat_disable;
// Frames across and down (the stamp's `frames`).
uniform vec2 sheet = vec2(8.0, 8.0);
// `mv_range` of the stamp: a motion texel (rg - 0.5) * 2 * mv_range is a displacement in frame widths.
uniform float mv_range = 0.25;
// 1 / `light_scale` of the stamp: the maps hold the light times that.
uniform float light_decode = 1.0;
// How much the puff glows when the camera looks toward the key light (the forward scatter, Henyey-Greenstein, g 0.5).
uniform float scatter = 0.8;
// The key light's strength on the smoke, and the ambient's.
uniform float key_gain = 1.0;
// The puffs' alpha multiplier on this path (in place of the content path's 1.9 times `gain`).
uniform float six_gain = 1.0;
// Above 1: the baked maps hold light scattered a few times, but a dark room's ambient alone left the shaded undersides
// of thick smoke almost black (title look check).
uniform float ambient_gain = 1.8;
// A half texel in a frame's own UVs: sampling stays inside the frame (the maps hold the edge's nearest covered values anyway).
uniform float frame_inset = 0.002;
#endif

// Linear colour times the clip's tint, the camera-near fade and (puffs) the fade in and out of life: one value per particle,
// so the vertex stage works them out and the fragment stage only multiplies.
varying vec4 v_col;
varying float v_phase;
varying float v_seed;
varying float v_size;
varying float v_frame;
varying float v_fade;
// Puffs only: the power on (1 - alpha) that makes up for the puffs the screen-size thinning dropped (1: none dropped).
varying float v_comp;
#ifdef SIXWAY
// The six light weights of the puff in its own frame (+X +Y +Z, then -X -Y -Z; they sum to 1), the key and ambient
// colours in linear light, the forward-scatter boost and whether the puff is mirrored (one value per puff).
varying vec3 v_wpos;
varying vec3 v_wneg;
varying vec3 v_key;
varying vec3 v_amb;
varying float v_fwd;
varying float v_mirror;
#endif

// Screen-size thinning of puffs (smoke, steam, cloud). The cost of smoke is the layers of puffs over each pixel, not
// the shading: with the camera in fill smoke at 5120 x 1440 hundreds of puffs covered every pixel, and an empty
// fragment stage cost as much as this one (the title menu at Ultra: 28 ms). A puff whose radius on screen
// passes SCREEN_LOD_RADIUS (a share of half the screen's height) is drawn with probability k = (SCREEN_LOD_RADIUS /
// radius)^2, at least SCREEN_LOD_MIN, so the area the big puffs cover stays about the same however near they come;
// the kept ones are made thicker so that the layers together let as much through as before. A big puff on screen is
// a soft blur, so fewer, thicker layers of it look much the same. Which puffs go is decided by the particle's own
// random number (v_seed), so the same ones go and come back, fading over SCREEN_LOD_BAND of it.
const float SCREEN_LOD_RADIUS = 0.3;
const float SCREEN_LOD_MIN = 0.08;
const float SCREEN_LOD_BAND = 0.05;

vec3 srgb_lin(vec3 c) {
	return mix(pow((c + vec3(0.055)) / 1.055, vec3(2.4)), c / 12.92, lessThan(c, vec3(0.04045)));
}

vec4 frame_at(float k, vec2 uv) {
	float cx = mod(k, grid.x);
	float cy = floor(k / grid.x);
	return texture(tex, (uv + vec2(cx, cy)) / grid);
}

void vertex() {
	v_col = vec4(srgb_lin(COLOR.rgb) * tint_mul.rgb, COLOR.a * tint_mul.a);
	v_phase = clamp(INSTANCE_CUSTOM.y, 0.0, 1.0);
	v_frame = INSTANCE_CUSTOM.z;
	// A number that stays with the particle for its whole life: the process material gives each a random lifetime
	// factor in CUSTOM.w (1 - LIFE_SPREAD * random). Not INSTANCE_ID: the view-depth sort renumbers the particles.
	v_seed = clamp((1.0 - INSTANCE_CUSTOM.w) / LIFE_SPREAD, 0.0, 1.0);
	float sx = length(MODEL_MATRIX[0].xyz);
	vec3 centre_v = (VIEW_MATRIX * vec4(MODEL_MATRIX[3].xyz, 1.0)).xyz;
#ifdef STREAK
	float sy = length(MODEL_MATRIX[1].xyz);
	v_size = sy;
#else
	v_size = sx;
#endif
	// The camera is inside the particle: it fades from 0.3 to 1 of `near_sizes` sizes away.
	v_fade = smoothstep(0.3 * near_sizes * v_size, near_sizes * v_size, length(centre_v));
	v_comp = 1.0;
	if (puff > 0.5) {
		// No pop at birth or death, and the puff view's thickening.
#ifdef SIXWAY
		// The content path's 1.9 and the fill view's `gain` make up for the alpha its erosion and edge envelope take
		// away; the baked smoke loses none, and with them a corridor's haze became an opaque wall (s71-chief look
		// check). `six_gain` is this path's own.
		v_fade *= smoothstep(0.0, 0.06, v_phase) * (1.0 - smoothstep(0.88, 1.0, v_phase)) * six_gain;
#else
		v_fade *= smoothstep(0.0, 0.06, v_phase) * (1.0 - smoothstep(0.88, 1.0, v_phase)) * 1.9 * gain;
#endif
		// Thinned by screen size (see SCREEN_LOD_RADIUS): the share `k` of big puffs is kept, each fading out over a
		// band of seeds as the share shrinks, and the kept ones are thickened by 1 / k (v_comp, in the fragment stage).
		float r_screen = v_size * abs(PROJECTION_MATRIX[1][1]) / max(-centre_v.z, 0.01);
		float k = clamp(pow(SCREEN_LOD_RADIUS / max(r_screen, 1e-4), 2.0), SCREEN_LOD_MIN, 1.0);
		if (k < 1.0) {
			v_fade *= clamp((k + SCREEN_LOD_BAND - v_seed) / SCREEN_LOD_BAND, 0.0, 1.0);
			v_comp = 1.0 / min(k + 0.5 * SCREEN_LOD_BAND, 1.0);
		}
	}
	// A particle that draws nothing (the camera is in it, it is born or dead this frame, its alpha is zero) is
	// shrunk to a point, so none of its pixels run the fragment stage: the camera inside a cloud of fill smoke
	// otherwise shades the puffs round it over the whole screen for nothing.
	float keep = v_fade * v_col.a > 0.0 ? 1.0 : 0.0;
#ifdef STREAK
	vec3 up_v = normalize((VIEW_MATRIX * vec4(MODEL_MATRIX[1].xyz, 0.0)).xyz);
	vec3 side = cross(up_v, normalize(-centre_v));
	float l = length(side);
	vec3 right_v = l > 0.0001 ? side / l : vec3(1.0, 0.0, 0.0);
	MODELVIEW_MATRIX = mat4(vec4(right_v * sx * keep, 0.0), vec4(up_v * sy * keep, 0.0),
		vec4(cross(right_v, up_v) * sx * keep, 0.0), vec4(centre_v, 1.0));
#else
	float a = INSTANCE_CUSTOM.x;
	float s = sx * keep;
	// The height: the particle's own Y scale (`sizestart_y` and the rest, split scale), the width when it has none.
	float t = length(MODEL_MATRIX[1].xyz) * keep;
	mat4 world = mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], INV_VIEW_MATRIX[2], MODEL_MATRIX[3]);
	if (mode == 1) {
		// The particle's basis is the emitter's at its birth: KotOR X wide, Y (glTF -Z) high, Z (glTF Y) its normal.
		world = mat4(vec4(normalize(MODEL_MATRIX[0].xyz), 0.0), vec4(-normalize(MODEL_MATRIX[2].xyz), 0.0),
			vec4(normalize(MODEL_MATRIX[1].xyz), 0.0), MODEL_MATRIX[3]);
	} else if (mode == 2) {
		// World X wide, world KotOR Y (glTF -Z) high, facing up.
		world = mat4(vec4(1.0, 0.0, 0.0, 0.0), vec4(0.0, 0.0, -1.0, 0.0), vec4(0.0, 1.0, 0.0, 0.0), MODEL_MATRIX[3]);
	} else if (mode == 3) {
		vec3 up_w = vec3(0.0, 1.0, 0.0);
		vec3 side = cross(up_w, INV_VIEW_MATRIX[3].xyz - MODEL_MATRIX[3].xyz);
		float l = length(side);
		vec3 right_w = l > 0.0001 ? side / l : normalize(INV_VIEW_MATRIX[0].xyz);
		world = mat4(vec4(right_w, 0.0), vec4(up_w, 0.0), vec4(cross(right_w, up_w), 0.0), MODEL_MATRIX[3]);
	} else if (mode == 4) {
		// Along the particle's travel: its birth X wide, Z (glTF Y, the way it is launched) high, fixed.
		world = mat4(vec4(normalize(MODEL_MATRIX[0].xyz), 0.0), vec4(normalize(MODEL_MATRIX[1].xyz), 0.0),
			vec4(normalize(MODEL_MATRIX[2].xyz), 0.0), MODEL_MATRIX[3]);
	}
	world = world * mat4(vec4(cos(a) * s, -sin(a) * s, 0.0, 0.0), vec4(sin(a) * t, cos(a) * t, 0.0, 0.0),
		vec4(0.0, 0.0, s, 0.0), vec4(0.0, 0.0, 0.0, 1.0));
	MODELVIEW_MATRIX = VIEW_MATRIX * world;
	if (mode == 1 || mode == 2) {
		// A sheet that lies in a plane (a ripple on the floor, a mark on a wall) is drawn SHEET_LIFT nearer the camera, so
		// the surface it lies on does not hide it: the drips of the Hidden Bek base sit at the floor's height.
		vec3 c_v = MODELVIEW_MATRIX[3].xyz;
		MODELVIEW_MATRIX[3].xyz = c_v * max(1.0 - SHEET_LIFT / max(length(c_v), 0.001), 0.0);
	}
#ifdef SIXWAY
	// The key light in the quad's frame: view space, then undone by the spin (the quad's X axis is the camera's right
	// turned by `a`, its Y the camera's up turned the same way, its Z toward the camera). Computed once per puff.
	vec3 l_view = normalize((VIEW_MATRIX * vec4(cot_fx_key_dir, 0.0)).xyz);
	vec2 l_quad = vec2(l_view.x * cos(a) - l_view.y * sin(a), l_view.x * sin(a) + l_view.y * cos(a));
	// A mirrored puff reads the sheet back to front: the light that comes from +X shines on the sheet's -X side.
	v_mirror = fract(v_seed * 37.1 + 0.31) > 0.5 ? 1.0 : 0.0;
	l_quad.x = v_mirror > 0.5 ? -l_quad.x : l_quad.x;
	vec3 l_q = vec3(l_quad, l_view.z);
	vec3 w_pos = max(l_q, vec3(0.0));
	vec3 w_neg = max(-l_q, vec3(0.0));
	v_wpos = w_pos * w_pos;
	v_wneg = w_neg * w_neg;
	v_key = srgb_lin(cot_fx_key_color.rgb) * key_gain;
	// Half the ambient's hue: grey smoke scatters every colour alike, and a strongly tinted room (the title's blue) turned
	// it the room's colour outright.
	vec3 amb_lin = srgb_lin(cot_fx_ambient.rgb);
	v_amb = mix(vec3(dot(amb_lin, vec3(0.2126, 0.7152, 0.0722))), amb_lin, 0.5) * ambient_gain;
	// Forward scatter: the camera looks along -Z in view space, so toward the light is `-l_view.z` of the way along its
	// view direction. Henyey-Greenstein with g 0.5, divided by its peak (6) so it is 1 looking straight into the light
	// and 0.04 looking away from it; it rides on the channel for light from behind.
	float cos_t = -l_view.z;
	v_fwd = scatter * (0.75 / pow(1.25 - cos_t, 1.5)) / 6.0;
#endif
#endif
	MODELVIEW_NORMAL_MATRIX = mat3(MODELVIEW_MATRIX);
#ifdef LIT
	// Lit per vertex (`vertex_lighting`): a fake sphere's normal from the vertex's place on the puff.
	vec2 sphere = UV * 2.0 - 1.0;
	NORMAL = normalize(vec3(sphere.x, -sphere.y, 0.7));
#endif
}

#ifdef SIXWAY
// The frame `k` of the sheet at the position `p` of the frame (0..1 across it, v downward as in the image).
vec2 sheet_uv(float k, vec2 p) {
	vec2 q = clamp(p, vec2(frame_inset), vec2(1.0 - frame_inset));
	return (q + vec2(mod(k, sheet.x), floor(k / sheet.x))) / sheet;
}

void fragment() {
	// Where the puff is in its life, over the whole sheet; the frame after the last one is the last one.
	float frames = sheet.x * sheet.y;
	float fp = clamp(v_phase, 0.0, 1.0) * (frames - 1.0);
	float f0 = floor(fp);
	float f1 = min(f0 + 1.0, frames - 1.0);
	float b = fp - f0;
	vec2 p = vec2(v_mirror > 0.5 ? 1.0 - UV.x : UV.x, UV.y);
	// Flow-map blending: the smoke of frame f0 is moved on by its share of the displacement to f1, the smoke of f1 back
	// by what is left of it, and the two are mixed (the displacement read once, from f0, in frame widths).
	vec2 d = (texture(map_mv, sheet_uv(f0, p)).rg - 0.5) * 2.0 * mv_range;
	vec2 u0 = sheet_uv(f0, p - b * d);
	vec2 u1 = sheet_uv(f1, p + (1.0 - b) * d);
	vec4 pos = mix(texture(map_pos, u0), texture(map_pos, u1), b);
	vec4 neg = mix(texture(map_neg, u0), texture(map_neg, u1), b);
	pos.rgb *= light_decode;
	neg.rgb *= light_decode;
	// The light the smoke scatters toward the camera: the key light by its six weights, a boost for light from behind
	// (the -Z channel) when the camera looks toward the light, and the ambient as the mean of the six channels.
	float lit = dot(v_wpos, pos.rgb) + dot(v_wneg, neg.rgb) + v_fwd * neg.b;
	float mean6 = (pos.r + pos.g + pos.b + neg.r + neg.g + neg.b) * (1.0 / 6.0);
	vec3 rgb = v_col.rgb * (v_key * lit + v_amb * mean6);
	rgb *= mix(hdr, hdr_end, v_phase);
	float a = pos.a * v_col.a * v_fade;
	// The puff is drawn on an octagon round the circle inscribed in the frame (puff_mesh); smoke the bake let reach the
	// frame's corners was cut off along the octagon's straight sides. A soft rim inside the circle hides that.
	a *= 1.0 - smoothstep(0.82, 1.0, length(UV * 2.0 - 1.0));
	if (soft > 0.0) {
		// As below: the alpha fades in from the surface behind the puff, over a share of the puff's own size.
		float d_raw = texture(depth_tex, SCREEN_UV).r;
		float behind = (INV_PROJECTION_MATRIX[2].z * d_raw + INV_PROJECTION_MATRIX[3].z) / (INV_PROJECTION_MATRIX[2].w * d_raw + INV_PROJECTION_MATRIX[3].w);
		float gap = -behind + VERTEX.z;
		float reach = clamp(0.5 * v_size, soft, max(soft, soft_max));
		float k = clamp(gap / reach, 0.0, 1.0);
		a *= k * k * (3.0 - 2.0 * k);
	}
	// Thickened for the puffs the screen-size thinning dropped: as much let through as before.
	if (v_comp > 1.0) {
		a = 1.0 - pow(1.0 - clamp(a, 0.0, 1.0), v_comp);
	}
	ALBEDO = rgb;
	ALPHA = clamp(a, 0.0, 1.0);
}
#else
void fragment() {
	bool is_puff = puff > 0.5;
	// A thinned puff stands for 1 / k layers whose noise would have averaged out: its warp and erosion are scaled by
	// sqrt(k), as the spread of an average of independent layers is, so it reads as the haze they made together.
	float detail = inversesqrt(v_comp);
	float tier_k = cot_fx_tier >= 3.0 ? 1.0 : 0.6;
	vec2 uv = UV;
	vec2 noise_at = UV * 0.8 + vec2(v_seed * 7.3, v_seed * 3.1) + vec2(cot_fx_time * 0.025, -cot_fx_time * 0.02);
	float n_coarse = 0.5;
	float n_fine = 0.5;
	if (is_puff) {
		vec2 warp = vec2(texture(noise_tex, noise_at).r, texture(noise_tex, noise_at + vec2(0.43, 0.17)).r) - 0.5;
		uv = clamp(UV + warp * (0.2 + 0.25 * v_phase) * tier_k * detail, vec2(0.03), vec2(0.97));
		n_coarse = texture(noise_tex, noise_at * 0.7 + vec2(0.71, 0.29)).r;
		n_fine = texture(noise_tex, noise_at * 1.4 - vec2(0.19, 0.53)).r;
	} else if (cot_fx_tier >= 3.0 && erode > 0.0) {
		n_coarse = texture(noise_tex, noise_at).r;
		n_fine = n_coarse;
	}
	float z = v_frame;
	float fp = frame_loop ? fract(z) * (frame_last + 1.0) : clamp(z * grid.x * grid.y, 0.0, frame_last + 0.999);
	float f0 = floor(fp);
	vec4 t = frame_at(f0, uv);
	if (blend_frames && frame_last > 0.0) {
		float f1 = frame_loop && f0 >= frame_last ? 0.0 : min(f0 + 1.0, frame_last);
		t = mix(t, frame_at(f1, uv), fp - f0);
	}
	vec3 rgb = t.rgb * v_col.rgb;
	float a = t.a * v_col.a * v_fade;
	float h = mix(hdr, hdr_end, v_phase);
	if (flicker > 0.0) {
		h *= 1.0 + flicker * (sin(cot_fx_time * 17.0 + v_seed * 60.0) * 0.5 + sin(cot_fx_time * 29.0 + v_seed * 23.0) * 0.5);
	}
	rgb *= h;
	if (erode > 0.0 && (is_puff ? cot_fx_tier >= 2.0 : cot_fx_tier >= 3.0)) {
		float n = is_puff ? 0.65 * n_coarse + 0.35 * n_fine : n_coarse;
		float edge = erode * tier_k * v_phase;
		a *= mix(1.0, smoothstep(edge - 0.1, edge + 0.6, n + 0.25), (is_puff ? 0.75 : 0.7) * detail);
	}
	if (is_puff) {
		float r = length(UV * 2.0 - 1.0);
		a *= 1.0 - smoothstep(edge_start, 1.0, r);
	}
	if (soft > 0.0) {
		// The view depth of the surface behind: only the z and w rows of the inverse projection reach it.
		float d = texture(depth_tex, SCREEN_UV).r;
		float behind = (INV_PROJECTION_MATRIX[2].z * d + INV_PROJECTION_MATRIX[3].z) / (INV_PROJECTION_MATRIX[2].w * d + INV_PROJECTION_MATRIX[3].w);
		float gap = -behind + VERTEX.z;
		float reach = is_puff ? clamp(0.5 * v_size, soft, max(soft, soft_max)) : soft;
		float k = clamp(gap / reach, 0.0, 1.0);
		a *= is_puff ? k * k * (3.0 - 2.0 * k) : k;
	}
	// Thickened for the puffs the screen-size thinning dropped (1 when none were): as much let through as before.
	if (v_comp > 1.0) {
#ifdef ADDITIVE
		a *= v_comp;
#else
		a = 1.0 - pow(1.0 - clamp(a, 0.0, 1.0), v_comp);
#endif
	}
#ifdef ADDITIVE
	ALBEDO = rgb;
	ALPHA = clamp(a, 0.0, 1.0);
#elif defined(LIT)
	vec2 p = UV * 2.0 - 1.0;
	NORMAL = normalize(vec3(p.x, -p.y, 0.7));
	ALBEDO = rgb;
	// The ambient as the engine would add it for a colour source, without its per-pixel walk over the reflection probes.
	EMISSION = rgb * (lit_glow + srgb_lin(cot_fx_ambient.rgb));
	ALPHA = clamp(a, 0.0, 1.0);
#else
	ALBEDO = rgb;
	ALPHA = clamp(a, 0.0, 1.0);
#endif
}

#endif

#ifdef LIT
void light() {
	// Wrapped diffuse: smoke has no dark side, the light turns around it.
	float wrap = dot(NORMAL, LIGHT) * 0.5 + 0.5;
	DIFFUSE_LIGHT += LIGHT_COLOR * ATTENUATION * wrap * ALBEDO / PI;
}
#endif
