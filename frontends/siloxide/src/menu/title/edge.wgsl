// SPDX-License-Identifier: GPL-3.0-or-later
// What is between the world behind the menu and the menu. The scene of the menu was made for a window of 4 to 3, so it goes
// dark at its sides. Over a place there is a soft shadow behind the menu instead. The numbers are those of
// `frontends/godot/scripts/title.gd`.

struct Edge {
    // The size of the window, how far the title can be seen, and 1 over a place.
    window: vec4f,
    // Where the shadow is in the window: its corner and its size.
    pool: vec4f,
}

@group(1) @binding(0) var<uniform> edge: Edge;

@fragment
fn fs(in: CanvasIn) -> @location(0) vec4f {
    let size = edge.window.xy;
    let at = in.position.xy * canvas.scale * 0.5 * size;
    var dark = 0.0;
    if edge.window.w > 0.5 {
        let from = ((at - edge.pool.xy) / edge.pool.zw - vec2f(0.5, 0.4)) * vec2f(1.9, 1.35);
        dark = 0.78 * (1.0 - smoothstep(0.45, 1.0, length(from)));
    } else {
        let side = smoothstep(size.y * 0.4, size.y * 0.6, abs(at.x - size.x * 0.5));
        let top = 1.0 - smoothstep(0.0, size.y * 0.14, at.y);
        let bottom = smoothstep(size.y * 0.5, size.y * 0.9, at.y) * 0.7;
        dark = max(side, max(top, bottom));
    }
    return vec4f(0.0, 0.0, 0.0, 1.0 - (1.0 - dark) * edge.window.z);
}
