// SPDX-License-Identifier: GPL-3.0-or-later

//! Fighting: picking hostiles, attack orders, grenades and the waits around a fight.

use super::*;

/// (route-v88) The share of an attack a shield must take before the leader
/// changes weapons for it.
const SOAKED_PERCENT: u32 = 50;

impl RoutePolicy {
    /// What is hostile and who is fighting, once the leader's state is known.
    pub(super) fn size_up_fight<'a>(&mut self, f: &Frame<'a>) -> Fight<'a> {
        let obs = f.obs;
        let leader = f.leader;
        let leader_affordances = &f.leader_affordances;
        // Priority 6: Active combat
        // Fight what is hostile now, whatever made it so (a creature that was
        // neutral when first seen, one made at run time). Hostiles in line of
        // sight come first; while the leader is in combat, one that is not in
        // sight is pursued too (ranged attackers shoot from beyond the eye
        // test).
        let in_combat = obs
            .snapshot
            .entities
            .iter()
            .any(|e| e.id == leader && e.in_combat);
        let hostiles = self.hostile_candidates(obs, leader_affordances);
        self.hostile_ids
            .extend(hostiles.iter().map(|aff| aff.target));
        // A hostile that stands still far away and is not fighting anyone is
        // not engaged: it is left for the hunt at the end of the list, after
        // the chain objects (a creature that waits on a script is killed by
        // that script, and shooting at it from afar wastes the rounds).
        let ally_fight = self.ally_fights(obs, leader_affordances);
        // (route-v73) A hurt party under the plan's `@wait` picks no fight
        // with a foe that stands idle beyond the clear radius.
        let recovering = self.recovering(f);
        let engaged: Vec<&Affordance> = hostiles
            .iter()
            .copied()
            .filter(|aff| !(recovering && self.stands_idle_afar(obs, aff)))
            .filter(|aff| self.is_engaged(obs, aff, ally_fight, in_combat))
            .filter(|aff| self.may_attack(obs, leader, aff.target))
            .collect();
        let in_sight: Vec<&Affordance> = engaged
            .iter()
            .copied()
            .filter(|aff| aff.line_of_sight == Some(true))
            .collect();
        let under_fire = hostiles.iter().any(|h| {
            !(recovering && self.stands_idle_afar(obs, h))
                && obs
                    .snapshot
                    .entities
                    .iter()
                    .any(|e| e.id == h.target && e.in_combat)
        });
        if in_combat && !engaged.is_empty() && self.transition_walk {
            self.walk_cut_short();
        }
        // (route-v28) A hint try cut short by a fight the leader is in does not
        // count: the fight rules come first and take the leader off its errand.
        if in_combat
            && !engaged.is_empty()
            && let Some(g) = self.goals.as_mut()
        {
            g.hint_tries.clear();
        }
        Fight {
            in_combat,
            hostiles,
            ally_fight,
            engaged,
            in_sight,
            under_fire,
        }
    }

    /// The place to throw a grenade at: the middle of a group of at least
    /// [`GRENADE_GROUP`] engaged hostiles standing within [`GRENADE_RADIUS_MM`]
    /// of one that is in sight, between [`GRENADE_MIN_MM`] (route-v26: 4.5 m, was 8 m) and
    /// [`GRENADE_RANGE_MM`] from the leader, with no party member within
    /// [`GRENADE_SAFE_MM`] of it (policy v9). The group with the most members
    /// wins; ties go to the nearest. The grenade is aimed at the floor, not at
    /// a creature: a creature that runs at the leader would carry the blast
    /// with it (the first sweep of 69d: a thrown-at creature closed in during
    /// the 90 ticks of the throw and the leader took its own grenade).
    pub(super) fn grenade_target(
        obs: &Observation<'_>,
        leader: EntityId,
        engaged: &[&Affordance],
        in_sight: &[&Affordance],
    ) -> Option<Position> {
        let pos = |id: EntityId| {
            obs.snapshot
                .entities
                .iter()
                .find(|e| e.id == id && !e.dead)
                .map(|e| e.position)
        };
        let dist2 = |a: Position, b: Position| {
            let dx = a.x_mm - b.x_mm;
            let dy = a.y_mm - b.y_mm;
            dx * dx + dy * dy
        };
        let radius2 = GRENADE_RADIUS_MM * GRENADE_RADIUS_MM;
        let safe2 = GRENADE_SAFE_MM * GRENADE_SAFE_MM;
        let min2 = GRENADE_MIN_MM * GRENADE_MIN_MM;
        let range2 = GRENADE_RANGE_MM * GRENADE_RANGE_MM;
        let leader_at = pos(leader)?;
        let mut best: Option<(usize, i64, Position)> = None;
        for aff in in_sight {
            let Some(at) = pos(aff.target) else {
                continue;
            };
            let group: Vec<Position> = engaged
                .iter()
                .filter_map(|o| pos(o.target))
                .filter(|p| dist2(*p, at) <= radius2)
                .collect();
            if group.len() < GRENADE_GROUP {
                continue;
            }
            let n = group.len() as i64;
            let centre = Position::new(
                group.iter().map(|p| p.x_mm).sum::<i64>() / n,
                group.iter().map(|p| p.y_mm).sum::<i64>() / n,
                group.iter().map(|p| p.z_mm).sum::<i64>() / n,
            );
            let away = dist2(leader_at, centre);
            if !(min2..=range2).contains(&away) {
                continue;
            }
            let friendly_near = obs
                .snapshot
                .control
                .party
                .iter()
                .filter_map(|m| pos(*m))
                .any(|p| dist2(p, centre) <= safe2);
            if friendly_near {
                continue;
            }
            if best.is_none_or(|(m, d, _)| group.len() > m || (group.len() == m && away < d)) {
                best = Some((group.len(), away, centre));
            }
        }
        best.map(|(_, _, centre)| centre)
            .or_else(|| Self::grenade_past(obs, leader_at, engaged, in_sight))
    }

    /// (route-v94) Where a grenade reaches [`GRENADE_GROUP`] foes or more
    /// though the middle of them is too near a friend or the thrower: a place
    /// beside or behind the group. The most foes win, then the place nearest
    /// to the middle.
    fn grenade_past(
        obs: &Observation<'_>,
        leader_at: Position,
        engaged: &[&Affordance],
        in_sight: &[&Affordance],
    ) -> Option<Position> {
        /// Sixteen directions, in thousandths.
        const AROUND: [(i64, i64); 16] = [
            (1000, 0),
            (924, 383),
            (707, 707),
            (383, 924),
            (0, 1000),
            (-383, 924),
            (-707, 707),
            (-924, 383),
            (-1000, 0),
            (-924, -383),
            (-707, -707),
            (-383, -924),
            (0, -1000),
            (383, -924),
            (707, -707),
            (924, -383),
        ];
        let pos = |id: EntityId| {
            obs.snapshot
                .entities
                .iter()
                .find(|e| e.id == id && !e.dead)
                .map(|e| e.position)
        };
        let dist2 = |a: Position, b: Position| {
            let (dx, dy) = (a.x_mm - b.x_mm, a.y_mm - b.y_mm);
            dx * dx + dy * dy
        };
        let friends: Vec<Position> = obs
            .snapshot
            .control
            .party
            .iter()
            .filter_map(|m| pos(*m))
            .collect();
        // Half a metre inside the blast: they move while it flies.
        let reach = (GRENADE_RADIUS_MM - 500) * (GRENADE_RADIUS_MM - 500);
        let mut best: Option<(std::cmp::Reverse<usize>, i64, Position)> = None;
        for aff in in_sight {
            let Some(at) = pos(aff.target) else {
                continue;
            };
            for shift in [0, 1_000, 2_000, 3_000] {
                for (dx, dy) in AROUND {
                    let place = Position::new(
                        at.x_mm + dx * shift / 1000,
                        at.y_mm + dy * shift / 1000,
                        at.z_mm,
                    );
                    let away = dist2(leader_at, place);
                    if !(GRENADE_MIN_MM * GRENADE_MIN_MM..=GRENADE_RANGE_MM * GRENADE_RANGE_MM)
                        .contains(&away)
                        || friends
                            .iter()
                            .any(|p| dist2(*p, place) <= GRENADE_SAFE_MM * GRENADE_SAFE_MM)
                    {
                        continue;
                    }
                    let hit = engaged
                        .iter()
                        .filter_map(|o| pos(o.target))
                        .filter(|p| dist2(*p, place) <= reach)
                        .count();
                    let rank = (std::cmp::Reverse(hit), shift, place);
                    if hit >= GRENADE_GROUP
                        && best.is_none_or(|(h, s, _)| (rank.0, rank.1) < (h, s))
                    {
                        best = Some(rank);
                    }
                }
            }
        }
        best.map(|(_, _, place)| place)
    }

    /// (route-v56) Where a lone bursting creature in sight floats, when it is
    /// farther from the leader than its reach plus a metre and at least
    /// [`GRENADE_MIN_MM`], within [`GRENADE_RANGE_MM`], and no party member
    /// stands within [`GRENADE_SAFE_MM`] of it or inside its reach. The
    /// nearest such creature.
    pub(super) fn burst_grenade_target(
        &self,
        obs: &Observation<'_>,
        leader: EntityId,
        in_sight: &[&Affordance],
    ) -> Option<Position> {
        let pos = |id: EntityId| {
            obs.snapshot
                .entities
                .iter()
                .find(|e| e.id == id && !e.dead)
                .map(|e| e.position)
        };
        let dist = |a: Position, b: Position| {
            let (dx, dy) = (a.x_mm - b.x_mm, a.y_mm - b.y_mm);
            (dx * dx + dy * dy).isqrt()
        };
        let leader_at = pos(leader)?;
        // A mine the leader has no answer about is taken: an answer that
        // says it is out of sight leaves it.
        obs.snapshot
            .entities
            .iter()
            .filter(|e| !e.dead)
            .filter(|e| {
                in_sight
                    .iter()
                    .find(|a| a.target == e.id)
                    .is_none_or(|a| a.line_of_sight != Some(false))
            })
            .filter_map(|e| {
                let reach = i64::from(self.burst_reach(obs, e.id)?);
                let at = e.position;
                let away = dist(leader_at, at);
                // Beyond its reach by a metre: the step away keeps the
                // leader at reach + margin, so that is no condition.
                let clear = reach + 1_000;
                if away <= clear.max(GRENADE_MIN_MM) || away > GRENADE_RANGE_MM {
                    return None;
                }
                let friend_near = obs
                    .snapshot
                    .control
                    .party
                    .iter()
                    .filter_map(|m| pos(*m))
                    .any(|p| dist(p, at) <= GRENADE_SAFE_MM.max(clear));
                (!friend_near).then_some((away, at))
            })
            .min_by_key(|(away, _)| *away)
            .map(|(_, at)| at)
    }

    /// A pack item that is thrown (a hostile power): usable, cast on a creature
    /// and not on oneself (a hostile power), by the options read so far.
    /// (route-v94) Of several, the one worth most against this kind of foe.
    pub(super) fn grenade_item(&self, items: &[&ItemView], kind: &str) -> Option<(ItemId, i32)> {
        items
            .iter()
            .filter(|it| it.usable)
            .filter(|it| {
                self.cached_item_options.get(&it.item).is_some_and(|o| {
                    o.use_category == ItemUseCategory::Other
                        && o.legal_target_kinds.creature
                        && !o.legal_target_kinds.self_target
                })
            })
            .map(|it| {
                let power = self
                    .cached_item_options
                    .get(&it.item)
                    .and_then(|o| o.activation_power)
                    .unwrap_or(-1);
                (it.item, power)
            })
            .min_by_key(|(item, power)| {
                (std::cmp::Reverse(self.foe_notes.worth(*power, kind)), *item)
            })
    }

    /// Living hostile creatures the leader could attack now, nearest first
    /// (in sight before out of sight), minus those an approach failed on
    /// since the world last changed.
    pub(super) fn hostile_candidates<'a>(
        &self,
        obs: &Observation<'_>,
        affordances: &[&'a Affordance],
    ) -> Vec<&'a Affordance> {
        let mut out: Vec<&'a Affordance> = affordances
            .iter()
            .copied()
            .filter(|aff| {
                aff.kind == EntityKind::Creature
                    && (aff.hostile == Some(true) || aff.action == Some(DefaultAction::Attack))
                    && aff.unavailable.is_none()
                    && !self.hostile_blocked(aff.target, obs.snapshot.tick.0)
                    && !self.goal_spares(obs, aff.target)
                    && !obs
                        .snapshot
                        .entities
                        .iter()
                        .any(|e| e.id == aff.target && e.dead)
            })
            .collect();
        out.sort_by_key(|aff| (aff.line_of_sight != Some(true), aff.distance_mm, aff.target));
        out
    }

    /// (route-v73) A hostile beyond [`powers::REGEN_CLEAR_MM`] that neither fights nor
    /// hit the party lately.
    fn stands_idle_afar(&self, obs: &Observation<'_>, aff: &Affordance) -> bool {
        let now = obs.snapshot.tick.0;
        // (route-v151) One out of sight counts from nearby, and with its
        // combat flag up: it heard the fight and did not come. The party
        // walked into its room half healed, and into the next three.
        let unseen = aff.line_of_sight == Some(false) && aff.distance_mm > CLOSE_DISTANCE_MM;
        (unseen || aff.distance_mm > powers::REGEN_CLEAR_MM)
            && !self
                .attacked_by
                .get(&aff.target)
                .is_some_and(|t| t.saturating_add(ATTACKED_MEMORY_TICKS) > now)
            && (unseen
                || !obs
                    .snapshot
                    .entities
                    .iter()
                    .any(|e| e.id == aff.target && e.in_combat))
    }

    /// (route-v49) Whether a creature that hit a party member within
    /// [`ATTACKED_MEMORY_TICKS`] is still alive.
    pub(super) fn hit_by_living(&self, obs: &Observation<'_>) -> bool {
        let now = obs.snapshot.tick.0;
        self.attacked_by.iter().any(|(id, at)| {
            at.saturating_add(ATTACKED_MEMORY_TICKS) > now
                && obs.snapshot.entities.iter().any(|e| e.id == *id && !e.dead)
        })
    }

    /// (route-v135) As [`Self::hit_by_living`], by one the plan spares: no
    /// fight rule answers it.
    pub(super) fn hit_by_spared(&self, obs: &Observation<'_>) -> bool {
        let now = obs.snapshot.tick.0;
        self.attacked_by.iter().any(|(id, at)| {
            at.saturating_add(ATTACKED_MEMORY_TICKS) > now
                && obs.snapshot.entities.iter().any(|e| e.id == *id && !e.dead)
                && self.goal_spares(obs, *id)
        })
    }

    /// Whether a hostile asks for a fight now: it is fighting (its combat flag
    /// is up) or it is close.
    pub(super) fn is_engaged(
        &self,
        obs: &Observation<'_>,
        aff: &Affordance,
        ally_fight: bool,
        leader_in_combat: bool,
    ) -> bool {
        let now = obs.snapshot.tick.0;
        let hit_us = self
            .attacked_by
            .get(&aff.target)
            .is_some_and(|t| t.saturating_add(ATTACKED_MEMORY_TICKS) > now);
        if ally_fight {
            return hit_us || aff.distance_mm <= CLOSE_DISTANCE_MM;
        }
        // (route-v155) Where the party stays, whoever fights is fought,
        // however far off: the fight of others never ended by itself.
        if leader_in_combat
            && self.goal_stays(&obs.module.module)
            && obs
                .snapshot
                .entities
                .iter()
                .any(|e| e.id == aff.target && e.in_combat && !e.dead)
        {
            return true;
        }
        // (route-v43) A hostile far off that has not hit the party is not in
        // this fight, whatever it is doing: chasing such ones made the Lower
        // Sewers one fight from end to end (pursuits at 60 to 120 m), with no
        // gap to heal. It is left for the hunt (`rule_hunt_when_stalled`).
        if aff.distance_mm > PURSUE_MAX_MM && !hit_us {
            return false;
        }
        // A hostile with few hit points is fought wherever it stands; a tough
        // one that is far, not fighting and has not hit the leader is left for
        // the hunt (or to come on its own), so the leader does not wake it from
        // afar. Its hit points are not known for a tick after it is first seen.
        let light = self
            .hostile_max_hp
            .get(&aff.target)
            .is_some_and(|hp| *hp < TOUGH_FOE_HP);
        aff.distance_mm <= ENGAGE_DISTANCE_MM
            || light
            || (leader_in_combat && !self.hostile_max_hp.contains_key(&aff.target))
            || hit_us
            || obs
                .snapshot
                .entities
                .iter()
                .any(|e| e.id == aff.target && e.in_combat)
    }

    /// Whether a creature that is neither hostile nor in the party is fighting:
    /// an ally (a repaired droid, a rescued prisoner) that is taking care of
    /// its enemies, which the leader should leave to it while the hold budget
    /// lasts.
    pub(super) fn ally_fights(&self, obs: &Observation<'_>, affordances: &[&Affordance]) -> bool {
        // (route-v155) A module the party stays in is cleared: it joins in.
        if self.ally_hold_ticks >= ALLY_HOLD_TICKS || self.goal_stays(&obs.module.module) {
            return false;
        }
        if obs.snapshot.tick.0 < self.ally_grace_until
            && affordances.iter().any(|aff| {
                aff.kind == EntityKind::Creature
                    && (aff.hostile == Some(true) || aff.action == Some(DefaultAction::Attack))
                    && aff.distance_mm <= GRACE_HOSTILE_MM
                    && !obs
                        .snapshot
                        .entities
                        .iter()
                        .any(|e| e.id == aff.target && e.dead)
            })
        {
            return true;
        }
        affordances.iter().any(|aff| {
            aff.kind == EntityKind::Creature
                && aff.hostile != Some(true)
                && aff.action != Some(DefaultAction::Attack)
                && !obs.snapshot.control.party.contains(&aff.target)
                && obs
                    .snapshot
                    .entities
                    .iter()
                    .any(|e| e.id == aff.target && e.in_combat && !e.dead)
        })
    }

    /// (route-v101) Notes a creature outside the party that healed another
    /// one: KotOR II's repair droids gave their commander back all that two
    /// party members took from it, for as long as the run lasted.
    pub(super) fn note_mender(&mut self, ev: &CoreEvent, party: &[EntityId]) {
        if let CoreEvent::EffectApplied {
            target,
            kind: cotoroid_protocol::EffectKind::Heal,
            creator: Some(by),
            ..
        } = ev
            && by != target
            && !party.contains(by)
            && !party.contains(target)
        {
            self.menders.insert(*by);
        }
    }

    /// The target to fight: a foe in sight that heals the others (route-v101),
    /// else the one already being fought if it is still a
    /// candidate (so the bot does not turn around while walking), else the
    /// first of the sorted list.
    pub(super) fn pick_hostile<'a>(&self, candidates: &[&'a Affordance]) -> Option<&'a Affordance> {
        // (route-v50) While a bash is under way, a hostile out of sight is not
        // picked by any rule: bashing puts the leader in combat, and a light
        // foe behind the very door was chased instead (KotOR II's medical
        // bay), each order cutting the bash short.
        if self.bash_focus {
            let visible: Vec<&'a Affordance> = candidates
                .iter()
                .copied()
                .filter(|a| a.line_of_sight == Some(true))
                .collect();
            return self.pick_hostile_among(&visible);
        }
        self.pick_hostile_among(candidates)
    }

    fn pick_hostile_among<'a>(&self, candidates: &[&'a Affordance]) -> Option<&'a Affordance> {
        if let Some(mender) = candidates
            .iter()
            .find(|a| a.line_of_sight == Some(true) && self.menders.contains(&a.target))
        {
            return Some(mender);
        }
        if let Some(intent) = &self.active_intent
            && intent.command_name == "attack"
            && let Some(current) = candidates.iter().find(|a| a.target == intent.target)
        {
            if let Some(bane) = self.bane(candidates, current) {
                return Some(bane);
            }
            // (route-v181) Not for one the fight would be turned back from at
            // once (`bane`): the two rules passed the leader from foe to foe every
            // tick, and no blow was struck for twenty seconds.
            let sooner = self
                .much_sooner(candidates, current)
                .filter(|s| self.bane(candidates, s).is_none());
            return Some(sooner.unwrap_or(current));
        }
        self.weakest_of_many(candidates)
            .or_else(|| candidates.first().copied())
    }

    /// (route-v168) A foe beside the leader that has hurt the party
    /// [`BANE_TIMES`] times as much, for its hit points, as the one fought. In a
    /// tomb on Korriban one great beast did three quarters of the damage while
    /// the leader felled the small ones around it.
    fn bane<'a>(
        &self,
        candidates: &[&'a Affordance],
        current: &Affordance,
    ) -> Option<&'a Affordance> {
        let worth = |who: EntityId| {
            let dealt = self.foe_dealt.get(&who).copied().unwrap_or(0);
            let hp = i64::from(*self.hostile_max_hp.get(&who)?).max(1);
            Some((dealt, dealt.saturating_mul(1_000) / hp))
        };
        let (_, now) = worth(current.target)?;
        candidates
            .iter()
            .filter(|a| a.line_of_sight == Some(true) && a.distance_mm <= BANE_WITHIN_MM)
            .filter_map(|a| Some((worth(a.target)?, *a)))
            .filter(|((dealt, per_hp), _)| *dealt >= BANE_DEALT && *per_hp > now * BANE_TIMES)
            .max_by_key(|((_, per_hp), a)| (*per_hp, std::cmp::Reverse(a.target)))
            .map(|(_, a)| a)
    }

    /// (route-v105) In a hard fight against several the weakest within reach
    /// comes first: a foe fewer shoots sooner than their leader falls. The
    /// nearest of KotOR II's eight bounty hunters was the one hardest to hit.
    fn weakest_of_many<'a>(&self, candidates: &[&'a Affordance]) -> Option<&'a Affordance> {
        let known: Vec<(i32, &'a Affordance)> = candidates
            .iter()
            .filter(|a| a.line_of_sight == Some(true) && a.distance_mm <= WEAKEST_WITHIN_MM)
            .filter_map(|a| Some((*self.hostile_max_hp.get(&a.target)?, *a)))
            .collect();
        let together: i32 = known.iter().map(|(hp, _)| *hp).sum();
        if known.len() < 3 || together < HARD_FIGHT_HP {
            return None;
        }
        // (route-v143) By the rounds each takes where the previews say so.
        if let Some(a) = known
            .iter()
            .filter_map(|(_, a)| Some((self.rounds_to_fell(a.target)?, a.distance_mm, *a)))
            .min_by_key(|(rounds, far, a)| (*rounds, *far, a.target))
            .map(|(_, _, a)| a)
        {
            return Some(a);
        }
        known
            .into_iter()
            .min_by_key(|(hp, a)| (*hp, a.distance_mm, a.target))
            .map(|(_, a)| a)
    }

    /// (route-v143) How long the leader takes to fell `target` alone, in
    /// hundredths of a round: its most hit points over the better of the
    /// previewed rounds. `None` while either is not known.
    fn rounds_to_fell(&self, target: EntityId) -> Option<i64> {
        let hp = i64::from(*self.hostile_max_hp.get(&target)?);
        let round = self
            .mode_previews
            .iter()
            .filter(|((_, t, _), _)| *t == target)
            .map(|(_, damage)| *damage)
            .max()?;
        // `round_damage` is in hundredths of a point.
        Some(hp.saturating_mul(10_000) / round.max(1))
    }

    /// (route-v143) In a hard fight against several, a foe within reach that
    /// falls in half the rounds the one fought takes, or fewer. The leader of
    /// KotOR II's salvagers was hit once in four swings, and the three who
    /// shot beside him were left alone until the party was down.
    fn much_sooner<'a>(
        &self,
        candidates: &[&'a Affordance],
        current: &Affordance,
    ) -> Option<&'a Affordance> {
        let better = self.weakest_of_many(candidates)?;
        let (new, old) = (
            self.rounds_to_fell(better.target)?,
            self.rounds_to_fell(current.target)?,
        );
        (better.target != current.target && new * 2 <= old).then_some(better)
    }

    pub(super) fn attack_decision(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
        target: &Affordance,
        leader_status: Option<&CharacterStatusView>,
        code: &str,
    ) -> Decision {
        let standing = self
            .active_intent
            .as_ref()
            .filter(|i| i.command_name == "attack" && i.target == target.target)
            .map(|i| i.ticks);
        // An order that stands has an action to show. A heal ordered with
        // `Replace` takes the attack's place, and once the item is used the
        // leader has no action while the order still names the target: it
        // would stand by until it died (section 30i). An order older than
        // `ATTACK_ORDER_IDLE_OBSERVATIONS` with no action is given again.
        let order_lost = standing.is_some_and(|ticks| ticks >= ATTACK_ORDER_IDLE_OBSERVATIONS)
            && leader_status.is_some_and(|s| s.current_action.is_none());
        let already_targeted = standing.is_some() && !order_lost;

        let is_already_acting = leader_status
            .and_then(|s| s.current_action.as_ref())
            .is_some_and(|a| {
                a.phase == ActionPhase::Committed
                    || (a.kind == ActionKind::Attack
                        && a.target == Some(ActionTargetView::Entity(target.target)))
            });

        if already_targeted || is_already_acting {
            return Decision {
                queries: Vec::new(),
                commands: Vec::new(),
                reasons: vec![DecisionReason {
                    code: "combat_committed".to_string(),
                    explanation: format!(
                        "already acting on or committed against target {:?}",
                        target.target
                    ),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(GoalInfo {
                    kind: "combat".to_string(),
                    target_node: None,
                    entity_id: Some(target.target),
                    summary: format!("fighting hostile {:?}", target.target),
                }),
            };
        }

        self.active_intent = Some(ActiveIntent {
            target: target.target,
            command_name: "attack".to_string(),
            // An order given again keeps its age, so the hunt timer still
            // ends an approach that never ends.
            ticks: standing.filter(|_| order_lost).unwrap_or(0),
        });

        let mode = self
            .current_attack_mode(leader)
            .filter(|m| self.mode_pays(obs, leader, target.target, *m));
        let command = match mode {
            Some(mode) => {
                self.pending_mode = Some((leader, mode));
                CoreCommand::ModeAttack {
                    actor: leader,
                    target: target.target,
                    mode,
                    queue: QueueMode::Replace,
                }
            }
            None => CoreCommand::Attack {
                actor: leader,
                target: target.target,
                queue: QueueMode::Replace,
            },
        };

        Decision {
            queries: Vec::new(),
            commands: vec![command.clone()],
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation: format!(
                    "attacking hostile {:?} at distance {}mm (line of sight {:?})",
                    target.target, target.distance_mm, target.line_of_sight
                ),
            }],
            candidates: vec![CandidateScore {
                target: format!("entity:{:?}", target.target),
                entity_id: Some(target.target),
                score: i64::try_from(target.distance_mm).unwrap_or(i64::MAX),
                detail: "hostile creature".to_string(),
            }],
            chosen_action: Some(ChosenAction {
                name: "attack".to_string(),
                target_node: None,
                entity_id: Some(target.target),
                command: Some(command),
            }),
            goal: Some(GoalInfo {
                kind: "combat".to_string(),
                target_node: None,
                entity_id: Some(target.target),
                summary: format!("attack hostile {:?}", target.target),
            }),
        }
    }

    pub(super) fn rule_grenade(&mut self, f: &Frame<'_>, fight: &Fight<'_>) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let inventory_items = &f.inventory_items;
        let engaged = &fight.engaged;
        let in_sight = &fight.in_sight;
        // Priority 6-: a grenade at a group (policy v9). The pack items whose
        // options are not read yet are read first (once a group is in sight).
        let grenade_cooling = self
            .last_grenade_tick
            .is_some_and(|t| obs.snapshot.tick.0 < t + GRENADE_COOLDOWN_TICKS)
            // (route-v115) Nor before a heal that waits for its turn: a throw
            // takes the round's item, and one throw after another held the
            // heal off until the leader was dead, a pack of medpacs on her.
            || self.heal_waits_at == Some(obs.snapshot.tick.0)
            // (route-v94) Nor while an item is in use: the order would cut
            // short the throw before it, which lasts longer than the wait.
            || f.leader_status
                .and_then(|s| s.current_action.as_ref())
                .is_some_and(|a| matches!(a.kind, ActionKind::Item | ActionKind::Cast));
        // (route-v56) Or at a lone creature that bursts (a floating mine
        // guarding a door), from beyond its reach: the walkthroughs shoot
        // them from afar, and stepping round them never reaches what they
        // guard.
        let group = Self::grenade_target(obs, leader, engaged, in_sight);
        let at_mine = group.is_none();
        let target = group.or_else(|| {
            // The mines are seldom engaged: the leader's own view of them.
            let seen: Vec<&Affordance> = f
                .leader_affordances
                .iter()
                .copied()
                .filter(|a| a.kind == EntityKind::Creature)
                .collect();
            self.burst_grenade_target(obs, leader, &seen)
        });
        if !grenade_cooling && let Some(at) = target {
            let unread: Vec<Query> = inventory_items
                .iter()
                .filter(|it| {
                    it.usable
                        && !self.cached_item_options.contains_key(&it.item)
                        && !self.options_asked.contains(&it.item)
                })
                .take(4)
                .map(|it| Query::ItemOptions {
                    actor: leader,
                    item: it.item,
                })
                .collect();
            if !unread.is_empty() {
                for q in &unread {
                    if let Query::ItemOptions { item, .. } = q {
                        self.options_asked.insert(*item);
                    }
                }
                return Some(Decision {
                    queries: unread,
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "query_grenade_options".to_string(),
                        explanation: "a group is in sight; reading the usable pack items"
                            .to_string(),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: None,
                });
            }
            let kind = engaged
                .first()
                .or(in_sight.first())
                .map(|a| self.foe_kind(obs, a.target))
                .unwrap_or_default();
            // (route-v117) A mine is shot from afar whatever the throw does.
            let worth: Vec<&ItemView> = inventory_items
                .iter()
                .copied()
                .filter(|it| {
                    at_mine
                        || self.cached_item_options.get(&it.item).is_none_or(|o| {
                            self.foe_notes
                                .pays(o.activation_power.unwrap_or(-1), leader)
                        })
                })
                .collect();
            if let Some((item, power)) = self.grenade_item(&worth, &kind) {
                self.foe_notes.throws(power, kind, obs.snapshot.tick.0);
                self.last_grenade_tick = Some(obs.snapshot.tick.0);
                return Some(Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::UseItemAt {
                        actor: leader,
                        item,
                        point: at,
                        queue: QueueMode::Replace,
                    }],
                    reasons: vec![DecisionReason {
                        code: "throw_grenade".to_string(),
                        explanation: format!(
                            "throwing {item:?} at the floor where a group stands, {at:?}"
                        ),
                    }],
                    candidates: Vec::new(),
                    chosen_action: Some(ChosenAction {
                        name: "use_item".to_string(),
                        target_node: None,
                        entity_id: None,
                        command: None,
                    }),
                    goal: Some(GoalInfo {
                        kind: "combat".to_string(),
                        target_node: None,
                        entity_id: None,
                        summary: "grenade at a group".to_string(),
                    }),
                });
            }
        }
        None
    }

    /// The mode the next attack order uses: the first of the list the core
    /// has not refused, `None` for a plain attack.
    /// (route-v91) A mode lasts one round, so the next round's is put on the
    /// order list while the leader fights on, as a player does who clicks the
    /// feat each round: one a round, and only where the core's previews say
    /// the mode deals more than a plain attack.
    fn mode_order(&mut self, f: &Frame<'_>, target: EntityId) -> Vec<CoreCommand> {
        let (leader, now) = (f.leader, f.obs.snapshot.tick.0);
        let fighting = f
            .leader_status
            .and_then(|s| s.current_action.as_ref())
            .is_some_and(|a| {
                a.kind == ActionKind::Attack && a.target == Some(ActionTargetView::Entity(target))
            });
        let previewed = |mode| self.mode_previews.contains_key(&(leader, target, mode));
        let Some(mode) = self
            .current_attack_mode(leader)
            .filter(|m| previewed(Some(*m)) && previewed(None))
            .filter(|m| self.mode_pays(f.obs, leader, target, *m))
        else {
            return Vec::new();
        };
        if !fighting
            || self
                .mode_ordered_at
                .is_some_and(|t| now.saturating_sub(t) < cotoroid_core::combat::ROUND_TICKS)
        {
            return Vec::new();
        }
        self.mode_ordered_at = Some(now);
        vec![CoreCommand::ModeAttack {
            actor: leader,
            target,
            mode,
            queue: QueueMode::Order,
        }]
    }

    pub(super) fn current_attack_mode(&self, leader: EntityId) -> Option<AttackMode> {
        ATTACK_MODE_ORDER
            .iter()
            .copied()
            .find(|m| !self.mode_unavailable.contains(&(leader, *m)))
    }

    /// (route-v49) Whether attack mode `mode` deals more a round to
    /// `target` than a plain attack, by the core's previews; `true` while
    /// either preview is missing. The penalty of a mode (four for Flurry,
    /// with another four for two weapons) left a Scout hitting the Sith
    /// governor once in six.
    /// (route-v130) A mode that opens the attacker's own defence must deal a
    /// tenth more for each point it gives up, shared among the living party
    /// members, who draw part of the blows: Critical Strike, worth a few per
    /// cent, cost a companion alone in KotOR II's cantina five points of
    /// defence against two foes, and the fight.
    pub(super) fn mode_pays(
        &self,
        obs: &Observation<'_>,
        leader: EntityId,
        target: EntityId,
        mode: AttackMode,
    ) -> bool {
        let with = self.mode_previews.get(&(leader, target, Some(mode)));
        let plain = self.mode_previews.get(&(leader, target, None));
        match (with, plain) {
            (Some(w), Some(p)) => {
                let members = obs
                    .snapshot
                    .entities
                    .iter()
                    .filter(|e| !e.dead && obs.snapshot.control.party.contains(&e.id))
                    .count();
                let share = 10 * i64::try_from(members).unwrap_or(1).max(1);
                // Neither the rank nor the game is known here: the middle
                // rank's numbers, KotOR I's (KotOR II's Flurry gives up less).
                let numbers = &cotoroid_core::combat::GameId::K1.traits().combat;
                let given_up =
                    -i64::from(cotoroid_core::combat::mode_values(numbers, mode, 2).defence);
                w * share > p * (share + given_up)
            }
            _ => true,
        }
    }

    /// (route-v49) The expected damage of a round of the previewed attack,
    /// in hundredths: per attack, the hit chance times an average hit plus
    /// the critical chance times what a critical adds; none when deflected.
    pub(super) fn round_damage(view: &cotoroid_protocol::AttackPreviewView) -> i64 {
        if view.deflected {
            return 0;
        }
        let avg = |r: &cotoroid_protocol::DamageRange| i64::from(r.min) + i64::from(r.max);
        let hit = i64::from(view.hit_percent) * avg(&view.damage);
        let crit = i64::from(view.critical_percent)
            * (avg(&view.critical_damage) - avg(&view.damage)).max(0);
        // `avg` is twice the mean: halve once here.
        i64::from(view.attacks.max(1)) * (hit + crit) / 2
    }

    /// (route-v49) The attack previews of a tick: the leader's first usable
    /// mode and a plain attack, against the hostile it attacks and a few
    /// others alive, so a new order can choose.
    pub(super) fn mode_queries(&self, obs: &Observation<'_>, leader: EntityId) -> Vec<Query> {
        let Some(mode) = self.current_attack_mode(leader) else {
            return Vec::new();
        };
        let current = self
            .active_intent
            .as_ref()
            .filter(|i| i.command_name == "attack")
            .map(|i| i.target);
        let alive = |id: &EntityId| obs.snapshot.entities.iter().any(|e| e.id == *id && !e.dead);
        let mut targets: Vec<EntityId> = current.into_iter().filter(alive).collect();
        targets.extend(
            self.hostile_ids
                .iter()
                .copied()
                .filter(|id| Some(*id) != current)
                .filter(alive)
                .take(3),
        );
        targets
            .into_iter()
            .flat_map(|target| {
                [Some(mode), None].map(|mode| Query::AttackPreview {
                    actor: leader,
                    target,
                    mode,
                })
            })
            .collect()
    }

    /// The hint queries of a tick: the weapon attack on the hostile being
    /// fought, when the leader is in combat. Acting on hints also asks about
    /// a few other hostiles seen, so a target switch has verdicts to read.
    pub(super) fn hint_queries(&self, obs: &Observation<'_>, leader: EntityId) -> Vec<Query> {
        let in_combat = obs
            .snapshot
            .entities
            .iter()
            .any(|e| e.id == leader && e.in_combat && !e.dead);
        if !in_combat {
            return Vec::new();
        }
        let mode = self.current_attack_mode(leader);
        let current = self
            .active_intent
            .as_ref()
            .filter(|i| i.command_name == "attack")
            .map(|i| i.target);
        let mut targets: Vec<EntityId> = current.into_iter().collect();
        if self.act_on_hints {
            targets.extend(
                self.hostile_ids
                    .iter()
                    .copied()
                    .filter(|id| Some(*id) != current)
                    .filter(|id| obs.snapshot.entities.iter().any(|e| e.id == *id && !e.dead))
                    .take(3),
            );
        }
        targets
            .into_iter()
            .map(|target| Query::AttackEffectiveness {
                actor: leader,
                target,
                attack: HintAttack::Weapon { mode },
            })
            .collect()
    }

    /// The weapon verdict the round-0 queries gave for `target`.
    fn hint_for<'o>(
        obs: &'o Observation<'_>,
        leader: EntityId,
        target: EntityId,
    ) -> Option<&'o EffectivenessView> {
        obs.query_results.iter().find_map(|r| match r {
            QueryResult::AttackEffectiveness(Ok(v))
                if v.actor == leader
                    && v.target == target
                    && matches!(v.attack, HintAttack::Weapon { .. }) =>
            {
                Some(v)
            }
            _ => None,
        })
    }

    /// The reason that records a verdict that is not `Full`.
    fn hint_reason(view: &EffectivenessView) -> DecisionReason {
        DecisionReason {
            code: "ineffective_attack".to_string(),
            explanation: format!(
                "target {:?}: {:?} ({}% removed), reasons {:?}, better {:?}",
                view.target, view.verdict, view.removed_percent, view.reasons, view.better
            ),
        }
    }

    /// The attack order on `target`, with the hint recorded and, when the
    /// policy acts on hints, a wasted attack answered: an equip of a better
    /// weapon, else another hostile whose attack is not wasted.
    fn attack_with_hints(
        &mut self,
        f: &Frame<'_>,
        candidates: &[&Affordance],
        target: &Affordance,
        code: &str,
    ) -> Decision {
        let (obs, leader) = (f.obs, f.leader);
        let view = Self::hint_for(obs, leader, target.target);
        let reason = view
            .filter(|v| v.verdict != HintVerdict::Full)
            .map(Self::hint_reason);
        // (route-v88) A shield that soaks half of the attack or more is
        // answered always: the player sees the same hint on the screen.
        let soaked = view.is_some_and(|v| {
            v.removed_percent >= SOAKED_PERCENT
                && v.reasons
                    .iter()
                    .any(|r| matches!(r, HintReason::Shield { .. }))
        });
        // (route-v89) So is a leader who fights with an empty hand: a companion
        // the story puts in the player's place may come with the weapon in
        // the pack.
        let bare = f.leader_bare && view.is_some_and(|v| v.verdict != HintVerdict::Full);
        if let Some(view) = view
            && (soaked || bare || (self.act_on_hints && view.verdict == HintVerdict::Wasted))
        {
            if let Some(HintAlternative::Weapon { item }) = view.better
                && !self.equip_refused.contains(&(leader, item))
                && !self.main_hand_held(leader)
            {
                self.pending_hint_equip = Some((leader, item));
                // The order is given again once the new weapon is in hand.
                self.active_intent = None;
                return Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::Equip {
                        actor: leader,
                        item,
                        slot: SLOT_RIGHT_WEAPON,
                    }],
                    reasons: reason.into_iter().collect(),
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "combat".to_string(),
                        target_node: None,
                        entity_id: Some(target.target),
                        summary: format!(
                            "equip {item:?}, the attack on {:?} is wasted",
                            target.target
                        ),
                    }),
                };
            }
            if self.act_on_hints
                && let Some(other) = candidates.iter().copied().find(|c| {
                    c.target != target.target
                        && Self::hint_for(obs, leader, c.target)
                            .is_some_and(|v| v.verdict != HintVerdict::Wasted)
                })
            {
                let mut dec = self.attack_decision(
                    f.obs,
                    leader,
                    other,
                    f.leader_status,
                    "switch_wasted_target",
                );
                dec.reasons.extend(reason);
                return dec;
            }
        }
        let mut dec = self.attack_decision(f.obs, leader, target, f.leader_status, code);
        if dec.commands.is_empty() {
            dec.commands = self.mode_order(f, target.target);
        }
        dec.reasons.extend(reason);
        dec
    }

    pub(super) fn rule_attack(&mut self, f: &Frame<'_>, fight: &Fight<'_>) -> Option<Decision> {
        let in_combat = fight.in_combat;
        let engaged = &fight.engaged;
        let in_sight = &fight.in_sight;
        if let Some(target) = self.pick_hostile(in_sight) {
            return Some(self.attack_with_hints(f, in_sight, target, "attack_nearest_hostile"));
        }
        if in_combat && let Some(target) = self.pick_hostile(engaged) {
            return Some(self.attack_with_hints(f, engaged, target, "pursue_hostile_in_combat"));
        }
        None
    }

    /// (route-v77) The main character leads a fight. A companion that took the
    /// lead for a lock kept it until something else changed it, and the bot
    /// then steered its weakest fighter through the next battle.
    pub(super) fn rule_player_leads_fight(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let obs = f.obs;
        let player = obs.module.player;
        let now = obs.snapshot.tick.0;
        if fight.engaged.is_empty()
            || f.leader == player
            || !obs.snapshot.control.party.contains(&player)
            || self.stuck_members.contains_key(&player)
            || !f.member_statuses.get(&player).is_some_and(|s| s.alive)
            || self
                .fight_lead_at
                .is_some_and(|t| now < t.saturating_add(FIGHT_LEAD_TICKS))
        {
            return None;
        }
        // (route-v132) The companion that gives the lead up keeps what it was
        // told to do: Bao-Dur ran on to a container through eight foes and
        // died without a blow. A walk is traded for an attack, once, on the
        // tick before (one command a tick).
        let walks = f
            .leader_status
            .and_then(|s| s.current_action.as_ref())
            .is_some_and(|a| matches!(a.kind, ActionKind::Interact | ActionKind::MoveTo));
        let cut = self
            .fight_walk_cut_at
            .is_some_and(|t| now < t.saturating_add(FIGHT_LEAD_TICKS));
        let foe = self.pick_hostile(if fight.in_sight.is_empty() {
            &fight.engaged
        } else {
            &fight.in_sight
        });
        // (route-v144) With no foe to send it at (one behind the door just
        // broken), it stops where it stands: Atton ran 70 m on to a container
        // in the midst of ten laigreks, and the party after him.
        let here = obs
            .snapshot
            .entities
            .iter()
            .find(|e| e.id == f.leader)
            .map(|e| e.position);
        let instead = match (foe, here) {
            (Some(foe), _) => Some((
                CoreCommand::Attack {
                    actor: f.leader,
                    target: foe.target,
                    queue: QueueMode::Replace,
                },
                format!("attacks {:?}", foe.target),
            )),
            (None, Some(target)) => Some((
                CoreCommand::MoveIntent {
                    entity: f.leader,
                    target,
                },
                "stands".to_string(),
            )),
            (None, None) => None,
        };
        if let Some((command, what)) = instead.filter(|_| walks && !cut) {
            self.fight_walk_cut_at = Some(now);
            self.active_intent = None;
            return Some(Decision {
                commands: vec![command],
                reasons: vec![DecisionReason {
                    code: "lead_walk_cut".to_string(),
                    explanation: format!("a fight; the leader stops its walk and {what}"),
                }],
                ..Decision::default()
            });
        }
        self.fight_lead_at = Some(now);
        self.active_intent = None;
        Some(Decision {
            commands: vec![CoreCommand::SetLeader { actor: player }],
            reasons: vec![DecisionReason {
                code: "player_leads_fight".to_string(),
                explanation: "a fight; the main character takes the lead".to_string(),
            }],
            ..Decision::default()
        })
    }

    /// (route-v75) Goes back to a companion that is being hit while the leader
    /// has no foe of its own. Companions stop to fight what comes at them; a
    /// leader that walked on left them to die and met the next group alone.
    /// Not on a road the plan calls direct.
    pub(super) fn rule_go_back(&mut self, f: &Frame<'_>, fight: &Fight<'_>) -> Option<Decision> {
        let obs = f.obs;
        let now = obs.snapshot.tick.0;
        let entities = &obs.snapshot.entities;
        self.members_hit_by.retain(|src, (_, at)| {
            at.saturating_add(ATTACKED_MEMORY_TICKS) > now
                && entities.iter().any(|e| e.id == *src && !e.dead)
        });
        let here = entities.iter().find(|e| e.id == f.leader)?;
        let left = self
            .members_hit_by
            .values()
            .filter_map(|(victim, _)| entities.iter().find(|e| e.id == *victim && !e.dead))
            .filter(|e| e.id != f.leader && obs.snapshot.control.party.contains(&e.id))
            .map(|e| {
                let (dx, dy) = (
                    e.position.x_mm - here.position.x_mm,
                    e.position.y_mm - here.position.y_mm,
                );
                (dx * dx + dy * dy, e.id, e.position)
            })
            .min_by_key(|(d, id, _)| (*d, *id));
        let Some((d, member, place)) = left else {
            self.going_back = None;
            return None;
        };
        // (route-v128) Nor while the plan hunts: the leader turned round on
        // the way to the foe, and on the way back, until the battle was over.
        if !fight.engaged.is_empty()
            || d <= LEFT_BEHIND_MM * LEFT_BEHIND_MM
            || self.goal_direct(&obs.module.module)
            || self.goal_hunts()
        {
            return None;
        }
        let (since, sent) = self.going_back.unwrap_or((now, place));
        if now >= since + GO_BACK_TICKS {
            return None;
        }
        let moved = (place.x_mm - sent.x_mm)
            .abs()
            .max((place.y_mm - sent.y_mm).abs());
        let order = self.going_back.is_none() || here.target.is_none() || moved > LEFT_BEHIND_MM;
        self.going_back = Some((since, if order { place } else { sent }));
        if self.transition_walk {
            self.walk_cut_short();
        }
        self.explore_walk = None;
        self.transition_walk = false;
        self.active_intent = None;
        Some(Decision {
            commands: if order {
                vec![CoreCommand::MoveIntent {
                    entity: f.leader,
                    target: place,
                }]
            } else {
                Vec::new()
            },
            reasons: vec![DecisionReason {
                code: "go_back".to_string(),
                explanation: format!("{member:?} is under attack; going back to help"),
            }],
            goal: Some(GoalInfo {
                kind: "combat".to_string(),
                target_node: None,
                entity_id: Some(member),
                summary: "going back to a companion under attack".to_string(),
            }),
            ..Decision::default()
        })
    }

    pub(super) fn rule_ally_fights(&mut self, fight: &Fight<'_>) -> Option<Decision> {
        let in_combat = fight.in_combat;
        let ally_fight = fight.ally_fight;
        // Priority 6a: an ally is fighting hostiles that have not come for the
        // leader: leave them to it (for a bounded time) instead of walking in.
        if ally_fight && !in_combat {
            self.ally_hold_ticks += 1;
            return Some(Decision {
                queries: Vec::new(),
                commands: vec![CoreCommand::Wait],
                reasons: vec![DecisionReason {
                    code: "ally_fights".to_string(),
                    explanation: "an ally is fighting; leaving its enemies to it".to_string(),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(GoalInfo {
                    kind: "wait".to_string(),
                    target_node: None,
                    entity_id: None,
                    summary: "letting an ally fight".to_string(),
                }),
            });
        }
        None
    }

    pub(super) fn rule_committed_cast(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let leader_status = f.leader_status;
        // Priority 6a2 (policy v13): a committed cast cannot be replaced. An
        // order sent while it runs is accepted and then replaced by the next
        // one, tick after tick, so a conversation started in that window never
        // begins and the creature is marked as talked to (seed 12: the cast
        // of a self-buff took 89 ticks, the droid in the room was never
        // spoken to, and the doors that conversation opens stayed locked).
        // The leader lets it finish.
        if let Some(action) = leader_status.and_then(|s| s.current_action.as_ref())
            && action.kind == ActionKind::Cast
            && action.phase == ActionPhase::Committed
        {
            return Some(Decision {
                queries: Vec::new(),
                commands: Vec::new(),
                reasons: vec![DecisionReason {
                    code: "committed_cast_runs".to_string(),
                    explanation: "a committed cast cannot be replaced; letting it finish"
                        .to_string(),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(GoalInfo {
                    kind: "wait".to_string(),
                    target_node: None,
                    entity_id: None,
                    summary: "letting a committed cast finish".to_string(),
                }),
            });
        }
        None
    }

    /// (route-v67) Priority 6a3: after the blow that broke a lock (or killed
    /// the last foe) the leader's round still runs to its end, and an order
    /// sent meanwhile waits behind it. Sent again tick after tick it only
    /// replaces itself and uses up the tries of its target: the round is
    /// waited out.
    pub(super) fn rule_round_runs_out(&self, f: &Frame<'_>, fight: &Fight<'_>) -> Option<Decision> {
        // (route-v74) Foes elsewhere in the module are no reason to hurry, nor
        // is the combat flag a bash raises: only a foe in the fight is.
        if !fight.engaged.is_empty() {
            return None;
        }
        let action = f.leader_status?.current_action.as_ref()?;
        let Some(ActionTargetView::Entity(target)) = action.target else {
            return None;
        };
        if action.kind != ActionKind::Attack || action.phase != ActionPhase::Committed {
            return None;
        }
        let done = f
            .obs
            .snapshot
            .entities
            .iter()
            .find(|e| e.id == target)
            .is_none_or(|e| e.dead || e.open == Some(true));
        done.then(|| Decision {
            reasons: vec![DecisionReason {
                code: "round_runs_out".to_string(),
                explanation: "the target is done for; letting the attack round end".to_string(),
            }],
            goal: Some(GoalInfo {
                kind: "wait".to_string(),
                target_node: None,
                entity_id: None,
                summary: "letting the attack round end".to_string(),
            }),
            ..Decision::default()
        })
    }

    /// (route-v85) Priority 6a3b: the leader gave up a door or a container
    /// that blows do not mark, and was told to do something else. The round
    /// runs to its end first, and the order waits behind it: sent again it
    /// only replaces itself, and six ticks used up every try of a console.
    pub(super) fn rule_order_waits_for_round(
        &self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        if !fight.engaged.is_empty() {
            return None;
        }
        let intent = self.active_intent.as_ref()?;
        let action = f.leader_status?.current_action.as_ref()?;
        let Some(ActionTargetView::Entity(target)) = action.target else {
            return None;
        };
        if action.kind != ActionKind::Attack
            || action.phase != ActionPhase::Committed
            || target == intent.target
            || intent.ticks > ROUND_WAIT_TICKS
        {
            return None;
        }
        let object = f
            .obs
            .snapshot
            .entities
            .iter()
            .any(|e| e.id == target && e.kind != EntityKind::Creature);
        object.then(|| Decision {
            reasons: vec![DecisionReason {
                code: "order_waits_for_round".to_string(),
                explanation: format!(
                    "the order on {:?} waits for the attack round",
                    intent.target
                ),
            }],
            goal: Some(GoalInfo {
                kind: "wait".to_string(),
                target_node: None,
                entity_id: Some(intent.target),
                summary: "letting the attack round end".to_string(),
            }),
            ..Decision::default()
        })
    }

    pub(super) fn rule_active_intent(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let leader_status = f.leader_status;
        let in_combat = fight.in_combat;
        // (route-v82) A conversation does not always end the leader's walk (a
        // line spoken on the way): the order stands while it is carried out.
        // Forgotten, it was replaced by whatever lay nearer half way there.
        if let Some(intent) = self.talked_over.take()
            && self.active_intent.is_none()
            && leader_status
                .and_then(|s| s.current_action.as_ref())
                .is_some_and(|a| a.target == Some(ActionTargetView::Entity(intent.target)))
        {
            self.active_intent = Some(intent);
        }
        // (route-v163) An order to open what the leader's blows do not mark is
        // no longer in flight: the lock rule gives the object up. The order
        // hid it from that rule, and each round brought up a line that took
        // the rest of the ticks: half an hour at one of KotOR II's fields.
        let attacked = leader_status
            .and_then(|s| s.current_action.as_ref())
            .filter(|a| a.kind == ActionKind::Attack)
            .and_then(|a| a.target.as_ref());
        if let Some(intent) = &self.active_intent
            && attacked == Some(&ActionTargetView::Entity(intent.target))
            && leader_status.is_some_and(|s| {
                self.blunt_hits
                    .get(&(s.actor, intent.target))
                    .is_some_and(|n| *n >= BLUNT_HITS)
            })
        {
            self.active_intent = None;
        }
        // Priority 6b: In-flight active intent commitment
        // (route-v155) The combat flag alone does not end it: with nobody
        // fighting the party (strangers fight each other on KotOR II's
        // Dantooine) each order to talk was replaced a tick later.
        if !(in_combat && !fight.engaged.is_empty())
            && let Some(intent) = &self.active_intent
        {
            let is_executing = leader_status
                .and_then(|s| s.current_action.as_ref())
                .is_some_and(|a| {
                    (a.kind == ActionKind::Interact || a.kind == ActionKind::Attack)
                        && a.target == Some(ActionTargetView::Entity(intent.target))
                });

            if is_executing {
                return Some(Decision {
                    queries: Vec::new(),
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "active_intent_committed".to_string(),
                        explanation: format!(
                            "in-flight intent `{}` on target {:?}",
                            intent.command_name, intent.target
                        ),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "approach".to_string(),
                        target_node: None,
                        entity_id: Some(intent.target),
                        summary: format!("approaching target {:?}", intent.target),
                    }),
                });
            }
        }
        None
    }
}
