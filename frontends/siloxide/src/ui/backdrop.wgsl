// SPDX-License-Identifier: GPL-3.0-or-later
// What is behind a page: the lit display with faint rings and lines, all round the middle of the window, and the dark bay between
// two circles in it. The shape is that of section 4 in `specs/ui-design-language.md`.

struct Backdrop {
    // The size of the window, how far the bay is moved as a share of the height, and what is drawn: 0 the display, 1 with the bay, 2
    // closed in, or 3 a box of it, for which the third is how round its corners are.
    about: vec4f,
    // Whether the crescent on the right is lit, how far the middles of the circles are from the middle of the bay, and how wide the
    // crescents are in the middle.
    more: vec4f,
    lit: array<vec4f, 3>,
    bay: array<vec4f, 3>,
    crescent: vec4f,
    line: vec4f,
}

@group(1) @binding(0) var<uniform> backdrop: Backdrop;

const TAU = 6.2831853;
const EDGE = 0.8256;

fn between(colors: array<vec4f, 3>, first: f32, second: f32, at: f32) -> vec3f {
    let inner = mix(colors[0].rgb, colors[1].rgb, clamp(at / first, 0.0, 1.0));
    return mix(inner, colors[2].rgb, clamp((at - first) / (second - first), 0.0, 1.0));
}

/// How much of a line of this width is at a distance, where `soft` is the size of a pixel.
fn line(far: f32, width: f32, soft: f32) -> f32 {
    return 1.0 - smoothstep(width * 0.5 - soft * 0.5, width * 0.5 + soft * 0.5, abs(far));
}

@fragment
fn fs(in: CanvasIn) -> @location(0) vec4f {
    let size = backdrop.about.xy;
    // From the middle, in heights of the window.
    let place = (in.uv - 0.5) * vec2f(size.x / size.y, 1.0);
    let soft = max(fwidth(place.y), 1e-5);
    let shift = backdrop.about.z;
    let far = length(place - vec2f(0.0, -0.05));

    // The display, brightest behind the bay.
    var color = between(backdrop.lit, 0.62, 1.06, max(far - 0.26, 0.0));
    let thin = 0.0022;
    let faint = 0.0014;
    var ring = 0.0;
    for (var i = 0; i < 4; i++) {
        let radius = array<f32, 4>(0.256, 0.4, 0.622, 0.911)[i];
        ring = max(ring, line(length(place) - radius, thin, soft));
    }
    ring = max(ring, line(place.y + 0.022, thin, soft));
    // Marks round the second ring, longer every thirty degrees.
    let angle = atan2(place.y, place.x) / TAU * 72.0;
    let nearest = abs(fract(angle + 0.5) - 0.5) / 72.0 * TAU * length(place);
    let is_long = abs(fract(angle / 6.0 + 0.5) - 0.5) * 6.0 < 0.5;
    let start = select(0.384, 0.371, is_long);
    let on = step(start, length(place)) * step(length(place), 0.4);
    let marks = line(nearest, faint, soft) * on;
    // Wide arcs across the foot.
    let low = max(
        line(length(place - vec2f(0.0, 1.34)) - 1.2, faint, soft),
        line(length(place - vec2f(0.0, 1.43)) - 1.2, faint, soft),
    );
    let glow = max(ring * 0.24, max(marks, low) * 0.2);
    color = mix(color, backdrop.line.rgb, glow);

    if (backdrop.about.w > 2.5) {
        let round = backdrop.about.z;
        let past = abs(in.uv - 0.5) * size - size * 0.5 + round;
        let edge = length(max(past, vec2f(0.0))) + min(max(past.x, past.y), 0.0) - round;
        let pixel = max(fwidth(edge), 1e-5);
        color = mix(color, backdrop.line.rgb, line(edge + pixel, 2.0 * pixel, pixel));
        return vec4f(color, 1.0) * (1.0 - smoothstep(-pixel, 0.0, edge)) * in.color.a;
    }
    if (backdrop.about.w > 1.5) {
        // The display has closed in from above and below, and the world is between two circles.
        let edges = backdrop.bay[0];
        let above = length(place - vec2f(0.0, edges.x)) - edges.y;
        let below = length(place - vec2f(0.0, edges.z)) - edges.w;
        let edge = max(above, below);
        // A crescent along each, widest in the middle.
        let half = size.x / size.y * 0.5;
        let across = place.x / (half * 0.72);
        let thick = 0.024 * max(1.0 - across * across, 0.0);
        let on = 1.0 - smoothstep(thick - soft * 0.5, thick + soft * 0.5, edge);
        color = mix(color, backdrop.crescent.rgb, on);
        color = mix(color, backdrop.line.rgb, line(edge, 0.0018, soft));
        let shown = smoothstep(-soft * 0.5, soft * 0.5, edge + 0.0009);
        return vec4f(color, 1.0) * shown * in.color.a;
    }
    if (backdrop.about.w > 0.5) {
        let beyond = backdrop.more.y;
        let own = place - vec2f(shift, 0.0);
        let left = length(own - vec2f(beyond, 0.0));
        let right = length(own + vec2f(beyond, 0.0));
        // The crescents: between the edge of the bay and a flatter circle outside it.
        let half = 0.391;
        let bulge = backdrop.more.z;
        let outer = sqrt(EDGE * EDGE - half * half);
        // Where that circle is at half height, and its radius.
        let most = beyond - EDGE - bulge;
        let chord = beyond - outer;
        let deep = chord - most;
        let round = (half * half + deep * deep) / (2.0 * deep);
        let l = length(own - vec2f(most + round, 0.0)) - round;
        let r = length(own + vec2f(most + round, 0.0)) - round;
        let within = step(abs(own.y), half);
        let dull = mix(backdrop.crescent.rgb, backdrop.bay[1].rgb, 0.62);
        let on_left = (1.0 - smoothstep(-soft * 0.5, soft * 0.5, l)) * within * step(own.x, 0.0);
        let on_right = (1.0 - smoothstep(-soft * 0.5, soft * 0.5, r)) * within * step(0.0, own.x);
        color = mix(color, backdrop.crescent.rgb, on_left);
        color = mix(color, mix(dull, backdrop.crescent.rgb, backdrop.more.x), on_right);

        let edge = max(left, right) - EDGE;
        let inside = 1.0 - smoothstep(-soft * 0.5, soft * 0.5, edge);
        var dark = between(backdrop.bay, 0.342, 0.622, length(own - vec2f(0.0, -0.055)));
        // A little light on the floor.
        let floor = length((own - vec2f(0.0, 0.42)) / vec2f(0.256, 0.029));
        dark = mix(dark, backdrop.line.rgb, 0.16 * (1.0 - smoothstep(0.9, 1.0, floor)));
        color = mix(color, dark, inside);
        color = mix(color, backdrop.line.rgb, line(edge, 0.0018, soft));
    }
    return vec4f(color, 1.0) * in.color.a;
}
