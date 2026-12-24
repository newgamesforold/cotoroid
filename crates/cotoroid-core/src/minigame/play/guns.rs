// SPDX-License-Identifier: GPL-3.0-or-later

//! Gun banks, bullets and enemy fire of the real minigames (ADR-0049
//! decision 6 and 7). Integer state; the eligibility and aiming of an enemy
//! and the bullet's start are provisional.

use cotoroid_protocol::{CoreEvent, MinigameKind, ScriptHook};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;

use super::compile::CompiledBank;
use super::fixed::{
    Q30_ONE, direction_from_degrees_micro, div_round_half_even, rotate_by_aim, rotate_q30,
};
use super::session::{MINIGAME_STREAM, PlaySession};
use crate::angle::atan2_turn32;
use crate::minigame::FollowerRole;
use crate::world::World;

/// Micro-degrees in a full turn.
const FULL_TURN_MICRO_DEG: i128 = 360_000_000;

fn normalise(v: [i128; 3]) -> Option<[i32; 3]> {
    let sq: i128 = v.iter().map(|c| c * c).sum();
    let len = if sq <= 0 { 0 } else { sq.isqrt() };
    if len == 0 {
        return None;
    }
    let mut out = [0i32; 3];
    for k in 0..3 {
        let q = div_round_half_even(v[k] * i128::from(Q30_ONE), len);
        out[k] = i32::try_from(q.clamp(i128::from(i32::MIN), i128::from(i32::MAX))).unwrap_or(0);
    }
    Some(out)
}

fn cross(a: [i128; 3], b: [i128; 3]) -> [i128; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// A signed angle in micro-degrees between two angles in turns of `2^-32`.
fn diff_micro_deg(a: u32, b: u32) -> i128 {
    let d = i64::from(a.wrapping_sub(b).cast_signed());
    div_round_half_even(i128::from(d) * FULL_TURN_MICRO_DEG, 1 << 32)
}

impl PlaySession {
    /// Whether a bank is due now; when it is, its timer moves on.
    pub fn bank_due(&mut self, shooter: usize, bank: usize) -> bool {
        let now = self.clock_ticks;
        let interval = u64::from(self.compiled.followers[shooter].banks[bank].interval_ticks);
        let next = &mut self.next_shot[shooter][bank];
        if now >= *next {
            *next = now + interval;
            true
        } else {
            false
        }
    }

    /// Whether the craft is inside the bank's sensing radius and cone about
    /// the enemy's forward.
    #[must_use]
    pub fn enemy_sees_craft(&self, shooter: usize, bank: &CompiledBank) -> bool {
        let e = &self.followers[shooter];
        let c = &self.followers[0];
        let to = [
            i128::from(c.position[0]) - i128::from(e.position[0]),
            i128::from(c.position[1]) - i128::from(e.position[1]),
            i128::from(c.position[2]) - i128::from(e.position[2]),
        ];
        let dist = Self::distance_mm(e.position, c.position);
        if dist > bank.sensing_mm {
            return false;
        }
        let forward = rotate_q30(e.rotation, [0, 1_000_000, 0]);
        let yaw = |v: [i128; 3]| {
            atan2_turn32(
                i64::try_from(v[1]).unwrap_or(0),
                i64::try_from(v[0]).unwrap_or(0),
            )
        };
        let pitch = |v: [i128; 3]| {
            let flat = (v[0] * v[0] + v[1] * v[1]).isqrt();
            atan2_turn32(
                i64::try_from(v[2]).unwrap_or(0),
                i64::try_from(flat).unwrap_or(0),
            )
        };
        let f = [
            i128::from(forward[0]),
            i128::from(forward[1]),
            i128::from(forward[2]),
        ];
        // A spread of 0 is no limit.
        if bank.horiz_spread_micro_deg > 0 {
            let d = match (yaw(f), yaw(to)) {
                (Some(a), Some(b)) => diff_micro_deg(b, a).abs(),
                _ => 0,
            };
            if d * 2 > i128::from(bank.horiz_spread_micro_deg) {
                return false;
            }
        }
        if bank.vert_spread_micro_deg > 0 {
            let d = match (pitch(f), pitch(to)) {
                (Some(a), Some(b)) => diff_micro_deg(b, a).abs(),
                _ => 0,
            };
            if d * 2 > i128::from(bank.vert_spread_micro_deg) {
                return false;
            }
        }
        true
    }
}

impl World {
    /// One draw of `1..=sides` from the minigame stream at the counter.
    fn minigame_roll(&mut self, sides: u32) -> u32 {
        let draws = self.minigame.play.as_ref().map_or(0, |p| p.draws);
        let mut rng = ChaCha8Rng::from_seed(self.combat.dice.seed());
        rng.set_stream(MINIGAME_STREAM);
        rng.set_word_pos(u128::from(draws) * 16);
        if let Some(p) = self.minigame.play.as_mut() {
            p.draws = draws.saturating_add(1);
        }
        use cotoroid_rules::Dice;
        cotoroid_rules::SeededDice::from_generator(rng)
            .roll_die(sides)
            .unwrap_or(1)
    }

    fn push_shot(&mut self, shooter: usize, bank: usize, direction: [i32; 3]) {
        let tick = self.tick;
        let Some(p) = self.minigame.play.as_mut() else {
            return;
        };
        match p.spawn_bullet(shooter, bank, direction) {
            Some(id) => {
                self.out.push(CoreEvent::MinigameShot {
                    tick,
                    bullet: id,
                    shooter: u16::try_from(shooter).unwrap_or(u16::MAX),
                    bank: u8::try_from(bank).unwrap_or(u8::MAX),
                });
            }
            None => {
                *self
                    .minigame
                    .stats
                    .routine_calls
                    .entry("bullet_refused".to_owned())
                    .or_insert(0) += 1;
            }
        }
    }

    /// Step 4: the player's banks that are due fire, all on this one input.
    /// In a turret game a shot flies along its gun's own
    /// fixed line (the bullet hook's forward, turned by the gun hook's static
    /// rotation and then by the aim with the whole cockpit), never toward the
    /// aim itself (no convergence at fire time); a bank with no such
    /// line, and any other game, fires along the aim or ahead.
    pub(crate) fn play_player_fire(&mut self) {
        let Some(p) = self.minigame.play.as_mut() else {
            return;
        };
        let turret = p.kind() == MinigameKind::Turret;
        let (yaw, pitch) = (p.craft.offset[2], p.craft.offset[0]);
        let aim = if turret {
            direction_from_degrees_micro(yaw, pitch)
        } else {
            [0, Q30_ONE, 0]
        };
        let banks = p.compiled.followers[0].banks.len();
        let mut due = Vec::new();
        for b in 0..banks {
            if p.compiled.followers[0].banks[b].damage > 0 && p.bank_due(0, b) {
                let along = p.compiled.followers[0].banks[b]
                    .muzzle_forward_q30
                    .filter(|_| turret)
                    .map_or(aim, |f| {
                        let v = rotate_by_aim(yaw, pitch, f.map(i64::from));
                        v.map(|c| {
                            i32::try_from(c.clamp(i64::from(i32::MIN), i64::from(i32::MAX)))
                                .unwrap_or(0)
                        })
                    });
                due.push((b, along));
            }
        }
        for (b, direction) in due {
            self.push_shot(0, b, direction);
        }
    }

    /// Step 6: enemy banks fire, in follower then bank order.
    pub(crate) fn play_enemy_fire(&mut self) {
        let n = self.minigame.play.as_ref().map_or(0, |p| p.followers.len());
        for i in 1..n {
            let Some(p) = self.minigame.play.as_ref() else {
                return;
            };
            let f = &p.compiled.followers[i];
            if f.role != FollowerRole::Enemy || f.trigger || p.followers[i].dead || !p.craft_alive()
            {
                continue;
            }
            for b in 0..f.banks.len() {
                let Some(p) = self.minigame.play.as_mut() else {
                    return;
                };
                let bank = p.compiled.followers[i].banks[b].clone();
                if bank.damage <= 0 || !p.enemy_sees_craft(i, &bank) || !p.bank_due(i, b) {
                    continue;
                }
                let (from, to) = (p.followers[i].position, p.followers[0].position);
                let d = [
                    i128::from(to[0]) - i128::from(from[0]),
                    i128::from(to[1]) - i128::from(from[1]),
                    i128::from(to[2]) - i128::from(from[2]),
                ];
                let Some(mut dir) = normalise(d) else {
                    continue;
                };
                if bank.inaccuracy_micro_rad > 0 {
                    let dev = |roll: u32| {
                        div_round_half_even(
                            (i128::from(roll) - 1001) * i128::from(bank.inaccuracy_micro_rad),
                            1000,
                        )
                    };
                    let (ra, rb) = (self.minigame_roll(2001), self.minigame_roll(2001));
                    let (da, db) = (dev(ra), dev(rb));
                    let d3 = [i128::from(dir[0]), i128::from(dir[1]), i128::from(dir[2])];
                    let up = if d3[0] == 0 && d3[1] == 0 {
                        [1, 0, 0]
                    } else {
                        [0, 0, 1]
                    };
                    let a = normalise(cross(d3, up)).unwrap_or([Q30_ONE, 0, 0]);
                    let a3 = [i128::from(a[0]), i128::from(a[1]), i128::from(a[2])];
                    let bv = normalise(cross(d3, a3)).unwrap_or([0, 0, Q30_ONE]);
                    let b3 = [i128::from(bv[0]), i128::from(bv[1]), i128::from(bv[2])];
                    let mut v = [0i128; 3];
                    for k in 0..3 {
                        // Small-angle deviation: radians times the perpendicular.
                        v[k] = d3[k] * 1_000_000 + (a3[k] * da + b3[k] * db);
                    }
                    if let Some(nd) = normalise(v) {
                        dir = nd;
                    }
                }
                self.push_shot(i, b, dir);
            }
        }
    }

    /// Step 7: bullets move in id order and hit what they cross; a bullet
    /// whose life ends is removed.
    pub(crate) fn play_bullets(&mut self) {
        let tick = self.tick;
        let Some(p) = self.minigame.play.as_ref() else {
            return;
        };
        let ids: Vec<u32> = p.bullets.iter().map(|b| b.id).collect();
        for id in ids {
            let Some(p) = self.minigame.play.as_mut() else {
                return;
            };
            let Some(at) = p.bullets.iter().position(|b| b.id == id) else {
                continue;
            };
            let b = p.bullets[at].clone();
            let mut next = b.position;
            for (n, v) in next.iter_mut().zip(b.velocity) {
                *n = n.saturating_add(v);
            }
            let mut hit: Option<usize> = None;
            let c = p.compiled.clone();
            match b.target_type {
                1 => {
                    if p.craft_alive()
                        && super::collide::sphere_sphere_swept(
                            b.position,
                            next,
                            0,
                            p.followers[0].prev_position,
                            p.followers[0].position,
                            c.followers[0].radius_mm,
                        )
                    {
                        hit = Some(0);
                    }
                }
                2 => {
                    for (i, f) in c.followers.iter().enumerate().skip(1) {
                        if f.role == FollowerRole::Enemy
                            && !f.trigger
                            && !p.followers[i].dead
                            && super::collide::sphere_sphere_swept(
                                b.position,
                                next,
                                0,
                                p.followers[i].prev_position,
                                p.followers[i].position,
                                f.radius_mm,
                            )
                        {
                            hit = Some(i);
                            break;
                        }
                    }
                }
                _ => {}
            }
            if let Some(target) = hit {
                p.bullets.remove(at);
                let invulnerable = p.invulnerable(target);
                self.out.push(CoreEvent::MinigameBulletEnded {
                    tick,
                    bullet: id,
                    hit: u16::try_from(target).ok(),
                });
                if !invulnerable {
                    self.play_hit(usize::from(b.shooter), target, b.damage);
                }
                continue;
            }
            let p = self.minigame.play.as_mut().map(|p| {
                p.bullets[at].position = next;
                p.bullets[at].ticks_left = p.bullets[at].ticks_left.saturating_sub(1);
                p.bullets[at].ticks_left
            });
            if p == Some(0) {
                if let Some(p) = self.minigame.play.as_mut() {
                    p.bullets.remove(at);
                }
                self.out.push(CoreEvent::MinigameBulletEnded {
                    tick,
                    bullet: id,
                    hit: None,
                });
            }
        }
    }

    /// One hit of `damage` on `target`: the change is noted
    /// (`SWMG_GetLastHPChange`) and the target's `OnDamage` runs while its hit
    /// points are still those from before the hit; `SWMG_OnDamage` inside it
    /// applies the change once. Without the script the change is applied at
    /// once (ADR-0049 decision 7).
    pub(crate) fn play_hit(&mut self, shooter: usize, target: usize, damage: i32) {
        let tick = self.tick;
        let has_script = self.minigame.play.as_ref().is_some_and(|p| {
            p.compiled.followers[target]
                .scripts
                .contains_key("OnDamage")
        });
        let Some(p) = self.minigame.play.as_mut() else {
            return;
        };
        let before = p.followers[target].hp;
        p.last_hp_change = damage.saturating_neg();
        if shooter == 0 {
            p.last_follower_hit = Some(target);
        }
        if has_script {
            p.pending_damage = Some((target, damage.saturating_neg()));
            self.play_script(target, "OnDamage", ScriptHook::Damaged);
        } else {
            p.followers[target].hp = before.saturating_sub(damage);
        }
        let Some(p) = self.minigame.play.as_mut() else {
            return;
        };
        p.pending_damage = None;
        let change = p.followers[target].hp.saturating_sub(before);
        if change != 0 {
            self.out.push(CoreEvent::MinigameDamaged {
                tick,
                follower: u16::try_from(target).unwrap_or(u16::MAX),
                change,
            });
        }
    }
}
