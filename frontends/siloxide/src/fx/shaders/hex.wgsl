// SPDX-License-Identifier: GPL-3.0-or-later
//
// An energy shield close round a body: a net of six-sided cells that lights up where it is hit.
//   tint         its colour, and how strong the lines are
//   place        the middle of the body in the world, and half its height
//   turn         the way that the body looks (x and z of it), how far the net stands off (m), cells in a metre
//   times        its age, how much of it is up, how much of it has gone, all in shares but the first (seconds)
//   hit0..hit3   where it was hit, as seen from the middle, and how long ago; below 0 for never
#include "common"
render_mode unshaded, cull_back, depth_draw_never, blend_add, fog_disabled, shadows_disabled;
param tint: vec4f = vec4f(0.06, 0.75, 1.0, 0.12);
param place: vec4f = vec4f(0.0, 1.0, 0.0, 0.85);
param turn: vec4f = vec4f(0.0, 1.0, 0.035, 16.0);
param times: vec4f;
param hit0: vec4f = vec4f(0.0, 0.0, 0.0, -1.0);
param hit1: vec4f = vec4f(0.0, 0.0, 0.0, -1.0);
param hit2: vec4f = vec4f(0.0, 0.0, 0.0, -1.0);
param hit3: vec4f = vec4f(0.0, 0.0, 0.0, -1.0);
varying own: vec3f;
varying way: vec3f;

// From the world to how the body stands.
fn turned(v: vec3f) -> vec3f {
    let ahead = params.turn.xy;
    return vec3f(v.x * ahead.y - v.z * ahead.x, v.y, v.x * ahead.x + v.z * ahead.y);
}

fn vertex(v: ptr<function, Vertex>) {
    let scale = max(length(v.model[0].xyz), 1e-4);
    v.position += v.normal * params.turn.z / scale;
    v.own = turned((v.model * vec4f(v.position, 1.0)).xyz - params.place.xyz);
    v.way = turned((v.model * vec4f(v.normal, 0.0)).xyz);
}

// How far it is to the edge of its cell, and the number of that.
fn cell_at(p: vec2f) -> vec3f {
    let s = vec2f(1.0, 1.7320508);
    let middles = floor(vec4f(p, p - vec2f(0.5, 1.0)) / s.xyxy) + 0.5;
    let one = p - middles.xy * s;
    let two = p - (middles.zw + 0.5) * s;
    let r = select(vec4f(two, middles.zw + 0.5), vec4f(one, middles.xy), dot(one, one) < dot(two, two));
    let a = abs(r.xy);
    return vec3f(0.5 - max(dot(a, vec2f(0.5, 0.8660254)), a.x), r.z * 3.1 + r.w * 7.7, r.w);
}

fn soaks(hit: vec4f, p: vec3f) -> f32 {
    if (hit.w < 0.0) {
        return 0.0;
    }
    return (1.0 - smoothstep(0.18, 0.35, distance(p, hit.xyz))) * exp(-hit.w / 0.1);
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let p = in.own;
    let half = params.place.w;
    var at = p.xz;
    var side = 2.0;
    if (abs(normalize(in.way).y) < 0.8) {
        at = vec2f(atan2(p.x, p.z) * 0.2, p.y);
        side = 4.0;
    }
    let cell = cell_at(at * params.turn.w);
    let line = 1.0 - smoothstep(0.0, 0.07, cell.x);
    let id = flat_hash(vec2f(cell.y, cell.z + side * 17.0));
    let up = params.times.y;
    var there = 1.0;
    if (up < 1.0) {
        let reach = up * (2.0 * half + 0.3);
        there = 1.0 - smoothstep(reach - 0.25, reach, distance(p, vec3f(0.0, -0.3 * half, 0.2)));
        there *= 1.0 - 0.7 * step(0.5, fract(up * 3.0));
    }
    let gone = params.times.z;
    let order = 0.5 * (1.0 - (p.y / half * 0.5 + 0.5)) + 0.5 * id;
    let going = 1.0 - smoothstep(0.0, 0.06, order - gone);
    if (gone > 0.0) {
        there *= step(gone, order);
    }
    let rim = pow(1.0 - clamp(abs(dot(normalize(in.normal), normalize(in.to_camera))), 0.0, 1.0), 2.5);
    let band = (p.y - mix(-half, half, fract(params.times.x / 1.5))) / 0.05;
    let twinkle = step(flat_hash(vec2f(id * 91.7, floor(params.times.x * 6.0))), 0.01);
    let soak = clamp(soaks(params.hit0, p) + soaks(params.hit1, p) + soaks(params.hit2, p) + soaks(params.hit3, p), 0.0, 1.0);
    var a = line * params.tint.a + rim * 0.3 * (1.0 - gone) + exp(-band * band) * 0.25 + twinkle * 0.35;
    a += soak * (0.35 + 0.45 * line) + going * gone * (0.3 + 0.4 * line);
    s.albedo = params.tint.rgb * 1.3;
    s.alpha *= clamp(a * there, 0.0, 1.0);
}
