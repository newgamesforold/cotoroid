// SPDX-License-Identifier: GPL-3.0-or-later
//
// A body drawn again a hair larger, unlit and added as light (`shells.rs`). A texture with frames plays them in place, any
// other one scrolls.
//   grid   columns, rows, frames a second, and how old the shell is in seconds, which stands still with the game
render_mode unshaded, cull_back, depth_draw_never, blend_add, fog_disabled, shadows_disabled;
param picture: texture(linear, repeat) = black;
param grid: vec4f = vec4f(1.0, 1.0, 0.0, 0.0);

fn vertex(v: ptr<function, Vertex>) {
    // The parts of a body differ in scale, and this is in metres.
    let scale = max(length(v.model[0].xyz), 1e-4);
    v.position += v.normal * 0.01 / scale;
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let size = max(params.grid.xy, vec2f(1.0));
    var color: vec4f;
    if size.x * size.y < 2.0 {
        color = sample(params.picture, in.uv + vec2f(0.0, 0.35 * params.grid.w));
    } else {
        let number = floor(params.grid.w * params.grid.z);
        let count = size.x * size.y;
        let now = number - count * floor(number / count);
        let cell = vec2f(now - size.x * floor(now / size.x), floor(now / size.x));
        color = sample_grad(params.picture, (fract(in.uv) + cell) / size, dpdx(in.uv) / size, dpdy(in.uv) / size);
    }
    s.albedo = color.rgb;
    s.alpha = color.a * 0.85;
}
