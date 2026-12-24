// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless policies and replay words for the real minigames (ADR-0049
//! decision 8). A policy is a pure function of the snapshot's
//! [`MinigameView`]; the words are the same commands written down, so a run
//! is its seed, the mode word and its commands. Integers only.

use std::collections::BTreeMap;

use cotoroid_protocol::{CoreCommand, MinigameKind, MinigameView};

use super::fixed::{div_round_half_even, wrap_degrees_micro};
use crate::angle::atan2_turn32;

/// The most, in micro-degrees, a policy turns the aim by in one tick.
const AIM_STEP_MICRO_DEG: i64 = 3_000_000;
/// How far across the track a race policy lets a pad be before it steers to
/// it, in millimetres.
const STEER_DEAD_ZONE_MM: i64 = 2_000;

/// The headless policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MinigamePolicy {
    /// Hold fire (the content shifts up as the speed allows); never steer.
    Hold,
    /// Hold fire and steer toward the nearest living follower ahead (the
    /// pads), else back to the middle of the track.
    Seek,
    /// Turn the aim toward the nearest living follower and hold fire while
    /// there is one.
    Aim,
    /// (route-v37) Hold fire and steer to the lane that keeps clear of the
    /// obstacles ahead and takes the most pads, with the lateral speed under
    /// feedback. Needs the obstacles of the scene ([`PolicyMemory::set_obstacles`]).
    Weave,
}

impl MinigamePolicy {
    /// The CLI word.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::Seek => "seek",
            Self::Aim => "aim",
            Self::Weave => "weave",
        }
    }

    /// The policy for a CLI word.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "hold" => Some(Self::Hold),
            "seek" => Some(Self::Seek),
            "aim" => Some(Self::Aim),
            "weave" => Some(Self::Weave),
            _ => None,
        }
    }
}

/// What a policy remembers between ticks: the last input it sent, and for
/// `weave` the obstacles' boxes, the last lateral place and the lane chosen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PolicyMemory {
    last: Option<(i16, bool)>,
    /// `[x_min, x_max, y_min, y_max]`, layout millimetres.
    obstacles: Vec<[i64; 4]>,
    last_x: Option<i64>,
    lane: Option<i64>,
    /// For `aim`: the player's bullets seen once (id -> first place, the aim
    /// then), waiting for a second sight to give their direction.
    pending_shots: BTreeMap<u32, ([i64; 3], [i64; 2])>,
    /// For `aim`: how far each gun bank's line lies from the aim, as
    /// `[yaw, pitch]` micro-degrees, by bank. The player's gun lines are fixed
    /// by the craft's model and the policy reads them from its own shots.
    gun_lines: BTreeMap<u8, [i64; 2]>,
}

/// The box an obstacle with no `hit_box` is taken to have about where it
/// stands, millimetres each way.
const WEAVE_BARE_HALF_MM: i64 = 3_000;

impl PolicyMemory {
    /// Keeps the obstacles' boxes of the open scene (ADR-0049 amendment 7)
    /// for `weave`; called once a session opens.
    pub fn set_obstacles(&mut self, scene: &cotoroid_protocol::MinigameSceneView) {
        self.obstacles = scene
            .obstacles
            .iter()
            .map(|o| match o.hit_box {
                Some([lo, hi]) => [
                    lo.x_mm.min(hi.x_mm),
                    lo.x_mm.max(hi.x_mm),
                    lo.y_mm.min(hi.y_mm),
                    lo.y_mm.max(hi.y_mm),
                ],
                None => [
                    o.position.x_mm - WEAVE_BARE_HALF_MM,
                    o.position.x_mm + WEAVE_BARE_HALF_MM,
                    o.position.y_mm - WEAVE_BARE_HALF_MM,
                    o.position.y_mm + WEAVE_BARE_HALF_MM,
                ],
            })
            .collect();
    }

    /// Whether the obstacles of a scene are kept.
    #[must_use]
    pub fn has_obstacles(&self) -> bool {
        !self.obstacles.is_empty()
    }
}

/// How far (millimetres across) the craft's centre keeps from an obstacle's
/// box: its sphere and a margin.
const WEAVE_OBSTACLE_CLEAR_MM: i64 = 4_500;
/// How near across a pad counts as taken.
const WEAVE_PAD_REACH_MM: i64 = 4_000;
/// The lanes tried, millimetres apart.
const WEAVE_LANE_STEP_MM: i64 = 2_000;
/// The lanes stay this far inside the tunnel's edge.
const WEAVE_EDGE_MM: i64 = 2_000;
/// How far ahead the lanes are scored, in milliseconds of travel.
const WEAVE_HORIZON_MS: i64 = 2_500;
/// The lateral speed a lane change is reckoned at, mm/s.
const WEAVE_LATERAL_MM_S: i64 = 40_000;
/// Ticks a second (the session steps at 60 Hz).
const WEAVE_TICKS_PER_SECOND: i64 = 60;

/// The lateral place (absolute layout `x`, mm) the craft is at `t_ms` from
/// now on its way from `x` to `lane`: a straight move at `lat` mm/s after
/// 150 ms.
fn weave_at(x: i64, lane: i64, t_ms: i64, lat: i64) -> i64 {
    let dx = lane - x;
    let t_arrive = 150 + dx.abs() * 1000 / lat.max(1);
    if t_ms >= t_arrive {
        lane
    } else {
        x + dx * t_ms / t_arrive.max(1)
    }
}

/// The `weave` steering: every lane across the tunnel is scored by the
/// obstacle boxes its path would cross (heavily, nearer first) and the pads
/// it would take within the look-ahead, less a small cost for moving; the
/// craft is then steered toward the best lane with its lateral speed under
/// feedback (the content's lateral law `w' = L u - (L / M) w`, `M` taken as
/// 100 m/s).
fn weave(view: &MinigameView, memory: &mut PolicyMemory) -> i16 {
    let (clear, reach, lat) = (
        WEAVE_OBSTACLE_CLEAR_MM,
        WEAVE_PAD_REACH_MM,
        WEAVE_LATERAL_MM_S,
    );
    let c = &view.craft;
    let x = c.position.x_mm;
    let y = c.position.y_mm;
    let centre = x - c.offset_micro[0] / 1000;
    let w = memory
        .last_x
        .map_or(0, |px| (x - px) * WEAVE_TICKS_PER_SECOND);
    memory.last_x = Some(x);
    let v = c.speed_milli.max(1);
    let horizon = (v * WEAVE_HORIZON_MS / 1000).max(30_000);
    let mut best: Option<(i64, i64)> = None;
    let mut lane = centre - 20_000 + WEAVE_EDGE_MM;
    while lane <= centre + 20_000 - WEAVE_EDGE_MM {
        let mut score = -(lane - x).abs() / 400;
        if memory.lane == Some(lane) {
            score += 20;
        }
        for b in &memory.obstacles {
            let (front, back) = (b[2] - clear - y, b[3] + clear - y);
            if back <= 0 || front > horizon {
                continue;
            }
            // Where the craft is across while it is level with the box.
            let a = weave_at(x, lane, front.max(0) * 1000 / v, lat);
            let z = weave_at(x, lane, back * 1000 / v, lat);
            let (lo, hi) = (a.min(z), a.max(z));
            if hi > b[0] - clear && lo < b[1] + clear {
                let near = front.max(0);
                score -= 10_000 + (horizon - near.min(horizon)) * 10_000 / horizon;
            }
        }
        for f in &view.followers {
            let dy = f.position.y_mm - y;
            if dy <= 0 || dy > horizon {
                continue;
            }
            let at = weave_at(x, lane, dy * 1000 / v, lat);
            if (at - f.position.x_mm).abs() < reach {
                score += 300 + (horizon - dy) * 200 / horizon;
            }
        }
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, lane));
        }
        lane += WEAVE_LANE_STEP_MM;
    }
    let target = best.map_or(centre, |(_, l)| l);
    memory.lane = Some(target);
    // Wanted lateral speed: 8 per second of the gap, at most 60 m/s.
    let w_want = ((target - x) * 8).clamp(-60_000, 60_000);
    let l = v.min(300_000);
    let u = w_want * 1000 / 100_000 + (w_want - w) * 10_000 / l.max(1);
    let u = (u.clamp(-1000, 1000) / 125) * 125;
    i16::try_from(u).unwrap_or(0)
}

fn nearest(view: &MinigameView, ahead_only: bool) -> Option<(i64, i64, i64)> {
    let c = view.craft.position;
    view.followers
        .iter()
        .map(|f| {
            (
                f.position.x_mm - c.x_mm,
                f.position.y_mm - c.y_mm,
                f.position.z_mm - c.z_mm,
            )
        })
        .filter(|d| !ahead_only || d.1 > 0)
        .min_by_key(|d| {
            let (x, y, z) = (i128::from(d.0), i128::from(d.1), i128::from(d.2));
            x * x + y * y + z * z
        })
}

/// Turns an angle of `2^-32` turns into signed micro-degrees.
fn turn32_to_micro_deg(t: u32) -> i64 {
    let signed = i64::from(t.cast_signed());
    i64::try_from(div_round_half_even(
        i128::from(signed) * 360_000_000,
        1 << 32,
    ))
    .unwrap_or(0)
}

/// The yaw and pitch of a direction, micro-degrees (yaw 0 looks along +y and
/// a positive yaw turns toward -x).
fn yaw_pitch(dx: i64, dy: i64, dz: i64) -> (i64, i64) {
    let flat =
        i64::try_from((i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy)).isqrt())
            .unwrap_or(0);
    (
        atan2_turn32(dx.saturating_neg(), dy).map_or(0, turn32_to_micro_deg),
        atan2_turn32(dz, flat).map_or(0, turn32_to_micro_deg),
    )
}

impl PolicyMemory {
    /// Learns the gun lines from the player's bullets in `view`: a bullet
    /// seen on two ticks with the aim unchanged between them flies along its
    /// gun's line, and the line's angles less the aim's are that bank's
    /// offset (a gun line does not follow the aim).
    fn learn_gun_lines(&mut self, view: &MinigameView) {
        let aim = [view.craft.offset_micro[2], view.craft.offset_micro[0]];
        let live: Vec<u32> = view.bullets.iter().map(|b| b.id).collect();
        self.pending_shots.retain(|id, _| live.contains(id));
        for b in view.bullets.iter().filter(|b| b.shooter == 0) {
            let at = [b.position.x_mm, b.position.y_mm, b.position.z_mm];
            let Some((first, was)) = self.pending_shots.get(&b.id).copied() else {
                self.pending_shots.insert(b.id, (at, aim));
                continue;
            };
            if first == at || was != aim {
                continue;
            }
            let (yaw, pitch) = yaw_pitch(at[0] - first[0], at[1] - first[1], at[2] - first[2]);
            self.gun_lines.insert(
                b.bank,
                [
                    wrap_degrees_micro(yaw - aim[0]),
                    wrap_degrees_micro(pitch - aim[1]),
                ],
            );
            // Seen enough: parked where it cannot match again.
            self.pending_shots.insert(b.id, (at, [i64::MAX; 2]));
        }
    }

    /// The mean offset of the player's gun lines from the aim, `[yaw, pitch]`
    /// micro-degrees; none known is no offset.
    fn gun_line_offset(&self) -> [i64; 2] {
        let n = i64::try_from(self.gun_lines.len()).unwrap_or(0);
        if n == 0 {
            return [0, 0];
        }
        let sum = self
            .gun_lines
            .values()
            .fold([0i64; 2], |a, l| [a[0] + l[0], a[1] + l[1]]);
        [sum[0] / n, sum[1] / n]
    }
}

fn across(dx: i64) -> i16 {
    if dx > STEER_DEAD_ZONE_MM {
        1000
    } else if dx < -STEER_DEAD_ZONE_MM {
        -1000
    } else {
        0
    }
}

/// The commands the policy sends for the next tick, given the view after the
/// last one. `MinigameInput` is sent on change only, `MinigameAim` while the
/// aim has somewhere to go.
#[must_use]
pub fn decide(
    policy: MinigamePolicy,
    view: &MinigameView,
    memory: &mut PolicyMemory,
) -> Vec<CoreCommand> {
    let mut out = Vec::new();
    let mut steer: i16 = 0;
    let mut fire = true;
    let mut aim = None;
    match policy {
        MinigamePolicy::Hold => {}
        MinigamePolicy::Seek => {
            steer = match nearest(view, true) {
                Some((dx, _, _)) => across(dx),
                None => across(-view.craft.offset_micro[0] / 1000),
            };
        }
        MinigamePolicy::Weave => {
            steer = weave(view, memory);
        }
        MinigamePolicy::Aim => {
            if view.kind == MinigameKind::Turret
                && let Some((dx, dy, dz)) = nearest(view, false)
            {
                // Yaw 0 looks along +y and a positive yaw turns toward -x. The
                // guns fire along fixed lines off the aim,
                // so the aim is turned until the lines, not the aim, meet the
                // fighter.
                memory.learn_gun_lines(view);
                let (yaw, pitch) = yaw_pitch(dx, dy, dz);
                let [yaw_off, pitch_off] = memory.gun_line_offset();
                let (yaw, pitch) = (yaw - yaw_off, pitch - pitch_off);
                let step = |want: i64, have: i64| {
                    wrap_degrees_micro(want - have).clamp(-AIM_STEP_MICRO_DEG, AIM_STEP_MICRO_DEG)
                };
                let dyaw = step(yaw, view.craft.offset_micro[2]);
                let dpitch = step(pitch, view.craft.offset_micro[0]);
                aim = Some((dpitch / 1000, dyaw / 1000));
            } else {
                fire = false;
            }
        }
    }
    let now = (steer, fire);
    if memory.last != Some(now) {
        memory.last = Some(now);
        out.push(CoreCommand::MinigameInput {
            steer,
            fire,
            jump: false,
        });
    }
    if let Some((x, z)) = aim
        && (x != 0 || z != 0)
    {
        out.push(CoreCommand::MinigameAim {
            x_mdeg: i32::try_from(x).unwrap_or(0),
            z_mdeg: i32::try_from(z).unwrap_or(0),
        });
    }
    out
}

/// Input and aim words: `TICK:STEER:FIRE[:JUMP]` and `TICK:X:Z`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MinigameWords {
    inputs: BTreeMap<u64, Vec<(i16, bool, bool)>>,
    aims: BTreeMap<u64, Vec<(i32, i32)>>,
}

impl MinigameWords {
    /// Adds an input word `TICK:STEER:FIRE` or `TICK:STEER:FIRE:JUMP` (fire
    /// and jump are `0`, `1`, `true` or `false`).
    ///
    /// # Errors
    ///
    /// A word that does not have that form.
    pub fn add_input(&mut self, word: &str) -> Result<(), String> {
        let parts: Vec<&str> = word.split(':').collect();
        let (tick, steer, fire, jump) = match parts.as_slice() {
            [tick, steer, fire] => (tick, steer, fire, &"0"),
            [tick, steer, fire, jump] => (tick, steer, fire, jump),
            _ => return Err(format!("`{word}` is not TICK:STEER:FIRE[:JUMP]")),
        };
        let tick: u64 = tick
            .trim()
            .parse()
            .map_err(|_| format!("bad tick in `{word}`"))?;
        let steer: i16 = steer
            .trim()
            .parse()
            .map_err(|_| format!("bad steer in `{word}`"))?;
        let held = |text: &str, what: &str| match text.trim().to_ascii_lowercase().as_str() {
            "1" | "true" => Ok(true),
            "0" | "false" => Ok(false),
            _ => Err(format!("bad {what} in `{word}`")),
        };
        let (fire, jump) = (held(fire, "fire")?, held(jump, "jump")?);
        self.inputs
            .entry(tick)
            .or_default()
            .push((steer, fire, jump));
        Ok(())
    }

    /// Adds an aim word `TICK:X:Z`, deltas in thousandths of a degree.
    ///
    /// # Errors
    ///
    /// A word that does not have that form.
    pub fn add_aim(&mut self, word: &str) -> Result<(), String> {
        let parts: Vec<&str> = word.split(':').collect();
        let [tick, x, z] = parts.as_slice() else {
            return Err(format!("`{word}` is not TICK:X:Z"));
        };
        let tick: u64 = tick
            .trim()
            .parse()
            .map_err(|_| format!("bad tick in `{word}`"))?;
        let x: i32 = x.trim().parse().map_err(|_| format!("bad x in `{word}`"))?;
        let z: i32 = z.trim().parse().map_err(|_| format!("bad z in `{word}`"))?;
        self.aims.entry(tick).or_default().push((x, z));
        Ok(())
    }

    /// Whether there is no word.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty() && self.aims.is_empty()
    }

    /// The commands the words send at `tick`: inputs, then aims.
    #[must_use]
    pub fn commands_at(&self, tick: u64) -> Vec<CoreCommand> {
        let mut out = Vec::new();
        for (steer, fire, jump) in self.inputs.get(&tick).into_iter().flatten() {
            out.push(CoreCommand::MinigameInput {
                steer: *steer,
                fire: *fire,
                jump: *jump,
            });
        }
        for (x, z) in self.aims.get(&tick).into_iter().flatten() {
            out.push(CoreCommand::MinigameAim {
                x_mdeg: *x,
                z_mdeg: *z,
            });
        }
        out
    }

    /// The words for commands sent at ticks, as a policy run records them.
    #[must_use]
    pub fn from_commands<'a>(commands: impl IntoIterator<Item = (u64, &'a CoreCommand)>) -> Self {
        let mut w = Self::default();
        for (tick, c) in commands {
            match c {
                CoreCommand::MinigameInput { steer, fire, jump } => {
                    w.inputs
                        .entry(tick)
                        .or_default()
                        .push((*steer, *fire, *jump));
                }
                CoreCommand::MinigameAim { x_mdeg, z_mdeg } => {
                    w.aims.entry(tick).or_default().push((*x_mdeg, *z_mdeg));
                }
                _ => {}
            }
        }
        w
    }

    /// The words as printed: `--mg-input` words, then `--mg-aim` words.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = Vec::new();
        for (tick, list) in &self.inputs {
            for (steer, fire, jump) in list {
                let jump = if *jump { ":1" } else { "" };
                out.push(format!(
                    "--mg-input {tick}:{steer}:{}{jump}",
                    u8::from(*fire)
                ));
            }
        }
        for (tick, list) in &self.aims {
            for (x, z) in list {
                out.push(format!("--mg-aim {tick}:{x}:{z}"));
            }
        }
        out.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_round_trip_and_reject_bad_forms() {
        let mut w = MinigameWords::default();
        w.add_input("5:-1000:1").unwrap();
        w.add_input("9:0:false").unwrap();
        w.add_input("9:0:0:1").unwrap();
        w.add_aim("7:-250:900").unwrap();
        assert!(w.add_input("x").is_err());
        assert!(w.add_aim("1:2").is_err());
        assert!(w.add_input("1:99999:1").is_err());
        assert!(w.add_input("1:0:1:x").is_err());
        assert_eq!(w.commands_at(5).len(), 1);
        assert_eq!(w.commands_at(6).len(), 0);
        let sent: Vec<(u64, CoreCommand)> = [5u64, 7, 9]
            .into_iter()
            .flat_map(|t| w.commands_at(t).into_iter().map(move |c| (t, c)))
            .collect();
        let back = MinigameWords::from_commands(sent.iter().map(|(t, c)| (*t, c)));
        assert_eq!(back, w);
        assert_eq!(
            w.render(),
            "--mg-input 5:-1000:1 --mg-input 9:0:0 --mg-input 9:0:0:1 --mg-aim 7:-250:900"
        );
    }

    #[test]
    fn policy_words() {
        assert_eq!(
            MinigamePolicy::from_word("Seek"),
            Some(MinigamePolicy::Seek)
        );
        assert_eq!(MinigamePolicy::from_word("x"), None);
        assert_eq!(MinigamePolicy::Aim.word(), "aim");
    }

    fn race_view(x_mm: i64, pads: &[(i64, i64)]) -> MinigameView {
        use cotoroid_protocol::{CraftView, FollowerView, Position};
        let still = [0, 0, 0, 1 << 30];
        MinigameView {
            kind: MinigameKind::Race,
            clock_ticks: 400,
            craft: CraftView {
                position: Position::new(x_mm, 100_000, 2_000),
                offset_micro: [(x_mm - 100_000) * 1000, 0, 0],
                speed_milli: 100_000,
                target_speed_milli: 190_000,
                raises: 3,
                hit_points: 10,
                max_hit_points: 10,
                invulnerable: false,
                rotation_q30: still,
            },
            followers: pads
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| FollowerView {
                    index: u16::try_from(i + 1).unwrap_or(0),
                    position: Position::new(x, y, 0),
                    rotation_q30: still,
                    hit_points: 1,
                })
                .collect(),
            gone: Vec::new(),
            bullets: Vec::new(),
            speed_blur_milli: None,
            clip_mm: (100, 1_000_000),
        }
    }

    fn weave_steer(view: &MinigameView, obstacles: &[(i64, i64)]) -> i16 {
        let mut memory = PolicyMemory {
            obstacles: obstacles
                .iter()
                .map(|&(ox, oy)| [ox - 3_000, ox + 3_000, oy - 3_000, oy + 3_000])
                .collect(),
            ..PolicyMemory::default()
        };
        weave(view, &mut memory)
    }

    #[test]
    fn weave_steers_round_an_obstacle_ahead_toward_the_pad_side() {
        // An obstacle dead ahead, a pad ahead on the right: right it is.
        let view = race_view(100_000, &[(110_000, 160_000)]);
        assert!(weave_steer(&view, &[(100_000, 140_000)]) > 0);
        // The same with the pad on the left.
        let view = race_view(100_000, &[(90_000, 160_000)]);
        assert!(weave_steer(&view, &[(100_000, 140_000)]) < 0);
        // Nothing ahead: the craft holds its lane.
        let view = race_view(100_000, &[]);
        assert_eq!(weave_steer(&view, &[]), 0);
        assert_eq!(
            MinigamePolicy::from_word("weave"),
            Some(MinigamePolicy::Weave)
        );
    }
}
