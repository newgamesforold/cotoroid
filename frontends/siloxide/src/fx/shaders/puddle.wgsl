// SPDX-License-Identifier: GPL-3.0-or-later
//
// Glue that spreads on the floor, with drops round it.
//   fx_color  its colour
//   fx_a      how far it has spread, how much is left, and a number that makes each different
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix, fog_disabled, shadows_disabled;

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let seed = instance.fx_a.z;
    let spread = clamp(instance.fx_a.x, 0.0, 1.0);
    let p = in.uv * 2.0 - 1.0;
    let r = length(p);
    let a = atan2(p.y, p.x + 1e-6);
    let lobes = 1.0 + 0.16 * sin(a * 5.0 + seed) + 0.09 * sin(a * 9.0 - seed * 1.7) + 0.05 * sin(a * 14.0 + seed * 0.6);
    let edge = (1.0 - (1.0 - spread) * (1.0 - spread)) * 0.86 * lobes;
    let disc = 1.0 - smoothstep(edge - 0.05, edge, r);
    let thick = 0.7 + 0.6 * flat_noise(p * 5.0 + seed);
    let wet = pow(smoothstep(0.55, 0.95, flat_noise(p * 8.0 + seed * 2.0)), 2.0);
    let rim = smoothstep(edge - 0.18, edge - 0.02, r) * disc;
    let cell = floor(p * 11.0 + seed);
    let off = vec2f(flat_hash(cell), flat_hash(cell + 7.0));
    let drop = 1.0 - smoothstep(0.08, 0.2, length(fract(p * 11.0 + seed) - off));
    let splat = drop * step(0.84, flat_hash(cell + 3.0)) * step(edge, r) * step(r, edge + 0.22) * step(0.05, spread);
    s.albedo = instance.fx_color.rgb * (thick + rim * 0.4) + vec3f(1.0, 0.85, 0.5) * wet * 0.5;
    s.alpha *= clamp((disc * 0.92 + splat * 0.85) * instance.fx_a.y, 0.0, 1.0);
}
