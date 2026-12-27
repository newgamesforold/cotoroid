// SPDX-License-Identifier: GPL-3.0-or-later
//
// A particle that faces the camera, in the particle's colour: a wisp of smoke or dust with a ragged edge, or with MOTE a round
// speck of light. With ADD it is light, else it covers what is behind it.
#include "common"
#if ADD
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;
#else
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix, shadows_disabled;
#endif
varying flat puff_life: f32;
varying flat puff_seed: f32;

fn vertex(v: ptr<function, Vertex>) {
    v.position = facing_place(v.model, v.position.xy, v.instance_custom.x);
    v.normal = view.inverse_camera[2].xyz;
    v.model = no_turn();
    v.puff_life = v.instance_custom.y;
    v.puff_seed = fract(sin(f32(v.copy) * 12.9898 + 4.1) * 43758.5453) * 31.0;
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let p = in.uv * 2.0 - 1.0;
    let r = length(p);
#if MOTE
    let mask = exp(-r * r * 5.0) * (1.0 - smoothstep(0.8, 1.0, r));
#else
    let q = p * 1.5 + vec2f(in.puff_seed, in.puff_seed * 0.63 + in.puff_life * 0.6);
    let n = flat_noise(q) * 0.6 + flat_noise(q * 2.3 + 5.0) * 0.4;
    let mask = (1.0 - smoothstep(0.25, 0.95, r + (n - 0.5) * 0.7)) * (0.6 + 0.4 * n);
#endif
    s.albedo = in.color.rgb;
    s.alpha *= clamp(mask * in.color.a, 0.0, 1.0);
}
