// SPDX-License-Identifier: GPL-3.0-or-later
//
// Rings of light that run outwards on the floor, one behind the other.
//   fx_color  their colour
//   fx_a      how much of their time is over, how many there are, how much later each begins, how wide they are
//   fx_b      how much they crackle, and a number that makes each different
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let p = in.uv * 2.0 - 1.0;
    let r = length(p);
    let gap = instance.fx_a.z;
    let span = max(1.0 - (instance.fx_a.y - 1.0) * gap, 0.2);
    var sum = 0.0;
    for (var k = 0; k < i32(instance.fx_a.y); k++) {
        let q = clamp((instance.fx_a.x - f32(k) * gap) / span, 0.0, 1.0);
        if (q <= 0.0 || q >= 1.0) {
            continue;
        }
        let radius = 0.96 * (1.0 - pow(1.0 - q, 2.2));
        let line = 1.0 - smoothstep(0.0, 1.0, abs(r - radius) / (instance.fx_a.w * (0.6 + 0.8 * q)));
        let tail = smoothstep(radius - 0.3, radius, r) * step(r, radius) * 0.18;
        sum += (line + tail) * pow(1.0 - q, 1.5) * smoothstep(0.0, 0.05, q);
    }
    let angle = atan2(p.y, p.x + 1e-6);
    let jump = flat_hash(vec2f(floor(angle * 9.0 + instance.fx_b.y), floor(instance.fx_a.x * 36.0)));
    sum *= mix(1.0, 0.25 + 1.5 * jump, instance.fx_b.x) * (1.0 - smoothstep(0.92, 1.0, r));
    s.albedo = instance.fx_color.rgb * sum;
    s.alpha *= clamp(sum * instance.fx_color.a, 0.0, 1.0);
}
