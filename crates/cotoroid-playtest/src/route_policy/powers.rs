// SPDX-License-Identifier: GPL-3.0-or-later

//! Force powers and rest (policy route-v20).
//!
//! What a power does is read from the protocol, never from its name: a power
//! the core marks hostile is cast at hostiles; of the others, the
//! `EffectApplied` events of any cast (the party's AI casts count) say which
//! heal and which do something else. One nobody has seen yet is tried once,
//! out of a fight, on someone hurt.
//!
//! `CoreCommand::Rest` is tried once when the party is hurt with no hostile
//! near, and its refusal is remembered. The core refuses it always
//! (`RestRefusal::NotInGame`), so what rests a party is what the
//! chain's `rest=` word does: a member who knows a healing power casts it,
//! waiting a bounded time for Force points.

use cotoroid_protocol::{
    CastRefusal, EffectDuration, EffectKind, PowerView, RestRefusal, UseRefusal,
};

use super::*;

/// How often the powers and Force points of a party with a caster are read,
/// and of a party with none (a level or a module change reads them at once).
const POWER_READ_TICKS: u64 = 30;
/// (route-v183) A power that gives what several others give, by its label, and
/// those: each takes the other's effects away. KotOR II's hero cast Shield,
/// Valour and Speed and then Enlightenment, three rounds and 63 points for
/// nothing.
const GIVES_ALL: &str = "FORCE_POWER_FORCE_ENLIGHTENMENT";
const GIVEN_BY_IT: [&str; 9] = [
    "FORCE_POWER_SPEED_BURST",
    "FORCE_POWER_KNIGHT_SPEED",
    "FORCE_POWER_SPEED_MASTERY",
    "FORCE_POWER_FORCE_VALOR",
    "FORCE_POWER_KNIGHT_VALOR",
    "FORCE_POWER_MASTER_VALOR",
    "FORCE_POWER_FORCE_AURA",
    "FORCE_POWER_FORCE_SHIELD",
    "FORCE_POWER_FORCE_ARMOR",
];
const POWER_READ_IDLE_TICKS: u64 = 600;
/// A cast order that showed neither start nor refusal is forgotten after this.
const CAST_ORDER_TICKS: u64 = 400;
/// A refused cast is not ordered again for this long.
const CAST_REFUSED_TICKS: u64 = 600;
/// Below this share of its hit points a member wants rest.
const REST_PERCENT: i32 = TOP_UP_PERCENT;
/// Below this share, with no healing item, a caster's Force points are waited for.
const REST_WAIT_PERCENT: i32 = 50;
/// No hostile within this distance when the party rests (the chain's `rest=`).
const REST_CLEAR_MM: u64 = 30_000;
/// (route-v50) How far idle hostiles must be for a wait for regeneration.
pub(super) const REGEN_CLEAR_MM: u64 = 15_000;
/// A refused `Rest` is asked again after this long, if the refusal can pass.
const REST_RETRY_TICKS: u64 = 1_800;
/// The most ticks per module spent waiting for Force points to heal
/// (route-v39: under the runner's 3,600-tick inactivity budget, which ended
/// a run waiting at 9,000).
const REST_WAIT_TICKS: u64 = 3_000;
/// (route-v41) A `@wait` is given up in a module once the party's hit points
/// have not risen for this long (the content's regeneration steps every 360
/// ticks).
const REGEN_STALL_TICKS: u64 = 1_500;

/// (route-v112) A waiting party heals with Force points at this share or more.
const SPARE_FORCE_PERCENT: i32 = 90;

/// (route-v137) How many casts of a heal the losses of one round may be worth
/// before the leader strikes instead of casting it (a round has time for two).
const OUTPACED_HEALS: i32 = 3;

/// What the policy knows of powers and rest. Entity-keyed parts are cleared at
/// a module change (ids restart with each module), what a power does is not.
#[derive(Debug, Default)]
pub(super) struct PowerMemory {
    /// The last answer of `Query::Powers`, per member.
    lists: BTreeMap<EntityId, Vec<PowerView>>,
    /// Force points now and at most, per member, from the sheet and casts.
    points: BTreeMap<EntityId, (i32, i32)>,
    next_read: u64,
    /// The tick whose query rounds ask for powers.
    asked_at: Option<u64>,
    /// `spells.2da` rows seen healing a creature.
    heals: BTreeSet<i32>,
    /// (route-v78) The most hit points one cast of a row was seen to heal.
    pub(super) heal_points: BTreeMap<i32, i32>,
    /// Rows seen doing something else to someone.
    others: BTreeSet<i32>,
    /// Rows this policy has cast (an unknown one is tried once).
    tried: BTreeSet<i32>,
    /// Lasting effects of a power on a member, until when.
    active: BTreeMap<(EntityId, i32), u64>,
    /// The cast ordered and not yet ended: caster, row, tick of the order.
    pending: Option<(EntityId, i32, u64)>,
    /// Refused casts, with the tick of the refusal.
    refused: BTreeMap<(EntityId, i32), u64>,
    /// Casts per row in this fight (forgotten when no hostile is engaged).
    fight_casts: BTreeMap<i32, u32>,
    /// (route-v101) The party's powers a creature resisted, and those that
    /// did something to it.
    withstood: BTreeMap<EntityId, (u32, u32)>,
    /// `Rest` can never be had in this run.
    rest_never: bool,
    /// This module's area refused `Rest`.
    rest_no_area: bool,
    rest_retry_at: u64,
    rest_waited: u64,
    /// The lead was taken from the player to cast a healing power.
    lead_taken: bool,
    /// (route-v41) `@wait`: the party's hit points at their last rise, and
    /// the tick of it; the wait is given up in this module when they stop
    /// rising.
    regen_best: i32,
    regen_since: u64,
    /// The last tick the wait held: a wait broken off (a conversation, a
    /// fight) starts its clock again.
    regen_held_at: u64,
    pub(super) regen_gave_up: bool,
    /// (route-v119) The last resisted power: its target, its row, the tick.
    resisted_cast: Option<(EntityId, i32, u64)>,
}

/// (route-v101) Powers a creature resisted before no more are cast at it.
const RESISTED_ENOUGH: u32 = 2;

/// (route-v147) A power that reaches others, harms nobody and costs nothing
/// (Affect Mind, Dominate Mind) does its work in conversations: the leader
/// opened every fight with both, cast on itself, two rounds lost.
fn for_talks(p: &PowerView) -> bool {
    !p.hostile && p.cost == 0 && p.range_mm.is_some_and(|r| r > 0)
}

impl PowerMemory {
    /// (route-v101) Notes what a power of the party did to a creature outside
    /// it: KotOR II's HK-50 droids resist nearly every one, and a lone leader
    /// spent three rounds and all its Force points on them.
    pub(super) fn note_withstood(&mut self, ev: &CoreEvent, party: &[EntityId]) {
        if let CoreEvent::EffectApplied {
            tick,
            target,
            kind,
            creator: Some(by),
            spell,
            ..
        } = ev
            && *spell >= 0
            && party.contains(by)
            && !party.contains(target)
        {
            let cast = (*target, *spell, tick.0);
            let (resisted, worked) = self.withstood.entry(*target).or_default();
            match kind {
                EffectKind::ForceResisted => {
                    // One cast may say it more than once.
                    if self.resisted_cast != Some(cast) {
                        *resisted += 1;
                    }
                    self.resisted_cast = Some(cast);
                }
                EffectKind::Visual | EffectKind::Beam => {}
                // (route-v119) What a resisted power still does (half its
                // damage) is no reason to go on: Kreia took eighteen.
                _ if self.resisted_cast == Some(cast) => {}
                _ => *worked += 1,
            }
        }
    }

    /// (route-v101) Whether powers are wasted on this creature: it resisted
    /// [`RESISTED_ENOUGH`] and none did anything to it.
    fn withstands(&self, target: EntityId) -> bool {
        self.withstood
            .get(&target)
            .is_some_and(|&(resisted, worked)| resisted >= RESISTED_ENOUGH && worked == 0)
    }

    /// A new module: every entity id starts over.
    pub(super) fn enter_module(&mut self) {
        self.lists.clear();
        self.points.clear();
        self.next_read = 0;
        self.asked_at = None;
        self.active.clear();
        self.pending = None;
        self.refused.clear();
        self.fight_casts.clear();
        self.withstood.clear();
        self.rest_no_area = false;
        self.rest_waited = 0;
        self.lead_taken = false;
        self.regen_best = 0;
        self.regen_since = 0;
        self.regen_held_at = 0;
        self.regen_gave_up = false;
    }

    /// The next tick reads the powers.
    pub(super) fn read_now(&mut self) {
        self.next_read = 0;
    }

    /// (route-v185) The Force points a member has and can have.
    pub(super) fn points_and_most(&self, member: EntityId) -> Option<(i32, i32)> {
        self.points.get(&member).copied()
    }

    /// (route-v185) Whether the wait for regeneration was given up here.
    pub(super) fn regen_has_given_up(&self) -> bool {
        self.regen_gave_up
    }

    /// Whether `member` is known to have powers.
    pub(super) fn knows_powers(&self, member: EntityId) -> bool {
        self.lists.get(&member).is_some_and(|l| !l.is_empty())
    }

    /// Decides whether this tick's first query round asks for powers.
    pub(super) fn plan_read(&mut self, now: u64) {
        self.asked_at = (now >= self.next_read).then_some(now);
        if self.asked_at.is_some() {
            let any = self.lists.values().any(|l| !l.is_empty());
            self.next_read = now
                + if any {
                    POWER_READ_TICKS
                } else {
                    POWER_READ_IDLE_TICKS
                };
        }
    }

    /// The members whose sheet is worth a query: those who know a power.
    fn casters(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.lists
            .iter()
            .filter(|(_, l)| !l.is_empty())
            .map(|(m, _)| *m)
    }

    fn is_heal(&self, power: &PowerView) -> bool {
        !power.hostile && self.heals.contains(&power.spell)
    }

    /// Nothing is known yet of what this friendly power does.
    fn is_unknown(&self, power: &PowerView) -> bool {
        !power.hostile
            && !self.heals.contains(&power.spell)
            && !self.others.contains(&power.spell)
            && !self.tried.contains(&power.spell)
    }

    fn usable(&self, member: EntityId, power: &PowerView, now: u64) -> bool {
        let refused = self
            .refused
            .get(&(member, power.spell))
            .is_some_and(|t| now < t + CAST_REFUSED_TICKS);
        // The sheet's points, read the tick after the list; `affordable` of the
        // list goes stale between readings.
        let affordable = self.points.get(&member).is_some_and(|p| p.0 >= power.cost);
        !refused && affordable && power.blocked.is_none()
    }

    /// The cheapest healing power `member` knows: the Force points kept back.
    fn heal_reserve(&self, member: EntityId) -> i32 {
        self.lists
            .get(&member)
            .into_iter()
            .flatten()
            .filter(|p| self.is_heal(p))
            .map(|p| p.cost)
            .min()
            .unwrap_or(0)
    }

    fn points_of(&self, member: EntityId) -> i32 {
        self.points.get(&member).map_or(0, |p| p.0)
    }

    /// The heal `member` can pay for now, the cheapest first.
    fn heal_of(&self, member: EntityId, now: u64) -> Option<&PowerView> {
        self.lists
            .get(&member)?
            .iter()
            .filter(|p| self.is_heal(p) && self.usable(member, p, now))
            .min_by_key(|p| (p.cost, p.spell))
    }

    /// (route-v112) Whether `member` can pay for a heal out of points that
    /// are nearly full, so that they return while the party waits.
    fn heals_to_spare(&self, member: EntityId, now: u64) -> bool {
        self.heal_of(member, now).is_some()
            && self
                .points
                .get(&member)
                .is_some_and(|(has, most)| has * 100 >= most * SPARE_FORCE_PERCENT)
    }

    /// Whether someone knows a heal their Force points can ever pay for.
    fn someone_can_save_for_a_heal(&self) -> bool {
        self.lists.iter().any(|(m, list)| {
            list.iter()
                .any(|p| self.is_heal(p) && p.cost <= self.points.get(m).map_or(0, |x| x.1))
        })
    }
}

impl RoutePolicy {
    /// The queries of a tick that reads powers: each member's list, leader
    /// first, then the sheets of those who know one.
    pub(super) fn power_queries(&self, obs: &Observation<'_>, leader: EntityId) -> Vec<Query> {
        if self.powers.asked_at != Some(obs.snapshot.tick.0) {
            return Vec::new();
        }
        let mut out = vec![Query::Powers { owner: leader }];
        out.extend(
            obs.snapshot
                .control
                .party
                .iter()
                .filter(|m| **m != leader)
                .map(|m| Query::Powers { owner: *m }),
        );
        out.extend(
            self.powers
                .casters()
                .filter(|m| *m == leader || obs.snapshot.control.party.contains(m))
                .map(|actor| Query::CharacterSheet { actor }),
        );
        out
    }

    /// Reads the answers of [`Self::power_queries`], in request order.
    pub(super) fn read_power_answers(&mut self, obs: &Observation<'_>, leader: EntityId) {
        if self.powers.asked_at != Some(obs.snapshot.tick.0) {
            return;
        }
        let mut owners = vec![leader];
        owners.extend(
            obs.snapshot
                .control
                .party
                .iter()
                .copied()
                .filter(|m| *m != leader),
        );
        let mut owners = owners.into_iter();
        for res in obs.query_results {
            match res {
                QueryResult::Powers(list) => {
                    if let Some(owner) = owners.next() {
                        // A caster's sheet is wanted at once, not at the next reading.
                        if !list.is_empty() && !self.powers.points.contains_key(&owner) {
                            self.powers.next_read = 0;
                        }
                        self.powers.lists.insert(owner, list.clone());
                        self.note_barred_powers(owner, leader, obs.module.player, list);
                    }
                }
                QueryResult::CharacterSheet(Some(sheet)) => {
                    self.powers
                        .points
                        .insert(sheet.actor, (sheet.force_points, sheet.max_force_points));
                }
                _ => {}
            }
        }
    }

    /// (route-v150) Body gear that bars the player's protective powers: seed 13
    /// met the last fights of KotOR II in a flight suit, and its Speed and
    /// Valour were refused in every one of them.
    fn note_barred_powers(
        &mut self,
        owner: EntityId,
        leader: EntityId,
        player: EntityId,
        list: &[PowerView],
    ) {
        if owner != player {
            return;
        }
        if self.barred.is_some() {
            self.barred = Some(player);
        }
        let barred = list
            .iter()
            .any(|p| !p.hostile && p.blocked == Some(CastRefusal::ForbiddenEquipment));
        if let Some(body) = self.leader_body.filter(|_| barred && leader == player)
            && self.power_bars.insert(body) | self.barred.is_none()
        {
            self.barred = Some(player);
            self.armor_checked.retain(|(who, _)| *who != player);
        }
    }

    /// (route-v150) Whether this body gear would bar the powers of `actor`.
    pub(super) fn bars_powers(&self, actor: EntityId, body: i32) -> bool {
        self.barred == Some(actor) && self.power_bars.contains(&body)
    }

    /// What one event says about powers and rest.
    pub(super) fn observe_power_event(&mut self, ev: &CoreEvent, leader: EntityId, now: u64) {
        match ev {
            CoreEvent::EffectApplied {
                target,
                kind,
                spell,
                expires,
                duration,
                values,
                ..
            } if *spell >= 0 => {
                if *kind == EffectKind::Heal {
                    self.powers.heals.insert(*spell);
                    let points = values.first().copied().unwrap_or(0);
                    let best = self.powers.heal_points.entry(*spell).or_insert(0);
                    *best = points.max(*best);
                } else {
                    self.powers.others.insert(*spell);
                }
                match (duration, expires) {
                    (EffectDuration::Temporary, Some(end)) => {
                        // Its look ends long before it does: the longest counts.
                        let until = self.powers.active.entry((*target, *spell)).or_insert(0);
                        *until = end.0.max(*until);
                    }
                    (EffectDuration::Permanent, _) => {
                        self.powers.active.insert((*target, *spell), u64::MAX);
                    }
                    _ => {}
                }
            }
            CoreEvent::CastCompleted {
                caster,
                spell,
                force_points,
                ..
            } => {
                if let Some(p) = self.powers.points.get_mut(caster) {
                    p.0 = *force_points;
                }
                self.end_pending(*caster, *spell);
            }
            CoreEvent::CastFailed { caster, spell, .. } => self.end_pending(*caster, *spell),
            CoreEvent::LevelGained { .. } => self.powers.next_read = 0,
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(RejectReason::CannotCast(refusal)),
                ..
            } => {
                if let Some((caster, spell, _)) = self.powers.pending.take() {
                    self.powers.refused.insert((caster, spell), now);
                    if let CastRefusal::NotEnoughForcePoints { had, .. } = refusal
                        && let Some(p) = self.powers.points.get_mut(&caster)
                    {
                        p.0 = *had;
                    }
                }
            }
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(RejectReason::CannotRest(refusal)),
                ..
            } => match refusal {
                RestRefusal::NotInGame | RestRefusal::PartyDown => {
                    self.powers.rest_never = true;
                }
                RestRefusal::NoRestHere => self.powers.rest_no_area = true,
                _ => {}
            },
            CoreEvent::CommandResult {
                outcome:
                    CommandOutcome::Rejected(RejectReason::CannotUse(UseRefusal::ItemThisRound)),
                ..
            } => {
                self.free_item_next
                    .insert(leader, now + FREE_ITEM_RETRY_TICKS);
                self.last_healed_tick = None;
            }
            _ => {}
        }
    }

    fn end_pending(&mut self, caster: EntityId, spell: i32) {
        if self
            .powers
            .pending
            .is_some_and(|(c, s, _)| c == caster && s == spell)
        {
            self.powers.pending = None;
        }
    }

    /// A cast order still stands.
    fn cast_pending(&mut self, now: u64) -> bool {
        if self
            .powers
            .pending
            .is_some_and(|(_, _, t)| now >= t + CAST_ORDER_TICKS)
        {
            self.powers.pending = None;
        }
        self.powers.pending.is_some()
    }

    fn cast_decision(
        &mut self,
        (actor, power, target): (EntityId, i32, EntityId),
        queue: QueueMode,
        now: u64,
        code: &str,
        kind: &str,
    ) -> Decision {
        self.powers.pending = Some((actor, power, now));
        self.powers.tried.insert(power);
        Decision {
            queries: Vec::new(),
            commands: vec![CoreCommand::CastPower {
                actor,
                power,
                target,
                queue,
            }],
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation: format!("casting power row {power} at {target:?}"),
            }],
            candidates: Vec::new(),
            chosen_action: Some(ChosenAction {
                name: "cast_power".to_string(),
                target_node: None,
                entity_id: Some(target),
                command: None,
            }),
            goal: Some(GoalInfo {
                kind: kind.to_string(),
                target_node: None,
                entity_id: Some(target),
                summary: format!("cast power row {power}"),
            }),
        }
    }

    pub(super) fn hold(code: &str, kind: &str, summary: &str) -> Decision {
        Decision {
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation: summary.to_string(),
            }],
            goal: Some(GoalInfo {
                kind: kind.to_string(),
                target_node: None,
                entity_id: None,
                summary: summary.to_string(),
            }),
            ..Decision::default()
        }
    }

    /// (route-v111) `dec`, a wait, with the order that ends a walk of the
    /// leader still under way: it walked on while the party rested, into the
    /// next fight at a tenth of its hit points (KotOR II's palace).
    fn standing(f: &Frame<'_>, mut dec: Decision) -> Decision {
        let entities = &f.obs.snapshot.entities;
        let leader = entities.iter().find(|e| e.id == f.leader);
        if let Some(e) = leader.filter(|e| e.target.is_some()) {
            dec.commands.push(CoreCommand::MoveIntent {
                entity: f.leader,
                target: e.position,
            });
        }
        dec
    }

    /// The living member with the lowest share of hit points under `percent`.
    fn most_hurt(f: &Frame<'_>, percent: i32) -> Option<EntityId> {
        f.member_statuses
            .iter()
            .filter(|(id, _)| **id == f.leader || f.obs.snapshot.control.party.contains(id))
            .map(|(_, s)| *s)
            .filter(|s| s.alive && s.max_hp > 0 && s.current_hp * 100 < s.max_hp * percent)
            .min_by_key(|s| (s.current_hp * 100 / s.max_hp, s.actor))
            .map(|s| s.actor)
    }

    /// (route-v73) The plan asks the party to regenerate and it still has to.
    pub(super) fn recovering(&self, f: &Frame<'_>) -> bool {
        self.hurt_for_plan(f) || self.force_wanted(f).is_some()
    }

    /// Somebody has fewer hit points than the plan's `@wait` asks for.
    fn hurt_for_plan(&self, f: &Frame<'_>) -> bool {
        self.plan_wait_percent()
            .is_some_and(|wait| Self::most_hurt(f, wait).is_some())
    }

    /// Out of a fight: the party is hurt and no hostile is near, so it rests:
    /// `Rest` if the core allows it, a healing power otherwise (the lead goes
    /// to whoever casts it, and back to the player afterwards), a wait for
    /// Force points within a budget when no healing item is left.
    pub(super) fn rule_rest(&mut self, f: &Frame<'_>, fight: &Fight<'_>) -> Option<Decision> {
        let obs = f.obs;
        let now = obs.snapshot.tick.0;
        let party = &obs.snapshot.control.party;
        let party_fights = obs
            .snapshot
            .entities
            .iter()
            .any(|e| e.in_combat && !e.dead && party.contains(&e.id));
        // (route-v73) The combat flag outlives the fight by 8 s. A party that
        // has to recover stands through that too, or it walks into the next
        // fight meanwhile.
        let over = fight.engaged.is_empty() && self.recovering(f);
        // (route-v135) Nor while a living creature shoots at the party that no
        // fight rule may take on (`@spare`): the party stood resting on
        // Korriban while three droids shot its leader down.
        if fight.under_fire
            || self.hit_by_spared(obs)
            || (!over && (fight.in_combat || party_fights))
            || self.in_opening_module()
            || self.heal_held(obs)
        {
            return None;
        }
        let hostile_within = |mm: u64| fight.hostiles.iter().any(|h| h.distance_mm <= mm);
        // (route-v41) `@wait:N`: the content's regeneration heals for free.
        // (route-v50) Out of a fight it waits with idle hostiles farther than
        // REGEN_CLEAR_MM (KotOR II's Peragus: dormant droids in every room).
        let hurt_here = self
            .hurt_by_world_at
            .is_some_and(|t| now.saturating_sub(t) <= WORLD_HURT_TICKS);
        // (route-v92) One with a wall or a floor between does not count: it
        // sees nobody either (the guards on the gallery of an arena). If it
        // comes, the fight ends the wait.
        let idle_near = fight
            .hostiles
            .iter()
            .any(|h| h.distance_mm <= REGEN_CLEAR_MM && h.line_of_sight != Some(false));
        // (route-v112) Full Force points do nothing for a party that waits: a
        // heal comes first, and the points come back during the wait.
        let mut rest_percent = REST_PERCENT.max(self.plan_heal_percent().unwrap_or(0));
        // (route-v119) A plan that asks for the wait heals where it waits: an
        // idle hostile farther off, or behind a wall, hinders neither. (The
        // lead went to the player to heal, an idle one stood within
        // REST_CLEAR_MM of where the player was, and the wait went on to the
        // budget's end with every Force point unspent.)
        let recovering = self.recovering(f);
        let hostile_near = if recovering {
            idle_near
        } else {
            hostile_within(REST_CLEAR_MM)
        };
        let spare_heal = !hostile_near
            && self.hurt_for_plan(f)
            && party.iter().any(|m| self.powers.heals_to_spare(*m, now));
        if spare_heal {
            rest_percent = rest_percent.max(self.plan_wait_percent().unwrap_or(0));
        }
        if recovering && !idle_near && !spare_heal && !hurt_here {
            // (route-v185) Force points that come back are progress too.
            let force = self.force_wanted(f).unwrap_or(0);
            let hp: i32 = f
                .member_statuses
                .iter()
                .filter(|(id, s)| s.alive && (**id == f.leader || party.contains(id)))
                .map(|(_, s)| s.current_hp)
                .sum::<i32>()
                + force;
            if hp != self.powers.regen_best || now > self.powers.regen_held_at.saturating_add(1) {
                // A rise, or a new start after a fall.
                self.powers.regen_best = hp;
                self.powers.regen_since = now;
            }
            if now.saturating_sub(self.powers.regen_since) <= REGEN_STALL_TICKS {
                if self.powers.regen_held_at != now {
                    self.powers.regen_held_at = now;
                    if let Some(g) = self.goals.as_mut() {
                        g.hold_clock();
                    }
                }
                self.active_intent = None;
                // (route-v168) With plenty of medpacs the wait of a leader who
                // is alone is short: the heal rule came after this one and had
                // no turn.
                if self.plenty_alone(obs)
                    && let Some(heal) = self.rule_emergency_heal(f)
                {
                    return Some(heal);
                }
                return Some(Self::standing(
                    f,
                    Self::hold(
                        "rest_wait_regen",
                        "rest",
                        "waiting for the party to regenerate",
                    ),
                ));
            }
            self.powers.regen_gave_up = true;
        }
        if hostile_near {
            return None;
        }
        let Some(hurt) = Self::most_hurt(f, rest_percent) else {
            let player = obs.module.player;
            if self.powers.lead_taken
                && f.leader != player
                && party.contains(&player)
                && f.member_statuses.get(&player).is_some_and(|s| s.alive)
            {
                self.powers.lead_taken = false;
                return Some(Decision {
                    commands: vec![CoreCommand::SetLeader { actor: player }],
                    ..Self::hold("rest_lead_back", "rest", "the player leads again")
                });
            }
            return None;
        };
        if !self.powers.rest_never && !self.powers.rest_no_area && now >= self.powers.rest_retry_at
        {
            self.powers.rest_retry_at = now + REST_RETRY_TICKS;
            return Some(Decision {
                commands: vec![CoreCommand::Rest],
                ..Self::hold("rest", "rest", "the party rests")
            });
        }
        if self.cast_pending(now)
            || f.leader_status
                .and_then(|s| s.current_action.as_ref())
                .is_some_and(|a| a.kind == ActionKind::Cast)
        {
            return Some(Self::hold("rest_cast_runs", "rest", "a healing cast runs"));
        }
        let mut members = vec![f.leader];
        members.extend(party.iter().copied().filter(|m| *m != f.leader));
        members.retain(|m| f.member_statuses.get(m).is_some_and(|s| s.alive));
        let cast = members.iter().find_map(|m| {
            let list = self.powers.lists.get(m)?;
            let heal = self.powers.heal_of(*m, now).map(|p| p.spell);
            let trial = || {
                list.iter()
                    .find(|p| self.powers.is_unknown(p) && self.powers.usable(*m, p, now))
                    .map(|p| p.spell)
            };
            heal.or_else(trial).map(|spell| (*m, spell))
        });
        if let Some((caster, spell)) = cast {
            self.active_intent = None;
            if caster != f.leader {
                self.powers.lead_taken = true;
                return Some(Decision {
                    commands: vec![CoreCommand::SetLeader { actor: caster }],
                    ..Self::hold("rest_take_lead", "rest", "a caster takes the lead")
                });
            }
            return Some(self.cast_decision(
                (caster, spell, hurt),
                QueueMode::Replace,
                now,
                "rest_cast",
                "rest",
            ));
        }
        if Self::most_hurt(f, REST_WAIT_PERCENT).is_some()
            && self.heal_units == 0
            && self.powers.someone_can_save_for_a_heal()
            && self.powers.rest_waited < REST_WAIT_TICKS
        {
            self.powers.rest_waited += 1;
            return Some(Self::standing(
                f,
                Self::hold(
                    "rest_wait_force",
                    "rest",
                    "waiting for Force points to heal",
                ),
            ));
        }
        None
    }

    /// (route-v137) Whether `who` lost more than [`OUTPACED_HEALS`] casts of
    /// `spell` heal within the last round. Such a heal only puts the end off,
    /// and it takes the place of the attacks that could bring it (a medpac does
    /// not): on Korriban the leader cast one for 26 points four times on end
    /// under three foes that took about 100 a round, and struck once.
    fn heal_cast_is_outpaced(&self, who: EntityId, spell: i32, now: u64) -> bool {
        let Some(points) = self.powers.heal_points.get(&spell).filter(|p| **p > 0) else {
            return false;
        };
        self.lost_within_a_round(who, now) > OUTPACED_HEALS * points
    }

    /// The hit points `who` lost within the last round.
    fn lost_within_a_round(&self, who: EntityId, now: u64) -> i32 {
        self.recent_hits
            .get(&who)
            .into_iter()
            .flatten()
            .filter(|(t, _)| t.saturating_add(FREE_ITEM_ROUND_TICKS) > now)
            .map(|(_, amount)| *amount)
            .sum()
    }

    /// In a fight the leader casts: a heal when someone is low and no item
    /// healed them, a lasting power on itself against a real fight, a hostile
    /// power at the target. Force points for a heal are kept back. Other
    /// members run on the content's AI while they follow, which casts for them.
    pub(super) fn rule_cast_in_fight(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let leader = f.leader;
        let now = f.obs.snapshot.tick.0;
        if fight.engaged.is_empty() {
            self.powers.fight_casts.clear();
        }
        if self
            .powers
            .lists
            .get(&leader)
            .is_none_or(std::vec::Vec::is_empty)
        {
            return None;
        }
        if self.cast_pending(now) {
            return (!fight.engaged.is_empty())
                .then(|| Self::hold("cast_order_stands", "combat", "a cast order stands"));
        }
        let committed = f
            .leader_status
            .and_then(|s| s.current_action.as_ref())
            .is_some_and(|a| a.phase == ActionPhase::Committed);
        if committed || (fight.engaged.is_empty() && !fight.in_combat) {
            return None;
        }
        // (route-v129) An order waits for what the leader is doing. That is
        // right behind an attack, not behind a walk begun before the foes
        // came: the leader walked on to a far container for 2400 ticks,
        // through the whole of KotOR II's laigrek nest, with a cast waiting.
        let walks = f
            .leader_status
            .and_then(|s| s.current_action.as_ref())
            .is_some_and(|a| matches!(a.kind, ActionKind::Interact | ActionKind::MoveTo));
        let queue = if walks {
            QueueMode::Replace
        } else {
            QueueMode::Order
        };

        // A heal: the leader under its trigger, or a member under its own.
        let leader_low = f.leader_status.is_some_and(|s| {
            s.current_hp < self.heal_below(leader, s, now)
                && !self
                    .min_hp_guarded
                    .get(&leader)
                    .is_some_and(|t| t.saturating_add(GUARD_MEMORY_TICKS) > now)
        });
        let needy = if leader_low {
            Some(leader)
        } else {
            Self::most_hurt(f, MEMBER_HEAL_PERCENT)
        };
        if let Some(who) = needy.filter(|_| !self.heal_held(f.obs))
            && let Some(spell) = self.powers.heal_of(leader, now).map(|p| p.spell)
            && !self.heal_cast_is_outpaced(who, spell, now)
        {
            return Some(self.cast_decision((leader, spell, who), queue, now, "cast_heal", "heal"));
        }

        // Only a fight worth the points: more than one, or a tough one.
        let target = self.pick_hostile(&fight.in_sight)?;
        let worth = fight.engaged.len() >= 2
            || self
                .hostile_max_hp
                .get(&target.target)
                .is_none_or(|hp| *hp >= TOUGH_FOE_HP);
        if !worth {
            return None;
        }
        let points = self.powers.points_of(leader);
        let reserve = self.powers.heal_reserve(leader);
        let list = self.powers.lists.get(&leader)?;
        let spare = |p: &PowerView| points - p.cost >= reserve;
        // (route-v146) Under blows each of these costs a round of attacks:
        // on KotOR II's Malachor the leader cast a dozen with three beasts on
        // it and struck first after seven rounds. Two then, the dearest
        // first; what costs no points (a form) takes no time either.
        let under_blows = f.leader_status.is_some_and(|s| {
            self.lost_within_a_round(leader, now) * 100 >= s.max_hp * UNDER_BLOWS_PERCENT
        });
        // (route-v183) One cast in this fight whose effect has run out: the
        // fight for the academy of KotOR II's Malachor lasts 140 seconds, the
        // powers 20 to 36, and its strongest foes come last.
        let runs = |p: &PowerView| {
            let end = self.powers.active.get(&(leader, p.spell));
            end.is_some_and(|end| now < *end)
        };
        let lapsed = |p: &PowerView| {
            p.cost > 0 && self.powers.active.contains_key(&(leader, p.spell)) && !runs(p)
        };
        let cast_so_far = list
            .iter()
            .filter(|p| !p.hostile && p.cost > 0 && !self.powers.is_heal(p))
            .filter(|p| self.powers.fight_casts.contains_key(&p.spell) && !lapsed(p))
            .count();
        // (route-v150) Of one line only the furthest: Resist Energy after its
        // better form cost 20 points and did nothing.
        let outdone = |p: &PowerView| {
            list.iter().any(|q| {
                q.line == p.line
                    && q.tier > p.tier
                    && q.blocked.is_none()
                    && (self.powers.fight_casts.contains_key(&q.spell)
                        || self.powers.usable(leader, q, now) && spare(q))
            }) || GIVEN_BY_IT.contains(&p.label.as_str())
                && list.iter().any(|q| {
                    q.label == GIVES_ALL
                        && (runs(q) || self.powers.usable(leader, q, now) && spare(q))
                })
        };
        let buff = list
            .iter()
            .filter(|p| !p.hostile && !self.powers.is_heal(p) && !for_talks(p))
            .filter(|p| !outdone(p))
            .filter(|p| !under_blows || p.cost == 0 || cast_so_far < BUFFS_UNDER_BLOWS)
            .filter(|p| self.powers.others.contains(&p.spell) || self.powers.is_unknown(p))
            .filter(|p| self.powers.usable(leader, p, now) && spare(p))
            .filter(|p| !self.powers.fight_casts.contains_key(&p.spell) || lapsed(p))
            .filter(|p| !runs(p))
            .min_by_key(|p| (if under_blows { -p.cost } else { p.cost }, p.spell))
            .map(|p| p.spell);
        if let Some(spell) = buff {
            *self.powers.fight_casts.entry(spell).or_default() += 1;
            return Some(self.cast_decision(
                (leader, spell, leader),
                queue,
                now,
                "cast_buff",
                "combat",
            ));
        }
        if self.powers.withstands(target.target) {
            return None;
        }
        // (route-v183) The points to renew the dearest of them are kept.
        let renewal = list
            .iter()
            .filter(|p| !p.hostile && p.blocked.is_none() && p.cost > 0)
            .filter(|p| self.powers.fight_casts.contains_key(&p.spell))
            .filter(|p| self.powers.active.contains_key(&(leader, p.spell)))
            .map(|p| p.cost)
            .max()
            .unwrap_or(0);
        let spare = |p: &PowerView| points - p.cost >= reserve + renewal;
        // Least cast in this fight first, so one that is resisted does not
        // take every round; then the dearest.
        let distance = i64::try_from(target.distance_mm).unwrap_or(i64::MAX);
        let attack = list
            .iter()
            .filter(|p| p.hostile && self.powers.usable(leader, p, now) && spare(p))
            .filter(|p| p.range_mm.is_none_or(|r| distance <= r))
            .min_by_key(|p| {
                (
                    self.powers.fight_casts.get(&p.spell).copied().unwrap_or(0),
                    std::cmp::Reverse(p.cost),
                    p.spell,
                )
            })
            .map(|p| p.spell)?;
        *self.powers.fight_casts.entry(attack).or_default() += 1;
        let at = target.target;
        Some(self.cast_decision((leader, attack, at), queue, now, "cast_hostile", "combat"))
    }
}
