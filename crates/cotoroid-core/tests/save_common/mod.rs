// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the save-start tests (ADR-0021): a synthetic save whose
//! `LASTMODULE` is the synthetic module, with a saved GIT made from the
//! content GIT the way the game saves one (every object inline, no template
//! reference), plus the overlays the tests check. Nothing here comes from
//! game content.

#![allow(dead_code, unreachable_pub)]

use std::path::{Path, PathBuf};

use cotoroid_core::synthetic::{SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_formats::gff::{FileType, Gff, Struct, Value};
use cotoroid_save::globals::{GlobalVars, Location};
use cotoroid_save::party::JournalEntry;
use cotoroid_save::synthetic::SyntheticSave;
use cotoroid_save::synthetic_state::{SyntheticModuleState, module_ifo, player_struct};

pub(crate) use crate::scripts_common;

pub use scripts_common::{E, St, TestModule, call, print, s, tag};

/// The class row and level of the saved player.
pub const SAVED_CLASS: (i32, i16) = (4, 2);
/// The saved player's position (metres; on room 0's walkable grid).
pub const SAVED_PLAYER_AT: [f32; 3] = [1.5, 0.5, 0.0];
/// The saved creature's position (metres).
pub const SAVED_CREATURE_AT: [f32; 3] = [9.5, 2.5, 0.875];
/// The tag of the object that only the save has.
pub const SAVE_ONLY_TAG: &str = "SYN_WP_SAVE";

/// The synthetic module with an `OnModLoad` script that prints a line for
/// each overlay it can see through the routines.
pub fn content() -> TestModule {
    let mut m = TestModule::new();
    let eq = |a: E, b: i32| E::EqI(Box::new(a), Box::new(E::I(b)));
    m.script(
        "syn_load",
        vec![
            St::If(
                eq(call("GetGlobalNumber", vec![s("syn_num")]), 7),
                vec![print("global number 7")],
                vec![],
            ),
            St::If(
                call("GetGlobalBoolean", vec![s("syn_flag")]),
                vec![print("global boolean set")],
                vec![],
            ),
            St::If(
                eq(call("GetJournalEntry", vec![s("syn_quest")]), 3),
                vec![print("journal state 3")],
                vec![],
            ),
            St::If(
                eq(
                    call(
                        "GetLevelByClass",
                        vec![E::I(SAVED_CLASS.0), call("GetFirstPC", vec![])],
                    ),
                    i32::from(SAVED_CLASS.1),
                ),
                vec![print("class level 2")],
                vec![],
            ),
            St::If(
                call("GetIsOpen", vec![tag("SYN_DOOR")]),
                vec![print("door open")],
                vec![],
            ),
        ],
    );
    m.on_module_load("syn_load");
    m
}

/// A template's root fields (from the content), for inlining.
fn template_fields(m: &TestModule, file: &str) -> Vec<(String, Value)> {
    m.current(file)
        .and_then(|b| Gff::parse(&b).ok())
        .map(|g| {
            g.root
                .fields
                .into_iter()
                .map(|f| (f.label, f.value))
                .collect()
        })
        .unwrap_or_default()
}

/// Inlines the template into the instance and drops the template field, as
/// the game's saved GIT objects are.
fn inline(m: &TestModule, instance: &Struct, file: Option<&str>) -> Struct {
    let mut out = Struct::new(instance.id);
    for f in &instance.fields {
        if f.label != "TemplateResRef" && f.label != "ResRef" {
            out.fields.push(f.clone());
        }
    }
    if let Some(file) = file {
        for (label, value) in template_fields(m, file) {
            if label != "TemplateResRef" && label != "ResRef" && out.get(&label).is_none() {
                out.push(label, value);
            }
        }
    }
    out
}

fn set(s: &mut Struct, label: &str, value: Value) {
    match s.fields.iter_mut().find(|f| f.label == label) {
        Some(f) => f.value = value,
        None => s.push(label, value),
    }
}

/// The saved GIT: the content GIT with every object inlined, the creature
/// moved and marked as having run its creation script (when `spawn_fired`),
/// the door open, the second placeable gone and one waypoint added.
pub fn saved_git(m: &TestModule, spawn_fired: bool) -> Gff {
    let content = Gff::parse(&m.current(&format!("{SYNTHETIC_AREA}.git")).expect("git"))
        .expect("content git parses");
    let mut git = Gff::new(FileType(*b"GIT "));
    let template_of = |s: &Struct, ext: &str| {
        s.get_resref("TemplateResRef")
            .or_else(|| s.get_resref("ResRef"))
            .map(|r| format!("{}.{ext}", r.as_str()))
    };
    for f in &content.root.fields {
        let Value::List(items) = &f.value else {
            git.root.fields.push(f.clone());
            continue;
        };
        let ext = match f.label.as_str() {
            "Creature List" => "utc",
            "Door List" => "utd",
            "Placeable List" => "utp",
            "WaypointList" => "utw",
            "TriggerList" => "utt",
            "SoundList" => "uts",
            "Encounter List" => "ute",
            "StoreList" => "utm",
            _ => "",
        };
        let mut out = Vec::new();
        for item in items {
            let file = if ext.is_empty() {
                None
            } else {
                template_of(item, ext)
            };
            if file.as_deref() == Some("syn_p2.utp") {
                continue; // destroyed before the save
            }
            let mut s = inline(m, item, file.as_deref());
            match f.label.as_str() {
                "Creature List" => {
                    set(&mut s, "XPosition", Value::Float(SAVED_CREATURE_AT[0]));
                    set(&mut s, "YPosition", Value::Float(SAVED_CREATURE_AT[1]));
                    set(&mut s, "ZPosition", Value::Float(SAVED_CREATURE_AT[2]));
                    set(&mut s, "CurrentHitPoints", Value::Short(3));
                    set(&mut s, "MaxHitPoints", Value::Short(8));
                    set(
                        &mut s,
                        "CreatnScrptFird",
                        Value::Byte(u8::from(spawn_fired)),
                    );
                }
                "Door List" => set(&mut s, "OpenState", Value::Byte(1)),
                _ => {}
            }
            out.push(s);
        }
        if f.label == "WaypointList" {
            let mut w = Struct::new(5);
            w.push("Tag", Value::ExoString(SAVE_ONLY_TAG.into()));
            w.push("XPosition", Value::Float(2.5));
            w.push("YPosition", Value::Float(1.5));
            w.push("ZPosition", Value::Float(0.0));
            w.push("XOrientation", Value::Float(0.0));
            w.push("YOrientation", Value::Float(1.0));
            out.push(w);
        }
        git.root.push(f.label.clone(), Value::List(out));
    }
    git
}

/// An `SWVarTable` with boolean `index` set and number 0 = `number`.
pub fn sw_var_table(index: u32, number: u8) -> Value {
    let mut t = Struct::new(0);
    let mut word = Struct::new(0);
    word.push("Variable", Value::Dword(1u32 << (index % 32)));
    t.push("BitArray", Value::List(vec![word]));
    let mut byte = Struct::new(0);
    byte.push("Variable", Value::Byte(number));
    t.push("ByteArray", Value::List(vec![byte]));
    Value::Struct(Box::new(t))
}

/// The saved module state of the synthetic module.
pub fn module_state(m: &TestModule, spawn_fired: bool) -> SyntheticModuleState {
    let mut player = player_struct(&[SAVED_CLASS], SAVED_PLAYER_AT, [1.0, 0.0]);
    player.push("Experience", Value::Dword(1234));
    player.push("SWVarTable", sw_var_table(2, 0));
    let mut ifo = module_ifo(SYNTHETIC_AREA, vec![player]);
    ifo.root.push("SWVarTable", sw_var_table(3, 5));
    let mut git = saved_git(m, spawn_fired);
    git.root.push("SWVarTable", sw_var_table(4, 0));
    SyntheticModuleState {
        area: SYNTHETIC_AREA.to_owned(),
        ifo: Some(ifo),
        are: Gff::new(FileType(*b"ARE ")),
        git,
    }
}

/// The synthetic save: globals the catalogue declares (and one it does not),
/// a journal entry, gold and a party.
pub fn save() -> SyntheticSave {
    let mut save = SyntheticSave::new(SYNTHETIC_MODULE);
    let mut g = GlobalVars::new();
    g.push_boolean("SYN_FLAG", true);
    g.push_boolean("syn_undeclared", true);
    g.push_number("syn_num", 7);
    g.push_string("syn_text", "saved");
    g.push_location(
        "syn_loc",
        Location {
            position: [1.0, 2.0, 0.0],
            orientation: [0.0, 1.0, 0.0],
        },
    );
    save.globals = g;
    save.party.journal = vec![JournalEntry {
        plot_id: "SYN_Quest".into(),
        state: 3,
        date: 0,
        time: 0,
    }];
    save.party.gold = 250;
    save
}

/// Writes the default synthetic save below `parent`.
pub fn write(parent: &Path, m: &TestModule, spawn_fired: bool) -> PathBuf {
    module_state(m, spawn_fired)
        .write_save(&save(), parent)
        .expect("writes the save")
}
