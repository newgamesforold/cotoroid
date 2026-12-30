// SPDX-License-Identifier: GPL-3.0-or-later

//! What a power does, asked of its content (ADR-0056 phase 2).
//!
//! The tables do not say what a Force power or a grenade does: its effect is
//! its impact script, and one script may serve several powers and branch on
//! the target (a droid-only power checks the racial type, a mind power the
//! save type). So the party tactician asks the script, as the area preview
//! does (`powers/area.rs`): it runs the impact script on a **copy** of the
//! world, aimed at the target, and reads what changed. The copy is thrown
//! away; no die of the real world is drawn, no counter or event of it moves.
//! (A copy shares the kept modules with the world, `transition.rs`, so it
//! costs the live module's state only.)
//!
//! In the copy:
//!
//! * a saving throw is not rolled (`effects/saves.rs`): the creature, the
//!   save, its type, the creature's bonus and the DC are noted, and it comes
//!   out as the run asks (every save **fails** in the first run, every save
//!   **succeeds** in the second, run only when the first made a save). An
//!   immunity still answers `Immune`, so the script's own immune branch runs;
//! * a Force resistance check is not rolled (`effects/rules.rs`): that the
//!   power asks for one is noted and the power gets through. A spell
//!   immunity still resists;
//! * the scripts' dice answer the middle of their range, alternating the
//!   lower and the upper middle (`script/env.rs`), so damage is close to
//!   its mean;
//! * continuations the script delays by up to [`PROBE_DELAY_TICKS`] run at
//!   once, at most [`PROBE_MAX_DELAYED`] of them, so damage applied after a
//!   short delay counts;
//! * the spheres the script searched are noted (the blast);
//! * a **canonical** aim ([`ProbeAim::canonical`]) first sets the scene so
//!   that the answer depends on the caster and the target only: the target
//!   at its full hit points, the caster [`CANONICAL_OFFSET_MM`] beside it
//!   (inside any blast around either), every other creature far away.
//!
//! What is read after a run, per creature: the hit points it lost or gained,
//! and the longest new state effect that holds it (paralysis, stun, sleep,
//! horror, choke, push: [`crate::effects::EffectKind::held_state`]) or
//! confusion, as ticks. Nothing here names a power, a script or a row.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_protocol::{EntityId, Position, SaveKind, SaveResult, ScriptObject, ScriptSource};
use serde::{Deserialize, Serialize};

use crate::combat::ROUND_TICKS;
use crate::effects::{Effect, EffectKind};
use crate::powers::SpellEvent;
use crate::script::{EventData, Job, LocationValue, Shape};
use crate::world::World;

/// Continuations an impact script delays by at most this many ticks (3 s)
/// run at once in the copy.
pub const PROBE_DELAY_TICKS: u64 = 180;
/// At most this many delayed continuations run in one copy.
pub const PROBE_MAX_DELAYED: usize = 16;
/// In a canonical probe the caster stands this far from the target (0.5 m).
pub const CANONICAL_OFFSET_MM: i64 = 500;
/// In a canonical probe every other creature is moved this far away (10 km).
pub const CANONICAL_AWAY_MM: i64 = 10_000_000;

/// How the saving throws of a run come out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ForcedSave {
    /// Every save fails.
    #[default]
    Fail,
    /// Every save succeeds.
    Succeed,
}

/// One saving throw a script asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveCheck {
    /// Fortitude, Reflex or Will.
    pub save: SaveKind,
    /// `SAVING_THROW_TYPE_*`.
    pub save_type: i32,
    /// The difficulty.
    pub dc: i32,
}

/// A saving throw with the bonus of the creature that makes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveAsked {
    /// The creature's save total against the save type.
    pub bonus: i32,
    /// The difficulty.
    pub dc: i32,
}

impl SaveAsked {
    /// The chance, out of 1000, that the save fails: the d20 faces for which
    /// `d20 + bonus < dc` (no natural rule).
    #[must_use]
    pub fn fail_permille(self) -> i64 {
        (i64::from(self.dc) - i64::from(self.bonus) - 1).clamp(0, 20) * 50
    }
}

/// The transient record of a probe run (on the copy's power state).
#[derive(Debug, Clone, Default)]
pub struct ProbeRun {
    forced: ForcedSave,
    /// The first save each creature was asked for, with its bonus.
    saves: BTreeMap<EntityId, (SaveCheck, i32)>,
    /// The creatures whose Force resistance was checked.
    resisted: BTreeSet<EntityId>,
}

impl ProbeRun {
    /// Notes a save and answers it as the run asks.
    pub(crate) fn save(
        &mut self,
        creature: EntityId,
        save: SaveKind,
        save_type: i32,
        bonus: i32,
        dc: i32,
    ) -> SaveResult {
        self.saves.entry(creature).or_insert((
            SaveCheck {
                save,
                save_type,
                dc,
            },
            bonus,
        ));
        match self.forced {
            ForcedSave::Fail => SaveResult::Failed,
            ForcedSave::Succeed => SaveResult::Succeeded,
        }
    }

    /// Notes a Force resistance check.
    pub(crate) fn resist(&mut self, creature: EntityId) {
        self.resisted.insert(creature);
    }
}

/// What one run did to one creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Touched {
    /// Hit points lost (0 when none).
    pub lost: i32,
    /// Hit points gained (0 when none).
    pub gained: i32,
    /// Ticks the longest new holding effect lasts (`u64::MAX` for a
    /// permanent one; 0 when none).
    pub held_ticks: u64,
    /// (Phase 3) What its new lasting effects other than a hold give it (a
    /// buff). Left out while empty, so a profile made before phase 3 reads
    /// as it was written.
    #[serde(default, skip_serializing_if = "Boost::is_empty")]
    pub boost: Boost,
}

impl Touched {
    /// Whether the run harmed the creature: hit points lost or held.
    #[must_use]
    pub const fn harmed(&self) -> bool {
        self.lost > 0 || self.held_ticks > 0
    }
}

/// (ADR-0056 phase 3) What the lasting effects a run added to one creature
/// give it, summed by kind: a buff's profile. Only the kinds the tactician
/// values are kept apart; the rest are noted in `other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Boost {
    /// Attack bonus (`EffectAttackIncrease`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attack: i32,
    /// Defence bonus (`EffectACIncrease`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub defence: i32,
    /// Flat damage added to each hit (`EffectDamageIncrease` with a flat
    /// `DAMAGE_BONUS_*`; a dice bonus is not counted, as the rules do not
    /// roll it).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damage: i32,
    /// Extra attacks each round (`EffectHaste`: one; `EffectModifyAttacks`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attacks: i32,
    /// Hit points regenerated each round (`EffectRegenerate`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub regen: i32,
    /// Temporary hit points (`EffectTemporaryHitpoints`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub temp_hp: i32,
    /// Points taken off each hit (`EffectDamageResistance`,
    /// `EffectDamageReduction`, a Force shield).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub absorb: i32,
    /// The most those absorb in all (0: no limit).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub absorb_limit: i32,
    /// (ADR-0056 decision 17) The `DAMAGE_TYPE_*` bits the absorption applies to
    /// (the union of its effects' bits); 0 for every type (a damage
    /// reduction, or an effect that names none).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub absorb_types: i32,
    /// Per cent of damage removed (`EffectDamageImmunityIncrease`, the
    /// largest).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub immunity: i32,
    /// (ADR-0056 decision 17) The `DAMAGE_TYPE_*` bits the immunity applies to; 0
    /// for every type.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub immunity_types: i32,
    /// Per cent of attacks on it that miss (`EffectConcealment`, the
    /// largest).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub concealment: i32,
    /// Save bonus (noted, not valued).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub saves: i32,
    /// Any other lasting effect (noted, not valued).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub other: bool,
    /// Ticks the longest of them lasts (`u64::MAX` when permanent).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub ticks: u64,
}

/// (ADR-0056 decision 17) Every `DAMAGE_TYPE_*` bit: an absorption or immunity
/// that names no type applies to every type.
pub const ALL_DAMAGE_TYPES: i32 = -1;

const fn every_type_if_none(bits: i32) -> i32 {
    if bits <= 0 { ALL_DAMAGE_TYPES } else { bits }
}

/// (ADR-0056 decision 17) Whether a protection over `types` (0: every type, as a
/// hand-built boost has) applies to damage of `damage_type` bits.
#[must_use]
pub const fn protects_against(types: i32, damage_type: i32) -> bool {
    types == 0 || types == ALL_DAMAGE_TYPES || damage_type <= 0 || types & damage_type != 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero(v: &i32) -> bool {
    *v == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

impl Boost {
    /// Whether it holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether it holds anything the tactician values.
    #[must_use]
    pub const fn valued(&self) -> bool {
        self.attack > 0
            || self.defence > 0
            || self.damage > 0
            || self.attacks > 0
            || self.regen > 0
            || self.temp_hp > 0
            || self.absorb > 0
            || self.immunity > 0
            || self.concealment > 0
    }

    /// Adds what one effect gives (`world` reads the `DAMAGE_BONUS_*`
    /// constants). A holding effect, a heal, damage and a cue add nothing.
    pub fn add(&mut self, world: &World, kind: &EffectKind) {
        match *kind {
            EffectKind::AttackIncrease { amount, .. } => {
                self.attack = self.attack.saturating_add(amount.max(0));
            }
            EffectKind::DefenceIncrease { amount, .. } => {
                self.defence = self.defence.saturating_add(amount.max(0));
            }
            EffectKind::DamageIncrease { bonus, .. } => {
                match crate::derived::flat_damage_bonus(world, bonus) {
                    Some(n) => self.damage = self.damage.saturating_add(n),
                    None => self.other = true,
                }
            }
            EffectKind::Haste => self.attacks = self.attacks.saturating_add(1),
            EffectKind::ModifyAttacks { attacks } => {
                self.attacks = self.attacks.saturating_add(attacks.max(0));
            }
            EffectKind::Regenerate {
                amount,
                interval_ticks,
            } => {
                let per_round = i64::from(amount.max(0)) * i64::try_from(ROUND_TICKS).unwrap_or(0)
                    / i64::from(interval_ticks.max(1));
                self.regen = self
                    .regen
                    .saturating_add(i32::try_from(per_round).unwrap_or(i32::MAX));
            }
            EffectKind::TemporaryHitPoints { remaining, .. } => {
                self.temp_hp = self.temp_hp.saturating_add(remaining.max(0));
            }
            EffectKind::DamageResistance {
                damage_type,
                amount,
                limit,
                absorbed,
            } => {
                self.absorb_types |= every_type_if_none(damage_type);
                self.absorb = self.absorb.saturating_add(amount.max(0));
                if limit > 0 {
                    let left = limit.saturating_sub(absorbed).max(1);
                    self.absorb_limit = self.absorb_limit.saturating_add(left);
                }
            }
            EffectKind::DamageReduction {
                amount,
                limit,
                absorbed,
                ..
            } => {
                self.absorb_types = ALL_DAMAGE_TYPES;
                self.absorb = self.absorb.saturating_add(amount.max(0));
                if limit > 0 {
                    let left = limit.saturating_sub(absorbed).max(1);
                    self.absorb_limit = self.absorb_limit.saturating_add(left);
                }
            }
            EffectKind::ForceShield {
                mask,
                remaining,
                permanent,
                ..
            } => {
                self.absorb_types |= every_type_if_none(mask);
                self.absorb = self.absorb.saturating_add(remaining.max(0));
                if !permanent {
                    self.absorb_limit = self.absorb_limit.saturating_add(remaining.max(0));
                }
            }
            EffectKind::DamageImmunityIncrease {
                damage_type,
                percent,
            } => {
                self.immunity_types |= every_type_if_none(damage_type);
                self.immunity = self.immunity.max(percent.clamp(0, 100));
            }
            EffectKind::Concealment { percent } => {
                self.concealment = self.concealment.max(percent.clamp(0, 100));
            }
            EffectKind::SaveIncrease { amount, .. } => {
                self.saves = self.saves.saturating_add(amount.max(0));
            }
            EffectKind::Heal { .. }
            | EffectKind::Damage { .. }
            | EffectKind::Death
            | EffectKind::Resurrection
            | EffectKind::Visual { .. }
            | EffectKind::Beam { .. }
            | EffectKind::ForceFizzle
            | EffectKind::ForceResisted { .. }
            | EffectKind::HealForcePoints { .. }
            | EffectKind::DamageForcePoints { .. }
            | EffectKind::State(_)
            | EffectKind::ForcePushTargeted { .. }
            | EffectKind::Confused => {}
            _ => self.other = true,
        }
    }

    /// What `self` adds over `had` (a bonus already held at that size or
    /// more adds nothing: like bonuses are taken not to stack).
    #[must_use]
    pub fn over(&self, had: &Self) -> Self {
        let more = |a: i32, b: i32| (a - b.max(0)).max(0);
        Self {
            attack: more(self.attack, had.attack),
            defence: more(self.defence, had.defence),
            damage: more(self.damage, had.damage),
            attacks: more(self.attacks, had.attacks),
            regen: more(self.regen, had.regen),
            temp_hp: more(self.temp_hp, had.temp_hp),
            absorb: more(self.absorb, had.absorb),
            absorb_limit: if had.absorb >= self.absorb {
                0
            } else {
                self.absorb_limit
            },
            absorb_types: self.absorb_types,
            immunity: more(self.immunity, had.immunity),
            immunity_types: self.immunity_types,
            concealment: more(self.concealment, had.concealment),
            saves: more(self.saves, had.saves),
            other: self.other,
            ticks: self.ticks,
        }
    }
}

/// The [`Boost`] of the effects on `id` that `pick` selects, other than
/// holds, with the longest of their remaining durations from `now`.
pub fn boost_of(world: &World, id: EntityId, pick: impl Fn(&Effect) -> bool, now: u64) -> Boost {
    let mut boost = Boost::default();
    for e in world.effects.of(id).iter().filter(|e| pick(e)) {
        if e.is_state() || matches!(e.kind, EffectKind::Confused) {
            continue;
        }
        let before = boost;
        boost.add(world, &e.kind);
        if boost != before {
            let ticks = e.expires.map_or(u64::MAX, |x| x.saturating_sub(now));
            boost.ticks = boost.ticks.max(ticks);
        }
    }
    boost
}

/// The largest sphere a script searched: its radius and whether it was
/// centred on the caster (else on the target or its place).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeArea {
    /// The radius, mm.
    pub radius_mm: i64,
    /// Centred on the caster.
    pub at_caster: bool,
}

/// What a power's impact script does when aimed at a target.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TalentProbe {
    /// Every creature the run with failed saves changed, by id.
    pub failed: BTreeMap<EntityId, Touched>,
    /// The same with succeeded saves; equal to `failed` when no save was
    /// asked.
    pub saved: BTreeMap<EntityId, Touched>,
    /// The saves asked, by creature, with the creature's bonus.
    pub saves: BTreeMap<EntityId, (SaveCheck, i32)>,
    /// The creatures whose Force resistance was checked.
    pub resisted: BTreeSet<EntityId>,
    /// The largest sphere the script searched.
    pub area: Option<ProbeArea>,
}

/// How a probe aims.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeAim {
    /// The creature the power is aimed at.
    pub target: EntityId,
    /// Lower the target to 1 hit point in the copy first (to see whether a
    /// power heals it).
    pub hurt: bool,
    /// Set the scene first (see the module docs): the target at full hit
    /// points (unless `hurt`), the caster beside it, everyone else away.
    pub canonical: bool,
}

/// What a run is aimed at.
#[derive(Debug, Clone, Copy)]
enum RunAim {
    Creature(ProbeAim),
    /// A place on the floor, as a thrown item is.
    Place(Position),
}

impl World {
    /// The living creatures that `caster`'s power `spell` would act on if it
    /// were thrown at `place` now, by id: those its impact script takes hit
    /// points from or holds, and those it asks for a saving throw or a Force
    /// resistance check, whether they pass it or not. Friends and the caster
    /// count like anyone else. It comes down where a throw does
    /// ([`Self::throw_point`]). Empty where nothing can be thrown, and when
    /// the power has no impact script.
    /// Changes nothing; costs one copy of the world (ADR-0047 amendment 9).
    #[must_use]
    pub fn struck_at(&self, caster: EntityId, spell: i32, place: Position) -> BTreeSet<EntityId> {
        let run = self.throw_point(place).and_then(|place| {
            self.probe_run(caster, spell, RunAim::Place(place), ForcedSave::Fail)
        });
        let Some((touched, run, _)) = run else {
            return BTreeSet::new();
        };
        let harmed = touched.iter().filter(|(_, t)| t.harmed()).map(|(id, _)| id);
        harmed
            .chain(run.saves.keys())
            .chain(&run.resisted)
            .copied()
            .filter(|id| !self.is_dead(*id))
            .collect()
    }

    /// Runs `caster`'s power `spell` on a copy of the world aimed at
    /// `aim.target` (see the module docs). `None` when the power has no
    /// impact script, the script is not loaded or the caster or target is
    /// missing. Changes nothing. Each run is one copy of the world: one, or
    /// two when the script asked for a save (the second element).
    #[must_use]
    pub fn probe_talent_runs(
        &self,
        caster: EntityId,
        spell: i32,
        aim: ProbeAim,
    ) -> (Option<TalentProbe>, u32) {
        let Some((failed, run, area)) =
            self.probe_run(caster, spell, RunAim::Creature(aim), ForcedSave::Fail)
        else {
            return (None, 1);
        };
        let (saved, runs) = if run.saves.is_empty() {
            (failed.clone(), 1)
        } else {
            match self.probe_run(caster, spell, RunAim::Creature(aim), ForcedSave::Succeed) {
                Some((saved, _, _)) => (saved, 2),
                None => return (None, 2),
            }
        };
        let probe = TalentProbe {
            failed,
            saved,
            saves: run.saves,
            resisted: run.resisted,
            area,
        };
        (Some(probe), runs)
    }

    /// [`Self::probe_talent_runs`] without the count.
    #[must_use]
    pub fn probe_talent(&self, caster: EntityId, spell: i32, aim: ProbeAim) -> Option<TalentProbe> {
        self.probe_talent_runs(caster, spell, aim).0
    }

    /// One run on a copy: what changed, what was asked, the blast.
    fn probe_run(
        &self,
        caster: EntityId,
        spell: i32,
        aim: RunAim,
        forced: ForcedSave,
    ) -> Option<(BTreeMap<EntityId, Touched>, ProbeRun, Option<ProbeArea>)> {
        self.entities.get(&caster)?;
        let (target, at): (Option<EntityId>, Position) = match aim {
            RunAim::Creature(aim) => {
                let at = self.entities.get(&aim.target)?.position;
                (Some(aim.target), at)
            }
            RunAim::Place(place) => (None, place),
        };
        let row = self.power(spell)?;
        let name = row.impact_script?;
        let program = self.script.as_deref()?.engine.program(&name).cloned()?;
        let mut copy = self.clone();
        copy.powers.probe = Some(ProbeRun {
            forced,
            ..ProbeRun::default()
        });
        copy.env.rng.set_midpoint();
        if let RunAim::Creature(aim) = aim
            && aim.canonical
        {
            let max = copy.max_vitality(aim.target).map(|v| v.0);
            if let (Some(max), Some(sheet)) = (max, copy.sheet_mut(aim.target)) {
                sheet.hit_points = max.max(1);
            }
            for (id, e) in &mut copy.entities {
                if *id == caster {
                    e.position = Position::new(at.x_mm + CANONICAL_OFFSET_MM, at.y_mm, at.z_mm);
                } else if *id != aim.target && e.sheet.is_some() {
                    e.position.x_mm = e.position.x_mm.saturating_add(CANONICAL_AWAY_MM);
                }
            }
        }
        if let RunAim::Creature(aim) = aim
            && aim.hurt
            && let Some(sheet) = copy.sheet_mut(aim.target)
        {
            sheet.hit_points = sheet.hit_points.min(1);
        }
        let caster_at = copy.entities.get(&caster)?.position;
        let location = LocationValue {
            x_mm: at.x_mm,
            y_mm: at.y_mm,
            z_mm: at.z_mm,
            facing: 0,
        };
        // (ADR-0056 amendment 3) What a cast notes before its script runs:
        // KotOR II's medpacs heal `GetSpellTarget(OBJECT_SELF)`.
        let record = copy.caster_record_mut(caster);
        record.last_power = Some(spell);
        record.last_target = target;
        record.last_location = target.is_none().then_some(location);
        copy.begin_blast_record();
        let points = |w: &World| -> BTreeMap<EntityId, i32> {
            w.entities
                .iter()
                .filter_map(|(id, e)| e.sheet.as_ref().map(|s| (*id, s.hit_points)))
                .collect()
        };
        let before = points(&copy);
        let last_effect = copy.effects.next_id;
        let first_job = copy.script.as_deref().map_or(0, |s| s.next_seq);
        let now = copy.now();
        let data = EventData {
            spell: Some(SpellEvent {
                spell,
                caster: Some(caster),
                target,
                location: Some(location),
                harmful: row.hostile,
                impact: true,
            }),
            ..EventData::default()
        };
        let _ = copy.run_program(
            &program,
            None,
            ScriptObject::Entity(caster),
            ScriptSource::Spell(spell),
            data,
        );
        let area = copy
            .powers
            .blast
            .shapes
            .iter()
            .filter(|s| s.0 == Shape::Sphere && s.1 > 0)
            .max_by_key(|s| s.1)
            .map(|s| ProbeArea {
                radius_mm: s.1,
                at_caster: s.2 == caster_at,
            });
        for _ in 0..PROBE_MAX_DELAYED {
            let Some(next) = copy.script.as_deref_mut().and_then(|s| {
                let key = s
                    .queue
                    .iter()
                    .find(|((due, seq), job)| {
                        *seq >= first_job
                            && *due <= now.saturating_add(PROBE_DELAY_TICKS)
                            && matches!(job, Job::Continuation { .. })
                    })
                    .map(|(k, _)| *k)?;
                s.queue.remove(&key)
            }) else {
                break;
            };
            if let Job::Continuation {
                caller,
                source,
                continuation,
                entering,
            } = next
            {
                copy.run_continuation(caller, source, &continuation, entering);
            }
        }
        let after = points(&copy);
        let mut out = BTreeMap::new();
        for (id, was) in &before {
            let is = after.get(id).copied().unwrap_or(*was);
            let held_ticks = copy
                .effects
                .of(*id)
                .iter()
                .filter(|e| e.id > last_effect)
                .filter(|e| e.is_state() || matches!(e.kind, EffectKind::Confused))
                .map(|e| e.expires.map_or(u64::MAX, |x| x.saturating_sub(now)))
                .max()
                .unwrap_or(0);
            let touched = Touched {
                lost: (was - is).max(0),
                gained: (is - was).max(0),
                held_ticks,
                boost: boost_of(&copy, *id, |e| e.id > last_effect, now),
            };
            if touched != Touched::default() {
                out.insert(*id, touched);
            }
        }
        let run = copy.powers.probe.take().unwrap_or_default();
        Some((out, run, area))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_fails_on_the_faces_below_the_dc_less_the_bonus() {
        // d20 + 5 >= 15 succeeds on 10..=20: fails on 1..=9, 9 faces.
        assert_eq!(SaveAsked { bonus: 5, dc: 15 }.fail_permille(), 450);
        assert_eq!(SaveAsked { bonus: 30, dc: 15 }.fail_permille(), 0);
        assert_eq!(SaveAsked { bonus: -10, dc: 40 }.fail_permille(), 1000);
        // No natural rule: a bonus of DC - 1 never fails.
        assert_eq!(SaveAsked { bonus: 14, dc: 15 }.fail_permille(), 0);
        assert_eq!(SaveAsked { bonus: 13, dc: 15 }.fail_permille(), 50);
    }

    #[test]
    fn a_probe_run_answers_as_forced_and_keeps_the_first_save() {
        let mut run = ProbeRun::default();
        let e = EntityId::new(7, 0);
        let will = SaveKind::Will;
        assert_eq!(run.save(e, will, 0, 3, 12), SaveResult::Failed);
        assert_eq!(run.save(e, will, 0, 9, 30), SaveResult::Failed);
        assert_eq!(run.saves.get(&e).map(|s| (s.0.dc, s.1)), Some((12, 3)));
        let mut run = ProbeRun {
            forced: ForcedSave::Succeed,
            ..ProbeRun::default()
        };
        assert_eq!(run.save(e, will, 0, 3, 12), SaveResult::Succeeded);
        run.resist(e);
        assert!(run.resisted.contains(&e));
    }
}
