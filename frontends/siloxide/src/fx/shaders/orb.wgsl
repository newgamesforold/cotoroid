// SPDX-License-Identifier: GPL-3.0-or-later
//
// A ball of light that is brightest at its rim, with arcs or rings running over it, or with ICE one of ice with sharp cells.
//   fx_color  its colour
//   fx_a      how strong it is, how much it crackles, how many rings run over it, its age
//   fx_b.x    a number that makes each different
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;
varying place: vec3f;

fn vertex(v: ptr<function, Vertex>) {
    v.place = v.position * 2.0;
}

// How far it is from the nearest edge between cells.
fn cell_edge(p: vec3f) -> f32 {
    let i = floor(p);
    var first = 8.0;
    var second = 8.0;
    for (var n = 0; n < 27; n++) {
        let cell = i + vec3f(f32(n % 3), f32(n / 3 % 3), f32(n / 9)) - 1.0;
        let to = cell + vec3f(deep_hash(cell), deep_hash(cell + 7.3), deep_hash(cell + 3.9)) - p;
        let d = dot(to, to);
        second = min(second, max(d, first));
        first = min(first, d);
    }
    return sqrt(second) - sqrt(first);
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let strength = instance.fx_a.x;
    let rim = pow(1.0 - clamp(abs(dot(normalize(in.normal), normalize(in.to_camera))), 0.0, 1.0), 1.6);
#if ICE
    let edge = 1.0 - smoothstep(0.02, 0.12, cell_edge(in.place * 3.5));
    let light = 0.2 + 0.9 * rim + edge;
    s.albedo = instance.fx_color.rgb * light * strength;
    s.alpha *= clamp((0.12 + 0.6 * rim + 0.7 * edge) * strength, 0.0, 1.0);
#else
    let age = instance.fx_a.w;
    var shell = 1.0;
    if (instance.fx_a.z > 0.5) {
        shell = 0.35 + 0.65 * smoothstep(0.2, 0.9, 0.5 + 0.5 * sin(rim * instance.fx_a.z - age * 22.0));
    }
    let n = (deep_noise(in.place * 3.2 + vec3f(age * 2.6, -age * 1.7, instance.fx_b.x)) - 0.5) * 11.0;
    let arcs = exp(-n * n) * instance.fx_a.y;
    s.albedo = instance.fx_color.rgb * strength * ((0.28 + 1.3 * rim) * shell + arcs * 2.6);
    s.alpha *= clamp(strength * (0.22 + 0.8 * rim) * shell + arcs * strength, 0.0, 1.0);
#endif
}
