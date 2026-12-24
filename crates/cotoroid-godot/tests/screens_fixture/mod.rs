// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

//! The synthetic module of the player-screen tests: the synthetic
//! rules tables of `cotoroid-rules`, a creature with a class that joins the party,
//! a journal of two quests, and a module-load script that gives the player and
//! the creature experience. Shared by `player_screen_adapters.rs` (the adapters,
//! no Godot) and `godot_smoke.rs` (the screens in a headless Godot). Hand-built;
//! no game content. The including test crate must declare
//! `scripts_common` (`cotoroid-core/tests/scripts_common/mod.rs`) at its root.

use cotoroid_core::{AbilityScores, PlayerSpec};
use cotoroid_formats::gff::{LocString, LocSubstring, Struct, Value};
use cotoroid_formats::jrl::{Jrl, JrlCategory, JrlEntry};

use crate::scripts_common::{E, TestModule, call, d, s, tag};

/// The tag of the synthetic creature that joins the party.
pub const MEMBER_TAG: &str = "SYN_CREATURE";

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn class_entry(class: i32, level: i16) -> Struct {
    let mut s = Struct::new(0xFFFF_FFFF);
    s.push("Class", Value::Int(class));
    s.push("ClassLevel", Value::Short(level));
    s
}

/// The synthetic rules tables as module files.
pub fn rules_tables(m: &mut TestModule) {
    let mut source = cotoroid_rules::testing::synthetic_source();
    for name in [
        "classes",
        "exptable",
        "xptable",
        "feat",
        "skills",
        "baseitems",
        "racialtypes",
        "creaturesize",
        "featgain",
        "classpowergain",
        "acbonus",
        "spells",
        "t_atk_a",
        "t_atk_b",
        "t_st_a",
        "t_st_b",
        "t_st_c",
    ] {
        let table = source.remove(name).expect("synthetic table");
        m.file(&format!("{name}.2da"), table.to_binary().expect("2da"));
    }
}

fn loc(strref: Option<u32>, text: &str) -> Option<LocString> {
    Some(LocString {
        strref,
        substrings: vec![LocSubstring {
            id: 0,
            text: text.to_owned(),
        }],
    })
}

fn entry(id: u32, end: bool, text: &str) -> JrlEntry {
    JrlEntry {
        id: Some(id),
        end: Some(u16::from(end)),
        text: loc(None, text),
        ..JrlEntry::default()
    }
}

/// A journal of two quests: the first has an open entry and an ending one.
pub fn jrl_bytes() -> Vec<u8> {
    let jrl = Jrl {
        categories: vec![
            JrlCategory {
                tag: Some("Syn_Quest_A".into()),
                name: loc(None, "Quest A"),
                priority: Some(2),
                entries: vec![
                    entry(10, false, "embedded ten"),
                    entry(20, true, "embedded twenty"),
                ],
                ..JrlCategory::default()
            },
            JrlCategory {
                tag: Some("syn_quest_b".into()),
                name: loc(None, "Quest B"),
                priority: Some(0),
                entries: vec![entry(1, true, "embedded one")],
                ..JrlCategory::default()
            },
        ],
        ..Jrl::default()
    };
    jrl.to_gff().to_bytes().expect("gff bytes")
}

/// The synthetic module with the rules tables, a creature with a Beta level
/// (class row 1), a journal, and a module-load script that puts the creature in
/// the party, opens both quests and gives the player and the creature `xp`
/// experience (none when 0). With 1000 experience both have level 2 pending.
pub fn module(xp: i32) -> TestModule {
    let mut m = TestModule::new();
    rules_tables(&mut m);
    m.set(
        "syn_c.utc",
        "ClassList",
        Value::List(vec![class_entry(1, 1)]),
    );
    m.file("global.jrl", jrl_bytes());
    let mut body = vec![
        d("AddPartyMember", vec![E::I(2), tag(MEMBER_TAG)]),
        d(
            "AddJournalQuestEntry",
            vec![s("Syn_Quest_A"), E::I(10), E::I(0)],
        ),
        d(
            "AddJournalQuestEntry",
            vec![s("syn_quest_b"), E::I(1), E::I(0)],
        ),
    ];
    if xp > 0 {
        body.push(d("GiveXPToCreature", vec![pc(), E::I(xp)]));
        body.push(d("GiveXPToCreature", vec![tag(MEMBER_TAG), E::I(xp)]));
    }
    m.script("syn_load", body);
    m.on_module_load("syn_load");
    m
}

/// The player: one Beta level, fixed abilities.
pub fn spec() -> PlayerSpec {
    PlayerSpec {
        classes: vec!["beta:1".parse().expect("class")],
        abilities: Some(AbilityScores::from_array([10, 10, 12, 14, 10, 10])),
        ..PlayerSpec::default()
    }
}
