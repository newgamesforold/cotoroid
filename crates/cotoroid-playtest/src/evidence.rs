// SPDX-License-Identifier: GPL-3.0-or-later

//! Evidence a run leaves next to its recording: milestones, the tail of the
//! event stream, the final party and pack, and the cycle watch that stops a
//! run going round in circles.
//!
//! Everything here is observation only. The party is read through the
//! protocol's `Query` (which takes `&World` and changes nothing), so none of
//! it can move a digest or a replay.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cotoroid_core::World;
use cotoroid_protocol::{
    CoreEvent, EntityId, ItemUseCategory, ItemView, Query, QueryResult, WorldSnapshot,
};
use serde::{Deserialize, Serialize};

use crate::goals::GoalSummary;
use crate::replay::format_event_line;

/// How many of the last events `tail.txt` holds.
pub const EVENT_RING_CAPACITY: usize = 400;

/// Levels held in one class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassLevel {
    /// The class row's label.
    pub class: String,
    /// Levels in it.
    pub level: i32,
}

/// One party member's sheet. A field is `null` when the protocol gave no
/// sheet for the member.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MemberSheet {
    /// The member's entity slot.
    pub entity: u32,
    /// The member's name (the player has none).
    pub name: Option<String>,
    /// Total level.
    pub level: Option<u32>,
    /// Experience points.
    pub xp: Option<i32>,
    /// Levels by class.
    pub classes: Vec<ClassLevel>,
    /// Current hit points.
    pub hp: Option<i32>,
    /// Maximum hit points.
    pub max_hp: Option<i32>,
    /// Current Force points.
    pub fp: Option<i32>,
    /// Maximum Force points.
    pub max_fp: Option<i32>,
}

/// One line of `milestones.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    /// `start` or `module` (a module entry).
    pub kind: String,
    /// The tick.
    pub tick: u64,
    /// The module the run is in.
    pub module: String,
    /// The active party, leader first as the party table lists it.
    pub party: Vec<MemberSheet>,
    /// The party's credits.
    pub credits: Option<u32>,
    /// Units of healing items in the leader's pack (stack sizes summed).
    pub healing_units: Option<u32>,
}

/// An item in a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackItem {
    /// The item's script tag.
    pub tag: String,
    /// Stack size.
    pub stack: u32,
}

/// An item worn or wielded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WornItem {
    /// The `INVENTORY_SLOT_*` number.
    pub slot: u8,
    /// The item's script tag.
    pub tag: String,
}

/// A member at the end of a run: the sheet, the pack and what is worn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberFinal {
    /// The sheet.
    #[serde(flatten)]
    pub sheet: MemberSheet,
    /// What the member carries.
    pub pack: Vec<PackItem>,
    /// What the member wears or wields.
    pub worn: Vec<WornItem>,
    /// Whether the member is alive.
    pub alive: bool,
}

/// A module entry with its tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryTick {
    /// The module resref.
    pub module: String,
    /// The tick of the entry.
    pub tick: u64,
}

/// `final.json`: where the run ended, and with whom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalEvidence {
    /// The terminal outcome's name.
    pub outcome: String,
    /// The last tick.
    pub tick: u64,
    /// The module the run ended in.
    pub module: String,
    /// The module the run entered last for the first time (the start module
    /// when it never left it).
    pub furthest_module: String,
    /// Every module entry after the first module, in order.
    pub module_entries: Vec<EntryTick>,
    /// `JournalUpdated` events seen.
    pub journal_updates: u64,
    /// The party's credits.
    pub credits: Option<u32>,
    /// Units of healing items in the leader's pack.
    pub healing_units: Option<u32>,
    /// The active party.
    pub party: Vec<MemberFinal>,
    /// (policy route-v21) How far a run with a goal plan got.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goals: Option<GoalSummary>,
}

impl FinalEvidence {
    /// The first party member (the player): level, experience.
    #[must_use]
    pub fn player(&self) -> Option<&MemberFinal> {
        self.party.first()
    }
}

/// What a read of the party gives (the part of a milestone below the tick).
#[derive(Debug, Clone, Default)]
pub struct PartyRead {
    /// The leader, when the party table names one.
    pub leader: Option<EntityId>,
    /// The members as read.
    pub members: Vec<(EntityId, MemberSheet)>,
    /// The party's credits.
    pub credits: Option<u32>,
    /// Healing units in the leader's pack.
    pub healing_units: Option<u32>,
}

impl PartyRead {
    /// Total experience of the party (0 for a member without a sheet).
    #[must_use]
    pub fn total_xp(&self) -> i64 {
        self.members
            .iter()
            .map(|(_, s)| i64::from(s.xp.unwrap_or(0)))
            .sum()
    }

    /// The members' handles.
    #[must_use]
    pub fn ids(&self) -> Vec<EntityId> {
        self.members.iter().map(|(id, _)| *id).collect()
    }
}

fn run_queries(world: &World, queries: &[Query]) -> Vec<QueryResult> {
    if queries.is_empty() {
        Vec::new()
    } else {
        world.query(queries)
    }
}

fn sheet_of(entity: EntityId, view: &cotoroid_protocol::CharacterSheetView) -> MemberSheet {
    MemberSheet {
        entity: entity.index,
        name: view.name.clone(),
        level: Some(view.level),
        xp: Some(view.experience),
        classes: view
            .classes
            .iter()
            .map(|c| ClassLevel {
                class: if c.class.label.is_empty() {
                    c.class
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("row{}", c.class.row))
                } else {
                    c.class.label.clone()
                },
                level: c.level,
            })
            .collect(),
        hp: Some(view.hit_points),
        max_hp: Some(view.max_hit_points),
        fp: Some(view.force_points),
        max_fp: Some(view.max_force_points),
    }
}

fn units_of_healing(world: &World, owner: EntityId, pack: &[ItemView]) -> u32 {
    let queries: Vec<Query> = pack
        .iter()
        .map(|it| Query::ItemOptions {
            actor: owner,
            item: it.item,
        })
        .collect();
    let mut units = 0u32;
    for (it, answer) in pack.iter().zip(run_queries(world, &queries)) {
        if let QueryResult::ItemOptions(Some(o)) = answer
            && o.use_category == ItemUseCategory::HealingItem
        {
            units = units.saturating_add(it.stack.max(1));
        }
    }
    units
}

/// Reads the party's sheets, the credits and the healing units of the
/// leader's pack. `snapshot` names the party when the party table is empty
/// (a world without one).
#[must_use]
pub fn read_party(world: &World, snapshot: &WorldSnapshot) -> PartyRead {
    let first = run_queries(world, &[Query::Party, Query::Credits]);
    let mut leader = snapshot.control.leader;
    let mut ids: Vec<EntityId> = Vec::new();
    let mut credits = None;
    for answer in first {
        match answer {
            QueryResult::Party(p) => {
                leader = p.leader.or(leader);
                ids = p.members;
            }
            QueryResult::Credits(c) => credits = Some(c),
            _ => {}
        }
    }
    if ids.is_empty() {
        ids.clone_from(&snapshot.control.party);
    }
    if leader.is_none() {
        leader = ids.first().copied();
    }
    let sheet_queries: Vec<Query> = ids
        .iter()
        .map(|&actor| Query::CharacterSheet { actor })
        .collect();
    let mut members = Vec::with_capacity(ids.len());
    for (&id, answer) in ids.iter().zip(run_queries(world, &sheet_queries)) {
        let sheet = match answer {
            QueryResult::CharacterSheet(Some(v)) => sheet_of(id, &v),
            _ => MemberSheet {
                entity: id.index,
                ..MemberSheet::default()
            },
        };
        members.push((id, sheet));
    }
    // (route-v156) Every pack of the party: while a companion led, the pack
    // of the main character, which holds nearly all of it, read as none.
    let healing_units = leader.map(|l| {
        let mut owners = ids.clone();
        if !owners.contains(&l) {
            owners.push(l);
        }
        owners
            .into_iter()
            .map(|owner| {
                let pack = match run_queries(world, &[Query::Inventory { owner }]).pop() {
                    Some(QueryResult::Inventory(items)) => items,
                    _ => Vec::new(),
                };
                units_of_healing(world, owner, &pack)
            })
            .fold(0u32, u32::saturating_add)
    });
    PartyRead {
        leader,
        members,
        credits,
        healing_units,
    }
}

/// A milestone line from a party read.
#[must_use]
pub fn milestone(kind: &str, tick: u64, module: &str, read: &PartyRead) -> Milestone {
    Milestone {
        kind: kind.to_string(),
        tick,
        module: module.to_string(),
        party: read.members.iter().map(|(_, s)| s.clone()).collect(),
        credits: read.credits,
        healing_units: read.healing_units,
    }
}

/// Everything `final.json` holds, read from the world as it stands.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn read_final(
    world: &World,
    snapshot: &WorldSnapshot,
    outcome: &str,
    tick: u64,
    module: &str,
    furthest_module: &str,
    module_entries: &[(u64, String)],
    journal_updates: u64,
) -> FinalEvidence {
    let read = read_party(world, snapshot);
    let alive = |id: EntityId| {
        snapshot
            .entities
            .iter()
            .find(|e| e.id == id)
            .is_some_and(|e| !e.dead)
    };
    let queries: Vec<Query> = read
        .members
        .iter()
        .flat_map(|(id, _)| {
            [
                Query::Inventory { owner: *id },
                Query::Equipment { owner: *id },
            ]
        })
        .collect();
    let mut answers = run_queries(world, &queries).into_iter();
    let mut party = Vec::with_capacity(read.members.len());
    for (id, sheet) in &read.members {
        let pack = match answers.next() {
            Some(QueryResult::Inventory(items)) => items
                .into_iter()
                .map(|i| PackItem {
                    tag: i.tag,
                    stack: i.stack.max(1),
                })
                .collect(),
            _ => Vec::new(),
        };
        let worn = match answers.next() {
            Some(QueryResult::Equipment(items)) => items
                .into_iter()
                .map(|e| WornItem {
                    slot: e.slot,
                    tag: e.item.tag,
                })
                .collect(),
            _ => Vec::new(),
        };
        party.push(MemberFinal {
            sheet: sheet.clone(),
            pack,
            worn,
            alive: alive(*id),
        });
    }
    FinalEvidence {
        outcome: outcome.to_string(),
        tick,
        module: module.to_string(),
        furthest_module: furthest_module.to_string(),
        module_entries: module_entries
            .iter()
            .map(|(tick, module)| EntryTick {
                module: module.clone(),
                tick: *tick,
            })
            .collect(),
        journal_updates,
        credits: read.credits,
        healing_units: read.healing_units,
        party,
        goals: None,
    }
}

/// The last [`EVENT_RING_CAPACITY`] events with their ticks, for `tail.txt`.
#[derive(Debug, Clone, Default)]
pub struct EventRing {
    events: VecDeque<(u64, CoreEvent)>,
}

impl EventRing {
    /// An empty ring.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the events of the step that finished `tick`.
    pub fn push_all(&mut self, tick: u64, events: &[CoreEvent]) {
        for e in events {
            if self.events.len() == EVENT_RING_CAPACITY {
                self.events.pop_front();
            }
            self.events.push_back((tick, e.clone()));
        }
    }

    /// How many events it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Whether it holds none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The text of `tail.txt`: one [`format_event_line`] per event, oldest
    /// first.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        for (tick, event) in &self.events {
            out.push_str(&format_event_line(*tick, event));
            out.push('\n');
        }
        out
    }
}

/// One module entry as the cycle watch sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CycleStep {
    tick: u64,
    module: String,
    xp: i64,
    party: Vec<EntityId>,
    journal: u64,
    new_module: bool,
}

/// Why the watch stopped a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CycleVerdict {
    /// The module changes in the window.
    pub changes: usize,
    /// The tick the no-progress stretch started at.
    pub since_tick: u64,
    /// The tick of the last change.
    pub until_tick: u64,
    /// Entries per module in the window.
    pub modules: BTreeMap<String, usize>,
}

impl CycleVerdict {
    /// Diagnostics lines for the report.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let list: Vec<String> = self
            .modules
            .iter()
            .map(|(m, n)| format!("{m} x{n}"))
            .collect();
        vec![
            format!(
                "cycling: {} module changes between tick {} and {} with no new module, no experience, no journal change and no party change",
                self.changes, self.since_tick, self.until_tick
            ),
            format!("cycle modules: {}", list.join(", ")),
        ]
    }
}

/// Watches module entries for a run that goes round in circles: the last
/// `changes` entries brought no module the run had not entered before, no
/// experience, no journal update and no party change, and spanned at least
/// `window_ticks` ticks.
#[derive(Debug, Clone)]
pub struct CycleWatch {
    changes: usize,
    window_ticks: u64,
    visited: BTreeSet<String>,
    furthest: String,
    start: CycleStep,
    history: Vec<CycleStep>,
}

impl CycleWatch {
    /// A watch that starts in `module` with the given party state. `changes`
    /// 0 never triggers.
    #[must_use]
    pub fn new(
        changes: u32,
        window_ticks: u64,
        module: &str,
        xp: i64,
        party: Vec<EntityId>,
        journal: u64,
    ) -> Self {
        let mut visited = BTreeSet::new();
        visited.insert(module.to_string());
        Self {
            changes: changes as usize,
            window_ticks,
            visited,
            furthest: module.to_string(),
            start: CycleStep {
                tick: 0,
                module: module.to_string(),
                xp,
                party,
                journal,
                new_module: true,
            },
            history: Vec::new(),
        }
    }

    /// The module entered last for the first time.
    #[must_use]
    pub fn furthest(&self) -> &str {
        &self.furthest
    }

    /// Records an entry into `module` at `tick` with the party's total
    /// experience, the party and the journal update count at that moment.
    /// Returns the verdict when the run is going round in circles.
    pub fn entered(
        &mut self,
        tick: u64,
        module: &str,
        xp: i64,
        party: Vec<EntityId>,
        journal: u64,
    ) -> Option<CycleVerdict> {
        let new_module = self.visited.insert(module.to_string());
        if new_module {
            self.furthest = module.to_string();
        }
        self.history.push(CycleStep {
            tick,
            module: module.to_string(),
            xp,
            party,
            journal,
            new_module,
        });
        if self.changes == 0 || self.history.len() < self.changes {
            return None;
        }
        let split = self.history.len() - self.changes;
        let window = &self.history[split..];
        let base = if split == 0 {
            &self.start
        } else {
            &self.history[split - 1]
        };
        let last = window.last()?;
        let quiet = window
            .iter()
            .all(|s| !s.new_module && s.party == base.party)
            && last.xp <= base.xp
            && last.journal == base.journal
            && last.tick.saturating_sub(base.tick) >= self.window_ticks;
        if !quiet {
            return None;
        }
        let mut modules = BTreeMap::new();
        for s in window {
            *modules.entry(s.module.clone()).or_insert(0) += 1;
        }
        Some(CycleVerdict {
            changes: window.len(),
            since_tick: base.tick,
            until_tick: last.tick,
            modules,
        })
    }
}

/// Watches a run for progress of any kind: experience gained, a journal
/// change, a module entered for the first time, a lock opened for the first
/// time or a party change. A run that
/// has none of these for `budget` ticks ends as `TerminalOutcome::NoProgress`
/// (policy route-v20): that catches what [`CycleWatch`] does not, a run that
/// stays in one module or one conversation.
#[derive(Debug, Clone)]
pub struct ProgressWatch {
    budget: u64,
    last_progress: u64,
    visited: BTreeSet<String>,
    /// The module the party is in.
    module: String,
    /// Locks seen opened, per module: a base of locked doors is worked
    /// through with nothing else to show for it.
    unlocked: BTreeSet<(String, EntityId)>,
    party_size: usize,
    /// The last different goals of the policy, oldest first.
    goals: VecDeque<String>,
}

/// How many different goals the no-progress report names.
const GOALS_KEPT: usize = 8;

impl ProgressWatch {
    /// A watch for a run that starts in `module` with `party_size` members.
    /// A budget of 0 never expires.
    #[must_use]
    pub fn new(budget: u64, module: &str, party_size: usize) -> Self {
        let mut visited = BTreeSet::new();
        visited.insert(module.to_string());
        Self {
            budget,
            last_progress: 0,
            visited,
            module: module.to_string(),
            unlocked: BTreeSet::new(),
            party_size,
            goals: VecDeque::new(),
        }
    }

    /// Reads the events of the step that ended at `tick`. Experience counts
    /// only when it is gained; the party is compared by size, since a follower
    /// is a new entity in every module it enters.
    pub fn note_step(&mut self, tick: u64, events: &[CoreEvent], party_size: usize) {
        let mut moved = false;
        for e in events {
            moved |= match e {
                CoreEvent::ExperienceChanged { change, .. } => *change > 0,
                CoreEvent::JournalUpdated { .. } => true,
                CoreEvent::LockChanged {
                    entity,
                    locked: false,
                    ..
                } => self.unlocked.insert((self.module.clone(), *entity)),
                _ => false,
            };
        }
        if moved || party_size != self.party_size {
            self.last_progress = tick;
            self.party_size = party_size;
        }
    }

    /// A goal milestone reached (policy route-v21): progress.
    pub fn note_progress(&mut self, tick: u64) {
        self.last_progress = tick;
    }

    /// A module entry: progress the first time only.
    pub fn note_module(&mut self, tick: u64, module: &str) {
        self.module = module.to_string();
        if self.visited.insert(module.to_string()) {
            self.last_progress = tick;
        }
    }

    /// Keeps a goal the policy has changed to.
    pub fn note_goal(&mut self, goal: String) {
        if self.goals.back() == Some(&goal) {
            return;
        }
        self.goals.retain(|g| *g != goal);
        self.goals.push_back(goal);
        if self.goals.len() > GOALS_KEPT {
            self.goals.pop_front();
        }
    }

    /// Whether the budget has run out at `tick`.
    #[must_use]
    pub fn expired(&self, tick: u64) -> bool {
        self.budget > 0 && tick.saturating_sub(self.last_progress) >= self.budget
    }

    /// Diagnostics lines for the report: how long, and the last goals.
    #[must_use]
    pub fn lines(&self, tick: u64) -> Vec<String> {
        let goals: Vec<&str> = self.goals.iter().map(String::as_str).collect();
        vec![
            format!(
                "no progress: {} ticks since tick {} with no experience, journal change, first-time module or party change",
                tick.saturating_sub(self.last_progress),
                self.last_progress
            ),
            format!("last goals: {}", goals.join(" | ")),
        ]
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::Tick;

    fn watch(n: u32, window: u64) -> CycleWatch {
        CycleWatch::new(n, window, "a", 0, vec![EntityId::new(1, 0)], 0)
    }

    #[test]
    fn no_progress_is_counted_from_the_last_gain_journal_new_module_or_party_change() {
        let xp = |change: i32| CoreEvent::ExperienceChanged {
            tick: Tick(0),
            creature: EntityId::new(1, 0),
            experience: 100,
            change,
            level_pending: false,
        };
        let mut w = ProgressWatch::new(100, "a", 1);
        assert!(!w.expired(99));
        assert!(w.expired(100));
        w.note_step(50, &[xp(10)], 1);
        assert!(!w.expired(149));
        assert!(w.expired(150));
        // Experience lost is not progress; a party change is.
        w.note_step(60, &[xp(-10)], 1);
        assert!(w.expired(150));
        w.note_step(70, &[], 2);
        assert!(!w.expired(169));
        // A module counts the first time only.
        w.note_module(80, "b");
        assert!(!w.expired(179));
        w.note_module(120, "a");
        w.note_module(130, "b");
        assert!(w.expired(180));
    }

    #[test]
    fn a_no_progress_budget_of_zero_never_ends_a_run_and_the_report_names_the_goals() {
        // A lock opened counts the first time, in each module.
        let mut w = ProgressWatch::new(100, "a", 1);
        let unlocked = [CoreEvent::LockChanged {
            tick: cotoroid_protocol::Tick(50),
            entity: EntityId::new(5, 0),
            locked: false,
            by: None,
        }];
        w.note_step(50, &unlocked, 1);
        assert!(!w.expired(149));
        w.note_step(140, &unlocked, 1);
        assert!(w.expired(150), "the same lock again is nothing new");
        w.note_module(160, "b");
        w.note_step(200, &unlocked, 1);
        assert!(!w.expired(299));
        let w = ProgressWatch::new(0, "a", 1);
        assert!(!w.expired(u64::MAX));
        let mut w = ProgressWatch::new(10, "a", 1);
        for g in ["x", "y", "x", "x"] {
            w.note_goal(g.to_string());
        }
        let lines = w.lines(10).join(
            "
",
        );
        assert!(lines.contains("last goals: y | x"), "{lines}");
        assert!(lines.contains("10 ticks since tick 0"), "{lines}");
    }

    #[test]
    fn the_ring_keeps_the_last_four_hundred_events_in_order() {
        let mut ring = EventRing::new();
        let ev = |t: u64| CoreEvent::PartyDown { tick: Tick(t) };
        for t in 0..500u64 {
            ring.push_all(t, &[ev(t)]);
        }
        assert_eq!(ring.len(), EVENT_RING_CAPACITY);
        let text = ring.render();
        assert!(text.starts_with("t=100 "), "{}", &text[..40]);
        assert!(text.trim_end().ends_with("\"tick\":499}}"), "{text}");
    }

    #[test]
    fn a_quiet_bounce_between_known_modules_is_a_cycle() {
        let mut w = watch(4, 0);
        let party = vec![EntityId::new(1, 0)];
        // The first entry into b is new, so it resets the window.
        assert!(w.entered(10, "b", 0, party.clone(), 0).is_none());
        let mut verdict = None;
        for (i, m) in ["a", "b", "a", "b"].iter().enumerate() {
            verdict = w.entered(20 + i as u64 * 10, m, 0, party.clone(), 0);
        }
        let v = verdict.expect("four quiet changes");
        assert_eq!(v.changes, 4);
        assert_eq!(v.since_tick, 10);
        assert_eq!(v.modules["a"], 2);
        assert_eq!(v.modules["b"], 2);
        assert!(v.lines()[1].contains("a x2, b x2"));
    }

    #[test]
    fn experience_a_journal_update_a_party_change_or_a_new_module_prevents_it() {
        let party = vec![EntityId::new(1, 0)];
        let run = |bump: &dyn Fn(usize) -> (&'static str, i64, Vec<EntityId>, u64)| {
            let mut w = watch(4, 0);
            let mut last = None;
            // Enter b once so the bounce below visits known modules only.
            w.entered(5, "b", 0, party.clone(), 0);
            for i in 0..6 {
                let (m, xp, p, j) = bump(i);
                last = w.entered(10 + i as u64, m, xp, p, j);
                if last.is_some() {
                    return true;
                }
            }
            last.is_some()
        };
        let bounce = |i: usize| if i.is_multiple_of(2) { "a" } else { "b" };
        assert!(run(&|i| (bounce(i), 0, party.clone(), 0)), "control");
        assert!(
            !run(&|i| (bounce(i), i as i64 * 10, party.clone(), 0)),
            "xp gained every change"
        );
        assert!(
            !run(&|i| (bounce(i), 0, party.clone(), i as u64)),
            "journal changed every change"
        );
        assert!(
            !run(&|i| (
                bounce(i),
                0,
                vec![EntityId::new(1, 0), EntityId::new(2 + i as u32, 0)],
                0
            )),
            "party changed every change"
        );
        assert!(
            !run(&|i| (
                if i.is_multiple_of(2) {
                    "a"
                } else {
                    ["c", "d", "e"][i / 2]
                },
                0,
                party.clone(),
                0
            )),
            "a new module every other change"
        );
    }

    #[test]
    fn zero_turns_it_off_and_the_tick_window_must_be_spanned() {
        let party = vec![EntityId::new(1, 0)];
        let mut off = watch(0, 0);
        off.entered(1, "b", 0, party.clone(), 0);
        for i in 0..50 {
            assert!(off.entered(2 + i, "a", 0, party.clone(), 0).is_none());
        }
        // Quick bounce: 4 changes within 3 ticks are not a cycle at window 100.
        let mut w = watch(4, 100);
        w.entered(1, "b", 0, party.clone(), 0);
        for (i, m) in ["a", "b", "a", "b"].iter().enumerate() {
            assert!(w.entered(2 + i as u64, m, 0, party.clone(), 0).is_none());
        }
        // The same stretch, spread out, is one.
        assert!(w.entered(500, "a", 0, party.clone(), 0).is_some());
    }

    #[test]
    fn the_furthest_module_is_the_last_one_entered_for_the_first_time() {
        let mut w = watch(12, 0);
        let party = vec![EntityId::new(1, 0)];
        assert_eq!(w.furthest(), "a");
        w.entered(1, "b", 0, party.clone(), 0);
        w.entered(2, "c", 0, party.clone(), 0);
        w.entered(3, "a", 0, party.clone(), 0);
        assert_eq!(w.furthest(), "c");
    }
}
