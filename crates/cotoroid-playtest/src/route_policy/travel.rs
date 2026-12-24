// SPDX-License-Identifier: GPL-3.0-or-later

//! Travel between planets: the galaxy map and the way off the ship.
//!
//! The content does this in three steps (`specs/travel.md` section 9): a
//! console's script opens the map, a pick starts the cutscene and brings the
//! party back aboard, and the ship's exit trigger runs the party screen, whose
//! exit script starts the module of the planet picked. All of it is read from
//! the plot graph and the protocol; nothing here names a module or a planet.

use super::*;

/// Tries to reach a console before the bot gives it up.
const MAX_CONSOLE_TRIES: u32 = 3;
/// Orders to walk onto the way off before the bot gives it up, and the ticks an
/// order stands when the leader has stopped.
const MAX_LEAVE_ORDERS: u32 = 8;
const LEAVE_ORDER_TICKS: u64 = 300;

/// The area a module resref belongs to: its letters before `_`, or before the
/// `m` and digits that number the module (`abc_m01aa` and `abcm01aa` both give
/// `abc`). A number in front is skipped (`101abc`, KotOR II's way).
#[must_use]
pub fn module_area(module: &str) -> String {
    let lower = module
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let end = (1..bytes.len())
        .find(|&i| {
            bytes[i] == b'_'
                || bytes[i].is_ascii_digit()
                || (bytes[i] == b'm' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        })
        .unwrap_or(bytes.len());
    lower[..end].to_string()
}

/// The planet to fly to for `module`: its own ([`planet_of_module`]) when that
/// is open to the party. When it is not, or no label names it, and one planet
/// only is open, that one: there is nowhere else to go (route-v69; the map may
/// list a place by another name than its modules). `None` when the party is
/// there already or the choice is not clear. `fly` is the label the plan names
/// (`@fly`, route-v99), taken when the module's own planet is not open.
#[must_use]
pub fn planet_to_pick(view: &GalaxyMapView, module: &str, fly: Option<&str>) -> Option<i32> {
    let named = planet_of_module(view, module);
    if named == Some(view.here) {
        return None;
    }
    let open: Vec<i32> = view
        .planets
        .iter()
        .filter(|p| p.available && p.selectable && p.planet.row != view.here)
        .map(|p| p.planet.row)
        .collect();
    named
        .filter(|row| open.contains(row))
        .or_else(|| {
            let fly = fly?;
            view.planets
                .iter()
                .find(|p| p.planet.label.eq_ignore_ascii_case(fly))
                .map(|p| p.planet.row)
                .filter(|row| open.contains(row))
        })
        .or_else(|| <[i32; 1]>::try_from(open).ok().map(|[only]| only))
}

/// The row of the planet whose table label starts with the area of `module`.
#[must_use]
pub fn planet_of_module(view: &GalaxyMapView, module: &str) -> Option<i32> {
    let area = module_area(module);
    if area.is_empty() {
        return None;
    }
    view.planets
        .iter()
        .find(|p| {
            p.planet
                .label
                .get(..area.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(&area))
        })
        .map(|p| p.planet.row)
}

/// The grid the search for a place to stand inside a trigger uses (millimetres).
const TRIGGER_SAMPLE_MM: i64 = 200;

/// (route-v100) Whether the straight line between two places passes over a
/// closed polygon.
pub(super) fn line_crosses(points: &[Position], from: Position, to: Position) -> bool {
    let (dx, dy) = (to.x_mm - from.x_mm, to.y_mm - from.y_mm);
    let steps = (dx.abs().max(dy.abs()) / TRIGGER_SAMPLE_MM).max(1);
    (0..=steps).any(|k| {
        inside_polygon(
            points,
            from.x_mm + dx * k / steps,
            from.y_mm + dy * k / steps,
        )
    })
}

/// Whether `(x, y)` lies inside a closed polygon (even-odd rule).
pub(super) fn inside_polygon(points: &[Position], x: i64, y: i64) -> bool {
    let mut inside = false;
    let mut j = points.len().wrapping_sub(1);
    for (i, p) in points.iter().enumerate() {
        let q = points[j];
        if (p.y_mm > y) != (q.y_mm > y) {
            let at = (q.x_mm - p.x_mm) * (y - p.y_mm) / (q.y_mm - p.y_mm) + p.x_mm;
            if x < at {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// The height of a walkable face of `mesh` under `(x, y)`, if there is one.
pub(super) fn walkable_height(mesh: &WalkmeshView, x: i64, y: i64) -> Option<i64> {
    mesh.faces.iter().find_map(|face| {
        if face.class != FaceClass::Walkable {
            return None;
        }
        let [a, b, c] = face
            .vertices
            .map(|v| mesh.vertices.get(v as usize).copied());
        let (a, b, c) = (a?, b?, c?);
        if x < a.x_mm.min(b.x_mm).min(c.x_mm)
            || x > a.x_mm.max(b.x_mm).max(c.x_mm)
            || y < a.y_mm.min(b.y_mm).min(c.y_mm)
            || y > a.y_mm.max(b.y_mm).max(c.y_mm)
        {
            return None;
        }
        let d = (b.y_mm - c.y_mm) * (a.x_mm - c.x_mm) + (c.x_mm - b.x_mm) * (a.y_mm - c.y_mm);
        if d == 0 {
            return None;
        }
        let u = (b.y_mm - c.y_mm) * (x - c.x_mm) + (c.x_mm - b.x_mm) * (y - c.y_mm);
        let v = (c.y_mm - a.y_mm) * (x - c.x_mm) + (a.x_mm - c.x_mm) * (y - c.y_mm);
        let w = d - u - v;
        let same_side = |t: i64| t == 0 || (t > 0) == (d > 0);
        (same_side(u) && same_side(v) && same_side(w))
            .then(|| (u * a.z_mm + v * b.z_mm + w * c.z_mm) / d)
    })
}

/// A place to stand inside a trigger polygon: its middle when that is walkable
/// (a trigger's middle is often not: the ground it covers may be a strip along
/// a wall), else the walkable point of a grid over it nearest the middle. In a
/// world with no walkmesh, the middle.
#[must_use]
pub fn trigger_stand_point(points: &[Position], mesh: &WalkmeshView) -> Option<Position> {
    let n = i64::try_from(points.len()).ok().filter(|n| *n > 0)?;
    let cx = points.iter().map(|p| p.x_mm).sum::<i64>() / n;
    let cy = points.iter().map(|p| p.y_mm).sum::<i64>() / n;
    let cz = points[0].z_mm;
    if mesh.faces.is_empty() {
        return Some(Position::new(cx, cy, cz));
    }
    if let Some(z) = walkable_height(mesh, cx, cy) {
        return Some(Position::new(cx, cy, z));
    }
    let (min_x, max_x) = (
        points.iter().map(|p| p.x_mm).min()?,
        points.iter().map(|p| p.x_mm).max()?,
    );
    let (min_y, max_y) = (
        points.iter().map(|p| p.y_mm).min()?,
        points.iter().map(|p| p.y_mm).max()?,
    );
    let mut best: Option<(i64, Position)> = None;
    let mut x = min_x;
    while x <= max_x {
        let mut y = min_y;
        while y <= max_y {
            if inside_polygon(points, x, y)
                && let Some(z) = walkable_height(mesh, x, y)
            {
                let d = (x - cx) * (x - cx) + (y - cy) * (y - cy);
                if best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, Position::new(x, y, z)));
                }
            }
            y += TRIGGER_SAMPLE_MM;
        }
        x += TRIGGER_SAMPLE_MM;
    }
    best.map(|(_, p)| p)
}

/// (route-v71) A walkable place outside a trigger polygon, the nearest to
/// `from` of eight directions and growing distances.
pub(super) fn step_out_point(
    points: &[Position],
    from: Position,
    mesh: &WalkmeshView,
) -> Option<Position> {
    const WAYS: [(i64, i64); 8] = [
        (10, 0),
        (0, 10),
        (-10, 0),
        (0, -10),
        (7, 7),
        (-7, 7),
        (-7, -7),
        (7, -7),
    ];
    (2..=8).find_map(|metres: i64| {
        WAYS.iter().find_map(|(dx, dy)| {
            let (x, y) = (from.x_mm + dx * metres * 100, from.y_mm + dy * metres * 100);
            if inside_polygon(points, x, y) {
                return None;
            }
            if mesh.faces.is_empty() {
                return Some(Position::new(x, y, from.z_mm));
            }
            walkable_height(mesh, x, y).map(|z| Position::new(x, y, z))
        })
    })
}

impl RoutePolicy {
    /// While the map is open nothing else can be done: pick the destination's
    /// planet, or close the map when there is nothing to pick (it is the planet
    /// the party is at, it is not on the map, or it is not open to the party).
    /// Without this the map's lock is waited on until the run times out.
    pub(super) fn rule_galaxy_map(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        if obs.snapshot.control.context != PlayContext::GalaxyMap {
            return None;
        }
        let answer = obs.query_results.iter().find_map(|r| match r {
            QueryResult::GalaxyMap(view) => Some(view),
            _ => None,
        });
        let Some(view) = answer else {
            return Some(Decision {
                queries: vec![Query::GalaxyMap],
                reasons: vec![DecisionReason {
                    code: "query_galaxy_map".to_string(),
                    explanation: "the galaxy map is open".to_string(),
                }],
                ..Decision::default()
            });
        };
        self.galaxy_answered = true;
        let pick = view
            .as_ref()
            .and_then(|v| planet_to_pick(v, &self.destination_module, self.goal_fly()));
        let (code, explanation, command) = match pick {
            Some(planet) => (
                "choose_planet",
                format!("the destination's planet is row {planet}"),
                CoreCommand::ChoosePlanet { planet },
            ),
            None => (
                "cancel_galaxy_map",
                "no planet to pick for the destination".to_string(),
                CoreCommand::CancelGalaxyMap,
            ),
        };
        Some(Decision {
            commands: vec![command],
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation,
            }],
            goal: Some(GoalInfo {
                kind: "travel".to_string(),
                target_node: None,
                entity_id: None,
                summary: code.to_string(),
            }),
            ..Decision::default()
        })
    }

    /// Priority 7z: on a ship with a console, and with the destination off
    /// this module, the map comes first: the exit goes wherever the last pick
    /// says.
    pub(super) fn rule_use_console(&mut self, f: &Frame<'_>) -> Option<Decision> {
        if self.galaxy_answered
            || self.galaxy_consoles.is_empty()
            || self.console_tries >= MAX_CONSOLE_TRIES
        {
            return None;
        }
        let obs = f.obs;
        let console = self
            .galaxy_consoles
            .iter()
            .flat_map(|n| self.binder.resolve_node(obs.graph, *n, obs.module))
            .min()?;
        let goal = GoalInfo {
            kind: "travel".to_string(),
            target_node: None,
            entity_id: Some(console),
            summary: "use the galaxy map console".to_string(),
        };
        if f.interacting_with(console) {
            return Some(Decision {
                goal: Some(goal),
                reasons: vec![DecisionReason {
                    code: "console_approach_committed".to_string(),
                    explanation: format!("walking to console {console:?}"),
                }],
                ..Decision::default()
            });
        }
        self.console_tries += 1;
        self.console_cuts.0 = Some(console);
        self.active_intent = Some(ActiveIntent {
            target: console,
            command_name: "interact".to_string(),
            ticks: 0,
        });
        Some(Decision {
            commands: vec![CoreCommand::Interact {
                actor: f.leader,
                target: console,
                queue: QueueMode::Replace,
            }],
            goal: Some(goal),
            reasons: vec![DecisionReason {
                code: "use_console".to_string(),
                explanation: format!("console {console:?} opens the galaxy map"),
            }],
            ..Decision::default()
        })
    }

    /// Priority 7z2: the map has been answered, so the way on from this ship
    /// is the trigger the plot graph puts nearest the destination (it runs the
    /// party screen and the exit script). A trigger is not something to click,
    /// so it is walked onto.
    pub(super) fn rule_leave_ship(&mut self, f: &Frame<'_>) -> Option<Decision> {
        if !self.galaxy_answered
            || self.galaxy_consoles.is_empty()
            || self.leave_orders >= MAX_LEAVE_ORDERS
        {
            return None;
        }
        let obs = f.obs;
        let now = obs.snapshot.tick.0;
        if self
            .last_leave_order
            .is_some_and(|t| now < t + LEAVE_ORDER_TICKS)
        {
            return Some(Decision {
                reasons: vec![DecisionReason {
                    code: "leave_ship_committed".to_string(),
                    explanation: "walking to the way off".to_string(),
                }],
                goal: Some(GoalInfo {
                    kind: "travel".to_string(),
                    target_node: None,
                    entity_id: None,
                    summary: "walking to the way off".to_string(),
                }),
                ..Decision::default()
            });
        }
        let (_, way_off) = self
            .module_nodes
            .iter()
            .filter(|n| obs.graph.name(**n).contains("/trigger"))
            .filter_map(|n| {
                let dist = self.destination_distances.get(n).copied()?;
                let ent = self
                    .binder
                    .resolve_node(obs.graph, *n, obs.module)
                    .into_iter()
                    .min()?;
                Some((dist, ent))
            })
            .min()?;
        let poly = obs.module.polygons.iter().find(|p| p.entity == way_off)?;
        let target = trigger_stand_point(&poly.points, &obs.module.walkmesh)?;
        self.leave_orders += 1;
        self.last_leave_order = Some(now);
        Some(Decision {
            commands: vec![CoreCommand::MoveIntent {
                entity: f.leader,
                target,
            }],
            reasons: vec![DecisionReason {
                code: "leave_ship".to_string(),
                explanation: format!("walking onto trigger {way_off:?}, the way off"),
            }],
            goal: Some(GoalInfo {
                kind: "travel".to_string(),
                target_node: None,
                entity_id: Some(way_off),
                summary: "walking onto the way off".to_string(),
            }),
            ..Decision::default()
        })
    }
}
