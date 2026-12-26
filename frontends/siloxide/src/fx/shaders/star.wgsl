// SPDX-License-Identifier: GPL-3.0-or-later
//
// The flash of a muzzle, a hit or a blade: a star of spikes round a hot core that faces the camera.
//   fx_color  its colour
//   fx_a      how much of its life is over (0 to 1), its angle, the number of rays, its energy
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;

fn vertex(v: ptr<function, Vertex>) {
    v.position = facing_place(v.model, v.position.xy, 0.0);
    v.normal = view.inverse_camera[2].xyz;
    v.model = no_turn();
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let gone = instance.fx_a.x;
    let rays = instance.fx_a.z;
    let p = (in.uv * 2.0 - 1.0) / (0.5 + 0.5 * (1.0 - pow(1.0 - gone, 3.0)));
    let r = length(p);
    let a = atan2(p.y, p.x + 1e-6) + instance.fx_a.y;
    let spike = pow(abs(cos(a * rays * 0.5)), 10.0) * exp(-r * 3.2);
    // A second, thinner set, turned a little, so that the star is never regular.
    let thin = pow(abs(cos(a * rays * 0.5 + 0.9)), 22.0) * exp(-r * 4.5) * 0.6;
    let core = exp(-r * r * 12.0);
    let edge = 1.0 - smoothstep(0.75, 1.0, r);
    let life = pow(clamp(1.0 - gone, 0.0, 1.0), 1.5);
    let level = (spike + thin + core * 1.5) * edge * life;
    s.albedo = mix(hue_of(instance.fx_color.rgb), vec3f(1.0), clamp(core * 1.2, 0.0, 1.0)) * instance.fx_a.w;
    s.alpha *= clamp(level, 0.0, 1.0) * instance.fx_color.a;
}
