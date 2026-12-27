// SPDX-License-Identifier: GPL-3.0-or-later
//
// The blade of a lightsaber, on the mesh of its model. The original adds up several flat pieces in a picture where nothing is
// brighter than white. Here each piece adds no more than its share, so that the colour of the edge stays what it is, and only the
// core is brighter than white. A flat piece is turned to the camera and drawn as a rod with round ends, so that the blade does not
// vanish when it is seen from its side.
//   color   its colour, for a blade without a picture
//   middle  the middle of a flat piece; w is 1 if it is one
//   way     along the blade; w is half its length
//   side    across it; w is half its width
//   across  where in the picture the middle of the blade is, and how far from there its edge
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, blend_premul_alpha, fog_disabled, shadows_disabled;
param picture: texture(linear, repeat) = white;
param has_picture: f32 = 0.0;
param color: vec4f = vec4f(1.0);
param middle: vec4f;
param way: vec4f;
param side: vec4f;
param across: vec4f;
varying start: vec3f;
varying to: vec3f;
varying radius: f32;

const SHARE: f32 = 0.34;
const CORE: f32 = 0.92;
const CORE_LIGHT: f32 = 0.3;

fn vertex(v: ptr<function, Vertex>) {
    if (params.middle.w < 0.5) {
        return;
    }
    let p = v.position - params.middle.xyz;
    let t = clamp(dot(p, params.way.xyz) / params.way.w, -1.0, 1.0);
    let s = clamp(dot(p, params.side.xyz) / params.side.w, -1.0, 1.0);
    let inner = max(params.way.w - params.side.w, 0.0);
    let start = (view.view * v.model * vec4f(params.middle.xyz - params.way.xyz * inner, 1.0)).xyz;
    let to = (view.view * v.model * vec4f(params.middle.xyz + params.way.xyz * inner, 1.0)).xyz;
    let r = length((v.model * vec4f(params.side.xyz * params.side.w, 0.0)).xyz);
    let d = to.xy - start.xy;
    let along = select(vec2f(0.0, 1.0), normalize(d + vec2f(1e-9, 0.0)), dot(d, d) > 1e-12);
    // Longer by its radius at both ends, for the round ends.
    let place = mix(start, to, t * 0.5 + 0.5)
        + vec3f(vec2f(-along.y, along.x) * s * r + along * t * r, 0.0);
    v.position = (view.inverse_view * vec4f(place, 1.0)).xyz;
    v.model = no_turn();
    v.start = start;
    v.to = to;
    v.radius = r;
}

// How close the line of sight comes to the middle of the blade.
fn passes(look: vec3f, a: vec3f, b: vec3f) -> f32 {
    let ab = b - a;
    let along = dot(ab, look);
    let square = dot(ab, ab);
    let steep = square - along * along;
    var t = 0.0;
    if (steep > 1e-10) {
        t = clamp((along * dot(a, look) - dot(ab, a)) / steep, 0.0, 1.0);
    }
    let q = a + ab * t;
    return length(look * max(dot(q, look), 0.0) - q);
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    var uv = in.uv;
    var inside = 1.0;
    if (params.middle.w > 0.5) {
        let away = passes(normalize(in.position), in.start, in.to) / max(in.radius, 1e-6);
        inside = 1.0 - smoothstep(0.92, 1.0, away);
        uv = params.across.xy + params.across.zw * min(away, 1.0);
    }
    let seen = mix(params.color.rgb, sample(params.picture, uv).rgb, params.has_picture);
    let hot = smoothstep(CORE, 1.0, mix(1.0, max(seen.r, max(seen.g, seen.b)), params.has_picture));
    s.albedo = (min(seen, vec3f(SHARE)) + hot * CORE_LIGHT) * inside * s.alpha;
    s.alpha = 0.0;
}
