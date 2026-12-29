// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The save schema pin (ADR-0068, ADR-0055): a rich synthetic world of each
//! game, saved at schema version `SAVE_SCHEMA_VERSION`, is committed as a
//! fixture; the names of every field and variant such a save writes are
//! committed as a list; each fixture's hash is committed. A change to what a
//! save holds fails one of them until the schema is bumped, a step is
//! registered and new fixtures are written. Nothing here comes from game
//! content.

use crate::combat_common;
use crate::dialogue_common;
use crate::items_common::{tag_of, uti};
use crate::save_common;
use crate::scripts_common::{E, TestModule, act, call, d, s, tag};
use crate::transition_common::{self, MOD_B};
use crate::upgrades_common::{self, BLADE, CRYSTAL_A, accepted, give_host, give_upgrade, install};

use std::path::{Path, PathBuf};

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::world_save::{
    MIGRATION_FLOOR, Migrations, RestoreContext, RestoreMode, RunOrigin, SAVE_SCHEMA_VERSION,
    SaveInfo, restore_world_migrating, save_world,
};
use cotoroid_core::{LoadOptions, World, load_from_save};
use cotoroid_formats::gff::{ResRef, Struct, Value};
use cotoroid_protocol::PROTOCOL_VERSION;
use cotoroid_resources::GameId;
use cotoroid_save::native::{CsbValue, NativeSave, csb};
use cotoroid_save::synthetic::SyntheticSave;
use cotoroid_save::{OriginalSave, SaveImage};

const PROFILE: &str = "synthetic";

fn game_name(game: GameId) -> &'static str {
    match game {
        GameId::K2 => "k2",
        _ => "k1",
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/saves")
}

fn creature_struct(tag: &str) -> Struct {
    let mut s = Struct::new(0);
    s.push("Tag", Value::ExoString(tag.to_owned()));
    s.push("HitPoints", Value::Short(9));
    s.push("CurrentHitPoints", Value::Short(7));
    s.push("MaxHitPoints", Value::Short(9));
    s.push("XPosition", Value::Float(2.0));
    s.push("YPosition", Value::Float(1.5));
    s.push("ZPosition", Value::Float(0.0));
    s.push("XOrientation", Value::Float(0.0));
    s.push("YOrientation", Value::Float(1.0));
    s
}

fn stock_entry(res: &str, infinite: u8) -> Struct {
    let mut e = Struct::new(0);
    e.push("InventoryRes", Value::ResRef(ResRef::new(res)));
    e.push("Infinite", Value::Byte(infinite));
    e
}

/// The content of module A: rules and item tables, a store, a conversation
/// and a load script that runs a timed effect, a delayed command and gold.
fn module_a() -> TestModule {
    let mut m = upgrades_common::content();
    m.file(
        "syn_blade.uti",
        uti(
            "syn_blade",
            vec![
                ("BaseItem", Value::Int(BLADE)),
                ("Tag", tag_of("syn_blade")),
                ("Cost", Value::Dword(40)),
            ],
        ),
    );
    m.set(
        "syn_m.utm",
        "ItemList",
        Value::List(vec![stock_entry("syn_blade", 0)]),
    );
    m.set("syn_m.utm", "MarkUp", Value::Int(150));
    m.set("syn_m.utm", "MarkDown", Value::Int(40));
    m.set("syn_m.utm", "BuySellFlag", Value::Byte(3));
    m.file(
        &format!("{}.dlg", dialogue_common::DLG),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    let pc = || call("GetFirstPC", vec![]);
    m.script(
        "syn_rich_a",
        vec![
            d("GiveGoldToCreature", vec![pc(), E::I(500)]),
            d("CreateItemOnObject", vec![s("syn_blade"), pc(), E::I(1)]),
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(1),
                    call("EffectAttackDecrease", vec![E::I(1), E::I(0)]),
                    pc(),
                    E::F(600.0),
                ],
            ),
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(1),
                    call("EffectAttackDecrease", vec![E::I(2), E::I(0)]),
                    tag("SYN_CREATURE"),
                    E::F(900.0),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(300.0),
                    act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(9)])]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_rich_a");
    m
}

/// Module B: A's files, its own tag, and a load script that starts the
/// conversation and another delayed command.
fn module_b(a: &TestModule) -> TestModule {
    let mut b = transition_common::module_b();
    for (name, bytes) in a.files() {
        if name != "module.ifo" {
            b.file(&name, bytes);
        }
    }
    let mut body = dialogue_common::start_from_creature(dialogue_common::DLG);
    body.push(d(
        "DelayCommand",
        vec![
            E::F(240.0),
            act(vec![d("SetGlobalBoolean", vec![s("syn_flag"), E::I(1)])]),
        ],
    ));
    b.script("syn_rich_b", body);
    b.on_module_load("syn_rich_b");
    b
}

fn synthetic_save(game: GameId) -> SyntheticSave {
    let mut sv = save_common::save();
    if game == GameId::K2 {
        let k2 = SyntheticSave::new_k2(cotoroid_core::synthetic::SYNTHETIC_MODULE);
        sv.party = save_common_k2_party(sv.party, k2.party);
        sv.info = k2.info;
    }
    sv.avail_creatures
        .insert(1, creature_struct("PA_RICH_MEMBER"));
    sv
}

fn save_common_k2_party(
    mut base: cotoroid_save::party::PartyTable,
    k2: cotoroid_save::party::PartyTable,
) -> cotoroid_save::party::PartyTable {
    base.available_npcs = k2.available_npcs;
    base.player_name = k2.player_name;
    base.components = Some(120);
    base.chemicals = Some(45);
    base.swoop = [Some(0), Some(3), Some(9)];
    base.declared_puppets = k2.declared_puppets;
    base.available_puppets = k2.available_puppets;
    base.influence = (0..12)
        .map(|i| match i {
            1 => 50,
            3 => 100,
            5 => 20,
            _ => -1,
        })
        .collect();
    base.disable_map = Some(0);
    base.disable_regen = Some(0);
    base.forfeit_violations = Some(0);
    base.forfeit_conditions = Some(0);
    base
}

fn options() -> LoadOptions {
    LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Strict,
            ..ScriptConfig::default()
        },
    }
}

/// A rich world of `game` after a module change: returns the world and the
/// content its restore needs.
fn rich(game: GameId) -> (World, TestModule) {
    let a = module_a();
    let b = module_b(&a);
    let mut manager = a.manager();
    manager.set_game_for_test(game);
    let dir = tempfile::tempdir().unwrap();
    let folder = save_common::module_state(&a, true)
        .write_save(&synthetic_save(game), dir.path())
        .unwrap();
    let image = SaveImage::read(&OriginalSave::open(&folder).unwrap()).unwrap();
    let mut w = load_from_save(&manager, &image, 3, &options())
        .expect("starts")
        .loaded
        .world;
    w.attach_module_source(transition_common::source(&a, &b, ScriptMode::Strict));
    // Player settings away from their defaults.
    {
        use cotoroid_protocol::{CoreCommand as C, Difficulty, EnemyTactics, PartyTactics};
        w.step(&[
            combat_common::cmd(
                1,
                C::SetDifficulty {
                    difficulty: Difficulty::Difficult,
                },
            ),
            combat_common::cmd(
                2,
                C::SetPartyTactics {
                    tactics: PartyTactics::Smart,
                },
            ),
            combat_common::cmd(
                3,
                C::SetEnemyTactics {
                    tactics: EnemyTactics::Smart,
                },
            ),
        ]);
    }
    for _ in 0..20 {
        w.step(&[]);
    }
    // An upgrade fitted to a host (the screen is closed again).
    let host = give_host(
        &mut w,
        combat_common::player(),
        upgrades_common::pistol_props(),
    );
    let crystal = give_upgrade(&mut w, combat_common::player(), CRYSTAL_A);
    upgrades_common::open_screen(&mut w);
    if game == GameId::K1 {
        accepted(&mut w, install(host, 0, crystal));
    }
    accepted(
        &mut w,
        cotoroid_protocol::CoreCommand::CloseUpgradeScreen {
            actor: combat_common::player(),
        },
    );
    for _ in 0..20 {
        w.step(&[]);
    }
    w.force_transition(MOD_B, "");
    for _ in 0..120 {
        w.step(&[]);
    }
    // (Schema 2) A creature a script hid, and the player told to follow it.
    // (The creature is hostile: the conversation would empty its queue.)
    let creature = crate::party_common::by_tag(&w, "SYN_CREATURE");
    let player = w.player().expect("a player");
    assert!(w.set_object_rendered(creature, false));
    w.test_follow_object(player, creature, 500);
    for _ in 0..5 {
        w.step(&[]);
    }
    // (Schema 3) A loop a script left the creature in, for an hour.
    w.test_start_loop(creature, "pause1", Some(3600 * 60));
    assert_eq!(w.open_loop_cues().len(), 1);
    if game == GameId::K2 {
        w.set_game_for_test(game);
    }
    (w, b)
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: PROFILE.into(),
        origin: RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

/// The bytes of the rich save of `game`.
fn rich_bytes(game: GameId) -> Vec<u8> {
    let (w, _) = rich(game);
    save_world(&w, &info())
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn fixture_path(version: u32, game: GameId) -> PathBuf {
    fixtures().join(format!("save-{version}-{}.cotsav", game_name(game)))
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

const GAMES: [GameId; 2] = [GameId::K1, GameId::K2];

#[test]
fn a_rich_fixture_exists_for_each_game_at_this_schema() {
    let write = std::env::var_os("COTOROID_WRITE_SAVE_FIXTURE").is_some_and(|v| v == "1");
    for game in GAMES {
        let path = fixture_path(SAVE_SCHEMA_VERSION, game);
        if path.exists() {
            continue;
        }
        assert!(
            write,
            "the fixture {} is missing: a schema version ships with its fixtures \
             (ADR-0055 decision 3, ADR-0068). Write it with \
             COTOROID_WRITE_SAVE_FIXTURE=1 cargo test -p cotoroid-core --test integration \
             save_schema::a_rich_fixture_exists_for_each_game_at_this_schema, then pin its \
             hash in fixture-hashes.txt",
            path.display()
        );
        std::fs::write(&path, rich_bytes(game)).expect("writes the fixture");
    }
}

// ---- the names pin -------------------------------------------------------------------

fn join(path: &str, next: &str) -> String {
    if path.is_empty() {
        next.to_owned()
    } else {
        format!("{path}.{next}")
    }
}

/// Every path of struct fields and enum variants under `v`.
fn walk(v: &CsbValue, path: &str, out: &mut std::collections::BTreeSet<String>) {
    match v {
        CsbValue::Struct(fields) => {
            for (name, value) in fields {
                let p = join(path, name);
                out.insert(p.clone());
                walk(value, &p, out);
            }
        }
        CsbValue::Ident(name) => {
            out.insert(format!("{path}::{name}"));
        }
        CsbValue::Enum(name, inner) => {
            let p = format!("{path}::{name}");
            out.insert(p.clone());
            walk(inner, &p, out);
        }
        CsbValue::Some(inner) => walk(inner, path, out),
        CsbValue::Seq(items) => {
            let p = join(path, "*");
            for item in items {
                out.insert(p.clone());
                walk(item, &p, out);
            }
        }
        CsbValue::Map(pairs) => {
            let p = join(path, "*");
            for (key, value) in pairs {
                out.insert(p.clone());
                walk(key, &p, out);
                walk(value, &p, out);
            }
        }
        _ => {}
    }
}

fn walk_json(v: &serde_json::Value, path: &str, out: &mut std::collections::BTreeSet<String>) {
    match v {
        serde_json::Value::Object(map) => {
            for (k, value) in map {
                let p = join(path, k);
                out.insert(p.clone());
                walk_json(value, &p, out);
            }
        }
        serde_json::Value::Array(items) => {
            let p = join(path, "*");
            for item in items {
                out.insert(p.clone());
                walk_json(item, &p, out);
            }
        }
        _ => {}
    }
}

/// The names of the save `bytes`: its header's keys and the payload's
/// fields and variants (the debug entries' own bytes are opaque).
fn names_of(bytes: &[u8], out: &mut std::collections::BTreeSet<String>) {
    let save = NativeSave::parse(bytes).expect("parses");
    walk_json(
        &serde_json::to_value(&save.header).expect("header json"),
        "header",
        out,
    );
    let tree = csb::to_value(&save.payload).expect("tree");
    walk(&tree, "", out);
}

#[test]
fn the_save_schema_names_are_pinned() {
    let mut names = std::collections::BTreeSet::new();
    for game in GAMES {
        names_of(&rich_bytes(game), &mut names);
    }
    let path = fixtures().join("schema-names.txt");
    let fresh: String = names.iter().map(|n| format!("{n}\n")).collect();
    if std::env::var_os("COTOROID_WRITE_SCHEMA_NAMES").is_some_and(|v| v == "1") {
        std::fs::write(&path, &fresh).expect("writes the names");
        return;
    }
    let pinned = std::fs::read_to_string(&path).unwrap_or_default();
    let pinned: std::collections::BTreeSet<String> = pinned.lines().map(str::to_owned).collect();
    let added: Vec<&String> = names.difference(&pinned).collect();
    let removed: Vec<&String> = pinned.difference(&names).collect();
    assert!(
        added.is_empty() && removed.is_empty(),
        "what a save holds changed.\nadded ({}):\n{}\nremoved ({}):\n{}\n\
         A change to what a save holds needs: bump SAVE_SCHEMA_VERSION, register a step in \
         migrate::STEPS, write the new fixtures (COTOROID_WRITE_SAVE_FIXTURE=1 on \
         a_rich_fixture_exists_for_each_game_at_this_schema), pin their hashes, and regenerate \
         this list with COTOROID_WRITE_SCHEMA_NAMES=1 ({}).",
        added.len(),
        added
            .iter()
            .map(|s| format!("  + {s}\n"))
            .collect::<String>(),
        removed.len(),
        removed
            .iter()
            .map(|s| format!("  - {s}\n"))
            .collect::<String>(),
        path.display()
    );
}

// ---- the hash pin --------------------------------------------------------------------

#[test]
fn every_save_fixture_is_pinned_by_its_hash() {
    let listing =
        std::fs::read_to_string(fixtures().join("fixture-hashes.txt")).expect("fixture-hashes.txt");
    let mut listed = Vec::new();
    for line in listing.lines().filter(|l| !l.trim().is_empty()) {
        let (hash, name) = line.split_once("  ").expect("`<sha256>  <file>`");
        let bytes = std::fs::read(fixtures().join(name))
            .unwrap_or_else(|e| panic!("the pinned fixture {name} is missing: {e}"));
        assert_eq!(
            sha256(&bytes),
            hash,
            "{name} changed: a fixture is never rewritten"
        );
        listed.push(name.to_owned());
    }
    for entry in std::fs::read_dir(fixtures()).expect("fixtures folder") {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        if name.starts_with("save-") && name.ends_with(".cotsav") {
            assert!(
                listed.contains(&name),
                "{name} is not in fixture-hashes.txt: add `<sha256>  {name}`"
            );
        }
    }
}

// ---- restore and run on --------------------------------------------------------------

#[test]
fn every_fixture_from_the_floor_restores_and_runs_on() {
    for game in GAMES {
        for version in MIGRATION_FLOOR..=SAVE_SCHEMA_VERSION {
            let path = fixture_path(version, game);
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("fixture {} unreadable: {e}", path.display()));
            let save = NativeSave::parse(&bytes).expect("parses");
            assert_eq!(save.header.schema_version, version);
            assert_eq!(
                save.header.game, game,
                "the header names the fixture's game"
            );
            let (_, content) = rich(game);
            let restore = || {
                let mut manager = content.manager();
                manager.set_game_for_test(game);
                restore_world_migrating(
                    &save,
                    RestoreContext {
                        manager: &mut manager,
                        profile: PROFILE,
                        talk: None,
                        module_source: None,
                    },
                    RestoreMode::Exact,
                    &Migrations::BUILD,
                )
                .unwrap_or_else(|e| panic!("{} restores: {e}", path.display()))
            };
            let restored = restore();
            if version == SAVE_SCHEMA_VERSION {
                assert!(
                    restored.migrated.is_none(),
                    "the current schema is not migrated"
                );
                assert!(restored.brought_forward.is_none());
                assert_eq!(restored.header.game, game);
                assert_eq!(
                    restored.header.protocol_version, PROTOCOL_VERSION,
                    "a save of an older protocol takes this one's (ADR-0068 amendment 1)"
                );
                // Saved again, it holds the same state (the debug section
                // keeps the run's history and is left out); the header
                // differs only by this protocol's number and snapshot hash, and
                // by the version of the build that wrote it.
                let mut expected = save.clone();
                expected.header.protocol_version = PROTOCOL_VERSION;
                expected.header.snapshot_hash = restored.header.snapshot_hash.clone();
                expected.header.writer =
                    concat!("cotoroid-core ", env!("CARGO_PKG_VERSION")).to_owned();
                let mut again = save_world(
                    &restored.world,
                    &SaveInfo {
                        origin: restored.header.origin.clone(),
                        ..info()
                    },
                )
                .expect("saves");
                assert_eq!(
                    cotoroid_core::world_save::without_debug(&again.to_bytes().expect("writes")),
                    cotoroid_core::world_save::without_debug(&expected.to_bytes().expect("writes")),
                    "{} re-saves to the same bytes",
                    path.display()
                );
            } else {
                assert!(restored.migrated.is_some());
            }
            let mut a = restored.world.clone();
            let mut b = restore().world;
            for t in 0..200 {
                assert_eq!(a.step(&[]), b.step(&[]), "{game:?} v{version} tick {t}");
            }
        }
    }
}

/// The snapshot hash covers the protocol's snapshot (ADR-0049 decision 13), so
/// a save of another protocol at this schema restores on the re-encode check
/// alone and takes this protocol's number and hash (ADR-0068 amendment 1); a
/// save of this protocol must still match its hash.
#[test]
fn a_save_of_another_protocol_restores_and_this_protocols_hash_is_still_checked() {
    let game = GameId::K1;
    let (_, content) = rich(game);
    let fresh = NativeSave::parse(&rich_bytes(game)).expect("parses");
    let restore = |save: &NativeSave| {
        let mut manager = content.manager();
        manager.set_game_for_test(game);
        restore_world_migrating(
            save,
            RestoreContext {
                manager: &mut manager,
                profile: PROFILE,
                talk: None,
                module_source: None,
            },
            RestoreMode::Exact,
            &Migrations::BUILD,
        )
    };
    let stale = "0".repeat(64);

    let mut older = fresh.clone();
    older.header.protocol_version = PROTOCOL_VERSION - 1;
    older.header.snapshot_hash = stale.clone();
    let older = NativeSave::parse(&older.to_bytes().expect("writes")).expect("parses");
    let restored = restore(&older).expect("a save of another protocol restores");
    assert!(restored.migrated.is_none() && restored.brought_forward.is_none());
    assert_eq!(restored.header.protocol_version, PROTOCOL_VERSION);
    assert_eq!(restored.header.snapshot_hash, fresh.header.snapshot_hash);

    let mut wrong = fresh.clone();
    wrong.header.snapshot_hash = stale;
    let wrong = NativeSave::parse(&wrong.to_bytes().expect("writes")).expect("parses");
    let err = restore(&wrong).expect_err("this protocol's hash is checked");
    assert!(err.to_string().contains("snapshot hash"), "{err}");
}
