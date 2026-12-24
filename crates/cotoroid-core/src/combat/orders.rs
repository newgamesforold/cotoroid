// SPDX-License-Identifier: GPL-3.0-or-later

//! The player's combat orders (ADR-0047 section 1) and `Query::CombatStatus`
//! (section 5).
//!
//! Each creature has a list of at most [`MAX_ORDERS`] ready actions, held
//! outside its action queue so that a script's `ClearAllActions` leaves it
//! alone. The order phase, between the command and action phases, moves the
//! first order to the front of the queue when the actor is free: nothing is
//! at the front, or an attack that has no round in progress and is not an
//! order itself. The attack behind is untouched and resumes when the order
//! ends; a feat order with nothing behind it carries on as the default attack
//! (amendment 2).
//!
//! Nothing here names a module, tag, power or item of the game.

use cotoroid_protocol::{
    ActionId, CombatActionKind, CombatActionView, CombatRoundView, CommandClass, CoreEvent,
    EntityId, MemberCombatView, OrderDropReason, SteerStopReason, Tick,
};

use crate::locomotion::Locomotion;
use crate::script::{Action, QueuedAction};
use crate::world::World;

/// How many orders a creature can hold (one hints page is the only
/// figure known).
pub const MAX_ORDERS: usize = 4;

impl World {
    /// How many orders `actor` holds.
    #[must_use]
    pub(crate) fn order_count(&self, actor: EntityId) -> usize {
        self.combat.orders.get(&actor).map_or(0, |l| l.len())
    }

    /// Whether `action` is on `actor`'s order list.
    #[must_use]
    pub(crate) fn has_order(&self, actor: EntityId, action: ActionId) -> bool {
        self.combat
            .orders
            .get(&actor)
            .is_some_and(|l| l.iter().any(|q| q.id == action))
    }

    /// Adds an accepted order to the end of `actor`'s list.
    pub(crate) fn push_order(&mut self, actor: EntityId, id: ActionId, action: Action) {
        self.combat
            .orders
            .entry(actor)
            .or_default()
            .push_back(QueuedAction {
                id,
                action,
                started: false,
                user: false,
            });
    }

    /// Removes every order of `actor`, reporting each.
    pub(crate) fn drop_orders(&mut self, actor: EntityId, reason: OrderDropReason) {
        let Some(list) = self.combat.orders.remove(&actor) else {
            return;
        };
        let tick = self.tick();
        for q in list {
            self.out.push(CoreEvent::OrderDropped {
                tick,
                action: q.id,
                actor,
                reason,
            });
        }
    }

    /// Removes one order of `actor`, reporting it. Nothing happens when it
    /// is not on the list.
    pub(crate) fn drop_order(&mut self, actor: EntityId, action: ActionId) {
        let Some(list) = self.combat.orders.get_mut(&actor) else {
            return;
        };
        let before = list.len();
        list.retain(|q| q.id != action);
        let removed = list.len() != before;
        if list.is_empty() {
            self.combat.orders.remove(&actor);
        }
        if removed {
            let tick = self.tick();
            self.out.push(CoreEvent::OrderDropped {
                tick,
                action,
                actor,
                reason: OrderDropReason::ClearOrders,
            });
        }
    }

    /// Every order of the world is dropped as the party leaves the module:
    /// their handles mean nothing in the next one.
    pub(crate) fn drop_orders_for_transition(&mut self) {
        let actors: Vec<EntityId> = self.combat.orders.keys().copied().collect();
        for actor in actors {
            self.drop_orders(actor, OrderDropReason::ModuleChange);
        }
    }

    /// A `Replace` on an attack keeps orders, also one already fed that has
    /// not committed yet (it may be walking): it goes back to the head of
    /// the list, unreported, and is fed again ahead of the new attack.
    pub(crate) fn take_back_fed_order(&mut self, actor: EntityId) {
        let Some(obj) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
        else {
            return;
        };
        let fed = obj.actions.front().is_some_and(|q| {
            !q.action.is_committed()
                && match &q.action {
                    Action::Attack(a) => a.order,
                    Action::Cast(c) => c.order,
                    _ => false,
                }
        });
        if !fed {
            return;
        }
        let Some(mut q) = obj.actions.pop_front() else {
            return;
        };
        q.started = false;
        match &mut q.action {
            Action::Attack(a) => {
                a.approach = None;
                a.plans = 0;
            }
            Action::Cast(c) => {
                c.approach = None;
                c.plans = 0;
            }
            _ => {}
        }
        self.combat.orders.entry(actor).or_default().push_front(q);
    }

    fn order_may_feed(&self, actor: EntityId) -> bool {
        if !self.control.in_party(actor)
            || self.is_dead(actor)
            || !self.commandable(actor)
            || self.is_staged(actor)
            || self
                .control
                .check_class(Some(CommandClass::Interaction))
                .is_err()
        {
            return false;
        }
        let Some(obj) = self.script.as_deref().and_then(|s| s.objects.get(&actor)) else {
            return false;
        };
        // A queued plain attack takes its turn when the attack in progress has
        // ended; anything else goes ahead of an attack between its rounds.
        let waits_its_turn = self
            .combat
            .orders
            .get(&actor)
            .and_then(|l| l.front())
            .is_some_and(|q| matches!(&q.action, Action::Attack(a) if a.until_dead));
        match obj.actions.front() {
            None => true,
            Some(_) if waits_its_turn => false,
            Some(q) => matches!(&q.action, Action::Attack(a) if a.round.is_none() && !a.order),
        }
    }

    /// Whether a feat order at the front of `actor`'s queue, whose round has
    /// ended with its target still a living enemy, becomes the default attack
    /// on that target: nothing stands behind it to hand back to, and the next
    /// order is not a plain attack (that one needs the front empty).
    pub(crate) fn order_carries_on(&self, actor: EntityId) -> bool {
        let alone = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&actor))
            .is_some_and(|o| o.actions.len() == 1);
        let plain_next = self
            .combat
            .orders
            .get(&actor)
            .and_then(|l| l.front())
            .is_some_and(|q| matches!(&q.action, Action::Attack(a) if a.until_dead));
        alone && !plain_next
    }

    /// The phase between commands and actions: in entity order, the first
    /// order of each free actor goes to the front of its queue.
    pub(crate) fn order_phase(&mut self) {
        if self.combat.orders.is_empty() {
            return;
        }
        let actors: Vec<EntityId> = self.combat.orders.keys().copied().collect();
        for actor in actors {
            if !self.order_may_feed(actor) {
                continue;
            }
            let Some(list) = self.combat.orders.get_mut(&actor) else {
                continue;
            };
            let Some(order) = list.pop_front() else {
                continue;
            };
            if list.is_empty() {
                self.combat.orders.remove(&actor);
            }
            // The order decides where the actor goes now; the attack behind
            // plans its walk afresh when it resumes.
            let stop = match &order.action {
                Action::Cast(_) => SteerStopReason::Cast,
                _ => SteerStopReason::Attack,
            };
            self.replace_locomotion(actor, Locomotion::Idle, Some(stop));
            if let Some(obj) = self
                .script
                .as_deref_mut()
                .and_then(|s| s.objects.get_mut(&actor))
            {
                if let Some(QueuedAction {
                    action: Action::Attack(behind),
                    ..
                }) = obj.actions.front_mut()
                {
                    behind.approach = None;
                    behind.plans = 0;
                }
                obj.actions.push_front(order);
            }
            self.combat.stats.orders_fed += 1;
        }
    }

    /// While an order is at the front of `member`'s queue, or a committed
    /// action that has been told to give way: the attack behind it, which
    /// takes over when it ends (ADR-0047 amendment 2 for the second case: the
    /// plan shows the pick that waits for the swing in progress).
    fn resuming_attack(&self, member: EntityId) -> Option<QueuedAction> {
        let actions = &self.script.as_deref()?.objects.get(&member)?.actions;
        let gives_way = match &actions.front()?.action {
            Action::Attack(a) => a.order || a.deferred.is_some(),
            Action::Cast(c) => c.order || c.deferred.is_some(),
            _ => false,
        };
        if !gives_way {
            return None;
        }
        actions
            .iter()
            .skip(1)
            .find(|q| matches!(&q.action, Action::Attack(a) if !a.order))
            .cloned()
    }

    /// `Query::CombatStatus`: each party member, in party order.
    #[must_use]
    pub fn combat_status_view(&self) -> Vec<MemberCombatView> {
        let now = self.tick().0;
        self.control
            .party()
            .iter()
            .map(|&member| {
                let front = self
                    .script
                    .as_deref()
                    .and_then(|s| s.objects.get(&member))
                    .and_then(|o| o.actions.front());
                MemberCombatView {
                    member,
                    current: front.map(combat_action_view),
                    round: front.and_then(round_view),
                    resumes: self
                        .resuming_attack(member)
                        .as_ref()
                        .map(combat_action_view),
                    orders: self
                        .combat
                        .orders
                        .get(&member)
                        .map(|l| l.iter().map(combat_action_view).collect())
                        .unwrap_or_default(),
                    next_free_item: self
                        .combat
                        .next_free_item_at
                        .get(&member)
                        .copied()
                        .filter(|&at| now < at && self.in_combat(member))
                        .map(Tick),
                }
            })
            .collect()
    }
}

fn combat_action_view(q: &QueuedAction) -> CombatActionView {
    let mut view = CombatActionView {
        order: false,
        action: q.id,
        kind: CombatActionKind::Other,
        target: None,
        point: None,
        power: None,
        mode: None,
        item: None,
    };
    match &q.action {
        Action::Attack(a) => {
            view.kind = CombatActionKind::Attack;
            view.order = a.order;
            view.target = Some(a.target);
            view.mode = a
                .round
                .as_ref()
                .and_then(|r| r.mode)
                .or(a.mode)
                .map(|m| m.mode);
        }
        Action::Cast(c) => {
            view.kind = if c.item.is_some() {
                CombatActionKind::Item
            } else {
                CombatActionKind::Cast
            };
            view.target = c.target.object();
            view.point = c.target.location().map(|l| l.position());
            view.power = Some(c.spell);
            view.order = c.order;
            view.item = c.item;
        }
        _ => {}
    }
    view
}

fn round_view(q: &QueuedAction) -> Option<CombatRoundView> {
    match &q.action {
        Action::Attack(a) => a.round.as_ref().map(|r| CombatRoundView {
            start: Tick(r.start),
            hit: Tick(r.hit_tick),
            visual_end: r.visual_end_tick.map(Tick),
            end: Tick(r.end_tick),
        }),
        Action::Cast(c) => c.round.map(|r| CombatRoundView {
            start: Tick(r.start),
            hit: Tick(r.impact_tick),
            visual_end: None,
            end: Tick(r.end_tick),
        }),
        _ => None,
    }
}
