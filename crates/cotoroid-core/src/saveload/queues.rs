// SPDX-License-Identifier: GPL-3.0-or-later

//! What the objects of an original save were doing (ADR-0021,
//! `specs/saves.md` section 12.6): the `ActionList` of every
//! saved creature, door and placeable, and the script work waiting in the
//! module's `EventQueue` (`DelayCommand`).
//!
//! Content leans on both. An ambient script marks its creature busy, queues
//! an animation and queues the command that clears the mark; another queues
//! gestures and, last, the command that queues the next round. The marks are
//! in the save's locals, so without the queue the creature stays busy, and
//! idle, for good.
//!
//! A saved command (`ActionDoCommand`, `DelayCommand`) carries the script's
//! code, the place to go on from and the stack: the script's globals, then
//! the locals. It becomes a [`Continuation`] when the profile's script of that
//! name is the same code; the core resumes only the very program a
//! continuation was captured in. A command of another version of the script is
//! counted and left out.
//!
//! What an action had already done is not in the save (an animation's or a
//! wait's own length is, not what is left), so each starts anew.
//!
//! Not restored, and counted: the queues of the party (the followers are
//! told anew where to go), of the dead and of creatures off the map, fights
//! and casts (the creature's scripts start them again), and the few kinds
//! with no action of ours.
//!
//! A save is untrusted input: nothing here panics.

use std::collections::BTreeSet;

use cotoroid_formats::gff::{Gff, Struct, Value};
use cotoroid_ncs::vm::{
    Continuation, EngineHandle, EngineType, ObjectId, ScriptContext, ScriptDigest, ScriptRef,
    ScriptString, Value as Cell,
};
use cotoroid_protocol::{EntityId, Position, ScriptObject, ScriptSource};
use cotoroid_resources::ResRef;

use super::report::SaveLoadReport;
use crate::effects::saved::{OBJECT_LISTS, SavedIds, objects_of, saved_creatures, saved_ids};
use crate::script::{
    Action, Job, LocationValue, MoveGoal, QuickAct, RandomWalk, animation, delay_ticks,
    duration_arg, encode_object, force_ticks,
};
use crate::world::{TICK_RATE_HZ, World};

/// The saved action numbers (KotOR.js `ActionType`, `docs/THIRD_PARTY.md`).
mod kinds {
    pub(super) const MOVE_TO_POINT: i64 = 1;
    pub(super) const PLAY_ANIMATION: i64 = 6;
    pub(super) const CHECK_MOVE_TO_OBJECT_RADIUS: i64 = 17;
    pub(super) const WAIT: i64 = 30;
    pub(super) const DO_COMMAND: i64 = 37;
    pub(super) const RANDOM_WALK: i64 = 45;
    pub(super) const BARK_STRING: i64 = 62;
}

/// The lists of the saved GIT whose objects have a queue.
const LISTS: [&str; 3] = ["Creature List", "Door List", "Placeable List"];
/// `EventId` of delayed script work.
pub(super) const TIMED_EVENT: i128 = 1;
/// Bits of a saved move's fifth value.
const MOVE_RUN: i64 = 1;
const MOVE_FORCED: i64 = 4;
/// The header a saved script's code lacks: signature, size marker, size.
const NCS_HEADER: usize = 13;
/// From a `STORE_STATE` to the place its command goes on from.
const RESUME_DISTANCE: usize = 16;
/// The saved ids of the module and its area.
const SAVED_MODULE: i64 = 0;
const SAVED_AREA: i64 = 1;
/// Entries read of one queue; the longest seen in a save has fewer than 400.
const MAX_ACTIONS: usize = 1_024;

/// What the save start did with saved queues.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedQueuesReport {
    /// Objects that go on with what they were doing.
    pub objects: usize,
    /// Actions put back on their queues.
    pub actions: usize,
    /// Of those, script commands.
    pub commands: usize,
    /// Delayed commands put back in the scheduler.
    pub delayed: usize,
}

fn params(action: &Struct) -> &[Struct] {
    // The label is misspelt in the format.
    action.get_list("Paramaters").unwrap_or(&[])
}

fn int(p: &[Struct], i: usize) -> Option<i64> {
    i64::try_from(p.get(i)?.get_integer("Value")?).ok()
}

fn int32(p: &[Struct], i: usize) -> Option<i32> {
    i32::try_from(int(p, i)?).ok()
}

fn float(p: &[Struct], i: usize) -> Option<f32> {
    match p.get(i)?.get("Value")? {
        Value::Float(v) if v.is_finite() => Some(*v),
        _ => None,
    }
}

fn mm(metres: f32) -> i64 {
    i64::from(crate::quantise_mm(metres))
}

fn point(p: &[Struct]) -> Option<Position> {
    Some(Position::new(
        mm(float(p, 0)?),
        mm(float(p, 1)?),
        mm(float(p, 2)?),
    ))
}

fn kind(action: &Struct) -> i64 {
    action
        .get_integer("ActionId")
        .and_then(|v| i64::try_from(v).ok())
        .unwrap_or(-1)
}

fn group(action: &Struct) -> Option<i128> {
    action.get_integer("GroupActionId")
}

/// The script situation of a saved command.
fn situation(action: &Struct) -> Option<&Struct> {
    params(action).first()?.get_struct("Value")
}

fn script_name(situation: &Struct) -> Option<String> {
    let name = situation.get_string("Name")?.trim().to_ascii_lowercase();
    ResRef::new(&name).is_ok().then_some(name)
}

/// The scripts the saved queues and events go on in, for the module load to
/// read with its own.
pub(super) fn scripts(ifo: Option<&Gff>, git: &Gff) -> Vec<String> {
    let mut out = BTreeSet::new();
    for label in LISTS {
        for object in git.root.get_list(label).unwrap_or(&[]) {
            for action in object.get_list("ActionList").unwrap_or(&[]) {
                if kind(action) == kinds::DO_COMMAND {
                    out.extend(situation(action).and_then(script_name));
                }
            }
        }
    }
    for event in events(ifo) {
        out.extend(event.get_struct("EventData").and_then(script_name));
    }
    out.into_iter().collect()
}

fn events(ifo: Option<&Gff>) -> impl Iterator<Item = &Struct> {
    ifo.and_then(|g| g.root.get_list("EventQueue"))
        .unwrap_or(&[])
        .iter()
        .filter(|e| e.get_integer("EventId") == Some(TIMED_EVENT))
}

/// Puts the saved queues back on the world's objects and the delayed
/// commands back in its scheduler.
pub(super) fn apply(
    world: &mut World,
    ifo: Option<&Gff>,
    git: &Gff,
    player: &Struct,
    r: &mut SaveLoadReport,
) {
    if world.script.is_none() {
        for label in LISTS {
            for object in git.root.get_list(label).unwrap_or(&[]) {
                let queued = object.get_list("ActionList").map_or(0, <[Struct]>::len);
                r.skip("git.action_list.scripts_off", queued);
            }
        }
        r.skip("ifo.event_queue.scripts_off", events(ifo).count());
        return;
    }
    let ids = saved_ids(world, Some(git), player);
    let creatures = git.root.get_list("Creature List").unwrap_or(&[]);
    let mut owners: Vec<(EntityId, &Struct)> = saved_creatures(world)
        .into_iter()
        .filter_map(|(id, index)| Some((id, creatures.get(index)?)))
        .collect();
    for (kind, label) in OBJECT_LISTS {
        owners.extend(objects_of(world, git, kind, label));
    }
    for (id, saved) in owners {
        let list = saved.get_list("ActionList").unwrap_or(&[]);
        if list.is_empty() {
            continue;
        }
        if world.control.in_party(id) {
            r.skip("git.action_list.party", list.len());
            continue;
        }
        // A companion's puppet that is not with the party is off the map.
        if !world.entities.contains_key(&id) {
            r.skip("git.action_list.not_present", list.len());
            continue;
        }
        if world.is_dead(id) {
            r.skip("git.action_list.dead", list.len());
            continue;
        }
        let owner = ScriptObject::Entity(id);
        let actions = read_queue(world, owner, list, &ids, r);
        if actions.is_empty() {
            continue;
        }
        r.queues.objects += 1;
        for action in actions {
            r.queues.actions += 1;
            r.queues.commands += usize::from(matches!(action, Action::DoCommand(_)));
            crate::script::restore_action(world, owner, action);
        }
    }
    delayed(world, ifo, &ids, r);
}

/// The actions of one saved queue, in order. One order of a script can be
/// several saved entries (a move and its range check; a stroll's leg, rest
/// and walk): they share a group number.
fn read_queue(
    world: &mut World,
    owner: ScriptObject,
    list: &[Struct],
    ids: &SavedIds,
    r: &mut SaveLoadReport,
) -> Vec<Action> {
    let mut out = Vec::new();
    let mut entries = list.iter().take(MAX_ACTIONS).peekable();
    r.skip(
        "git.action_list.beyond_limit",
        list.len().saturating_sub(MAX_ACTIONS),
    );
    while let Some(entry) = entries.next() {
        let p = params(entry);
        let number = kind(entry);
        let same_group = |next: &&&Struct, k: i64| kind(next) == k && group(next) == group(entry);
        let action = match number {
            kinds::MOVE_TO_POINT => {
                let check = entries
                    .next_if(|n| same_group(&n, kinds::CHECK_MOVE_TO_OBJECT_RADIUS))
                    .map(params);
                move_to(p, check, ids)
            }
            kinds::CHECK_MOVE_TO_OBJECT_RADIUS => check_only(p, ids),
            kinds::WAIT => {
                let ticks = float(p, 0).map(delay_ticks);
                match entries.next_if(|n| same_group(&n, kinds::RANDOM_WALK)) {
                    Some(walk) => Some(Action::RandomWalk(RandomWalk {
                        home: point(params(walk)),
                        pause_left: ticks.and_then(|t| u32::try_from(t).ok()).unwrap_or(0),
                        ..RandomWalk::default()
                    })),
                    None => ticks.map(|ticks_left| Action::Wait { ticks_left }),
                }
            }
            kinds::RANDOM_WALK => Some(Action::RandomWalk(RandomWalk {
                home: point(p),
                ..RandomWalk::default()
            })),
            kinds::PLAY_ANIMATION => animate(world, owner, p),
            kinds::DO_COMMAND => match situation(entry)
                .ok_or("unreadable")
                .and_then(|s| command(world, owner, s, ids).map(|c| Action::DoCommand(Box::new(c))))
            {
                Ok(a) => Some(a),
                Err(why) => {
                    r.skip(&format!("git.action_list.command_{why}"), 1);
                    continue;
                }
            },
            kinds::BARK_STRING => int32(p, 0).map(|s| Action::Quick(QuickAct::Bark(s))),
            _ => None,
        };
        match action {
            Some(a) => out.push(a),
            None => r.skip(&format!("git.action_list.kind_{number}"), 1),
        }
    }
    out
}

/// A saved move with the range check that follows it, when it is one to an
/// object.
fn move_to(p: &[Struct], check: Option<&[Struct]>, ids: &SavedIds) -> Option<Action> {
    let target = int(p, 4).and_then(|o| ids.get(&o)).copied();
    let goal = match (target, check) {
        (Some(id), Some(_)) => MoveGoal::Object(ScriptObject::Entity(id)),
        _ => MoveGoal::Point(point(p)?),
    };
    let flags = int(p, 5).unwrap_or(0);
    let range = check
        .and_then(|c| float(c, 2))
        .or_else(|| float(p, 6))
        .unwrap_or(0.0);
    Some(Action::MoveTo {
        goal,
        range_mm: mm(range).max(0),
        started: false,
        force_ticks_left: (flags & MOVE_FORCED != 0)
            .then(|| force_ticks(float(p, 8).unwrap_or(0.0))),
        walk: flags & MOVE_RUN == 0,
    })
}

/// A range check whose move is over: the creature is about there.
fn check_only(p: &[Struct], ids: &SavedIds) -> Option<Action> {
    Some(Action::MoveTo {
        goal: MoveGoal::Object(ScriptObject::Entity(*ids.get(&int(p, 0)?)?)),
        range_mm: mm(float(p, 2)?).max(0),
        started: false,
        force_ticks_left: None,
        walk: int(p, 1) == Some(0),
    })
}

/// A saved animation, from the original's own number for it.
fn animate(world: &World, owner: ScriptObject, p: &[Struct]) -> Option<Action> {
    let ScriptObject::Entity(id) = owner else {
        return None;
    };
    let above = world.game.traits().script_animation_rows_above;
    let entity = world.entities.get(&id)?.kind;
    let speed = float(p, 1).unwrap_or(1.0).abs().clamp(0.001, 1_000.0);
    Some(Action::Animate {
        animation: animation::from_saved(entity, int32(p, 0)?, above)?,
        speed_milli: u32::try_from(mm(speed)).unwrap_or(1_000),
        duration_ticks: duration_arg(float(p, 2).unwrap_or(0.0)),
        ticks_left: None,
    })
}

/// The command a script situation holds, run by `owner`.
fn command(
    world: &mut World,
    owner: ScriptObject,
    s: &Struct,
    ids: &SavedIds,
) -> Result<Continuation, &'static str> {
    const UNREADABLE: &str = "unreadable";
    let name = script_name(s).ok_or(UNREADABLE)?;
    let code = s.get_void("Code").ok_or(UNREADABLE)?;
    let at = s
        .get_integer("InstructionPtr")
        .and_then(|v| usize::try_from(v).ok())
        .ok_or(UNREADABLE)?;
    let store = at.checked_sub(RESUME_DISTANCE).ok_or(UNREADABLE)?;
    // `STORE_STATE`, then the bytes of globals and of locals it kept.
    let sizes = match code.get(store..store + 10) {
        Some([0x2C, 0x10, g @ .., l0, l1, l2, l3]) => {
            let g: [u8; 4] = g.try_into().map_err(|_| UNREADABLE)?;
            [
                u32::from_be_bytes(g),
                u32::from_be_bytes([*l0, *l1, *l2, *l3]),
            ]
        }
        _ => return Err(UNREADABLE),
    };
    let [globals, locals] = sizes.map(|bytes| usize::try_from(bytes / 4).unwrap_or(usize::MAX));
    // A command with nothing on its stack is saved without one.
    let stack = s
        .get_struct("Stack")
        .and_then(|t| t.get_list("Stack"))
        .unwrap_or(&[]);
    if globals.checked_add(locals) != Some(stack.len()) {
        return Err(UNREADABLE);
    }
    let digest = {
        let size = u32::try_from(code.len() + NCS_HEADER).map_err(|_| UNREADABLE)?;
        let mut file = Vec::with_capacity(code.len() + NCS_HEADER);
        file.extend_from_slice(b"NCS V1.0B");
        file.extend_from_slice(&size.to_be_bytes());
        file.extend_from_slice(code);
        ScriptDigest::of(&file)
    };
    let resume = u32::try_from(at + NCS_HEADER).map_err(|_| UNREADABLE)?;
    let script = {
        let state = world.script.as_deref().ok_or("scripts_off")?;
        if state.engine.program(&name).is_none() {
            return Err("script_missing");
        }
        let program = state
            .engine
            .program_with_digest(&name, &digest)
            .filter(|p| p.index_at(resume).is_some())
            .ok_or("script_changed")?;
        ScriptRef {
            name: program.script().name.clone(),
            digest,
        }
    };
    let mut cells = Vec::with_capacity(stack.len());
    for cell in stack {
        cells.push(value(world, cell, ids)?);
    }
    let locals = cells.split_off(globals);
    Ok(Continuation {
        script,
        resume_offset: resume,
        globals: cells,
        locals,
        context: ScriptContext::new(encode_object(owner)),
    })
}

/// One cell of a saved stack.
fn value(world: &mut World, cell: &Struct, ids: &SavedIds) -> Result<Cell, &'static str> {
    const UNREADABLE: &str = "unreadable";
    let integer = || cell.get_integer("Value").ok_or(UNREADABLE);
    Ok(match cell.get_integer("Type") {
        Some(3) => Cell::Int(i32::try_from(integer()?).map_err(|_| UNREADABLE)?),
        Some(4) => match cell.get("Value") {
            Some(Value::Float(v)) => Cell::Float(*v),
            _ => return Err(UNREADABLE),
        },
        Some(5) => Cell::String(ScriptString::from(
            cell.get_string("Value").ok_or(UNREADABLE)?,
        )),
        Some(6) => Cell::Object(object(i64::try_from(integer()?).unwrap_or(-1), ids)),
        Some(18) => {
            let l = cell.get_struct("GameDefinedStrct").ok_or(UNREADABLE)?;
            let f = |label: &str| match l.get(label) {
                Some(Value::Float(v)) if v.is_finite() => *v,
                _ => 0.0,
            };
            let facing =
                crate::angle::facing_from_direction_f32(f("OrientationX"), f("OrientationY"))
                    .unwrap_or_default();
            let location = LocationValue {
                x_mm: mm(f("PositionX")),
                y_mm: mm(f("PositionY")),
                z_mm: mm(f("PositionZ")),
                facing: facing.0,
            };
            let state = world.script.as_deref_mut().ok_or("scripts_off")?;
            Cell::Engine(
                EngineType::Location,
                EngineHandle(state.locations.intern(location)),
            )
        }
        // An effect on the stack: a handful of saves have one.
        _ => return Err("engine_value"),
    })
}

/// The object a saved id names; one that is not in the world is
/// `OBJECT_INVALID` to the script, as an object that is gone is.
fn object(saved: i64, ids: &SavedIds) -> ObjectId {
    match (ids.get(&saved), saved) {
        (Some(id), _) => encode_object(ScriptObject::Entity(*id)),
        (None, SAVED_MODULE) => encode_object(ScriptObject::Module),
        (None, SAVED_AREA) => encode_object(ScriptObject::Area),
        _ => ObjectId::INVALID,
    }
}

/// `DelayCommand` work: due as long after the start as it was after the save
/// was made, by the module's clock.
fn delayed(world: &mut World, ifo: Option<&Gff>, ids: &SavedIds, r: &mut SaveLoadReport) {
    let Some(ifo) = ifo else {
        return;
    };
    let get = |s: &Struct, l: &str| s.get_integer(l).and_then(|v| i64::try_from(v).ok());
    let day_ms = get(&ifo.root, "Mod_MinPerHour")
        .filter(|m| *m > 0)
        .unwrap_or(2)
        .saturating_mul(24 * 60_000);
    let at = |day: i64, ms: i64| day.saturating_mul(day_ms).saturating_add(ms);
    let saved_at = at(
        get(&ifo.root, "Mod_PauseDay").unwrap_or(0),
        get(&ifo.root, "Mod_PauseTime").unwrap_or(0),
    );
    let now = world.now();
    for event in events(Some(ifo)) {
        let caller = match get(event, "CallerId") {
            Some(id) => crate::script::decode_object(object(id, ids)),
            None => None,
        };
        let Some(caller) = caller else {
            r.skip("ifo.event_queue.caller_gone", 1);
            continue;
        };
        let read = event
            .get_struct("EventData")
            .ok_or("unreadable")
            .and_then(|s| command(world, caller, s, ids));
        match read {
            Ok(continuation) => {
                let due = at(
                    get(event, "Day").unwrap_or(0),
                    get(event, "Time").unwrap_or(0),
                );
                let ms = u64::try_from(due.saturating_sub(saved_at)).unwrap_or(0);
                world.queue_job(
                    now.saturating_add(ms.saturating_mul(u64::from(TICK_RATE_HZ)) / 1_000),
                    Job::Continuation {
                        caller,
                        source: ScriptSource::Delay,
                        continuation: Box::new(continuation),
                        entering: None,
                    },
                );
                r.queues.delayed += 1;
            }
            Err(why) => r.skip(&format!("ifo.event_queue.command_{why}"), 1),
        }
    }
}
