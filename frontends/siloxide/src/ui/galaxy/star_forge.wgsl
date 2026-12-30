// SPDX-License-Identifier: GPL-3.0-or-later
// The hull of the Star Forge: plates in light and dark greys, dark towards the spires and pale towards the feet, as the
// station is painted in the game. The seams fade out when they are too small to draw.

varying height: f32;

fn hash(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(127.1, 311.7))) * 43758.5453);
}

fn vertex(v: ptr<function, Vertex>) {
    v.height = v.position.y;
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    // Bands of uneven height, each cut into a few tall plates of its own.
    let y = in.uv.y * 0.9 + 0.22 * sin(in.uv.y * 2.3);
    let band = floor(y);
    let across = in.uv.x * mix(0.9, 2.4, hash(vec2f(band, 4.0))) + hash(vec2f(band, 9.0));
    let f = vec2f(fract(across), fract(y));
    let w = vec2f(fwidth(in.uv.x) * 2.4, fwidth(in.uv.y) * 1.4) + 1e-5;
    let edge = min(f, vec2f(1.0) - f);
    let seam = 1.0 - min(smoothstep(0.01, 0.01 + w.x * 1.2, edge.x), smoothstep(0.01, 0.01 + w.y * 1.2, edge.y));
    let near = 1.0 - smoothstep(0.08, 0.3, max(w.x, w.y));
    let plate = mix(1.0, mix(0.9, 1.06, hash(vec2f(floor(across), band))), near);
    let tone = mix(0.62, 0.10, smoothstep(-5.0, 2.6, in.height));
    s.albedo = vec3f(0.90, 0.97, 1.0) * tone * plate * (1.0 - 0.35 * seam * near);
    s.roughness = 0.6;
    s.metallic = 0.1;
}
