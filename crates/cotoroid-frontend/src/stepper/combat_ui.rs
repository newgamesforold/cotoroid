// SPDX-License-Identifier: GPL-3.0-or-later

//! The combat interface of the stepper (protocol v35, ADR-0047): queued
//! commands with a queue mode, the party's combat status, the attack preview,
//! the quickbar, the reason a command was refused, and the notices the HUD
//! shows (an enemy sighted, an order dropped, an order that failed).
//! Engine-free, like the rest of the stepper; `world/combat_ui_api.rs`
//! forwards these calls to GDScript.
//!
//! Presentation only: every command is built for the leader and validated by
//! the core; every number shown comes from a core query.

use std::collections::{BTreeSet, VecDeque};

use cotoroid_protocol::{
    ActionId, AttackEndReason, AttackMode, AttackPreviewRefusal, AttackPreviewView,
    CombatActionKind, CombatActionView, CommandId, CommandOutcome, CoreCommand, CoreEvent,
    EntityId, EntityKind, ItemId, Position, PowerAreaCentre, PreviewTermKind, Query, QueryResult,
    QueueMode, QuickbarEntry, Tick,
};

use super::{ActionUiError, Stepper, core_to_frontend_m, frontend_m_to_core};

/// The most notices kept; the oldest is dropped first.
pub const NOTICE_CAP: usize = 64;
/// The most order commands and order action ids remembered.
const ORDER_MEMORY: usize = 256;

/// How often [`StrikeWatch::look`] must be called before it asks again though the
/// same people are in reach.
const STRIKE_CALLS: u32 = 30;

/// Who would be hit where the player aims, kept from frame to frame: to ask
/// the core costs a copy of the world, so it is asked when others come into
/// reach, and now and then while the aim or the world moves.
#[derive(Debug, Default)]
pub struct StrikeWatch {
    asked: Option<Asked>,
    calls: u32,
    struck: Vec<usize>,
}

#[derive(Debug, PartialEq)]
struct Asked {
    power: i32,
    near: Vec<usize>,
    point_m: [f64; 3],
    tick: Tick,
}

impl StrikeWatch {
    /// Who would be hit by `power`, which reaches `radius_m`, at `point_m`
    /// now, by index. For every frame in which the player aims.
    pub fn look(
        &mut self,
        stepper: &Stepper,
        power: i32,
        point_m: [f64; 3],
        radius_m: f64,
    ) -> &[usize] {
        let now = Asked {
            power,
            near: stepper.near(point_m, radius_m),
            point_m,
            tick: stepper.tick(),
        };
        self.calls = self.calls.saturating_add(1);
        let is_due = match &self.asked {
            Some(asked) if asked.power == power && asked.near == now.near => {
                self.calls >= STRIKE_CALLS && *asked != now
            }
            _ => true,
        };
        if is_due {
            self.struck = if now.near.is_empty() {
                Vec::new()
            } else {
                stepper.struck_at(power, point_m)
            };
            self.asked = Some(now);
            self.calls = 0;
        }
        &self.struck
    }

    /// Forgets the answer: nothing is aimed any more.
    pub fn stop(&mut self) {
        *self = Self::default();
    }
}

/// The queue word of a GDScript call: `replace`, `append`, `order` or `free`.
#[must_use]
pub fn queue_of(word: &str) -> Option<QueueMode> {
    match word {
        "replace" => Some(QueueMode::Replace),
        "append" => Some(QueueMode::Append),
        "order" => Some(QueueMode::Order),
        "free" => Some(QueueMode::Free),
        _ => None,
    }
}

/// The lower-snake name of the variant a `Debug` text starts with
/// (`NotEnoughForcePoints { .. }` gives `not_enough_force_points`).
#[must_use]
pub(super) fn snake_word(debug: &str) -> String {
    let name: String = debug
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// A `Debug` text read as words: `BaseAttackBonus` becomes `Base attack bonus`.
#[must_use]
pub(super) fn readable(debug: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in debug.chars() {
        if out.is_empty() {
            out.push(c.to_ascii_uppercase());
        } else if c.is_ascii_uppercase() && prev_lower {
            out.push(' ');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
    }
    out
}

/// One action of a queue or order list, with the target as a frontend index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionRow {
    /// The action id.
    pub action: u64,
    /// `attack`, `cast`, `item` or `other`.
    pub kind: &'static str,
    /// The target's frontend index.
    pub target: Option<usize>,
    /// The power (a `spells.2da` row).
    pub power: Option<i32>,
    /// The attack mode.
    pub mode: Option<AttackMode>,
    /// The item.
    pub item: Option<ItemId>,
    /// It was given as an order.
    pub order: bool,
    /// The place it aims at, in frontend metres.
    pub point: Option<[f64; 3]>,
}

/// The times of a round or cast in progress, in core ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoundRow {
    /// First tick.
    pub start: u64,
    /// When the first hit lands.
    pub hit: u64,
    /// When the attack clip ends.
    pub visual_end: Option<u64>,
    /// Last tick.
    pub end: u64,
}

/// One party member in combat, as `combat_status` shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct CombatRow {
    /// The member's frontend index.
    pub entity: Option<usize>,
    /// The party leader.
    pub leader: bool,
    /// The player character.
    pub player: bool,
    /// Present and not dead.
    pub alive: bool,
    /// The tag ("" when none).
    pub tag: String,
    /// The display name (`GetName`; "" when none, never the tag).
    pub name: String,
    /// Hit points (0 without a sheet).
    pub hp: i32,
    /// Maximum hit points.
    pub max_hp: i32,
    /// Force points.
    pub fp: i32,
    /// Maximum Force points.
    pub max_fp: i32,
    /// In combat, as the scene shows it.
    pub in_combat: bool,
    /// The action at the front of its queue.
    pub current: Option<ActionRow>,
    /// While an order runs: the attack that resumes after it.
    pub resumes: Option<ActionRow>,
    /// Its round or cast in progress.
    pub round: Option<RoundRow>,
    /// Its orders, next first.
    pub orders: Vec<ActionRow>,
    /// The tick the next free item is allowed; none when one is allowed now.
    pub next_free_item: Option<u64>,
    /// The core tick of the query.
    pub tick: u64,
}

/// One term of an attack preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermRow {
    /// `attack`, `defence`, `deflection` or `miss`.
    pub kind: &'static str,
    /// A readable source ("" for none).
    pub source: String,
    /// The signed value.
    pub value: i32,
}

/// An attack preview with its terms made readable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewRow {
    /// The core's view.
    pub view: AttackPreviewView,
    /// Its terms, readable.
    pub terms: Vec<TermRow>,
}

/// One quickbar line with the item's name resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickbarRow {
    /// The core's line.
    pub entry: QuickbarEntry,
    /// The item's name ("" when unknown).
    pub name: String,
    /// The icon resref, if any.
    pub icon_resref: Option<String>,
    /// The body the item is made for (`droidorhuman`): 1 the living only,
    /// 2 droids only, 0 anyone.
    pub body_fit: u8,
}

/// A notice for the HUD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombatNotice {
    /// `enemy_sighted`, `order_dropped`, `order_failed`, `hint` (a companion's
    /// attack is wasted; `reason` is the ready line), `alignment_changed`,
    /// `mastery_gained` or `mastery_lost`.
    pub kind: &'static str,
    /// The core tick.
    pub tick: u64,
    /// Frontend index of the hostile, or -1.
    pub hostile: i64,
    /// Frontend index of the observer, or -1.
    pub observer: i64,
    /// Frontend index of the actor, or -1.
    pub actor: i64,
    /// The action id, or -1.
    pub action: i64,
    /// A lower-snake word, or "".
    pub reason: String,
    /// An enemy sighted with no hostile seen before.
    pub encounter_start: bool,
}

/// What the stepper remembers for the combat interface.
#[derive(Debug, Default)]
pub(super) struct CombatUi {
    /// Commands queued with `QueueMode::Order`, until their result is read.
    order_commands: BTreeSet<CommandId>,
    /// Action ids of accepted orders, until their end event.
    order_actions: BTreeSet<ActionId>,
    /// The notices not yet taken, oldest first.
    notices: VecDeque<CombatNotice>,
    /// What each companion was last seen attacking with (combat hints).
    pub(super) hints: super::combat_hint::HintMemory,
}

fn cap_set<T: Ord + Copy>(set: &mut BTreeSet<T>) {
    while set.len() > ORDER_MEMORY {
        set.pop_first();
    }
}

fn index_i64(slots: &[EntityId], id: EntityId) -> i64 {
    slots
        .iter()
        .position(|s| *s == id)
        .and_then(|i| i64::try_from(i).ok())
        .unwrap_or(-1)
}

fn action_i64(a: ActionId) -> i64 {
    i64::try_from(a.0).unwrap_or(i64::MAX)
}

fn blank(kind: &'static str, tick: Tick) -> CombatNotice {
    CombatNotice {
        kind,
        tick: tick.0,
        hostile: -1,
        observer: -1,
        actor: -1,
        action: -1,
        reason: String::new(),
        encounter_start: false,
    }
}

impl CombatUi {
    pub(super) fn remember_order_command(&mut self, id: CommandId) {
        self.order_commands.insert(id);
        cap_set(&mut self.order_commands);
    }

    /// Forgets everything (the module changed).
    pub(super) fn reset(&mut self) {
        self.order_commands.clear();
        self.order_actions.clear();
        self.notices.clear();
        self.hints.reset();
    }

    /// Queues a notice made outside `note` (the companion hints).
    pub(super) fn push_notice(&mut self, notice: CombatNotice) {
        self.push(notice);
    }

    fn push(&mut self, notice: CombatNotice) {
        if self.notices.len() >= NOTICE_CAP {
            self.notices.pop_front();
        }
        self.notices.push_back(notice);
    }

    /// Reads the events of one tick, in order. `slots` maps frontend indices
    /// to entities.
    pub(super) fn note(&mut self, events: &[CoreEvent], slots: &[EntityId]) {
        for event in events {
            match event {
                CoreEvent::CommandResult { id, outcome, .. } => {
                    if self.order_commands.remove(id)
                        && let CommandOutcome::Accepted {
                            action: Some(action),
                        } = outcome
                    {
                        self.order_actions.insert(*action);
                        cap_set(&mut self.order_actions);
                    }
                }
                CoreEvent::AlignmentChanged {
                    tick,
                    change,
                    mastery_gained,
                    mastery_lost,
                    ..
                } => {
                    if *change != 0 {
                        let side = if *change > 0 { "light" } else { "dark" };
                        self.push(CombatNotice {
                            reason: side.to_owned(),
                            ..blank("alignment_changed", *tick)
                        });
                    }
                    if let Some(m) = mastery_lost {
                        self.push(CombatNotice {
                            reason: m.word().to_owned(),
                            ..blank("mastery_lost", *tick)
                        });
                    }
                    if let Some(m) = mastery_gained {
                        self.push(CombatNotice {
                            reason: m.word().to_owned(),
                            ..blank("mastery_gained", *tick)
                        });
                    }
                }
                CoreEvent::EnemySighted {
                    tick,
                    hostile,
                    observer,
                    encounter_start,
                } => {
                    if *encounter_start {
                        self.hints.reset();
                    }
                    self.push(CombatNotice {
                        hostile: index_i64(slots, *hostile),
                        observer: index_i64(slots, *observer),
                        encounter_start: *encounter_start,
                        ..blank("enemy_sighted", *tick)
                    });
                }
                CoreEvent::OrderDropped {
                    tick,
                    action,
                    actor,
                    reason,
                } => {
                    self.order_actions.remove(action);
                    self.push(CombatNotice {
                        actor: index_i64(slots, *actor),
                        action: action_i64(*action),
                        reason: snake_word(&format!("{reason:?}")),
                        ..blank("order_dropped", *tick)
                    });
                }
                CoreEvent::CastFailed {
                    tick,
                    action,
                    caster,
                    reason,
                    ..
                } => {
                    let known = self.order_actions.remove(action);
                    if known {
                        self.push(CombatNotice {
                            actor: index_i64(slots, *caster),
                            action: action_i64(*action),
                            reason: snake_word(&format!("{reason:?}")),
                            ..blank("order_failed", *tick)
                        });
                    }
                }
                CoreEvent::AttackEnded {
                    tick,
                    action,
                    actor,
                    reason,
                    ..
                } => {
                    let known = self.order_actions.remove(action);
                    if known && !matches!(reason, AttackEndReason::OrderDone) {
                        self.push(CombatNotice {
                            actor: index_i64(slots, *actor),
                            action: action_i64(*action),
                            reason: snake_word(&format!("{reason:?}")),
                            ..blank("order_failed", *tick)
                        });
                    }
                }
                _ => {}
            }
        }
    }
}

impl Stepper {
    /// Queues `command` and, for an order, remembers its id so the notices
    /// can recognise its action.
    fn queue_with(&mut self, command: CoreCommand, queue: QueueMode) -> CommandId {
        let id = self.queue(command);
        if queue == QueueMode::Order {
            self.combat_ui.remember_order_command(id);
        }
        id
    }

    fn leader_target(&self, target: Option<usize>) -> Result<(EntityId, EntityId), ActionUiError> {
        let actor = self.leader_or()?;
        let target = match target {
            Some(i) => self.entity_at(i)?,
            None => actor,
        };
        Ok((actor, target))
    }

    /// Queues `Attack` of the leader on entity `index` with `queue`.
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `index`.
    pub fn attack_queued(
        &mut self,
        index: usize,
        queue: QueueMode,
    ) -> Result<CommandId, ActionUiError> {
        let (actor, target) = self.leader_target(Some(index))?;
        Ok(self.queue_with(
            CoreCommand::Attack {
                actor,
                target,
                queue,
            },
            queue,
        ))
    }

    /// Queues `ModeAttack` of the leader on entity `index` with `queue`.
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `index`.
    pub fn mode_attack_queued(
        &mut self,
        mode: AttackMode,
        index: usize,
        queue: QueueMode,
    ) -> Result<CommandId, ActionUiError> {
        let (actor, target) = self.leader_target(Some(index))?;
        Ok(self.queue_with(
            CoreCommand::ModeAttack {
                actor,
                target,
                mode,
                queue,
            },
            queue,
        ))
    }

    /// Queues `CastPower` of the leader (at itself when `target` is `None`).
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `target`.
    pub fn cast_power_queued(
        &mut self,
        power: i32,
        target: Option<usize>,
        queue: QueueMode,
    ) -> Result<CommandId, ActionUiError> {
        let (actor, target) = self.leader_target(target)?;
        Ok(self.queue_with(
            CoreCommand::CastPower {
                actor,
                power,
                target,
                queue,
            },
            queue,
        ))
    }

    /// Queues `UseItem` of the leader (on itself when `target` is `None`).
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `target`.
    pub fn use_item_queued(
        &mut self,
        item: ItemId,
        target: Option<usize>,
        queue: QueueMode,
    ) -> Result<CommandId, ActionUiError> {
        let (actor, target) = self.leader_target(target)?;
        Ok(self.queue_with(
            CoreCommand::UseItem {
                actor,
                item,
                target,
                queue,
            },
            queue,
        ))
    }

    /// Queues `UseItemAt` of the leader at `point_m` (frontend metres).
    ///
    /// # Errors
    ///
    /// No leader, or a point that is not finite.
    pub fn use_item_at_queued(
        &mut self,
        item: ItemId,
        point_m: [f64; 3],
        queue: QueueMode,
    ) -> Result<CommandId, ActionUiError> {
        let (actor, _) = self.leader_target(None)?;
        let point = frontend_m_to_core(point_m).ok_or(ActionUiError::UnknownEntity)?;
        Ok(self.queue_with(
            CoreCommand::UseItemAt {
                actor,
                item,
                point,
                queue,
            },
            queue,
        ))
    }

    /// The sphere power `power` reaches when the leader uses it
    /// (`Query::PowerArea`): its radius in metres and whether it is centred
    /// on the leader. Runs a script on a copy of the world, so a caller keeps
    /// the answer.
    #[must_use]
    pub fn power_area(&self, power: i32) -> Option<(f64, bool)> {
        let actor = self.current.control.leader?;
        self.world
            .query(&[Query::PowerArea { actor, power }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::PowerArea(a) => a,
                _ => None,
            })
            .map(|a| {
                #[allow(clippy::cast_precision_loss)]
                let radius = a.radius_mm as f64 / 1000.0;
                (radius, a.centre == PowerAreaCentre::Caster)
            })
    }

    /// Who would be hit if the leader threw something with power `power` at
    /// `point_m` (frontend metres) now, by index: friend and foe, as the
    /// power's own script chooses (`World::struck_at`, ADR-0047 amendment 9).
    /// Runs that script on a copy of the world, so a caller asks through a
    /// [`StrikeWatch`].
    #[must_use]
    pub fn struck_at(&self, power: i32, point_m: [f64; 3]) -> Vec<usize> {
        let (Some(actor), Some(place)) = (self.current.control.leader, frontend_m_to_core(point_m))
        else {
            return Vec::new();
        };
        let struck = self.world.struck_at(actor, power, place);
        struck
            .into_iter()
            .filter_map(|id| self.index_of(id))
            .collect()
    }

    /// The living creatures within `radius_m` of `point_m`, by index.
    fn near(&self, point_m: [f64; 3], radius_m: f64) -> Vec<usize> {
        let is_near = |at: Position| {
            let at = core_to_frontend_m(at);
            let off = at.iter().zip(point_m).map(|(a, b)| (a - b) * (a - b));
            off.sum::<f64>() <= radius_m * radius_m
        };
        let creatures = self.current.entities.iter().filter(|view| {
            matches!(view.kind, EntityKind::Creature | EntityKind::Player)
                && is_near(view.position)
                && !self.world.is_dead(view.id)
        });
        creatures
            .filter_map(|view| self.index_of(view.id))
            .collect()
    }

    /// Queues `ClearOrders`: `actor` (the leader when `None`) loses the order
    /// `action`, or all of them when `None`.
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `actor`.
    pub fn clear_orders(
        &mut self,
        actor: Option<usize>,
        action: Option<u64>,
    ) -> Result<CommandId, ActionUiError> {
        let actor = match actor {
            Some(i) => self.entity_at(i)?,
            None => self.leader_or()?,
        };
        Ok(self.queue(CoreCommand::ClearOrders {
            actor,
            action: action.map(ActionId),
        }))
    }

    fn action_row(&self, a: &CombatActionView) -> ActionRow {
        ActionRow {
            action: a.action.0,
            kind: match a.kind {
                CombatActionKind::Attack => "attack",
                CombatActionKind::Cast => "cast",
                CombatActionKind::Item => "item",
                _ => "other",
            },
            target: a.target.and_then(|t| self.index_of(t)),
            power: a.power,
            mode: a.mode,
            item: a.item,
            order: a.order,
            point: a.point.map(core_to_frontend_m),
        }
    }

    /// One row per party member, in party order (`Query::CombatStatus`).
    #[must_use]
    pub fn combat_status(&self) -> Vec<CombatRow> {
        let tick = self.tick().0;
        let leader = self.current.control.leader;
        let views = self
            .world
            .query(&[Query::CombatStatus])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::CombatStatus(v) => Some(v),
                _ => None,
            })
            .unwrap_or_default();
        views
            .iter()
            .map(|v| {
                let entity = self.index_of(v.member);
                let sheet = self.world.sheet(v.member);
                let (max_hp, max_fp) = self.world.max_vitality(v.member).unwrap_or((0, 0));
                CombatRow {
                    entity,
                    leader: leader == Some(v.member),
                    player: self.world.player() == Some(v.member),
                    alive: entity
                        .and_then(|i| self.entity_view(i))
                        .is_some_and(|e| !e.dead),
                    tag: entity
                        .and_then(|i| self.entity_descriptor(i))
                        .and_then(|d| d.tag.as_ref())
                        .map_or_else(String::new, ToString::to_string),
                    name: self
                        .character_sheet(v.member)
                        .and_then(|s| s.name)
                        .unwrap_or_default(),
                    hp: sheet.map_or(0, |s| s.hit_points),
                    max_hp,
                    fp: sheet.map_or(0, |s| s.force_points),
                    max_fp,
                    in_combat: entity.is_some_and(|i| self.entity_in_combat(i)),
                    current: v.current.as_ref().map(|a| self.action_row(a)),
                    resumes: v.resumes.as_ref().map(|a| self.action_row(a)),
                    round: v.round.map(|r| RoundRow {
                        start: r.start.0,
                        hit: r.hit.0,
                        visual_end: r.visual_end.map(|t| t.0),
                        end: r.end.0,
                    }),
                    orders: v.orders.iter().map(|a| self.action_row(a)).collect(),
                    next_free_item: v.next_free_item.map(|t| t.0),
                    tick,
                }
            })
            .collect()
    }

    /// What the leader's attack on entity `index` would do
    /// (`Query::AttackPreview`). `mode` `None` is a plain attack.
    ///
    /// # Errors
    ///
    /// A snake-case word: `no_leader`, `unknown_target` or the core's refusal.
    pub fn attack_preview(
        &self,
        index: usize,
        mode: Option<AttackMode>,
    ) -> Result<PreviewRow, String> {
        let actor = self
            .current
            .control
            .leader
            .ok_or_else(|| "no_leader".to_owned())?;
        let target = self
            .slots
            .get(index)
            .copied()
            .ok_or_else(|| "unknown_target".to_owned())?;
        let answer = self
            .world
            .query(&[Query::AttackPreview {
                actor,
                target,
                mode,
            }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::AttackPreview(a) => Some(a),
                _ => None,
            })
            .ok_or_else(|| "no_answer".to_owned())?;
        match answer {
            Ok(view) => {
                let terms = view
                    .terms
                    .iter()
                    .map(|t| TermRow {
                        kind: match t.kind {
                            PreviewTermKind::Attack => "attack",
                            PreviewTermKind::Defence => "defence",
                            PreviewTermKind::Deflection => "deflection",
                            _ => "miss",
                        },
                        source: t
                            .source
                            .map_or_else(String::new, |s| readable(&format!("{s:?}"))),
                        value: t.value,
                    })
                    .collect();
                Ok(PreviewRow { view, terms })
            }
            Err(AttackPreviewRefusal::Attack(r)) => Err(snake_word(&format!("{r:?}"))),
            Err(other) => Err(snake_word(&format!("{other:?}"))),
        }
    }

    /// The leader's quickbar (`Query::Quickbar`), in the core's order, each
    /// line with the name of its item.
    #[must_use]
    pub fn quickbar(&self) -> Vec<QuickbarRow> {
        let Some(actor) = self.current.control.leader else {
            return Vec::new();
        };
        let entries = self
            .world
            .query(&[Query::Quickbar { actor }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::Quickbar(v) => Some(v),
                _ => None,
            })
            .unwrap_or_default();
        entries
            .into_iter()
            .map(|entry| {
                let name = self.quickbar_item_name(entry.item);
                let icon_resref = self.item_icon_resref(entry.item);
                let body_fit = self.world.item_body_fit(entry.item).unwrap_or(0);
                QuickbarRow {
                    entry,
                    name,
                    icon_resref,
                    body_fit,
                }
            })
            .collect()
    }

    /// Whether the leader is a droid (`RACIAL_TYPE_DROID`): the quick slots
    /// offer it the items made for droids.
    #[must_use]
    pub fn leader_is_droid(&self) -> bool {
        self.current
            .control
            .leader
            .is_some_and(|l| self.world.is_droid(l))
    }

    fn quickbar_item_name(&self, item: ItemId) -> String {
        self.current
            .control
            .party
            .iter()
            .find_map(|m| self.inventory(*m).into_iter().find(|v| v.item == item))
            .and_then(|v| v.text.name)
            .unwrap_or_default()
    }

    /// Why command `id` was rejected: the `Debug` name of the reason
    /// (`CannotUse(ItemThisRound)`), or "" when it was not rejected or is not
    /// known yet.
    #[must_use]
    pub fn command_reject_reason(&self, id: CommandId) -> String {
        match self.result(id) {
            Some((_, CommandOutcome::Rejected(reason))) => format!("{reason:?}"),
            _ => String::new(),
        }
    }

    /// Reads the events of one tick for the combat notices.
    pub(super) fn note_combat_ui_events(&mut self, events: &[CoreEvent]) {
        self.combat_ui.note(events, &self.slots);
        self.note_companion_hints();
    }

    /// The notices since the last call, oldest first.
    pub fn take_combat_notices(&mut self) -> Vec<CombatNotice> {
        self.combat_ui.notices.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{CastFailure, OrderDropReason};

    use super::*;

    const A: EntityId = EntityId::new(0, 0);
    const B: EntityId = EntityId::new(1, 0);

    fn slots() -> Vec<EntityId> {
        vec![A, B]
    }

    fn accepted(id: u64, action: u64) -> CoreEvent {
        CoreEvent::CommandResult {
            tick: Tick(1),
            id: CommandId(id),
            outcome: CommandOutcome::Accepted {
                action: Some(ActionId(action)),
            },
        }
    }

    fn ended(action: u64, reason: AttackEndReason) -> CoreEvent {
        CoreEvent::AttackEnded {
            tick: Tick(9),
            action: ActionId(action),
            actor: A,
            target: B,
            rounds: 1,
            reason,
        }
    }

    #[test]
    fn words_are_snake_and_readable() {
        assert_eq!(
            snake_word("NotEnoughForcePoints { needed: 1 }"),
            "not_enough_force_points"
        );
        assert_eq!(snake_word("OrderDone"), "order_done");
        assert_eq!(readable("BaseAttackBonus"), "Base attack bonus");
        assert_eq!(queue_of("order"), Some(QueueMode::Order));
        assert_eq!(queue_of("Order"), None);
    }

    #[test]
    fn enemy_sighted_carries_indices_and_the_encounter_flag() {
        let mut ui = CombatUi::default();
        ui.note(
            &[CoreEvent::EnemySighted {
                tick: Tick(5),
                hostile: B,
                observer: A,
                encounter_start: true,
            }],
            &slots(),
        );
        let n = ui.notices.pop_front().unwrap();
        assert_eq!(
            (n.kind, n.tick, n.hostile, n.observer),
            ("enemy_sighted", 5, 1, 0)
        );
        assert!(n.encounter_start);
        assert_eq!((n.actor, n.action, n.reason.as_str()), (-1, -1, ""));
    }

    #[test]
    fn a_dropped_order_names_its_reason() {
        let mut ui = CombatUi::default();
        ui.note(
            &[CoreEvent::OrderDropped {
                tick: Tick(2),
                action: ActionId(7),
                actor: A,
                reason: OrderDropReason::ClearOrders,
            }],
            &slots(),
        );
        let n = ui.notices.pop_front().unwrap();
        assert_eq!((n.kind, n.actor, n.action), ("order_dropped", 0, 7));
        assert_eq!(n.reason, "clear_orders");
        assert!(!n.encounter_start);
    }

    #[test]
    fn only_a_failed_order_is_noticed_and_it_is_forgotten_after() {
        let mut ui = CombatUi::default();
        ui.remember_order_command(CommandId(1));
        ui.remember_order_command(CommandId(2));
        // Command 3 was not an order: its action is not known.
        ui.note(
            &[accepted(1, 10), accepted(2, 11), accepted(3, 12)],
            &slots(),
        );
        ui.note(
            &[
                ended(10, AttackEndReason::OrderDone),
                ended(11, AttackEndReason::TargetDead),
                ended(12, AttackEndReason::TargetDead),
            ],
            &slots(),
        );
        assert_eq!(ui.notices.len(), 1);
        let n = ui.notices.pop_front().unwrap();
        assert_eq!((n.kind, n.action), ("order_failed", 11));
        assert_eq!(n.reason, "target_dead");
        // Forgotten: a second end of the same action says nothing.
        ui.note(&[ended(11, AttackEndReason::TargetDead)], &slots());
        assert!(ui.notices.is_empty());
        assert!(ui.order_actions.is_empty());
    }

    #[test]
    fn a_failed_cast_of_an_order_is_noticed() {
        let mut ui = CombatUi::default();
        ui.remember_order_command(CommandId(4));
        ui.note(&[accepted(4, 20)], &slots());
        ui.note(
            &[CoreEvent::CastFailed {
                tick: Tick(3),
                action: ActionId(20),
                caster: A,
                spell: 1,
                reason: CastFailure::TargetDead,
            }],
            &slots(),
        );
        let n = ui.notices.pop_front().unwrap();
        assert_eq!((n.kind, n.reason.as_str()), ("order_failed", "target_dead"));
    }

    #[test]
    fn a_dropped_order_is_forgotten_so_its_end_is_silent() {
        let mut ui = CombatUi::default();
        ui.remember_order_command(CommandId(1));
        ui.note(&[accepted(1, 5)], &slots());
        ui.note(
            &[
                CoreEvent::OrderDropped {
                    tick: Tick(2),
                    action: ActionId(5),
                    actor: A,
                    reason: OrderDropReason::Replaced,
                },
                ended(5, AttackEndReason::ActorDead),
            ],
            &slots(),
        );
        assert_eq!(ui.notices.len(), 1);
    }

    #[test]
    fn the_notice_queue_keeps_the_newest_and_reset_empties_it() {
        let mut ui = CombatUi::default();
        for i in 0..(NOTICE_CAP as u64 + 6) {
            ui.note(
                &[CoreEvent::EnemySighted {
                    tick: Tick(i),
                    hostile: B,
                    observer: A,
                    encounter_start: false,
                }],
                &slots(),
            );
        }
        assert_eq!(ui.notices.len(), NOTICE_CAP);
        assert_eq!(ui.notices.front().unwrap().tick, 6);
        ui.remember_order_command(CommandId(1));
        ui.reset();
        assert!(ui.notices.is_empty() && ui.order_commands.is_empty());
    }

    #[test]
    fn the_remembered_ids_are_bounded() {
        let mut ui = CombatUi::default();
        for i in 0..(ORDER_MEMORY as u64 + 10) {
            ui.remember_order_command(CommandId(i));
        }
        assert_eq!(ui.order_commands.len(), ORDER_MEMORY);
        assert!(!ui.order_commands.contains(&CommandId(0)));
    }

    #[test]
    fn an_unknown_entity_is_minus_one() {
        let mut ui = CombatUi::default();
        ui.note(
            &[CoreEvent::EnemySighted {
                tick: Tick(1),
                hostile: EntityId::new(9, 0),
                observer: A,
                encounter_start: false,
            }],
            &slots(),
        );
        assert_eq!(ui.notices[0].hostile, -1);
    }
}
