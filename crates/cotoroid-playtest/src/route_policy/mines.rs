// SPDX-License-Identifier: GPL-3.0-or-later

//! Mines the party has found (route-v82): the member best at Demolitions
//! disarms them out of a fight. The bot walked over every mine before; both
//! games lay them on the ways their plots take, and KotOR II's content asks
//! for some to be gone before it goes on.

use super::*;

/// The row of Demolitions in `skills.2da`.
const SKILL_DEMOLITIONS_ROW: i32 = 1;
/// A found mine farther than this from the leader is left for later.
const MINE_NEAR_MM: i64 = 15_000;
/// How long one mine is worked on, the walk to it included.
const MINE_TICKS: u64 = 1_500;
/// An order that shows no action after this many ticks was refused.
const MINE_ORDER_TICKS: u64 = 5;

/// What the bot knows of the mines of the module.
#[derive(Debug, Default)]
pub(super) struct Mines {
    /// Disarmed, missed, refused or not reached: not worked on again.
    done: BTreeSet<EntityId>,
    work: Option<MineWork>,
}

#[derive(Debug, Clone, Copy)]
struct MineWork {
    trap: EntityId,
    member: EntityId,
    /// Who led before: the lead goes back.
    led: EntityId,
    since: u64,
    ordered: Option<u64>,
}

impl RoutePolicy {
    pub(super) fn rule_disarm_mines(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        if fight.in_combat || fight.under_fire || !fight.hostiles.is_empty() {
            return None;
        }
        let obs = f.obs;
        let now = obs.snapshot.tick.0;
        let alive = |m: EntityId| {
            obs.snapshot.control.party.contains(&m)
                && f.member_statuses.get(&m).is_some_and(|s| s.alive)
        };
        if let Some(work) = self.mines.work {
            let there = obs.snapshot.traps.iter().any(|t| t.entity == work.trap);
            let acting = f
                .leader_status
                .and_then(|s| s.current_action.as_ref())
                .is_some_and(|a| a.target == Some(ActionTargetView::Entity(work.trap)));
            let waited = |t: u64| now < t.saturating_add(MINE_ORDER_TICKS);
            if there && alive(work.member) && now < work.since.saturating_add(MINE_TICKS) {
                if f.leader != work.member {
                    if waited(work.since) {
                        return Some(Self::mine_step(
                            "mine_lead",
                            work.trap,
                            vec![CoreCommand::SetLeader { actor: work.member }],
                        ));
                    }
                } else if work.ordered.is_none() {
                    self.mines.work = Some(MineWork {
                        ordered: Some(now),
                        ..work
                    });
                    self.active_intent = None;
                    return Some(Self::mine_step(
                        "mine_disarm",
                        work.trap,
                        vec![CoreCommand::DisarmTrap {
                            actor: work.member,
                            target: work.trap,
                            queue: QueueMode::Replace,
                        }],
                    ));
                } else if acting || work.ordered.is_some_and(waited) {
                    return Some(Self::mine_step("mine_wait", work.trap, Vec::new()));
                }
            }
            self.mines.done.insert(work.trap);
            self.mines.work = None;
            if f.leader != work.led && alive(work.led) {
                return Some(Self::mine_step(
                    "mine_lead_back",
                    work.trap,
                    vec![CoreCommand::SetLeader { actor: work.led }],
                ));
            }
        }
        let place = |id: EntityId| {
            let e = obs.snapshot.entities.iter().find(|e| e.id == id)?;
            Some(e.position)
        };
        let here = place(f.leader)?;
        let (_, trap) = obs
            .snapshot
            .traps
            .iter()
            .filter(|t| t.disarmable && !t.laid && !self.mines.done.contains(&t.entity))
            .filter_map(|t| {
                let at = place(t.entity)?;
                let (dx, dy) = (at.x_mm - here.x_mm, at.y_mm - here.y_mm);
                let d = dx * dx + dy * dy;
                (d <= MINE_NEAR_MM * MINE_NEAR_MM).then_some((d, t.entity))
            })
            .min()?;
        // The best at it, the leader first among equals: outside a fight the
        // roll is a fixed 20, so a second try or a worse hand changes nothing.
        let (skill, _, member) = obs
            .snapshot
            .control
            .party
            .iter()
            .filter(|m| alive(**m) && !self.stuck_members.contains_key(m))
            .filter_map(|m| {
                let skill = *f
                    .member_statuses
                    .get(m)?
                    .skills
                    .get(&SKILL_DEMOLITIONS_ROW)?;
                Some((skill, *m == f.leader, *m))
            })
            .max()?;
        if skill <= 0 {
            return None;
        }
        self.mines.work = Some(MineWork {
            trap,
            member,
            led: f.leader,
            since: now,
            ordered: None,
        });
        let commands = if member == f.leader {
            Vec::new()
        } else {
            vec![CoreCommand::SetLeader { actor: member }]
        };
        Some(Self::mine_step("mine_found", trap, commands))
    }

    fn mine_step(code: &str, trap: EntityId, commands: Vec<CoreCommand>) -> Decision {
        Decision {
            queries: Vec::new(),
            commands,
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation: format!("disarming the mine {trap:?}"),
            }],
            candidates: Vec::new(),
            chosen_action: None,
            goal: Some(GoalInfo {
                kind: "mine".to_string(),
                target_node: None,
                entity_id: Some(trap),
                summary: "disarm a mine".to_string(),
            }),
        }
    }
}
