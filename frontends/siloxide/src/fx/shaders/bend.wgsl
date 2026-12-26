// SPDX-License-Identifier: GPL-3.0-or-later
//
// A ball that bends what is behind it, such as hot air or a wave of pressure, with a thin bright rim.
//   fx_color  the colour of the rim; its alpha is how strong the whole is
//   fx_a      how far it bends, as a share of the screen's height; how bright the rim and its inside are
#include "common"
render_mode unshaded, sees_transparent, cull_back, depth_draw_never, blend_mix, fog_disabled, shadows_disabled;

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let facing = clamp(dot(normalize(in.normal), in.to_camera), 0.0, 1.0);
    let normal = (view.view * vec4f(normalize(in.normal), 0.0)).xy;
    // Nothing is bent at the edge, so that it cannot be seen where the ball ends, nor in the middle.
    let bend = facing * (1.0 - facing) * 4.0 * instance.fx_a.x * instance.fx_color.a;
    let behind = screen_color(in.screen_uv + vec2f(normal.x, -normal.y) * bend, 0.0).rgb;
    let rim = pow(1.0 - facing, 3.0) * smoothstep(0.0, 0.2, facing) * instance.fx_a.y + instance.fx_a.z;
    s.albedo = behind + instance.fx_color.rgb * rim * instance.fx_color.a;
}
