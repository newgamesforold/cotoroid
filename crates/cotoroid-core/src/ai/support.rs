// SPDX-License-Identifier: GPL-3.0-or-later

//! The party tactician, phase 3 (ADR-0056 decision 10): triage, buffs,
//! targeting and joining fights.
//!
//! Everything here runs only for a companion the tactician decides for
//! ([`smart_member`]: Smart, in the party, not the leader, alive, no action
//! the player ordered, free play, no conversation). With Classic nothing
//! here runs.
//!
//! # What a friendly talent does
//!
//! As for hostile talents (phase 2), the content is asked: the talent's
//! impact script runs on a copy of the world aimed at the party member, who
//! is first brought down to 1 hit point ([`ProbeAim::hurt`]). What the run
//! gives that member is its profile ([`TalentProfile`]): the hit points it
//! restores (`fail.gained`) and the lasting effects it adds
//! ([`Boost`]: attack, defence, damage, extra attacks, regeneration,
//! temporary hit points, absorption, damage immunity, concealment, and how
//! long they last). A heal is a talent whose run restores hit points; a buff
//! one whose run adds a [`Boost`] the tactician values. Nothing names a
//! power, an item or a row. A talent that serves its user only does nothing
//! to another member, so it is offered for the user alone.
//!
//! # Triage ([`triage`])
//!
//! The member to heal is the living party member (the leader included)
//! lowest in proportion of its hit points below [`HEAL_THRESHOLD_PERCENT`],
//! ties by id, that no party member is already casting a non-hostile power
//! at (one heal per target at a time: a queued cast is the pending heal).
//! The healer is the best placed of the companions the tactician decides
//! for that can heal it now: one with a Force heal (or a special ability)
//! it can pay for first, else one with a pack (the party's packs are
//! shared, `World::item_talents`); then the most Force points; then the
//! lowest id. Only that companion heals. Its option is the most efficient:
//! of its Force heals the most hit points restored (no more than are
//! missing) per Force point; else of its packs the most restored, then the
//! least wasted. Force heals do not count against the heal reserve (they are
//! what it is kept for).
//!
//! # Buffs ([`best_buff`])
//!
//! Valued in the same units as an attack (thousandths of a hit point), for
//! the part of the buff the member does not hold already at that size
//! ([`Boost::over`]: like bonuses are taken not to stack), per round:
//!
//! * defence, concealment and damage immunity: the damage the foes attacking
//!   the member (else the nearest foe) are expected to deal it, less what
//!   they deal against the raised defence, the share concealment makes miss
//!   and the share immunity removes;
//! * absorption: the points taken off each of their expected hits, no more
//!   than they deal; over the whole buff no more than its limit;
//! * attack, flat damage and extra attacks: the member's own extra expected
//!   damage against what it attacks (else the nearest foe);
//! * regeneration: its hit points a round;
//!
//! times the rounds it lasts, at most [`BUFF_ROUNDS_CAP`] and at most the
//! rounds the fight is expected to last; temporary hit points count once.
//! Saves, immunities, Force resistance, ability, skill and speed bonuses
//! count nothing. A buff is cast when it is worth more than
//! [`margin_over`] the member's best attack or hostile talent, never on a
//! member that already has an effect of the same power or has one queued at
//! it, and not at all when
//! the fight is nearly over: the foes in sight have fewer hit points than
//! [`BUFF_MIN_ROUNDS_LEFT`] rounds of the party's attacks (the member's own
//! expected round times the living members). Force buffs keep the heal
//! reserve.
//!
//! # Targeting ([`choose_target`])
//!
//! The script's target, the leader's attack target (when the member sees it
//! and may attack it) and the nearest other hostiles the member sees, at
//! most [`MAX_ATTACK_CANDIDATES`]. A held foe (paralysis, stun, sleep,
//! horror) is left out unless every candidate is held. Each is scored by
//! the member's expected plain round against it times a weight, per cent:
//! 100, plus [`FOCUS_PERCENT`] for the leader's target, [`FINISH_PERCENT`]
//! when that round is expected to kill it, [`PEEL_PERCENT`] when it attacks
//! a party member that heals (one the tactician has found to know a heal) or
//! the party member lowest in proportion, and [`STAY_PERCENT`] for the
//! script's own target (so a companion does not hop between equals). The
//! highest score wins; ties go to the nearer, then the lower id.
//!
//! # Joining ([`World::tactics_join_phase`])
//!
//! Every [`JOIN_PERIOD_TICKS`] in free play, outside solo mode: a companion
//! (not the player's own character when another member leads: its player AI
//! routines answer for it) the tactician decides for that is commandable and has nothing queued
//! (standing or following) takes up the nearest hostile it sees that is
//! attacking a party member or that the leader is attacking. The attack goes
//! through the script-attack path, so triage, targeting, buffs, talents and
//! the mode all apply. When it sees no hostile at all, it may instead heal a
//! member below the threshold with a Force heal (never a pack): the rest
//! heal after a fight.
//!
//! Integers only, no die, no clock, no hash container; candidates in fixed
//! orders, ties by distance and id.

use cotoroid_protocol::{
    EntityId, Modifier, ModifierSource, PartyTactics, PlayContext, ScriptObject,
};

use super::probe::{Boost, ProbeArea, boost_of, protects_against};
use super::stance::{BuffTargets, knobs};
use super::tactics::{
    ProfileSource, TalentProfile, TalentUse, best_talent, choose_attack_mode, decides_for,
    distance_sq, expected_attack, expected_round, friendly_talents, keeps_reserve, margin_over,
    mode_score, smart_member, talent_targets, with_store,
};
use crate::combat::resolve::HIT_WEIGHT_SCALE;
use crate::combat::rounds::ModeUse;
use crate::combat::{Hostility, IN_COMBAT_TICKS, ROUND_TICKS, fights, hostility};
use crate::script::Action;
use crate::world::World;

/// A party member below this share of its maximum hit points (whole per
/// cent) is healed; none above it (provisional).
pub const HEAL_THRESHOLD_PERCENT: i64 = 50;
/// A buff counts for at most this many rounds (provisional).
pub const BUFF_ROUNDS_CAP: u64 = 5;
/// No buff while the foes in sight are expected to last fewer rounds than
/// this (provisional): the fight is nearly won.
pub const BUFF_MIN_ROUNDS_LEFT: i64 = 3;
/// Targeting weight of the leader's attack target (per cent, provisional).
pub const FOCUS_PERCENT: i64 = 50;
/// Targeting weight of a foe one expected round kills (provisional).
pub const FINISH_PERCENT: i64 = 100;
/// Targeting weight of a foe attacking a healer or the most hurt member
/// (provisional).
pub const PEEL_PERCENT: i64 = 75;
/// Targeting weight of the script's own target (provisional).
pub const STAY_PERCENT: i64 = 25;
/// The most targets an attack is weighed against.
pub const MAX_ATTACK_CANDIDATES: usize = 4;
/// Idle companions are looked at every this many ticks.
pub const JOIN_PERIOD_TICKS: u64 = 10;

/// A heal or buff a Smart talent search answered (see `AiState::picks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmartPick {
    /// The tick of the search.
    pub tick: u64,
    /// The power.
    pub spell: i32,
    /// Whom it is for.
    pub target: EntityId,
}

/// A heal the tactician chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HealPick {
    /// The talent.
    pub talent: TalentUse,
    /// The member healed.
    pub target: EntityId,
    /// Hit points it restores, no more than are missing.
    pub restored: i32,
    /// Hit points it would restore beyond those.
    pub overheal: i32,
    /// Force points it costs (0 for a pack or a special ability).
    pub cost: i32,
}

impl HealPick {
    /// Whether it uses up an item (a pack).
    #[must_use]
    pub const fn consumable(&self) -> bool {
        self.talent.item.is_some()
    }

    /// Whether it is better than `other` of the same kind: a Force heal (or
    /// special ability) by hit points restored per Force point, then the
    /// lower cost; a pack by hit points restored, then the less wasted.
    fn better_than(&self, other: &Self) -> bool {
        if self.consumable() {
            (self.restored, -self.overheal) > (other.restored, -other.overheal)
        } else {
            let per = |p: &Self| i64::from(p.restored) * 1000 / i64::from(p.cost.max(1));
            (per(self), -self.cost) > (per(other), -other.cost)
        }
    }
}

/// A buff the tactician chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuffPick {
    /// The talent.
    pub talent: TalentUse,
    /// The member buffed.
    pub target: EntityId,
    /// Its value (thousandths of a hit point over the rounds counted).
    pub value: i64,
}

/// The hit points and maximum of a living creature.
pub(crate) fn vitality(world: &World, id: EntityId) -> Option<(i64, i64)> {
    if world.is_dead(id) {
        return None;
    }
    let hp = i64::from(world.sheet(id)?.hit_points.max(0));
    let max = i64::from(world.max_vitality(id)?.0.max(1));
    Some((hp, max))
}

/// Whether `id` is alive and below [`HEAL_THRESHOLD_PERCENT`] of its hit
/// points.
#[must_use]
pub fn needs_heal(world: &World, id: EntityId) -> bool {
    vitality(world, id).is_some_and(|(hp, max)| hp * 100 < max * HEAL_THRESHOLD_PERCENT)
}

/// Whether `id` is alive and below `percent` of its hit points (decision 13:
/// the threshold of the healer's stance).
#[must_use]
pub fn needs_heal_below(world: &World, id: EntityId, percent: i64) -> bool {
    vitality(world, id).is_some_and(|(hp, max)| hp * 100 < max * percent)
}

/// Whether a party member has a non-hostile power queued at `target` (a
/// heal on its way; a buff on its way counts too, which delays a heal by
/// that cast at most).
#[must_use]
pub fn heal_pending(world: &World, target: EntityId) -> bool {
    queued_cast(world, target, |spell| {
        world.power(spell).is_some_and(|p| !p.hostile)
    })
}

/// Whether a party member has a cast of a power `which` accepts queued at
/// `target`.
fn queued_cast(world: &World, target: EntityId, which: impl Fn(i32) -> bool) -> bool {
    let Some(state) = world.script.as_deref() else {
        return false;
    };
    world.control.party().iter().any(|m| {
        state.objects.get(m).is_some_and(|o| {
            o.actions.iter().any(|q| match &q.action {
                Action::Cast(c) => c.target.object() == Some(target) && which(c.spell),
                _ => false,
            })
        })
    })
}

/// The party member to heal: alive, below the threshold, no heal pending,
/// lowest in proportion; ties by id.
#[must_use]
pub fn most_hurt(world: &World) -> Option<EntityId> {
    most_hurt_below(world, HEAL_THRESHOLD_PERCENT)
}

/// [`most_hurt`] with the threshold `percent` (decision 13: the healer's
/// stance).
#[must_use]
pub fn most_hurt_below(world: &World, percent: i64) -> Option<EntityId> {
    hurt_below(world, percent).first().copied()
}

/// The party members to heal as [`most_hurt_below`] counts them, the most
/// hurt first.
fn hurt_below(world: &World, percent: i64) -> Vec<EntityId> {
    let mut hurt: Vec<(i64, EntityId)> = world
        .control
        .party()
        .iter()
        .copied()
        .filter(|m| needs_heal_below(world, *m, percent) && !heal_pending(world, *m))
        .filter_map(|m| vitality(world, m).map(|(hp, max)| (hp * 1000 / max, m)))
        .collect();
    hurt.sort_unstable();
    hurt.into_iter().map(|(_, m)| m).collect()
}

/// Whether what `profile` does to `target` reaches it from where `user`
/// stands: a script that searches a sphere around its user reaches another
/// member only inside that sphere.
fn reaches(world: &World, user: EntityId, target: EntityId, area: Option<ProbeArea>) -> bool {
    match area {
        Some(a) if a.at_caster && target != user => distance_sq(world, user, target)
            .is_some_and(|d| d <= i128::from(a.radius_mm) * i128::from(a.radius_mm)),
        _ => true,
    }
}

/// The friendly profile of `user`'s `talent` on `target` (brought down to 1
/// hit point first).
fn friendly_profile(
    world: &World,
    user: EntityId,
    talent: TalentUse,
    target: EntityId,
    src: &mut impl ProfileSource,
) -> Option<TalentProfile> {
    let row = world.power_for(user, talent.spell)?;
    // (ADR-0028 amendment 8) A self-only power or item helps its user alone.
    if row.hostile || row.impact_script.is_none() || (row.self_only && target != user) {
        return None;
    }
    src.profile(world, user, talent, target, true)
}

/// The best heal `healer` has for `target` now (see the module docs): a
/// Force heal it can pay for (or a special ability) first, else a pack;
/// `None` when it has none that restores anything there. `allowed` limits
/// the talents (a search's pool); `force_only` leaves packs out.
pub(crate) fn heal_option(
    world: &World,
    healer: EntityId,
    target: EntityId,
    allowed: Option<&[TalentUse]>,
    force_only: bool,
    src: &mut impl ProfileSource,
) -> Option<HealPick> {
    let (hp, max) = vitality(world, target)?;
    let missing = i32::try_from(max - hp).unwrap_or(i32::MAX);
    if missing <= 0 {
        return None;
    }
    let list = allowed.map_or_else(|| friendly_talents(world, healer), <[TalentUse]>::to_vec);
    // (Decision 13) A Conserve healer spends a pack only on the badly hurt.
    let packs_below = knobs(world, healer).consumable_below;
    let mut free: Option<HealPick> = None;
    let mut pack: Option<HealPick> = None;
    for talent in list {
        if force_only && !talent.costs_force() {
            continue;
        }
        if talent.costs_force() && !world.can_afford(healer, talent.spell) {
            continue;
        }
        if talent.item.is_some() && packs_below.is_some_and(|p| !needs_heal_below(world, target, p))
        {
            continue;
        }
        let Some(p) = friendly_profile(world, healer, talent, target, src) else {
            continue;
        };
        if p.fail.gained <= 0 || !reaches(world, healer, target, p.area) {
            continue;
        }
        let restored = p.fail.gained.min(missing);
        let pick = HealPick {
            talent,
            target,
            restored,
            overheal: p.fail.gained - restored,
            cost: if talent.costs_force() {
                world.power_cost_split(healer, talent.spell).force
            } else {
                0
            },
        };
        let slot = if pick.consumable() {
            &mut pack
        } else {
            &mut free
        };
        if slot.is_none_or(|b| pick.better_than(&b)) {
            *slot = Some(pick);
        }
    }
    free.or(pack)
}

/// The heal `member` should give now (ADR-0056 phase 3 triage), or `None`
/// when nobody needs one, another companion is better placed, or it has
/// nothing that heals that member. Profiles come from the world's store
/// within the tick's probe budget. `allowed`: only these talents of the
/// member (a search's pool); `force_only`: no packs.
pub fn triage(
    world: &mut World,
    member: EntityId,
    allowed: Option<&[TalentUse]>,
    force_only: bool,
) -> Option<HealPick> {
    if !smart_member(world, member) {
        return None;
    }
    // (Decision 13) The members to heal are those below the asking member's
    // own threshold; only healers whose stance would heal a member compete
    // for it (all Balanced: the phase-3 threshold for everyone).
    let hurt = hurt_below(world, knobs(world, member).heal_percent);
    if hurt.is_empty() {
        return None;
    }
    with_store(world, |w, src| {
        let mut healers: Vec<EntityId> = w
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| smart_member(w, *m) && w.commandable(*m))
            .collect();
        // (Amendment 2) The most hurt first, each with the best healer still
        // free: a member nobody can heal (a medpac heals its user only) does
        // not keep the others from healing.
        for target in hurt {
            let mut best: Option<((bool, i32, EntityId), HealPick)> = None;
            for m in &healers {
                if !needs_heal_below(w, target, knobs(w, *m).heal_percent) {
                    continue;
                }
                let mine = (*m == member).then_some(allowed).flatten();
                let Some(pick) = heal_option(w, *m, target, mine, force_only, src) else {
                    continue;
                };
                let points = w.sheet(*m).map_or(0, |s| s.force_points);
                let rank = (pick.consumable(), -points, *m);
                if best.is_none_or(|b| rank < b.0) {
                    best = Some((rank, pick));
                }
            }
            match best {
                Some(((_, _, healer), pick)) if healer == member => return Some(pick),
                Some(((_, _, healer), _)) => healers.retain(|m| *m != healer),
                None => {}
            }
        }
        None
    })
}

/// The living hostile creatures `member` sees (ascending id).
pub(crate) fn foes_seen(world: &World, member: EntityId) -> Vec<EntityId> {
    world
        .perceiver(member)
        .map(|p| {
            p.seen
                .iter()
                .copied()
                .filter(|t| {
                    world.entities.get(t).is_some_and(|e| fights(e.kind))
                        && !world.is_dead(*t)
                        && hostility(world, member, *t) == Hostility::Hostile
                })
                .collect()
        })
        .unwrap_or_default()
}

// ---- companion engagement (ADR-0056 decision 16) -----------------------------------

/// How long after its last round a fight still counts as "now" for
/// [`engaged_with_party`]: two combat rounds (the combatant record keeps the
/// end of its last round plus [`IN_COMBAT_TICKS`]).
pub const ENGAGED_RECENT_TICKS: u64 = 2 * ROUND_TICKS;

/// Whether `id` took part in a combat round at most [`ENGAGED_RECENT_TICKS`] ago.
fn fought_recently(world: &World, id: EntityId) -> bool {
    world
        .combatant(id)
        .and_then(|c| c.combat_until)
        .is_some_and(|until| {
            until.saturating_sub(IN_COMBAT_TICKS) + ENGAGED_RECENT_TICKS >= world.tick().0
        })
}

/// (ADR-0056 decision 16, amendment) How far from a creature
/// that is fighting the party another creature still belongs to the same
/// fight: 10 m.
pub const FIGHT_GROUP_RADIUS_MM: i64 = 10_000;

/// (ADR-0056 decision 16) Whether the creature `foe` is fighting the party
/// directly: it is alive and (a) its attack queue is aimed at a living party member, or
/// (b) a living party member (the leader included) has it as the target of
/// an attack queued now, or (c) it attacked a living party member in one of
/// the last two combat rounds (its `last_target`), or (d) a living party
/// member was hurt or attacked by it in one of the last two combat rounds
/// (the member's `last_hostile_actor`). (c) and (d) read only the combat
/// records a save already keeps. Reads only.
#[must_use]
pub fn engaged_with_party(world: &World, foe: EntityId) -> bool {
    if world.is_dead(foe) {
        return false;
    }
    let alive_member = |m: EntityId| world.control.in_party(m) && !world.is_dead(m);
    if world
        .attempted_attack_target(foe)
        .is_some_and(&alive_member)
    {
        return true;
    }
    if world
        .control
        .party()
        .iter()
        .any(|m| alive_member(*m) && world.attempted_attack_target(*m) == Some(foe))
    {
        return true;
    }
    if fought_recently(world, foe)
        && world
            .combatant(foe)
            .and_then(|c| c.last_target)
            .is_some_and(&alive_member)
    {
        return true;
    }
    world.control.party().iter().any(|m| {
        alive_member(*m)
            && fought_recently(world, *m)
            && world
                .combatant(*m)
                .is_some_and(|c| c.last_hostile_actor == Some(foe))
    })
}

/// (ADR-0056 decision 16, amendment) Whether `foe` is part of
/// the fight the party is in now: it is [`engaged_with_party`], or it is a
/// living creature in combat ([`World::in_combat`]) that is an ally (friendly)
/// of a creature engaged with the party and stands within
/// [`FIGHT_GROUP_RADIUS_MM`] of it. A body the party made counts as such a
/// creature while it lies there ([`fallen_to_party`]), so the group is not
/// broken up by the death of the one foe that had come at the party first.
/// One hop only: an ally that is in the group but not itself engaged brings
/// nobody else in. Reads only; the
/// creatures are taken in id order (no hash container).
#[must_use]
pub fn in_current_fight(world: &World, foe: EntityId) -> bool {
    if engaged_with_party(world, foe) {
        return true;
    }
    if world.is_dead(foe) || !world.in_combat(foe) {
        return false;
    }
    let limit = i128::from(FIGHT_GROUP_RADIUS_MM) * i128::from(FIGHT_GROUP_RADIUS_MM);
    world.entities.iter().any(|(id, e)| {
        *id != foe
            && fights(e.kind)
            && distance_sq(world, foe, *id).is_some_and(|d| d <= limit)
            && hostility(world, foe, *id) == Hostility::Friendly
            && (engaged_with_party(world, *id) || fallen_to_party(world, *id))
    })
}

/// Whether `id` is the body of a creature a party member killed (its
/// recorded killer, saved state). Reads only.
#[must_use]
pub fn fallen_to_party(world: &World, id: EntityId) -> bool {
    world.is_dead(id)
        && world
            .combatant(id)
            .and_then(|c| c.killer)
            .is_some_and(|k| world.control.in_party(k))
}

/// (ADR-0056 decision 16) Whether the engagement rule applies to `member`
/// now: the game is in free play (and not inside a probe copy), and `member` is a party member the player is not leading and
/// is not giving an order of its own, outside a conversation.
#[must_use]
pub fn engagement_gated(world: &World, member: EntityId) -> bool {
    world.powers.probe.is_none()
        && world.control.in_party(member)
        && world.control.leader() != Some(member)
        && !world.is_dead(member)
        && world.control.context() == PlayContext::World
        && !world.in_conversation(ScriptObject::Entity(member))
        && !world
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&member))
            .is_some_and(|o| o.actions.iter().any(|q| q.user))
}

/// (ADR-0056 decision 16) Whether the engagement rule forbids `member` to
/// start a fight with `foe`: the rule applies to `member` ([`engagement_gated`]),
/// `foe` is a living creature hostile to it, and the party is not fighting
/// it ([`in_current_fight`]). A foe that is fighting the member is engaged
/// by definition, so a companion always defends itself.
#[must_use]
pub fn engagement_refuses(world: &World, member: EntityId, foe: EntityId) -> bool {
    engagement_gated(world, member)
        && world.entities.get(&foe).is_some_and(|e| fights(e.kind))
        && !world.is_dead(foe)
        && hostility(world, member, foe) == Hostility::Hostile
        && !in_current_fight(world, foe)
}

/// The nearest foe `member` sees that the party is fighting and `member`
/// may attack (ties by id), for retargeting a refused attack.
pub(crate) fn engaged_foe_in_view(world: &World, member: EntityId) -> Option<EntityId> {
    let foes: Vec<EntityId> = foes_seen(world, member)
        .into_iter()
        .filter(|f| {
            in_current_fight(world, *f) && world.attack_refusal(member, *f, false).is_none()
        })
        .collect();
    nearest(world, member, &foes)
}

/// The nearest of `ids` to `from` (ties by id).
fn nearest(world: &World, from: EntityId, ids: &[EntityId]) -> Option<EntityId> {
    ids.iter()
        .filter_map(|t| distance_sq(world, from, *t).map(|d| (d, *t)))
        .min()
        .map(|(_, t)| t)
}

/// The rounds the fight `member` sees is expected to last: the hit points
/// of the hostiles it sees over the party's expected damage a round (its own
/// round against `target`, times the living members). `None` when it sees
/// no hostile.
#[must_use]
pub fn fight_rounds_left(world: &World, member: EntityId, target: EntityId) -> Option<i64> {
    let foes = foes_seen(world, member);
    if foes.is_empty() {
        return None;
    }
    let hp: i64 = foes
        .iter()
        .map(|f| vitality(world, *f).map_or(0, |v| v.0))
        .sum();
    let alive = world
        .control
        .party()
        .iter()
        .filter(|m| !world.is_dead(**m))
        .count();
    let rate = expected_attack(world, member, target, None).damage_milli
        * i64::try_from(alive.max(1)).unwrap_or(1);
    Some(hp * 1000 / rate.max(1))
}

/// What `boost` on party member `on` is worth to `member` over `rounds`
/// rounds (see the module docs), in thousandths of a hit point.
#[must_use]
pub fn boost_value(
    world: &World,
    member: EntityId,
    on: EntityId,
    boost: &Boost,
    rounds: u64,
) -> i64 {
    let rounds = i64::try_from(rounds).unwrap_or(0);
    let seen = foes_seen(world, member);
    // Incoming: the foes attacking `on`, else the nearest one.
    let mut attackers: Vec<EntityId> = seen
        .iter()
        .copied()
        .filter(|f| world.attempted_attack_target(*f) == Some(on))
        .collect();
    if attackers.is_empty() {
        attackers.extend(nearest(world, on, &seen));
    }
    let (mut avoided, mut absorbed) = (0i64, 0i64);
    for foe in attackers {
        let weapon = world.weapon_profile(foe);
        let inputs = world.attack_inputs(foe, on, &weapon, None);
        let base = expected_round(&inputs, &inputs.defence);
        let mut defence = inputs.defence.clone();
        if boost.defence > 0 {
            defence.push(Modifier {
                source: ModifierSource::Effect,
                value: boost.defence,
            });
        }
        let raised = expected_round(&inputs, &defence);
        let mut left = raised.damage_milli;
        left -= left * i64::from(boost.concealment) / 100;
        // (ADR-0056 decision 17) An immunity or a shield counts only against the
        // damage type the foe's weapon deals: an energy shield is worth
        // nothing against a vibroblade.
        if protects_against(boost.immunity_types, weapon.damage_type) {
            left -= left * i64::from(boost.immunity) / 100;
        }
        avoided += base.damage_milli - left;
        if boost.absorb > 0 && protects_against(boost.absorb_types, weapon.damage_type) {
            let hits_milli = i64::from(raised.attacks) * i64::from(raised.hit_weight) * 1000
                / i64::from(HIT_WEIGHT_SCALE);
            absorbed += (i64::from(boost.absorb) * hits_milli).min(left);
        }
    }
    // Outgoing: `on`'s own round against what it attacks, else the nearest.
    let mut output = 0i64;
    if boost.attack > 0 || boost.damage > 0 || boost.attacks > 0 {
        let aim = world
            .attempted_attack_target(on)
            .filter(|t| seen.contains(t))
            .or_else(|| nearest(world, on, &seen));
        if let Some(aim) = aim {
            let weapon = world.weapon_profile(on);
            let mut inputs = world.attack_inputs(on, aim, &weapon, None);
            let base = expected_round(&inputs, &inputs.defence);
            for spec in &mut inputs.specs {
                if boost.attack > 0 {
                    spec.bonus.push(Modifier {
                        source: ModifierSource::Effect,
                        value: boost.attack,
                    });
                }
                if boost.damage > 0 {
                    spec.damage.push(Modifier {
                        source: ModifierSource::Effect,
                        value: boost.damage,
                    });
                }
            }
            let raised = expected_round(&inputs, &inputs.defence);
            output = raised.damage_milli - base.damage_milli;
            if boost.attacks > 0 && raised.attacks > 0 {
                output +=
                    raised.damage_milli / i64::from(raised.attacks) * i64::from(boost.attacks);
            }
        }
    }
    let mut absorbed_total = absorbed * rounds;
    if boost.absorb_limit > 0 {
        absorbed_total = absorbed_total.min(i64::from(boost.absorb_limit) * 1000);
    }
    (avoided + output + i64::from(boost.regen) * 1000).max(0) * rounds
        + absorbed_total
        + i64::from(boost.temp_hp) * 1000
}

/// The best buff `member` can give now (see the module docs) with its
/// value; `None` when the fight is nearly over or nothing is worth anything.
/// `target` is what the member attacks (for how long the fight lasts).
/// `allowed` limits the talents (a search's pool).
pub fn best_buff(
    world: &mut World,
    member: EntityId,
    allowed: Option<&[TalentUse]>,
    target: EntityId,
) -> Option<BuffPick> {
    if !smart_member(world, member) {
        return None;
    }
    let left = fight_rounds_left(world, member, target)?;
    if left < BUFF_MIN_ROUNDS_LEFT {
        return None;
    }
    let list = allowed.map_or_else(|| friendly_talents(world, member), <[TalentUse]>::to_vec);
    let now = world.now();
    // (Decision 13) The stance: whom the buffs go to, whether Force points
    // are spent on them, and stims only on the badly hurt (Conserve).
    let k = knobs(world, member);
    with_store(world, |w, src| {
        let party: Vec<EntityId> = w
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| !w.is_dead(*m))
            .filter(|m| k.buffs != BuffTargets::SelfOnly || *m == member)
            .collect();
        let mut best: Option<BuffPick> = None;
        let mut best_self: Option<BuffPick> = None;
        for talent in list {
            let Some(row) = w.power_for(member, talent.spell) else {
                continue;
            };
            if row.hostile
                || (talent.costs_force()
                    && (!k.force_buffs
                        || !w.can_afford(member, talent.spell)
                        || !keeps_reserve(
                            w,
                            member,
                            w.power_cost_split(member, talent.spell).force,
                            src,
                        )))
            {
                continue;
            }
            for on in &party {
                if w.effects_of(*on).iter().any(|e| e.spell_id == talent.spell)
                    || queued_cast(w, *on, |s| s == talent.spell)
                {
                    continue;
                }
                if talent.item.is_some()
                    && k.consumable_below
                        .is_some_and(|p| !needs_heal_below(w, *on, p))
                {
                    continue;
                }
                let Some(p) = friendly_profile(w, member, talent, *on, src) else {
                    continue;
                };
                if p.fail.gained > 0 || !p.fail.boost.valued() || !reaches(w, member, *on, p.area) {
                    continue;
                }
                let had = boost_of(w, *on, |e| e.expires.is_some(), now);
                let more = p.fail.boost.over(&had);
                let rounds = more
                    .ticks
                    .div_ceil(ROUND_TICKS)
                    .min(BUFF_ROUNDS_CAP)
                    .min(u64::try_from(left).unwrap_or(0));
                let value = boost_value(w, member, *on, &more, rounds);
                // Support buffs another member first; a buff on itself is
                // kept apart and used only when no other is worth anything.
                let slot = if k.buffs == BuffTargets::OthersFirst && *on == member {
                    &mut best_self
                } else {
                    &mut best
                };
                if value > 0 && slot.is_none_or(|b| value > b.value) {
                    *slot = Some(BuffPick {
                        talent,
                        target: *on,
                        value,
                    });
                }
            }
        }
        best.or(best_self)
    })
}

/// The party members that heal, as far as the tactician has found out (its
/// stored profiles of their talents restore hit points), ascending.
fn known_healers(world: &World) -> Vec<EntityId> {
    let mut out: Vec<EntityId> = world
        .ai
        .profiles
        .0
        .iter()
        .filter(|(k, p)| k.hurt && p.is_some_and(|p| p.fail.gained > 0))
        .map(|(k, _)| k.member)
        .collect();
    out.dedup();
    out
}

/// The party member lowest in proportion of its hit points, when one is
/// hurt at all (ties by id).
fn lowest_member(world: &World) -> Option<EntityId> {
    world
        .control
        .party()
        .iter()
        .copied()
        .filter_map(|m| {
            vitality(world, m)
                .filter(|v| v.0 < v.1)
                .map(|(hp, max)| (hp * 1000 / max, m))
        })
        .min()
        .map(|(_, m)| m)
}

/// The weight (per cent) of attacking `foe` (see the module docs).
fn weight(
    world: &World,
    foe: EntityId,
    damage: i64,
    script_target: EntityId,
    leader_target: Option<EntityId>,
    protect: &[EntityId],
    finish_percent: i64,
) -> i64 {
    let mut w = 100;
    if leader_target == Some(foe) {
        w += FOCUS_PERCENT;
    }
    if vitality(world, foe).is_some_and(|(hp, _)| damage >= hp * 1000) {
        w += finish_percent;
    }
    if world
        .attempted_attack_target(foe)
        .is_some_and(|v| protect.contains(&v))
    {
        w += PEEL_PERCENT;
    }
    if foe == script_target {
        w += STAY_PERCENT;
    }
    w
}

/// The foe `member` should attack instead of `script_target` (which the
/// tactician decides for; see the module docs). Reads only.
#[must_use]
pub fn choose_target(world: &World, member: EntityId, script_target: EntityId) -> EntityId {
    let seen = |t: EntityId| world.perceiver(member).is_some_and(|p| p.seen.contains(&t));
    let usable = |t: EntityId| {
        decides_for(world, member, t) && world.attack_refusal(member, t, false).is_none()
    };
    let leader_target = world
        .control
        .leader()
        .and_then(|l| world.attempted_attack_target(l))
        .filter(|t| seen(*t) && usable(*t));
    let mut candidates = vec![script_target];
    if let Some(t) = leader_target
        && t != script_target
    {
        candidates.push(t);
    }
    let mut others: Vec<(i128, EntityId)> = foes_seen(world, member)
        .into_iter()
        .filter(|t| !candidates.contains(t) && usable(*t))
        // (Decision 16) Only foes the party is fighting are taken up.
        .filter(|t| !engagement_refuses(world, member, *t))
        .filter_map(|t| distance_sq(world, member, t).map(|d| (d, t)))
        .collect();
    others.sort_unstable();
    for (_, t) in others {
        if candidates.len() >= MAX_ATTACK_CANDIDATES {
            break;
        }
        candidates.push(t);
    }
    let free: Vec<EntityId> = candidates
        .iter()
        .copied()
        .filter(|t| !world.is_debilitated(*t))
        .collect();
    if !free.is_empty() {
        candidates = free;
    }
    let mut protect = known_healers(world);
    protect.extend(lowest_member(world));
    // (Decision 13) Aggressive weighs finishing blows more.
    let finish = knobs(world, member).finish_percent;
    let mut ordered: Vec<(i128, EntityId)> = candidates
        .into_iter()
        .map(|t| (distance_sq(world, member, t).unwrap_or(i128::MAX), t))
        .collect();
    ordered.sort_unstable();
    let mut best: Option<(i64, EntityId)> = None;
    for (_, t) in ordered {
        let damage = expected_attack(world, member, t, None).damage_milli.max(0);
        let score = damage
            * weight(
                world,
                t,
                damage,
                script_target,
                leader_target,
                &protect,
                finish,
            );
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, t));
        }
    }
    best.map_or(script_target, |b| b.1)
}

/// Whether `id` has nothing on its action queue.
pub(crate) fn queue_empty(world: &World, id: EntityId) -> bool {
    world
        .script
        .as_deref()
        .and_then(|s| s.objects.get(&id))
        .is_none_or(|o| o.actions.is_empty())
}

/// The foe an idle `member` takes up: the nearest hostile it sees that is
/// attacking a party member, or that the leader is attacking (ties by id).
fn join_foe(world: &World, member: EntityId) -> Option<EntityId> {
    let leader_target = world
        .control
        .leader()
        .and_then(|l| world.attempted_attack_target(l));
    let foes: Vec<EntityId> = foes_seen(world, member)
        .into_iter()
        .filter(|f| decides_for(world, member, *f))
        .filter(|f| {
            leader_target == Some(*f)
                || world
                    .attempted_attack_target(*f)
                    .is_some_and(|v| world.control.in_party(v) && !world.is_dead(v))
        })
        .collect();
    nearest(world, member, &foes)
}

impl World {
    /// The take of the tactician on a companion's script attack on `target`
    /// with `mode` (ADR-0056 phases 1 to 3), when it decides for it: `None`
    /// when it cast a heal, a buff or a hostile talent instead (through the
    /// talent path, as a script's use would be); else the target and mode
    /// to attack with. A cast that is refused falls through to the next
    /// choice.
    pub(crate) fn smart_attack(
        &mut self,
        owner: Option<ScriptObject>,
        actor: EntityId,
        script_target: EntityId,
        script_mode: Option<ModeUse>,
    ) -> Option<(EntityId, Option<ModeUse>)> {
        let cast = |w: &mut World, talent: TalentUse, at: EntityId| {
            crate::script::ai_routines::cast_talent(
                w,
                owner,
                talent.spell,
                talent.item,
                talent.special,
                crate::powers::CastTarget::Object(at),
                "spell:cast",
            )
        };
        // (Decision 13) Counted by stance (nothing while Balanced).
        self.count_stance_decision(actor);
        // (Phase 3) Triage first.
        if let Some(heal) = triage(self, actor, None, false)
            && cast(self, heal.talent, heal.target)
        {
            self.ai.stats.tactics_heals += 1;
            return None;
        }
        // (Phase 4) A badly hurt member with no heal coming uses its own or
        // falls back.
        if self.tactics_retreat(owner, actor) {
            return None;
        }
        // (Phase 3) Whom to attack.
        let target = choose_target(self, actor, script_target);
        if target != script_target {
            self.ai.stats.tactics_retargets += 1;
        }
        let chosen = choose_attack_mode(self, actor, target);
        let attack = mode_score(self, actor, target, chosen);
        // (Phase 2) The best hostile talent; (phase 3) a buff worth more than
        // both it and the attack goes first.
        let targets = talent_targets(self, actor, target);
        let hostile = best_talent(self, actor, &targets);
        let other = hostile.map_or(attack, |h| h.2.max(attack));
        if let Some(buff) = best_buff(self, actor, None, target)
            && buff.value > margin_over(other)
            && cast(self, buff.talent, buff.target)
        {
            self.ai.stats.tactics_buffs += 1;
            return None;
        }
        if let Some((talent, at, value)) = hostile
            && value > margin_over(attack)
            && cast(self, talent, at)
        {
            self.ai.stats.tactics_attacks_replaced += 1;
            return None;
        }
        if chosen == script_mode {
            self.ai.stats.tactics_kept += 1;
        } else {
            self.ai.stats.tactics_changed += 1;
        }
        Some((target, chosen))
    }

    /// (ADR-0056 phase 3, decision 11.8) The heal, buff or hostile target a Smart search of
    /// `creature` answered `spell` for in this tick, taken once.
    pub(crate) fn take_smart_pick(&mut self, creature: EntityId, spell: i32) -> Option<EntityId> {
        let now = self.now();
        let pick = self.ai.picks.remove(&creature)?;
        (pick.tick == now && pick.spell == spell).then_some(pick.target)
    }

    /// (ADR-0056 phase 3) Idle companions join a fight the party is in, or
    /// heal with the Force after one (see the module docs). Runs in the
    /// party phase, before the follow default; nothing with Classic.
    pub(crate) fn tactics_join_phase(&mut self) {
        // (Phase 4) What it kept of members that left, died or cooled down.
        self.prune_safety();
        if self.settings.party_tactics != PartyTactics::Smart
            || self.script.is_none()
            || self.control.solo()
            || self.control.context() != PlayContext::World
            || !self.now().is_multiple_of(JOIN_PERIOD_TICKS)
        {
            return;
        }
        let leader = self.control.leader();
        let player = self.player();
        let members: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| Some(*m) != leader && Some(*m) != player)
            .collect();
        for m in members {
            if !smart_member(self, m) || !self.commandable(m) || !queue_empty(self, m) {
                continue;
            }
            // (Phase 4) A retreating member holds again, or ends its retreat.
            if super::safety::retreating(self, m)
                && self.tactics_retreat(Some(ScriptObject::Entity(m)), m)
            {
                continue;
            }
            if let Some(foe) = join_foe(self, m) {
                let owner = Some(ScriptObject::Entity(m));
                let _ = self.queue_script_mode_attack(owner, Some(foe), false, None);
                if !queue_empty(self, m) && !super::safety::retreating(self, m) {
                    self.ai.stats.tactics_joins += 1;
                }
            } else if foes_seen(self, m).is_empty()
                && let Some(heal) = triage(self, m, None, true)
                && crate::script::ai_routines::cast_talent(
                    self,
                    Some(ScriptObject::Entity(m)),
                    heal.talent.spell,
                    heal.talent.item,
                    heal.talent.special,
                    crate::powers::CastTarget::Object(heal.target),
                    "spell:cast",
                )
            {
                self.ai.stats.tactics_rest_heals += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(item: bool, restored: i32, overheal: i32, cost: i32) -> HealPick {
        HealPick {
            talent: TalentUse {
                spell: 0,
                item: item.then_some(cotoroid_protocol::ItemId(1)),
                special: false,
            },
            target: EntityId::new(1, 0),
            restored,
            overheal,
            cost,
        }
    }

    #[test]
    fn a_force_heal_is_better_by_hit_points_per_force_point_adr0056() {
        // 20 for 10 points beats 30 for 20 points (2 against 1.5 a point).
        assert!(pick(false, 20, 0, 10).better_than(&pick(false, 30, 0, 20)));
        assert!(!pick(false, 30, 0, 20).better_than(&pick(false, 20, 0, 10)));
        // Equal per point: the cheaper.
        assert!(pick(false, 10, 0, 5).better_than(&pick(false, 20, 0, 10)));
    }

    #[test]
    fn a_pack_is_better_by_hit_points_restored_then_less_waste_adr0056() {
        assert!(pick(true, 20, 0, 0).better_than(&pick(true, 15, 0, 0)));
        assert!(pick(true, 20, 5, 0).better_than(&pick(true, 20, 30, 0)));
        assert!(!pick(true, 20, 30, 0).better_than(&pick(true, 20, 5, 0)));
    }

    #[test]
    fn a_boost_counts_only_what_is_not_held_already_adr0056() {
        let buff = Boost {
            defence: 4,
            attack: 2,
            ticks: 600,
            ..Boost::default()
        };
        let had = Boost {
            defence: 4,
            attack: 1,
            ..Boost::default()
        };
        let more = buff.over(&had);
        assert_eq!((more.defence, more.attack, more.ticks), (0, 1, 600));
        assert!(more.valued());
        let same = buff.over(&buff);
        assert!(!same.valued());
    }

    #[test]
    fn the_weights_are_whole_per_cents_adr0056() {
        const {
            assert!(HEAL_THRESHOLD_PERCENT > 0 && HEAL_THRESHOLD_PERCENT < 100);
            assert!(FINISH_PERCENT > FOCUS_PERCENT && PEEL_PERCENT > STAY_PERCENT);
            assert!(BUFF_MIN_ROUNDS_LEFT > 0 && BUFF_ROUNDS_CAP > 0);
        };
    }
}
