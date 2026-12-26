// SPDX-License-Identifier: GPL-3.0-or-later
//
// A ring on a square, lying on the floor or, with FACING, turned to the camera. With ADD it is light, else dust.
//   fx_color  its colour and alpha
//   fx_a      its radius and width as shares of half the square, how much it is filled, how much noise breaks it up
//   fx_b.x    a number that makes each a little different
#include "common"
#if ADD
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;
#else
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix, fog_disabled, shadows_disabled;
#endif

fn vertex(v: ptr<function, Vertex>) {
#if FACING
    v.position = facing_place(v.model, v.position.xy, 0.0);
    v.normal = view.inverse_camera[2].xyz;
    v.model = no_turn();
#endif
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let radius = instance.fx_a.x;
    let width = max(instance.fx_a.y, 0.0001);
    let p = in.uv * 2.0 - 1.0;
    let r = length(p);
    let line = 1.0 - smoothstep(0.4, 1.0, abs(r - radius) / width);
    let inside = instance.fx_a.z * (1.0 - smoothstep(radius - width, radius, r));
    let angle = atan2(p.y, p.x + 1e-6);
    let broken = smoothstep(0.25, 0.75, flat_noise(vec2f(angle * 4.0, r * 9.0) + instance.fx_b.x));
    let mask = max(line, inside) * (1.0 - smoothstep(0.96, 1.0, r)) * mix(1.0, broken, instance.fx_a.w);
    s.albedo = instance.fx_color.rgb;
    s.alpha *= clamp(mask * instance.fx_color.a, 0.0, 1.0);
}
