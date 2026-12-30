// SPDX-License-Identifier: GPL-3.0-or-later
// The galaxy behind the map: a leaning disc with two arms, dust, and stars that twinkle.

// The texture coordinates are the place on the page, in its units.
struct Sky {
    centre: vec2f,
    radius: f32,
    time: f32,
    // The middle of the page and how far its corners are from it.
    page: vec2f,
    corner: f32,
    // 1 while the ship jumps.
    jump: f32,
}

@group(1) @binding(0) var<uniform> sky: Sky;

fn hash(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(127.1, 311.7))) * 43758.5453);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let low = mix(hash(i), hash(i + vec2f(1.0, 0.0)), u.x);
    let high = mix(hash(i + vec2f(0.0, 1.0)), hash(i + vec2f(1.0, 1.0)), u.x);
    return mix(low, high, u.y);
}

fn clouds(at: vec2f) -> f32 {
    var p = at;
    var sum = 0.0;
    var part = 0.5;
    for (var i = 0; i < 5; i++) {
        sum += part * noise(p);
        p = p * 2.03 + vec2f(1.7, 9.2);
        part *= 0.5;
    }
    return sum;
}

fn stars(px: vec2f, cell: f32, chance: f32, time: f32) -> f32 {
    let c = floor(px / cell);
    let h = hash(c);
    let at = (c + vec2f(hash(c + 3.1), hash(c + 7.7))) * cell;
    let size = mix(0.6, 1.6, hash(c + 1.3));
    let twinkle = 0.65 + 0.35 * sin(time * mix(0.6, 2.2, hash(c + 5.0)) + h * 40.0);
    return select(1.0 - smoothstep(0.0, size + 0.8, length(px - at)), 0.0, h < 1.0 - chance) * twinkle;
}

@fragment fn fs(in: CanvasIn) -> @location(0) vec4f {
    let px = in.uv;
    let d = (px - sky.centre) / sky.radius;
    let tilt = -0.21;
    var q = vec2f(d.x * cos(tilt) + d.y * sin(tilt), -d.x * sin(tilt) + d.y * cos(tilt));
    q.y /= 0.42;
    let r = length(q);
    let s = atan2(q.y, q.x) - 1.9 * log(r + 0.03) - sky.time * 0.01;
    let arm = pow(0.5 + 0.5 * cos(2.0 * s), 2.5);
    let lane = pow(0.5 + 0.5 * cos(2.0 * s + 0.7), 8.0);
    let dust = clouds(q * 5.0 + vec2f(sky.time * 0.004, 0.0));
    let disc = 1.0 - smoothstep(0.12, 1.05, r);
    let body = arm * disc * (0.45 + 0.75 * dust) - lane * disc * 0.35 * dust;
    let core = exp(-r * r * 26.0);
    let cool = vec3f(0.42, 0.58, 1.0);
    let warm = vec3f(1.0, 0.84, 0.6);
    var color = mix(vec3f(0.012, 0.024, 0.047), vec3f(0.05, 0.1, 0.2), exp(-r * 1.6) * 0.8);
    color += mix(cool, warm, exp(-r * 3.2)) * max(body, 0.0) * 0.55;
    color += warm * core * 1.1 + vec3f(1.0, 0.95, 0.88) * exp(-r * r * 400.0) * 0.8;
    color += vec3f(0.25, 0.35, 0.8) * clouds(px / 420.0) * 0.05;
    var light = stars(px, 7.0, 0.03 + 0.25 * clamp(body + core, 0.0, 1.0), sky.time);
    light += stars(px + 1000.0, 19.0, 0.18, sky.time * 0.7) * 1.3;
    color += mix(vec3f(0.8, 0.88, 1.0), vec3f(1.0, 0.9, 0.75), hash(floor(px / 7.0))) * light;
    if sky.jump > 0.0 {
        let v = px - sky.page;
        let bin = floor(atan2(v.y, v.x) * 60.0);
        let far = length(v) / sky.corner;
        let head = fract(hash(vec2f(bin, 3.0)) + sky.time * 1.6);
        let streak = (1.0 - smoothstep(0.0, 0.25, abs(far - head))) * step(0.55, hash(vec2f(bin, 1.0)))
            * smoothstep(0.0, 0.2, far);
        color = mix(color * (1.0 - 0.6 * sky.jump), vec3f(0.85, 0.93, 1.0), streak * sky.jump);
    }
    return vec4f(clamp(color, vec3f(0.0), vec3f(1.0)), 1.0) * in.color.a;
}
