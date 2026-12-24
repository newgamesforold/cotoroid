// SPDX-License-Identifier: GPL-3.0-or-later

//! Action queues (ADR-0012 section 5): one step of the front action per
//! object per tick.

use cotoroid_protocol::{
    CoreEvent, EntityId, EntityKind, Facing, Position, ScriptObject, ScriptSource, SteerStopReason,
};

use super::animation;
use super::state::{Action, MoveGoal, QueuedAction};

/// A forced move that is not under way plans again every this many ticks
/// (1 s) until it arrives or runs out of time (ADR-0012 amendment 5).
const FORCE_REPLAN_TICKS: u64 = 60;
/// `ANIMATION_PLACEABLE_ACTIVATE` and `_DEACTIVATE` (nwscript).
const ANIMATION_PLACEABLE_ACTIVATE: i32 = 200;
const ANIMATION_PLACEABLE_DEACTIVATE: i32 = 201;
/// `ANIMATION_PLACEABLE_OPEN` and `_CLOSE` (nwscript).
const ANIMATION_PLACEABLE_OPEN: i32 = 202;
const ANIMATION_PLACEABLE_CLOSE: i32 = 203;

use crate::locomotion::{Locomotion, MoveCause};
use crate::world::{World, from_mm3, to_mm3};

/// What the front action needs done, decided while the queue is borrowed.
enum Step {
    Nothing,
    Run(Box<cotoroid_ncs::vm::Continuation>),
    /// A move starts its path; `true` walks it (`bRun` false).
    StartMove(Position, bool),
    /// A forced move starts (or tries again) its path (ADR-0012 amendment
    /// 5). A failed plan is not the end of the action: the timeout is.
    ForceStart(Position, bool),
    /// A forced move ran out of time: the subject is placed at the goal.
    ForceJump(Position),
    /// A forced move whose path ended short plans again.
    ForceRestart,
    /// `ActionMoveAwayFromObject` reached the front.
    MoveAway {
        from: ScriptObject,
        range_mm: i64,
        walk: bool,
    },
    Done,
    Arrived,
    /// A started move whose path is no longer the one being walked.
    MoveEnded,
    Jump(Position, Option<Facing>),
    /// The animation action reached the front: start it.
    BeginAnimation {
        animation: i32,
        speed_milli: u32,
        duration_ticks: i64,
    },
    /// `ActionStartConversation` reached the front (ADR-0018).
    StartConversation {
        target: Option<ScriptObject>,
        dialogue: String,
        use_leader: bool,
        scene: bool,
    },
    /// `ActionPauseConversation` / `ActionResumeConversation`.
    Pause(bool),
    /// A short action.
    Quick(super::state::QuickAct),
    /// An interaction (ADR-0020): stepped by `crate::interact`.
    Interact(crate::interact::InteractAction),
    /// An item action (ADR-0025): done in the tick it reaches the front.
    Item(crate::items::ItemAction),
    /// An attack (ADR-0022): stepped by `crate::combat`.
    Attack(crate::combat::AttackAction),
    /// A Force power cast (ADR-0028): stepped by `crate::powers`.
    Cast(crate::powers::CastAction),
    /// `ActionRandomWalk` (ADR-0012 amendment 11).
    RandomWalk(super::random_walk::RandomWalk),
    /// `ActionFollowOwner`.
    FollowOwner(super::follow_owner::FollowOwner),
    /// `ActionForceFollowObject`.
    FollowObject(super::follow_object::FollowObject),
    /// A skill attempt (ADR-0042): stepped by `crate::use_actions::skill`.
    Skill(crate::use_actions::SkillAction),
}

fn ground_distance_sq(a: Position, b: Position) -> i128 {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    dx * dx + dy * dy
}

impl World {
    /// The position of a script object (entities only).
    pub(crate) fn object_position(&self, object: ScriptObject) -> Option<Position> {
        match object {
            ScriptObject::Entity(id) => self.entities.get(&id).map(|e| e.position),
            _ => None,
        }
    }

    fn goal_position(&self, goal: MoveGoal) -> Option<Position> {
        match goal {
            MoveGoal::Point(p) => Some(p),
            MoveGoal::Object(o) => self.object_position(o),
        }
    }

    /// Step 2 of the tick: the module's, the area's and then every entity's
    /// front action, in handle order.
    pub(crate) fn action_phase(&mut self) {
        let Some(state) = self.script.as_ref() else {
            return;
        };
        let mut owners = Vec::new();
        if !state.module.actions.is_empty() {
            owners.push(ScriptObject::Module);
        }
        if !state.area.actions.is_empty() {
            owners.push(ScriptObject::Area);
        }
        owners.extend(
            state
                .objects
                .iter()
                .filter(|(_, o)| !o.actions.is_empty())
                .map(|(id, _)| ScriptObject::Entity(*id)),
        );
        for owner in owners {
            self.step_action(owner);
        }
    }

    fn step_action(&mut self, owner: ScriptObject) {
        let entity = match owner {
            ScriptObject::Entity(id) => Some(id),
            _ => None,
        };
        let position = entity.and_then(|id| {
            self.entities
                .get(&id)
                .map(|e| (e.position, e.locomotion.cause()))
        });
        let front = self
            .script
            .as_ref()
            .and_then(|s| s.obj(owner))
            .and_then(|o| o.actions.front().cloned());
        let Some(front) = front else {
            return;
        };
        // A dead creature does not walk (ADR-0022 amendment 30): a move a
        // script queued on the body after its death ends where it lies,
        // and a forced move is not placed at its goal either.
        // An immobile creature's move ends where it stands (ADR-0015
        // amendment 15).
        if let Some(id) = entity
            && (self.is_dead(id) || self.is_immobile(id))
            && matches!(
                front.action,
                Action::MoveTo { .. } | Action::MoveAway { .. }
            )
        {
            self.pop_action(owner);
            return;
        }
        // `GetAttemptedMovementTarget` (ADR-0012 amendment 5).
        if let Action::MoveTo {
            goal: MoveGoal::Object(target),
            ..
        } = &front.action
            && let Some(o) = self.script.as_mut().and_then(|s| s.obj_mut(owner))
        {
            o.last_move_target = Some(*target);
        }
        // A state effect holds the queue (ADR-0026), and so does a
        // rise; a combat round
        // or a cast in progress is committed and finishes (ADR-0028).
        if let Some(id) = entity
            && (self.effects.holds(id) || self.rise.is_rising(id))
            && !front.action.is_committed()
        {
            return;
        }
        // A long request makes its identical followers redundant,
        // before the completion decision.
        if let Action::Animate { duration_ticks, .. } = &front.action
            && u64::try_from(*duration_ticks).unwrap_or(0)
                >= animation::LONG_REQUEST_SECONDS * u64::from(crate::world::TICK_RATE_HZ)
        {
            self.drop_redundant_followers(owner);
        }
        let front_id = front.id;
        let step = match front.action {
            Action::DoCommand(cont) => {
                let over_budget = self
                    .script
                    .as_ref()
                    .is_some_and(|s| s.tick_instructions >= s.config.tick_instructions);
                if over_budget {
                    Step::Nothing
                } else {
                    Step::Run(cont)
                }
            }
            Action::Wait { ticks_left } => {
                let left = ticks_left.saturating_sub(1);
                if left == 0 {
                    Step::Done
                } else {
                    if let Some(Action::Wait { ticks_left }) = self
                        .script
                        .as_mut()
                        .and_then(|s| s.obj_mut(owner))
                        .and_then(|o| o.actions.front_mut())
                        .map(|q| &mut q.action)
                    {
                        *ticks_left = left;
                    }
                    Step::Nothing
                }
            }
            Action::MoveTo {
                goal,
                range_mm,
                started,
                force_ticks_left: Some(left),
                walk,
            } => match (position, self.goal_position(goal)) {
                (Some((here, cause)), Some(there)) => {
                    let range = i128::from(range_mm.max(0));
                    if ground_distance_sq(here, there) <= range * range {
                        Step::Arrived
                    } else if left <= 1 {
                        Step::ForceJump(there)
                    } else {
                        let left = left - 1;
                        if let Some(Action::MoveTo {
                            force_ticks_left, ..
                        }) = self
                            .script
                            .as_mut()
                            .and_then(|s| s.obj_mut(owner))
                            .and_then(|o| o.actions.front_mut())
                            .map(|q| &mut q.action)
                        {
                            *force_ticks_left = Some(left);
                        }
                        let ended_at_goal = entity
                            .and_then(|id| self.entities.get(&id))
                            .is_some_and(|e| e.arrived == Some(MoveCause::Action(front_id)));
                        if !started {
                            Step::ForceStart(there, walk)
                        } else if cause == Some(MoveCause::Action(front_id)) {
                            Step::Nothing
                        } else if ended_at_goal {
                            Step::Arrived
                        } else if left % FORCE_REPLAN_TICKS == 0 {
                            Step::ForceRestart
                        } else {
                            Step::Nothing
                        }
                    }
                }
                _ => Step::Done,
            },
            Action::MoveAway {
                from,
                range_mm,
                walk,
            } => Step::MoveAway {
                from,
                range_mm,
                walk,
            },
            Action::MoveTo {
                goal,
                range_mm,
                started,
                walk,
                ..
            } => match (position, self.goal_position(goal)) {
                (Some((here, cause)), Some(there)) => {
                    let range = i128::from(range_mm.max(0));
                    if ground_distance_sq(here, there) <= range * range {
                        Step::Arrived
                    } else if started {
                        // Under way while the path is the one this action
                        // planned (ADR-0015 decision 2).
                        if cause == Some(MoveCause::Action(front_id)) {
                            Step::Nothing
                        } else {
                            Step::MoveEnded
                        }
                    } else {
                        Step::StartMove(there, walk)
                    }
                }
                _ => Step::Done,
            },
            Action::JumpTo { goal, facing } => match self.goal_position(goal) {
                Some(p) if entity.is_some() => Step::Jump(p, facing),
                _ => Step::Done,
            },
            Action::Animate {
                animation,
                speed_milli,
                duration_ticks,
                ticks_left: None,
            } => Step::BeginAnimation {
                animation,
                speed_milli,
                duration_ticks,
            },
            Action::Animate {
                ticks_left: Some(ticks_left),
                ..
            } => {
                let left = ticks_left.saturating_sub(1);
                if left == 0 {
                    Step::Done
                } else {
                    if let Some(Action::Animate { ticks_left, .. }) = self
                        .script
                        .as_mut()
                        .and_then(|s| s.obj_mut(owner))
                        .and_then(|o| o.actions.front_mut())
                        .map(|q| &mut q.action)
                    {
                        *ticks_left = Some(left);
                    }
                    Step::Nothing
                }
            }
            // It waits at the front while a film has just been asked for.
            Action::StartConversation { .. } if self.film_holds_conversations() => Step::Nothing,
            Action::StartConversation {
                target,
                dialogue,
                use_leader,
                scene,
                ..
            } => Step::StartConversation {
                target,
                dialogue,
                use_leader,
                scene,
            },
            Action::PauseConversation(paused) => Step::Pause(paused),
            Action::Interact(a) => Step::Interact(a),
            Action::Item(a) => Step::Item(a),
            Action::Attack(a) => Step::Attack(a),
            Action::Cast(a) => Step::Cast(a),
            Action::RandomWalk(rw) => Step::RandomWalk(rw),
            Action::FollowOwner(f) => Step::FollowOwner(f),
            Action::FollowObject(f) => Step::FollowObject(f),
            Action::Quick(q) => Step::Quick(q),
            Action::Skill(a) => Step::Skill(a),
        };
        match step {
            Step::Nothing => {}
            Step::Done => self.pop_action(owner),
            Step::Arrived => {
                self.pop_action(owner);
                if let Some(s) = self.script.as_mut() {
                    s.stats.moves_arrived += 1;
                }
                // Arrived within range before the path ended: the path is
                // done, not interrupted.
                if let Some(e) = entity.and_then(|id| self.entities.get_mut(&id))
                    && e.locomotion.cause() == Some(MoveCause::Action(front_id))
                {
                    e.locomotion = Locomotion::Idle;
                }
            }
            Step::MoveEnded => {
                self.pop_action(owner);
                let ended_at_goal = entity
                    .and_then(|id| self.entities.get(&id))
                    .is_some_and(|e| e.arrived == Some(MoveCause::Action(front_id)));
                if ended_at_goal && let Some(s) = self.script.as_mut() {
                    s.stats.moves_ended_out_of_range += 1;
                }
            }
            Step::Run(cont) => {
                self.pop_action(owner);
                self.run_continuation(owner, ScriptSource::DoCommand, &cont, None);
            }
            Step::StartMove(there, walk) => {
                let Some(id) = entity else {
                    self.pop_action(owner);
                    return;
                };
                let Ok(planned) = self.plan_move_party(id, there) else {
                    if let Some(s) = self.script.as_mut() {
                        s.stats.moves_failed += 1;
                    }
                    self.pop_action(owner);
                    return;
                };
                self.begin_move_at(
                    id,
                    planned,
                    MoveCause::Action(front_id),
                    SteerStopReason::ScriptedMove,
                    walk,
                );
                if let Some(Action::MoveTo { started, .. }) = self
                    .script
                    .as_mut()
                    .and_then(|s| s.obj_mut(owner))
                    .and_then(|o| o.actions.front_mut())
                    .map(|q| &mut q.action)
                {
                    *started = true;
                }
            }
            Step::ForceStart(there, walk) => {
                if let Some(id) = entity {
                    match self.plan_move_party(id, there) {
                        Ok(planned) => {
                            self.begin_move_at(
                                id,
                                planned,
                                MoveCause::Action(front_id),
                                SteerStopReason::ScriptedMove,
                                walk,
                            );
                            self.objects.stats.forced_started += 1;
                        }
                        Err(_) => self.objects.stats.forced_unplannable += 1,
                    }
                }
                self.set_front_started(owner, true);
            }
            Step::ForceRestart => self.set_front_started(owner, false),
            Step::ForceJump(there) => {
                self.pop_action(owner);
                self.objects.stats.forced_timeouts += 1;
                if let Some(id) = entity {
                    self.teleport(id, there, None);
                }
            }
            Step::MoveAway {
                from,
                range_mm,
                walk,
            } => {
                // The action became a move to the point (stepped in this
                // tick, like any move), or ended at once.
                if self.start_move_away(owner, from, range_mm, walk) {
                    self.step_action(owner);
                }
                return;
            }
            Step::Jump(p, facing) => {
                self.pop_action(owner);
                if let Some(id) = entity {
                    self.jump_safely(id, p, facing);
                }
            }
            Step::StartConversation {
                target,
                dialogue,
                use_leader,
                scene,
            } => {
                // A scripted start never closes the
                // distance, whatever `bIgnoreStartRange` says.
                // A start that finds a conversation running or
                // pending stays at the front and is retried next tick
                // instead of being dropped. Provisional exception (ADR-0018
                // amendment 15): the owner of a paused conversation does not
                // wait, because the resume that would end the wait may sit
                // behind the start in this same queue. Its start goes on and
                // is refused as busy, as before. A trigger's (or
                // other non-conversing object's) start is refused as busy
                // too (ADR-0018 amendment 18): one banter per trigger. So is
                // a request by the conversation's owner for the conversation it is in the middle
                // of (ADR-0018 amendment 36).
                if self.busy()
                    && !self.drops_start_while_busy(owner)
                    && !self.asks_for_the_running_conversation(owner, &dialogue)
                {
                    return;
                }
                self.pop_action(owner);
                self.action_start_conversation(owner, target, &dialogue, use_leader, scene);
            }
            Step::Pause(paused) => {
                self.pop_action(owner);
                self.pause_conversation(paused);
            }
            Step::Interact(a) => self.step_interact(owner, front_id, a),
            Step::Item(a) => {
                self.pop_action(owner);
                self.run_item_action(owner, &a);
            }
            Step::Attack(a) => self.step_attack(owner, front_id, a),
            Step::Cast(a) => self.step_cast(owner, front_id, a),
            Step::RandomWalk(rw) => self.step_random_walk(owner, front_id, rw),
            Step::FollowOwner(f) => {
                // A follow that became a move starts it in this tick, as a
                // moved-away action does.
                if self.step_follow_owner(owner, front_id, f) {
                    self.step_action(owner);
                    return;
                }
            }
            Step::FollowObject(f) => self.step_follow_object(owner, front_id, f),
            Step::Quick(q) => {
                self.pop_action(owner);
                self.run_quick_action(owner, q);
            }
            Step::Skill(a) => self.step_skill(owner, front_id, a),
            Step::BeginAnimation {
                animation,
                speed_milli,
                duration_ticks,
            } => {
                // The first step counts as the first tick of the animation:
                // an animation of n ticks holds the queue for n steps.
                let occupy = self.begin_animation(owner, animation, speed_milli, duration_ticks);
                if occupy <= 1 {
                    self.pop_action(owner);
                } else if let Some(Action::Animate { ticks_left, .. }) = self
                    .script
                    .as_mut()
                    .and_then(|s| s.obj_mut(owner))
                    .and_then(|o| o.actions.front_mut())
                    .map(|q| &mut q.action)
                {
                    *ticks_left = Some(occupy - 1);
                }
            }
        }
        // The front action has been stepped: it has started (ADR-0015
        // decision 3 tells started from queued actions).
        if let Some(q) = self
            .script
            .as_mut()
            .and_then(|s| s.obj_mut(owner))
            .and_then(|o| o.actions.front_mut())
            && q.id == front_id
        {
            q.started = true;
        }
    }

    /// Sets the `started` flag of a forced move at the front of `owner`'s
    /// queue (`MoveTo` only).
    fn set_front_started(&mut self, owner: ScriptObject, value: bool) {
        if let Some(Action::MoveTo { started, .. }) = self
            .script
            .as_mut()
            .and_then(|s| s.obj_mut(owner))
            .and_then(|o| o.actions.front_mut())
            .map(|q| &mut q.action)
        {
            *started = value;
        }
    }

    pub(crate) fn pop_action(&mut self, owner: ScriptObject) {
        self.debug_action_done(owner);
        if let Some(o) = self.script.as_mut().and_then(|s| s.obj_mut(owner)) {
            o.actions.pop_front();
        }
    }

    /// Moves an entity at once (snapped to the walkmesh when the point is on
    /// it) and stops any movement in progress. Emits `EntityMoved` when the
    /// position changed.
    pub(crate) fn teleport(&mut self, id: EntityId, to: Position, facing: Option<Facing>) {
        // A jump ends a push in flight where it stands.
        self.end_push_flight(id);
        let tick = self.tick();
        let snapped = self
            .walkmesh()
            .and_then(|w| w.snap(to_mm3(to)))
            .map_or(to, from_mm3);
        let Some(e) = self.entities.get_mut(&id) else {
            return;
        };
        let from = e.position;
        e.position = snapped;
        if let Some(f) = facing {
            e.facing = f;
        }
        self.replace_locomotion(id, Locomotion::Idle, Some(SteerStopReason::Teleport));
        if from != snapped {
            self.out.push(CoreEvent::EntityMoved {
                tick,
                entity: id,
                from,
                to: snapped,
            });
        }
    }

    /// Starts an animation on `owner`: resolves the constant to an animation
    /// of the entity's model, emits `AnimationStarted` and returns how many
    /// ticks the animation holds an action queue (0 when it takes no time:
    /// an unknown constant, an object that is not an entity, or an
    /// indefinite loop). See `script/animation.rs` for the rules.
    pub(crate) fn begin_animation(
        &mut self,
        owner: ScriptObject,
        animation: i32,
        speed_milli: u32,
        duration_ticks: i64,
    ) -> u64 {
        self.start_animation(owner, animation, speed_milli, duration_ticks, false)
    }

    /// A direct state request: the animation starts at once,
    /// at the entity's own speed, with no action. Never holds a queue.
    pub(crate) fn begin_animation_direct(&mut self, owner: ScriptObject, animation: i32) {
        self.start_animation(owner, animation, 1000, -1, true);
    }

    /// The clip a script's animation number asks an entity of `kind` for: a
    /// row of `animations.2da` ([`animation::script_row`]) or a constant of
    /// the tables. `None`: unknown.
    pub(crate) fn script_clip(
        &self,
        kind: EntityKind,
        animation: i32,
    ) -> Option<animation::ScriptClip> {
        let above = self.game.traits().script_animation_rows_above;
        let Some(row) = animation::script_row(kind, animation, above) else {
            return animation::spec_for(kind, animation)
                .or_else(|| {
                    self.game
                        .traits()
                        .worship_meditates
                        .then(|| animation::worship_spec(kind, animation))
                        .flatten()
                })
                .map(Into::into);
        };
        let catalog = &self.combat.animation_catalog;
        Some(animation::ScriptClip {
            kind: if catalog.row_loops(row) {
                animation::AnimationKind::Loop
            } else {
                animation::AnimationKind::Once
            },
            names: vec![catalog.row_name(row)?.to_owned()],
        })
    }

    fn start_animation(
        &mut self,
        owner: ScriptObject,
        animation: i32,
        speed_milli: u32,
        duration_ticks: i64,
        direct: bool,
    ) -> u64 {
        let tick = self.tick();
        let ScriptObject::Entity(id) = owner else {
            if let Some(s) = self.script.as_mut() {
                s.stats.animation_no_entity += 1;
            }
            return 0;
        };
        let Some(kind) = self.entities.get(&id).map(|e| e.kind) else {
            return 0;
        };
        // A placeable switching on or off plays its switching clip unless it
        // is already in that state (`animation::placeable_switch_spec`).
        let switch = if kind == EntityKind::Placeable {
            let current = self.placeable_animation_state(id);
            let shown_open = match current {
                crate::interact::PLACEABLE_STATE_OPEN => true,
                crate::interact::PLACEABLE_STATE_CLOSED => false,
                _ => self.interactable(id).is_some_and(|i| i.open),
            };
            animation::placeable_switch_spec(animation, current, shown_open)
        } else {
            None
        };
        let clip = match switch {
            Some(spec) => Some(animation::ScriptClip::from(spec)),
            None => self.script_clip(kind, animation),
        };
        let Some(state) = self.script.as_mut() else {
            return 0;
        };
        let Some(clip) = clip else {
            *state.stats.animations_unknown.entry(animation).or_insert(0) += 1;
            return 0;
        };
        // A placeable told to activate or deactivate stays so: it rests in that
        // state's clip afterwards, as one whose `AnimationState` starts it so
        // (KotOR.js 002dfe03 `ModulePlaceable.setAnimationState`). The hologram
        // pedestals of `tar_m03ad` start deactivated and are lit this way.
        let rest = match (kind, animation) {
            (EntityKind::Placeable, ANIMATION_PLACEABLE_ACTIVATE) => {
                Some(crate::interact::PLACEABLE_STATE_ACTIVATED)
            }
            (EntityKind::Placeable, ANIMATION_PLACEABLE_DEACTIVATE) => {
                Some(crate::interact::PLACEABLE_STATE_DEACTIVATED)
            }
            // A scripted open rests in the open pose and a
            // scripted close in the closed one (2), even on a placeable whose
            // open flag is set. The open flag (contents, `GetIsOpen`) is not
            // changed: only the pose.
            (EntityKind::Placeable, ANIMATION_PLACEABLE_OPEN) => {
                Some(crate::interact::PLACEABLE_STATE_OPEN)
            }
            (EntityKind::Placeable, ANIMATION_PLACEABLE_CLOSE) => {
                Some(crate::interact::PLACEABLE_STATE_CLOSED)
            }
            _ => None,
        };
        let model = state.animations.get(&id).map(|m| m.as_ref());
        let plan = if direct {
            animation::plan_direct(&clip, model)
        } else {
            animation::plan_clip(&clip, model, speed_milli, duration_ticks)
        };
        state.stats.animations_started += 1;
        if plan.length_missing {
            state.stats.animation_length_unavailable += 1;
        }
        let counters = &mut state.animation_counters;
        counters.direct_requests += u64::from(direct);
        counters.fell_back_to_default += u64::from(plan.fell_back);
        counters.nonpositive_length += u64::from(plan.length_nonpositive);
        if let Some(rest) = rest
            && let Some(data) = self.entities.get_mut(&id).and_then(|e| e.interact.as_mut())
        {
            data.animation_state = rest;
        }
        self.out.push(CoreEvent::AnimationStarted {
            tick,
            entity: id,
            animation: plan.name,
            looping: plan.looping,
            speed_milli,
            ticks: plan.play_ticks,
        });
        plan.occupy_ticks
    }

    /// `PlayAnimation`'s clearing: ends what the owner's
    /// queue holds that a steer would end (everything that has not started,
    /// and every started action that is not committed, `steer_cancels`),
    /// stops the owner's movement, and leaves a committed action (a combat
    /// round or a cast in progress) where it is: it refuses cancellation.
    /// With `keep_starts` (a script's `PlayAnimation`), every queued
    /// `ActionStartConversation` stays too, in its order, as a script's
    /// `ClearAllActions` keeps it (ADR-0018 amendments 19 and 29).
    /// Returns `(removed, kept_committed)`.
    pub(crate) fn clear_actions_keeping_committed(
        &mut self,
        owner: ScriptObject,
        keep_starts: bool,
        how: &str,
    ) -> (u64, bool) {
        if let ScriptObject::Entity(id) = owner {
            self.cancel_interactions(id, cotoroid_protocol::CancelCause::ClearAllActions);
            self.report_attacks(
                id,
                cotoroid_protocol::AttackEndReason::Cancelled(
                    cotoroid_protocol::CancelCause::ClearAllActions,
                ),
                super::steer_cancels,
            );
        }
        self.debug_actions_cleared(owner, how, |q| {
            super::steer_cancels(q)
                && !(keep_starts && matches!(q.action, Action::StartConversation { .. }))
        });
        let mut removed = 0;
        let mut kept = false;
        if let Some(o) = self.script.as_mut().and_then(|s| s.obj_mut(owner)) {
            let before = o.actions.len();
            o.actions.retain(|q| {
                !super::steer_cancels(q)
                    || (keep_starts && matches!(q.action, Action::StartConversation { .. }))
            });
            removed = (before - o.actions.len()) as u64;
            kept = o.actions.iter().any(|q| !super::steer_cancels(q));
        }
        if !kept && let ScriptObject::Entity(id) = owner {
            self.replace_locomotion(id, Locomotion::Idle, Some(SteerStopReason::ClearAllActions));
        }
        (removed, kept)
    }

    /// A running conversation's strip of a hostile creature's queue (ADR-0018
    /// amendment 46): what a steer would end goes, and so does an attack round
    /// in progress with the hits it has not landed. Queued conversation starts
    /// and pauses or resumes stay in their order (our choice, as a script's
    /// `ClearAllActions` keeps the starts, and a lost resume would hold the
    /// conversation for good); so does a cast in progress. The owner stops
    /// walking only when the action at the front went. Returns how many entries
    /// went; nothing is touched when none would.
    pub(crate) fn strip_for_conversation(&mut self, owner: ScriptObject) -> usize {
        let stays = |q: &QueuedAction| {
            !(super::steer_cancels(q) || matches!(q.action, Action::Attack(_)))
                || matches!(
                    q.action,
                    Action::StartConversation { .. } | Action::PauseConversation(_)
                )
        };
        let Some(queue) = self
            .script
            .as_deref()
            .and_then(|s| s.obj(owner))
            .map(|o| &o.actions)
        else {
            return 0;
        };
        if queue.iter().all(stays) {
            return 0;
        }
        let front_goes = queue.front().is_some_and(|q| !stays(q));
        self.debug_actions_cleared(owner, "conversation", |q| !stays(q));
        if let ScriptObject::Entity(id) = owner {
            self.cancel_interactions(id, cotoroid_protocol::CancelCause::ClearAllActions);
            self.report_attacks(
                id,
                cotoroid_protocol::AttackEndReason::Cancelled(
                    cotoroid_protocol::CancelCause::ClearAllActions,
                ),
                |q| !stays(q),
            );
        }
        let mut removed = 0;
        if let Some(o) = self.script.as_mut().and_then(|s| s.obj_mut(owner)) {
            let before = o.actions.len();
            o.actions.retain(stays);
            removed = before - o.actions.len();
        }
        if front_goes && let ScriptObject::Entity(id) = owner {
            self.replace_locomotion(id, Locomotion::Idle, Some(SteerStopReason::ClearAllActions));
        }
        removed
    }

    /// While the front animation action was given a
    /// duration of at least [`animation::LONG_REQUEST_SECONDS`], the
    /// consecutive animation actions behind it with the same clip and the same
    /// speed are redundant and are dropped, stopping at the first that
    /// differs. Their durations need not match.
    fn drop_redundant_followers(&mut self, owner: ScriptObject) {
        let kind = match owner {
            ScriptObject::Entity(id) => self.entities.get(&id).map(|e| e.kind),
            _ => None,
        };
        let Some(kind) = kind else {
            return;
        };
        let long_ticks = animation::LONG_REQUEST_SECONDS * u64::from(crate::world::TICK_RATE_HZ);
        let Some(queue) = self
            .script
            .as_ref()
            .and_then(|s| s.obj(owner))
            .map(|o| &o.actions)
        else {
            return;
        };
        let Some(Action::Animate {
            animation,
            speed_milli,
            duration_ticks,
            ..
        }) = queue.front().map(|q| &q.action)
        else {
            return;
        };
        let (animation, speed_milli) = (*animation, *speed_milli);
        if u64::try_from(*duration_ticks).unwrap_or(0) < long_ticks {
            return;
        }
        // Which of the followers are the same clip, read before the queue is
        // changed: the translated identity counts, not the number.
        let same: usize = {
            let followers: Vec<i32> = queue
                .iter()
                .skip(1)
                .map_while(|q| match &q.action {
                    Action::Animate {
                        animation: next,
                        speed_milli: next_speed,
                        ..
                    } if *next_speed == speed_milli => Some(*next),
                    _ => None,
                })
                .collect();
            let names = |id| self.script_clip(kind, id).map(|c| c.names);
            let first = names(animation);
            followers
                .into_iter()
                .take_while(|next| first.is_some() && names(*next) == first)
                .count()
        };
        let Some(state) = self.script.as_mut() else {
            return;
        };
        let mut dropped = 0;
        if let Some(o) = state.obj_mut(owner) {
            for _ in 0..same {
                o.actions.remove(1);
                dropped += 1;
            }
        }
        state.animation_counters.followers_dropped += dropped;
    }

    /// **Tools** (the effects board's casts): `id` stops acting on its own. Its
    /// script hooks are dropped (no perception, combat round, damage or
    /// spell-cast-at reaction runs) and its queue is cleared. Effects still
    /// land on it and it still plays its reactions; nothing in a game calls
    /// this. `false` when it has no script state.
    pub fn make_inert(&mut self, id: EntityId) -> bool {
        let Some(o) = self
            .script
            .as_mut()
            .and_then(|s| s.obj_mut(ScriptObject::Entity(id)))
        else {
            return false;
        };
        o.hooks.clear();
        self.clear_actions(ScriptObject::Entity(id));
        true
    }

    /// Clears an object's action queue and stops its movement. The use of an
    /// item that has begun stays ([`super::clear_keeps`]).
    pub(crate) fn clear_actions(&mut self, owner: ScriptObject) {
        self.clear_actions_keeping_starts(owner, false);
    }

    /// The script's `ClearAllActions`: as [`Self::clear_actions`], except
    /// that every queued `ActionStartConversation` stays, in its order
    /// (ADR-0018 amendment 19; KotOR.js `ClearAllActions` keeps
    /// `ActionDialogObject`). A creature's end-of-round AI clears its queue
    /// before it picks the next action; a start a user-defined script queued
    /// behind the round (a surrender's "I yield" conversation) must outlive
    /// that clear.
    pub(crate) fn clear_actions_by_script(&mut self, owner: ScriptObject) {
        self.clear_actions_keeping_starts(owner, true);
    }

    fn clear_actions_keeping_starts(&mut self, owner: ScriptObject, keep_starts: bool) {
        // What the clear below removes: everything but, for a script's clear,
        // the conversation starts, and the resume of a paused conversation.
        let paused = self
            .script
            .as_deref()
            .and_then(|s| s.dialogue.active.as_ref())
            .is_some_and(|c| c.paused);
        let stays = |q: &QueuedAction| {
            super::clear_keeps(q)
                || (keep_starts && matches!(q.action, Action::StartConversation { .. }))
        };
        self.debug_actions_cleared(owner, if keep_starts { "script" } else { "engine" }, |q| {
            !stays(q) && !(paused && matches!(q.action, Action::PauseConversation(false)))
        });
        if let ScriptObject::Entity(id) = owner {
            self.cancel_interactions(id, cotoroid_protocol::CancelCause::ClearAllActions);
            // A committed round ends at once: content, not the player.
            self.report_attacks(
                id,
                cotoroid_protocol::AttackEndReason::Cancelled(
                    cotoroid_protocol::CancelCause::ClearAllActions,
                ),
                |q| !super::clear_keeps(q),
            );
        }
        if let Some(s) = self.script.as_deref_mut() {
            // The resume of a paused conversation outlives the clear: nothing
            // else would ever end the pause (`specs/dialogue.md`
            // section 8). What waited in front of it does not.
            let paused = s.dialogue.active.as_ref().is_some_and(|c| c.paused);
            if let Some(o) = s.obj_mut(owner) {
                let resume = o
                    .actions
                    .iter()
                    .position(|q| matches!(q.action, Action::PauseConversation(false)))
                    .filter(|_| paused)
                    .and_then(|i| o.actions.remove(i));
                o.actions.retain(stays);
                // A steer or an order waiting for the end of the use went
                // with the action before, and still does.
                if let Some(Action::Cast(c)) = o.actions.front_mut().map(|q| &mut q.action) {
                    c.deferred = None;
                }
                o.actions.extend(resume);
            }
        }
        if let ScriptObject::Entity(id) = owner {
            self.replace_locomotion(id, Locomotion::Idle, Some(SteerStopReason::ClearAllActions));
        }
    }
}
