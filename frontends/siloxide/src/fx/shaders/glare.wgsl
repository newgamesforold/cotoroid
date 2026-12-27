// SPDX-License-Identifier: GPL-3.0-or-later
//
// The glare of an explosion, over everything that is not well in front of it.
//   fx_color  its colour
//   fx_a      how strong it is, and how many metres something must be in front of it to hide it
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled, blend_add, fog_disabled, shadows_disabled;

fn vertex(v: ptr<function, Vertex>) {
    v.position = facing_place(v.model, v.position.xy, 0.0);
    v.normal = view.inverse_camera[2].xyz;
    v.model = no_turn();
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let r = length(in.uv * 2.0 - 1.0);
    let spot = exp(-r * r * 60.0);
    let halo = pow(clamp(1.0 - r, 0.0, 1.0), 2.6);
    var wall = 1e6;
    if (scene_depth(in.screen_uv) > 0.0) {
        wall = -scene_position(in.screen_uv).z;
    }
    let here = -in.position.z - instance.fx_a.y;
    s.albedo = instance.fx_color.rgb * instance.fx_a.x * (spot * 9.0 + halo * 0.5);
    s.alpha *= (1.0 - smoothstep(0.85, 1.0, r)) * smoothstep(here - 0.6, here, wall);
}
