// SPDX-License-Identifier: GPL-3.0-or-later
//
// A low wall of driven air: a tube with streaks that run up it, brightest along its top.
//   fx_color  its colour, and how much of it is there
//   fx_a      its age, a number that makes each a little different, how much of its top edge is seen
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let up = 1.0 - in.uv.y;
    let t = instance.fx_a.x;
    let own = instance.fx_a.y;
    let near = flat_noise(vec2f(in.uv.x * 90.0 + own, up * 1.6 - t * 2.2));
    let far = flat_noise(vec2f(in.uv.x * 37.0 + 11.0 + own, up * 3.0 - t * 3.4));
    let streak = smoothstep(0.38, 0.92, near * 0.6 + far * 0.5);
    let body = smoothstep(0.0, 0.12, up) * (1.0 - smoothstep(0.45, 1.0, up));
    let top = exp(-pow((1.0 - up) * 9.0, 2.0)) * instance.fx_a.z;
    let foot = exp(-pow(up * 7.0, 2.0)) * 0.5;
    let color = instance.fx_color.rgb;
    s.albedo = color * (0.12 + 1.3 * streak) * body + mix(color, vec3f(1.0), 0.3) * (top * 0.9 + foot * 0.3);
    s.alpha *= instance.fx_color.a;
}
