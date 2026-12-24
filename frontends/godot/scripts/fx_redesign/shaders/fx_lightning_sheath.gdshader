// SPDX-License-Identifier: GPL-3.0-or-later
//
// The dark sheath of a lightning bolt (scripts/fx_redesign/families/_lightning_parts.gd `sheath`;
// brief 12, Drain Life): the same ribbon as shaders/fx_lightning.gdshader (kept in step with it),
// normal-blended, drawn under the additive bolt, so the bolt's outer glow reads as ink and smoke
// while its white core stays bright. The notes below are the bolt shader's.
//
// One lightning bolt (scripts/fx_lightning_bolt.gd): a camera-facing quad per polyline segment,
// painted from the true distance to the segment (a capsule), so joints are round and no wedge
// can exist at any angle. Per vertex: VERTEX = segment start A (bolt space), UV = (0 at A / 1 at
// B, side -1/+1), UV2 = brightness at A and at B, CUSTOM0 = (B xyz, half-width in metres),
// CUSTOM1 = (bisector direction at A, core share), CUSTOM2 = (bisector direction at B). Each
// segment keeps only the pixels on its own side of the bisector planes at its two ends, so a
// joint is drawn once, not twice (additive overlap would make a bright dot). A zero bisector
// means a round cap that is not clipped. One ribbon carries three layers as a falloff with the
// distance: a white hot core, a coloured inner glow and a faint halo, so a bolt is one draw.
// Presentation only.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, depth_test_disabled, cull_disabled, skip_vertex_transform;

instance uniform vec4 tint : source_color = vec4(0.4, 0.6, 1.0, 1.0);
// Brightness of this restrike (flicker, first-frame flash, fade).
instance uniform float energy = 1.0;
// 0 cheap (no halo), 1 full, 2 full with a stronger wide halo.
instance uniform float quality = 1.0;
// How much the core is white (0 the bolt colour, 1 white). 0.8 for lightning, an ion filament keeps its colour.
instance uniform float whiteness = 0.8;
// A wide coloured bloom round the bolt (script beams only; 0 off).
instance uniform float bloom = 0.0;
// The sheath: its colour (alpha: its strength) and how far it reaches into the core (0 none).
instance uniform vec4 ink : source_color = vec4(0.0392, 0.0118, 0.0235, 0.8);

uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;

varying flat vec4 v_ab;   // A and B in image space (xy / -z)
varying flat vec4 v_nn;   // bisector at A and at B, view-space xy
varying flat vec4 v_p;    // half-width, core share, brightness at A, at B
varying flat float v_hb;    // half-width at B (v_p.x is at A)

void vertex() {
	vec3 a_model = VERTEX;
	vec3 a = (MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;
	vec3 b = (MODELVIEW_MATRIX * vec4(CUSTOM0.xyz, 1.0)).xyz;
	float hw = max(CUSTOM0.w, CUSTOM2.w);
	vec2 ia = a.xy / max(-a.z, 0.05);
	vec2 ib = b.xy / max(-b.z, 0.05);
	vec2 d = ib - ia;
	vec2 t = length(d) > 0.00001 ? normalize(d) : vec2(1.0, 0.0);
	vec2 s = vec2(-t.y, t.x);
	bool at_b = UV.x > 0.5;
	vec3 e = at_b ? b : a;
	float depth = max(-e.z, 0.05);
	// The half-width in image units at this end, a little over so the capsule's edge is inside.
	float r = hw * 1.2 / depth;
	// Cover the cap too: out past the end by r along the segment, out to either side by r.
	vec2 corner = (at_b ? ib : ia) + t * (at_b ? r : -r) + s * UV.y * r;
	VERTEX = vec3(corner * depth, e.z);

	// The bisector direction at each end, in image space, from the neighbouring points (a
	// neighbour that is the point itself means a round cap: no clipping there).
	vec3 pa = (MODELVIEW_MATRIX * vec4(CUSTOM1.xyz, 1.0)).xyz;
	vec3 nb = (MODELVIEW_MATRIX * vec4(CUSTOM2.xyz, 1.0)).xyz;
	vec2 ipa = pa.xy / max(-pa.z, 0.05);
	vec2 inb = nb.xy / max(-nb.z, 0.05);
	vec2 dab = length(d) > 0.00001 ? normalize(d) : vec2(0.0);
	vec2 din = (length(ia - ipa) > 0.00001 && distance(CUSTOM1.xyz, a_model) > 0.0001) ? normalize(ia - ipa) : vec2(0.0);
	vec2 dout = (length(inb - ib) > 0.00001 && distance(CUSTOM2.xyz, CUSTOM0.xyz) > 0.0001) ? normalize(inb - ib) : vec2(0.0);
	vec2 sa = din + dab;
	vec2 sb = dab + dout;
	vec2 xa = (dot(din, din) > 0.0) ? (dot(sa, sa) > 0.01 ? normalize(sa) : dab) : vec2(0.0);
	vec2 xb = (dot(dout, dout) > 0.0) ? (dot(sb, sb) > 0.01 ? normalize(sb) : dab) : vec2(0.0);
	v_ab = vec4(ia, ib);
	v_nn = vec4(xa, xb);
	v_p = vec4(CUSTOM0.w, max(CUSTOM1.w, 0.03), UV2.x, UV2.y);
	v_hb = CUSTOM2.w;
}

void fragment() {
	float z = max(-VERTEX.z, 0.05);
	vec2 q = VERTEX.xy / z;
	vec2 ia = v_ab.xy;
	vec2 ib = v_ab.zw;
	if (dot(v_nn.xy, v_nn.xy) > 0.0 && dot(q - ia, v_nn.xy) < 0.0) {
		discard;
	}
	if (dot(v_nn.zw, v_nn.zw) > 0.0 && dot(q - ib, v_nn.zw) > 0.0) {
		discard;
	}
	vec2 ab = ib - ia;
	float tt = clamp(dot(q - ia, ab) / max(dot(ab, ab), 0.0000001), 0.0, 1.0);
	float dist = length(q - (ia + ab * tt)) * z;   // metres to the segment
	float hw = mix(v_p.x, v_hb, tt);
	// The core is never thinner than about a pixel and a half: its share of the radius grows
	// with the distance, the radius itself does not.
	float cr = clamp(max(v_p.y, 0.0026 * z / max(hw, 0.001)), 0.03, 0.5);
	float d = dist / max(hw, 0.0001);
	if (d >= 1.0) {
		discard;
	}
	// Ink everywhere the bolt glows, thinning out toward the white core (which the bolt draws over it).
	float core = exp(-pow(d / cr, 2.0) * 1.6);
	float body = exp(-d * d * 1.8) * (1.0 - smoothstep(0.8, 1.0, d));
	float shape = body * (1.0 - 0.85 * core);

	float depth = texture(depth_tex, SCREEN_UV).r;
	vec4 vv = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, depth, 1.0);
	float scene_z = depth <= 0.0000001 ? 100000.0 : -vv.z / vv.w;
	// No depth test (a ribbon lying along a floor would be cut in half by it); instead fade a
	// fragment that is well behind what the camera sees there (a wall in front of the bolt).
	float soft = 1.0 - smoothstep(0.2, 0.7, z - scene_z);
	float near = smoothstep(0.15, 0.8, z);

	ALBEDO = ink.rgb;
	ALPHA = clamp(ink.a * shape * clamp(energy, 0.0, 1.0) * soft * near * clamp(tint.a, 0.0, 1.0), 0.0, 1.0);
}
