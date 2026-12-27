// SPDX-License-Identifier: GPL-3.0-or-later
//
// What runs between two people: a jet of fire, cold, ion pulses, the haze of a drain, or with STUN a tube of rings. The node is
// at its beginning, and its -Z side (a tube's Y side) goes to the end. The strip turns round its length to the camera.
//   fx_color  its colour, and how strong it is
//   fx_a      its age, its length and its width in metres
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;
varying along: f32;

fn flat_line(x: f32, width: f32) -> f32 {
    let q = x / width;
    return exp(-q * q);
}

fn number(n: f32) -> f32 {
    return fract(sin(n * 127.1) * 43758.5453);
}

fn vertex(v: ptr<function, Vertex>) {
#if STUN
    v.along = v.position.y + 0.5;
#else
    v.along = 0.5 - v.position.z;
    let middle = (v.model * vec4f(0.0, 0.0, v.position.z, 1.0)).xyz;
    let way = v.model[2].xyz;
    let side = cross(way, view.inverse_view[3].xyz - middle);
    v.normal = normalize(view.inverse_view[3].xyz - middle);
    v.position = middle + side / max(length(side), 1e-5) * v.position.x * instance.fx_a.z;
    v.model = no_turn();
#endif
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let y = in.along;
    let t = instance.fx_a.x;
    let reach = instance.fx_a.y;
    var a = in.uv.x * 2.0 - 1.0;
    var ends = smoothstep(0.0, 0.03, y) * (1.0 - smoothstep(0.96, 1.0, y));
    var color = vec3f(1.0);
    var d = 0.0;
#if FLAME
    let half = mix(0.1, 1.0, pow(max(y, 0.0), 0.7));
    let sway = sin(y * 11.0 - t * 16.0 + sin(a * 4.0 + t * 5.0) * 2.2) * 0.5 + sin(y * 23.0 - t * 27.0 + a * 6.0) * 0.25;
    let off = abs(a) / half + sway * 0.18 * (0.3 + y);
    d = (1.0 - smoothstep(0.35, 1.0, off)) * smoothstep(0.0, 0.05, y) * (1.0 - smoothstep(0.7, 1.0, y)) * (0.9 - 0.3 * y);
    ends = 1.0;
    let heat = clamp(1.0 - off * 0.9 - y * 0.75 + sway * 0.15, 0.0, 1.0);
    color = mix(vec3f(0.5, 0.07, 0.03), vec3f(2.0, 0.7, 0.1), smoothstep(0.1, 0.5, heat));
    color = mix(color, vec3f(3.0, 2.4, 1.2), smoothstep(0.5, 0.9, heat));
#elif COLD
    let core = flat_line(a, 0.16);
    let halo = flat_line(a, 0.55) * (0.25 + 0.15 * sin(y * 28.0 - t * 9.0 + a * 3.0));
    let frost = (0.5 + 0.5 * sin(y * 60.0 - t * 14.0)) * flat_line(a, 0.3) * 0.3;
    d = clamp(core + halo + frost, 0.0, 1.0);
    color = mix(vec3f(0.45, 0.8, 1.2), vec3f(1.6, 2.0, 2.2), core);
#elif ION
    let far = y * reach;
    let place = far / 0.6 - t * 3.4;
    let cell = floor(place);
    let near = (fract(place) - 0.5 + (number(cell) - 0.5) * 0.25) / 0.2;
    let packet = exp(-near * near) * (0.55 + 0.45 * number(cell + 7.0)) * flat_line(a, 0.2);
    var threads = 0.0;
    for (var k = 0; k < 3; k++) {
        let turn = far * 5.2 - t * 8.0 + f32(k) * 2.094;
        threads += flat_line(a - 0.5 * sin(turn), 0.06) * (0.55 + 0.45 * cos(turn));
    }
    d = clamp(packet * 1.1 + threads * 0.55 + flat_line(a, 0.5) * 0.07, 0.0, 1.0);
    color = vec3f(1.0 + packet * 0.6);
#elif STUN
    let turn = in.uv.x * TAU;
    let far = y * reach;
    ends = smoothstep(0.0, 0.05, y) * (1.0 - smoothstep(0.93, 1.0, y));
    let place = far / 0.75 - (t * 1.1 + 0.4 * sin(t * 0.7) + 0.15 * sin(t * 1.9 + 1.0));
    let cell = floor(place);
    let near = (fract(place) - (0.15 + 0.7 * number(cell + 11.0))) / (0.05 + 0.13 * number(cell + 23.0));
    let pulse = exp(-near * near) * pow(number(cell * 1.3 + 4.0), 2.0) * 1.4;
    let sense = select(-1.0, 1.0, number(cell + 31.0) > 0.5);
    let twist = turn * 2.0 + far * 1.9 * sense - t * (1.5 + 1.5 * number(cell + 41.0)) * sense;
    let sector = 0.3 + 0.7 * pow(0.5 + 0.5 * sin(twist), 2.0);
    let shimmer = (0.5 + 0.5 * sin(turn * 3.0 - far * 3.3 + t * 4.0 + sin(t * 1.5) * 1.6))
        * (0.5 + 0.5 * sin(far * 9.0 - t * 5.0 + turn));
    let thread = 0.05 + 0.05 * sin(far * 20.0 - t * 8.0 + turn * 4.0);
    let rim = 1.0 - abs(dot(normalize(in.normal), normalize(in.to_camera)));
    d = (pulse * sector + 0.16 * shimmer + thread) * (0.45 + 1.1 * rim);
    color = vec3f(1.0 + 1.4 * clamp(pulse, 0.0, 1.0)) * clamp(d, 0.0, 1.6);
#else
    let flow = 0.5 + 0.5 * sin(y * reach * 3.0 + t * 8.0);
    d = clamp((flat_line(a, 0.2) * (0.25 + 0.4 * flow) + flat_line(a, 0.5) * 0.12) * 0.9, 0.0, 1.0) * 0.15;
#endif
    s.albedo = color * instance.fx_color.rgb * instance.fx_color.a;
    s.alpha *= clamp(d * ends, 0.0, 1.0);
}
