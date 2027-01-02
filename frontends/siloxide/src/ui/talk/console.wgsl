// SPDX-License-Identifier: GPL-3.0-or-later
// What is round the screen of a computer: the thing that it is the screen of, seen from right before it. Most are a console of pale
// steel, with a strip of lights, switches, and a wing with lit panes on each side. Those of the Rakata are a bowl of carved stone.
//
// Lengths are shares of the height of the window, and everything is laid out round the screen.

struct Console {
    // The size of the window, the seconds that the lights have been going, and the make: 0 steel, 1 stone.
    about: vec4f,
    // The screen with the words: its middle, and half its size.
    screen: vec4f,
    // The same for the opening through which a camera of the area is seen. It has no size if there is none.
    opening: vec4f,
}

@group(1) @binding(0) var<uniform> console: Console;

const STEEL = vec3f(0.415, 0.450, 0.575);
const STEEL_DARK = vec3f(0.075, 0.085, 0.120);
const PANE = vec3f(0.018, 0.024, 0.042);
const GLOW = vec3f(0.10, 0.34, 1.0);
const GLOW_CORE = vec3f(0.74, 0.91, 1.0);
const LAMP = vec3f(1.0, 0.86, 0.36);
const STONE = vec3f(0.400, 0.275, 0.220);
const STONE_DARK = vec3f(0.190, 0.110, 0.078);
const DARK = vec3f(0.010, 0.014, 0.024);
const PHOSPHOR = vec3f(0.486, 1.0, 0.769);

fn chance(at: vec2f) -> f32 {
    let p = fract(at * vec2f(0.1031, 0.1030));
    let q = p + dot(p, p.yx + 33.33);
    return fract((q.x + q.y) * q.x * 7.13);
}

fn noise(at: vec2f) -> f32 {
    let cell = floor(at);
    let part = fract(at);
    let s = part * part * (3.0 - 2.0 * part);
    let above = mix(chance(cell), chance(cell + vec2f(1.0, 0.0)), s.x);
    let below = mix(chance(cell + vec2f(0.0, 1.0)), chance(cell + vec2f(1.0, 1.0)), s.x);
    return mix(above, below, s.y);
}

fn rough(at: vec2f) -> f32 {
    return noise(at) * 0.5 + noise(at * 2.1 + 7.0) * 0.3 + noise(at * 4.3 + 19.0) * 0.2;
}

/// A box with its corners cut off: how far its edge is, less than nothing within, and which way the nearest edge faces.
fn slab(at: vec2f, half: vec2f, cut: f32) -> vec3f {
    let past = abs(at) - half;
    let corner = (past.x + past.y + cut) * 0.70711;
    let side = vec2f(select(-1.0, 1.0, at.x > 0.0), select(-1.0, 1.0, at.y > 0.0));
    if (corner > max(past.x, past.y)) {
        return vec3f(corner, side * 0.70711);
    }
    if (past.x > past.y) {
        return vec3f(past.x, side.x, 0.0);
    }
    return vec3f(past.y, 0.0, side.y);
}

/// How far the outline of a box with round corners is.
fn ring(at: vec2f, half: vec2f, round: f32) -> f32 {
    let past = abs(at) - half + round;
    return abs(length(max(past, vec2f(0.0))) + min(max(past.x, past.y), 0.0) - round);
}

/// How far a line from one place to another is.
fn stroke(at: vec2f, one: vec2f, other: vec2f) -> f32 {
    let along = other - one;
    let share = clamp(dot(at - one, along) / dot(along, along), 0.0, 1.0);
    return length(at - one - along * share);
}

fn within(far: f32, soft: f32) -> f32 {
    return 1.0 - smoothstep(-soft * 0.5, soft * 0.5, far);
}

/// The light on an edge that faces this way, `wide` from the outline inwards. The lamp is above, a little to the left.
fn bevel(shape: vec3f, wide: f32, soft: f32) -> f32 {
    let on = within(shape.x, soft) * (1.0 - smoothstep(wide - soft, wide, -shape.x));
    return on * dot(shape.yz, vec2f(-0.35, -0.94));
}

/// A raised part: its shade from below, its surface, and its lit edge.
fn raised(under: vec3f, surface: vec3f, shape: vec3f, wide: f32, soft: f32) -> vec3f {
    let shade = 1.0 - 0.55 * (1.0 - smoothstep(0.0, wide * 2.5, shape.x));
    let light = bevel(shape, wide, soft);
    let own = surface * (1.0 + light * 0.75) + vec3f(max(light, 0.0) * 0.05);
    return mix(under * shade, own, within(shape.x, soft));
}

/// A part that is sunk in: the edge below catches the light, and the one above throws a shadow into it.
fn sunk(under: vec3f, floor: vec3f, shape: vec3f, wide: f32, soft: f32) -> vec3f {
    let rim = vec3f(shape.x - wide, -shape.yz);
    let lip = under * (1.0 + bevel(rim, wide, soft) * 0.75);
    let shade = mix(0.35, 1.0, smoothstep(0.0, wide * 2.5, -shape.x));
    return mix(lip, floor * shade, within(shape.x, soft));
}

/// The steel, with the dirt of years on it.
fn steel(at: vec2f) -> vec3f {
    let worn = rough(at * 9.0) * 0.34 + noise(at * vec2f(30.0, 340.0)) * 0.10 + noise(at * 260.0) * 0.07;
    return STEEL * (0.74 + worn);
}

/// Small lamps in a row of cells. Some are lit, and now and then one goes on or off slowly.
fn lamps(at: vec2f, half: vec2f, cells: vec2f, seed: f32, soft: f32) -> vec3f {
    let place = (at / half * 0.5 + 0.5) * cells;
    let cell = floor(place);
    let size = half * 2.0 / cells;
    let own = (fract(place) - 0.5) * size;
    let turn = console.about.z * 0.16 + chance(cell + seed * 3.7) * 7.0;
    let now = chance(cell * 1.7 + vec2f(floor(turn) * 5.3, seed));
    let next = chance(cell * 1.7 + vec2f((floor(turn) + 1.0) * 5.3, seed));
    let wanted = vec2f(step(0.6, now), step(0.6, next));
    let on = mix(wanted.x, wanted.y, smoothstep(0.8, 1.0, fract(turn)));
    let lamp = slab(own, size * vec2f(0.37, 0.30), 0.0);
    let inside = step(max(abs(at.x) - half.x, abs(at.y) - half.y), 0.0);
    let body = within(lamp.x, soft) * inside;
    let halo = exp(-max(lamp.x, 0.0) / (size.y * 0.22)) * inside * on;
    return body * mix(vec3f(0.035, 0.040, 0.050), LAMP * 0.92, on) + LAMP * vec3f(0.9, 0.62, 0.3) * halo * 0.22;
}

/// One lit pane of a wing: dark glass with a shape of light behind it. `far` is how far that shape is.
fn pane(under: vec3f, shape: vec3f, far: f32, band: f32, soft: f32) -> vec3f {
    let glass = PANE * (1.0 + 1.3 * smoothstep(0.15, 0.0, -shape.x));
    var color = sunk(under, glass, shape, 0.006, soft);
    let breath = 0.94 + 0.06 * sin(console.about.z * 0.7);
    let halo = (exp(-far / 0.012) * 0.95 + exp(-far / 0.045) * 0.32 + band * 0.30) * breath;
    let inside = within(shape.x + 0.002, soft);
    color += GLOW * halo * inside;
    return mix(color, GLOW_CORE, within(far - 0.0052, max(soft, 0.003)) * inside);
}

/// A wing. `along` goes from the console outwards, and `up` from -1 at its upper edge to 1 at its lower one.
fn wing(under: vec3f, along: f32, up: f32, long: f32, high: f32, soft: f32, seed: f32) -> vec3f {
    let at = vec2f(along - long * 0.5, up * high);
    let body = slab(at, vec2f(long * 0.5, high), 0.03);
    var color = raised(under, steel(at + seed), body, 0.010, soft);
    let plate = slab(at, vec2f(long * 0.5 - 0.020, high - 0.022), 0.022);
    let groove = within(abs(plate.x) - 0.0014, soft);
    color *= 1.0 - 0.55 * groove;

    // Two panes above two others, with a bar of steel between them. Those next to the console are narrow.
    let low = select(-1.0, 1.0, at.y > 0.0);
    let middle = high * 0.5 - 0.004;
    let tall = high * 0.5 - 0.046;
    let slim = long * 0.11;
    let broad = long * 0.5 - slim - 0.048;
    let first = vec2f(along - 0.036 - slim, at.y - low * middle);
    let second = vec2f(along - long + 0.036 + broad, at.y - low * middle);
    // The light is close to the bar in the lower panes, and not as close in the upper ones.
    let lit = -low * (tall - select(0.085, 0.062, low > 0.0));

    let elbow = vec2f(slim * 0.45, lit);
    let end = vec2f(-slim * 0.35, lit);
    let hook = min(stroke(first, end, elbow), stroke(first, elbow, elbow + vec2f(0.0, low * tall * 0.62)));
    color = pane(color, slab(first, vec2f(slim, tall), 0.008), hook, exp(-abs(first.y - lit) / 0.03), soft);
    let pill = ring(second - vec2f(0.0, lit), vec2f(broad * 0.80, 0.0125), 0.0105);
    color = pane(color, slab(second, vec2f(broad, tall), 0.008), pill, exp(-abs(second.y - lit) / 0.03), soft);

    // What holds the panes.
    let bolts = min(
        length(vec2f(along - 0.036 - slim * 2.0 - 0.006, abs(at.y) - high + 0.034)),
        length(vec2f(along - 0.036 - slim * 2.0 - 0.006, at.y)),
    );
    return color * (1.0 - 0.6 * within(bolts - 0.0042, soft));
}

/// A plate with switches: a grid of small sockets.
fn switches(under: vec3f, at: vec2f, half: vec2f, cells: vec2f, soft: f32) -> vec3f {
    let plate = slab(at, half, 0.003);
    var color = raised(under, steel(at * 1.7) * 1.12, plate, 0.003, soft);
    let inner = half - 0.005;
    let place = (at / inner * 0.5 + 0.5) * cells;
    let size = inner * 2.0 / cells;
    let socket = slab((fract(place) - 0.5) * size, size * 0.33, 0.0);
    let inside = within(plate.x + 0.005, soft);
    color = mix(color, sunk(color, STEEL_DARK * 0.7, socket, 0.0016, soft), inside);
    return color;
}

fn of_steel(place: vec2f, soft: f32) -> vec3f {
    let screen = console.screen;
    let at = place - screen.xy;
    let half = screen.zw;
    let side = console.about.x / console.about.y * 0.5;

    // The room behind it is dark, but for the light of the panes.
    let shine = exp(-abs(at.y + 0.02) / 0.30);
    var color = DARK + GLOW * 0.045 * shine + STEEL_DARK * 0.10 * rough(place * 3.0);

    // The middle part has its switches on the right, so that it is wider there.
    let left = half.x + 0.036;
    let right = half.x + 0.086;
    let above = half.y + 0.066;
    let below = half.y + 0.078;
    let body_half = vec2f((left + right) * 0.5, (above + below) * 0.5);
    let body_at = at - vec2f((right - left) * 0.5, (below - above) * 0.5);

    // The column that it stands on.
    let down = at.y - below;
    let column = slab(vec2f(body_at.x * (1.0 + max(down, 0.0) * 0.9), down - 0.2), vec2f(0.125, 0.22), 0.0);
    color = raised(color, steel(at + 3.0) * 0.72, column, 0.010, soft);
    let hollow = slab(vec2f(body_at.x, down - 0.2), vec2f(0.075, 0.185), 0.006);
    color = sunk(color, PANE * 1.4, hollow, 0.005, soft);

    // The wings come towards the one who stands there, so they are not as high at their far ends. If there is no room, they
    // go on beyond the window.
    let start = vec2f(left, right) + 0.016;
    for (var i = 0; i < 2; i++) {
        let toward = select(1.0, -1.0, i == 0);
        let room = side - select(start.y, start.x, i == 0);
        let long = clamp(room - 0.020, 0.22, 0.60);
        let along = at.x * toward - select(start.y, start.x, i == 0);
        let share = clamp(along / long, 0.0, 1.0);
        let top = mix(-above + 0.012, -above + 0.012 + long * 0.13, share);
        let foot = mix(below - 0.030, below - 0.030 - long * 0.24, share);
        let high = (below + above) * 0.5 - 0.021;
        let up = (at.y - (top + foot) * 0.5) / ((foot - top) * 0.5);
        let hinge = slab(vec2f(along + 0.006, at.y - (below - above) * 0.5), vec2f(0.010, above * 0.80), 0.0);
        color = mix(color, STEEL_DARK * (0.5 + 0.5 * noise(vec2f(at.y * 90.0, 1.0))), within(hinge.x, soft));
        color = wing(color, along, up, long, high, soft, toward * 5.0);
    }

    let body = slab(body_at, body_half, 0.026);
    color = raised(color, steel(at), body, 0.011, soft);
    let seam = slab(body_at, body_half - 0.017, 0.020);
    color *= 1.0 - 0.5 * within(abs(seam.x) - 0.0013, soft);

    // Slots in two groups over the screen, as for the air that cools it.
    let high_up = at.y + half.y + 0.033;
    for (var i = 0; i < 2; i++) {
        let group = at.x - select(1.0, -1.0, i == 0) * half.x * 0.66;
        let number = clamp(round(group / 0.019), -4.0, 4.0);
        let slot = slab(vec2f(group - number * 0.019, high_up), vec2f(0.0052, 0.0125), 0.003);
        color = sunk(color, STEEL_DARK * 0.35, slot, 0.0022, soft);
    }
    let badge = slab(vec2f(at.x, high_up), vec2f(half.x * 0.30, 0.0125), 0.006);
    color = sunk(color, steel(at * 1.3) * 0.62, badge, 0.0025, soft);
    let score = abs(abs(at.x) - half.x * 0.10) - 0.0011;
    color *= 1.0 - 0.45 * within(max(score, badge.x + 0.003), soft);

    // The strip of lamps below it.
    let strip_at = vec2f(at.x, at.y - half.y - 0.038);
    let strip_half = vec2f(half.x * 0.93, 0.0185);
    let strip = slab(strip_at, strip_half, 0.004);
    color = sunk(color, PANE * 0.8, strip, 0.004, soft);
    let third = half.x * 0.62;
    color += lamps(strip_at + vec2f(third, 0.0), vec2f(half.x * 0.25, 0.0125), vec2f(12.0, 2.0), 1.0, soft);
    color += lamps(strip_at - vec2f(third, 0.0), vec2f(half.x * 0.25, 0.0125), vec2f(12.0, 2.0), 2.0, soft);
    let wires = abs(slab(strip_at, vec2f(half.x * 0.28, 0.0095), 0.003).x) - 0.0009;
    let parted = abs(strip_at.x - clamp(round(strip_at.x / 0.05), -2.0, 2.0) * 0.05) - 0.0009;
    let drawn = min(wires, max(parted, abs(strip_at.y) - 0.0095));
    color = mix(color, STEEL * 0.55, within(drawn, soft) * 0.8);

    // The switches beside it, from the top down.
    let middle = half.x + 0.0485;
    let parts = half.y * 2.0;
    color = switches(color, at - vec2f(middle, -half.y + parts * 0.12), vec2f(0.020, parts * 0.10), vec2f(2.0, 5.0), soft);
    let blank = slab(at - vec2f(middle, -half.y + parts * 0.31), vec2f(0.020, parts * 0.055), 0.003);
    color = sunk(color, PANE, blank, 0.003, soft);
    color = switches(color, at - vec2f(middle, -half.y + parts * 0.53), vec2f(0.020, parts * 0.13), vec2f(2.0, 7.0), soft);
    let dark = slab(at - vec2f(middle, -half.y + parts * 0.76), vec2f(0.020, parts * 0.055), 0.003);
    color = sunk(color, PANE, dark, 0.003, soft);
    color += lamps(at - vec2f(middle, -half.y + parts * 0.76), vec2f(0.016, parts * 0.045), vec2f(2.0, 3.0), 4.0, soft);
    color = switches(color, at - vec2f(middle, -half.y + parts * 0.92), vec2f(0.020, parts * 0.065), vec2f(2.0, 3.0), soft);

    // The frame of the screen stands out from all this.
    let frame = slab(at, half + 0.0125, 0.008);
    color = raised(color, steel(at * 1.2) * 0.86, frame, 0.004, soft);
    return color;
}

/// The stone, with the signs of its makers worn into it.
fn stone(at: vec2f, is_dark: f32) -> vec3f {
    let worn = rough(at * 7.0) * 0.60 + noise(at * 46.0) * 0.20 + noise(at * 190.0) * 0.14;
    // Lines of signs, which are only left in places.
    let sign = smoothstep(0.52, 0.64, noise(at * vec2f(150.0, 92.0)));
    let left = smoothstep(0.45, 0.62, noise(at * 9.0 + 31.0));
    return mix(STONE, STONE_DARK, is_dark) * (0.50 + worn) * (1.0 - 0.38 * sign * left);
}

fn of_stone(place: vec2f, soft: f32) -> vec3f {
    let screen = console.screen;
    let at = place - screen.xy;
    let half = screen.zw;
    var color = DARK * vec3f(1.3, 0.9, 0.7) + STONE_DARK * 0.10 * rough(place * 3.0);

    // The bowl is between two arcs that meet in a horn on each side.
    // The horns reach the sides of the window, and rise towards them.
    let side = console.about.x / console.about.y * 0.5;
    let wide = clamp(0.86 / side, 0.60, 1.0);
    let flat = vec2f(at.x * wide, at.y + 0.24 * at.x * at.x * wide * wide);
    let above = flat - vec2f(0.0, 0.76);
    let below = flat + vec2f(0.0, 0.56);
    let outer = vec3f(length(above) - 1.215, normalize(above));
    let inner = vec3f(length(below) - 1.030, normalize(below));
    var bowl = outer;
    if (inner.x > outer.x) {
        bowl = inner;
    }
    // Ribs run up from below its foot, every other one dark.
    let ray = atan2(flat.x, 1.25 - flat.y) / 0.110;
    let rib = round(ray);
    let is_dark = abs(rib) % 2.0;
    let edge = (0.5 - abs(ray - rib)) * 0.110 * length(vec2f(flat.x, 1.25 - flat.y));
    let fold = 1.0 - 0.60 * (1.0 - smoothstep(0.002, 0.009, edge));
    let lean = 1.0 - 0.25 * abs(flat.x);
    color = raised(color, stone(at, is_dark) * fold * lean, bowl, 0.026, soft);
    // Rungs on the pale ones.
    let reach = length(vec2f(flat.x, 1.25 - flat.y));
    let step_at = reach / 0.030;
    let rung = (abs(fract(step_at) - 0.5) - 0.20) * 0.030;
    let across = abs(ray - rib) * 0.110 * reach - 0.034;
    let high = abs(reach - 1.36) - 0.105;
    let carved = within(max(max(rung, across), high), soft) * (1.0 - is_dark) * step(0.5, abs(rib)) * within(bowl.x + 0.04, soft);
    color *= 1.0 - 0.62 * carved;

    // The shelf under the screen, and the frame that holds it.
    let shelf_at = flat + vec2f(0.0, 0.42);
    let shelf = vec3f(abs(length(shelf_at) - (half.y + 0.465)) - 0.026, normalize(shelf_at));
    let is_low = smoothstep(0.02, 0.05, at.y);
    color = mix(color, raised(color, stone(at + 2.0, 0.25) * 1.15, shelf, 0.012, soft), is_low);
    let frame = slab(at, half + 0.050, 0.075);
    color = raised(color, stone(at + 5.0, 0.15) * 1.05, frame, 0.016, soft);
    let line = slab(at, half + 0.030, 0.060);
    color *= 1.0 - 0.6 * within(abs(line.x) - 0.0022, soft);
    let rim = slab(at, half + 0.014, 0.010);
    return raised(color, stone(at + 9.0, 0.8), rim, 0.005, soft);
}

@fragment
fn fs(in: CanvasIn) -> @location(0) vec4f {
    let size = console.about.xy;
    let place = in.uv * vec2f(size.x / size.y, 1.0);
    let soft = max(fwidth(place.y), 1e-5);
    let has_view = console.opening.z > 0.0;
    let is_stone = console.about.w > 0.5;
    var color = vec3f(0.0);
    if (is_stone) {
        color = of_stone(place, soft);
    } else {
        color = of_steel(place, soft);
    }

    // The screen lies in a hollow, and throws a little of its light on what is round it.
    let at = place - console.screen.xy;
    let hollow = slab(at, console.screen.zw + 0.003, 0.0);
    color += PHOSPHOR * 0.045 * exp(-max(hollow.x, 0.0) / 0.030);
    color = mix(color, vec3f(0.004, 0.012, 0.014), within(hollow.x, soft));

    // Darker towards the corners of the window.
    let away = (in.uv - 0.5) * vec2f(1.1, 1.0);
    let dim = 1.0 - 0.45 * smoothstep(0.20, 1.0, dot(away, away) * 2.0);
    // What gives light itself stays as bright.
    color *= mix(dim, 1.0, smoothstep(0.55, 0.9, max(color.r, color.b)));

    var shown = 1.0;
    if (has_view) {
        let view = slab(place - console.opening.xy, console.opening.zw, 0.022);
        let own = select(steel(place), stone(place, 0.15), is_stone);
        let frame = vec3f(view.x - 0.024, view.yz);
        color = raised(color, own * 0.9, frame, 0.007, soft);
        color = sunk(color, vec3f(0.0), view, 0.005, soft);
        shown = 1.0 - within(view.x + 0.002, soft);
    }
    return vec4f(color, 1.0) * shown * in.color.a;
}
