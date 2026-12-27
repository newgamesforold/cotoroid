// SPDX-License-Identifier: GPL-3.0-or-later
//
// A glow in the shape of a ball that is stretched around someone, brighter at the feet. It breathes.
//   fx_color  its colour, and how much of it is there
//   fx_a      its age, and how far it has breathed in
#include "common"
render_mode unshaded, cull_back, depth_draw_never, blend_add, fog_disabled, shadows_disabled;
varying place: vec3f;

fn vertex(v: ptr<function, Vertex>) {
    v.place = v.position * 2.0;
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let p = in.place;
    let t = instance.fx_a.x;
    let rim = pow(1.0 - clamp(abs(dot(normalize(in.normal), normalize(in.to_camera))), 0.0, 1.0), 1.7);
    let low = 0.6 + 0.4 * (1.0 - smoothstep(-1.0, 1.0, p.y));
    let shimmer = 0.88 + 0.12 * sin(p.y * 4.0 - t * 0.7 + sin(p.x * 3.0 + p.z * 2.5 + t * 0.35) * 1.6);
    let ends = smoothstep(-1.0, -0.8, p.y) * (1.0 - smoothstep(0.82, 1.0, p.y));
    let glow = (rim * 0.65 + 0.3) * low * shimmer * ends * (0.78 + 0.22 * instance.fx_a.y);
    s.albedo = instance.fx_color.rgb * (0.9 + 0.7 * rim);
    s.alpha *= clamp(glow * instance.fx_color.a, 0.0, 1.0);
}
