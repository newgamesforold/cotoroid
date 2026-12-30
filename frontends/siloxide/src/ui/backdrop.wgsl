// SPDX-License-Identifier: GPL-3.0-or-later
// What is behind a page that covers the world: a dark blue with a grid that drifts, faint lines across and small lights that
// come and go. The numbers are those of `BACKDROP` in `frontends/godot/scripts/ui_kit.gd`.

struct Backdrop {
    // The time in seconds.
    time: vec4f,
}

@group(1) @binding(0) var<uniform> backdrop: Backdrop;

const TOP = vec4f(0.02, 0.05, 0.1, 0.97);
const BOTTOM = vec4f(0.004, 0.01, 0.026, 0.985);
/// How far the lines of the grid are apart, and how large the squares are that can each have a light, in pixels.
const GRID = 72.0;
const CELL = 56.0;

@fragment
fn fs(in: CanvasIn) -> @location(0) vec4f {
    let at = in.position.xy;
    let place = at * canvas.scale * 0.5;
    let time = backdrop.time.x;
    let base = mix(TOP, BOTTOM, place.y);
    var color = base.rgb;

    let from_line = abs(fract((at + vec2f(time * 5.0, time * 2.5)) / GRID) - 0.5);
    let grid = smoothstep(0.482, 0.5, max(from_line.x, from_line.y));
    color += vec3f(0.05, 0.19, 0.3) * grid * 0.33 * (1.0 - place.y * 0.55);
    color *= 0.965 + 0.035 * sin(at.y * 1.6 - time * 0.9);

    let chance = fract(sin(dot(floor(at / CELL), vec2f(12.9898, 78.233))) * 43758.5453);
    let light = vec2f(fract(chance * 7.0), fract(chance * 13.0)) * CELL;
    let far = length(fract(at / CELL) * CELL - light);
    let twinkle = 0.5 + 0.5 * sin(time * (0.5 + chance * 2.0) + chance * 30.0);
    color += vec3f(0.6, 0.82, 1.0) * step(0.94, chance) * (1.0 - smoothstep(0.0, 1.7, far)) * twinkle * 0.7;

    let edge = 1.0 - smoothstep(0.25, 1.25, length(place - 0.5) * 1.5);
    color *= 0.5 + 0.5 * edge;
    return vec4f(color, 1.0) * base.a * in.color.a;
}
