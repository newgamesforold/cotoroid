// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the faction and perception tests (ADR-0024): the
//! synthetic module with a synthetic `repute.2da`, `ranges.2da` and
//! `surfacemat.2da` (with the `lineofsight` column), a vertical wall in
//! room 0, a closed-door walkmesh, creatures added to the GIT, and script
//! probes. Nothing here comes from game content.

#![allow(dead_code, unreachable_pub)]

use cotoroid_core::script::ScriptMode;
use cotoroid_core::synthetic::{self, SYNTHETIC_AREA, WALKABLE_MATERIAL, WALL_MATERIAL};
use cotoroid_core::{LoadedModule, World};
use cotoroid_formats::gff::{Gff, ResRef, Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{CoreEvent, EntityId, ScriptHook, ScriptObject};

use crate::scripts_common::{E, TestModule, act, call, d, h, s};

/// The player.
pub const PLAYER: EntityId = EntityId::new(h::PLAYER, 0);
/// The synthetic module's own creature (`SYN_CREATURE`).
pub const SYN_CREATURE: EntityId = EntityId::new(h::CREATURE, 0);

/// The transparent material of the synthetic `surfacemat.2da`.
pub const TRANSPARENT_MATERIAL: u32 = 8;

/// A table from rows of text.
pub fn twoda(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
    for row in rows {
        t.push_row(
            row.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().expect("2da")
}

/// `repute.2da`: factions 0 (player), 1 (hostile to the player), 2
/// (friendly), 3 (neutral). Faction 3 feels hostile to faction 2; faction 2
/// feels neutral to faction 3 (the matrix is directed).
pub fn repute() -> Vec<u8> {
    twoda(
        &["label", "a", "b", "c"],
        &[
            &["Player", "0", "100", "50"],
            &["A", "100", "0", "50"],
            &["B", "0", "100", "50"],
            &["C", "50", "0", "100"],
        ],
    )
}

/// `ranges.2da`: row 0 short (10 m sight, 5 m hearing), row 1 the default
/// (20, 20), row 2 the player (30, 15), row 3 long (100, 100).
pub fn ranges() -> Vec<u8> {
    twoda(
        &["label", "primaryrange", "secondaryrange"],
        &[
            &["short", "10", "5"],
            &["percepRngDefault", "20", "20"],
            &["percepRngPlayer", "30", "15"],
            &["long", "100", "100"],
        ],
    )
}

/// `surfacemat.2da` with `walk` and `lineofsight`: the walkable material
/// and the wall block sight; the transparent material does not.
pub fn surfacemat() -> Vec<u8> {
    let rows: Vec<Vec<String>> = (0..31_u32)
        .map(|id| {
            let walk = id == WALKABLE_MATERIAL || id == 3;
            let los = id == WALKABLE_MATERIAL || id == WALL_MATERIAL || id == 3;
            vec![
                "m".to_owned(),
                u8::from(walk).to_string(),
                u8::from(los).to_string(),
            ]
        })
        .collect();
    let refs: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect();
    let refs: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
    twoda(&["label", "walk", "lineofsight"], &refs)
}

/// Room 0's walkmesh with a vertical wall of `WALL_MATERIAL` faces on the
/// plane `x = 3.5 m`, from `y = 0` to `y = 3 m` and `z = 0` to `3 m`: the
/// gap at `y > 3 m` stays open.
pub fn room0_with_wall() -> Vec<u8> {
    room0_with_wall_of(WALL_MATERIAL)
}

/// [`room0_with_wall`] with another surface material on the wall faces.
pub fn room0_with_wall_of(material: u32) -> Vec<u8> {
    let mut wok = synthetic::room_walkmeshes()[0].clone();
    let base = u32::try_from(wok.vertices.len()).expect("small");
    wok.vertices.push([3.5, 0.0, 0.0]);
    wok.vertices.push([3.5, 3.0, 0.0]);
    wok.vertices.push([3.5, 3.0, 3.0]);
    wok.vertices.push([3.5, 0.0, 3.0]);
    wok.push_face([base, base + 1, base + 2], material);
    wok.push_face([base, base + 2, base + 3], material);
    wok.to_bytes().expect("wok")
}

/// The closed walkmesh of the synthetic door model: a vertical quad two
/// metres wide on the door's local plane `y = 0`, three metres high.
pub fn door_dwk(material: u32) -> Vec<u8> {
    let mut dwk = Walkmesh::new(WalkmeshKind::Object);
    dwk.vertices.push([-1.0, 0.0, 0.0]);
    dwk.vertices.push([1.0, 0.0, 0.0]);
    dwk.vertices.push([1.0, 0.0, 3.0]);
    dwk.vertices.push([-1.0, 0.0, 3.0]);
    dwk.push_face([0, 1, 2], material);
    dwk.push_face([0, 2, 3], material);
    dwk.to_bytes().expect("dwk")
}

/// The synthetic module with the tables, the wall and the door walkmesh.
/// The module creature (`SYN_CREATURE`, at `(8.5, 2.5)`) is faction 3 with
/// the short range row; the player enters at `(0.5, 0.5)`.
pub fn module() -> TestModule {
    let mut m = TestModule::new();
    m.file("repute.2da", repute());
    m.file("ranges.2da", ranges());
    m.file("surfacemat.2da", surfacemat());
    m.file("syn_r0.wok", room0_with_wall());
    m.file("syn_md0.dwk", door_dwk(WALL_MATERIAL));
    m.set("syn_c.utc", "FactionID", Value::Word(3));
    m.set("syn_c.utc", "PerceptionRange", Value::Byte(0));
    m
}

/// Adds a creature template `name` (a copy of the synthetic one) and a GIT
/// entry for it at `(x, y, z)` metres. Creatures are appended to the GIT's
/// creature list, so they take handles after `SYN_CREATURE`, in call
/// order.
pub fn add_creature(
    m: &mut TestModule,
    name: &str,
    tag: &str,
    at: (f32, f32, f32),
    faction: u16,
    range_row: Option<u8>,
) {
    let file = format!("{name}.utc");
    let template = m.current("syn_c.utc").expect("template");
    m.file(&file, template);
    m.set(&file, "TemplateResRef", Value::ResRef(ResRef::new(name)));
    m.set(&file, "Tag", Value::ExoString(tag.to_owned()));
    m.set(&file, "FactionID", Value::Word(faction));
    match range_row {
        Some(r) => m.set(&file, "PerceptionRange", Value::Byte(r)),
        None => m.set(&file, "PerceptionRange", Value::Byte(1)),
    };
    let git_name = format!("{SYNTHETIC_AREA}.git");
    let mut git = Gff::parse(&m.current(&git_name).expect("git")).expect("gff");
    let mut entry = Struct::new(0);
    entry.push("TemplateResRef", Value::ResRef(ResRef::new(name)));
    entry.push("XOrientation", Value::Float(1.0));
    entry.push("YOrientation", Value::Float(0.0));
    entry.push("XPosition", Value::Float(at.0));
    entry.push("YPosition", Value::Float(at.1));
    entry.push("ZPosition", Value::Float(at.2));
    let list = git
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Creature List")
        .expect("creature list");
    if let Value::List(items) = &mut list.value {
        items.push(entry);
    }
    m.file(&git_name, git.to_bytes().expect("git bytes"));
}

/// Sets a root field of a creature template.
pub fn set_creature(m: &mut TestModule, name: &str, label: &str, value: Value) {
    m.set(&format!("{name}.utc"), label, value);
}

/// Loads with scripts strict (an unimplemented routine aborts the run).
pub fn load(m: &TestModule) -> LoadedModule {
    m.load(ScriptMode::Strict)
}

/// Steps `n` ticks without commands, returning every event.
pub fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(world.step(&[]).0);
    }
    out
}

/// The entity with this tag (case-insensitive), the first if several.
pub fn by_tag(world: &World, tag: &str) -> EntityId {
    world
        .scripts()
        .and_then(|s| s.tags.get(&tag.to_ascii_lowercase()))
        .and_then(|v| v.first().copied())
        .unwrap_or_else(|| panic!("no entity tagged {tag}"))
}

/// `GetObjectByTag(tag)`.
pub fn obj(tag: &str) -> E {
    call("GetObjectByTag", vec![s(tag)])
}

/// `GetFirstPC()`.
pub fn pc() -> E {
    call("GetFirstPC", vec![])
}

/// Runs a module-load script that stores `exprs` (at most 8) in the
/// module's local numbers 0.. and returns the world after three ticks and
/// the numbers.
pub fn probe(m: &mut TestModule, exprs: Vec<E>) -> (LoadedModule, Vec<i8>) {
    let body = exprs
        .iter()
        .enumerate()
        .map(|(i, e)| {
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(i32::try_from(i).expect("small")),
                    e.clone(),
                ],
            )
        })
        .collect();
    m.script("t_probe", body);
    m.on_module_load("t_probe");
    let mut loaded = load(m);
    run(&mut loaded.world, 3);
    let st = loaded.world.scripts().expect("scripts on");
    let numbers = (0..exprs.len())
        .map(|i| {
            st.module
                .locals
                .numbers
                .get(&u8::try_from(i).expect("small"))
                .copied()
                .unwrap_or(0)
        })
        .collect();
    (loaded, numbers)
}

/// Runs a script on the module load that marks the object each expression
/// returns: call `k` (1-based, at most 7) sets local number `k` of the
/// object it names to 1. With `after_seconds`, the calls run in a delayed
/// block after that many seconds (so perception passes have happened) and
/// the world is stepped `ticks` ticks.
pub fn mark(
    m: &mut TestModule,
    calls: Vec<E>,
    after_seconds: Option<f32>,
    ticks: u64,
) -> LoadedModule {
    let marks: Vec<_> = calls
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            d(
                "SetLocalNumber",
                vec![c, E::I(i32::try_from(i + 1).expect("small")), E::I(1)],
            )
        })
        .collect();
    let body = match after_seconds {
        Some(sec) => vec![d("DelayCommand", vec![E::F(sec), act(marks)])],
        None => marks,
    };
    m.script("t_mark", body);
    m.on_module_load("t_mark");
    let mut loaded = load(m);
    run(&mut loaded.world, ticks);
    loaded
}

/// The calls (1-based) that returned this object.
pub fn marks_of(world: &World, id: EntityId) -> Vec<u8> {
    world
        .scripts()
        .and_then(|s| s.objects.get(&id))
        .map(|o| {
            o.locals
                .numbers
                .iter()
                .filter(|(k, v)| **k > 0 && **v == 1)
                .map(|(k, _)| *k)
                .collect()
        })
        .unwrap_or_default()
}

/// Sticky local booleans of the `OnPerception` test hook (see
/// [`notice_script`]).
pub mod flags {
    /// `GetLastPerceptionSeen` was TRUE in some run.
    pub const SEEN: usize = 0;
    /// `GetLastPerceptionHeard`.
    pub const HEARD: usize = 1;
    /// `GetLastPerceptionVanished`.
    pub const VANISHED: usize = 2;
    /// `GetLastPerceptionInaudible`.
    pub const INAUDIBLE: usize = 3;
    /// `GetLastPerceived` was the player in some run.
    pub const PERCEIVED_PC: usize = 4;
    /// Two kinds were TRUE in one run (should never happen).
    pub const EXCLUSIVITY_BROKEN: usize = 5;
    /// The hook ran at all.
    pub const RAN: usize = 6;
    /// `GetLastPerceived` was a valid object in some run.
    pub const PERCEIVED_VALID: usize = 7;
}

/// An `OnPerception` script `name` for creature template files in
/// `templates`: it sets the sticky booleans of [`flags`] on `OBJECT_SELF`.
pub fn notice_script(m: &mut TestModule, name: &str, templates: &[&str]) {
    let me = E::SelfObj;
    let set = |i: usize| {
        d(
            "SetLocalBoolean",
            vec![me.clone(), E::I(i32::try_from(i).expect("small")), E::I(1)],
        )
    };
    let kinds = [
        ("GetLastPerceptionSeen", flags::SEEN),
        ("GetLastPerceptionHeard", flags::HEARD),
        ("GetLastPerceptionVanished", flags::VANISHED),
        ("GetLastPerceptionInaudible", flags::INAUDIBLE),
    ];
    let mut body = vec![set(flags::RAN)];
    for (routine, flag) in kinds {
        body.push(crate::scripts_common::St::If(
            call(routine, vec![]),
            vec![set(flag)],
            vec![],
        ));
    }
    body.push(crate::scripts_common::St::If(
        call("GetIsPC", vec![call("GetLastPerceived", vec![])]),
        vec![set(flags::PERCEIVED_PC)],
        vec![],
    ));
    body.push(crate::scripts_common::St::If(
        call("GetIsObjectValid", vec![call("GetLastPerceived", vec![])]),
        vec![set(flags::PERCEIVED_VALID)],
        vec![],
    ));
    // Seen and heard both TRUE in one run would break the exclusivity.
    body.push(crate::scripts_common::St::If(
        call("GetLastPerceptionSeen", vec![]),
        vec![crate::scripts_common::St::If(
            call("GetLastPerceptionHeard", vec![]),
            vec![set(flags::EXCLUSIVITY_BROKEN)],
            vec![],
        )],
        vec![],
    ));
    m.script(name, body);
    for t in templates {
        m.hook(t, "ScriptOnNotice", name);
    }
}

/// A local boolean of an entity.
pub fn local_flag(world: &World, id: EntityId, index: usize) -> bool {
    world
        .scripts()
        .and_then(|s| s.objects.get(&id))
        .is_some_and(|o| o.locals.booleans >> index & 1 == 1)
}

/// The perception trace as `(tick, observer, other, kind name)`.
pub fn trace(world: &World) -> Vec<(u64, EntityId, EntityId, &'static str)> {
    world
        .perception_stats()
        .trace
        .iter()
        .map(|(t, o, x, k)| (*t, *o, *x, k.name()))
        .collect()
}

/// The `OnPerception` runs in `events` as `(tick, caller)`.
pub fn notice_runs(events: &[CoreEvent]) -> Vec<(u64, EntityId)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan {
                tick,
                caller: ScriptObject::Entity(id),
                source: cotoroid_protocol::ScriptSource::Hook(ScriptHook::Perception),
                ..
            } => Some((tick.0, *id)),
            _ => None,
        })
        .collect()
}

/// (ADR-0056 decision 16, always on) Puts the hostile creatures of the
/// synthetic cast (`SYN_H`, `SYN_H2`, `SYN_G`; faction 1) in a fight with the
/// party: in combat, their last target the leader. A companion starts no
/// fight with a creature the party is not fighting, so tests of what a
/// companion does to a hostile it sees need the hostile to be fighting.
pub fn engage_hostiles(world: &mut World) {
    engage_tags(world, &["syn_h", "syn_h2", "syn_g"]);
}

/// [`engage_hostiles`] for the creatures with these (lowercase) tags.
pub fn engage_tags(world: &mut World, tags: &[&str]) {
    let Some(leader) = world.control().leader() else {
        return;
    };
    for tag in tags {
        let ids = world
            .scripts()
            .and_then(|s| s.tags.get(*tag))
            .cloned()
            .unwrap_or_default();
        for id in ids {
            world.force_in_combat(id);
            world.set_combatant_last_target_for_test(id, leader);
        }
    }
}
