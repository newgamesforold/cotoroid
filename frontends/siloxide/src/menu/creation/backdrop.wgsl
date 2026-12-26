// SPDX-License-Identifier: GPL-3.0-or-later
// The stage behind the people that can be chosen: a dark room with drifting haze, and a light in the floor under each of
// them. The numbers are those of `frontends/godot/scripts/creation_stage.gd`.

struct Stage {
    // The colour of the lights, and the time in seconds.
    accent: vec4f,
    // The size of the window.
    size: vec4f,
    // The middle of each light in the window, how wide it is and how strong.
    lamps: array<vec4f, 4>,
}

@group(1) @binding(0) var<uniform> stage: Stage;

fn hash(at: vec2f) -> f32 {
    return fract(sin(dot(at, vec2f(127.1, 311.7))) * 43758.5453);
}

fn noise(at: vec2f) -> f32 {
    let cell = floor(at);
    let part = fract(at);
    let soft = part * part * (3.0 - 2.0 * part);
    let above = mix(hash(cell), hash(cell + vec2f(1.0, 0.0)), soft.x);
    let below = mix(hash(cell + vec2f(0.0, 1.0)), hash(cell + vec2f(1.0, 1.0)), soft.x);
    return mix(above, below, soft.y);
}

@fragment
fn fs(in: CanvasIn) -> @location(0) vec4f {
    let place = in.position.xy * canvas.scale * 0.5;
    let at = place * stage.size.xy;
    let square = at / stage.size.y;
    let time = stage.accent.w;
    let accent = stage.accent.rgb;
    var color = mix(vec3f(0.03, 0.06, 0.1), vec3f(0.0, 0.005, 0.015), smoothstep(0.0, 1.0, place.y));
    let haze = noise(square * 2.2 + vec2f(time * 0.018, time * 0.006)) * 0.6
        + noise(square * 5.5 - vec2f(time * 0.012, -time * 0.004)) * 0.4;
    let from_band = (place.y - 0.66) / 0.3;
    color += accent * haze * haze * exp(-from_band * from_band) * 0.075;
    for (var i = 0; i < 4; i++) {
        let lamp = stage.lamps[i];
        if lamp.w <= 0.0 {
            continue;
        }
        let from_lamp = at - lamp.xy;
        let far = length(from_lamp / vec2f(lamp.z, lamp.z * 0.22));
        // The ring in the floor and the glow in it.
        color += accent * lamp.w * (exp(-far * far * 1.8) * 0.42 + (1.0 - smoothstep(0.0, 0.07, abs(far - 1.0))) * 0.22);
        // The light that rises from it.
        let rise = from_lamp / vec2f(lamp.z * 0.8, stage.size.y * 0.75);
        if rise.y < 0.0 {
            color += accent * lamp.w * exp(-rise.x * rise.x * 2.5) * exp(rise.y * 2.2) * 0.055;
        }
    }
    let edge = length((place - vec2f(0.5, 0.48)) * vec2f(1.0, 1.3));
    color *= 0.4 + 0.6 * (1.0 - smoothstep(0.35, 1.25, edge));
    return vec4f(color, 1.0) * in.color.a;
}
