// SPDX-License-Identifier: GPL-3.0-or-later

//! What the objects of an original save were doing goes on (ADR-0021,
//! `specs/saves.md` section 12.6): saved action queues and delayed commands. All
//! synthetic: the saved script situations are made from the test module's own
//! compiled scripts, laid out as the original writes them.

use cotoroid_core::script::{Action, MoveGoal, ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, SaveLoaded, load_from_save, run_scheduled_keep};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::ncs::{Ncs, Operands};
use cotoroid_protocol::ScriptObject;
use cotoroid_save::{OriginalSave, SaveImage};

use crate::save_common::{TestModule, content, module_state, print, save};
use crate::scripts_common::{act, d};

const CREATURE: u32 = 40;
const PLACEABLE: u32 = 41;

fn param(ty: u32, value: Value) -> Struct {
    let mut p = Struct::new(1);
    p.push("Type", Value::Dword(ty));
    p.push("Value", value);
    p
}

fn int(v: i32) -> Struct {
    param(1, Value::Int(v))
}

fn float(v: f32) -> Struct {
    param(2, Value::Float(v))
}

fn dword(v: u32) -> Struct {
    param(3, Value::Dword(v))
}

fn action(id: u32, group: u16, params: Vec<Struct>) -> Struct {
    let mut a = Struct::new(0);
    a.push("ActionId", Value::Dword(id));
    a.push("GroupActionId", Value::Word(group));
    a.push(
        "NumParams",
        Value::Word(u16::try_from(params.len()).expect("few")),
    );
    a.push("Paramaters", Value::List(params));
    a
}

/// The first command script `name` stores, as a save holds it.
fn situation(m: &TestModule, name: &str) -> Struct {
    let bytes = m.current(&format!("{name}.ncs")).expect("the script");
    let ncs = Ncs::parse(&bytes).expect("ncs");
    let (at, cells) = ncs
        .instructions
        .iter()
        .find_map(|i| match i.operands {
            Operands::StoreState { bp, sp } => Some((i.offset, (bp + sp) / 4)),
            _ => None,
        })
        .expect("a stored command");
    let code = bytes[13..].to_vec();
    let mut s = Struct::new(2);
    s.push(
        "CodeSize",
        Value::Int(i32::try_from(code.len()).expect("short")),
    );
    s.push("Code", Value::Void(code));
    s.push(
        "InstructionPtr",
        Value::Int(i32::try_from(at + 16 - 13).expect("short")),
    );
    s.push("Name", Value::ExoString(name.to_owned()));
    let mut stack = Struct::new(0);
    if cells > 0 {
        let cells = (0..cells).map(|i| {
            let mut c = Struct::new(i);
            c.push("Type", Value::Char(3));
            c.push("Value", Value::Int(0));
            c
        });
        stack.push("Stack", Value::List(cells.collect()));
    }
    s.push("Stack", Value::Struct(Box::new(stack)));
    s
}

fn command(m: &TestModule, group: u16, name: &str) -> Struct {
    action(
        37,
        group,
        vec![param(5, Value::Struct(Box::new(situation(m, name))))],
    )
}

fn set(s: &mut Struct, label: &str, value: Value) {
    s.fields.retain(|f| f.label != label);
    s.push(label, value);
}

/// A save of `m` whose creature has `queue` and whose module has `events`.
fn start(m: &TestModule, mode: ScriptMode, queue: Vec<Struct>, events: Vec<Struct>) -> SaveLoaded {
    let dir = tempfile::tempdir().expect("tmp");
    let mut state = module_state(m, true);
    for f in &mut state.git.root.fields {
        let Value::List(objects) = &mut f.value else {
            continue;
        };
        let Some(first) = objects.first_mut() else {
            continue;
        };
        match f.label.as_str() {
            "Creature List" => {
                set(first, "ObjectId", Value::Dword(CREATURE));
                set(first, "ActionList", Value::List(queue.clone()));
            }
            "Placeable List" => set(first, "ObjectId", Value::Dword(PLACEABLE)),
            _ => {}
        }
    }
    let ifo = &mut state.ifo.as_mut().expect("ifo").root;
    set(ifo, "Mod_MinPerHour", Value::Byte(2));
    set(ifo, "Mod_PauseDay", Value::Dword(7));
    set(ifo, "Mod_PauseTime", Value::Dword(5_000));
    set(ifo, "EventQueue", Value::List(events));
    let path = state.write_save(&save(), dir.path()).expect("writes");
    let image = SaveImage::read(&OriginalSave::open(&path).expect("opens")).expect("image");
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode,
            ..ScriptConfig::default()
        },
    };
    load_from_save(&m.manager(), &image, 0, &options).expect("starts")
}

/// The ticks at which the script log got `text` within `ticks`.
fn logged(started: SaveLoaded, text: &str, ticks: u64) -> Vec<u64> {
    let (_, world) = run_scheduled_keep(started.loaded.world, &[], ticks).expect("runs");
    let log = &world.scripts().expect("scripts").log;
    log.iter()
        .filter(|(_, t)| t == text)
        .map(|(tick, _)| *tick)
        .collect()
}

/// The queue the creature starts with.
fn queue_of(started: &SaveLoaded) -> Vec<Action> {
    let world = &started.loaded.world;
    let id = world
        .module_view()
        .expect("module")
        .entities
        .iter()
        .find(|d| d.tag.as_deref() == Some("SYN_CREATURE"))
        .expect("the creature")
        .id;
    let objects = &world.scripts().expect("scripts").objects;
    objects[&id]
        .actions
        .iter()
        .map(|q| q.action.clone())
        .collect()
}

fn skipped(started: &SaveLoaded, category: &str) -> u64 {
    let map = &started.report.not_applied;
    map.get(category).copied().unwrap_or(0)
}

/// The module with a script that nothing in it names: only the save's
/// queue does.
fn module() -> TestModule {
    let mut m = content();
    m.script(
        "syn_busy",
        vec![d("ActionDoCommand", vec![act(vec![print("free again")])])],
    );
    m
}

/// Content marks a creature busy, plays a clip and clears the mark with a
/// command behind it: the command has to run, or the creature is idle for good.
#[test]
fn a_saved_animation_plays_and_the_command_behind_it_runs() {
    let m = module();
    let queue = vec![
        action(6, 4, vec![int(10_000), float(1.0), float(1.0), int(0)]),
        command(&m, 5, "syn_busy"),
    ];
    let started = start(&m, ScriptMode::Fallback, queue, vec![]);
    assert_eq!(started.report.queues.objects, 1);
    assert_eq!(started.report.queues.actions, 2);
    assert_eq!(started.report.queues.commands, 1);
    let at = logged(started, "free again", 120);
    assert_eq!(at.len(), 1, "{at:?}");
    assert!(
        (60..=64).contains(&at[0]),
        "after the one-second clip: {at:?}"
    );
}

#[test]
fn a_command_of_another_version_of_its_script_is_counted_and_the_rest_goes_on() {
    let old = module();
    let queue = vec![
        action(30, 1, vec![float(2.0)]),
        command(&old, 2, "syn_busy"),
        action(30, 3, vec![float(3.0)]),
    ];
    let mut m = module();
    m.script(
        "syn_busy",
        vec![d("ActionDoCommand", vec![act(vec![print("another text")])])],
    );
    let started = start(&m, ScriptMode::Fallback, queue, vec![]);
    assert_eq!(
        queue_of(&started),
        [
            Action::Wait { ticks_left: 120 },
            Action::Wait { ticks_left: 180 }
        ]
    );
    assert_eq!(
        skipped(&started, "git.action_list.command_script_changed"),
        1
    );
}

/// A script's one order can be two or three saved entries of one group.
#[test]
fn a_saved_move_to_an_object_and_a_stroll_are_one_action_each() {
    let m = module();
    let move_to = |target: u32, flags: i32, timeout: f32| {
        vec![
            float(2.5),
            float(1.5),
            float(0.0),
            dword(1),
            dword(target),
            int(flags),
            float(2.5),
            int(0),
            float(timeout),
        ]
    };
    let check = vec![dword(PLACEABLE), int(0), float(1.0), float(1.0), int(1)];
    let home = || vec![float(3.5), float(2.5), float(0.0), dword(1)];
    let started = start(
        &m,
        ScriptMode::Fallback,
        vec![
            action(1, 1, move_to(PLACEABLE, 0, 0.0)),
            action(17, 1, check),
            action(1, 2, move_to(0x7F00_0000, 5, 2.0)),
            action(1, 3, move_to(0x7F00_0000, 8, 0.0)),
            action(30, 3, vec![float(3.0)]),
            action(45, 3, home()),
        ],
        vec![],
    );
    let queue = queue_of(&started);
    assert_eq!(queue.len(), 4, "{queue:?}");
    let Action::MoveTo {
        goal: MoveGoal::Object(ScriptObject::Entity(_)),
        range_mm: 1_000,
        walk: true,
        force_ticks_left: None,
        ..
    } = &queue[0]
    else {
        panic!("a walk to the placeable: {:?}", queue[0]);
    };
    let Action::MoveTo {
        goal: MoveGoal::Point(p),
        walk: false,
        force_ticks_left: Some(120),
        ..
    } = &queue[1]
    else {
        panic!("a forced run to the point: {:?}", queue[1]);
    };
    assert_eq!((p.x_mm, p.y_mm), (2_500, 1_500));
    assert!(matches!(&queue[2], Action::MoveTo { walk: true, .. }));
    let Action::RandomWalk(walk) = &queue[3] else {
        panic!("a stroll: {:?}", queue[3]);
    };
    assert_eq!(walk.home.map(|h| (h.x_mm, h.y_mm)), Some((3_500, 2_500)));
    assert_eq!(walk.pause_left, 180);
}

/// `DelayCommand` work of the save is due as long after the start as it was
/// after the save, over the end of a day too.
#[test]
fn a_saved_delayed_command_runs_when_it_is_due() {
    let m = module();
    let day_ms = 24 * 2 * 60_000;
    for (day, time) in [(7, 6_500), (6, day_ms + 6_500)] {
        let mut e = Struct::new(0xABCD);
        e.push("EventId", Value::Dword(1));
        e.push("CallerId", Value::Dword(CREATURE));
        e.push("ObjectId", Value::Dword(CREATURE));
        e.push("Day", Value::Dword(day));
        e.push("Time", Value::Dword(time));
        e.push(
            "EventData",
            Value::Struct(Box::new(situation(&m, "syn_busy"))),
        );
        let started = start(&m, ScriptMode::Fallback, vec![], vec![e]);
        assert_eq!(started.report.queues.delayed, 1);
        let at = logged(started, "free again", 200);
        assert_eq!(at.len(), 1, "{at:?}");
        assert!((90..=92).contains(&at[0]), "1.5 s after the start: {at:?}");
    }
}

#[test]
fn malformed_and_unknown_entries_are_counted_and_never_panic() {
    let m = module();
    let mut torn = situation(&m, "syn_busy");
    set(&mut torn, "InstructionPtr", Value::Int(3));
    let mut short = situation(&m, "syn_busy");
    set(&mut short, "Code", Value::Void(vec![0x2C, 0x10]));
    let mut deep = situation(&m, "syn_busy");
    set(&mut deep, "InstructionPtr", Value::Int(i32::MAX));
    let broken = |s: Struct| action(37, 0, vec![param(5, Value::Struct(Box::new(s)))]);
    let queue = vec![
        action(37, 0, vec![]),
        broken(torn),
        broken(short),
        broken(deep),
        broken(Struct::new(0)),
        action(1, 0, vec![float(f32::NAN), float(1.0), float(1.0)]),
        action(6, 0, vec![]),
        action(6, 0, vec![int(i32::MAX), float(f32::INFINITY)]),
        action(30, 0, vec![int(3)]),
        action(63, 0, vec![int(0)]),
        Struct::new(0),
    ];
    let started = start(
        &m,
        ScriptMode::Fallback,
        queue.clone(),
        vec![Struct::new(0)],
    );
    assert!(queue_of(&started).is_empty(), "{:?}", queue_of(&started));
    assert_eq!(skipped(&started, "git.action_list.command_unreadable"), 5);
    assert_eq!(skipped(&started, "git.action_list.kind_63"), 1);
    // With scripts off there is no queue to put anything on.
    let off = start(&m, ScriptMode::Off, queue, vec![]);
    assert_eq!(skipped(&off, "git.action_list.scripts_off"), 11);
}
