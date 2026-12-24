// SPDX-License-Identifier: GPL-3.0-or-later

//! The goal plan (policy route-v21): which milestone the bot works on, the
//! module it heads for, and the plan's hints acted on by the general
//! machinery. Nothing here knows a quest: the plan names the goals.

use super::*;
use crate::goals::{GoalCheck, GoalFacts, GoalHint, GoalPlan, GoalProgress, MilestoneKind};

/// Ticks a side milestone may stay the current goal, from the bot's arrival
/// in its module, before it is given up.
pub(super) const SIDE_GOAL_TICKS: u64 = 15_000;
/// Ticks a side milestone may take to reach its module (route-v22): the time
/// on site is counted apart, so a long road does not eat it.
pub(super) const SIDE_TRAVEL_TICKS: u64 = 30_000;
/// (route-v153) The time on site of a step that finishes a module (`@clear`),
/// and how long the bot must find nothing to do there before it is finished.
pub(super) const CLEAR_GOAL_TICKS: u64 = 60_000;
pub(super) const CLEAR_IDLE_TICKS: u64 = 300;
/// (route-v154) The same for any other side step in its own module: a person it
/// names may still be on the way.
pub(super) const SIDE_IDLE_TICKS: u64 = 1_200;
/// (route-v155) And how long nothing new may happen there, whatever the bot
/// tries: the people and the boxes behind doors the story opens later were
/// tried over and over.
pub(super) const STALE_TICKS: u64 = 2_700;
/// Ticks between the bot's reads of the party table and the player's sheet
/// for the plan's checks (the journal and the pack are read every tick).
pub(super) const GOAL_READ_TICKS: u64 = 300;
/// Orders a hinted creature or object gets while the world is unchanged.
pub(super) const HINT_TRIES: u32 = 2;
/// (route-v165) How often scenes on the way give a target its tries back.
pub(super) const HINT_REFUNDS: u32 = 4;
/// (route-v71) How near the place outside a trigger counts as there, and how
/// long the walk to it may take.
const STEP_OUT_NEAR_MM: i64 = 500;
const STEP_OUT_TICKS: u64 = 600;
/// (route-v38) How long the party stands still for a hinted conversation
/// partner that is here but cannot be talked to yet: 20 s.
pub(super) const HINT_WAIT_TICKS: u64 = 1200;
/// (route-v41) Attack orders a `@kill` hint gives one hostile out of a fight
/// before it leaves that one to the fight rules.
pub(super) const KILL_ORDERS: u32 = 4;
/// (route-v28) Ticks the leader stands still after its last `@put`: a
/// container script that reacts to the items mostly fades out and queues a
/// scene on the player after a delay, and a new order would clear it.
pub(super) const PUT_SETTLE_TICKS: u64 = 240;
/// (route-v24) How long the leader walks toward the trigger of a `@go` hint,
/// the time it spends fighting left out (route-v116).
pub(super) const GO_TICKS: u64 = 3_000;
/// (route-v118) How far from the trigger of a `@go` hint a door in the way
/// may be.
const GO_DOOR_MM: i64 = 200_000;
/// (route-v73) The same once the leader stands still this many decisions on
/// end although it is ordered on: something shut is in the way.
const GO_STANDS: u32 = 60;
/// (route-v141) How much time of other rules' errands a walk is given.
const GO_ERRAND_TICKS: u64 = 6_000;
/// (route-v123) This many walks on end that got no further than this leave the
/// trigger for now; a walk is one the leader was under way for at least
/// `GO_STILL_TICKS`.
const GO_STILL_ORDERS: u32 = 4;
const GO_STILL_MM: i64 = 1_000;
const GO_STILL_TICKS: u64 = 60;

/// (route-v179) How near to a way out a door stands that is part of it.
const EXIT_DOOR_MM: i64 = 1_500;

/// (route-v30) How far from an unreachable hinted target a closed door may
/// stand to be opened toward it.
pub(super) const HINT_DOOR_MM: i64 = 20_000;

/// (route-v75) How often on one visit to a module the plan's steps there get
/// their tries back when the explorer wants to leave.
const RENEWALS: u32 = 4;

/// The plan and what the bot has seen of it.
#[derive(Debug, Clone)]
pub(super) struct GoalState {
    pub plan: GoalPlan,
    pub progress: GoalProgress,
    /// Side milestones given up on.
    pub skipped: BTreeSet<usize>,
    /// The milestone worked on, and the tick it became so.
    pub current: Option<usize>,
    pub since: u64,
    /// The next read of the party table and the sheet.
    pub read_due: u64,
    /// Orders given to a hinted entity: count and the world epoch of the last.
    pub hint_tries: BTreeMap<EntityId, (u32, u64)>,
    /// (route-v165) The hinted target the leader was last sent to and has not
    /// reached, and how often a target got its tries back.
    pub hint_order: Option<EntityId>,
    pub hint_refunds: BTreeMap<EntityId, u32>,
    /// (route-v38) The tick a hinted conversation partner was first found
    /// present but not yet to be talked to (the scene brings it over).
    pub hint_wait: BTreeMap<EntityId, u64>,
    /// A change of the milestone worked on, for the decision log.
    pub note: Option<String>,
    /// The tick the bot reached the module of the milestone worked on.
    pub arrived: Option<u64>,
    /// How often each module was entered in this run, and the module of the
    /// last tick.
    pub entries: BTreeMap<String, u32>,
    pub last_module: String,
    /// (route-v24) Triggers of `@go` hints walked into or given up on, and the
    /// trigger walked to now with the tick the walk began.
    pub went: BTreeSet<EntityId>,
    pub go_walk: Option<(EntityId, u64)>,
    /// (route-v141) The tick this walk last decided, and how many ticks of
    /// other rules' errands its time was held for.
    pub go_errand: (u64, u64),
    /// (route-v142) The tick the walk's time was last looked at.
    pub go_counted: u64,
    /// (route-v123) Where the last order to walk to the trigger was given, and
    /// how many in a row ended about there, and the tick of the last.
    pub go_still: Option<(Position, u32, u64)>,
    /// (route-v73) How many decisions on end the walker stood still.
    pub go_stands: u32,
    /// (route-v71) The trigger of a `@go` hint the player stood in while a
    /// companion led, the place outside it to walk to first, and since when.
    pub go_step_out: Option<(EntityId, Position, u64)>,
    /// (route-v28) Containers of `@put` hints filled, and the pack items put
    /// into one so far.
    pub put_done: BTreeSet<EntityId>,
    pub put_items: BTreeSet<ItemId>,
    /// (route-v28) The leader stands still until this tick after a put.
    pub put_settle_until: u64,
    /// (route-v29) Replies the plan names that the bot has taken while this
    /// milestone is worked on: conversation (lowercase), entry, reply.
    pub replies_taken: BTreeSet<(String, u32, u32)>,
    /// (route-v96) The replies of the plan taken in the conversation under
    /// way: the conversation, then entry and reply.
    pub talk_taken: (
        Option<cotoroid_protocol::ConversationId>,
        BTreeSet<(u32, u32)>,
    ),
    /// (route-v29) The last `@use` hint ordered (tag, object), and the `@use`
    /// hints whose object took the party to another module, with the module
    /// it was used in: away from that module they are done (the lift on the
    /// far side carries the same tag and would bring it back); back in it
    /// (thrown out again by a scene) they act again.
    pub last_use: Option<(String, EntityId)>,
    /// (route-v124) The doors that stood open when it was ordered.
    pub use_doors: BTreeSet<EntityId>,
    pub moved_by: BTreeMap<String, String>,
    /// (route-v29) Scripts named by `@ran` words that have run in this run.
    pub scripts_ran: BTreeSet<String>,
    /// (route-v30) Doors opened toward a hinted target the leader could not
    /// reach while this milestone is worked on.
    pub doors_opened: BTreeSet<EntityId>,
    /// (route-v71) The sets of open doors under which a hinted target was out
    /// of reach, or has been tried again. A door that opens later (by a
    /// terminal, say) gives the hint its tries back, once per set: an airlock
    /// whose doors take turns does not keep the bot at one target. Kept over
    /// visits to the module.
    pub doors_tried: BTreeMap<EntityId, BTreeSet<BTreeSet<EntityId>>>,
    /// (route-v75) How often the steps left in this module got their tries
    /// back instead of the party leaving, on this visit.
    pub renewed: u32,
    /// (route-v153) The first and the last tick of the latest spell in which
    /// the module to finish offered nothing to do.
    pub clear_idle: Option<(u64, u64)>,
    /// (route-v155) The last tick something new was done.
    pub fresh_at: u64,
    /// (route-v177) A foe the milestone spares has hit the leader on this visit:
    /// the run past it is on, and nobody stops to rest.
    pub run_begun: bool,
}

impl GoalState {
    /// (route-v150) A tick spent waiting for hit points does not count against
    /// the time a side milestone has: a party of near-dead companions rested
    /// its whole shopping trip away.
    pub(super) fn hold_clock(&mut self) {
        self.since += 1;
        if let Some(at) = self.arrived.as_mut() {
            *at += 1;
        }
    }

    /// (route-v149) The side the plan leans to.
    pub(super) fn lean(&self) -> Option<AlignmentLean> {
        self.plan.lean()
    }

    pub(super) fn new(plan: GoalPlan) -> Self {
        Self {
            plan,
            progress: GoalProgress::new(),
            skipped: BTreeSet::new(),
            current: None,
            since: 0,
            read_due: 0,
            hint_tries: BTreeMap::new(),
            hint_order: None,
            hint_refunds: BTreeMap::new(),
            hint_wait: BTreeMap::new(),
            note: None,
            arrived: None,
            entries: BTreeMap::new(),
            last_module: String::new(),
            went: BTreeSet::new(),
            go_walk: None,
            go_errand: (0, 0),
            go_counted: 0,
            go_still: None,
            go_stands: 0,
            go_step_out: None,
            put_done: BTreeSet::new(),
            put_items: BTreeSet::new(),
            put_settle_until: 0,
            replies_taken: BTreeSet::new(),
            talk_taken: (None, BTreeSet::new()),
            last_use: None,
            use_doors: BTreeSet::new(),
            moved_by: BTreeMap::new(),
            scripts_ran: BTreeSet::new(),
            doors_opened: BTreeSet::new(),
            doors_tried: BTreeMap::new(),
            renewed: 0,
            clear_idle: None,
            fresh_at: 0,
            run_begun: false,
        }
    }

    /// Whether a module was entered before the current visit of it.
    fn previously_visited(&self, module: &str) -> bool {
        self.entries.get(module).is_some_and(|&n| n >= 2)
    }

    /// The milestone worked on.
    pub(super) fn milestone(&self) -> Option<&crate::goals::Milestone> {
        self.current.map(|i| &self.plan.milestones()[i])
    }

    /// The milestone whose reply words hold in a conversation: the one worked
    /// on or, if it has none for that conversation, (route-v173) the first
    /// open side of the same stretch between two mains that has. The bot talks
    /// to people on its way, and its own choice of replies spoiled the task a
    /// later step was for.
    pub(super) fn step_spoken_for(&self, dlg: &str) -> Option<&crate::goals::Milestone> {
        let at = self.current?;
        let all = self.plan.milestones();
        let speaks = |m: &crate::goals::Milestone| {
            m.hints.iter().any(|h| {
                matches!(h, GoalHint::Reply { dlg: d, .. } | GoalHint::NoReply { dlg: d, .. }
                    if d.eq_ignore_ascii_case(dlg))
            })
        };
        if speaks(&all[at]) {
            return Some(&all[at]);
        }
        self.stretch()
            .filter(|i| all[*i].kind == MilestoneKind::Side && !self.progress.is_reached(*i))
            .map(|i| &all[i])
            .find(|m| m.planet == all[at].planet && speaks(m))
            .or(Some(&all[at]))
    }

    /// (route-v173) The milestones that belong with the one worked on: the side
    /// steps around it, and the main step they come before.
    fn stretch(&self) -> std::ops::Range<usize> {
        let all = self.plan.milestones();
        let Some(at) = self.current else {
            return 0..0;
        };
        let side = |i: &usize| all[*i].kind == MilestoneKind::Side;
        let first = (0..at).rev().take_while(side).last().unwrap_or(at);
        let end = (at..all.len())
            .find(|i| !side(i))
            .map_or(all.len(), |i| i + 1);
        first..end
    }
}

/// What the bot has seen of the plan's ordering words while a milestone is
/// worked on (route-v29): the replies it took and the scripts that ran.
pub(super) struct HintProgress<'a> {
    pub taken: &'a BTreeSet<(String, u32, u32)>,
    pub ran: &'a BTreeSet<String>,
}

/// The hints that may act now, in the plan's order (route-v29).
///
/// A hint after a `@reply` the bot has not yet taken, or after a `@ran`
/// script that has not run, waits for it: a reply that switches something
/// off (a turret, a force field) comes before the step that needs it. A hint
/// whose replies and scripts right after it are all done is not acted on
/// again (using a terminal again would pay for it again).
pub(super) fn ordered_hints(
    hints: &[GoalHint],
    seen: &HintProgress<'_>,
) -> Vec<(String, &'static str)> {
    let done = steps_done(hints, seen);
    let mut out = Vec::new();
    for (i, h) in hints.iter().enumerate() {
        if !done[i] {
            break;
        }
        let Some((t, k)) = hint_target(h) else {
            continue;
        };
        if followed_up(hints, &done, i) {
            continue;
        }
        out.push((t.to_string(), k));
    }
    out
}

/// The tags of the `@use` and `@talk` hints that wait behind a reply not yet
/// taken or a script not yet run (route-v29): the explorer leaves their
/// objects alone too (a lift guarded by turrets the reply switches off).
pub(super) fn waiting_hint_tags(hints: &[GoalHint], seen: &HintProgress<'_>) -> BTreeSet<String> {
    hints[acting(hints, seen)..]
        .iter()
        .filter_map(|h| match h {
            GoalHint::Use(t) | GoalHint::Talk(t) => Some(t.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

/// How many of the hints may act now: those before the first `@reply` not
/// yet taken or `@ran` script not yet run.
fn acting(hints: &[GoalHint], seen: &HintProgress<'_>) -> usize {
    steps_done(hints, seen)
        .iter()
        .position(|d| !d)
        .unwrap_or(hints.len())
}

/// For each hint, whether it holds nothing back: a `@reply` taken, a `@ran`
/// script that has run, or any other word.
///
/// (route-v133) A script of the plan that ran also proves the steps before it,
/// a reply the conversation never offered among them: a console on Goto's
/// yacht skips a menu it has shown before, and the plan waited for it for ever.
fn steps_done(hints: &[GoalHint], seen: &HintProgress<'_>) -> Vec<bool> {
    let mut proven = false;
    let mut done: Vec<bool> = hints
        .iter()
        .rev()
        .map(|h| {
            let own = match h {
                GoalHint::Reply { dlg, entry, reply } => {
                    seen.taken
                        .contains(&(dlg.to_ascii_lowercase(), *entry, *reply))
                }
                GoalHint::Ran(script) => {
                    let ran = seen.ran.contains(&script.to_ascii_lowercase());
                    proven |= ran;
                    ran
                }
                _ => true,
            };
            own || proven
        })
        .collect();
    done.reverse();
    done
}

/// Whether the hint at `i` has replies or scripts right after it, all done.
fn followed_up(hints: &[GoalHint], done: &[bool], i: usize) -> bool {
    let follow = hints[i + 1..]
        .iter()
        .take_while(|n| matches!(n, GoalHint::Reply { .. } | GoalHint::Ran(_)))
        .count();
    follow > 0 && done[i + 1..=i + follow].iter().all(|d| *d)
}

/// (route-v37) The tags of the `@use` and `@talk` hints whose replies and
/// scripts right after them are all done: the explorer leaves their objects
/// alone too, as [`ordered_hints`] does (talking to the race announcer again
/// after a win started another race before the post-race scene, 62 times).
pub(super) fn done_hint_tags(hints: &[GoalHint], seen: &HintProgress<'_>) -> BTreeSet<String> {
    let done = steps_done(hints, seen);
    hints
        .iter()
        .enumerate()
        .filter_map(|(i, h)| {
            let (GoalHint::Use(t) | GoalHint::Talk(t)) = h else {
                return None;
            };
            followed_up(hints, &done, i).then(|| t.to_ascii_lowercase())
        })
        .collect()
}

/// (route-v30) The tags `@avoid` words name in the milestones up to and
/// including the current one, less those the current milestone uses or talks
/// to.
/// (route-v31) The `skills.2da` row a milestone's `@needs:<skill>` names:
/// computer, demolitions, stealth, awareness, persuade, repair, security or
/// treat (the original's eight skills in row order). Other words (`easy`)
/// name no skill.
pub(super) fn needed_skill(hints: &[GoalHint]) -> Option<i32> {
    const SKILLS: [&str; 8] = [
        "computer",
        "demolitions",
        "stealth",
        "awareness",
        "persuade",
        "repair",
        "security",
        "treat",
    ];
    hints.iter().find_map(|h| match h {
        GoalHint::Needs(w) => SKILLS
            .iter()
            .position(|s| w.eq_ignore_ascii_case(s))
            .and_then(|i| i32::try_from(i).ok()),
        _ => None,
    })
}

pub(super) fn avoided_tags(
    upto: &[crate::goals::Milestone],
    current: &[GoalHint],
) -> BTreeSet<String> {
    let wanted: BTreeSet<String> = current
        .iter()
        .filter_map(|h| match h {
            GoalHint::Use(t) | GoalHint::Talk(t) => Some(t.to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    upto.iter()
        .flat_map(|m| m.hints.iter())
        .filter_map(|h| match h {
            GoalHint::Avoid(t) => Some(t.to_ascii_lowercase()),
            _ => None,
        })
        .filter(|t| !wanted.contains(t))
        .collect()
}

/// [`ordered_hints`] without the `@use` hints that took the party from another
/// module to this one (route-v29).
pub(super) fn hints_to_act(
    hints: &[GoalHint],
    seen: &HintProgress<'_>,
    moved_by: &BTreeMap<String, String>,
    module: &str,
) -> Vec<(String, &'static str)> {
    ordered_hints(hints, seen)
        .into_iter()
        .filter(|(t, k)| !(*k == "use" && moved_by.get(t).is_some_and(|m| m != module)))
        .collect()
}

/// (route-v165) The hints for a party already aboard the ship the goal is on:
/// those before the first object `here` lead back to the ship. A step that
/// began aboard waited for the reply of the airlock's terminal, and the party
/// left the ship to give it. A `@talk` before it is no way back: all stay.
fn hints_aboard(hints: &[GoalHint], here: impl Fn(&str) -> bool) -> &[GoalHint] {
    let first = hints
        .iter()
        .position(|h| matches!(h, GoalHint::Talk(_)) || matches!(h, GoalHint::Use(t) if here(t)));
    match first {
        Some(i) if matches!(hints[i], GoalHint::Use(_)) => &hints[i..],
        _ => hints,
    }
}

/// The tag a hint names for the hint rule (talk, use, kill), with the order
/// it gets.
fn hint_target(h: &GoalHint) -> Option<(&str, &'static str)> {
    match h {
        GoalHint::Talk(t) => Some((t.as_str(), "talk")),
        GoalHint::Use(t) => Some((t.as_str(), "use")),
        GoalHint::Kill(t) => Some((t.as_str(), "kill")),
        GoalHint::Go(t) => Some((t.as_str(), "go")),
        _ => None,
    }
}

impl RoutePolicy {
    /// Gives the policy a goal plan: its milestones become the run's goals,
    /// and the items it names are never sold.
    #[must_use]
    pub fn with_goals(mut self, plan: GoalPlan) -> Self {
        self.route_items.extend(plan.kept_items());
        self.unsold_items = plan.unsold_items();
        self.cutter_tags = plan.cutters();
        self.goals = Some(GoalState::new(plan));
        self
    }

    /// The queries the plan's checks need this tick, beyond those asked
    /// every tick.
    pub(super) fn goal_queries(&self, obs: &Observation<'_>) -> Vec<Query> {
        match &self.goals {
            Some(g) if obs.snapshot.tick.0 >= g.read_due => vec![
                Query::Party,
                Query::CharacterSheet {
                    actor: obs.module.player,
                },
            ],
            _ => Vec::new(),
        }
    }

    /// Reads what this tick shows of the plan's facts, moves the plan on and
    /// heads for the module of the milestone worked on.
    pub(super) fn update_goals(&mut self, obs: &Observation<'_>) {
        let run_begun = self.goal_runs_past_foes()
            && self.attacked_by.keys().any(|id| self.goal_spares(obs, *id));
        if let Some(g) = self.goals.as_mut() {
            g.run_begun = run_begun;
        }
        let Some(g) = self.goals.as_mut() else {
            return;
        };
        let tick = obs.snapshot.tick.0;
        // (route-v29) A `@use` hint whose object took the party to another
        // module is done.
        if let Some((tag, id)) = g.last_use.clone()
            && obs.events.iter().any(|ev| {
                matches!(ev, CoreEvent::InteractionCompleted {
                    target,
                    effect: cotoroid_protocol::InteractEffect::TransitionRequested,
                    ..
                } if *target == id)
            })
        {
            g.moved_by.insert(tag, g.last_module.clone());
            g.last_use = None;
        }
        // (route-v29) A script a `@ran` word of the milestone names has run.
        // (route-v174) Or one of the steps around it: a side step that clears
        // the place may work the next main step's console, and the plan sent the
        // party back to it for ever.
        {
            let names: Vec<String> = g.plan.milestones()[g.stretch()]
                .iter()
                .flat_map(|m| m.hints.iter())
                .filter_map(|h| match h {
                    GoalHint::Ran(s) => Some(s.to_ascii_lowercase()),
                    _ => None,
                })
                .collect();
            for ev in obs.events {
                if let CoreEvent::ScriptRan { script, .. } = ev {
                    let s = script.to_ascii_lowercase();
                    if names.contains(&s) {
                        g.scripts_ran.insert(s);
                    }
                }
            }
        }
        // (route-v165) A scene of somebody else's took the leader off on the way
        // to a hinted target: the order was never carried out, and its try does
        // not count. Two crew scenes in a row used up both tries of the ship's
        // workbench, and the party walked off the ship.
        for ev in obs.events {
            match ev {
                CoreEvent::InteractionCompleted { target, .. } if g.hint_order == Some(*target) => {
                    g.hint_order = None;
                }
                CoreEvent::DialogueStarted { owner, kind, .. }
                    if *kind != cotoroid_protocol::DialogueKind::Bark =>
                {
                    if let Some(target) = g.hint_order.take()
                        && *owner != ScriptObject::Entity(target)
                    {
                        let refunds = g.hint_refunds.entry(target).or_default();
                        if *refunds < HINT_REFUNDS {
                            *refunds += 1;
                            g.hint_tries.remove(&target);
                        }
                    }
                }
                _ => {}
            }
        }
        // (route-v155) Something new: a box opened, a talk, a death, points.
        if obs.events.iter().any(|e| match e {
            CoreEvent::ContainerOpened { reopened, .. } => !reopened,
            CoreEvent::TriggerEntered { entity, .. } => obs.snapshot.control.party.contains(entity),
            CoreEvent::DialogueStarted { .. }
            | CoreEvent::DialogueEnded { .. }
            | CoreEvent::JournalUpdated { .. }
            | CoreEvent::ExperienceChanged { .. } => true,
            CoreEvent::AttackResolved { attacker, .. } => {
                obs.snapshot.control.party.contains(attacker)
            }
            _ => false,
        }) {
            g.fresh_at = tick;
        }
        let mut changed = g.progress.facts.note_events(obs.events);
        changed |= g.progress.facts.note_lines(obs.events, &g.plan);
        // (route-v31) Deaths by tag, for `dead:` checks.
        let known: Vec<&cotoroid_protocol::EntityDescriptor> = obs
            .module
            .entities
            .iter()
            .chain(self.spawned.iter())
            .collect();
        changed |= g.progress.facts.note_deaths_of(obs.events, &known);
        changed |= g.progress.facts.note_stores(obs.events, &obs.module.module);
        changed |= g.progress.facts.note_module(&obs.module.module);
        if obs
            .query_results
            .iter()
            .any(|r| matches!(r, QueryResult::Party(_)))
        {
            g.read_due = tick + GOAL_READ_TICKS;
        }
        changed |= g
            .progress
            .facts
            .note_answers(obs.query_results, obs.module.player);
        for tag in &self.held_tags {
            changed |= g.progress.facts.note_item(tag);
        }
        if changed {
            g.progress.update(&g.plan, tick, &obs.module.module);
        }
        // (route-v116) A fight on the way does not use up the walk's time.
        // (route-v141) Nor does what another rule does in between, for a while:
        // a chest and a workbench took the time of the walk to the gate on
        // KotOR II's sky ramp, and it was given up 45 m short.
        // (route-v142) Once a tick: a decision that asks queries is made again
        // in the same tick, and the second round took the first for an errand.
        // The time never ran out, and the leader stood at a locked door.
        let fresh = g.go_counted != tick;
        if let Some((_, since)) = g.go_walk.as_mut() {
            let errand = fresh && g.go_errand.0 < g.go_counted && g.go_errand.1 < GO_ERRAND_TICKS;
            g.go_errand.1 += u64::from(errand);
            let fights = || {
                obs.snapshot
                    .entities
                    .iter()
                    .any(|e| Some(e.id) == obs.snapshot.control.leader && e.in_combat)
            };
            if errand || (fresh && fights()) {
                *since += 1;
            }
        } else {
            g.go_errand.1 = 0;
        }
        g.go_counted = tick;
        if g.last_module != obs.module.module {
            g.last_module.clone_from(&obs.module.module);
            *g.entries.entry(g.last_module.clone()).or_default() += 1;
        }
        if g.arrived.is_none()
            && g.milestone()
                .is_some_and(|m| m.target_module().is_none_or(|t| t == obs.module.module))
        {
            g.arrived = Some(tick);
        }
        let mut current = g.progress.current(&g.plan, &g.skipped);
        // A side milestone that has had its time is given up on: its time on
        // site, or its time on the road while it is not reached.
        while let Some(i) = current {
            let side = g.plan.milestones()[i].kind == MilestoneKind::Side;
            let clears = g.plan.milestones()[i]
                .hints
                .iter()
                .any(|h| matches!(h, GoalHint::Clear(_)));
            let idle = if clears {
                CLEAR_IDLE_TICKS
            } else {
                SIDE_IDLE_TICKS
            };
            let stale = g
                .arrived
                .is_some_and(|at| tick >= at.max(g.fresh_at) + STALE_TICKS);
            let finished = stale
                || g.clear_idle
                    .is_some_and(|(from, to)| to.saturating_sub(from) >= idle);
            let on_site = if clears {
                CLEAR_GOAL_TICKS
            } else {
                SIDE_GOAL_TICKS
            };
            let spent = match g.arrived {
                Some(at) => finished || tick >= at + on_site,
                None => tick >= g.since + SIDE_TRAVEL_TICKS,
            };
            if side && g.current == Some(i) && spent {
                g.skipped.insert(i);
                current = g.progress.current(&g.plan, &g.skipped);
            } else {
                break;
            }
        }
        let goal_changed = current != g.current;
        if goal_changed {
            g.current = current;
            g.since = tick;
            g.clear_idle = None;
            g.hint_wait.clear();
            g.hint_tries.clear();
            g.hint_order = None;
            g.hint_refunds.clear();
            g.replies_taken.clear();
            g.last_use = None;
            g.moved_by.clear();
            g.doors_opened.clear();
            g.doors_tried.clear();
            // (route-v101) A later milestone's `@go` walks in again: the way
            // back to the ship was a trigger walked into two planets earlier.
            g.went.clear();
            g.arrived = g
                .milestone()
                .is_some_and(|m| m.target_module().is_none_or(|t| t == obs.module.module))
                .then_some(tick);
            g.note = Some(match g.milestone() {
                Some(m) => format!(
                    "now working on {} ({}), heading for {}",
                    m.id,
                    if m.kind == MilestoneKind::Side {
                        "side"
                    } else {
                        "main"
                    },
                    m.target_module().unwrap_or("no module")
                ),
                None => "no milestone left".to_string(),
            });
        }
        let target = g
            .milestone()
            .and_then(|m| m.target_module())
            .map(str::to_string);
        if let Some(module) = target
            && module != self.destination_module
        {
            self.retarget(obs.graph, &module);
        }
        // A trip for a merchant or an item may be made again for each
        // milestone: a whole-campaign run outgrows a budget per run.
        if goal_changed {
            self.seek_changes = 0;
        }
    }

    /// Heads for another module: the distances over the plot graph are
    /// computed again for it.
    pub(super) fn retarget(&mut self, graph: &PlotGraph, module: &str) {
        self.destination_module = module.to_string();
        // (route-v63) Blocked ways in were judged for the old destination.
        self.blocked_arrivals.clear();
        self.recompute_distances(graph);
        self.module_hops = compute_module_hops(graph, module);
        // Doors judged by the old destination are judged again.
        self.idle_visit_marks.clear();
        self.loop_entries.clear();
        // (route-v152) The map and the way off were answered for the old
        // destination: a step aboard closes the map with no planet to pick,
        // and the next one, on the ground, has to open it again.
        self.galaxy_answered = false;
        self.console_tries = 0;
        self.leave_orders = 0;
        self.last_leave_order = None;
    }

    /// Whether the bot is on its way to the module of the side milestone
    /// worked on, through a module it has been in before (route-v22): its
    /// people were talked to and its containers opened then, so the road is
    /// taken without stopping for them again. A main milestone's road is not
    /// hurried: the talk that opens it may be in a module seen before.
    pub(super) fn goal_travelling(&self, module: &str) -> bool {
        self.goal_direct(module)
            || self.goals.as_ref().is_some_and(|g| {
                g.milestone()
                    .filter(|m| m.kind == MilestoneKind::Side)
                    .and_then(|m| m.target_module())
                    .is_some_and(|t| t != module)
                    && g.previously_visited(module)
            })
    }

    /// (route-v71) Whether the bot is on a road its plan calls open
    /// (`@direct`): it takes the way there and stops for no container, no
    /// person and no puzzle of another module.
    pub(super) fn goal_direct(&self, module: &str) -> bool {
        self.goals
            .as_ref()
            .and_then(GoalState::milestone)
            .is_some_and(|m| {
                m.hints
                    .iter()
                    .any(|h| matches!(h, GoalHint::Direct(t) if t != module))
            })
    }

    /// (route-v153) Whether the milestone worked on finishes this module
    /// (`@clear`).
    pub(super) fn goal_clears(&self, module: &str) -> bool {
        self.goals
            .as_ref()
            .and_then(GoalState::milestone)
            .is_some_and(|m| {
                m.hints
                    .iter()
                    .any(|h| matches!(h, GoalHint::Clear(t) if t == module))
            })
    }

    /// (route-v154) Whether the party stays in this module while the milestone
    /// worked on lasts: one to finish, or the place of a side step. The
    /// explorer left a side step's module by the next way out and walked round
    /// Dantooine until the step's time was up. A way out the step names (`@go`)
    /// is still taken.
    pub(super) fn goal_stays(&self, module: &str) -> bool {
        self.goal_clears(module)
            || self
                .goals
                .as_ref()
                .and_then(GoalState::milestone)
                .is_some_and(|m| m.kind == MilestoneKind::Side && m.target_module() == Some(module))
    }

    /// (route-v155) The party is at something that takes its time (a rest).
    pub(super) fn note_fresh(&mut self, tick: u64) {
        if let Some(g) = self.goals.as_mut() {
            g.fresh_at = tick;
        }
    }

    /// (route-v153) Nothing is left to do this tick. In a module the party stays
    /// in a spell of such ticks on end is the sign that the step is over.
    pub(super) fn note_idle(&mut self, module: &str, tick: u64) {
        if !self.goal_stays(module) {
            return;
        }
        if let Some(g) = self.goals.as_mut() {
            g.clear_idle = match g.clear_idle {
                Some((from, to)) if tick <= to + 1 => Some((from, tick)),
                _ => Some((tick, tick)),
            };
        }
    }

    /// (route-v153) The doors and triggers of this module that lead out of it.
    pub(super) fn ways_out(&mut self, obs: &Observation<'_>) -> BTreeSet<EntityId> {
        self.ensure_door_targets(obs);
        let mut out: BTreeSet<EntityId> = self
            .door_targets
            .iter()
            .flat_map(|m| m.iter())
            .filter(|(_, to)| **to != obs.module.module)
            .map(|(e, _)| *e)
            .collect();
        for node in &self.module_nodes {
            if obs.graph.name(*node).starts_with("transition:")
                || self.exit_triggers.contains(node)
                || self.plot_exits.contains(node)
            {
                out.extend(self.binder.resolve_node(obs.graph, *node, obs.module));
            }
        }
        // (route-v172) So does the map of a ship.
        for node in &self.galaxy_consoles {
            out.extend(self.binder.resolve_node(obs.graph, *node, obs.module));
        }
        // (route-v179) And a door that stands in such a trigger: whoever goes up
        // to it has left (the cantina of Nar Shaddaa).
        let exits: Vec<&cotoroid_protocol::PolygonView> = obs
            .module
            .polygons
            .iter()
            .filter(|p| out.contains(&p.entity))
            .collect();
        let in_exit = |at: Position| {
            exits.iter().any(|p| {
                let span = |of: fn(&Position) -> i64| {
                    let all = || p.points.iter().map(of);
                    all().min().zip(all().max())
                };
                span(|q| q.x_mm)
                    .zip(span(|q| q.y_mm))
                    .is_some_and(|((x0, x1), (y0, y1))| {
                        (x0 - EXIT_DOOR_MM..=x1 + EXIT_DOOR_MM).contains(&at.x_mm)
                            && (y0 - EXIT_DOOR_MM..=y1 + EXIT_DOOR_MM).contains(&at.y_mm)
                    })
            })
        };
        let doors: Vec<EntityId> = obs
            .module
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Door)
            .filter(|e| {
                let view = obs.snapshot.entities.iter().find(|v| v.id == e.id);
                view.is_some_and(|v| in_exit(v.position))
            })
            .map(|e| e.id)
            .collect();
        // (route-v180) And a trigger on the same spot that leads nowhere itself:
        // to stand in it is to stand in the way out (the ramp of a ship).
        let covered: Vec<EntityId> = obs
            .module
            .polygons
            .iter()
            .filter(|p| trigger_stand_point(&p.points, &obs.module.walkmesh).is_some_and(&in_exit))
            .map(|p| p.entity)
            .collect();
        out.extend(doors);
        out.extend(covered);
        out
    }

    /// (route-v122) Whether the milestone worked on is to be done in this
    /// module.
    pub(super) fn goal_is_here(&self, module: &str) -> bool {
        self.goals
            .as_ref()
            .and_then(GoalState::milestone)
            .and_then(|m| m.target_module())
            .is_some_and(|t| t == module)
    }

    /// (route-v123) Whether the milestone worked on wants the crew talked to
    /// before the ship flies on (`@needs:crew`).
    pub(super) fn goal_hears_crew(&self) -> bool {
        let m = self.goals.as_ref().and_then(GoalState::milestone);
        m.is_some_and(|m| {
            m.hints
                .iter()
                .any(|h| matches!(h, GoalHint::Needs(w) if w.eq_ignore_ascii_case("crew")))
        })
    }

    /// (route-v103) Whether the milestone worked on hunts a pack
    /// (`@kill:PREFIX*`): what one of them carried is taken before the next
    /// is gone for.
    pub(super) fn goal_hunts(&self) -> bool {
        let m = self.goals.as_ref().and_then(GoalState::milestone);
        m.is_some_and(|m| {
            m.hints
                .iter()
                .any(|h| matches!(h, GoalHint::Kill(t) if t.ends_with('*')))
        })
    }

    /// (route-v99) The map row the milestone worked on names (`@fly`).
    pub(super) fn goal_fly(&self) -> Option<&str> {
        let m = self.goals.as_ref().and_then(GoalState::milestone)?;
        m.hints.iter().find_map(|h| match h {
            GoalHint::Fly(label) => Some(label.as_str()),
            _ => None,
        })
    }

    /// (route-v98) Whether the milestone worked on still has to open a store
    /// of this module to buy something: the shop comes before the sweep,
    /// whose way may lead into a fight the purchase is for.
    pub(super) fn goal_shops_here(&self, module: &str) -> bool {
        self.goals.as_ref().is_some_and(|g| {
            g.milestone().is_some_and(|m| {
                m.hints.iter().any(|h| matches!(h, GoalHint::Buy { .. }))
                    && m.checks.iter().any(|c| {
                        matches!(c, GoalCheck::Store(s) if s == module)
                            && !g.progress.facts.holds(c)
                    })
            })
        })
    }

    /// Whether a journal node of the plot graph (`journal:<tag>#<id>`, or
    /// `journal:<tag>` for a computed entry) belongs to a quest a journal
    /// check of the milestone worked on reads: any entry of it moves the
    /// quest on (a duel signed up for comes before the duel won).
    pub(super) fn goal_wants_journal(&self, node: &str) -> bool {
        let Some(m) = self.goals.as_ref().and_then(GoalState::milestone) else {
            return false;
        };
        let Some(rest) = node.strip_prefix("journal:") else {
            return false;
        };
        let tag = rest.split_once('#').map_or(rest, |(t, _)| t);
        m.checks.iter().any(|c| match c {
            GoalCheck::JournalAny(t)
            | GoalCheck::JournalIn(t, _)
            | GoalCheck::JournalAtLeast(t, _) => t.eq_ignore_ascii_case(tag),
            _ => false,
        })
    }

    /// Whether a talk hint of the milestone worked on names this tag.
    pub(super) fn goal_talks_to(&self, tag: &str) -> bool {
        self.goals
            .as_ref()
            .and_then(GoalState::milestone)
            .is_some_and(|m| {
                m.hints
                    .iter()
                    .any(|h| matches!(h, GoalHint::Talk(t) if t.eq_ignore_ascii_case(tag)))
            })
    }

    /// (route-v71) The containers of this module the `@loot` hints of the
    /// milestone worked on name.
    pub(super) fn goal_loot_targets(&self, obs: &Observation<'_>) -> BTreeSet<EntityId> {
        let Some(g) = self.goals.as_ref() else {
            return BTreeSet::new();
        };
        // (route-v134) What a creature the plan hunts for an item left behind,
        // also while another step is worked on: the part a dead cannok carried
        // lay in its bag on Dxun, and the hunt went on without it.
        let prey = |tag: &str| {
            g.plan.milestones().iter().any(|m| {
                m.checks.iter().any(|c| {
                    matches!(c, GoalCheck::Item(_) | GoalCheck::ItemAtLeast(..))
                        && !g.progress.facts.holds(c)
                }) && m
                    .hints
                    .iter()
                    .any(|h| matches!(h, GoalHint::Kill(t) if crate::goals::tag_matches(t, tag)))
            })
        };
        let mut left: BTreeSet<EntityId> = self
            .creature_bags
            .iter()
            .filter(|(_, tag)| prey(tag))
            .map(|(id, _)| *id)
            .collect();
        let Some(m) = g.milestone() else {
            return left;
        };
        let seen = HintProgress {
            taken: &g.replies_taken,
            ran: &g.scripts_ran,
        };
        // (route-v75) In the plan's order, as the other steps: not while a
        // reply or a script before it is outstanding.
        let now = acting(&m.hints, &seen);
        left.extend(
            obs.module
                .entities
                .iter()
                .filter(|d| {
                    d.tag.as_deref().is_some_and(|t| {
                        m.hints[..now]
                            .iter()
                            .any(|h| matches!(h, GoalHint::Loot(l) if l.eq_ignore_ascii_case(t)))
                    })
                })
                .map(|d| d.id),
        );
        left
    }

    /// (route-v24) Whether the milestone worked on names this reply of this
    /// conversation's entry (`@reply:<dlg>:<entry>:<reply>`, content indices).
    /// (route-v28) Whether the milestone worked on has a `@spare` hint for the
    /// creature: it is left out of every fight rule.
    /// (route-v28) The container a `@put` hint of the milestone worked on
    /// names: it is not looted, or the items put in it would be taken back.
    pub(super) fn goal_put_target(&self, obs: &Observation<'_>, id: EntityId) -> bool {
        let Some(m) = self.goals.as_ref().and_then(GoalState::milestone) else {
            return false;
        };
        let Some(tag) = obs
            .module
            .entities
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.tag.as_deref())
        else {
            return false;
        };
        m.hints.iter().any(
            |h| matches!(h, GoalHint::Put { container, .. } if container.eq_ignore_ascii_case(tag)),
        )
    }

    /// Whether the milestone worked on runs past foes (`@spare`).
    pub(super) fn goal_runs_past_foes(&self) -> bool {
        self.goals
            .as_ref()
            .and_then(GoalState::milestone)
            .is_some_and(|m| m.hints.iter().any(|h| matches!(h, GoalHint::Spare(_))))
    }

    pub(super) fn goal_spares(&self, obs: &Observation<'_>, id: EntityId) -> bool {
        let Some(m) = self.goals.as_ref().and_then(GoalState::milestone) else {
            return false;
        };
        let Some(tag) = obs
            .module
            .entities
            .iter()
            .chain(self.spawned.iter())
            .find(|e| e.id == id)
            .and_then(|e| e.tag.as_deref())
        else {
            return false;
        };
        m.hints
            .iter()
            .any(|h| matches!(h, GoalHint::Spare(t) if t.eq_ignore_ascii_case(tag)))
    }

    /// (route-v29) Whether the object is named by a hint that still waits
    /// for an earlier reply or script: the explorer leaves it alone.
    pub(super) fn goal_holds_back(&self, obs: &Observation<'_>, id: EntityId) -> bool {
        let Some(g) = self.goals.as_ref() else {
            return false;
        };
        let Some(m) = g.milestone() else {
            return false;
        };
        let Some(tag) = obs
            .module
            .entities
            .iter()
            .chain(self.spawned.iter())
            .find(|e| e.id == id)
            .and_then(|e| e.tag.as_deref())
        else {
            return false;
        };
        let tag = tag.to_ascii_lowercase();
        let seen = HintProgress {
            taken: &g.replies_taken,
            ran: &g.scripts_ran,
        };
        if waiting_hint_tags(&m.hints, &seen).contains(&tag)
            || done_hint_tags(&m.hints, &seen).contains(&tag)
        {
            return true;
        }
        let upto = g.current.map_or(0, |i| i + 1);
        avoided_tags(&g.plan.milestones()[..upto], &m.hints).contains(&tag)
    }

    /// (route-v75) The explorer is about to leave the module. When the plan
    /// has steps here that the leader could not reach (an object to use or
    /// empty, a creature to talk to), they get their tries back instead, up
    /// to [`RENEWALS`] times a visit: what stood in the way (a fight, a lock
    /// not tried to the end) is mostly gone by now. Says whether it did.
    pub(super) fn renew_plan_steps(&mut self, obs: &Observation<'_>) -> bool {
        let Some(g) = self.goals.as_ref() else {
            return false;
        };
        let Some(m) = g.milestone() else {
            return false;
        };
        if g.renewed >= RENEWALS {
            return false;
        }
        let seen = HintProgress {
            taken: &g.replies_taken,
            ran: &g.scripts_ran,
        };
        let wanted = hints_to_act(&m.hints, &seen, &g.moved_by, &obs.module.module);
        let here = |tag: &str| {
            obs.module
                .entities
                .iter()
                .chain(self.spawned.iter())
                .filter(|e| {
                    e.tag
                        .as_deref()
                        .is_some_and(|t| crate::goals::tag_matches(tag, t))
                })
                .filter(|e| {
                    obs.snapshot
                        .entities
                        .iter()
                        .any(|v| v.id == e.id && !v.dead && v.open != Some(true))
                })
                .map(|e| e.id)
                .collect::<Vec<_>>()
        };
        let mut left: BTreeSet<EntityId> = wanted
            .iter()
            .filter(|(_, kind)| matches!(*kind, "use" | "talk"))
            .flat_map(|(tag, _)| here(tag))
            .collect();
        left.extend(self.goal_loot_targets(obs));
        left.retain(|t| {
            self.unreachable_targets.iter().any(|(_, u)| u == t)
                || self.pathless_targets.iter().any(|(_, u)| u == t)
                || self.unreached_placeables.iter().any(|(_, u)| u == t)
        });
        if left.is_empty() {
            return false;
        }
        if let Some(g) = self.goals.as_mut() {
            g.renewed += 1;
            g.hint_tries.retain(|t, _| !left.contains(t));
            g.doors_opened.clear();
        }
        self.unreachable_targets.clear();
        self.unreached_placeables.clear();
        self.pathless_targets.clear();
        self.visited_interacts.retain(|t| !left.contains(t));
        self.lock_states.clear();
        self.spent_locks.clear();
        self.leader_switches.clear();
        self.loot_misses = 0;
        true
    }

    /// (route-v39) Whether an `@noreply` word of the milestones up to the
    /// current one forbids the reply. (route-v156) A `@reply` word of the
    /// current one lifts it: the reply an earlier step had to leave alone may
    /// be the very one this step is for.
    pub(super) fn goal_forbids_reply(&self, dlg: &str, entry: u32, reply: u32) -> bool {
        let Some(g) = self.goals.as_ref() else {
            return false;
        };
        let named = |h: &GoalHint| {
            matches!(h, GoalHint::Reply { dlg: d, entry: e, reply: r }
                if d.eq_ignore_ascii_case(dlg)
                    && (*e == entry || *e == crate::goals::ANY_ENTRY)
                    && *r == reply)
        };
        let step = g.step_spoken_for(dlg);
        if step.is_some_and(|m| m.hints.iter().any(named)) {
            return false;
        }
        let upto = g
            .current
            .map_or(0, |i| i + 1)
            .min(g.plan.milestones().len());
        g.plan.milestones()[..upto]
            .iter()
            .chain(step)
            .flat_map(|m| m.hints.iter())
            .any(|h| {
                matches!(h, GoalHint::NoReply { dlg: d, entry: e, reply: r }
                    if d.eq_ignore_ascii_case(dlg)
                        && (*e == entry || *e == crate::goals::ANY_ENTRY)
                        && *r == reply)
            })
    }

    /// (route-v96) Where the reply stands among those the plan names: the
    /// plan's order, those already taken in this conversation last. A menu
    /// that comes back to one entry has several, and "log out" is one.
    pub(super) fn goal_reply_order(
        &self,
        dlg: &str,
        talk: cotoroid_protocol::ConversationId,
        entry: u32,
        reply: u32,
    ) -> Option<(bool, usize)> {
        let g = self.goals.as_ref()?;
        let place = g.step_spoken_for(dlg)?.hints.iter().position(|h| {
            matches!(h, GoalHint::Reply { dlg: d, entry: e, reply: r }
                if d.eq_ignore_ascii_case(dlg)
                    && (*e == entry || *e == crate::goals::ANY_ENTRY)
                    && *r == reply)
        })?;
        let (in_talk, taken) = &g.talk_taken;
        Some((
            *in_talk == Some(talk) && taken.contains(&(entry, reply)),
            place,
        ))
    }

    /// (route-v174) At a menu that offers none of the plan's replies: where the
    /// reply stands among those the plan names at other entries of this
    /// conversation. A console that skips what was done before leaves the plan
    /// in a menu it has no word for; "back" there is the reply it names
    /// elsewhere. Only once the plan has taken a reply in this conversation.
    pub(super) fn goal_reply_elsewhere(
        &self,
        dlg: &str,
        talk: cotoroid_protocol::ConversationId,
        entry: u32,
        reply: u32,
    ) -> Option<(bool, usize)> {
        let g = self.goals.as_ref()?;
        let (in_talk, taken) = &g.talk_taken;
        if *in_talk != Some(talk) || taken.contains(&(entry, reply)) {
            return None;
        }
        // The first step not taken yet, else after all of those.
        let hints = &g.step_spoken_for(dlg)?.hints;
        hints
            .iter()
            .enumerate()
            .filter_map(|(i, h)| match h {
                GoalHint::Reply {
                    dlg: d,
                    entry: e,
                    reply: r,
                } if d.eq_ignore_ascii_case(dlg) && *r == reply => {
                    Some(if taken.contains(&(*e, *r)) {
                        hints.len() + i
                    } else {
                        i
                    })
                }
                _ => None,
            })
            .min()
            .map(|place| (false, place))
    }

    /// Whether the step that speaks for this conversation names or forbids
    /// replies in it.
    pub(super) fn goal_has_replies_for(&self, dlg: &str) -> bool {
        self.goals
            .as_ref()
            .and_then(|g| g.step_spoken_for(dlg))
            .is_some_and(|m| {
                m.hints.iter().any(|h| {
                    matches!(h, GoalHint::Reply { dlg: d, .. } | GoalHint::NoReply { dlg: d, .. }
                        if d.eq_ignore_ascii_case(dlg))
                })
            })
    }

    pub(super) fn goal_names_reply(&self, dlg: &str, entry: u32, reply: u32) -> bool {
        self.goals
            .as_ref()
            .and_then(|g| g.step_spoken_for(dlg))
            .is_some_and(|m| {
                m.hints.iter().any(|h| {
                    matches!(h, GoalHint::Reply { dlg: d, entry: e, reply: r }
                        if d.eq_ignore_ascii_case(dlg)
                            && (*e == entry || *e == crate::goals::ANY_ENTRY)
                            && *r == reply)
                })
            })
    }

    /// The facts the plan is judged by (for tests and reports).
    #[must_use]
    pub fn goal_facts(&self) -> Option<&GoalFacts> {
        self.goals.as_ref().map(|g| &g.progress.facts)
    }

    /// Whether this member handed the lead back as stuck and still stands
    /// where it did.
    #[must_use]
    pub fn marked_stuck(&self, member: EntityId) -> bool {
        self.stuck_members.contains_key(&member)
    }

    /// Whether `target` is marked unreachable under any signature (for
    /// tests and reports).
    #[must_use]
    pub fn marked_unreachable(&self, target: EntityId) -> bool {
        self.unreachable_targets.iter().any(|(_, t)| *t == target)
    }

    /// Seeks the writer as a gate writer (for tests).
    pub fn seek_writer_for_tests(&mut self, writer: NodeId) {
        self.pending_gate_writers.insert(writer);
    }

    /// Whether the writer is a gate writer still sought (for tests).
    #[must_use]
    pub fn seeks_writer(&self, writer: NodeId) -> bool {
        self.pending_gate_writers.contains(&writer)
    }

    /// Sets the walk the leader is on to `target` (for tests).
    pub fn set_active_intent_for_tests(&mut self, target: EntityId) {
        self.active_intent = Some(super::ActiveIntent {
            target,
            command_name: "use".to_string(),
            ticks: 0,
        });
    }

    /// The id of the milestone worked on.
    #[must_use]
    pub fn current_goal(&self) -> Option<&str> {
        self.goals
            .as_ref()
            .and_then(GoalState::milestone)
            .map(|m| m.id.as_str())
    }

    /// The plan's hints, acted on (priority 7a, before looting): the
    /// creature or object a hint of the milestone worked on names is talked
    /// to, used or (if hostile) left to the fight rules, at most
    /// [`HINT_TRIES`] orders while the world is unchanged.
    pub(super) fn rule_goal_hints(&mut self, f: &Frame<'_>, fight: &Fight<'_>) -> Option<Decision> {
        // (route-v28) Only a fight still going on holds the hints: the
        // leader's own combat flag outlasts a fight by hundreds of ticks, and
        // in an area of one fight after another the route's exit took every gap.
        // (route-v128) A hunting `@kill` is itself the fight: while companions
        // were hit in the battle for Khoonda the leader opened doors.
        // (route-v140) A walk into a trigger that is under way goes on when foes
        // come into view, fight others or stand off, and no fight rule wants the
        // tick: the explorer took it and led back down the sky ramp of KotOR II,
        // time after time, with the gate behind the foes already open.
        let walks_on = !fight.in_combat
            && !self.hit_by_living(f.obs)
            && self.goals.as_ref().is_some_and(|g| g.go_walk.is_some());
        let held = !fight.engaged.is_empty() || (fight.under_fire && !self.goal_hunts());
        if held && !walks_on {
            return None;
        }
        let obs = f.obs;
        // Tries start again only when the plan's facts change: any other change
        // (a conversation held) would let the first hinted target starve the rest.
        let epoch = self.goals.as_ref().map_or(0, |g| g.progress.facts.size());
        let g = self.goals.as_ref()?;
        let m = g.milestone()?;
        let goal_id = m.id.clone();
        // (route-v28) A `@put` acts once its first item is held.
        let puts: Vec<(String, Vec<String>)> = m
            .hints
            .iter()
            .filter_map(|h| match h {
                GoalHint::Put { container, items } => Some((container.clone(), items.clone())),
                _ => None,
            })
            .collect();
        for (container, items) in puts {
            if held || fight.under_fire {
                break;
            }
            if let Some(d) = self.goal_put(f, &goal_id, &container, &items) {
                return Some(d);
            }
        }
        if let Some(g) = self.goals.as_ref()
            && f.obs.snapshot.tick.0 < g.put_settle_until
        {
            return Some(Decision {
                queries: Vec::new(),
                commands: Vec::new(),
                reasons: vec![DecisionReason {
                    code: "goal_put_settle".to_string(),
                    explanation: "standing still after a put while its scene starts".to_string(),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: None,
            });
        }
        let g = self.goals.as_ref()?;
        let m = g.milestone()?;
        // Hints act in the plan's order: a `@go` walk waits for the hints
        // before it (route-v24).
        let seen = HintProgress {
            taken: &g.replies_taken,
            ran: &g.scripts_ran,
        };
        let aboard = !self.galaxy_consoles.is_empty() && self.goal_is_here(&obs.module.module);
        let hints = if aboard {
            hints_aboard(&m.hints, |tag| {
                obs.module
                    .entities
                    .iter()
                    .chain(self.spawned.iter())
                    .any(|e| {
                        e.tag
                            .as_deref()
                            .is_some_and(|t| crate::goals::tag_matches(tag, t))
                    })
            })
        } else {
            &m.hints[..]
        };
        let wanted = hints_to_act(hints, &seen, &g.moved_by, &obs.module.module);
        let skill = needed_skill(&m.hints);
        for (tag, kind) in wanted.clone() {
            if held && kind != "go" {
                return None;
            }
            if fight.under_fire && !held && !(kind == "kill" && tag.ends_with('*')) {
                continue;
            }
            if kind == "go" {
                if let Some(d) = self.goal_go(f, &goal_id, &tag) {
                    return Some(d);
                }
                continue;
            }
            let matches = |e: &&cotoroid_protocol::EntityDescriptor| {
                e.tag
                    .as_deref()
                    .is_some_and(|t| crate::goals::tag_matches(&tag, t))
                    && !obs.snapshot.control.party.contains(&e.id)
            };
            // (route-v95) `@use` and `@talk` may name the template instead,
            // for one of several objects that share a tag.
            let named = |e: &&cotoroid_protocol::EntityDescriptor| {
                matches(e)
                    || (kind != "kill"
                        && e.template
                            .as_deref()
                            .is_some_and(|t| t.eq_ignore_ascii_case(&tag))
                        && !obs.snapshot.control.party.contains(&e.id))
            };
            // (route-v41) A `@kill` hint with a tag prefix (`*`) goes for the
            // nearest living creature it names, and attacks a hostile one out
            // of a fight: a pack shares a tag prefix. A plain `@kill` keeps
            // its old way (the first creature with the tag, hostiles left to
            // the fight rules), which the Taris route was tuned with.
            let hunt = kind == "kill" && tag.ends_with('*');
            let found = if hunt {
                let leader_at = obs
                    .snapshot
                    .entities
                    .iter()
                    .find(|e| e.id == f.leader)
                    .map(|e| e.position);
                obs.module
                    .entities
                    .iter()
                    .chain(self.spawned.iter())
                    .filter(matches)
                    .filter_map(|e| {
                        let view = obs
                            .snapshot
                            .entities
                            .iter()
                            .find(|v| v.id == e.id && !v.dead)?;
                        let d = leader_at.map_or(0, |p| {
                            let dx = view.position.x_mm - p.x_mm;
                            let dy = view.position.y_mm - p.y_mm;
                            dx * dx + dy * dy
                        });
                        Some((d, e.id.index, e))
                    })
                    .min_by_key(|(d, i, _)| (*d, *i))
                    .map(|(_, _, e)| e)
            } else {
                // (route-v95) Of several, the nearest the hint has tries left
                // for: seven consoles of one tag stood all over a ship, and
                // the party was sent to the first of the list, past its
                // guards. Not for a `@kill`, as before.
                let place = |id: EntityId| {
                    let e = obs.snapshot.entities.iter().find(|v| v.id == id)?;
                    (!e.dead).then_some(e.position)
                };
                let leader_at = place(f.leader);
                obs.module
                    .entities
                    .iter()
                    .chain(self.spawned.iter())
                    .filter(named)
                    .enumerate()
                    .min_by_key(|(i, e)| {
                        if kind == "kill" {
                            return (false, 0, *i);
                        }
                        let spent = self.goals.as_ref().is_some_and(|g| {
                            g.hint_tries
                                .get(&e.id)
                                .is_some_and(|(n, at)| *at == epoch && *n >= HINT_TRIES)
                        });
                        let away = match (leader_at, place(e.id)) {
                            (Some(a), Some(b)) => {
                                (a.x_mm - b.x_mm).pow(2) + (a.y_mm - b.y_mm).pow(2)
                            }
                            _ => i64::MAX,
                        };
                        (spent, away, *i)
                    })
                    .map(|(_, e)| e)
            };
            let Some(ent) = found else {
                continue;
            };
            let target = ent.id;
            if obs
                .snapshot
                .entities
                .iter()
                .find(|e| e.id == target)
                .is_none_or(|e| e.dead)
            {
                continue;
            }
            let aff = f.leader_affordances.iter().find(|a| a.target == target);
            // A hostile is the fight rules' business. (route-v41) Out of a
            // fight, a hunting `@kill` sends the leader at it, even one too far
            // off for an affordance.
            if aff.is_none_or(|a| a.hostile == Some(true)) && (hunt || aff.is_some()) {
                if hunt {
                    let attacking = f
                        .leader_status
                        .and_then(|s| s.current_action.as_ref())
                        .is_some_and(|a| {
                            a.kind == ActionKind::Attack
                                && a.target == Some(ActionTargetView::Entity(target))
                        });
                    if attacking {
                        return Some(Self::goal_step(
                            "goal_hint_kill_committed",
                            &goal_id,
                            kind,
                            target,
                            Vec::new(),
                        ));
                    }
                    let count = self
                        .goals
                        .as_ref()?
                        .hint_tries
                        .get(&target)
                        .filter(|(_, at)| *at == epoch)
                        .map_or(0, |(n, _)| *n);
                    if count < KILL_ORDERS {
                        if let Some(g) = self.goals.as_mut() {
                            g.hint_tries.insert(target, (count + 1, epoch));
                        }
                        return Some(Self::goal_step(
                            "goal_hint_kill",
                            &goal_id,
                            kind,
                            target,
                            vec![CoreCommand::Attack {
                                actor: f.leader,
                                target,
                                queue: QueueMode::Replace,
                            }],
                        ));
                    }
                }
                continue;
            }
            // (route-v38) A conversation partner that is here but cannot be
            // talked to yet is on its way: the scene that spawned it walks it
            // over and starts the talk itself (Brejik after the race). The
            // party stands still for up to [`HINT_WAIT_TICKS`] instead of
            // talking to bystanders, which cancelled the scene.
            // An object of a `@use` hint is used even when it says it is not
            // available (a locked door with a conversation or a script on use).
            let Some(_) = aff.filter(|a| a.unavailable.is_none() || kind == "use") else {
                if kind == "talk" {
                    let now = obs.snapshot.tick.0;
                    let since = self
                        .goals
                        .as_mut()
                        .map_or(now, |g| *g.hint_wait.entry(target).or_insert(now));
                    if now < since + HINT_WAIT_TICKS {
                        return Some(Self::goal_step(
                            "goal_hint_wait",
                            &goal_id,
                            kind,
                            target,
                            Vec::new(),
                        ));
                    }
                }
                continue;
            };
            if f.interacting_with(target) {
                return Some(Self::goal_step(
                    "goal_hint_committed",
                    &goal_id,
                    kind,
                    target,
                    Vec::new(),
                ));
            }
            // (route-v30) A hinted target the leader could not reach stands
            // behind a closed door more often than not: the closed door
            // nearest to it is opened, and the hint gets its tries back.
            if self.unreachable_targets.iter().any(|(_, t)| *t == target)
                && let Some(door) = self.door_toward(f, target, HINT_DOOR_MM)
            {
                if let Some(g) = self.goals.as_mut() {
                    g.doors_opened.insert(door);
                    g.hint_tries.remove(&target);
                }
                self.unreachable_targets.retain(|(_, t)| *t != target);
                self.active_intent = Some(ActiveIntent {
                    target: door,
                    command_name: "interact".to_string(),
                    ticks: 0,
                });
                return Some(Self::goal_step(
                    "goal_hint_door",
                    &goal_id,
                    kind,
                    door,
                    vec![CoreCommand::Interact {
                        actor: f.leader,
                        target: door,
                        queue: QueueMode::Replace,
                    }],
                ));
            }
            // (route-v124) The last use moved a door: the plan's walk is tried
            // through it before the console is worked again (an airlock's
            // console opens one door and shuts the other).
            if kind == "use" && self.walk_comes_first(f, target, &wanted) {
                continue;
            }
            // (route-v71) Out of reach before, and other doors are open now:
            // the hint gets its tries back, once per set of open doors.
            let failed: Vec<BTreeSet<EntityId>> = self
                .unreached_placeables
                .iter()
                .filter(|(_, t)| *t == target)
                .map(|(doors, _)| doors.clone())
                .collect();
            if let Some(g) = self.goals.as_mut() {
                let tried = g.doors_tried.entry(target).or_default();
                tried.extend(failed);
                if !tried.is_empty() && tried.insert(f.sig.open_doors.clone()) {
                    g.hint_tries.remove(&target);
                }
            }
            let tries = self.goals.as_ref()?.hint_tries.get(&target).copied();
            let count = match tries {
                Some((n, at)) if at == epoch => n,
                _ => 0,
            };
            if count >= HINT_TRIES {
                continue;
            }
            // (route-v31) `@needs:<skill>`: the member with the most ranks in
            // it leads before the hint acts (a terminal's checks read the
            // leader's skill, `GetPartyMemberByIndex(0)`).
            // (route-v160) Without the word, what its conversation checks.
            let best = match skill {
                Some(row) => Self::best_at_skill(f, row),
                None if kind == "use" => {
                    self.console_lead(f.obs, f.leader, &f.member_statuses, target)
                }
                None => None,
            };
            if let Some(best) = best {
                return Some(Decision {
                    commands: vec![CoreCommand::SetLeader { actor: best }],
                    ..Self::goal_step("goal_hint_lead", &goal_id, kind, best, Vec::new())
                });
            }
            if let Some(g) = self.goals.as_mut() {
                g.hint_tries.insert(target, (count + 1, epoch));
                g.hint_order = Some(target);
                if kind == "use" {
                    g.last_use = Some((tag.clone(), target));
                    g.use_doors = f.sig.open_doors.clone();
                }
            }
            // A creature talked to for a hint may be talked to again later.
            self.visited_interacts.remove(&target);
            self.active_intent = Some(ActiveIntent {
                target,
                command_name: if kind == "talk" { "talk" } else { "interact" }.to_string(),
                ticks: 0,
            });
            return Some(Self::goal_step(
                "goal_hint",
                &goal_id,
                kind,
                target,
                vec![CoreCommand::Interact {
                    actor: f.leader,
                    target,
                    queue: QueueMode::Replace,
                }],
            ));
        }
        None
    }

    /// (route-v124) Whether the last use of `target` changed which doors are
    /// open and a `@go` of the plan was not walked yet with the doors as they
    /// are now.
    fn walk_comes_first(
        &self,
        f: &Frame<'_>,
        target: EntityId,
        wanted: &[(String, &'static str)],
    ) -> bool {
        let Some(g) = self.goals.as_ref() else {
            return false;
        };
        let doors = &f.sig.open_doors;
        let moved = g.last_use.as_ref().is_some_and(|(_, t)| *t == target) && g.use_doors != *doors;
        moved
            && f.obs.module.entities.iter().any(|e| {
                let named = e.kind == EntityKind::Trigger
                    && e.tag.as_deref().is_some_and(|t| {
                        wanted
                            .iter()
                            .any(|(w, k)| *k == "go" && w.eq_ignore_ascii_case(t))
                    });
                named
                    && (!g.went.contains(&e.id)
                        || g.doors_tried
                            .get(&e.id)
                            .is_some_and(|tried| !tried.contains(doors)))
            })
    }

    /// (route-v118) The trigger of a `@go` hint is out of reach: the closed
    /// door nearest to it is opened, then the next, each once for a set of
    /// open doors. Left to the explorer, the door nearest to the leader came
    /// first and led out of the module by another way.
    fn go_door(&mut self, f: &Frame<'_>, goal_id: &str, trigger: EntityId) -> Option<Decision> {
        let step = |door, commands| {
            Some(Self::goal_step(
                "goal_go_door",
                goal_id,
                "go",
                door,
                commands,
            ))
        };
        let tried = &self.goals.as_ref()?.doors_opened;
        if let Some(door) = tried.iter().copied().find(|d| f.interacting_with(*d)) {
            return step(door, Vec::new());
        }
        let door = self.door_toward(f, trigger, GO_DOOR_MM)?;
        self.goals.as_mut()?.doors_opened.insert(door);
        self.active_intent = Some(ActiveIntent {
            target: door,
            command_name: "interact".to_string(),
            ticks: 0,
        });
        step(
            door,
            vec![CoreCommand::Interact {
                actor: f.leader,
                target: door,
                queue: QueueMode::Replace,
            }],
        )
    }

    /// (route-v24) Walks the leader into the trigger of a `@go` hint. Once it
    /// stands at the trigger's stand point, or after [`GO_TICKS`], the hint is
    /// done for the run.
    fn goal_go(&mut self, f: &Frame<'_>, goal_id: &str, tag: &str) -> Option<Decision> {
        let obs = f.obs;
        // (route-v114) Several triggers may share the tag, each with its own
        // part (the four bomb sites of KotOR II's Ravager): the first one not
        // walked into yet.
        // (route-v117) Or the hint names the module the trigger leads to,
        // with `/n` for the n-th of several: the exits of a module may all
        // share one tag.
        self.ensure_door_targets(obs);
        let (place, nth) = match tag.split_once('/') {
            Some((m, n)) => (m, n.parse::<usize>().ok()),
            None => (tag, None),
        };
        let leads = |e: &cotoroid_protocol::EntityDescriptor| {
            self.door_targets
                .as_ref()
                .and_then(|t| t.get(&e.id))
                .is_some_and(|m| m.eq_ignore_ascii_case(place))
        };
        let same: Vec<EntityId> = obs
            .module
            .entities
            .iter()
            .filter(|e| {
                e.kind == EntityKind::Trigger
                    && (leads(e)
                        || e.tag
                            .as_deref()
                            .is_some_and(|t| t.eq_ignore_ascii_case(tag)))
            })
            .map(|e| e.id)
            .enumerate()
            .filter(|(i, _)| nth.is_none_or(|n| n == i + 1))
            .map(|(_, id)| id)
            .collect();
        let went = self.goals.as_ref().map(|g| &g.went);
        let trigger = *same
            .iter()
            .find(|t| went.is_none_or(|w| !w.contains(t)))
            .or(same.first())?;
        // (route-v39) A `@go` hint does not take a trigger into a module no
        // nearer to the one it heads for: the tags of the triggers that join
        // two modules are the same on both sides (Dantooine's plains), so the
        // hint that led in would lead straight back out.
        // (route-v120) A hint that names the module means this very exit: two
        // modules of KotOR II's academy lead into each other twice, and the
        // way on goes back into the first.
        if let Some(to) = self.door_targets.as_ref().and_then(|t| t.get(&trigger))
            && !to.eq_ignore_ascii_case(place)
        {
            let hops = |m: &str| self.module_hops.get(m).copied().unwrap_or(u32::MAX);
            if hops(to) >= hops(&obs.module.module) {
                return None;
            }
        }
        let g = self.goals.as_mut()?;
        if g.went.contains(&trigger) {
            // (route-v71) Never reached, and other doors are open now: it is
            // walked to again, once per set of open doors.
            let again = g
                .doors_tried
                .get_mut(&trigger)
                .is_some_and(|tried| tried.insert(f.sig.open_doors.clone()));
            if !again {
                return if g.doors_tried.contains_key(&trigger) {
                    self.go_door(f, goal_id, trigger)
                } else {
                    None
                };
            }
            g.doors_opened.clear();
            g.went.remove(&trigger);
        }
        let target = obs
            .module
            .polygons
            .iter()
            .find(|p| p.entity == trigger)
            .and_then(|p| trigger_stand_point(&p.points, &obs.module.walkmesh));
        let Some(target) = target else {
            g.went.insert(trigger);
            return None;
        };
        // A trigger's script mostly tests `GetIsPC` on the entering object,
        // which holds for the player only (ADR-0027): the player walks in.
        let player = obs.module.player;
        if f.leader != player
            && obs.snapshot.control.party.contains(&player)
            && f.member_statuses.get(&player).is_some_and(|s| s.alive)
        {
            let polygon = obs.module.polygons.iter().find(|p| p.entity == trigger);
            let at = obs.snapshot.entities.iter().find(|e| e.id == player);
            g.go_step_out = match (polygon, at) {
                (Some(p), Some(e))
                    if travel::inside_polygon(&p.points, e.position.x_mm, e.position.y_mm) =>
                {
                    travel::step_out_point(&p.points, e.position, &obs.module.walkmesh)
                        .map(|out| (trigger, out, obs.snapshot.tick.0 + 1))
                }
                _ => None,
            };
            return Some(Decision {
                commands: vec![CoreCommand::SetLeader { actor: player }],
                ..Self::goal_step("goal_go_lead", goal_id, "go", trigger, Vec::new())
            });
        }
        let now = obs.snapshot.tick.0;
        let view = obs.snapshot.entities.iter().find(|e| e.id == f.leader)?;
        // (route-v71) The player was put down inside the trigger while a
        // companion led: its script saw no player enter. It steps out first
        // and then walks in.
        if let Some((t, out, at)) = g.go_step_out
            && t == trigger
        {
            let (dx, dy) = (view.position.x_mm - out.x_mm, view.position.y_mm - out.y_mm);
            if dx * dx + dy * dy > STEP_OUT_NEAR_MM * STEP_OUT_NEAR_MM && now < at + STEP_OUT_TICKS
            {
                let commands = if view.target.is_none() || now == at {
                    vec![CoreCommand::MoveIntent {
                        entity: f.leader,
                        target: out,
                    }]
                } else {
                    Vec::new()
                };
                return Some(Self::goal_step(
                    "goal_go_out",
                    goal_id,
                    "go",
                    trigger,
                    commands,
                ));
            }
            g.go_step_out = None;
        }
        let (dx, dy) = (
            view.position.x_mm - target.x_mm,
            view.position.y_mm - target.y_mm,
        );
        let since = match g.go_walk {
            Some((t, at)) if t == trigger => at,
            _ => now,
        };
        // (route-v71) Near is not inside: a leader put down beside the trigger
        // walks in, unless that walk has ended where it could get no nearer.
        let inside = |x: i64, y: i64| {
            obs.module
                .polygons
                .iter()
                .find(|p| p.entity == trigger)
                .is_some_and(|p| travel::inside_polygon(&p.points, x, y))
        };
        let beside = inside(target.x_mm, target.y_mm)
            && !inside(view.position.x_mm, view.position.y_mm)
            && (since == now || view.target.is_some());
        let near = dx * dx + dy * dy <= EXPLORE_NEAR_MM * EXPLORE_NEAR_MM;
        // (route-v123) Ordered over and over from one spot: the walk starts and
        // is held there, behind a locked door (the decontamination room of
        // KotOR II's Peragus: its console, not the way on, opens it).
        if since == now {
            g.go_still = Some((view.position, 0, now));
        } else if view.target.is_none() {
            let at = view.position;
            g.go_still = Some(match g.go_still {
                Some((from, n, last))
                    if (from.x_mm - at.x_mm).abs() < GO_STILL_MM
                        && (from.y_mm - at.y_mm).abs() < GO_STILL_MM =>
                {
                    let walked = now >= last + GO_STILL_TICKS;
                    (from, n + u32::from(walked), if walked { now } else { last })
                }
                _ => (at, 0, now),
            });
        }
        let held = g.go_still.is_some_and(|(_, n, _)| n >= GO_STILL_ORDERS);
        g.go_stands = if since != now && view.target.is_none() {
            g.go_stands + 1
        } else {
            0
        };
        if (near && !beside) || now >= since + GO_TICKS || g.go_stands >= GO_STANDS || held {
            g.go_walk = None;
            g.go_still = None;
            g.go_stands = 0;
            g.went.insert(trigger);
            if !near {
                g.doors_tried
                    .entry(trigger)
                    .or_default()
                    .insert(f.sig.open_doors.clone());
                return self.go_door(f, goal_id, trigger);
            }
            return None;
        }
        g.go_walk = Some((trigger, since));
        g.go_errand.0 = now;
        let commands = if view.target.is_none() || since == now {
            vec![CoreCommand::MoveIntent {
                entity: f.leader,
                target,
            }]
        } else {
            Vec::new()
        };
        Some(Self::goal_step("goal_go", goal_id, "go", trigger, commands))
    }

    /// (route-v28) Opens the container of a `@put` hint and puts the listed
    /// pack items into it, one a decision, the first item first. The container
    /// is marked visited at once, so the loot rule does not take them back out.
    fn goal_put(
        &mut self,
        f: &Frame<'_>,
        goal_id: &str,
        container_tag: &str,
        items: &[String],
    ) -> Option<Decision> {
        let obs = f.obs;
        let target = obs
            .module
            .entities
            .iter()
            .find(|e| {
                e.kind == EntityKind::Placeable
                    && e.tag
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(container_tag))
            })?
            .id;
        if self.goals.as_ref()?.put_done.contains(&target) {
            return None;
        }
        let held = |tag: &str| {
            f.inventory_items
                .iter()
                .find(|it| it.tag.eq_ignore_ascii_case(tag))
                .map(|it| it.item)
        };
        held(items.first()?)?;
        let aff = f.leader_affordances.iter().find(|a| a.target == target)?;
        if aff.open == Some(true) && aff.in_range {
            self.visited_interacts.insert(target);
            let g = self.goals.as_mut()?;
            let next = items
                .iter()
                .filter_map(|t| held(t))
                .find(|id| !g.put_items.contains(id));
            let Some(item) = next else {
                g.put_done.insert(target);
                return None;
            };
            g.put_items.insert(item);
            g.put_settle_until = obs.snapshot.tick.0 + PUT_SETTLE_TICKS;
            return Some(Self::goal_step(
                "goal_put",
                goal_id,
                "put",
                target,
                vec![CoreCommand::PutItem {
                    actor: f.leader,
                    container: target,
                    item,
                }],
            ));
        }
        // A container closed by its own script while the scene starts is not
        // opened again.
        if obs.snapshot.tick.0 < self.goals.as_ref()?.put_settle_until {
            self.goals.as_mut()?.put_done.insert(target);
            return None;
        }
        if f.interacting_with(target) {
            return Some(Self::goal_step(
                "goal_hint_committed",
                goal_id,
                "put",
                target,
                Vec::new(),
            ));
        }
        let epoch = self.goals.as_ref()?.progress.facts.size();
        let g = self.goals.as_mut()?;
        let count = match g.hint_tries.get(&target).copied() {
            Some((n, at)) if at == epoch => n,
            _ => 0,
        };
        if count >= HINT_TRIES {
            return None;
        }
        g.hint_tries.insert(target, (count + 1, epoch));
        self.active_intent = Some(ActiveIntent {
            target,
            command_name: "interact".to_string(),
            ticks: 0,
        });
        Some(Self::goal_step(
            "goal_hint",
            goal_id,
            "open for put",
            target,
            vec![CoreCommand::Interact {
                actor: f.leader,
                target,
                queue: QueueMode::Replace,
            }],
        ))
    }

    /// (route-v30) The closed, unlocked door nearest to `target` within
    /// `within` millimetres of it and nearer to it than the leader is, not opened
    /// for this milestone before.
    fn door_toward(&self, f: &Frame<'_>, target: EntityId, within: i64) -> Option<EntityId> {
        let pos = |id: EntityId| {
            f.obs
                .snapshot
                .entities
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.position)
        };
        let dist = |a: cotoroid_protocol::Position, b: cotoroid_protocol::Position| {
            let (dx, dy) = (a.x_mm - b.x_mm, a.y_mm - b.y_mm);
            dx * dx + dy * dy
        };
        // A trigger has no body in the snapshot: its outline places it.
        let at = pos(target).or_else(|| {
            let polygon = f.obs.module.polygons.iter().find(|p| p.entity == target)?;
            polygon.points.first().copied()
        })?;
        let leader = pos(f.leader)?;
        let opened = &self.goals.as_ref()?.doors_opened;
        f.leader_affordances
            .iter()
            .filter(|a| {
                a.kind == EntityKind::Door
                    && a.open != Some(true)
                    && a.locked != Some(true)
                    && a.unavailable.is_none()
                    && !opened.contains(&a.target)
            })
            .filter_map(|a| pos(a.target).map(|p| (dist(p, at), a.target)))
            .filter(|&(d, _)| d <= within * within && d < dist(leader, at))
            .min()
            .map(|(_, id)| id)
    }

    /// (route-v31) The living party member with more ranks in the skill row
    /// than the leader, the most of all (the lowest id on a tie), or `None`
    /// when the leader is already the best.
    fn best_at_skill(f: &Frame<'_>, row: i32) -> Option<EntityId> {
        Self::better_at_skill(f.obs, f.leader, &f.member_statuses, row)
    }

    /// (route-v160) The member who should lead before the placeable `target`
    /// is used: the one best at what its conversation checks (a computer's
    /// Computer Use, a droid's Repair), read from the plot. Each takes the
    /// lead once for a placeable, so nothing is handed to and fro.
    pub(super) fn console_lead(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
        statuses: &BTreeMap<EntityId, &CharacterStatusView>,
        target: EntityId,
    ) -> Option<EntityId> {
        let skill = if let Some(known) = self.console_skills.get(&target) {
            *known
        } else {
            let placed = obs.module.entities.iter().find(|e| e.id == target);
            let skill = placed
                .filter(|e| e.kind == EntityKind::Placeable)
                .and_then(|e| e.git_index)
                .and_then(|i| {
                    let module = obs.module.module.to_ascii_lowercase();
                    obs.graph.find(&format!("obj:{module}/placeable#{i}"))
                })
                .and_then(|node| obs.graph.conversation_skill(node));
            self.console_skills.insert(target, skill);
            skill
        }?;
        let best = Self::better_at_skill(obs, leader, statuses, skill)?;
        (!self.stuck_members.contains_key(&best) && self.console_leads.insert((target, best)))
            .then_some(best)
    }

    fn better_at_skill(
        obs: &Observation<'_>,
        leader: EntityId,
        statuses: &BTreeMap<EntityId, &CharacterStatusView>,
        row: i32,
    ) -> Option<EntityId> {
        let ranks = |id: EntityId| {
            statuses
                .get(&id)
                .filter(|s| s.alive)
                .map(|s| s.skills.get(&row).copied().unwrap_or(0))
        };
        let own = ranks(leader).unwrap_or(0);
        obs.snapshot
            .control
            .party
            .iter()
            .filter(|&&m| m != leader)
            .filter_map(|&m| ranks(m).map(|r| (r, std::cmp::Reverse(m))))
            .filter(|&(r, _)| r > own)
            .max()
            .map(|(_, std::cmp::Reverse(m))| m)
    }

    fn goal_step(
        code: &str,
        goal: &str,
        kind: &str,
        target: EntityId,
        commands: Vec<CoreCommand>,
    ) -> Decision {
        Decision {
            commands,
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation: format!("goal {goal}: {kind} #{}", target.index),
            }],
            goal: Some(GoalInfo {
                kind: "goal".to_string(),
                target_node: None,
                entity_id: Some(target),
                summary: format!("{goal}: {kind}"),
            }),
            ..Decision::default()
        }
    }
}

impl RoutePolicy {
    /// (route-v21) The companions play Smart (ADR-0056), the Godot default, so
    /// a run measures what a player gets. Asked once per run.
    pub(super) fn rule_party_tactics(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        if self.tactics_asked
            || obs.snapshot.party_tactics == cotoroid_protocol::PartyTactics::Smart
        {
            return None;
        }
        self.tactics_asked = true;
        Some(Decision {
            commands: vec![CoreCommand::SetPartyTactics {
                tactics: cotoroid_protocol::PartyTactics::Smart,
            }],
            reasons: vec![DecisionReason {
                code: "party_tactics_smart".to_string(),
                explanation: "companions play Smart, the frontend's default".to_string(),
            }],
            ..Decision::default()
        })
    }
}

impl RoutePolicy {
    /// (route-v25) The last resort for a blocker: while
    /// the milestone worked on says `@needs:easy`, the game is played on
    /// Easy; on every other milestone it is put back to Normal. Each change is
    /// a `goal_difficulty` reason in the decision log, so a run that used it
    /// can be told apart.
    pub(super) fn rule_goal_difficulty(&self, obs: &Observation<'_>) -> Option<Decision> {
        let g = self.goals.as_ref()?;
        let easy = g.milestone().is_some_and(|m| {
            m.hints
                .iter()
                .any(|h| matches!(h, GoalHint::Needs(w) if w.eq_ignore_ascii_case("easy")))
        });
        let want = if easy {
            cotoroid_protocol::Difficulty::Easy
        } else {
            cotoroid_protocol::Difficulty::Normal
        };
        if obs.snapshot.difficulty == want {
            return None;
        }
        Some(Decision {
            commands: vec![CoreCommand::SetDifficulty { difficulty: want }],
            reasons: vec![DecisionReason {
                code: "goal_difficulty".to_string(),
                explanation: format!("the plan sets {want:?} for this milestone"),
            }],
            ..Decision::default()
        })
    }
}

impl RoutePolicy {
    /// The module the policy heads for now (a goal plan retargets it).
    #[must_use]
    pub fn destination(&self) -> &str {
        &self.destination_module
    }
}

impl RoutePolicy {
    /// (route-v41) The item tag the milestone worked on says the leader
    /// wields (`@wield`).
    pub(super) fn wield_tag(&self) -> Option<String> {
        self.goals
            .as_ref()
            .and_then(GoalState::milestone)
            .and_then(|m| {
                m.hints.iter().find_map(|h| match h {
                    GoalHint::Wield(t) => Some(t.clone()),
                    _ => None,
                })
            })
    }

    /// The item tags the milestone worked on says the leader must not wear
    /// (`@nowear`), lowercase.
    pub(super) fn nowear_tags(&self) -> BTreeSet<String> {
        self.goals
            .as_ref()
            .and_then(GoalState::milestone)
            .map(|m| {
                m.hints
                    .iter()
                    .filter_map(|h| match h {
                        GoalHint::NoWear(t) => Some(t.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// (route-v21) Takes off what the milestone worked on says the leader
    /// must not wear (priority 7e1, before the worn-test and armour rules,
    /// which skip those items while it stands).
    pub(super) fn rule_goal_nowear(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        if fight.in_combat {
            return None;
        }
        let banned = self.nowear_tags();
        if banned.is_empty() {
            return None;
        }
        let worn = f.obs.query_results.iter().find_map(|r| match r {
            QueryResult::Equipment(eq) => Some(eq),
            _ => None,
        })?;
        let it = worn
            .iter()
            .find(|e| banned.contains(&e.item.tag.to_ascii_lowercase()))?;
        Some(Decision {
            commands: vec![CoreCommand::Unequip {
                actor: f.leader,
                item: it.item.item,
            }],
            reasons: vec![DecisionReason {
                code: "goal_nowear".to_string(),
                explanation: format!("the goal wants slot {} free of {}", it.slot, it.item.tag),
            }],
            goal: Some(GoalInfo {
                kind: "equip".to_string(),
                target_node: None,
                entity_id: None,
                summary: format!("take off {:?}", it.item.item),
            }),
            ..Decision::default()
        })
    }
}

impl RoutePolicy {
    /// (route-v37) A real minigame (the swoop race, the turret game) is
    /// played with the core's headless policies: a race weaves clear of the
    /// obstacles ahead (read once from the scene) toward the pads with the
    /// throttle held, the turret aims at the nearest enemy and
    /// fires. At most one command a tick: an aim waits a tick behind a
    /// changed input.
    pub(super) fn rule_minigame(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        use cotoroid_core::minigame::play::policy::{MinigamePolicy, decide};
        if !matches!(obs.snapshot.control.context, PlayContext::Minigame { .. }) {
            self.minigame_memory = Default::default();
            self.minigame_scene_read = false;
            return None;
        }
        let Some(view) = obs.snapshot.minigame.as_ref() else {
            return Some(Self::idle_wait());
        };
        let policy = if view.kind == cotoroid_protocol::MinigameKind::Turret {
            MinigamePolicy::Aim
        } else {
            MinigamePolicy::Weave
        };
        // The race's obstacles are read once a session (a query round).
        if policy == MinigamePolicy::Weave && !self.minigame_scene_read {
            let scene = obs.query_results.iter().find_map(|r| match r {
                QueryResult::MinigameScene(s) => Some(s.clone()),
                _ => None,
            });
            match scene {
                Some(s) => {
                    self.minigame_scene_read = true;
                    if let Some(s) = s {
                        self.minigame_memory.set_obstacles(&s);
                    }
                }
                None => {
                    return Some(Decision {
                        queries: vec![Query::MinigameScene],
                        ..Decision::default()
                    });
                }
            }
        }
        let commands: Vec<CoreCommand> = decide(policy, view, &mut self.minigame_memory)
            .into_iter()
            .take(1)
            .collect();
        if commands.is_empty() {
            return Some(Self::idle_wait());
        }
        Some(Decision {
            commands,
            reasons: vec![DecisionReason {
                code: "minigame_play".to_string(),
                explanation: format!("playing the {} minigame", policy.word()),
            }],
            goal: Some(GoalInfo {
                kind: "minigame".to_string(),
                target_node: None,
                entity_id: None,
                summary: format!("play the minigame ({})", policy.word()),
            }),
            ..Decision::default()
        })
    }
}

/// (route-v21) Ticks between `PazaakQuit` orders while a match stays open.
const PAZAAK_QUIT_TICKS: u64 = 60;

impl RoutePolicy {
    /// (route-v21) A Pazaak match (opened by a conversation) is given up: the
    /// bot does not play Pazaak yet, and a match left open locks every other
    /// command (seed 12 of sweep v21-s6 spent 18,000 ticks there). In the
    /// wager stage no stake is set yet, so nothing is paid.
    pub(super) fn rule_pazaak(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        if obs.snapshot.control.context != PlayContext::Pazaak {
            return None;
        }
        let now = obs.snapshot.tick.0;
        if self
            .pazaak_quit_at
            .is_some_and(|t| now < t + PAZAAK_QUIT_TICKS)
        {
            return Some(Self::idle_wait());
        }
        self.pazaak_quit_at = Some(now);
        Some(Decision {
            commands: vec![CoreCommand::PazaakQuit],
            reasons: vec![DecisionReason {
                code: "pazaak_quit".to_string(),
                explanation: "the bot does not play Pazaak; giving the match up".to_string(),
            }],
            goal: Some(GoalInfo {
                kind: "screen".to_string(),
                target_node: None,
                entity_id: None,
                summary: "leave the Pazaak match".to_string(),
            }),
            ..Decision::default()
        })
    }
}

impl RoutePolicy {
    /// (route-v38) A reply the core takes by itself (a node with one reply
    /// and no condition) that the plan names counts as taken: the hints after
    /// it waited for good (the race announcer's two automatic replies held
    /// back the talk to Brejik).
    pub(super) fn note_automatic_replies(&mut self, obs: &Observation<'_>) {
        if obs.snapshot.dialogue.is_none()
            && !obs
                .events
                .iter()
                .any(|e| matches!(e, CoreEvent::DialogueReplyChosen { .. }))
        {
            self.node_entries.clear();
        }
        for ev in obs.events {
            match ev {
                CoreEvent::DialogueStarted {
                    conversation,
                    dialogue,
                    ..
                } => {
                    self.dialogue_resrefs
                        .entry(*conversation)
                        .or_insert_with(|| dialogue.clone());
                }
                CoreEvent::DialogueNodeEntered { node, entry, .. } => {
                    self.node_entries.insert(*node, *entry);
                }
                CoreEvent::DialogueReplyChosen {
                    conversation,
                    node,
                    reply,
                    automatic: true,
                    ..
                } => {
                    let (Some(entry), Some(resref)) = (
                        self.node_entries.get(node).copied(),
                        self.dialogue_resrefs.get(conversation).cloned(),
                    ) else {
                        continue;
                    };
                    if self.goal_names_reply(&resref, entry, *reply)
                        && let Some(g) = self.goals.as_mut()
                    {
                        let dlg = resref.to_ascii_lowercase();
                        g.replies_taken.insert((dlg.clone(), entry, *reply));
                        g.replies_taken
                            .insert((dlg, crate::goals::ANY_ENTRY, *reply));
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(entry: u32, reply: u32) -> GoalHint {
        GoalHint::Reply {
            dlg: "term".to_string(),
            entry,
            reply,
        }
    }

    fn none() -> BTreeSet<String> {
        BTreeSet::new()
    }

    fn seen<'a>(
        taken: &'a BTreeSet<(String, u32, u32)>,
        ran: &'a BTreeSet<String>,
    ) -> HintProgress<'a> {
        HintProgress { taken, ran }
    }

    fn plan() -> Vec<GoalHint> {
        vec![
            GoalHint::At("m1".to_string()),
            GoalHint::Use("terminal".to_string()),
            reply(0, 2),
            reply(14, 17),
            GoalHint::Use("lift".to_string()),
        ]
    }

    #[test]
    fn a_hint_after_a_reply_waits_until_the_reply_is_taken() {
        let mut taken = BTreeSet::new();
        assert_eq!(
            ordered_hints(&plan(), &seen(&taken, &none())),
            vec![("terminal".to_string(), "use")]
        );
        taken.insert(("term".to_string(), 0, 2));
        assert_eq!(
            ordered_hints(&plan(), &seen(&taken, &none())),
            vec![("terminal".to_string(), "use")]
        );
        taken.insert(("term".to_string(), 14, 17));
        assert_eq!(
            ordered_hints(&plan(), &seen(&taken, &none())),
            vec![("lift".to_string(), "use")],
            "the terminal is done once its replies are taken"
        );
    }

    #[test]
    fn a_use_hint_that_moved_the_party_is_done() {
        let mut taken = BTreeSet::new();
        taken.insert(("term".to_string(), 0, 2));
        taken.insert(("term".to_string(), 14, 17));
        let mut moved = BTreeMap::new();
        assert_eq!(
            hints_to_act(&plan(), &seen(&taken, &none()), &moved, "m1"),
            vec![("lift".to_string(), "use")]
        );
        moved.insert("lift".to_string(), "m1".to_string());
        assert!(hints_to_act(&plan(), &seen(&taken, &none()), &moved, "m2").is_empty());
        assert_eq!(
            hints_to_act(&plan(), &seen(&taken, &none()), &moved, "m1"),
            vec![("lift".to_string(), "use")],
            "thrown back to where it was used, it acts again"
        );
    }

    #[test]
    fn a_hint_after_a_ran_word_waits_for_the_script() {
        let hints = vec![
            GoalHint::Use("terminal".to_string()),
            reply(14, 17),
            GoalHint::Ran("unlock".to_string()),
            GoalHint::Use("lift".to_string()),
        ];
        let mut taken = BTreeSet::new();
        taken.insert(("term".to_string(), 14, 17));
        assert_eq!(
            ordered_hints(&hints, &seen(&taken, &none())),
            vec![("terminal".to_string(), "use")],
            "the reply was taken but its check failed: the terminal again"
        );
        let mut ran = BTreeSet::new();
        ran.insert("unlock".to_string());
        assert_eq!(
            ordered_hints(&hints, &seen(&taken, &ran)),
            vec![("lift".to_string(), "use")]
        );
    }

    #[test]
    fn a_script_that_ran_proves_the_replies_before_it() {
        let hints = vec![
            GoalHint::Use("terminal".to_string()),
            reply(0, 1),
            reply(2, 2),
            GoalHint::Ran("unlock".to_string()),
            GoalHint::Use("lift".to_string()),
        ];
        let taken: BTreeSet<_> = [("term".to_string(), 0, 1)].into();
        let ran: BTreeSet<String> = ["unlock".to_string()].into();
        let wait = none();
        assert_eq!(acting(&hints, &seen(&taken, &wait)), 2);
        let lift = vec![("lift".to_string(), "use")];
        assert_eq!(ordered_hints(&hints, &seen(&taken, &ran)), lift);
    }

    #[test]
    fn objects_of_waiting_hints_are_held_back() {
        let hints = vec![
            GoalHint::Use("terminal".to_string()),
            reply(14, 17),
            GoalHint::Ran("unlock".to_string()),
            GoalHint::Use("lift".to_string()),
        ];
        let taken = BTreeSet::new();
        let ran = BTreeSet::new();
        let held = waiting_hint_tags(&hints, &seen(&taken, &ran));
        assert!(
            held.contains("lift") && !held.contains("terminal"),
            "{held:?}"
        );
        let mut ran = BTreeSet::new();
        ran.insert("unlock".to_string());
        let mut taken = BTreeSet::new();
        taken.insert(("term".to_string(), 14, 17));
        assert!(waiting_hint_tags(&hints, &seen(&taken, &ran)).is_empty());
    }

    #[test]
    fn objects_of_done_hints_are_held_back() {
        // The race announcer: its replies, then the post-race scene and the
        // talk it leads to.
        let hints = vec![
            GoalHint::Talk("announcer".to_string()),
            reply(0, 7),
            GoalHint::At("m1".to_string()),
            GoalHint::Ran("postrace".to_string()),
            GoalHint::Talk("brejik".to_string()),
        ];
        let mut taken = BTreeSet::new();
        assert!(done_hint_tags(&hints, &seen(&taken, &none())).is_empty());
        taken.insert(("term".to_string(), 0, 7));
        let done = done_hint_tags(&hints, &seen(&taken, &none()));
        assert!(
            done.contains("announcer") && !done.contains("brejik"),
            "{done:?}"
        );
    }

    fn milestone(hints: Vec<GoalHint>) -> crate::goals::Milestone {
        crate::goals::Milestone {
            id: "m".to_string(),
            planet: "p".to_string(),
            kind: MilestoneKind::Main,
            checks: Vec::new(),
            hints,
        }
    }

    #[test]
    fn a_step_belongs_with_the_sides_around_it_and_the_next_main() {
        let plan = GoalPlan::parse(
            "planet p\nmain a module:m1\nside b module:m2\nside c module:m3\nmain d module:m4\nmain e gameend\n",
        )
        .expect("a plan");
        let mut g = GoalState::new(plan);
        for (at, range) in [(0, 0..1), (1, 1..4), (2, 1..4), (3, 1..4), (4, 4..5)] {
            g.current = Some(at);
            assert_eq!(g.stretch(), range, "step {at}");
        }
    }

    #[test]
    fn a_needs_word_names_a_skill_row_or_nothing() {
        let needs = |w: &str| vec![GoalHint::Needs(w.to_string())];
        assert_eq!(needed_skill(&needs("computer")), Some(0));
        assert_eq!(needed_skill(&needs("Security")), Some(6));
        assert_eq!(needed_skill(&needs("treat")), Some(7));
        assert_eq!(needed_skill(&needs("easy")), None);
        assert_eq!(needed_skill(&[]), None);
    }

    #[test]
    fn an_avoided_object_stays_avoided_until_a_milestone_uses_it() {
        let first = milestone(vec![GoalHint::Avoid("Gate".to_string())]);
        let later = milestone(vec![GoalHint::Talk("healer".to_string())]);
        let uses = vec![GoalHint::Use("gate".to_string())];
        let plan = [first, later];
        assert!(avoided_tags(&plan, &plan[1].hints).contains("gate"));
        assert!(avoided_tags(&plan[..1], &plan[0].hints).contains("gate"));
        assert!(avoided_tags(&plan, &uses).is_empty());
    }

    #[test]
    fn the_way_back_to_the_ship_is_left_out_aboard() {
        let hints = vec![
            GoalHint::Use("airlock".to_string()),
            reply(0, 3),
            GoalHint::Go("ramp".to_string()),
            GoalHint::Use("bench".to_string()),
            reply(0, 1),
        ];
        assert_eq!(hints_aboard(&hints, |t| t == "bench"), &hints[3..]);
        assert_eq!(hints_aboard(&hints, |_| false), &hints[..]);
        assert_eq!(hints_aboard(&hints, |_| true), &hints[..]);
        let mut talk = hints.clone();
        talk.insert(0, GoalHint::Talk("crew".to_string()));
        assert_eq!(hints_aboard(&talk, |t| t == "bench"), &talk[..]);
    }

    #[test]
    fn hints_without_replies_all_act_in_order() {
        let hints = vec![
            GoalHint::Talk("a".to_string()),
            GoalHint::Use("b".to_string()),
        ];
        assert_eq!(
            ordered_hints(&hints, &seen(&BTreeSet::new(), &none())),
            vec![("a".to_string(), "talk"), ("b".to_string(), "use")]
        );
    }
}
