// SPDX-License-Identifier: GPL-3.0-or-later
//
// A blaster bolt's body (scripts/fx_combat.gd), first pass: a unit sphere mesh reshaped in
// the vertex stage into a short bar along -Z, pointed at both ends: a solid, fully opaque bar
// of the weapon's colour, saturated past the data because AgX pales bright colours, with a
// white-hot line down its middle that is HDR (above 1), so the scene's glow blooms it. The
// width is nearly constant for most of the length and tapers to a point at both ends; a very
// slight unevenness along the edge keeps it from being a perfect capsule, and the energy
// shimmers a few percent from one frame to the next (from the bolt's place in the world, so it
// stands still when the game's clock is held). Drawn blended at alpha 1, so it holds on a bright
// wall as well as in a dark room; the second pass (fx_combat_bolt_glow.gdshader) adds a halo
// outside it. Length and width are the bolt model's own, from its quad and its texture's profile
// (set by fx_combat.gd, `bolt_dims`); the colour comes from the model or the weapon. Presentation
// only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_mix, fog_disabled;

uniform vec4 tint : source_color = vec4(1.0, 0.2, 0.1, 1.0);
uniform float body_length = 1.0;     // metres, tip to tip
uniform float width = 0.1;           // metres across, over the plateau
uniform float seed = 0.0;            // which hand-drawn variant
uniform float taper = 0.15;          // share of the length each pointed end takes
uniform float hot = 2.4;             // the centre line's energy (1 is the display's white)
uniform float shimmer = 0.07;        // how far the energy moves from frame to frame
varying float along;                 // 0 at one tip, 1 at the other
varying float flicker;

void vertex() {
	// SphereMesh(radius 0.5, height 1): y is the axis. Its ring radius is sqrt(0.25 - y*y).
	along = clamp(0.5 - VERTEX.y, 0.0, 1.0);
	float ring = sqrt(max(0.25 - VERTEX.y * VERTEX.y, 1e-6));
	vec2 dir = VERTEX.xz / ring;
	float e = clamp(min(along, 1.0 - along) / taper, 0.0, 1.0);
	float prof = pow(e, 0.65);
	float wobble = 1.0 + 0.035 * sin(along * 23.0 + seed * 6.3) + 0.025 * sin(along * 57.0 + seed * 2.1);
	float radius = width * 0.5 * prof * wobble;
	VERTEX = vec3(dir.x * radius, dir.y * radius, -VERTEX.y * body_length);
	NORMAL = normalize(vec3(dir, 0.0));
	vec3 origin = MODEL_MATRIX[3].xyz;
	flicker = 1.0 + shimmer * sin(dot(origin, vec3(37.1, 53.3, 41.7)) + seed * 6.3);
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	vec3 hue = tint.rgb / max(max(tint.r, tint.g), max(tint.b, 0.001));
	// AgX pales bright saturated colours, so the body is pushed further from grey than the data.
	hue = clamp(mix(vec3(dot(hue, vec3(0.2126, 0.7152, 0.0722))), hue, 1.35), 0.0, 1.0);
	vec3 white_hot = mix(hue, vec3(1.0), 0.55) * vec3(1.0, 0.94, 0.88) * hot;
	float line = smoothstep(0.6, 0.97, facing);
	ALBEDO = mix(hue * 0.9, white_hot, line) * flicker;
	ALPHA = tint.a;
}
