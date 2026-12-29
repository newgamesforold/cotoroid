// SPDX-License-Identifier: GPL-3.0-or-later

//! End-to-end frontend tests: a real Godot process steps the real core through
//! the gdext adapter, and the result must equal the core's own replay hash.
//!
//! Godot is found via `GODOT_BIN`, else under `tools/godot/` of a configured
//! lab (`KOTOR_LAB_ROOT` or `lab_root` in `config/local.paths.toml`), else on
//! `PATH`. When it cannot be found the Godot tests print `SKIPPED: Godot not
//! found` and pass (missing tools never break `cargo test`).
//!
//! The windowed screenshot test opens a window, so it is `#[ignore]`d:
//!
//! ```text
//! cargo test -p cotoroid-godot --test integration godot_smoke:: -- --ignored --nocapture
//! ```
//!
//! On Windows the extension DLL is locked while a Godot editor has the project
//! open; close the editor before running these tests (the first step is a
//! `cargo build`, which must be able to replace the DLL).

use crate::common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{project_dir, run, setup};
use cotoroid_core::{TICK_RATE_HZ, run_synthetic};

/// Finds `ticks=<n> hash=<hex>` in Godot's output.
fn parse_smoke_line(text: &str) -> Option<(u64, String)> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("ticks=")?;
        let (ticks, hash) = rest.split_once(" hash=")?;
        Some((ticks.parse().ok()?, hash.trim().to_owned()))
    })
}

/// `--fixed-fps` argument for scenarios that do not test frame timing: one
/// physics frame per tick, with no wait for the wall clock, so a 600-tick run
/// takes about a second instead of ten.
fn fixed_fps() -> String {
    TICK_RATE_HZ.to_string()
}

fn headless_smoke(godot: &Path, seed: u64, ticks: u64, fixed_fps: bool) -> (u64, String) {
    let mut cmd = common::godot_command(godot);
    cmd.arg("--headless");
    if fixed_fps {
        cmd.args(["--fixed-fps", &TICK_RATE_HZ.to_string()]);
    }
    cmd.arg("--path")
        .arg(project_dir())
        .arg("res://smoke/headless_smoke.tscn")
        .arg("--")
        .arg(format!("--ticks={ticks}"))
        .arg(format!("--seed={seed}"));
    let out = run(&mut cmd, Duration::from_secs(120));
    parse_smoke_line(&out.text).unwrap_or_else(|| {
        panic!(
            "no `ticks=<n> hash=<hex>` line from Godot (exit {:?}):\n{}",
            out.status, out.text
        )
    })
}

/// The lab root of the configuration, when it has the K1CP asset cache and install.
fn real_k1cp_lab() -> Option<PathBuf> {
    let cfg = common::real_content(cotoroid_resources::ProfileId::K1Patched)?;
    Some(cfg.lab_root)
}

/// Where a windowed run writes its picture when `COTOROID_SMOKE_PNG` is not set.
fn default_picture(name: &str) -> PathBuf {
    common::debug_dir().join("screenshots").join(name)
}

fn godot_or_skip(test: &str) -> Option<PathBuf> {
    let godot = common::find_godot();
    if godot.is_none() {
        eprintln!("SKIPPED: Godot not found ({test}); set GODOT_BIN or put Godot on PATH");
    }
    godot
}

#[test]
fn godot_headless_hash_matches_core_replay() {
    let Some(godot) = godot_or_skip("godot_headless_hash_matches_core_replay") else {
        return;
    };
    setup(&godot).expect("build and register the extension");

    // One run paced by --fixed-fps, one free-running, with different seeds and
    // lengths: the hash must not depend on how frames are timed.
    // The free-running case takes one wall-clock frame per tick, so it is short.
    for (seed, ticks, fixed_fps) in [(42_u64, 1_000_u64, true), (7, 120, false)] {
        let expected = run_synthetic(seed, ticks).expect("core replay").hash;
        let (got_ticks, got_hash) = headless_smoke(&godot, seed, ticks, fixed_fps);
        println!("godot: ticks={got_ticks} hash={got_hash}");
        println!("core:  ticks={ticks} hash={expected}");
        assert_eq!(got_ticks, ticks, "seed {seed}");
        assert_eq!(got_hash, expected, "seed {seed}, fixed_fps {fixed_fps}");
    }
}

#[test]
#[ignore = "opens a window; run with --ignored"]
fn godot_windowed_screenshot_is_written() {
    let Some(godot) = godot_or_skip("godot_windowed_screenshot_is_written") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out_path = std::env::var_os("COTOROID_SMOKE_PNG")
        .map(PathBuf::from)
        .unwrap_or_else(|| default_picture("godot-smoke.png"));
    if let Some(dir) = out_path.parent() {
        std::fs::create_dir_all(dir).expect("create screenshot directory");
    }
    let _ = std::fs::remove_file(&out_path);

    let out = run(
        common::godot_command(&godot)
            .args(["--resolution", "960x540", "--path"])
            .arg(project_dir())
            .arg("res://smoke/screenshot.tscn")
            .arg("--")
            .arg(format!("--out={}", out_path.display())),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "godot exited abnormally:\n{}",
        out.text
    );
    let bytes = std::fs::read(&out_path).expect("screenshot was not written");
    assert!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 1_000,
        "not a plausible PNG ({} bytes)",
        bytes.len()
    );
    println!("screenshot: {}", out_path.display());
}

// ---- a synthetic module in Godot (click-to-move) ----

/// Writes the synthetic module (`cotoroid_core::synthetic`) as loose files
/// into `<dir>/content`, and a cache with GLBs converted by `cotoroid-assets`
/// plus a minimal `index.json` into `<dir>/cache`. Returns both paths.
fn write_synthetic_module(dir: &Path) -> (PathBuf, PathBuf) {
    use cotoroid_assets::model::{ModelOptions, convert_model};
    use cotoroid_core::synthetic::{OBJECT_MODELS, ROOM_MODELS, module_files};
    use cotoroid_formats::mdl::Mdl;

    let content = dir.join("content");
    let cache = dir.join("cache");
    std::fs::create_dir_all(&content).expect("content dir");
    std::fs::create_dir_all(cache.join("models")).expect("cache dir");
    let files: std::collections::BTreeMap<String, Vec<u8>> = module_files().into_iter().collect();
    for (name, bytes) in &files {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    let mut models = serde_json::Map::new();
    for name in ROOM_MODELS.iter().chain(OBJECT_MODELS.iter()) {
        let mdl = &files[&format!("{name}.mdl")];
        let mdx = &files[&format!("{name}.mdx")];
        let parsed = Mdl::parse(mdl, mdx).expect("synthetic model parses");
        let out = convert_model(&parsed, &ModelOptions::default()).expect("convert");
        let rel = format!("models/{name}.glb");
        std::fs::write(cache.join(&rel), &out.glb).expect("write glb");
        models.insert((*name).to_owned(), serde_json::json!({ "file": rel }));
    }
    let index = serde_json::json!({ "format": "cotoroid-asset-cache-index/1", "models": models });
    std::fs::write(
        cache.join("index.json"),
        serde_json::to_vec_pretty(&index).expect("index json"),
    )
    .expect("write index");
    (content, cache)
}

/// Finds `player_mm=x,y,z` in Godot's output.
fn parse_player_line(text: &str) -> Option<[i64; 3]> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("player_mm=")?;
        let v: Vec<i64> = rest
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect();
        (v.len() == 3).then(|| [v[0], v[1], v[2]])
    })
}

#[test]
fn godot_headless_synthetic_module_click_to_move_matches_core() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use cotoroid_core::{ScheduledCommand, run_scheduled};
    use cotoroid_godot::session::open_dir_module;
    use cotoroid_godot::stepper::{Stepper, StepperConfig, frontend_m_to_core};
    use cotoroid_protocol::{CommandId, CoreCommand, EntityId, Position};

    let Some(godot) = godot_or_skip("godot_headless_synthetic_module_click_to_move_matches_core")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    let ticks = 600_u64;
    // Click straight down onto core (11.5 m, 3.5 m): room 2, behind the wall.
    let (click_x, click_z) = (11.5_f32, -3.5_f32);

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_smoke.tscn")
            .arg("--")
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .arg(format!("--ticks={ticks}"))
            .arg(format!("--click={click_x},{click_z}")),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    let (got_ticks, got_hash) = parse_smoke_line(&out.text).unwrap_or_else(|| {
        panic!(
            "no `ticks=<n> hash=<hex>` line from Godot (exit {:?})",
            out.status
        )
    });
    let player = parse_player_line(&out.text).expect("player_mm line");

    // Pure-Rust reference: the same load, the same pick (Godot hands the
    // point back as f32), the same command at tick 1.
    let session = open_dir_module(
        &content,
        &cache,
        SYNTHETIC_MODULE,
        0,
        &cotoroid_core::PlayerSpec::default(),
    )
    .expect("load");
    assert_eq!(session.models.len(), 6);
    let stepper = Stepper::with_world(session.world.clone(), StepperConfig::new(0));
    let hit = stepper
        .pick(
            [f64::from(click_x), 1000.0, f64::from(click_z)],
            [0.0, -1.0, 0.0],
        )
        .expect("the click hits the walkmesh");
    let hit = hit.map(|c| f64::from(c as f32));
    // The stepper numbers its commands from 1; the click is the first.
    let script = [ScheduledCommand {
        tick: 1,
        id: CommandId(1),
        command: CoreCommand::MoveIntent {
            entity: EntityId::new(0, 0),
            target: frontend_m_to_core(hit).expect("finite"),
        },
    }];
    let expected = run_scheduled(session.world, &script, ticks).expect("core run");
    println!("godot: ticks={got_ticks} hash={got_hash} player={player:?}");
    println!("core:  ticks={ticks} hash={}", expected.hash);
    assert_eq!(got_ticks, ticks);
    assert_eq!(
        player,
        [11_500, 3_500, 1_000],
        "the player reached the click"
    );
    assert_eq!(
        expected.snapshot.entities[0].position,
        Position::new(11_500, 3_500, 1_000)
    );
    assert_eq!(got_hash, expected.hash);
}

/// Runs the synthetic module headless with a steer script and returns
/// (ticks, hash, player position, the lines Godot printed).
fn godot_steer_run(
    godot: &Path,
    content: &Path,
    cache: &Path,
    ticks: u64,
    steers: &[&str],
    replies: &[&str],
) -> (u64, String, [i64; 3], String) {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
        .arg(project_dir())
        .arg("res://smoke/module_smoke.tscn")
        .arg("--")
        .arg(format!("--content={}", content.display()))
        .arg(format!("--cache={}", cache.display()))
        .arg(format!("--module={SYNTHETIC_MODULE}"))
        .arg(format!("--ticks={ticks}"));
    for s in steers {
        cmd.arg(format!("--steer={s}"));
    }
    for r in replies {
        cmd.arg(format!("--reply={r}"));
    }
    let out = run(&mut cmd, Duration::from_secs(120));
    println!("{}", out.text);
    let (got_ticks, got_hash) = parse_smoke_line(&out.text).unwrap_or_else(|| {
        panic!(
            "no `ticks=<n> hash=<hex>` line from Godot (exit {:?})",
            out.status
        )
    });
    let player = parse_player_line(&out.text).expect("player_mm line");
    (got_ticks, got_hash, player, out.text)
}

/// A scheduled steer script (a run, a walk, a heading change, two steers in
/// one tick so the first is superseded, and a stop) through headless Godot
/// gives the hash of the pure-Rust `run_scheduled` with the same commands:
/// the same ids, in the order the stepper schedules and hands them over.
#[test]
fn godot_headless_synthetic_module_steer_script_matches_core() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use cotoroid_core::{ScheduledCommand, run_scheduled};
    use cotoroid_godot::session::open_dir_module;
    use cotoroid_godot::stepper::gait_from_name;
    use cotoroid_protocol::{CommandId, CoreCommand, DialogueNodeId, EntityId, Facing};

    let Some(godot) = godot_or_skip("godot_headless_synthetic_module_steer_script_matches_core")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    let ticks = 360_u64;
    // TICK:FACING:GAIT, in the order Godot schedules them (ids 1, 2, ...).
    let steers = [
        "1:49152:run",
        "90:57344:walk",
        "150:0:run",
        "150:8192:walk",
        "240:16384:run",
        "300:0:stop",
    ];
    // TICK:NODE:IDX replies (ids continue after the steers). No conversation
    // is active in the synthetic module, so the core rejects both; the
    // rejection events are part of the hash and must match.
    let replies = ["5:7:0", "200:9:1"];

    let (got_ticks, got_hash, player, _) =
        godot_steer_run(&godot, &content, &cache, ticks, &steers, &replies);

    let session = open_dir_module(
        &content,
        &cache,
        SYNTHETIC_MODULE,
        0,
        &cotoroid_core::PlayerSpec::default(),
    )
    .expect("load");
    let mut script: Vec<ScheduledCommand> = steers
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut parts = s.split(':');
            let tick = parts.next().unwrap().parse().unwrap();
            let facing: u16 = parts.next().unwrap().parse().unwrap();
            let gait = gait_from_name(parts.next().unwrap()).unwrap();
            ScheduledCommand {
                tick,
                id: CommandId(i as u64 + 1),
                command: CoreCommand::Steer {
                    actor: EntityId::new(0, 0),
                    heading: Facing(facing),
                    gait,
                },
            }
        })
        .collect();
    for (i, r) in replies.iter().enumerate() {
        let mut parts = r.split(':');
        let tick = parts.next().unwrap().parse().unwrap();
        let node: u64 = parts.next().unwrap().parse().unwrap();
        let reply: u32 = parts.next().unwrap().parse().unwrap();
        script.push(ScheduledCommand {
            tick,
            id: CommandId((steers.len() + i) as u64 + 1),
            command: CoreCommand::SelectReply {
                actor: EntityId::new(0, 0),
                node: DialogueNodeId(node),
                reply,
            },
        });
    }
    let expected = run_scheduled(session.world.clone(), &script, ticks).expect("core run");
    println!("godot: ticks={got_ticks} hash={got_hash} player={player:?}");
    println!("core:  ticks={ticks} hash={}", expected.hash);
    assert_eq!(got_ticks, ticks);
    let end = expected.snapshot.entities[0].position;
    assert_eq!(player, [end.x_mm, end.y_mm, end.z_mm]);
    assert_ne!(
        player,
        {
            let start = session.world.snapshot().entities[0].position;
            [start.x_mm, start.y_mm, start.z_mm]
        },
        "the steer script moved the player"
    );
    assert_eq!(got_hash, expected.hash);

    // A different script gives a different hash (the comparison can fail).
    let (_, other_hash, _, _) = godot_steer_run(
        &godot,
        &content,
        &cache,
        ticks,
        &["1:0:walk", "200:0:stop"],
        &[],
    );
    assert_ne!(other_hash, got_hash);
}

/// `--party-select=T:SLOTS` in headless Godot (headless): a `ChooseParty`
/// scheduled in the numbering order the CLI uses (steers, then party-select,
/// then replies). The synthetic module has no party selection screen, so the
/// core refuses each with `NoPartySelection`; the refusal events are part of
/// the hash, which must equal the pure-Rust `run_scheduled` with the same
/// commands and ids. An empty slot list is the word `T:`.
#[test]
fn godot_headless_synthetic_module_party_select_words_match_core() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use cotoroid_core::{ScheduledCommand, run_scheduled};
    use cotoroid_godot::session::open_dir_module;
    use cotoroid_protocol::{CommandId, CoreCommand, DialogueNodeId, EntityId, Facing, Gait};

    let Some(godot) =
        godot_or_skip("godot_headless_synthetic_module_party_select_words_match_core")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    let ticks = 240_u64;

    let mut cmd = common::godot_command(&godot);
    cmd.args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
        .arg(project_dir())
        .arg("res://smoke/module_smoke.tscn")
        .arg("--")
        .arg(format!("--content={}", content.display()))
        .arg(format!("--cache={}", cache.display()))
        .arg(format!("--module={SYNTHETIC_MODULE}"))
        .arg(format!("--ticks={ticks}"))
        .arg("--steer=1:49152:run")
        .arg("--party-select=100:0,2")
        .arg("--party-select=150:")
        .arg("--reply=5:7:0");
    let out = run(&mut cmd, Duration::from_secs(120));
    println!("{}", out.text);
    let (got_ticks, got_hash) = parse_smoke_line(&out.text).unwrap_or_else(|| {
        panic!(
            "no `ticks=<n> hash=<hex>` line from Godot (exit {:?})",
            out.status
        )
    });
    // Ids: the steer is 1, the party-selects 2 and 3, the reply 4.
    assert!(
        out.text.contains("party-select=100:0,2 id=2"),
        "{}",
        out.text
    );
    assert!(out.text.contains("party-select=150: id=3"), "{}", out.text);
    assert!(out.text.contains("reply=5:7:0 id=4"), "{}", out.text);

    let session = open_dir_module(
        &content,
        &cache,
        SYNTHETIC_MODULE,
        0,
        &cotoroid_core::PlayerSpec::default(),
    )
    .expect("load");
    let player = EntityId::new(0, 0);
    let script = vec![
        ScheduledCommand {
            tick: 1,
            id: CommandId(1),
            command: CoreCommand::Steer {
                actor: player,
                heading: Facing(49152),
                gait: Gait::Run,
            },
        },
        ScheduledCommand {
            tick: 100,
            id: CommandId(2),
            command: CoreCommand::ChooseParty {
                members: vec![0, 2],
            },
        },
        ScheduledCommand {
            tick: 150,
            id: CommandId(3),
            command: CoreCommand::ChooseParty { members: vec![] },
        },
        ScheduledCommand {
            tick: 5,
            id: CommandId(4),
            command: CoreCommand::SelectReply {
                actor: player,
                node: DialogueNodeId(7),
                reply: 0,
            },
        },
    ];
    let expected = run_scheduled(session.world.clone(), &script, ticks).expect("core run");
    println!("godot: ticks={got_ticks} hash={got_hash}");
    println!("core:  ticks={ticks} hash={}", expected.hash);
    assert_eq!(got_ticks, ticks);
    assert_eq!(got_hash, expected.hash);
    // Without the party-select words the hash differs (the words are sent).
    let (_, other_hash, _, _) = godot_steer_run(
        &godot,
        &content,
        &cache,
        ticks,
        &["1:49152:run"],
        &["5:7:0"],
    );
    assert_ne!(other_hash, got_hash);
}

/// The words the protocol v19 end-to-end check needs, on the
/// synthetic module: an `Interact` as an actor named by handle (`@#0`), an
/// `Attack` and a `SetLeader` on handles that name nothing (the core refuses
/// them), the store words `--buy`, `--sell` and `--close-store` (the core
/// refuses them: no store is open), the automatic level-up policy and a reply
/// sent by the leader of its tick. The ids follow the CLI's order (interacts,
/// attacks, buys, sells, close-stores, set-leaders, replies), and the hash
/// equals the pure-Rust run of the same commands.
#[test]
fn godot_headless_synthetic_module_v19_words_match_core() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use cotoroid_core::{LevelUpPolicy, ScheduledCommand, run_scheduled};
    use cotoroid_godot::session::open_dir_module;
    use cotoroid_protocol::{CommandId, CoreCommand, DialogueNodeId, EntityId, ItemId, QueueMode};

    let Some(godot) = godot_or_skip("godot_headless_synthetic_module_v19_words_match_core") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    let ticks = 120_u64;

    let session = open_dir_module(
        &content,
        &cache,
        SYNTHETIC_MODULE,
        0,
        &cotoroid_core::PlayerSpec::default(),
    )
    .expect("load");
    let view = session.world.module_view().expect("module view").clone();
    let store = session.world.store_entities()[0];
    let store_index = view
        .entities
        .iter()
        .position(|d| d.id == store)
        .expect("the store has an index");
    let target = view.entities[1].id;
    let player = EntityId::new(0, 0);

    let mut cmd = common::godot_command(&godot);
    cmd.args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
        .arg(project_dir())
        .arg("res://smoke/module_smoke.tscn")
        .arg("--")
        .arg(format!("--content={}", content.display()))
        .arg(format!("--cache={}", cache.display()))
        .arg(format!("--module={SYNTHETIC_MODULE}"))
        .arg(format!("--ticks={ticks}"))
        .arg("--level-up=auto")
        .arg("--interact=10:1@#0")
        .arg("--attack=11:#9000")
        .arg(format!("--buy=20:{store_index}:7:2"))
        .arg(format!("--sell=21:{store_index}:8"))
        .arg("--close-store=22")
        .arg("--set-leader=30:#9001")
        .arg("--reply=40:3:0");
    let out = run(&mut cmd, Duration::from_secs(120));
    println!("{}", out.text);
    let (got_ticks, got_hash) = parse_smoke_line(&out.text).unwrap_or_else(|| {
        panic!(
            "no `ticks=<n> hash=<hex>` line from Godot (exit {:?})",
            out.status
        )
    });
    for (word, id) in [
        ("interact=10:1@#0", 1),
        ("attack=11:#9000", 2),
        (&*format!("buy=20:{store_index}:7:2"), 3),
        (&*format!("sell=21:{store_index}:8"), 4),
        ("close-store=22", 5),
        ("set-leader=30:#9001", 6),
        ("reply=40:3:0", 7),
    ] {
        assert!(
            out.text.contains(&format!("{word} id={id}")),
            "{word} id={id} in {}",
            out.text
        );
    }

    let at = |tick: u64, id: u64, command: CoreCommand| ScheduledCommand {
        tick,
        id: CommandId(id),
        command,
    };
    let script = vec![
        at(
            10,
            1,
            CoreCommand::Interact {
                actor: player,
                target,
                queue: QueueMode::Replace,
            },
        ),
        at(
            11,
            2,
            CoreCommand::Attack {
                actor: player,
                target: EntityId::new(9_000, 0),
                queue: QueueMode::Replace,
            },
        ),
        at(
            20,
            3,
            CoreCommand::Buy {
                actor: player,
                store,
                item: ItemId(7),
                count: 2,
            },
        ),
        at(
            21,
            4,
            CoreCommand::Sell {
                actor: player,
                store,
                item: ItemId(8),
                count: 1,
            },
        ),
        at(22, 5, CoreCommand::CloseStore { actor: player }),
        at(
            30,
            6,
            CoreCommand::SetLeader {
                actor: EntityId::new(9_001, 0),
            },
        ),
        at(
            40,
            7,
            CoreCommand::SelectReply {
                actor: player,
                node: DialogueNodeId(3),
                reply: 0,
            },
        ),
    ];
    let mut world = session.world;
    world.set_level_up_policy(LevelUpPolicy::Automatic);
    let expected = run_scheduled(world, &script, ticks).expect("core run");
    println!("godot: ticks={got_ticks} hash={got_hash}");
    println!("core:  ticks={ticks} hash={}", expected.hash);
    assert_eq!(got_ticks, ticks);
    assert_eq!(got_hash, expected.hash);
    // The words are sent: without the store words the hash differs.
    let mut other = common::godot_command(&godot);
    other
        .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
        .arg(project_dir())
        .arg("res://smoke/module_smoke.tscn")
        .arg("--")
        .arg(format!("--content={}", content.display()))
        .arg(format!("--cache={}", cache.display()))
        .arg(format!("--module={SYNTHETIC_MODULE}"))
        .arg(format!("--ticks={ticks}"))
        .arg("--level-up=auto")
        .arg("--interact=10:1@#0")
        .arg("--attack=11:#9000")
        .arg("--set-leader=30:#9001")
        .arg("--reply=40:3:0");
    let out = run(&mut other, Duration::from_secs(120));
    let (_, other_hash) = parse_smoke_line(&out.text).expect("hash line");
    assert_ne!(other_hash, got_hash);
}

/// `scripts/module.gd` in headless Godot: the floor click is off by default
/// (`debug_click_move := false`) and sends nothing; a plain 5 (an action-bar key) does
/// nothing and Ctrl+5 turns it on (the HUD says so) and then it sends a `MoveIntent`;
/// W runs, W+Shift walks, releasing Shift runs again, releasing W stops (the gait
/// mapping is the Rust one; the keys are the key map's); Q rotates the
/// camera; Ctrl+8 toggles the emitter sprites; Space toggles the tactical pause
/// outside a menu.
#[test]
fn godot_headless_module_script_debug_click_toggle_and_wasd_gaits() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) =
        godot_or_skip("godot_headless_module_script_debug_click_toggle_and_wasd_gaits")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    // Classic party tactics (ADR-0056): the Smart default would send `SetPartyTactics`
    // as the world is made, and this smoke reads the command results of its clicks.
    let settings = dir.path().join("settings.cfg");
    std::fs::write(&settings, "[gameplay]\n\nparty_tactics=\"classic\"\n").expect("settings");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_input.tscn")
            .arg("--")
            .arg(format!("--settings={}", settings.display()))
            .arg("--no-model-sprites")
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}")),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    let value = |name: &str| -> String {
        out.text
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("input_smoke: {name}=")))
            .unwrap_or_else(|| panic!("no `input_smoke: {name}=` line (exit {:?})", out.status))
            .to_owned()
    };
    assert_eq!(value("debug_default"), "false");
    assert_eq!(
        value("click_off"),
        "''",
        "a click with the toggle off sends nothing"
    );
    assert_eq!(
        value("plain_digit_off"),
        "false",
        "the digits are reserved for the action bar, not debug toggles"
    );
    assert_eq!(value("toggled_on"), "true");
    assert_eq!(value("hud_on"), "true");
    let click_on = value("click_on");
    assert!(
        click_on.starts_with("'#1 "),
        "the debug click sent command #1: {click_on}"
    );
    assert_eq!(value("toggled_off"), "false");
    assert_eq!(value("gaits"), "run,walk,run,");
    assert_eq!(
        value("sprite_key"),
        "false,true,false",
        "--no-model-sprites starts them off and Ctrl+8 toggles them"
    );
    assert_eq!(value("camera_yaw_sign"), "1");
    assert_eq!(
        value("pause_key"),
        "false,true,true,false",
        "Space toggles the tactical pause; an open menu takes no world key"
    );
    assert_eq!(value("pause_planning"), "true,false");
    assert_eq!(value("pause_pitch"), "true");
    assert_eq!(
        value("pause_yaw"),
        "true",
        "Q turns the camera in the planning pause"
    );
    assert_eq!(value("pause_pad"), "true,true,false");
}

// ---- the party (ADR-0027) ----

// The core's synthetic script module and statement compiler, and the party
// module (extra creatures, a script that joins two of them): test-only,
// hand-built, no game content.
use crate::party_common;
use crate::scripts_common;
// The synthetic conversations of the core's dialogue tests (skipping a cutscene).
use crate::dialogue_common;
// The synthetic module of the player-screen tests, shared with `player_screen_adapters.rs`.
use crate::screens_fixture;
// The synthetic module of the galaxy-map tests, shared with `galaxy_map_adapters.rs`.
use crate::galaxy_fixture;
// The synthetic module of the Pazaak screen tests, shared with `pazaak_adapters.rs`.
use crate::pazaak_fixture;

/// The synthetic party module written as loose content: B and D join the
/// party when the module loads. Returns `(content, cache)` and the
/// descriptor indices of B, D and the synthetic creature.
fn write_party_module(dir: &Path) -> (PathBuf, PathBuf, [usize; 3]) {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use scripts_common::{E, d};

    let (content, cache) = write_synthetic_module(dir);
    let mut m = party_common::module();
    m.script(
        "pa_scn",
        vec![
            d(
                "AddPartyMember",
                vec![E::I(2), party_common::obj(party_common::B.0)],
            ),
            d(
                "AddPartyMember",
                vec![E::I(3), party_common::obj(party_common::D.0)],
            ),
        ],
    )
    .on_module_load("pa_scn");
    for (name, bytes) in m.files() {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    let session = cotoroid_godot::session::open_dir_module(
        &content,
        &cache,
        SYNTHETIC_MODULE,
        0,
        &cotoroid_core::PlayerSpec::default(),
    )
    .expect("load");
    let view = session.world.module_view().expect("module view");
    let index = |tag: &str| {
        view.entities
            .iter()
            .position(|d| d.tag.as_deref() == Some(tag))
            .unwrap_or_else(|| panic!("no entity {tag}"))
    };
    let indices = [
        index(party_common::B.0),
        index(party_common::D.0),
        index("SYN_CREATURE"),
    ];
    (content, cache, indices)
}

/// A scheduled leader switch script (to a member, back to the player, to
/// the other member, and one for a creature outside the party that the core
/// refuses) through headless Godot gives the hash of the pure-Rust
/// `run_scheduled` with the same commands, and the core accepted the switches
/// (members joined by the module's own script).
#[test]
fn godot_headless_synthetic_party_leader_switch_matches_core() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use cotoroid_core::{ScheduledCommand, run_scheduled};
    use cotoroid_godot::session::open_dir_module;
    use cotoroid_protocol::{CommandId, CoreCommand, CoreEvent, LeaderCause};

    let Some(godot) = godot_or_skip("godot_headless_synthetic_party_leader_switch_matches_core")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache, [b, d_, outsider]) = write_party_module(dir.path());
    let ticks = 900_u64;
    // TICK:INDEX in the order Godot schedules them (ids 1, 2, ...).
    let switches = [(100_u64, b), (300, 0), (500, d_), (600, outsider)];

    let mut cmd = common::godot_command(&godot);
    cmd.args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
        .arg(project_dir())
        .arg("res://smoke/module_smoke.tscn")
        .arg("--")
        .arg(format!("--content={}", content.display()))
        .arg(format!("--cache={}", cache.display()))
        .arg(format!("--module={SYNTHETIC_MODULE}"))
        .arg(format!("--ticks={ticks}"));
    for (tick, index) in switches {
        cmd.arg(format!("--set-leader={tick}:{index}"));
    }
    let out = run(&mut cmd, Duration::from_secs(120));
    println!("{}", out.text);
    let (got_ticks, got_hash) = parse_smoke_line(&out.text).unwrap_or_else(|| {
        panic!(
            "no `ticks=<n> hash=<hex>` line from Godot (exit {:?})",
            out.status
        )
    });
    assert_eq!(got_ticks, ticks);

    let session = open_dir_module(
        &content,
        &cache,
        SYNTHETIC_MODULE,
        0,
        &cotoroid_core::PlayerSpec::default(),
    )
    .expect("load");
    let view = session.world.module_view().expect("module view").clone();
    let script: Vec<ScheduledCommand> = switches
        .iter()
        .enumerate()
        .map(|(i, (tick, index))| ScheduledCommand {
            tick: *tick,
            id: CommandId(i as u64 + 1),
            command: CoreCommand::SetLeader {
                actor: view.entities[*index].id,
            },
        })
        .collect();
    let expected = run_scheduled(session.world.clone(), &script, ticks).expect("core run");
    println!("godot: ticks={got_ticks} hash={got_hash}");
    println!("core:  ticks={ticks} hash={}", expected.hash);
    assert_eq!(got_hash, expected.hash);
    // The switches happened in the core's run: to B, back to the player,
    // to D; the outsider was refused.
    let changes: Vec<_> = expected
        .events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::LeaderChanged { to, cause, .. } => Some((*to, *cause)),
            _ => None,
        })
        .collect();
    assert_eq!(
        changes,
        vec![
            (view.entities[b].id, LeaderCause::Command),
            (view.entities[0].id, LeaderCause::Command),
            (view.entities[d_].id, LeaderCause::Command),
        ]
    );

    // Without the switches the hash differs (the comparison can fail).
    let mut other = common::godot_command(&godot);
    other
        .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
        .arg(project_dir())
        .arg("res://smoke/module_smoke.tscn")
        .arg("--")
        .arg(format!("--content={}", content.display()))
        .arg(format!("--cache={}", cache.display()))
        .arg(format!("--module={SYNTHETIC_MODULE}"))
        .arg(format!("--ticks={ticks}"));
    let out = run(&mut other, Duration::from_secs(120));
    let (_, other_hash) = parse_smoke_line(&out.text).expect("smoke line");
    assert_ne!(other_hash, got_hash);
}

/// `scripts/module.gd` in headless Godot: Tab cycles the leader through the
/// party in join order and back to the player, the core accepts each switch,
/// and the camera follows the leader.
#[test]
fn godot_headless_module_script_tab_cycles_the_leader_and_the_camera_follows() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) =
        godot_or_skip("godot_headless_module_script_tab_cycles_the_leader_and_the_camera_follows")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache, [b, d_, _]) = write_party_module(dir.path());
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_party.tscn")
            .arg("--")
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}")),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    let value = |name: &str| -> String {
        out.text
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("party_smoke: {name}=")))
            .unwrap_or_else(|| panic!("no `party_smoke: {name}=` line (exit {:?})", out.status))
            .to_owned()
    };
    assert_eq!(value("player"), "0");
    assert_eq!(value("leader_start"), "0");
    assert_eq!(value("leader_tab1"), b.to_string());
    assert_eq!(value("leader_tab2"), d_.to_string());
    assert_eq!(value("leader_tab3"), "0");
    let gap: f64 = value("camera_gap_tab1").parse().expect("a number");
    assert!(gap < 0.05, "the camera follows the leader: gap {gap}");
    // A change of leader keeps the orbit camera's angle and distance.
    assert_eq!(value("camera_kept_tab1"), "true");
    assert_eq!(value("hud_has_party"), "true");
    // P opens the party screen in manage mode (no core selection) and holds the clock like the
    // other screens, whatever the tactical pause was; a member card opens the real sheet.
    assert_eq!(
        value("manage_opens"),
        "visible=true manage=true selection=false"
    );
    assert_eq!(value("manage_hold_on"), "true");
    assert_eq!(value("manage_character_buttons"), "3");
    assert_eq!(value("manage_sheet"), "open=true hidden=true");
    assert_eq!(
        value("manage_back"),
        "visible=true manage=true hold=true",
        "the party screen returns when the sheet closes"
    );
    assert_eq!(
        value("manage_closed_paused_true"),
        "visible=false hold=false pause=true",
        "an earlier tactical pause is kept"
    );
    assert_eq!(
        value("manage_closed_paused_false"),
        "visible=false hold=false pause=false"
    );
    assert_eq!(value("manage_no_command"), "true");
}

// ---- the galaxy map (ADR-0040) ----

/// The galaxy-map module written as loose content: the synthetic module plus a
/// planet table and a load script that opens the map (`galaxy_fixture`).
/// Returns `(content, cache)`.
fn write_galaxy_module(dir: &Path) -> (PathBuf, PathBuf) {
    let (content, cache) = write_synthetic_module(dir);
    for (name, bytes) in galaxy_fixture::module().files() {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    (content, cache)
}

/// Runs `scripts/galaxy_map_panel.gd` in the real module scene on the galaxy-map
/// module (the clock held), ending with `end` (`pick`: Travel on a planet the party
/// can go to; `cancel`: the Cancel button), and returns the smoke's output.
fn run_galaxy_map_smoke(godot: &Path, end: &str) -> common::Output {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    setup(godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_galaxy_module(dir.path());
    let out = run(
        common::godot_command(godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_galaxy_map.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1"])
            .arg(format!("--end={end}"))
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}")),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "module_galaxy_map failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    out
}

/// The numbers every galaxy-map smoke run shares: the map opened once, the
/// clock stood still, the panel lists the available planets with the locked
/// and the current one marked, and the core's refusals come back by name.
fn assert_galaxy_map_opening(out: &common::Output) {
    let value = |name: &str| smoke_value(out, "galaxy_map", name);
    assert_eq!(value("open_serial"), "1");
    assert_eq!(value("hold_clock"), "true");
    assert_eq!(value("panel_visible"), "true");
    assert_eq!(value("planets"), galaxy_fixture::ROWS.len().to_string());
    assert_eq!(
        value("available"),
        galaxy_fixture::AVAILABLE.len().to_string()
    );
    assert_eq!(
        value("selectable"),
        galaxy_fixture::SELECTABLE.len().to_string()
    );
    assert_eq!(value("here"), galaxy_fixture::HERE.to_string());
    // The unavailable row is not listed; the available but not selectable row is
    // listed and locked; the current planet is marked.
    assert_eq!(value("listed"), "[0, 1, 3]");
    assert_eq!(value("locked"), "[3]");
    assert_eq!(value("current_marked"), "true");
    assert_eq!(value("highlighted"), "1");
    assert_eq!(value("locked_highlight"), "false");
    assert_eq!(value("held_ticks"), "0");
    assert_eq!(
        value("refusal_2"),
        "cannot_choose_planet:not_available",
        "an unavailable planet"
    );
    assert_eq!(value("refusal_3"), "cannot_choose_planet:not_selectable");
    assert_eq!(value("refusal_0"), "cannot_choose_planet:already_there");
    assert_eq!(value("refusal_9999"), "cannot_choose_planet:unknown_planet");
    assert_eq!(value("still_open"), "true");
    assert!(
        value("travel_here").contains("already there"),
        "{}",
        value("travel_here")
    );
    assert_eq!(
        value("here_travel_off"),
        "true",
        "Travel is off on the current planet"
    );
    assert_eq!(
        value("charted"),
        "3",
        "every listed planet stands on the chart"
    );
    assert_eq!(
        value("station_tall"),
        "true",
        "the last-area station is a station, not a globe"
    );
    assert_eq!(
        value("labels_part"),
        "[-12.0, 12.0, 0.0]",
        "overlapping names part by the least that separates them"
    );
}

/// The galaxy map panel in the real module scene: it opens from the module's
/// own script, the clock stands still, the planets are listed with the locked
/// one disabled and the current one marked, the core's refusals are reported
/// by name and in words, and Travel on a planet the party can go to closes the
/// map and lets time run again.
#[test]
fn godot_headless_synthetic_galaxy_map_travel_closes_the_map() {
    let Some(godot) = godot_or_skip("godot_headless_synthetic_galaxy_map_travel_closes_the_map")
    else {
        return;
    };
    let out = run_galaxy_map_smoke(&godot, "pick");
    assert_galaxy_map_opening(&out);
    let value = |name: &str| smoke_value(&out, "galaxy_map", name);
    assert_eq!(value("end"), "pick");
    assert!(
        value("end_result").contains("accepted"),
        "{}",
        value("end_result")
    );
    assert_eq!(value("closed"), "true");
    assert_eq!(value("late_pick"), "no_galaxy_map");
    assert_eq!(value("running_again"), "true");
}

/// The same with Esc, which sends `CancelGalaxyMap` (the Cancel button is there too): the
/// map closes, nothing else changes.
#[test]
fn godot_headless_synthetic_galaxy_map_cancel_closes_the_map() {
    let Some(godot) = godot_or_skip("godot_headless_synthetic_galaxy_map_cancel_closes_the_map")
    else {
        return;
    };
    let out = run_galaxy_map_smoke(&godot, "cancel");
    assert_galaxy_map_opening(&out);
    let value = |name: &str| smoke_value(&out, "galaxy_map", name);
    assert_eq!(value("end"), "cancel");
    assert_eq!(value("cancel_button"), "true");
    assert!(
        value("end_result").contains("accepted"),
        "{}",
        value("end_result")
    );
    assert_eq!(value("closed"), "true");
    assert_eq!(value("late_pick"), "no_galaxy_map");
    assert_eq!(value("running_again"), "true");
}

/// `--galaxy-pick=T:PLANET` and `--galaxy-pick=T:cancel` in headless Godot: a
/// `ChoosePlanet` or `CancelGalaxyMap` scheduled at a core tick gives the hash
/// of the pure-Rust `run_scheduled` with the same commands (a refused pick, then
/// an accepted one; a cancel), and the core's events show the map closing.
#[test]
fn godot_headless_synthetic_galaxy_pick_words_match_core() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use cotoroid_core::{ScheduledCommand, run_scheduled};
    use cotoroid_godot::session::open_dir_module;
    use cotoroid_protocol::{CommandId, CoreCommand, CoreEvent, GalaxyMapEnd};

    let Some(godot) = godot_or_skip("godot_headless_synthetic_galaxy_pick_words_match_core") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_galaxy_module(dir.path());
    let ticks = 60_u64;

    let godot_run = |words: &[&str]| -> (common::Output, String) {
        let mut cmd = common::godot_command(&godot);
        cmd.args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_smoke.tscn")
            .arg("--")
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .arg(format!("--ticks={ticks}"));
        for word in words {
            cmd.arg(format!("--galaxy-pick={word}"));
        }
        let out = run(&mut cmd, Duration::from_secs(120));
        println!("{}", out.text);
        let (got_ticks, hash) = parse_smoke_line(&out.text).unwrap_or_else(|| {
            panic!(
                "no `ticks=<n> hash=<hex>` line from Godot (exit {:?})",
                out.status
            )
        });
        assert_eq!(got_ticks, ticks);
        (out, hash)
    };
    let core_run = |script: &[(u64, CoreCommand)]| {
        let session = open_dir_module(
            &content,
            &cache,
            SYNTHETIC_MODULE,
            0,
            &cotoroid_core::PlayerSpec::default(),
        )
        .expect("load");
        let script: Vec<ScheduledCommand> = script
            .iter()
            .enumerate()
            .map(|(i, (tick, command))| ScheduledCommand {
                tick: *tick,
                id: CommandId(i as u64 + 1),
                command: command.clone(),
            })
            .collect();
        run_scheduled(session.world.clone(), &script, ticks).expect("core run")
    };
    let closings = |events: &[CoreEvent]| -> Vec<GalaxyMapEnd> {
        events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::GalaxyMapClosed { reason, .. } => Some(*reason),
                _ => None,
            })
            .collect()
    };

    // A refused pick (the locked row), then an accepted one.
    let (out, got) = godot_run(&["10:3", "20:1"]);
    assert!(out.text.contains("galaxy-pick=10:3 id=1"), "{}", out.text);
    assert!(out.text.contains("galaxy-pick=20:1 id=2"), "{}", out.text);
    let expected = core_run(&[
        (10, CoreCommand::ChoosePlanet { planet: 3 }),
        (20, CoreCommand::ChoosePlanet { planet: 1 }),
    ]);
    println!("godot: hash={got}\ncore:  hash={}", expected.hash);
    assert_eq!(got, expected.hash);
    assert_eq!(
        closings(&expected.events),
        vec![GalaxyMapEnd::Chosen { planet: 1 }]
    );

    // A cancel.
    let (out, cancelled) = godot_run(&["15:cancel"]);
    assert!(
        out.text.contains("galaxy-pick=15:cancel id=1"),
        "{}",
        out.text
    );
    let expected_cancel = core_run(&[(15, CoreCommand::CancelGalaxyMap)]);
    assert_eq!(cancelled, expected_cancel.hash);
    assert_eq!(
        closings(&expected_cancel.events),
        vec![GalaxyMapEnd::Cancelled]
    );

    // Without the words the hash differs (the comparison can fail), and the
    // pick and the cancel end in different states.
    let (_, none) = godot_run(&[]);
    assert_ne!(none, got);
    assert_ne!(none, cancelled);
    assert_ne!(got, cancelled);
}

#[test]
fn player_line_parser() {
    assert_eq!(
        parse_player_line("x\n player_mm=1,-2,3 \n"),
        Some([1, -2, 3])
    );
    assert_eq!(parse_player_line("player_mm=1,2"), None);
}

/// `tooling/frame-bench.sh`'s script loads a module, samples it and writes its result.
#[test]
fn godot_headless_frame_bench_writes_its_result() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) = godot_or_skip("godot_headless_frame_bench_writes_its_result") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    let json = dir.path().join("bench.json");

    let out = run(
        common::godot_command(&godot)
            .arg("--headless")
            .arg("--path")
            .arg(project_dir())
            .args(["-s", "res://smoke/frame_bench.gd", "--"])
            .arg(format!("--bench-out={}", json.display()))
            .args(["--bench-warm=0.1", "--bench-span=0.3"])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}")),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert!(
        out.text.contains("FRAME_BENCH frames="),
        "no result line (exit {:?})",
        out.status
    );
    let result: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&json).expect("result file")).expect("result JSON");
    assert!(result["count"].as_u64().expect("count") > 0);
    assert!(result["frame_ms"]["p50"].as_f64().expect("typical frame") > 0.0);
}

/// The script cues nothing used to draw (effects-gaps audit package A): camera shake from a rumble
/// pattern, a video effect look, bark panels, and the windows a script pops up (tutorial windows,
/// message boxes, datapads), against a stand-in world with hand-built rows.
#[test]
fn godot_headless_script_cues_shake_look_bark_and_tutorial() {
    let Some(godot) = godot_or_skip("godot_headless_script_cues_shake_look_bark_and_tutorial")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60"])
            .arg("--path")
            .arg(project_dir())
            .arg("res://smoke/script_cues.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "script_cues failed:\n{}", out.text);
    assert!(
        out.text.contains("SCRIPT_CUES_OK"),
        "no OK line:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "script error:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT_CUES_FAIL"),
        "a check failed:\n{}",
        out.text
    );
}

// ---- always-on checks that need no Godot ----

#[test]
fn project_physics_rate_matches_core_tick_rate() {
    let settings =
        std::fs::read_to_string(project_dir().join("project.godot")).expect("read project.godot");
    let rate = settings
        .lines()
        .find_map(|l| l.trim().strip_prefix("common/physics_ticks_per_second="))
        .expect("project.godot sets physics ticks per second")
        .trim()
        .parse::<u32>()
        .expect("integer physics rate");
    assert_eq!(rate, TICK_RATE_HZ);
}

#[test]
fn gdextension_uses_only_project_relative_paths() {
    let text = std::fs::read_to_string(project_dir().join("cotoroid.gdextension"))
        .expect("read cotoroid.gdextension");
    let libraries: Vec<&str> = text
        .lines()
        .skip_while(|l| l.trim() != "[libraries]")
        .skip(1)
        .filter_map(|l| l.split_once('=').map(|(_, v)| v.trim().trim_matches('"')))
        .collect();
    assert!(!libraries.is_empty(), "no libraries listed");
    for path in libraries {
        assert!(path.starts_with("res://"), "{path} is not project-relative");
        assert!(
            !path["res://".len()..].contains(':') && !path["res://".len()..].starts_with('/'),
            "{path} looks absolute"
        );
        assert!(path.contains("cotoroid_godot"), "{path}");
    }
}

#[test]
fn smoke_line_parser_handles_noise() {
    let text = "Godot Engine v4\n  ticks=12 hash=abc123  \nother";
    assert_eq!(parse_smoke_line(text), Some((12, "abc123".to_owned())));
    assert_eq!(parse_smoke_line("ticks=x hash=y"), None);
    assert_eq!(parse_smoke_line("no output"), None);
}

fn animated_model(name: &str, size: f32, anims: &[&str]) -> (Vec<u8>, Vec<u8>) {
    use cotoroid_formats::mdl::synthetic::{
        SynAnimation, SynController, SynKind, SynMesh, SynNode, SyntheticModel,
    };

    let mut m = SyntheticModel::new(name);
    let mut n = SynNode::dummy("geo", Some(0));
    n.kind = SynKind::TriMesh(SynMesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [size, 0.0, 0.0],
            [size, size, 0.0],
            [0.0, size, 0.0],
        ],
        normals: Some(vec![[0.0, 0.0, 1.0]; 4]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2], [0, 2, 3]],
        bitmap: String::new(),
        lightmap: String::new(),
        render: true,
    });
    m.add(n);

    for &anim_name in anims {
        m.animations.push(SynAnimation {
            name: anim_name.into(),
            length: 1.0,
            transition: 0.2,
            root: name.into(),
            events: Vec::new(),
            nodes: vec![
                (name.into(), None, Vec::new()),
                (
                    "geo".into(),
                    Some(0),
                    vec![SynController {
                        type_id: 8,
                        column_count: 3,
                        times: vec![0.0, 1.0],
                        values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                    }],
                ),
            ],
        });
    }

    m.build()
}

fn write_animated_synthetic_module(dir: &Path) -> (PathBuf, PathBuf) {
    write_animated_synthetic_module_with(dir, &[])
}

/// As [`write_animated_synthetic_module`], with `extra` clips on the creature
/// model `syn_mc` as well.
fn write_animated_synthetic_module_with(dir: &Path, extra: &[&str]) -> (PathBuf, PathBuf) {
    use cotoroid_assets::model::{ModelOptions, convert_model};
    use cotoroid_core::synthetic::{OBJECT_MODELS, ROOM_MODELS, module_files};
    use cotoroid_formats::mdl::Mdl;

    let content = dir.join("content");
    let cache = dir.join("cache");
    std::fs::create_dir_all(&content).expect("content dir");
    std::fs::create_dir_all(cache.join("models")).expect("cache dir");
    let files: std::collections::BTreeMap<String, Vec<u8>> = module_files().into_iter().collect();
    for (name, bytes) in &files {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    let mut models = serde_json::Map::new();
    for name in ROOM_MODELS {
        let mdl = &files[&format!("{name}.mdl")];
        let mdx = &files[&format!("{name}.mdx")];
        let parsed = Mdl::parse(mdl, mdx).expect("synthetic room model parses");
        let out = convert_model(&parsed, &ModelOptions::default()).expect("convert");
        let rel = format!("models/{name}.glb");
        std::fs::write(cache.join(&rel), &out.glb).expect("write glb");
        models.insert((*name).to_owned(), serde_json::json!({ "file": rel }));
    }
    for name in OBJECT_MODELS {
        let anims: &[&str] = match name {
            "syn_mc" => &["pause1", "run", "walk", "talk", "listen"],
            "syn_md" => &["closed", "opening1", "opened1"],
            "syn_mp" => &["close", "open"],
            _ => &[],
        };
        let mut clips: Vec<&str> = anims.to_vec();
        if *name == *"syn_mc" {
            clips.extend_from_slice(extra);
        }
        let (mdl, mdx) = animated_model(name, 0.5, &clips);
        std::fs::write(content.join(format!("{name}.mdl")), &mdl).expect("write content mdl");
        std::fs::write(content.join(format!("{name}.mdx")), &mdx).expect("write content mdx");
        let parsed = Mdl::parse(&mdl, &mdx).expect("animated model parses");
        let out = convert_model(&parsed, &ModelOptions::default()).expect("convert");
        let rel = format!("models/{name}.glb");
        std::fs::write(cache.join(&rel), &out.glb).expect("write glb");
        models.insert((*name).to_owned(), serde_json::json!({ "file": rel }));
    }
    let index = serde_json::json!({ "format": "cotoroid-asset-cache-index/1", "models": models });
    std::fs::write(
        cache.join("index.json"),
        serde_json::to_vec_pretty(&index).expect("index json"),
    )
    .expect("write index");
    (content, cache)
}

#[test]
fn godot_headless_module_script_isolates_animation_libraries_and_drives_state_machine() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) = godot_or_skip(
        "godot_headless_module_script_isolates_animation_libraries_and_drives_state_machine",
    ) else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_animated_synthetic_module(dir.path());
    // An animations table whose `run` hides the held items.
    let mut animations = cotoroid_formats::twoda::TwoDa::new(vec![
        "name".to_owned(),
        "hideequippeditems".to_owned(),
    ]);
    for (name, hides) in [("pause1", "0"), ("run", "1")] {
        animations.push_row(vec![Some(name.to_owned()), Some(hides.to_owned())]);
    }
    std::fs::write(
        content.join("animations.2da"),
        animations.to_binary().expect("2da"),
    )
    .expect("write animations.2da");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_animations.tscn")
            .arg("--")
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .arg("--pc-appearance=0"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    let line = out
        .text
        .lines()
        .find(|l| l.trim().starts_with("anim_smoke:"))
        .unwrap_or_else(|| panic!("no `anim_smoke:` line (exit {:?})", out.status))
        .trim();
    assert_eq!(
        line,
        "anim_smoke: shared_clips=true idle=pause1 run=run stop=pause1"
    );
    // The driver rules that show up headlessly.
    let has = |expected: &str| out.text.lines().any(|l| l.trim() == expected);
    // A1: the converter's transition time (0.2 s) is on the clips and is the blend.
    assert!(has("anim_smoke: transition_run=0.20 blend_run=0.20"), "A1");
    // A4: two idling creatures start at different phases.
    assert!(has("anim_smoke: idle_phases_differ=true"), "A4");
    // A3: a held clock freezes the idle loops, and a release resumes them.
    assert!(has("anim_smoke: hold_frozen=true resumed=true"), "A3");
    // A2, A5: a steered run is a locomotion loop at about the nominal rate.
    assert!(
        has("anim_smoke: run_locomotion=true run_rate_near_one=true"),
        "A2"
    );
    // The held items are hidden while the clip the table names plays.
    assert!(has("anim_smoke: hands_hidden run=true stop=false"), "hands");
}

/// Headless: a module script
/// turns the synthetic creature through 180 degrees at 1 s and teleports it
/// at 4 s. The drawn body takes about 0.93 s to arrive while the standing
/// creature plays its turn clip and returns to its idle, the drawn facing
/// snaps at the teleport, a held clock freezes the turn, the stride rate comes
/// from `walkdist` and falls back without it, and a slope tilts halfway then
/// arrives.
#[test]
fn godot_headless_module_script_turns_at_the_original_rate_and_snaps_on_a_teleport() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use scripts_common::{E, TestModule, act, call, d, tag};

    let Some(godot) = godot_or_skip(
        "godot_headless_module_script_turns_at_the_original_rate_and_snaps_on_a_teleport",
    ) else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) =
        write_animated_synthetic_module_with(dir.path(), &["turnleft", "turnright"]);
    // The module's own script: SetFacing(180) at 1 s (the creature faces 0),
    // and a jump to the waypoint's side with a facing 90 degrees off at 4 s.
    let mut m = TestModule::new();
    m.script(
        "t_turn",
        vec![
            d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    act(vec![d(
                        "AssignCommand",
                        vec![
                            tag("SYN_CREATURE"),
                            act(vec![d("SetFacing", vec![E::F(170.0)])]),
                        ],
                    )]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(4.0),
                    act(vec![d(
                        "AssignCommand",
                        vec![
                            tag("SYN_CREATURE"),
                            act(vec![d(
                                "ActionJumpToLocation",
                                vec![call("Location", vec![E::V(11.0, 2.0, 1.0), E::F(90.0)])],
                            )]),
                        ],
                    )]),
                ],
            ),
        ],
    )
    .on_module_load("t_turn");
    for name in ["t_turn.ncs", "module.ifo", "nwscript.nss", "globalcat.2da"] {
        std::fs::write(
            content.join(name),
            m.current(name).unwrap_or_else(|| panic!("no {name}")),
        )
        .expect("write script file");
    }
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_turning.tscn")
            .arg("--")
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .arg("--pc-appearance=0"),
        Duration::from_secs(180),
    );
    println!("{}", out.text);
    let has = |expected: &str| out.text.lines().any(|l| l.trim() == expected);
    for check in [
        "law_times",
        "spawn_snaps",
        "turn_does_not_snap",
        "turn_takes_about_0_9_s",
        "turn_clip_played",
        "turn_side_left",
        "idle_after_turn",
        "teleport_snaps",
        "held_clock",
        "held_clock_freezes_the_turn",
        "released_clock_turns",
        "stride_rate_from_walkdist",
        "stride_rate_falls_back",
        "stride_rate_without_motion_falls_back",
        "stride_rate_is_bounded",
        "synthetic_has_no_cycle",
        "flat_is_identity",
        "tilt_halfway_then_arrives",
        "tilt_times_heading_keeps_up",
        "humanoid_does_not_tilt",
    ] {
        assert!(
            has(&format!("turn_smoke: {check}=true")),
            "{check} (exit {:?})",
            out.status
        );
    }
    assert!(
        out.text
            .lines()
            .any(|l| l.trim().starts_with("turn_smoke: done checks=20")),
        "all 20 checks ran"
    );
}

/// The synthetic module with a drawn door: the synthetic models carry no
/// bitmap (the converter drops such meshes), so the door model `syn_md` is
/// replaced by a textured quad. Returns `(content, cache)`.
fn write_drawn_door_module(dir: &Path) -> (PathBuf, PathBuf) {
    use cotoroid_assets::model::{ModelOptions, convert_model};
    use cotoroid_formats::gff::{Gff, Value};
    use cotoroid_formats::mdl::Mdl;
    use cotoroid_formats::mdl::synthetic::{SynKind, SynMesh, SynNode, SyntheticModel};
    let (content, cache) = write_synthetic_module(dir);
    let path = content.join("syn_p.utp");
    let bytes = std::fs::read(&path).expect("read synthetic placeable");
    let mut placeable = Gff::parse(&bytes).expect("parse synthetic placeable");
    placeable.root.push("Useable", Value::Byte(1));
    placeable.root.push("HasInventory", Value::Byte(1));
    let bytes = placeable.to_bytes().expect("encode usable placeable");
    std::fs::write(path, bytes).expect("write usable placeable");
    let mut m = SyntheticModel::new("syn_md");
    let mut n = SynNode::dummy("geo", Some(0));
    n.kind = SynKind::TriMesh(SynMesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        normals: Some(vec![[0.0, 0.0, 1.0]; 4]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2], [0, 2, 3]],
        bitmap: "syn_tex".into(),
        lightmap: String::new(),
        render: true,
    });
    m.add(n);
    let (mdl, mdx) = m.build();
    std::fs::write(content.join("syn_md.mdl"), &mdl).expect("write door mdl");
    std::fs::write(content.join("syn_md.mdx"), &mdx).expect("write door mdx");
    let parsed = Mdl::parse(&mdl, &mdx).expect("door model parses");
    let out = convert_model(&parsed, &ModelOptions::default()).expect("convert");
    std::fs::write(cache.join("models").join("syn_md.glb"), &out.glb).expect("write door glb");
    // Interact needs the script tables (the Rust interact tests ship this too).
    std::fs::write(
        content.join("nwscript.nss"),
        include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss"),
    )
    .expect("write nwscript");
    // A wall of the core that is not drawn, as where a window is.
    for (name, bytes) in cotoroid_core::synthetic::undrawn_wall() {
        std::fs::write(content.join(name), bytes).expect("write the undrawn wall");
    }
    (content, cache)
}

/// The orbit camera's collision (provisional): a wall between
/// the target and the camera pulls the camera in at once and in front of the
/// wall, it eases back out when the wall is gone, the wanted distance is
/// untouched, and a closed door blocks while an open one does not. It never
/// goes past a wall right behind its target, and stops at the glass of a
/// window, which is drawn like a glow, but not at a glow.
#[test]
fn godot_headless_module_script_camera_collides_with_walls_and_closed_doors() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) =
        godot_or_skip("godot_headless_module_script_camera_collides_with_walls_and_closed_doors")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_drawn_door_module(dir.path());
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/camera_collision.tscn")
            .arg("--")
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}")),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    let value = |name: &str| -> String {
        out.text
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("camera_collision: {name}=")))
            .unwrap_or_else(|| {
                panic!(
                    "no `camera_collision: {name}=` line (exit {:?})",
                    out.status
                )
            })
            .to_owned()
    };
    let number = |name: &str| -> f64 { value(name).parse().expect("a number") };
    assert!(number("free_gap") < 0.05, "nothing in the way: free");
    let wall = number("wall_distance");
    assert!(
        (1.6..1.85).contains(&wall),
        "just short of the wall face at 1.95 m: {wall}"
    );
    assert_eq!(value("wall_in_front"), "true");
    let tight = number("tight_distance");
    assert!(
        tight > 0.0 && tight < 0.25,
        "in front of a wall whose face is at 0.25 m: {tight}"
    );
    let window = number("window_distance");
    assert!(
        (1.1..1.3).contains(&window),
        "just short of the glass at 1.4 m: {window}"
    );
    assert!(
        (number("glow_distance") - 3.0).abs() < 0.01,
        "through a glow"
    );
    let beside = number("beside_window");
    assert!(
        beside < 0.3,
        "the glass is 0.3 m from where it looks: {beside}"
    );
    assert_eq!(value("glass_hides_bar"), "false");
    assert_eq!(value("pulled_in_at_once"), "true");
    assert_eq!(value("eased_out"), "true", "no pop when the wall clears");
    assert!(number("back_gap") < 0.05, "back at the wanted distance");
    assert_eq!(value("wanted_kept"), "true");
    assert_eq!(value("door_layer_closed"), "true");
    assert_eq!(value("door_blocks_ray"), "true");
    assert_eq!(value("door_open"), "true");
    assert_eq!(value("door_layer_open"), "0");
    assert_eq!(value("door_hides_bar_closed"), "true");
    assert_eq!(value("door_hides_bar_swinging"), "true");
    assert_eq!(value("door_layer_swung"), "0");
    assert_eq!(value("door_open_ray"), "false");
    // An open door does not take clicks meant for creatures beyond it.
    assert_eq!(value("door_pickable_closed"), "true");
    assert_eq!(value("door_pickable_open"), "false");
    // Nor does a placeable the core offers nothing for (a cage round a prisoner).
    assert_ne!(value("scenery_placeables"), "0");
    assert_eq!(value("scenery_pickable"), "0");
    assert_eq!(value("placeable_pick_matches_offer"), "true");
    // The click box of the door takes the click at its centre, a click
    // far away takes nothing, and the halo goes on and off with the hover.
    assert_eq!(value("door_box_picked"), "true");
    assert_eq!(value("far_click_nothing"), "true");
    assert_eq!(value("door_halo"), "true");
    assert_eq!(value("door_halo_off"), "true");
    assert_eq!(
        value("soft_placeable"),
        "exact=true candidate=false target=true",
        "the reticle picks the visible part of the placeable even when its aim point is offscreen"
    );
    assert_eq!(
        value("soft_party_body"),
        "box_hit=true gap_covered=false body_covered=true",
        "a party member hides objects through its body, with gaps in its click box left open"
    );
    // The Action controls' soft target (control_style.gd), forced on in a headless run.
    let soft = value("soft");
    assert!(
        soft.starts_with("target=true hovered=true centre=true shoulder=1.0"),
        "the soft target is the door the camera faces: {soft}"
    );
    assert_eq!(value("soft_turned_away"), "false");
    // The leader's own body hides the door: not the target.
    assert_eq!(value("soft_covered"), "found=true target=false");
    assert_eq!(
        value("soft_click"),
        "true",
        "a click at the centre acts on it"
    );
    assert_eq!(value("soft_off"), "centre=false target=-1");
}

// ---- the pause menu, the death screen and the message log ----

/// The value of a `<prefix>: name=value` line of Godot's output.
fn smoke_value(out: &common::Output, prefix: &str, name: &str) -> String {
    out.text
        .lines()
        .find_map(|l| l.trim().strip_prefix(&format!("{prefix}: {name}=")))
        .unwrap_or_else(|| panic!("no `{prefix}: {name}=` line (exit {:?})", out.status))
        .to_owned()
}

/// The one key map (`scripts/keymap.gd`) in headless Godot: every action is
/// installed and no two non-conversation actions share a key, the Modern defaults are
/// the documented ones, the modifier rules hold (Ctrl+1 is the walkmesh toggle and not
/// action-bar slot 1; Shift+W still moves), the old keys are free, a rebind and a
/// preset install move the screens' keys, and a reset restores the defaults. No module,
/// no content, no game files.
#[test]
fn godot_headless_keymap_defaults_modifiers_rebind_and_preset() {
    let Some(godot) = godot_or_skip("godot_headless_keymap_defaults_modifiers_rebind_and_preset")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/keymap_smoke.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "keymap_smoke failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("ERROR:"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "keymap_smoke", name);
    assert_eq!(value("missing"), "[]");
    assert_eq!(value("clashes"), "[]");
    assert_eq!(value("reserved"), "");
    assert_eq!(
        value("action_bar_slots"),
        "0",
        "the action bar keys are bound and no longer reserved"
    );
    assert_eq!(
        value("labels"),
        "move_forward=W move_back=S strafe_left=A strafe_right=D camera_rotate_left=Q \
         camera_rotate_right=E walk=Shift tactical_pause=Space next_party_member=Tab \
         close_panel=Escape loot_take_all=R open_inventory=I open_character=C open_journal=J open_abilities=K \
         open_log=L open_map=M open_party=P open_forms=U quick_save=F5 quick_load=F9 debug_walkmesh=Ctrl+1 \
         debug_emitter_sprites=Ctrl+8 debug_text=F1 debug_surfaces=F10"
    );
    assert_eq!(value("ctrl_digit"), "debug=true bar=false");
    assert_eq!(value("plain_digit"), "debug=false bar=true reply=1");
    assert_eq!(value("ctrl_journal"), "false");
    assert_eq!(value("shift_w"), "move_forward");
    assert_eq!(value("shift_key"), "walk");
    assert_eq!(
        value("movement"),
        "q=camera_rotate_left e=camera_rotate_right a=strafe_left d=strafe_right s=move_back b="
    );
    assert_eq!(value("old_keys_free"), "z=true h=false f4=false");
    assert_eq!(value("echo_release"), "false false");
    assert_eq!(value("release_matches"), "true");
    assert_eq!(value("replies"), "kp3=3 d9=9 d0=0");
    assert_eq!(value("continue"), "true true true");
    assert_eq!(value("rebound"), "o=true j=false label=O");
    assert_eq!(value("reset"), "j=true label=J");
    assert_eq!(value("preset"), "l=true j=false");
    assert_eq!(value("reset_again"), "true");
    assert_eq!(value("text_keys"), "(W, S, A, D; A, D) a < b <Other>");
    assert_eq!(
        value("text_keys_classic"),
        "(W, S, Z, C; A, D) a < b <Other>"
    );
    assert_eq!(value("text_keys_rebound"), "Up");
    assert_eq!(
        value("pick"),
        "go on: Enter; pick: 2 2; past the ninth: Enter; none: <other>"
    );
    assert_eq!(value("pick_pad"), "go on: A; pick: A");
    assert_eq!(value("text_keys_pad"), "(L Stick up, L Stick left)");
    assert_eq!(value("stealth"), "modern=Z classic=G classic_throw=Q");
    assert_eq!(value("classic_clashes"), "[]");
    // An area change pauses the tree; afterwards every movement action is re-reported from
    // the real key state, so a key let go meanwhile does not stay held.
    assert_eq!(
        value("resync_held"),
        "move_forward=true move_back=false strafe_left=false strafe_right=false \
         camera_rotate_left=false camera_rotate_right=false walk=false"
    );
    assert_eq!(
        value("resync_released"),
        "move_forward=false move_back=false strafe_left=false strafe_right=false \
         camera_rotate_left=false camera_rotate_right=false walk=false"
    );
}

/// The Action controls' pieces (control_style.gd, soft_target.gd, pointer.gd): the soft target's
/// choice, mouse look and inversion, the target lock, the cursor toggle, tactical pause, the
/// new keys and the Settings defaults. No module, no content.
#[test]
fn godot_headless_soft_target_and_control_style() {
    let Some(godot) = godot_or_skip("godot_headless_soft_target_and_control_style") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/soft_target_smoke.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "soft_target_smoke failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "soft_target_smoke", name);
    assert_eq!(value("defaults"), "mouse_look 50 50 false");
    assert_eq!(
        value("scale"),
        "0.25 0.50 1.00 4.00",
        "every 25 points doubles the speed"
    );
    assert_eq!(value("keys"), "CapsLock F11");
    assert_eq!(value("key_event"), "true true true");
    assert_eq!(value("nothing"), "-1");
    assert_eq!(value("centre_hit"), "7", "the exact centre ray wins");
    assert_eq!(value("centre_hit_outside_rows"), "9");
    assert_eq!(
        value("best"),
        "5",
        "a hostile near the centre beats a nearer object"
    );
    assert_eq!(
        value("sticky"),
        "3",
        "the previous target stays within the margin"
    );
    assert_eq!(value("sticky_lost"), "5");
    assert_eq!(value("lock"), "7", "a lock beats the centre hit");
    assert_eq!(value("lock_too_far_out"), "3");
    assert_eq!(value("reach"), "-1 1");
    assert_eq!(value("cone"), "-1 1");
    assert_eq!(value("tie"), "2");
    assert_eq!(value("headless"), "false false false");
    assert_eq!(value("pointer_centre"), "true true");
    assert_eq!(value("shoulder"), "1.00");
    assert_eq!(value("blocked"), "false false");
    assert_eq!(value("look"), "-0.350 -0.175");
    assert_eq!(value("look_inverted"), "-0.350 0.175");
    assert_eq!(value("locked"), "7 7");
    assert_eq!(value("lock_kept_small_turn"), "7");
    assert_eq!(value("lock_ended"), "-1");
    assert_eq!(value("after_lock"), "5");
    assert_eq!(value("cursor_toggle"), "false");
    assert_eq!(value("cursor_freed"), "true");
    assert_eq!(value("cursor_reset"), "false");
    assert_eq!(
        value("planning"),
        "true false false 1.00 false",
        "planning frees the pointer and holds the shoulder framing without toggling the cursor"
    );
    assert_eq!(
        value("resume_look"),
        "false true true 1.00 false",
        "resuming restores reticle targeting and the centre pointer"
    );
    assert_eq!(
        value("reticle_setting"),
        "true false true",
        "Show reticle off hides the dot and keeps soft targeting"
    );
    assert_eq!(
        value("planning_cursor_free"),
        "true false false 0.00 true",
        "planning respects an already free cursor and its framing"
    );
    assert_eq!(value("resume_cursor_free"), "false false true");
    assert_eq!(value("planning_blocked"), "false false false");
    assert_eq!(value("paused_gamepad"), "false true true");
    assert_eq!(value("paused_cursor_style"), "false false false");
    assert_eq!(value("cursor_no_free"), "false");
}

/// The party panel's manage mode (P) against a stand-in world: no module, no content.
#[test]
fn godot_headless_party_manage_mode_stand_in_world() {
    let Some(godot) = godot_or_skip("godot_headless_party_manage_mode_stand_in_world") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/party_manage.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "party_manage failed:\n{}", out.text);
    let value = |name: &str| smoke_value(&out, "party_manage", name);
    assert_eq!(value("hidden_at_start"), "true");
    assert_eq!(value("opens"), "true");
    assert_eq!(
        value("manage_visible"),
        "visible=true manage=true selection=false"
    );
    assert_eq!(
        value("holds_clock"),
        "holds=[true] paused=true",
        "the clock holds and the tactical pause is not touched"
    );
    assert_eq!(
        value("cards_hidden"),
        "confirm=false cancel=false cards=0",
        "no Confirm, no Cancel, no companion card"
    );
    assert_eq!(value("close_button"), "true");
    assert_eq!(value("open_twice"), "false");
    assert_eq!(value("stances_listed"), "true");
    assert_eq!(value("stance_set"), "[\"5=aggressive\"]");
    assert_eq!(value("member_cards"), "2", "one card per party member");
    assert_eq!(
        value("card_bars"),
        "54/62 fp=8/12",
        "hit points, and the Force row of a member who has any"
    );
    assert_eq!(value("card_tags"), "Player lv=6/3 leader=true/false");
    assert_eq!(
        value("old_character_buttons"),
        "0",
        "the per-member Character button is gone"
    );
    assert_eq!(value("stance_tabs"), "4/4");
    assert_eq!(value("stances_live"), "true");
    assert_eq!(
        value("stances_greyed"),
        "true hint=true",
        "Classic tactics grey the stance tabs out"
    );
    assert_eq!(
        value("sheet_opened"),
        "for=[1001] root_hidden=true manage=true",
        "the first member's sheet"
    );
    assert_eq!(
        value("back_from_sheet"),
        "visible=true held=true holds=[true, true, false, true]"
    );
    assert_eq!(
        value("p_closes"),
        "visible=false manage=false held=false paused=true"
    );
    assert_eq!(
        value("esc_closes"),
        "visible=false manage=false held=false paused=false"
    );
    assert_eq!(value("dialogue_ends_it"), "manage=false held=false");
    assert_eq!(
        value("selection_takes_over"),
        "manage=false visible=true confirm=true"
    );
    assert_eq!(value("no_open_in_selection"), "false");
    assert_eq!(value("selection_over"), "visible=false held=false");
    assert_eq!(value("lost_hold_ends_it"), "false");
    assert_eq!(
        value("selection_rows"),
        "[5, \"slot0\"]",
        "the player, then the companion chosen when the screen opened"
    );
    assert_eq!(
        value("pick_adds_row"),
        "[5, \"slot0\", \"slot1\"] stance=support",
        "ticking a card lists it at once, with the stance kept for its slot"
    );
    assert_eq!(
        value("pick_sheet_buttons"),
        "[\"Character5\", \"Character7\"]",
        "a companion not in the party yet has no sheet to view"
    );
    assert_eq!(
        value("slot_stance_set"),
        "[\"1=conserve\"] stance=conserve member_calls=1",
        "its stance is set by slot, not by entity"
    );
    assert_eq!(
        value("unpick_drops_row"),
        "[5, \"slot1\"]",
        "unticking a card takes it off the list"
    );
    assert_eq!(value("no_party_commands"), "choose=0 cancel=0");
}

/// The menus' own logic against a stand-in world: pages, Esc, the clock hold,
/// greyed saves, a failed load, the death screen's actions only (no module, no
/// content, no game files).
#[test]
fn godot_headless_menus_stand_in_world() {
    let Some(godot) = godot_or_skip("godot_headless_menus_stand_in_world") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/menus_smoke.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "menus_smoke failed:\n{}", out.text);
    let value = |name: &str| smoke_value(&out, "menus_smoke", name);
    // Report a problem (ADR-0069): files only when ticked, export only with a box ticked.
    for (name, want) in [
        ("report_hidden_without_support", "true"),
        ("report_button", "true"),
        (
            "report_defaults",
            "page=report save=false shot=false shot_disabled=true export_disabled=true",
        ),
        (
            "report_send_plain",
            r#"page=report_done words=["Door stuck", "Looks wrong", "It will not open."] save=false files=false os=true opened=1 shown=0"#,
        ),
        ("report_done_plain", "true"),
        ("report_words_kept", "Door stuck"),
        ("report_export_enabled_with_save", "true"),
        (
            "report_export",
            r#"page=report_done save=true files=true opened=1 shown=["F/r.zip"] copied=["DETAILS"]"#,
        ),
        ("report_done_files", "true"),
        (
            "report_error_stays",
            "page=report line=The report could not be made: disk full",
        ),
        (
            "report_bake",
            "size=100x60 edge_red=true centre_black=true source_black=true",
        ),
    ] {
        assert_eq!(value(name), want, "{name}");
    }
    // Runs (ADR-0067): the lists group saves by run.
    for (name, want) in [
        ("runs_order", r#"["Hero=2", "Second=1", "Unsorted=1"]"#),
        (
            "runs_pause_opens_on_current",
            r#"rows=["alpha"] all_runs=true"#,
        ),
        ("runs_pause_direct_back_leaves", r#"main"#),
        (
            "runs_pause_run_list",
            r#"titles=["Hero", "Second", "Unsorted"] search=false load_button=false"#,
        ),
        ("runs_pause_unsorted_no_manage", r#"hero=2 unsorted=0"#),
        (
            "runs_pause_back_to_list",
            r#"page=load titles=["Hero", "Second", "Unsorted"]"#,
        ),
        ("runs_pause_back_from_list", r#"main"#),
        ("runs_pause_loads_file_of_run", r#"["Second/alpha.cotsav"]"#),
        ("runs_save_page_current_run", r#"["alpha"]"#),
        ("runs_save_page_no_run", r#"rows=[] line=1"#),
        (
            "runs_rename_taken_refused",
            r#"modal=true renames=[] reason=true"#,
        ),
        (
            "runs_rename_done",
            r#"renames=["Renamed"] titles=["Hero", "Renamed", "Unsorted"] page=load"#,
        ),
        ("runs_delete_focus_cancel", r#"true"#),
        (
            "runs_delete_done",
            r#"deletes=["Hero"] titles=["Renamed", "Unsorted"]"#,
        ),
        (
            "runs_last_save_deleted_goes_up_to_list",
            r#"titles=["Third", "Unsorted"]"#,
        ),
        (
            "runs_single_straight_to_saves",
            r#"rows=["a", "b"] all_runs=false"#,
        ),
        ("runs_single_back_leaves", r#"main"#),
        ("runs_death_last_save_of_run", r#"["Hero/quick.cotsav"]"#),
        (
            "runs_death_opens_on_current",
            r#"rows=["quick", "alpha"] all_runs=true"#,
        ),
        ("runs_death_back_from_list", r#"main"#),
        ("runs_death_direct_back_main", r#"main"#),
        ("runs_death_no_run_newest_overall", r#"["loose.cotsav"]"#),
    ] {
        assert_eq!(value(name), want, "{name}");
    }
    assert_eq!(value("pause_closed_at_start"), "true");
    assert_eq!(value("pause_opens"), "true");
    assert_eq!(value("pause_holds_and_releases"), "holds=[true] releases=1");
    assert_eq!(value("pause_esc_closes"), "true");
    assert_eq!(value("pause_esc_steps_back"), "true");
    assert!(!value("pause_save_refuses_a_path").is_empty());
    assert_eq!(value("pause_save_ok"), "'' saved=[\"slot one\"]");
    assert_eq!(value("pause_save_asks_to_overwrite"), "exists");
    assert_eq!(value("pause_save_overwrite"), "''");
    assert_eq!(
        value("pause_save_core_refusal"),
        "save refused: the core says no"
    );
    assert_eq!(
        value("pause_save_buttons"),
        "asked=true esc_back=true page=main"
    );
    assert_eq!(value("pause_bad_name_stays"), "page=save");
    assert_eq!(
        value("pause_load_rows"),
        "buttons=3 disabled=[false, true, true] load_disabled=true",
        "the refused and the unreadable save are greyed"
    );
    assert_eq!(value("pause_load_first_row_text"), "true");
    assert_eq!(value("pause_load_refusal_shown"), "true");
    assert_eq!(value("pause_load_selects"), "load_disabled=false");
    // The search box of a Load page.
    assert_eq!(value("search_has_focus"), "true", "typing needs no click");
    assert_eq!(
        value("search_typed"),
        "text=ENC rows=[\"Refused one\", \"beta\"]",
        "by area, whatever the case; a refused save still shows"
    );
    assert_eq!(value("search_words"), "[\"beta\"]");
    assert_eq!(value("search_esc_clears"), "page=load text='' rows=3");
    assert_eq!(value("search_none"), "rows=0 note=No saves match.");
    assert_eq!(
        value("search_drops_hidden_pick"),
        "selected='' load_disabled=true",
        "Load never loads a save the list no longer shows"
    );
    assert_eq!(value("search_enter_first_row"), "true");
    assert_eq!(value("search_down_skips_refused"), "true");
    assert_eq!(value("search_esc_empty_steps_back"), "main");
    assert_eq!(value("search_absent_without_saves"), "true");
    assert_eq!(value("search_death_rows"), "[\"alpha\"]");
    // Two-line save rows: Rename and Delete on every row, shown on the chosen one only, their keys
    // once under the list, the area and date on the line under the name.
    assert_eq!(
        value("manage_row_buttons"),
        "[\"alpha=2\", \"beta=2\", \"broken=2\"]"
    );
    assert_eq!(
        value("manage_shown_on_chosen"),
        "[\"alpha=true\", \"beta=false\"]"
    );
    assert_eq!(value("manage_row_detail"), "true");
    assert_eq!(value("manage_hints"), "1");
    // Thousands of saves: no limit, and rows are built as they are scrolled to.
    assert_eq!(value("long_list_opens_short"), "true");
    assert_eq!(value("long_list_grows"), "true");
    assert_eq!(value("long_list_scrolls_to_all"), "2500 last=true");
    assert_eq!(value("long_list_search"), "[\"save 2498\"]");
    assert_eq!(value("long_list_one_chosen"), "[\"save 0070\"]");
    assert_eq!(
        value("pause_failed_load"),
        "open=true page=load loads=[\"newest.cotsav\"] loaded=0",
        "a failed load keeps the menu and the world"
    );
    assert_eq!(
        value("pause_load"),
        "open=false loads=[\"newest.cotsav\", \"newest.cotsav\"] loaded=1"
    );
    assert_eq!(
        value("pause_quit_buttons"),
        "[\"Main menu\", \"Quit to desktop\", \"Cancel\"]"
    );
    assert_eq!(value("pause_menu_requested"), "menus=1 quits=0");
    assert_eq!(value("pause_quit_cancel"), "main");
    assert_eq!(value("pause_quit"), "quits=1");
    assert_eq!(value("pause_load_empty"), "1");
    assert_eq!(value("death_hidden_while_alive"), "true");
    assert_eq!(value("death_shown"), "true holds=[true] releases=1");
    assert_eq!(value("death_buttons"), "3 first=Load last save");
    assert_eq!(value("death_esc_keeps_it"), "true");
    assert_eq!(
        value("death_load_last"),
        "loads=[\"good.cotsav\"] loaded=1",
        "the newest save the build would load, not the refused one"
    );
    assert_eq!(value("death_list_rows"), "4");
    assert_eq!(
        value("death_failed_load"),
        "ok=false page=load shown=true loaded=1"
    );
    assert_eq!(value("death_esc_from_list"), "main");
    assert_eq!(value("death_quit_page"), "quit");
    assert_eq!(value("death_menu_requested"), "menus=1 quits=0");
    assert_eq!(value("death_quit_esc"), "main");
    assert_eq!(value("death_quit"), "quits=1");
    assert_eq!(value("death_hides_again"), "true holds=[true, false]");
    assert_eq!(
        value("death_no_save_greyed"),
        "true Load last save (no save to load)"
    );
    // The end of the game by kind (ADR-0050).
    assert_eq!(
        value("ending_hidden_while_going_on"),
        "death=false ending=false"
    );
    assert_eq!(
        value("ending_loss"),
        "death=true ending=false holds=[true]",
        "a loss shows the death screen and not the ending screen"
    );
    assert_eq!(
        value("ending_shown"),
        "death=false ending=true page=roll holds=[true]",
        "the campaign's end rolls the credits and the death screen stays away"
    );
    assert_eq!(value("ending_lines"), "2 Line one");
    assert_eq!(value("ending_rolls_up"), "page=roll moved=true");
    assert_eq!(value("ending_esc_skips"), "page=end");
    assert_eq!(
        value("ending_buttons"),
        "[\"Main menu\", \"Quit to desktop\"]"
    );
    assert_eq!(value("ending_esc_swallowed"), "page=end shown=true");
    assert_eq!(value("ending_actions"), "menus=1 quits=1");
    assert_eq!(value("ending_without_credits"), "page=end lines=0");
    assert_eq!(value("log_empty"), "'(nothing yet)' holds=[true]");
    assert_eq!(value("log_follows"), "2");
    assert_eq!(value("log_key_closes"), "true holds=[true, false]");
    assert_eq!(value("log_esc_closes"), "true");
    // The Graphics page: reached from Settings, a drop-down per choice row.
    assert_eq!(value("graphics_button"), "true");
    assert_eq!(
        value("settings_checkboxes"),
        "10", // autosave; party effects; companions' healing and buff items (the controls rows are on the Controls page); evolving menu hidden behind its feature flag
        "the graphics rows are on their own page"
    );
    assert_eq!(value("graphics_page"), "graphics");
    assert_eq!(value("graphics_controls"), "pickers=13 checkboxes=6"); // + Interface scale
    assert_eq!(
        value("graphics_defaults"),
        "preset=High effects=Full aa=MSAA 2x scale=100%"
    );
    assert_eq!(
        value("graphics_low"),
        "preset=Low effects=Low aa=Off scale=75% upscaler=Bilinear atlas=2048 probes=false",
        "choosing a preset moves the other drop-downs"
    );
    assert_eq!(value("graphics_value_stored"), "low/low");
    assert_eq!(
        value("graphics_fps_row"),
        "preset=Low show_fps=true",
        "a row outside the presets leaves the preset alone"
    );
    assert_eq!(value("graphics_custom"), "preset=Custom aa=MSAA 4x");
    assert_eq!(value("graphics_esc"), "settings=true then=main");
}

/// Writes a synthetic native save (a header and a few payload bytes, no world) named `name`
/// into `dir`, with the file's modification time `age` seconds after the epoch (bigger is
/// newer). A `schema` other than the build's makes the list refuse it.
fn write_title_save(dir: &Path, name: &str, schema: u32, age: u64) {
    use cotoroid_save::native::{FORMAT_VERSION, NativeHeader, NativeSave, PAYLOAD_ENCODING};
    let header = NativeHeader {
        format_version: FORMAT_VERSION,
        payload_encoding: PAYLOAD_ENCODING.into(),
        payload_compression: "zstd".into(),
        schema_version: schema,
        protocol_version: cotoroid_protocol::PROTOCOL_VERSION,
        writer: "test".into(),
        game: cotoroid_resources::GameId::K1,
        profile: "k1-patched".into(),
        content_fingerprint: "00".into(),
        module: cotoroid_core::synthetic::SYNTHETIC_MODULE.into(),
        area: cotoroid_core::synthetic::SYNTHETIC_AREA.into(),
        tick: 42,
        origin: cotoroid_core::world_save::RunOrigin::tool("synthetic"),
        kept_modules: Vec::new(),
        snapshot_hash: "11".into(),
        payload_bytes: 0,
        payload_sha256: String::new(),
        mod_set: None,
        character: None,
        parent: None,
        saved_at: None,
        play_seconds: None,
        thumbnail: None,
    };
    let path = dir.join(format!("{name}.cotsav"));
    NativeSave::new(header, vec![7; 40])
        .write(&path)
        .expect("write synthetic save");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open save");
    file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(age))
        .expect("set mtime");
}

/// The title scene (the main menu) in headless Godot with synthetic saves, configs and the
/// synthetic module: the items and their focus with no saves, with a loadable and a refused
/// save, and with no install; input safety and Esc; Settings and Load with no world; the
/// launch request of Continue and New Game; the shot table and the vista framing at five
/// window shapes, menu right and left; the backdrop kind with the evolving setting on,
/// off, without a cache and with the synthetic module; the pause menu's main-menu signal.
#[test]
fn godot_headless_title_menu_items_pages_launch_and_backdrop() {
    let Some(godot) = godot_or_skip("godot_headless_title_menu_items_pages_launch_and_backdrop")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    let saves = dir.path().join("saves");
    let empty = dir.path().join("saves-empty");
    std::fs::create_dir_all(&saves).expect("saves dir");
    std::fs::create_dir_all(&empty).expect("empty saves dir");
    write_title_save(
        &saves,
        "good",
        cotoroid_core::world_save::SAVE_SCHEMA_VERSION,
        1_000,
    );
    write_title_save(
        &saves,
        "refused",
        cotoroid_core::world_save::SAVE_SCHEMA_VERSION + 1,
        2_000,
    );
    let config = |name: &str, folder: &Path| {
        let path = dir.path().join(name);
        // TOML literal strings: no escapes in a Windows path.
        std::fs::write(
            &path,
            format!(
                "lab_root = '{}'\ncontent_profile = \"k1-patched\"\ncotoroid_saves = '{}'\n",
                dir.path().display(),
                folder.display()
            ),
        )
        .expect("config");
        path
    };
    let with_saves = config("with-saves.toml", &saves);
    let without = config("without-saves.toml", &empty);
    let settings = dir.path().join("settings.cfg");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/title_menu.tscn")
            .arg("--")
            .arg(format!("--settings={}", settings.display()))
            .arg(format!("--cfg-saves={}", with_saves.display()))
            .arg(format!("--cfg-empty={}", without.display()))
            .arg(format!("--fix-content={}", content.display()))
            .arg(format!("--fix-cache={}", cache.display()))
            .arg(format!(
                "--fix-module={}",
                cotoroid_core::synthetic::SYNTHETIC_MODULE
            )),
        Duration::from_secs(180),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "title_menu failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "title_menu", name);
    // Runs (ADR-0067): the lists group saves by run.
    for (name, want) in [
        (
            "runs_title_starts_at_list",
            r#"titles=["Alpha", "Beta", "Unsorted"] search=false"#,
        ),
        ("runs_title_manage_buttons", r#"["Alpha=2", "Unsorted=0"]"#),
        (
            "runs_title_esc_to_list",
            r#"page=load titles=["Alpha", "Beta", "Unsorted"]"#,
        ),
        ("runs_title_esc_leaves", r#"page=''"#),
        (
            "runs_title_delete_done",
            r#"deletes=["Alpha"] page=load titles=["Beta", "Unsorted"]"#,
        ),
        ("runs_title_one_run_left", r#"titles=["loose"]"#),
        ("runs_continue_names_run", r#"true"#),
    ] {
        assert_eq!(value(name), want, "{name}");
    }
    assert_eq!(value("evolving_default"), "true");
    // No saves: no Continue, New Game focused, Load greyed.
    assert_eq!(value("empty_items"), "new,load,settings,mods,movies,quit");
    assert_eq!(value("empty_focus"), "new");
    assert_eq!(value("empty_load"), "enabled=false sub=No saves yet");
    assert_eq!(value("empty_no_problem"), "true");
    assert_eq!(value("empty_backdrop"), "true");
    // The logo: the text title without a texture, the texture when the path is given.
    assert_eq!(
        value("logo_fallback"),
        "texture=false text=KNIGHTS OF THE OLD REPUBLIC"
    );
    assert_eq!(value("logo_png_saved"), "true");
    assert_eq!(value("logo_texture"), "texture=true text=");
    // The items start below the logo's picture, which ends at 7 of its 8 rows.
    assert_eq!(value("logo_clear"), "foot=0.875 clear=true");
    // A loadable (older) and a refused (newer) save: Continue loads the loadable one.
    assert_eq!(
        value("saves_items"),
        "continue,new,load,settings,mods,movies,quit"
    );
    assert_eq!(value("saves_focus"), "continue");
    assert_eq!(value("saves_continue"), "file=good.cotsav enabled=true");
    assert_eq!(value("saves_continue_sub"), "true");
    assert_eq!(value("saves_load"), "enabled=true");
    // No install: the menu opens with Continue, New Game and Load greyed and a doctor line.
    assert_eq!(
        value("noinst_enabled"),
        "continue=false new=false load=false settings=true quit=true"
    );
    assert_eq!(value("noinst_focus"), "settings");
    assert_eq!(value("noinst_line"), "problem=true doctor=true");
    assert_eq!(value("noinst_backdrop"), "plain");
    // The menu scene: blended skinned meshes draw solid (0 = TRANSPARENCY_DISABLED; the
    // unskinned and the additive ones keep 4 = ALPHA_DEPTH_PRE_PASS), and the smoke is the
    // model's own emitters, lifted, with no fog volume.
    assert_eq!(value("menu_solid_skins"), "1 body=0 glass=4 glow=4");
    assert_eq!(value("menu_smoke"), "1 lifted=true fog=0 volumetric=false");
    // The menu scene draws as the world does (modern_fx.gd tiers): fix-ups, modern blade, glow.
    assert_eq!(value("modern_fixups"), "1 additive=true");
    assert_eq!(value("modern_blade_t1"), "shader=true lights=1");
    assert_eq!(value("modern_env_t1"), "glow=true agx=true");
    assert_eq!(value("modern_blade_t0"), "shader=false lights=0");
    assert_eq!(value("modern_env_t0"), "glow=false");
    assert_eq!(value("modern_blade_back"), "shader=true lights=1");
    assert_eq!(value("modern_blade_freed"), "shader=false lights=0");
    // Input safety, wrap-around, Esc on the first page.
    assert_eq!(value("input_early_armed"), "false");
    assert_eq!(value("input_ignored_before_armed"), "continue");
    assert_eq!(value("input_armed"), "true");
    assert_eq!(value("input_down"), "new");
    assert_eq!(value("input_up_wraps"), "quit");
    assert_eq!(value("input_down_wraps"), "continue");
    assert_eq!(value("input_esc_first_page"), "page='' focus=continue");
    // Settings with no world, and the Load page.
    assert_eq!(value("settings_open"), "settings");
    assert_eq!(value("settings_rows"), "checkboxes=11 evolving=true"); // + automatic updates, test versions; + companions' healing and buff items
    assert_eq!(value("settings_esc"), "page='' focus=continue");
    assert_eq!(
        value("load_page"),
        "page=load buttons=2 disabled=[true, false]"
    );
    assert_eq!(value("load_search_focused"), "true");
    assert_eq!(value("load_search_rows"), "1");
    assert_eq!(value("load_esc"), "true");
    // The requests module.gd reads.
    let request = value("start_continue");
    assert!(
        request.contains("\"kind\": \"load\"")
            && request.contains("\"file\": \"good.cotsav\"")
            && request.contains("\"profile\": \"k1-patched\"")
            && request.ends_with("started=[\"load\"]"),
        "{request}"
    );
    let request = value("start_new");
    assert!(
        request.contains("\"kind\": \"new\"") && request.contains("\"module\": \"syn_mod\""),
        "{request}"
    );
    // The backdrop kind.
    assert_ne!(value("backdrop_on_without_cache"), "vista");
    let on = value("backdrop_on");
    assert!(
        on.starts_with("kind=vista rooms=") && on.ends_with(" shot=synthetic"),
        "{on}"
    );
    assert_eq!(
        value("backdrop_free_area"),
        "true edge=false",
        "the vista frames around the menu column and hides the menu scene's 4:3 edge"
    );
    assert_eq!(value("backdrop_menu_left"), "left=true column=true");
    // The shot table (title_shots.gd): region, longest prefix, none; broken shots dropped.
    assert_eq!(value("shots_find"), "planet,region,region,sewers,-,-");
    assert_eq!(value("shots_load"), "kept=1 missing=0");
    // Framing at 4:3, 16:10, 16:9, 21:9 and 32:9, menu right and left: the subject sits in
    // the middle of the part beside the menu and the horizontal field of view stays capped.
    for side in ["right", "left"] {
        let framing = value(&format!("framing_{side}"));
        assert_eq!(framing.split(' ').count(), 5, "{framing}");
        assert!(
            !framing.contains("OUT") && !framing.contains("-wide"),
            "{side}: {framing}"
        );
    }
    assert_eq!(
        value("backdrop_toggled_off"),
        "kind=plain setting=false",
        "the setting off on the Settings page changes the backdrop when it closes"
    );
    assert_eq!(value("backdrop_off"), "plain");
    assert_eq!(value("backdrop_no_save"), "plain");
    // launch.gd.
    assert_eq!(value("launch_none"), "false");
    assert_eq!(value("launch_has"), "true");
    assert_eq!(value("launch_taken"), "false");
    assert_eq!(value("launch_notice"), "Load failed: no then ''");
    assert_eq!(value("launch_start_args"), "true false true");
    assert_eq!(value("return_to_menu"), "menus=1");
}

/// The Mods page (`scripts/mods_page.gd`, opened from the main menu) in headless Godot against
/// the real `CotoroidMods` adapter, a synthetic mods folder of plain-folder mods and an empty
/// KEY file as the vanilla install (the smallest install the resource stack opens, so Apply
/// builds an empty asset cache). Everything is inside one temporary folder: the choose-a-folder
/// step and the folder dialog's settings, the list in name order, badges, the pending choice
/// and radio options, toggling, the up button and drops, the conflict check, a refresh that
/// finds a new mod, Apply with New Game and Load greyed while it runs, Apply needed appearing
/// and clearing, a readme, and Play with mods choosing the `k1-modded` profile or saying why not.
#[test]
fn godot_headless_mods_page_folder_list_options_refresh_apply_and_switch() {
    let Some(godot) =
        godot_or_skip("godot_headless_mods_page_folder_list_options_refresh_apply_and_switch")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let base = dir.path().join("base");
    std::fs::create_dir_all(&base).expect("base dir");
    let mut key = b"KEY V1  ".to_vec();
    for word in [0u32, 0, 64, 64, 0, 0] {
        key.extend_from_slice(&word.to_le_bytes());
    }
    key.resize(64, 0);
    std::fs::write(base.join("chitin.key"), key).expect("empty key");
    let settings = dir.path().join("settings.cfg");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/mods_page.tscn")
            .arg("--")
            .arg(format!("--work={}", dir.path().display()))
            .arg(format!("--settings={}", settings.display())),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "mods_page failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "mods_page", name);
    // The menu is armed with the start-up rescan finished or not, and the Mods item sits beside Settings.
    assert_eq!(value("armed_after_startup_scan"), "true");
    assert_eq!(value("title_items"), "new,load,settings,mods,movies,quit");
    // No folder: the choose-a-folder step, a native folder dialog for directories.
    assert_eq!(value("page_open"), "page=mods page_node=true");
    assert_eq!(
        value("no_folder"),
        "picker=true folder=not chosen apply_enabled=false"
    );
    assert_eq!(
        value("folder_dialog"),
        r#"{ "dir_mode": true, "filesystem": true, "native": true }"#
    );
    // A folder: the list by name, the choice that is pending, one shared file.
    assert_eq!(value("folder_chosen"), "picker=false folder_set=true");
    // Open folder: off without a folder, else it shows the chosen one.
    assert_eq!(value("open_folder_unchosen"), "disabled=true");
    assert_eq!(
        value("open_folder"),
        "Open folder disabled=false shown=[true]"
    );
    assert_eq!(
        value("list_by_name"),
        "001 alpha,002 beta,003 variants,004 gamma"
    );
    assert_eq!(value("list_enabled"), "true,true,false,true");
    assert_eq!(value("badge_variants"), "Needs choice");
    assert_eq!(value("badge_alpha"), "");
    assert_eq!(value("status_after_folder"), "Apply needed needed=true");
    assert_eq!(value("conflicts_after_folder"), "1");
    // A pending choice refuses enabling; a radio choice replaces the other.
    assert_eq!(value("needs_choice_refused"), "enabled=false says=true");
    assert_eq!(value("option_chosen"), "A=false,B=true");
    assert_eq!(value("badge_variants_after_choice"), "");
    assert_eq!(value("radio_replaces"), "A=true,B=false");
    assert_eq!(value("variants_enabled"), "true");
    // Toggling and reordering.
    assert_eq!(value("beta_off"), "false");
    assert_eq!(
        value("order_up"),
        "002 beta,001 alpha,003 variants,004 gamma"
    );
    assert_eq!(
        value("order_drop_after"),
        "002 beta,003 variants,001 alpha,004 gamma"
    );
    assert_eq!(
        value("order_drop_before"),
        "004 gamma,002 beta,003 variants,001 alpha"
    );
    assert_eq!(value("rows_drawn"), "true");
    assert_eq!(value("drag_data"), r#"{ "mod": "001 alpha" }"#);
    assert_eq!(value("can_drop_other"), "true");
    assert_eq!(value("cannot_drop_on_self"), "true");
    assert_eq!(value("conflicts_shown"), "count=1");
    // Refresh finds a new mod, first by name, marked New.
    assert_eq!(
        value("refresh_new"),
        "004 gamma,002 beta,003 variants,000 zero,001 alpha badges=New"
    );
    // Apply: the menu's New Game and Load are greyed while it runs, and Apply needed clears.
    assert_eq!(value("before_apply"), "needed=true status=Apply needed");
    assert_eq!(
        value("apply_busy"),
        "busy=true new_enabled=false load_enabled=false"
    );
    assert_eq!(value("close_refused_while_busy"), "page=mods");
    assert_eq!(
        value("after_apply"),
        "needed=false status=Applied busy=false new_enabled=true says=true"
    );
    assert_eq!(value("badge_zero_after_apply"), "");
    assert_eq!(value("cancel_when_idle_is_nothing"), "true");
    assert_eq!(value("stale_after_toggle"), "needed=true");
    assert_eq!(value("stale_cleared_by_undo"), "needed=false");
    // A readme is shown as plain text.
    assert_eq!(value("readme_button"), "true");
    assert_eq!(value("readme_text"), "Gamma readme line one.");
    // Play with mods: the applied set with its assets, or the configured content and a note.
    assert_eq!(value("profile_off"), "profile=''");
    assert_eq!(value("profile_on"), "profile='k1-modded' note=false");
    assert_eq!(value("profile_off_again"), "profile=''");
    assert_eq!(value("profile_on_unapplied"), "profile='' note=true");
    // A stale set is noted on the Mods item.
    assert_eq!(value("closed"), "page='' mods_sub=Apply needed");
    // The explanation step suggests a folder and creates nothing until it is confirmed; a release
    // build suggests a mods folder next to the executable.
    assert_eq!(
        value("suggestion"),
        "Suggested: <work>/mods/k1  (it does not exist yet; it is created only when you confirm) exists=false"
    );
    assert_eq!(value("release_default"), "<work>/game/mods/k1");
    assert_eq!(value("not_created_unasked"), "dev=false release=false");
    // The How mods work panel: open at first, remembered when closed, and the six notes.
    assert_eq!(value("howto_default"), "open=true lines=6");
    assert_eq!(value("howto_closed"), "open=false setting=false");
    assert_eq!(value("howto_remembered"), "open=false");
    assert_eq!(value("howto_reopened"), "open=true setting=true");
    // Confirming creates the suggested folder; empty, it says where to put mods.
    assert_eq!(value("suggested_confirmed"), "created=true picker=false");
    assert_eq!(
        value("empty_folder"),
        "Your mods folder is empty - put mod archives (.zip, .7z, .rar) in <work>/mods/k1, then press Refresh."
    );
    assert_eq!(value("empty_apply_enabled"), "false");
    // A slow scan shows the strip, the step with its count, bytes or time, and Cancel; the bar only
    // grows; the strip goes away at the end.
    assert_eq!(
        value("strip_at_start"),
        "job=refresh strip=true cancel=true"
    );
    assert_eq!(
        value("scan_steps"),
        "unpacking=true counted=true detail=true"
    );
    assert_eq!(value("scan_bar"), "monotonic=true max=true");
    assert_eq!(value("scan_ended"), "job='' strip=false names=true");
    assert_eq!(value("scan_message_clear"), "true");

    // The notice for mods that wait for the .7z/.rar tool.
    assert_eq!(value("unpacker_none"), "true");
    assert_eq!(
        value("unpacker_notice"),
        r#"first=true command=install it copied=["install it"]"#
    );
    assert_eq!(value("unpacker_no_command"), "true");
    assert_eq!(
        value("tool_missing"),
        r#"mods=["012 packed.7z"] notice=true"#
    );
    assert_eq!(value("tool_not_needed"), "notice=false");
    // Cancel in the middle of an unpacking: no partial directory, the page settles, a rescan works.
    assert_eq!(
        value("strip_starts_empty"),
        "strip=true step=Working detail='' fill=0.0"
    );
    assert_eq!(value("cancel_sees_unpacking"), "true");
    assert_eq!(value("cancelling_text"), "Cancelling...");
    assert_eq!(
        value("cancelled"),
        "job='' strip=false says=true partial=false"
    );
    assert_eq!(value("rescan_after_cancel"), "strip=false names=true");
    // Apply shows the same strip; the menu does not wait for the start-up scan.
    assert_eq!(value("apply_strip"), "strip=true cancel=true");
    assert_eq!(value("apply_steps"), "unpacking=true counted=true");
    assert_eq!(value("apply_ended"), "busy=false strip=false says=true");
    assert_eq!(value("apply_waits"), "job=refresh");
    assert_eq!(value("apply_follows"), "job=apply");
    assert_eq!(value("apply_followed"), "ok=true");
    // The first launch's last job has ended before the cache is cleared for the second (it
    // would unpack the archives again behind the start-up scan's back).
    assert_eq!(value("first_controller_idle"), "true");
    assert_eq!(value("armed_while_scanning"), "armed=true scanning=true");
    let startup = value("startup_line");
    assert!(
        startup.starts_with("Checking mods... (")
            && startup.contains("sub=Checking new_enabled=true"),
        "{startup}"
    );
    assert_eq!(value("page_adopts_scan"), "job=refresh strip=true");
    assert_eq!(
        value("scan_finished"),
        "scanning=false job='' strip=false names=7"
    );
    assert_eq!(value("after_scan"), "line='' sub=Apply needed");
    // Nothing was written outside the work folder: the settings file is the one in it.
    assert!(settings.starts_with(dir.path()));
}

/// The Graphics settings without a module: the table and its defaults, the
/// file round trip, the presets and what they mean, what is applied to the viewport and
/// to a lighting node, that command-line flags and debug keys win, and the FPS counter.
#[test]
fn godot_headless_graphics_settings_table_presets_apply_and_flags() {
    let Some(godot) =
        godot_or_skip("godot_headless_graphics_settings_table_presets_apply_and_flags")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/graphics_settings.tscn")
            // After `--` it is no flag of the engine.
            .args(["--", "--disable-vsync"]),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "graphics_settings failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("GRAPHICS_SETTINGS_OK"),
        "the smoke did not print GRAPHICS_SETTINGS_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("graphics_settings FAIL")
            && !out.text.contains("SCRIPT ERROR")
            && !out.text.contains("SHADER ERROR"),
        "a check failed or a script errored:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "graphics_settings", name);
    // As this test started it.
    assert_eq!(value("started_with"), "fps=true vsync=false window=false");
    assert_eq!(
        value("table"),
        "graphics=20 choices=13 bools=6 sliders=1 total=62" // + automatic updates and test versions (self-update), + companions' healing and buff items, + Interface scale (ui-scaling), + Autosave, + party effects, + Controls, mouse and stick sensitivity, invert look (action-camera), + Pause when a wheel opens (controller), + Show reticle (controls)
    );
    assert_eq!(value("defaults_are_high"), "true");
    assert_eq!(
        value("preset_low"),
        "fx=low probes=false surfaces=1 aa=off scale=75 up=bilinear atlas=2048"
    );
    assert_eq!(
        value("plan_low"),
        "msaa=0 aa=0 taa=false scale=0.75 mode=0 atlas=2048"
    );
    // FSR 1 (mode 1) at 75 % keeps High's MSAA 2x (1).
    assert_eq!(value("plan_fsr1"), "mode=1 msaa=1 scale=0.75");
    assert_eq!(value("lighting_low"), "fx=low probes=false surfaces=1");
    assert_eq!(
        value("sprites_dangly"),
        "sprites=false module=false dangly=false"
    );
    assert_eq!(value("flags_win"), "true");
    assert_eq!(value("fps_text"), "true");
}

/// The real scene on the synthetic module: Esc opens the pause menu only when no
/// panel took the key, the clock stands still while a menu is open, L opens the
/// message log, a save is made by bare name into a temporary saves folder, a
/// path is refused, and `--level-up=auto` switches the core's policy on.
#[test]
fn godot_headless_synthetic_module_pause_menu_log_and_level_up_switch() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) =
        godot_or_skip("godot_headless_synthetic_module_pause_menu_log_and_level_up_switch")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    // The saves go to a temporary lab, never to the player's folder.
    let lab = dir.path().join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_pause.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1", "--level-up=auto"])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(180),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "module_pause failed:\n{}", out.text);
    let value = |name: &str| smoke_value(&out, "pause_smoke", name);
    assert_eq!(value("level_up_auto"), "true");
    assert_eq!(value("hold"), "true");
    assert_eq!(value("esc_opens"), "true");
    assert_eq!(
        value("held_ticks"),
        "0",
        "the world is held while the menu is open"
    );
    assert_eq!(value("esc_closes"), "true");
    assert_eq!(value("running_again"), "true");
    assert_eq!(value("conversation"), "false");
    assert_eq!(
        value("inventory_first"),
        "shown=true closed=true menu=false",
        "an open panel closes first"
    );
    assert_eq!(value("esc_then_menu"), "true");
    assert_eq!(
        value("log_opens"),
        "open=true ticks_while_open=0 closed_by_esc=true menu=false"
    );
    assert!(
        value("name_refused").len() > 4,
        "a name with a path is refused in words"
    );
    assert_eq!(value("saved"), "''");
    assert_eq!(value("overwrite_asked"), "'exists'");
    assert_eq!(value("overwrite"), "''");
    let listed = value("listed_first");
    assert!(
        listed.starts_with("name_ok=true module_ok=true tick=") && listed.contains("tick_ok=true"),
        "{listed}"
    );
    assert_eq!(
        value("report_written"),
        "error='' zip=true save=true module_line=true os_line=true shot='' listed_same=true url=true",
        "a report writes its zip and leaves the run's saves alone"
    );
    assert!(
        value("load_refusal").starts_with("path_refused=true")
            && value("load_refusal").contains("missing_failed=true tick_same=true")
    );
    // (ADR-0067) The first save made the run; a default player has no name.
    assert_eq!(
        value("run_made"),
        "before='' quick_before=false run='Unnamed' file_in_run=true"
    );
    assert_eq!(
        value("run_renamed"),
        "ok=true current='Other name' saves=true rows=1"
    );
    assert_eq!(value("run_back"), "ok=true current='Unnamed'");
    // Each game's saves have a folder of their own, and the machine's
    // configuration may be set to either game.
    let temp_config = cotoroid_resources::config::resolve(
        None,
        &std::collections::BTreeMap::new(),
        None,
        &cotoroid_resources::CliOverrides {
            lab_root: Some(lab.to_string_lossy().into_owned()),
            ..cotoroid_resources::CliOverrides::default()
        },
    )
    .expect("configuration of the temporary lab");
    let saves = temp_config.saves_root.join("cotoroid");
    assert!(
        [saves.join("k1"), saves.join("k2")]
            .iter()
            .any(|d| d.join("Unnamed/s44b-smoke.cotsav").is_file()),
        "the save went to the configured folder: {}",
        saves.display()
    );
}

/// The real scene on a local K1CP install (skipped without it): the Endar
/// Spire opens on a cutscene, Esc still opens the pause menu and the clock
/// stands still, a save is made by bare name into a temporary saves folder,
/// listed from its header, and loaded by name; the restored world has the saved
/// tick and snapshot hash, the menus are rebuilt and `--level-up=auto` is on
/// again. Nothing is written to the player's saves folder.
#[test]
fn godot_headless_k1cp_pause_menu_saves_and_loads_by_name() {
    let Some(godot) = godot_or_skip("godot_headless_k1cp_pause_menu_saves_and_loads_by_name")
    else {
        return;
    };
    let Some(lab) = real_k1cp_lab() else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let saves = dir.path().join("saves");
    let config = dir.path().join("paths.toml");
    // TOML literal strings: no escapes in a Windows path.
    std::fs::write(
        &config,
        format!(
            "lab_root = '{}'\ncontent_profile = \"k1-patched\"\ncotoroid_saves = '{}'\n",
            lab.display(),
            saves.display()
        ),
    )
    .expect("config");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_pause.tscn")
            .arg("--")
            .args([
                "--profile=k1-patched",
                "--module=end_m01aa",
                "--hold-clock=1",
                "--level-up=auto",
                "--mute",
            ])
            .arg(format!("--config={}", config.display()))
            .arg(format!("--saves-dir={}", saves.display()))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(300),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "module_pause failed:\n{}", out.text);
    let value = |name: &str| smoke_value(&out, "pause_smoke", name);
    assert_eq!(value("level_up_auto"), "true");
    assert_eq!(value("esc_opens"), "true");
    assert_eq!(value("held_ticks"), "0");
    assert_eq!(value("esc_closes"), "true");
    assert_eq!(value("running_again"), "true");
    assert_eq!(value("saved"), "''");
    let listed = value("listed_first");
    assert!(
        listed.starts_with("name_ok=true module_ok=true")
            && listed.contains("tick_ok=true loadable=true reason_empty=true"),
        "{listed}"
    );
    assert_eq!(value("rows"), "1");
    assert_eq!(value("area_named"), "readable=true");
    assert!(
        value("load_refusal").starts_with("path_refused=true")
            && value("load_refusal").contains("missing_failed=true tick_same=true")
    );
    assert_eq!(
        value("loaded"),
        "ok=true tick_equal=true hash_equal=true menus_rebuilt=true menu_closed=true"
    );
    // The map panel and the mini-map were left behind on every load (two layers each time).
    assert_eq!(value("layers_kept"), "same=true");
    assert_eq!(value("level_up_after"), "true");
    assert_eq!(value("hold_after"), "true");
    assert_eq!(value("esc_after_load"), "true");
    // (ADR-0067) The first save made the run; a default player has no name.
    assert_eq!(
        value("run_made"),
        "before='' quick_before=false run='Unnamed' file_in_run=true"
    );
    assert_eq!(
        value("run_renamed"),
        "ok=true current='Other name' saves=true rows=1"
    );
    assert_eq!(value("run_back"), "ok=true current='Unnamed'");
    assert_eq!(
        value("run_folder_gone"),
        "saved=false words=true auto='' made_again=false after=true"
    );
    assert!(saves.join("Unnamed/s44b-smoke.cotsav").is_file());
}

// ---- Autosave (ADR-0058) ----

/// The autosave policy (scripts/autosave.gd) against K1CP: through a door to another module and
/// back, each arrival writes the next rotating file once the area has settled (`autosave 1`, then
/// `autosave 2`) into the configured saves folder, and nothing else is written. Headless runs
/// autosave only with `--autosave=1`.
#[test]
fn godot_headless_k1cp_autosave_on_area_entry() {
    let Some(godot) = godot_or_skip("godot_headless_k1cp_autosave_on_area_entry") else {
        return;
    };
    let Some(lab) = real_k1cp_lab() else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let saves = dir.path().join("saves");
    let config = dir.path().join("paths.toml");
    // TOML literal strings: no escapes in a Windows path.
    std::fs::write(
        &config,
        format!(
            "lab_root = '{}'\ncontent_profile = \"k1-patched\"\ncotoroid_saves = '{}'\n",
            lab.display(),
            saves.display()
        ),
    )
    .expect("config");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_change_profile.tscn")
            .arg("--")
            .args([
                "--profile=k1-patched",
                "--module=korr_m37aa",
                "--exit=korr_m36aa",
                "--back=1",
                "--autosave=1",
                "--autosave-wait=1200",
                "--mute",
            ])
            .arg(format!("--config={}", config.display()))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(600),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "module_change_profile failed:\n{}",
        out.text
    );
    let lines: Vec<&str> = out
        .text
        .lines()
        .filter(|l| l.starts_with("module_change_autosave:"))
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].contains("when=after written=autosave_1 before_change=0"),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].contains("when=back written=autosave_2 before_change=1"),
        "{}",
        lines[1]
    );
    let mut written: Vec<String> = std::fs::read_dir(saves.join("Unnamed"))
        .expect("the run's folder")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".cotsav"))
        .collect();
    written.sort();
    assert_eq!(written, ["autosave 1.cotsav", "autosave 2.cotsav"]);
}

// ---- the level-up wizard, the character sheet and the journal ----

/// The three screens' own logic against a stand-in world: the pick bookkeeping
/// (costs, rank caps, ability point, feat picks by kind, power picks, class change),
/// the steps, what Confirm and "Auto-fill the rest" send, a refusal that applies
/// nothing, the sheet's selector and mark, the journal's order, the keys, Esc and
/// the clock hold (no module, no content, no game files).
#[test]
fn godot_headless_player_screens_stand_in_world() {
    let Some(godot) = godot_or_skip("godot_headless_player_screens_stand_in_world") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/screens_smoke.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "screens_smoke failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "screens_smoke", name);
    // The pick bookkeeping.
    assert_eq!(value("draft_cap"), "true then false left=2");
    assert_eq!(value("draft_points"), "true true then false left=0");
    assert_eq!(value("draft_remove"), "true left=1 added=1");
    assert_eq!(value("draft_no_such_skill"), "false");
    assert_eq!(value("draft_ability"), "true then false left=0");
    assert_eq!(value("draft_ability_bad"), "false");
    assert_eq!(value("draft_feat_regular_only"), "true then false");
    assert_eq!(value("draft_feat_either_fits"), "true");
    assert_eq!(value("draft_feat_over"), "false");
    assert_eq!(value("draft_feat_bonus_then_either"), "true true");
    // A regular-only feat is sent first, then a bonus-only one, then an either-feat.
    assert_eq!(value("draft_feat_order"), "[12, 11]");
    assert_eq!(value("draft_feat_send_order"), "[10, 11]");
    assert_eq!(value("draft_power"), "true then false");
    assert_eq!(value("draft_power_swap"), "true true");
    assert_eq!(
        value("draft_class_resets"),
        "true skills=0 feats=0 powers=0 class=2"
    );
    assert_eq!(
        value("draft_send"),
        "id=true class=1 skills=[0, 2, 1, 1] feats=[10] powers=[21] abilities=[4, 1] fill=false actor_ok=true"
    );
    // The wizard.
    assert_eq!(value("wiz_new_classes_hidden_by_default"), "true");
    assert_eq!(value("wiz_closed_at_start"), "true");
    assert!(value("wiz_open_refused").starts_with("false holds=[] msg="));
    assert_eq!(value("wiz_not_in_conversation"), "false");
    assert_eq!(
        value("wiz_opens"),
        "true holds=[true] releases=1 page=class"
    );
    assert_eq!(value("wiz_open_twice"), "false");
    assert_eq!(
        value("wiz_pages"),
        r#"["class", "ability", "skills", "feats", "powers", "summary"]"#
    );
    assert_eq!(
        value("wiz_class_two_pages"),
        r#"["class", "ability", "summary"]"#
    );
    assert_eq!(value("wiz_ability_spent"), "left=0 plus_disabled=true");
    assert_eq!(value("wiz_skill_cap_button"), "disabled=true");
    assert_eq!(value("wiz_skill_points"), "left=0 plus_a_disabled=true");
    assert_eq!(value("wiz_skill_reset"), "added=0 left=4");
    assert_eq!(value("wiz_feat_second_regular_disabled"), "true");
    assert_eq!(value("wiz_power_other_disabled"), "true");
    // The detail pane under the lists: first row, hover, focus, and a toggle.
    assert_eq!(
        value("wiz_help_ability_gain"),
        "Another point: score 16, modifier +3: +1 melee attack, +1 melee damage."
    );
    assert_eq!(
        value("wiz_help_ability_first"),
        "key=ability:0 title=Strength"
    );
    assert_eq!(
        value("wiz_help_ability_hover"),
        "key=ability:3 title=Intelligence extra=Score 8, modifier -1. | Another point: score 9, no change yet. Score 10 raises the modifier to +0. | Used by: Skill A."
    );
    assert_eq!(
        value("wiz_help_feats_first"),
        "key=feat:10 title=Feat R1 body=Invented description of feat 10. / Second paragraph."
    );
    assert_eq!(
        value("wiz_help_feats_hover"),
        "key=feat:11 title=Feat Either extra=Requires: Feat R1."
    );
    assert_eq!(
        value("wiz_help_feats_focus"),
        "key=feat:12 title=Feat Bonus extra=Takes a bonus pick only."
    );
    assert_eq!(
        value("wiz_help_survives_toggle"),
        "key=feat:12 title=Feat Bonus picked=[12]"
    );
    assert_eq!(value("wiz_help_feats_still"), "key=feat:12 feats=[]");
    assert_eq!(
        value("wiz_help_powers"),
        "key=power:20 title=Power One extra=Force points: 1."
    );
    assert_eq!(
        value("wiz_help_power_hover"),
        "title=Power Two body=Invented description of power 21. extra=Force points: 2."
    );
    assert_eq!(value("wiz_back"), "feats feats=[10]");
    assert_eq!(value("wiz_summary_lists_picks"), "true");
    assert_eq!(
        value("wiz_feat_greyed"),
        "disabled=true text=Feat Grey  (needs Strength 14)",
        "a feat with a short number is listed, greyed, with the reason"
    );
    assert_eq!(
        value("wiz_confirm_blocked"),
        "disabled=true note=Spend every feat pick before confirming. sent=0",
        "Confirm waits while a feat pick can still be spent"
    );
    assert_eq!(
        value("wiz_confirm_unblocked"),
        "page=summary disabled=false note=false feats=[10, 12]"
    );
    assert_eq!(value("wiz_confirm_sent"), "calls=1 fill=false class=1");
    assert_eq!(value("wiz_waits_with_buttons_off"), "true");
    assert_eq!(
        value("wiz_refusal_shown"),
        "open=true page=summary msg=A skill pick is not allowed. (bad_skill) picks=1/2/1 taken=0",
        "a refusal is shown with the core's words and nothing is applied or lost"
    );
    assert_eq!(value("wiz_refusal_nothing_closed"), "true");
    assert_eq!(
        value("wiz_next_level"),
        "open=true page=class taken=[11] msg=Level 4 reached. Another level is waiting. picks=0"
    );
    assert_eq!(
        value("wiz_auto_fill"),
        "fill=true skills=[0, 1] feats=[] powers=[] abilities=[]",
        "auto-fill sends at once, with the picks so far"
    );
    assert_eq!(
        value("wiz_closes_after_the_last_level"),
        "open=false closed=[11] taken=[11, 11] holds=[true, false]"
    );
    assert_eq!(
        value("wiz_esc_closes"),
        "open=false calls_same=true holds_end=false"
    );
    assert_eq!(
        value("wiz_cancel_closes"),
        "open=false calls_same=true closed=3"
    );
    assert_eq!(value("wiz_nothing_to_choose"), r#"["summary"]"#);
    // The sheet and the mark.
    assert_eq!(value("sheet_key_is_c"), "true");
    assert_eq!(value("mark_shown"), "visible=true actor_ok=true");
    assert_eq!(value("mark_hidden_while_busy"), "true");
    assert_eq!(
        value("mark_opens_member"),
        "open=true actor_ok=true holds=[true] releases=1 mark_hidden=true"
    );
    for name in [
        "sheet_numbers",
        "sheet_names",
        "sheet_skill_feat_power",
        "sheet_alignment_and_saves",
        "sheet_key_closes",
        "sheet_esc_closes",
        "sheet_refreshes",
        "sheet_without_a_sheet",
        "sheet_pane_follows_scale",
    ] {
        assert_eq!(value(name), "true", "{name}");
    }
    assert_eq!(
        value("sheet_selector"),
        r#"buttons=2 texts=["Player *", "Companion (level up)"] disabled=[false, true]"#
    );
    assert_eq!(
        value("sheet_leader_no_level_up"),
        "actor_ok=true disabled=true"
    );
    assert_eq!(
        value("sheet_member_level_up"),
        "actor_ok=true disabled=false text=Level up (to level 3)"
    );
    assert_eq!(
        value("sheet_asks_for_the_wizard"),
        "open=false asked=[22] holds=[true, false]"
    );
    assert_eq!(value("sheet_not_in_conversation"), "false");
    assert_eq!(value("sheet_hold_balance"), "opens=4 closes=4");
    // The journal.
    assert_eq!(
        value("journal_order"),
        r#"["c_urgent", "a_going", "b_going", "u_unlisted", "z_done", "a_done"]"#,
        "going first, by priority then tag; the undefined quest last of them; then the finished"
    );
    assert_eq!(value("journal_key_is_j"), "true");
    assert_eq!(value("journal_opens"), "true holds=[true] releases=1");
    for name in [
        "journal_text",
        "journal_esc_closes",
        "journal_refreshes",
        "journal_empty",
    ] {
        assert_eq!(value(name), "true", "{name}");
    }
    assert_eq!(value("journal_not_in_conversation"), "false");
    assert!(value("journal_key_closes").starts_with("true holds=[true, false]"));
}

/// Writes the screens module (the synthetic module with the rules tables, a party
/// member with a class, a journal, and 1000 experience for the player and the member)
/// as loose content. Returns `(content, cache)`.
fn write_screens_module(dir: &Path) -> (PathBuf, PathBuf) {
    let (content, cache) = write_synthetic_module(dir);
    for (name, bytes) in screens_fixture::module(1000).files() {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    (content, cache)
}

/// The real scene on the synthetic module with the rules tables: the mark shows,
/// C opens the sheet and the clock stands still, the core refuses a bad pick, the
/// sheet's Level up button opens the wizard, a walked-through Confirm takes the
/// level (skill ranks and a power on the sheet), a party member is levelled through
/// the selector with "Auto-fill the rest", Esc closes a screen before the pause menu
/// opens, and J shows the journal.
#[test]
fn godot_headless_synthetic_module_level_up_sheet_and_journal() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) = godot_or_skip("godot_headless_synthetic_module_level_up_sheet_and_journal")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_screens_module(dir.path());
    // The saves (the pause menu is opened once) go to a temporary lab.
    let lab = dir.path().join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_screens.tscn")
            .arg("--")
            .args([
                "--no-model-sprites",
                "--hold-clock=1",
                "--pc-class=beta:1",
                "--pc-abilities=10,10,12,14,10,10",
            ])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "module_screens failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "screens_module", name);
    assert_eq!(value("party"), "members=2 pending=2");
    // A follower between the orbit camera and the leader takes no
    // click; seen from the side, beside the leader, it does.
    let follower = value("follower_pick");
    assert!(
        follower.ends_with("behind_member=false beside_member=true"),
        "follower pick: {follower}"
    );
    let gap: f64 = follower
        .strip_prefix("gap=")
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .expect("a gap");
    assert!(
        gap > 0.6,
        "the member stands apart from the leader: {follower}"
    );
    assert_eq!(value("mark"), "visible=true actor_is_leader=true");
    assert_eq!(
        value("sheet_opens"),
        "open=true actor_is_leader=true held_ticks=0 mark_hidden=true"
    );
    let refusal = value("refusal_via_adapter");
    assert!(
        refusal.starts_with(
            "state=refused reason=bad_ability sentence=true same_level=true same_hp=true"
        ),
        "{refusal}"
    );
    // Beta could add a second class at this level, but new classes are hidden
    // so the first step is the skills.
    assert_eq!(
        value("wizard_opens"),
        "wizard=true sheet_shut=true actor_ok=true page=skills"
    );
    let levelled = value("player_levelled");
    assert!(
        levelled.starts_with("level=1->2 pending=0 sheet_back=true actor_ok=true skills_picked=1"),
        "{levelled}"
    );
    assert!(levelled.ends_with("ticks=0"), "no tick passed: {levelled}");
    assert_eq!(value("player_picks_taken"), "skills_ok=true powers_ok=true");
    assert_eq!(
        value("member_levelled"),
        "wizard_for_member=true level=1->2 pending=0 sheet_back=true actor_ok=true"
    );
    assert_eq!(value("esc_closes_sheet"), "sheet_shut=true pause=false");
    assert_eq!(value("mark_gone"), "true");
    assert_eq!(value("hold_released"), "ticks_run_again=true");
    let journal = value("journal");
    assert!(
        journal.starts_with("open=true entries=2 order=[\"syn_quest_a\", \"syn_quest_b\"]"),
        "{journal}"
    );
    assert!(
        journal.contains("Quest A|embedded ten") && journal.contains("Quest B|embedded one"),
        "{journal}"
    );
    assert_eq!(
        value("esc_priority"),
        "journal_shut=true menu_after_first=false menu_after_second=true"
    );
}

/// The player after the automatic level, as the headless Godot run prints it and as
/// the adapter's own sheet reads: the hash of the saved state at that tick, and the
/// numbers of the sheet.
fn k1cp_reference(
    config: &Path,
    lab: &Path,
    ticks: u64,
    automatic: bool,
) -> (String, cotoroid_protocol::CharacterSheetView) {
    use cotoroid_godot::session::open_profile_module;
    use cotoroid_godot::stepper::{LevelUpOutcome, Stepper, StepperConfig};
    use cotoroid_protocol::LevelUpChoices;

    let session = open_profile_module(
        Some(config),
        lab,
        "k1-patched",
        "end_m01aa",
        0,
        &cotoroid_core::PlayerSpec::default(),
        &[],
    )
    .expect("open end_m01aa");
    let mut s = Stepper::with_world(session.world, StepperConfig::new(0));
    // (ADR-0056) What the module scene's settings send to a new world: the
    // player-facing default, Smart party tactics.
    s.set_party_tactics(cotoroid_protocol::PartyTactics::Smart);
    assert!(s.schedule_force_experience(50, 1000));
    if automatic {
        s.set_level_up_automatic(true);
    }
    let dt = 1.0 / f64::from(cotoroid_core::TICK_RATE_HZ);
    while s.tick().0 < ticks {
        s.advance(dt);
    }
    let player = s.player_id().expect("a player");
    if !automatic {
        // What an open screen does: the clock held, the level applied between ticks.
        s.set_hold_clock_for_screens(true);
        s.set_inventory_open(true);
        let id = s.level_up(
            player,
            LevelUpChoices {
                fill_automatic: true,
                ..LevelUpChoices::default()
            },
        );
        s.advance(dt);
        assert_eq!(s.level_up_outcome(id), LevelUpOutcome::Taken);
        assert_eq!(s.tick().0, ticks, "held: no tick passed");
    }
    (
        s.saved_state_hash().expect("a state hash"),
        s.character_sheet(player).expect("a sheet"),
    )
}

/// The real scene on a local K1CP install (skipped without it): in `end_m01aa`
/// the player is given experience for level 2 at tick 50, the clock is held as an
/// open screen holds it, the options are read through the adapter, and the level is
/// taken through the adapter with only "auto-fill" (`fill_automatic`, no pick). The
/// saved state at that tick equals the same run with the CLI's automatic policy
/// (`--level-up auto`, the level taken at the end of tick 50 instead of between
/// ticks at the held tick) and the same run through the Rust adapter alone.
/// Hash comparison, plainly: the determinism hash of the whole run covers every
/// event, and the command run has a `CommandResult` and `automatic: false` where
/// the policy run has none, so those two hashes are not comparable; the saved-state
/// hash (the one a Cotoroid save carries) is, and it is equal.
#[test]
fn godot_headless_k1cp_level_up_through_the_adapter_equals_the_automatic_policy() {
    let Some(godot) = godot_or_skip(
        "godot_headless_k1cp_level_up_through_the_adapter_equals_the_automatic_policy",
    ) else {
        return;
    };
    let Some(lab) = real_k1cp_lab() else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let saves = dir.path().join("saves");
    let config = dir.path().join("paths.toml");
    // TOML literal strings: no escapes in a Windows path.
    std::fs::write(
        &config,
        format!(
            "lab_root = '{}'\ncontent_profile = \"k1-patched\"\ncotoroid_saves = '{}'\n",
            lab.display(),
            saves.display()
        ),
    )
    .expect("config");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_screens.tscn")
            .arg("--")
            .args([
                "--profile=k1-patched",
                "--module=end_m01aa",
                "--hold-clock=1",
                "--mute",
                "--force-xp=50:1000",
            ])
            .arg(format!("--config={}", config.display()))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(300),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "module_screens failed:\n{}", out.text);
    let value = |name: &str| smoke_value(&out, "screens_module", name);
    assert_eq!(value("k1cp_party"), "members=1 forced=1000");
    // Counts only (no names): a level is pending, the options list classes, skills,
    // feats and powers, and every skill of the options carries a resolved name.
    let pending = value("k1cp_pending");
    assert!(pending.starts_with("level=1 pending=2"), "{pending}");
    let options = value("k1cp_options");
    assert!(
        options.starts_with("level=1 new_level=2 ability_points=0"),
        "{options}"
    );
    let number = |text: &str, key: &str| -> u64 {
        text.split_whitespace()
            .find_map(|w| w.strip_prefix(&format!("{key}=")))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("no `{key}=` in `{text}`"))
    };
    assert!(number(&options, "classes") >= 1);
    assert!(number(&options, "skills") > 0 && number(&options, "feats") > 0);
    assert_eq!(
        number(&options, "skills"),
        number(&options, "skills_named"),
        "every skill row of the options has its name from the talk table"
    );
    let level = value("k1cp_level");
    assert!(level.starts_with("state=accepted tick="), "{level}");
    assert_eq!(
        level
            .split_whitespace()
            .find(|w| w.starts_with("held_tick="))
            .unwrap(),
        "held_tick=true",
        "the level was taken at the held tick"
    );
    assert_eq!(number(&level, "level"), 2);
    assert_eq!(number(&level, "pending"), 0);
    let tick = number(&level, "tick");
    let godot_hash = level
        .split_whitespace()
        .find_map(|w| w.strip_prefix("hash="))
        .expect("a hash")
        .to_owned();
    // The same state through the Rust adapter alone, and through the automatic
    // policy (the level taken at the end of tick 50), both read at the same tick.
    let (command_hash, command_sheet) = k1cp_reference(&config, &lab, tick, false);
    let (policy_hash, policy_sheet) = k1cp_reference(&config, &lab, tick, true);
    assert_eq!(
        godot_hash, command_hash,
        "headless Godot equals the adapter at tick {tick}"
    );
    assert_eq!(
        command_hash, policy_hash,
        "auto-fill through the adapter equals the automatic policy at tick {tick}"
    );
    assert_eq!(command_sheet, policy_sheet);
    // And the numbers Godot printed are the sheet's.
    assert_eq!(
        number(&level, "max_hp"),
        u64::try_from(command_sheet.max_hit_points).unwrap()
    );
    assert_eq!(
        number(&level, "max_fp"),
        u64::try_from(command_sheet.max_force_points).unwrap()
    );
    assert_eq!(number(&level, "feats"), command_sheet.feats.len() as u64);
    assert_eq!(number(&level, "powers"), command_sheet.powers.len() as u64);
    assert_eq!(
        number(&level, "skill_ranks"),
        u64::try_from(command_sheet.skills.iter().map(|s| s.ranks).sum::<i32>()).unwrap()
    );
}

/// A clip of a gear model: its name, its length and, for a blade clip, the scale
/// at its start and at its end.
type GearClip = (&'static str, f32, Option<(f32, f32)>);

/// A synthetic gear model: a quad, the named hook nodes (dummies at the
/// origin) and, for `clips`, a `blade` node whose scale each clip animates
/// from the first to the second value over its length (`None`: a clip with no
/// tracks; a length of 0 gives a one-key clip, as the original `powered`
/// and `off`).
fn gear_model(name: &str, hooks: &[&str], clips: &[GearClip]) -> (Vec<u8>, Vec<u8>) {
    use cotoroid_formats::mdl::synthetic::{
        SynAnimation, SynController, SynKind, SynMesh, SynNode, SyntheticModel,
    };

    let mut m = SyntheticModel::new(name);
    let mut geo = SynNode::dummy("geo", Some(0));
    geo.kind = SynKind::TriMesh(SynMesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [0.1, 0.0, 0.0],
            [0.1, 0.1, 0.0],
            [0.0, 0.1, 0.0],
        ],
        normals: Some(vec![[0.0, 0.0, 1.0]; 4]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2], [0, 2, 3]],
        bitmap: String::new(),
        lightmap: String::new(),
        render: true,
    });
    m.add(geo);
    for hook in hooks {
        m.add(SynNode::dummy(hook, Some(0)));
    }
    if !clips.is_empty() {
        m.add(SynNode::dummy("blade", Some(0)));
    }
    for &(clip, length, scale) in clips {
        let mut nodes = vec![(name.to_owned(), None, Vec::new())];
        if let Some((from, to)) = scale {
            let (times, values) = if length > 0.0 {
                (vec![0.0, length], vec![from, to])
            } else {
                (vec![0.0], vec![to])
            };
            nodes.push((
                "blade".to_owned(),
                Some(0),
                vec![SynController {
                    type_id: 36,
                    column_count: 1,
                    times,
                    values,
                }],
            ));
        }
        m.animations.push(SynAnimation {
            name: clip.to_owned(),
            length,
            transition: 0.0,
            root: name.to_owned(),
            events: Vec::new(),
            nodes,
        });
    }
    m.build()
}

/// The synthetic module with gear. The creature (`SYN_CREATURE`) has a split
/// body with a head that has a `GoggleHook` node (spelt in mixed case), wears a mask
/// (`syn_mask_001`) and holds a weapon (`w_syn_blade_001`) whose model has
/// the blade clips: `powerup` (0.8 s, scale 0.01 to 1), `powerdown` (0.4 s,
/// back), and the 0-length `powered` and `off`. The player (`--pc-appearance=2`)
/// has a head without the hook. A second mask model, `syn_mask_002`, is in the
/// cache for a name change. Returns `(content, cache)`.
fn write_gear_module(dir: &Path) -> (PathBuf, PathBuf) {
    use cotoroid_assets::model::{ModelOptions, convert_model};
    use cotoroid_formats::gff::{FileType, Gff, ResRef, Struct, Value};
    use cotoroid_formats::mdl::Mdl;
    use cotoroid_formats::twoda::TwoDa;

    let (content, cache) = write_synthetic_module(dir);
    let table = |columns: &[&str], rows: &[&[&str]]| {
        let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
        for row in rows {
            t.push_row(
                row.iter()
                    .map(|c| (*c != "****").then(|| (*c).to_owned()))
                    .collect(),
            );
        }
        t.to_binary().expect("2da")
    };
    let write = |name: &str, bytes: &[u8]| std::fs::write(content.join(name), bytes).expect(name);
    write(
        "appearance.2da",
        &table(
            &["label", "modeltype", "race", "modela", "normalhead"],
            &[
                &["syn", "F", "syn_mc", "****", "****"],
                &["synb", "b", "syn_mc", "syn_body", "0"],
                &["synp", "b", "syn_mc", "syn_body", "1"],
            ],
        ),
    );
    write(
        "heads.2da",
        &table(
            &["label", "head"],
            &[&["hooked", "syn_head"], &["bare", "syn_head_bare"]],
        ),
    );
    write(
        "baseitems.2da",
        &table(
            &["label", "equipableslots", "itemclass"],
            &[
                &["syn_mask", "0x1", "syn_mask"],
                &["syn_blade", "0x10", "w_syn_blade"],
            ],
        ),
    );
    write(
        "animations.2da",
        &table(
            &["name", "hideequippeditems"],
            &[&["pause1", "0"], &["syn_work", "1"], &["syn_more", "1"]],
        ),
    );
    let uti = |resref: &str, base: i32| {
        let mut g = Gff::new(FileType(*b"UTI "));
        g.root
            .push("TemplateResRef", Value::ResRef(ResRef::new(resref)));
        g.root.push("BaseItem", Value::Int(base));
        g.root.push("StackSize", Value::Word(1));
        g.root.push("ModelVariation", Value::Byte(1));
        g.root
            .push("Tag", Value::ExoString(resref.to_ascii_uppercase()));
        g.to_bytes().expect("uti")
    };
    write("syn_mask.uti", &uti("syn_mask", 0));
    write("syn_blade.uti", &uti("syn_blade", 1));
    // The creature: the split body, a mask in the head slot (flag 1) and the
    // weapon in the right hand (flag 16).
    let utc_path = content.join("syn_c.utc");
    let mut utc = Gff::parse(&std::fs::read(&utc_path).expect("read utc")).expect("utc parses");
    for field in &mut utc.root.fields {
        if field.label == "Appearance_Type" {
            field.value = Value::Word(1);
        }
    }
    let equipped = |flag: u32, resref: &str| {
        let mut s = Struct::new(flag);
        s.push("EquippedRes", Value::ResRef(ResRef::new(resref)));
        s
    };
    utc.root.push(
        "Equip_ItemList",
        Value::List(vec![equipped(1, "syn_mask"), equipped(16, "syn_blade")]),
    );
    write("syn_c.utc", &utc.to_bytes().expect("utc"));
    // The items load needs the script tables.
    write(
        "nwscript.nss",
        include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss"),
    );

    let saber_clips: &[GearClip] = &[
        ("powerup", 0.8, Some((0.01, 1.0))),
        ("powerdown", 0.4, Some((1.0, 0.01))),
        ("powered", 0.0, None),
        ("off", 0.0, Some((0.0, 0.01))),
    ];
    let mut index: serde_json::Value =
        serde_json::from_slice(&std::fs::read(cache.join("index.json")).expect("read index"))
            .expect("index parses");
    // (model, hooks, clips, whether the content has it too: the core checks
    // that bodies and heads exist there)
    type Spec<'a> = (&'a str, &'a [&'a str], &'a [GearClip], bool);
    let models: &[Spec<'_>] = &[
        ("syn_body", &["rhand", "lhand", "HeadHook"], &[], true),
        ("syn_head", &["GoggleHook"], &[], true),
        ("syn_head_bare", &[], &[], true),
        ("syn_mask_001", &[], &[], false),
        ("syn_mask_002", &[], &[], false),
        ("w_syn_blade_001", &[], saber_clips, false),
    ];
    for (name, hooks, clips, in_content) in models {
        let (mdl, mdx) = gear_model(name, hooks, clips);
        if *in_content {
            std::fs::write(content.join(format!("{name}.mdl")), &mdl).expect("write mdl");
            std::fs::write(content.join(format!("{name}.mdx")), &mdx).expect("write mdx");
        }
        let parsed = Mdl::parse(&mdl, &mdx).expect("gear model parses");
        let out = convert_model(&parsed, &ModelOptions::default()).expect("convert");
        let rel = format!("models/{name}.glb");
        std::fs::write(cache.join(&rel), &out.glb).expect("write glb");
        index["models"][*name] = serde_json::json!({ "file": rel });
    }
    std::fs::write(
        cache.join("index.json"),
        serde_json::to_vec_pretty(&index).expect("index json"),
    )
    .expect("write index");
    (content, cache)
}

/// Head gear and lit blades: the mask of the head
/// slot hangs at the head's `gogglehook` (any case) beside the head and is
/// rebuilt, hidden and removed with the slot; a head without the hook and a
/// model the cache lacks are skipped and counted; a weapon with `powerup` and
/// `powerdown` clips is a saber, found by its clips, lit by combat (powerup on
/// the rising edge, powerdown on the falling edge, a reversal at the matching
/// fraction, frozen by the clock hold) and built at the end pose of the state
/// it is built in.
#[test]
fn godot_headless_module_script_hangs_masks_and_lights_saber_blades_in_combat() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) =
        godot_or_skip("godot_headless_module_script_hangs_masks_and_lights_saber_blades_in_combat")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_gear_module(dir.path());
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_gear.tscn")
            .arg("--")
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .arg("--pc-appearance=2"),
        Duration::from_secs(180),
    );
    println!("{}", out.text);
    let has = |expected: &str| out.text.lines().any(|l| l.trim() == expected);
    let checks = [
        "core_names_the_gear",
        "combat_flag_is_exposed",
        "weapons_draw_on_the_players_word",
        "and_are_put_away",
        "head_gear_hidden_is_stubbed_false",
        "mask_attached",
        "mask_on_gogglehook",
        "mask_beside_the_head",
        "saber_found_by_clips",
        "mask_is_not_a_saber",
        "built_dark",
        "rising_edge_plays_powerup",
        "lit_at_the_end_of_powerup",
        "falling_edge_plays_powerdown",
        "dark_at_the_end_of_powerdown",
        "reversal_has_no_jump",
        "reversal_ends_dark",
        "held_clock_freezes_the_blade",
        "released_clock_goes_on",
        "lit_again_after_the_hold",
        "rebuilt_weapon_is_new",
        "built_lit_starts_at_the_end",
        "rebuilt_weapon_goes_dark",
        "a_hiding_clip_empties_the_hand",
        "the_next_hiding_clip_keeps_it_empty",
        "a_weapon_attached_meanwhile_stays_unseen",
        "the_next_clip_gives_it_back",
        "a_thrown_weapon_waits_for_both",
        "head_gear_hides",
        "head_gear_shows_again",
        "rebuilt_on_a_new_name",
        "removed_on_unequip",
        "missing_model_is_skipped_and_counted",
        "player_head_has_no_hook",
        "head_without_hook_is_skipped_and_counted",
        "skip_is_counted_once",
        "fixups_make_glows_additive",
    ];
    for check in checks {
        assert!(
            has(&format!("gear_smoke: {check}=true")),
            "{check} (exit {:?})",
            out.status
        );
    }
    assert!(
        has(&format!("gear_smoke: done checks={}", checks.len())),
        "all {} checks ran",
        checks.len()
    );
}

// ---- skipping a cutscene and the Settings screen ----

/// The synthetic module whose creature starts a conversation at load: four spoken lines
/// (the first three have a script that opens a journal entry, the three single empty
/// replies between them continue by themselves) and then a menu of two replies.
/// `skippable` is the file's root flag. Returns `(content, cache)`.
fn write_skip_module(dir: &Path, skippable: bool) -> (PathBuf, PathBuf) {
    use cotoroid_formats::gff::ResRef;
    use dialogue_common::{embedded, entry, link, module_with, reply};
    use scripts_common::{E, d, s};

    let (content, cache) = write_synthetic_module(dir);
    let line = |n: u32| {
        embedded(&format!(
            "Synthetic line number {n}: a long enough sentence that it is spoken for several \
             seconds before the line ends by itself and the next one begins, so a skip is a \
             real change."
        ))
    };
    let mut entries = vec![
        entry(line(1), vec![link(0)]),
        entry(line(2), vec![link(1)]),
        entry(line(3), vec![link(2)]),
        entry(line(4), vec![link(3), link(4)]),
        entry(embedded("Goodbye."), vec![]),
    ];
    for (i, script) in ["syn_e0", "syn_e1", "syn_e2"].iter().enumerate() {
        entries[i].script = Some(ResRef::new(script));
    }
    let replies = vec![
        reply(None, vec![link(1)]),
        reply(None, vec![link(2)]),
        reply(None, vec![link(3)]),
        reply(embedded("Yes."), vec![link(4)]),
        reply(embedded("No."), vec![]),
    ];
    let mut dlg = dialogue_common::conversation(entries, replies, vec![link(0)]);
    dlg.header.skippable = Some(u8::from(skippable));
    let mut m = module_with(&dlg);
    m.file("global.jrl", screens_fixture::jrl_bytes());
    let journal = |tag: &str, state: i32| {
        vec![d(
            "AddJournalQuestEntry",
            vec![s(tag), E::I(state), E::I(0)],
        )]
    };
    m.script("syn_e0", journal("Syn_Quest_A", 10));
    m.script("syn_e1", journal("syn_quest_b", 1));
    m.script("syn_e2", journal("Syn_Quest_A", 20));
    for (name, bytes) in m.files() {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    (content, cache)
}

fn skip_run(godot: &Path, dir: &Path, skippable: bool, mode: &str) -> (common::Output, PathBuf) {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let sub = dir.join(mode);
    std::fs::create_dir_all(&sub).expect("run dir");
    let (content, cache) = write_skip_module(&sub, skippable);
    let settings = sub.join("settings.cfg");
    // The saves (the pause menu is opened) go to a temporary lab.
    let lab = sub.join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let out = run(
        common::godot_command(godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/cutscene_skip.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1", "--mute"])
            .arg(format!("--mode={mode}"))
            .arg(format!("--settings={}", settings.display()))
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "cutscene_skip {mode} failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error ({mode}):\n{}",
        out.text
    );
    (out, settings)
}

/// A skippable synthetic conversation (four lines, then a reply menu): the first Esc
/// shows "Press Esc again to skip" and skips nothing, the prompt goes after the two
/// seconds, an Esc after that is a first Esc again, and an Esc inside the window sends
/// SkipNode for each line until the menu appears. The world ends as after pressing
/// Space on each line (same node, replies and journal). The same conversation marked
/// unskippable: no prompt, Esc opens the pause menu, Space and Enter skip nothing; the
/// Settings page's "Allow skipping every cutscene" writes the settings file and applies
/// the host option, after which Esc twice skips it to the same state; the file reads
/// back, and a corrupt file, a wrong-typed value and a missing file give the defaults.
#[test]
fn godot_headless_synthetic_cutscene_skip_settings_and_unskippable_conversation() {
    let Some(godot) = godot_or_skip(
        "godot_headless_synthetic_cutscene_skip_settings_and_unskippable_conversation",
    ) else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");

    // Skippable: Esc once, the window, Esc twice.
    let (skip, _) = skip_run(&godot, dir.path(), true, "skip");
    let v = |name: &str| smoke_value(&skip, "skip_smoke", name);
    assert_eq!(
        v("started"),
        "active=true awaiting=false can_skip=true replies=1"
    );
    assert_eq!(v("host_option"), "false");
    assert_eq!(
        v("first_esc"),
        "prompt=true text='Press Esc again to skip' skipping=false menu=false node_same=true"
    );
    assert_eq!(v("inside_window"), "prompt=true node_same=true");
    assert_eq!(
        v("window_expired"),
        "prompt=false node_same=true still_speaking=true"
    );
    assert_eq!(
        v("esc_after_window"),
        "prompt=true skipping=false node_same=true"
    );
    let skipped = v("skip");
    assert!(
        skipped.starts_with("was_skipping=true lines=4 stopped=menu awaiting=true ticks="),
        "{skipped}"
    );
    assert!(
        skipped.ends_with("menu=false prompt=false"),
        "no pause menu, no prompt: {skipped}"
    );
    let ticks: u64 = skipped
        .split("ticks=")
        .nth(1)
        .and_then(|t| t.split_whitespace().next())
        .and_then(|t| t.parse().ok())
        .expect("ticks");
    assert!(ticks < 40, "four lines skipped in a few ticks, not {ticks}");
    let final_skip = v("final");
    assert!(
        final_skip.starts_with("node=4 awaiting=true replies=2 journal="),
        "{final_skip}"
    );
    // Every skipped node's script ran: both quests are in the journal.
    assert!(
        {
            let l = final_skip.to_lowercase();
            l.contains("syn_quest_a") && l.contains("syn_quest_b")
        },
        "{final_skip}"
    );

    // The same conversation, Space on each line.
    let (space, _) = skip_run(&godot, dir.path(), true, "space");
    let sv = |name: &str| smoke_value(&space, "skip_smoke", name);
    assert_eq!(sv("space_presses"), "4");
    assert_eq!(sv("pause_menu"), "false");
    assert_eq!(
        sv("final"),
        final_skip,
        "Esc twice ends as Space on each line"
    );

    // Unskippable, then the setting turns skipping on.
    let (locked, settings) = skip_run(&godot, dir.path(), false, "unskippable");
    let uv = |name: &str| smoke_value(&locked, "skip_smoke", name);
    assert_eq!(
        uv("started"),
        "active=true awaiting=false can_skip=false replies=1"
    );
    assert_eq!(uv("esc_unskippable"), "prompt=false menu=true");
    assert_eq!(uv("esc_closes"), "true");
    assert_eq!(uv("space_enter"), "node_same=true");
    assert_eq!(
        uv("esc_twice_nothing"),
        "menu_first=true node_same=true skipping=false lines=0"
    );
    assert_eq!(uv("file_before"), "false");
    assert_eq!(uv("settings_button"), "true");
    assert_eq!(uv("settings_page"), "settings");
    assert_eq!(uv("checkboxes"), "10"); // automatic updates, test versions, companions' healing and buff items, cutscenes, autosave, (62a) minigames, status looks, party effects, terminal typewriter (evolving menu hidden behind its feature flag)
    assert_eq!(uv("box_text"), "Allow skipping every cutscene");
    assert_eq!(uv("box_initial"), "pressed=false option=false");
    assert_eq!(uv("toggled_on"), "option=true file=true value=true");
    assert_eq!(uv("esc_from_settings"), "main");
    assert_eq!(uv("menu_closed"), "true");
    assert_eq!(uv("can_skip_now"), "true");
    let skipped = uv("skip");
    assert!(
        skipped.starts_with("was_skipping=true lines=4 stopped=menu awaiting=true ticks="),
        "{skipped}"
    );
    assert_eq!(
        uv("final"),
        final_skip,
        "the option skips it to the same state"
    );
    assert_eq!(uv("round_trip"), "read=true value=true problem=''");
    assert_eq!(
        uv("file_text"),
        "[gameplay]||difficulty=\"normal\"|party_tactics=\"smart\"|enemy_tactics=\"classic\"|companion_healing_items=true|companion_buff_items=true||[cutscenes]||skip_all=true||[controls]||style=\"mouse_look\"|mouse_sensitivity=50|stick_sensitivity=50|invert_look=false|show_reticle=true||[saves]||autosave=true||[minigames]||stand_in=false|aim_sensitivity=0.1||[display]||status_looks=true|party_effects=true|evolving_menu=true|startup_movies=\"first\"||[updates]||auto=true|prereleases=false||[dialogue]||text_scale=1.0|panel_opacity=0.86|input_lock=0.35|typewriter=true||[combat]||pause_sighted=true|pause_order_failed=false|pause_member_low=false|pause_target_dead=false|pause_queue_empty=false|pause_every_round=false|pause_wheel=true|show_odds=true|hints=true|auto_next=true|item_mode=\"free\"|"
    );
    assert_eq!(uv("corrupt"), "read=false value=false problem=true");
    assert_eq!(uv("wrong_type"), "read=true value=false");
    // A file from a build that still had the community patch check keeps loading.
    assert_eq!(uv("old_key"), "read=true value=true problem=''");
    assert_eq!(uv("missing"), "read=false value=false problem=''");
    // The smoke deleted its settings file at the end; nothing else wrote one.
    assert!(!settings.exists());
}

/// One `controls_smoke.tscn` run on the synthetic module (`play` and `restart` modes),
/// with the settings file at `settings` and the saves in a temporary lab.
fn controls_run(godot: &Path, dir: &Path, mode: &str, settings: &Path) -> common::Output {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let lab = dir.join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let content = dir.join("content");
    let cache = dir.join("cache");
    let out = run(
        common::godot_command(godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/controls_smoke.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1", "--mute"])
            .arg(format!("--mode={mode}"))
            .arg(format!("--settings={}", settings.display()))
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "controls_smoke {mode} failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error ({mode}):\n{}",
        out.text
    );
    out
}

/// The Controls page and the presets. `logic`: the key map's rules (both
/// presets free of clashes, a clash is reported and settled by swap or clear, a second
/// slot, Esc and the fixed rows cannot be taken, modifiers only where an action allows
/// them, Shift+W still clashes with forward, the conversation is its own context), the
/// settings file (only the preset and the changes are written, they read back, Modern
/// writes no key section) and a broken file (each bad entry dropped, the preset's key
/// kept). `play`: the pause menu, Settings, Controls on the synthetic module: rebind by
/// click and key press, the clash row, swap, clear the other, Esc cancels, then play with
/// the new keys (a rebound movement key moves and the old one does not; rebound screen
/// keys open their screens). `restart`: the next start-up has the keys in force before
/// anything is pressed; Classic and Reset to defaults from the page.
#[test]
fn godot_headless_controls_page_rebind_conflicts_presets_and_settings_file() {
    let Some(godot) =
        godot_or_skip("godot_headless_controls_page_rebind_conflicts_presets_and_settings_file")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");

    // ---- logic: no module ----
    let logic_file = dir.path().join("logic.cfg");
    let logic = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/controls_smoke.tscn")
            .arg("--")
            .arg("--mode=logic")
            .arg(format!("--settings={}", logic_file.display())),
        Duration::from_secs(120),
    );
    println!("{}", logic.text);
    assert_eq!(
        logic.status,
        Some(0),
        "controls_smoke logic failed:\n{}",
        logic.text
    );
    assert!(
        !logic.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        logic.text
    );
    let l = |name: &str| smoke_value(&logic, "controls_smoke", name);
    assert_eq!(l("clashes_modern"), "[]");
    assert_eq!(l("clashes_classic"), "[]");
    assert_eq!(l("round_trip_bad"), "0");
    assert_eq!(
        l("modern"),
        "move_forward=W strafe_left=A strafe_right=D camera_rotate_left=Q camera_rotate_right=E \
         walk=Shift open_character=C open_journal=J open_log=L open_inventory=I quick_save=F5 \
         quick_load=F9 open_party=P"
    );
    assert_eq!(
        l("classic"),
        "move_forward=W strafe_left=Z strafe_right=C camera_rotate_left=A camera_rotate_right=D \
         walk=B open_character=P open_journal=L open_log=J open_inventory=I quick_save=F4 \
         quick_load=F5 open_party=N"
    );
    assert_eq!(
        l("classic_changes"),
        "{  }",
        "a preset has no changes over itself"
    );
    assert_eq!(l("modern_changes"), "{  }");
    assert_eq!(l("preset_name"), "modern");
    assert_eq!(l("clash"), "ok=false error='' with=open_log:0 journal=J");
    assert_eq!(l("swap"), "ok=true journal=L log=J clashes=[]");
    assert_eq!(l("clash_character"), "ok=false with=open_character:0");
    assert_eq!(
        l("clear_other"),
        "ok=true inventory=C character=(unbound) clashes=[]"
    );
    assert_eq!(l("second_slot"), "ok=true slots=L|O");
    assert_eq!(l("same_key_twice"), "ok=false with=open_journal:0");
    assert!(l("clear_slot_zero").starts_with("true -> journal text 'O'"));
    assert_eq!(
        l("changes"),
        r#"{ "open_inventory": ["C"], "open_character": [], "open_journal": ["", "O"], "open_log": ["J"] }"#
    );
    assert_eq!(
        l("reserved"),
        "Esc is reserved for the menu and the cutscene skip"
    );
    assert_eq!(
        l("locked"),
        "Close the open panel, else the pause menu is fixed"
    );
    assert_eq!(l("locked_skip"), "true false");
    assert_eq!(
        l("modifier_on_movement"),
        r#""Strafe left" takes a single key, without Ctrl, Shift or Alt"#
    );
    assert_eq!(l("modifier_on_screen"), "true");
    assert_eq!(
        l("modifier_key_alone"),
        r#"walk=true screen='Shift alone can only be used for "Hold to walk"'"#
    );
    assert_eq!(l("loose_movement"), "ok=false with=move_forward:0");
    assert_eq!(l("digit_vs_bar"), "ok=false with=action_bar_1:0");
    assert_eq!(
        l("conversation_context"),
        "ok=false with=dialogue_continue:1",
        "Space clashes inside the conversation only"
    );
    assert_eq!(l("keypad_twin"), "ok=false with=dialogue_reply_2:0");
    assert_eq!(l("swap_unfit_clash"), "debug_walkmesh:0");
    assert_eq!(
        l("swap_unfit"),
        "ok=true walkmesh=W forward=(unbound) clashes=[]",
        "a swap whose old key the other action cannot take clears it"
    );
    assert_eq!(l("matching"), "up=move_forward w=true");
    assert_eq!(l("reply_rebound"), "f=1 one=0 kp1=0");
    assert_eq!(l("save_keys"), "problem='' exists=true");
    assert_eq!(
        l("file_text"),
        r#"[gameplay]||difficulty="normal"|party_tactics="smart"|enemy_tactics="classic"|companion_healing_items=true|companion_buff_items=true||[cutscenes]||skip_all=false||[controls]||style="mouse_look"|mouse_sensitivity=50|stick_sensitivity=50|invert_look=false|show_reticle=true||[saves]||autosave=true||[minigames]||stand_in=false|aim_sensitivity=0.1||[display]||status_looks=true|party_effects=true|evolving_menu=true|startup_movies="first"||[updates]||auto=true|prereleases=false||[dialogue]||text_scale=1.0|panel_opacity=0.86|input_lock=0.35|typewriter=true||[combat]||pause_sighted=true|pause_order_failed=false|pause_member_low=false|pause_target_dead=false|pause_queue_empty=false|pause_every_round=false|pause_wheel=true|show_odds=true|hints=true|auto_next=true|item_mode="free"||[keys]||preset="classic"|open_log=["J", "Ctrl+O"]|open_map=["O"]|"#
    );
    assert_eq!(l("loaded"), "true problems=[]");
    assert_eq!(
        l("applied"),
        r#"preset=classic map=O log2=Ctrl+O strafe=Z changes={ "open_log": ["J", "Ctrl+O"], "open_map": ["O"] } problems=[]"#
    );
    assert_eq!(
        l("file_modern"),
        "[gameplay]||difficulty=\"normal\"|party_tactics=\"smart\"|enemy_tactics=\"classic\"|companion_healing_items=true|companion_buff_items=true||[cutscenes]||skip_all=false||[controls]||style=\"mouse_look\"|mouse_sensitivity=50|stick_sensitivity=50|invert_look=false|show_reticle=true||[saves]||autosave=true||[minigames]||stand_in=false|aim_sensitivity=0.1||[display]||status_looks=true|party_effects=true|evolving_menu=true|startup_movies=\"first\"||[updates]||auto=true|prereleases=false||[dialogue]||text_scale=1.0|panel_opacity=0.86|input_lock=0.35|typewriter=true||[combat]||pause_sighted=true|pause_order_failed=false|pause_member_low=false|pause_target_dead=false|pause_queue_empty=false|pause_every_round=false|pause_wheel=true|show_odds=true|hints=true|auto_next=true|item_mode=\"free\"|"
    );
    // Nine bad entries (a string, a non-key, Esc, a clash with forward, a fixed action, an
    // unknown action, a clash with F6, three keys, a number); the valid one holds.
    assert_eq!(
        l("broken"),
        "preset=classic problems=9 journal=L log=J inventory=I strafe=Z save=F4 close=Escape \
         map=O abilities=K walk=B clashes=[]"
    );
    assert_eq!(l("unknown_preset"), "preset=modern problems=1 journal=O");
    assert_eq!(l("wrong_type_preset"), "preset=modern problems=0");
    assert_eq!(l("corrupt"), "read=false preset=modern journal=J");
    assert_eq!(l("missing"), "read=false preset=modern");
    assert!(!logic_file.exists(), "the smoke deletes its settings file");

    // ---- play: the page, then the keys in play ----
    let (content, cache) = write_synthetic_module(dir.path());
    assert!(content.exists() && cache.exists());
    let settings = dir.path().join("play.cfg");
    let play = controls_run(&godot, dir.path(), "play", &settings);
    let p = |name: &str| smoke_value(&play, "controls_smoke", name);
    assert_eq!(
        p("startup"),
        "preset=modern problems=[] move_forward=W open_journal=J open_log=L open_inventory=I \
         open_character=C strafe_left=A"
    );
    assert_eq!(p("controls_button"), "true");
    assert_eq!(p("page"), "controls");
    let rows = p("rows");
    let (buttons, rest) = rows
        .strip_prefix("slot0_buttons=")
        .and_then(|r| r.split_once(" table="))
        .expect("rows line");
    let (table, fixed) = rest.split_once(" fixed=").expect("fixed list");
    assert_eq!(buttons, table, "one first-slot button per action");
    assert_eq!(fixed, r#"[&"close_panel_0", &"skip_cutscene_0"]"#);
    assert_eq!(p("two_slots"), "true true");
    assert_eq!(p("preset_buttons"), "true true true");
    assert_eq!(p("file_before"), "false");
    // The Control system section above the key presets (action-camera).
    assert_eq!(
        p("control_system"),
        "section=true mouse_look=true cursor=true mouse=true stick=true invert=true blurb=true"
    );
    assert_eq!(
        p("control_system_set"),
        "style=cursor back=mouse_look mouse=70 keys=modern"
    );
    assert_eq!(p("capturing"), "true text='press a key...'");
    assert_eq!(p("forward_up"), "capturing=false forward=Up file=true");
    assert_eq!(
        p("esc_cancels"),
        "capturing=false map=M page=controls open=true"
    );
    assert_eq!(
        p("clash"),
        "pending=true journal=J swap_button=true clear_button=true"
    );
    let note = p("clash_note");
    assert!(
        note.contains("L is also bound to Message log (L).")
            && note.contains("Swap the two, or clear"),
        "the status line and the row say so: {note}"
    );
    assert_eq!(p("swapped"), "pending=false journal=L log=J");
    assert_eq!(p("clash2"), "pending=true");
    assert_eq!(p("cleared"), "inventory=C character=(unbound)");
    assert_eq!(p("clash3"), "pending=true");
    // (the log's second slot asked for the inventory's key C)
    assert_eq!(
        p("clash_esc"),
        "pending=false page=controls inventory=C log_slot2=''",
        "Esc drops the waiting clash and stays on the page"
    );
    assert_eq!(p("locked_buttons"), "true true");
    assert_eq!(
        p("file_text"),
        r#"[gameplay]||difficulty="normal"|party_tactics="smart"|enemy_tactics="classic"|companion_healing_items=true|companion_buff_items=true||[cutscenes]||skip_all=false||[controls]||style="mouse_look"|mouse_sensitivity=50|stick_sensitivity=50|invert_look=false|show_reticle=true||[saves]||autosave=true||[minigames]||stand_in=false|aim_sensitivity=0.1||[display]||status_looks=true|party_effects=true|evolving_menu=true|startup_movies="first"||[updates]||auto=true|prereleases=false||[dialogue]||text_scale=1.0|panel_opacity=0.86|input_lock=0.35|typewriter=true||[combat]||pause_sighted=true|pause_order_failed=false|pause_member_low=false|pause_target_dead=false|pause_queue_empty=false|pause_every_round=false|pause_wheel=true|show_odds=true|hints=true|auto_next=true|item_mode="free"||[keys]||preset="modern"|move_forward=["Up"]|open_inventory=["C"]|open_character=[]|open_journal=["L"]|open_log=["J"]|"#
    );
    assert_eq!(p("file_reads_back"), "true problems=[]");
    assert_eq!(p("esc_back"), "settings,main,open=false");
    assert_eq!(p("old_forward"), "gait='' moved=false");
    assert_eq!(p("new_forward"), "gait='run' moved=true");
    assert_eq!(p("j_opens"), "log=true journal=false");
    assert_eq!(p("l_opens"), "journal=true log=false");
    assert_eq!(p("closed"), "journal=false log=false");
    assert_eq!(p("c_opens_sheet"), "false");
    assert!(
        settings.exists(),
        "the play run leaves the file for the next start"
    );

    // ---- restart: the file is in force at start-up ----
    let restart = controls_run(&godot, dir.path(), "restart", &settings);
    let r = |name: &str| smoke_value(&restart, "controls_smoke", name);
    assert_eq!(
        r("startup"),
        "preset=modern problems=[] move_forward=Up open_journal=L open_log=J open_inventory=C \
         open_character=(unbound) strafe_left=A"
    );
    assert_eq!(r("old_forward"), "gait='' moved=false");
    assert_eq!(r("new_forward"), "gait='run' moved=true");
    assert_eq!(r("j_opens"), "log=true journal=false");
    assert_eq!(r("l_opens"), "journal=true log=false");
    assert_eq!(
        r("classic"),
        "preset=classic move_forward=W strafe_left=Z strafe_right=C camera_rotate_left=A walk=B \
         open_character=P open_journal=L open_log=J quick_save=F4 quick_load=F5"
    );
    assert_eq!(r("classic_marked"), "Classic  (current)");
    assert_eq!(
        r("classic_file"),
        r#"[gameplay]||difficulty="normal"|party_tactics="smart"|enemy_tactics="classic"|companion_healing_items=true|companion_buff_items=true||[cutscenes]||skip_all=false||[controls]||style="mouse_look"|mouse_sensitivity=50|stick_sensitivity=50|invert_look=false|show_reticle=true||[saves]||autosave=true||[minigames]||stand_in=false|aim_sensitivity=0.1||[display]||status_looks=true|party_effects=true|evolving_menu=true|startup_movies="first"||[updates]||auto=true|prereleases=false||[dialogue]||text_scale=1.0|panel_opacity=0.86|input_lock=0.35|typewriter=true||[combat]||pause_sighted=true|pause_order_failed=false|pause_member_low=false|pause_target_dead=false|pause_queue_empty=false|pause_every_round=false|pause_wheel=true|show_odds=true|hints=true|auto_next=true|item_mode="free"||[keys]||preset="classic"|"#
    );
    assert_eq!(
        r("reset"),
        "preset=modern move_forward=W strafe_left=A open_character=C open_journal=J open_log=L \
         quick_save=F5 changes={  }"
    );
    assert_eq!(
        r("reset_file"),
        "[gameplay]||difficulty=\"normal\"|party_tactics=\"smart\"|enemy_tactics=\"classic\"|companion_healing_items=true|companion_buff_items=true||[cutscenes]||skip_all=false||[controls]||style=\"mouse_look\"|mouse_sensitivity=50|stick_sensitivity=50|invert_look=false|show_reticle=true||[saves]||autosave=true||[minigames]||stand_in=false|aim_sensitivity=0.1||[display]||status_looks=true|party_effects=true|evolving_menu=true|startup_movies=\"first\"||[updates]||auto=true|prereleases=false||[dialogue]||text_scale=1.0|panel_opacity=0.86|input_lock=0.35|typewriter=true||[combat]||pause_sighted=true|pause_order_failed=false|pause_member_low=false|pause_target_dead=false|pause_queue_empty=false|pause_every_round=false|pause_wheel=true|show_odds=true|hints=true|auto_next=true|item_mode=\"free\"|"
    );
    assert!(!settings.exists(), "the restart run deletes the file");
}

/// The Audio settings: defaults put the music under the voice, the file
/// round trip, the bus routing and levels, and the Audio page's sliders.
#[test]
fn godot_headless_audio_settings_defaults_buses_and_page() {
    let Some(godot) = godot_or_skip("godot_headless_audio_settings_defaults_buses_and_page") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/audio_settings.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "audio_settings failed:\n{}", out.text);
    assert!(
        out.text.contains("AUDIO_SETTINGS_OK")
            && !out.text.contains("audio_settings FAIL")
            && !out.text.contains("SCRIPT ERROR"),
        "a check failed or a script errored:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "audio_settings", name);
    assert_eq!(
        value("defaults"),
        "audio/master=100,audio/music=50,audio/voice=100,audio/sfx=100,audio/ambient=100"
    );
    assert_eq!(value("music_default_db"), "-6.02");
    assert_eq!(
        value("routing"),
        "Music>MusicUser,Voice>Master,SFX>Master,Ambient>AmbientUser,MusicUser>Master,AmbientUser>Master"
    );
    assert_eq!(value("round_trip"), "80,30,90,0,25");
    assert_eq!(value("page"), "sliders=5 music=30");
    assert_eq!(value("page_change"), "[[\"audio/music\", 60]] 60%");
    // The General page keeps no sliders (the control system ones are on the Controls page, action-camera).
    assert_eq!(
        value("main_page"),
        "checkboxes=10 sliders=0 audio_button=true"
    );
}

/// The Difficulty option on the synthetic module: the module scene gives its
/// world the setting (default Normal), the General page has the drop-down, a change writes
/// the settings file and reaches the same world, and a restored world is given the current
/// setting again (the difficulty is not part of a save; a synthetic module cannot be restored, so the scene's rebuild step is run on a world moved off the setting).
#[test]
fn godot_headless_difficulty_option_default_persists_and_reaches_world() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) =
        godot_or_skip("godot_headless_difficulty_option_default_persists_and_reaches_world")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    let settings = dir.path().join("settings.cfg");
    let lab = dir.path().join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/difficulty_settings.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1", "--mute"])
            .arg(format!("--settings={}", settings.display()))
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "difficulty smoke failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && out.text.contains("DIFFICULTY_SMOKE_DONE"),
        "a script error or no end:\n{}",
        out.text
    );
    let v = |name: &str| smoke_value(&out, "difficulty_smoke", name);
    assert_eq!(v("start"), "setting=normal world=normal");
    assert_eq!(v("picker"), "found=true items=3 selected=Normal");
    assert_eq!(v("changed"), "setting=difficult world=difficult file=true");
    assert_eq!(v("easy"), "setting=easy world=easy");
    assert_eq!(v("bad_value"), "true");
    assert_eq!(
        v("rebuild"),
        "before=easy after=difficult setting=difficult"
    );
}

// ---- the upgrade screen ----

/// The upgrade screen's own logic against a stand-in world: when it shows, the host
/// list and the selection, the slots with what is installed, the candidates and the
/// activation mark, the gated properties before and after, the commands its buttons
/// and Esc send, the core's message, a new opening, a conversation (no module, no
/// content, no game files).
#[test]
fn godot_headless_upgrade_screen_stand_in_world() {
    let Some(godot) = godot_or_skip("godot_headless_upgrade_screen_stand_in_world") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/upgrade_smoke.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "upgrade_smoke failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "upgrade_smoke", name);
    assert_eq!(value("hidden_while_closed"), "true calls=0");
    assert_eq!(value("shown_when_open"), "true selected=10");
    assert_eq!(
        value("hosts"),
        "2 first=> Blade  [1/2]  worn by player second=armour_tag  [0/1]  pack"
    );
    assert_eq!(value("hosts_head"), "true");
    assert_eq!(value("slot_installed"), "true");
    assert_eq!(value("slot_empty"), "true");
    assert_eq!(value("candidates"), "true");
    assert_eq!(value("no_gates"), "true");
    assert_eq!(
        value("commands"),
        "[[\"install\", 10, 1, 20], [\"install\", 10, 1, 21], [\"remove\", 10, 0]]"
    );
    assert_eq!(
        value("select_second"),
        "selected=11 empty=true nothing_fits=true no_install=true no_gates=true"
    );
    assert_eq!(value("tag_when_unnamed"), "true");
    assert_eq!(
        value("refusal_message"),
        "That upgrade could not be installed. red=true"
    );
    assert_eq!(value("done_message"), "empty=true");
    assert_eq!(value("rebuilds_on_change"), "true");
    assert_eq!(
        value("new_opening_selects_named"),
        "selected=10 hidden_between=true"
    );
    assert_eq!(value("falls_back_to_first"), "selected=11");
    assert_eq!(value("empty_list"), "selected=-1 note=true");
    assert_eq!(value("hidden_in_dialogue"), "true");
    assert_eq!(value("close_and_esc"), "[[\"close\"], [\"close\"]]");
    assert_eq!(value("hidden_after_close"), "true");
    assert_eq!(value("esc_when_hidden"), "0");
    // ADR-0030 amendment 16: figures, previews, a benched companion's item.
    assert_eq!(
        value("benched_where"),
        "Vest  [0/1]  worn by Tess Rook (not in the party)"
    );
    assert_eq!(value("worn_by_name"), "> Blade  [1/2]  worn by Coh Toroid");
    assert_eq!(value("figures_now"), "true");
    assert_eq!(value("install_preview"), "true calls=true");
    assert_eq!(value("preview_changes_only"), "true");
    assert_eq!(value("remove_preview"), "true calls=true");
}

// ---- Protocol v46 (ADR-0066): the swoop upgrade screen and the Force form picker ----

/// The swoop upgrade screen and the Force form picker against stand-in worlds with
/// invented data: when they show, the rows and what is marked, the commands their
/// buttons, Esc and the pad's back button send, the core's message (no module, no
/// content, no game files).
#[test]
fn godot_headless_swoop_upgrade_and_form_picker_stand_in_world() {
    let Some(godot) = godot_or_skip("godot_headless_swoop_upgrade_and_form_picker_stand_in_world")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/swoop_forms_smoke.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "swoop_forms_smoke failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "swoop_forms_smoke", name);
    assert_eq!(value("hidden_while_closed"), "true calls=0");
    assert_eq!(value("shown_when_open"), "true");
    assert_eq!(
        value("engine_rows"),
        "Stock part:Level 0,Test engine:Equipped,Big engine:Level 3"
    );
    assert_eq!(
        value("accelerator_rows"),
        "Stock part:Equipped,Test accelerator:Level 2"
    );
    assert_eq!(
        value("frame_rows"),
        "Stock part:Equipped,Test frame:Level 1,Better frame:Level 2, not owned"
    );
    assert_eq!(value("frame_greyed"), "[false, false, true]");
    assert_eq!(value("equipped_head"), "Test engine (level 1)");
    assert_eq!(value("stock_head"), "Stock part (level 0)");
    assert_eq!(value("description_shown"), "true");
    assert_eq!(value("commands"), "[[\"equip\", 0, 4], [\"equip\", 1, 2]]");
    assert_eq!(
        value("after_equip"),
        "Big engine (level 3) | Stock part:Level 0,Test engine:Level 1,Big engine:Equipped"
    );
    assert_eq!(value("refusal"), "That part does not fit this slot.");
    assert_eq!(value("refusal_cleared"), "empty=true");
    assert_eq!(value("close_commands"), "3 first=[\"close\"]");
    assert_eq!(value("hidden_after_close"), "true");
    assert_eq!(value("hidden_in_conversation"), "true");
    assert_eq!(value("form_name"), "SM|F");
    assert_eq!(value("no_forms"), "opened=false calls=0");
    assert_eq!(
        value("sheet_line"),
        "Force form: Test saber form (needs a lightsaber)"
    );
    assert_eq!(value("sheet_line_active"), "Force form: Test saber form");
    assert_eq!(
        value("chip_tip"),
        "Force form: Test saber form. Not active: needs a lightsaber. Click to change."
    );
    assert_eq!(
        value("chip_tip_key"),
        "Force form: Test saber form. Not active: needs a lightsaber. Click or press U to change."
    );
    assert_eq!(value("same_key"), "open=false");
    assert_eq!(value("opened"), "true open=true held=true");
    assert_eq!(
        value("rows"),
        "Test saber form:Current, needs a lightsaber,Other saber form:,Test Force form:,Third saber form:needs a lightsaber"
    );
    assert_eq!(value("rows_wide"), "true");
    assert_eq!(value("none_disabled"), "true");
    assert_eq!(value("chosen"), "[\"hold\", false] open=false held=false");
    assert_eq!(value("set_form_call"), "[[\"set_form\", 77, 258]]");
    assert_eq!(value("esc"), "open=false sent=0");
    assert_eq!(value("not_in_conversation"), "true");
}

// ---- the Pazaak screen (ADR-0043) ----

/// Runs `scripts/pazaak_panel.gd` in the real module scene on the Pazaak module
/// (the clock flag on, which a match must ignore), ending with `end` (`play`: the
/// buttons play a whole match; `quit`: a flip card, then the Quit button), and
/// returns the smoke's output.
fn run_pazaak_smoke(godot: &Path, end: &str) -> common::Output {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    setup(godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    for (name, bytes) in pazaak_fixture::module().files() {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    let out = run(
        common::godot_command(godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/module_pazaak.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1"])
            .arg(format!("--end={end}"))
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}")),
        Duration::from_secs(300),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "module_pazaak failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    out
}

/// The numbers every Pazaak smoke run shares: the match opened once in the wager
/// stage, the clock keeps running, the chooser lists the cards held with the
/// default ten ticked, the core's refusals come back by name, the chosen deck is
/// the hand, and the match ends with the panel gone and the credits moved by the
/// stake.
fn assert_pazaak_run(out: &common::Output, end: &str) {
    let value = |name: &str| smoke_value(out, "pazaak", name);
    assert_eq!(value("open_serial"), "1");
    assert_eq!(value("panel_visible"), "true");
    assert_eq!(value("stage"), "wager");
    let ticks: i64 = value("ticks_while_open").parse().expect("a number");
    assert!(
        ticks > 0,
        "the clock must run while a match is open: {ticks}"
    );
    assert_eq!(value("held"), pazaak_fixture::CARDS_HELD.to_string());
    assert_eq!(value("default_chosen"), "10");
    assert_eq!(value("credits"), pazaak_fixture::GOLD.to_string());
    assert_eq!(value("max_wager"), pazaak_fixture::MAX_WAGER.to_string());
    assert_eq!(value("stake_max"), pazaak_fixture::MAX_WAGER.to_string());
    assert_eq!(value("refusal_wager"), "cannot_play_pazaak:wager_too_high");
    assert_eq!(value("refusal_card"), "cannot_play_pazaak:wrong_stage");
    assert_eq!(value("refusal_turn"), "cannot_play_pazaak:wrong_stage");
    assert_eq!(value("still_wager"), "true");
    assert_eq!(value("full_refused"), "true");
    assert_eq!(value("chosen"), "4");
    assert_eq!(value("started"), "true");
    assert_eq!(value("side_deck_chosen"), "true");
    assert_eq!(value("wager"), "20");
    assert_eq!(value("hand"), "4");
    assert_eq!(value("hand_in_deck"), "true");
    // Two flip cards (two buttons each), a plus and a minus card.
    assert_eq!(value("hand_buttons"), "6");
    assert_eq!(value("player_turn"), "true");
    assert!(
        value("tables").contains('[') && value("tables").contains('|'),
        "{}",
        value("tables")
    );
    assert_eq!(value("esc_visible"), "true");
    assert_eq!(value("end"), end);
    assert_eq!(value("ended"), "true");
    assert_eq!(value("credits_ok"), "true");
    assert!(value("toast").contains("match"), "{}", value("toast"));
    assert_eq!(value("closed"), "true");
    assert_eq!(value("late_command"), "no_pazaak_match");
    assert_eq!(value("running_again"), "true");
}

/// The Pazaak panel in the real module scene, played through its buttons: the
/// stake picker and the side-deck chooser before the match, then End turn, Stand
/// and the hand until the core ends the match.
#[test]
fn godot_headless_synthetic_pazaak_match_is_played_through_the_buttons() {
    let Some(godot) =
        godot_or_skip("godot_headless_synthetic_pazaak_match_is_played_through_the_buttons")
    else {
        return;
    };
    let out = run_pazaak_smoke(&godot, "play");
    assert_pazaak_run(&out, "play");
    let value = |name: &str| smoke_value(&out, "pazaak", name);
    assert_eq!(value("turns"), "true");
    let sets: u32 = value("sets_seen").parse().expect("a number");
    assert!(sets >= 3, "three sets win a match: {sets}");
    assert!(
        value("result").starts_with("won ") || value("result").starts_with("lost "),
        "{}",
        value("result")
    );
}

/// A flip card played as a minus card through its button, a second card refused
/// by the core, and Forfeit (which asks first): a loss, the stake taken.
#[test]
fn godot_headless_synthetic_pazaak_flip_card_and_quit() {
    let Some(godot) = godot_or_skip("godot_headless_synthetic_pazaak_flip_card_and_quit") else {
        return;
    };
    let out = run_pazaak_smoke(&godot, "quit");
    assert_pazaak_run(&out, "quit");
    let value = |name: &str| smoke_value(&out, "pazaak", name);
    assert_eq!(value("flip_minus"), "true");
    assert_eq!(
        value("second_card"),
        "cannot_play_pazaak:card_already_played"
    );
    assert_eq!(value("buttons_after_card"), "disabled");
    assert_eq!(value("forfeit_asks"), "true");
    assert_eq!(value("result"), "quit 180");
}

// ---- The Modern inventory screen ----

/// The inventory screen's logic and panel against a stand-in world: tabs from the slot
/// mask and the usable flag only, sort, search, slot-first filtering, the destination
/// shown before the press, what an equip displaces and the toast naming what returned,
/// the selection kept across member switches, hover that never selects, focus that does,
/// Tab / shoulder / trigger cycling, the layout rule, and that the panel sends only the
/// equip and unequip commands (no module, no content, no game files).
#[test]
fn godot_headless_inventory_screen_stand_in_world() {
    let Some(godot) = godot_or_skip("godot_headless_inventory_screen_stand_in_world") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/inventory_smoke.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "inventory_smoke failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "inventory_smoke", name);
    // Pure logic.
    assert_eq!(
        value("tab_counts"),
        "all=6 weapons=2 armour=1 gear=1 usable=1 other=1"
    );
    assert_eq!(value("usable_and_gear"), "true true gear");
    assert_eq!(value("plot_wearable"), "true true Armour, plot item");
    assert_eq!(value("plot_loose"), "plot false Plot item");
    assert_eq!(value("upgrade_part"), "upgrades false Upgrade");
    assert_eq!(value("sort_type"), "blade,Sword,Robe,Mask,Medpac,Scrap");
    assert_eq!(
        value("sort_type_reversed"),
        "Scrap,Medpac,Mask,Robe,Sword,blade"
    );
    assert_eq!(value("sort_name"), "blade,Mask,Medpac,Robe,Scrap,Sword");
    assert_eq!(value("sort_recent"), "Scrap,Mask,blade,Robe,Sword,Medpac");
    assert_eq!(
        value("sort_recent_arrived"),
        "Medpac,Sword,Robe,blade,Mask,Scrap"
    );
    assert_eq!(value("search_case"), "blade");
    assert_eq!(value("slot_filter"), "blade,Sword");
    // Either hand lists every weapon, a two-handed one too; other slots keep the mask test.
    assert_eq!(value("slot_filter_two_handed"), "blade,Rifle,Sword");
    assert_eq!(value("slot_filter_body_no_rifle"), "Robe");
    assert_eq!(value("wearable_for_slot"), "true false false true");
    assert_eq!(
        value("slot_tab"),
        "weapons,weapons,armour,gear,gear,all,all"
    );
    assert_eq!(value("legal_first"), "blade,Mask,Medpac,Scrap,Sword,Robe");
    assert_eq!(value("row_text"), "Medpac  x7 | Sword");
    assert_eq!(
        value("row_text_charges"),
        "Shield  (3 charges) | Shield  (1 charge) | Shield  x2"
    );
    assert_eq!(value("tile_badge"), "|x4|3 ch|x2 5 ch");
    assert_eq!(value("keep_selection"), "101 -1");
    assert_eq!(value("dest_single"), "1");
    assert_eq!(value("dest_weapon_default"), "4");
    assert_eq!(value("dest_explicit"), "5");
    assert_eq!(value("dest_slot_first_wins"), "5");
    assert_eq!(value("dest_slot_first_illegal"), "4");
    assert_eq!(value("dest_none"), "-1");
    assert_eq!(value("displaced_hand"), "Returns to the pack: Old sword");
    assert_eq!(
        value("displaced_two_handed"),
        "Returns to the pack: Old sword, Old dagger"
    );
    assert_eq!(
        value("off_hand_weight"),
        "Light in the off hand: main-hand penalty 2 lower when dual-wielding. \
         | Not light in the off hand: full main-hand penalty when dual-wielding. | ''"
    );
    assert_eq!(value("layout_wide"), "w=2446 centred=true overlay=false");
    assert_eq!(value("layout_small"), "w=1188 overlay=true");
    // The panel.
    assert_eq!(value("hover_selects"), "false");
    assert_eq!(value("click_selects"), "selected=true card=true calls=0");
    assert_eq!(
        value("destination_shown_before"),
        "Equip to: Right hand | dest=4"
    );
    assert_eq!(
        value("focus_selects"),
        "selected=true focus_owner_is_row=true"
    );
    assert_eq!(value("back_closes_card"), "card=false visible=true");
    assert_eq!(value("tab_switches_member"), "member=22 selected_kept=true");
    assert_eq!(value("shoulder_right_ignored"), "true");
    assert_eq!(value("shoulder_left_ignored"), "true");
    assert_eq!(value("pad_y_next_member"), "true");
    assert_eq!(value("pad_y_wraps"), "true");
    assert_eq!(value("bracket_tab"), "weapons rows=2");
    assert_eq!(value("search"), "rows=1 selected_kept=true");
    assert_eq!(value("equip_command"), r#"[["equip", 11, 101, 4]]"#);
    assert_eq!(value("equip_toast"), "Equipped Sword.");
    // A click on a worn weapon keeps its card: focus does not pick the first pack row.
    assert_eq!(
        value("worn_slot_keeps_card"),
        "page=pack selected_worn=true title=Sword"
    );
    // A refused equip names its reason in the footer.
    assert_eq!(
        value("equip_refused"),
        "Armour cannot be changed during a fight. | Cannot equip that."
    );
    assert_eq!(
        value("slot_first_wins"),
        "5 Equip to: Left hand dest_locked=true"
    );
    assert_eq!(value("slot_first_command"), r#"[["equip", 11, 102, 5]]"#);
    // The slot chosen first opens its tab, counted by what fits the slot.
    assert_eq!(value("slot_first_tab"), "weapons Weapons (1)");
    assert_eq!(
        value("left_hand_two_handed"),
        "Spare | Equip to: Right hand"
    );
    assert_eq!(
        value("displaced_toast"),
        "Equipped Spare. Back in the pack: Sword."
    );
    assert_eq!(value("unequip_command"), r#"["unequip", 11, 107]"#);
    assert_eq!(
        value("double_click_returns"),
        r#"equip ["equip", 11, 107, 4]"#
    );
    assert_eq!(
        value("illegal_for_member"),
        "equip_text='companion cannot equip this' disabled=true dest=-1"
    );
    assert_eq!(value("slot_first_greyed_last"), "Robe(grey)");
    assert_eq!(value("slot_off_tab"), "all -1");
    assert_eq!(value("other_tab_clears_slot"), "gear -1");
    assert_eq!(value("use_disabled_for_non_leader"), "true");
    assert_eq!(value("use_button"), "Use");
    assert_eq!(value("mine_button"), "Lay it here");
    assert_eq!(value("use_emitted"), "[105]");
    assert!(value("wide_layout").contains("overlay=false card=true auto_selected=true"));
    assert_eq!(
        value("esc_closes"),
        "visible=false holds=[false, true, false]"
    );
    assert_eq!(value("no_other_commands"), "true");
    // A click on a quick-access tile uses the item.
    assert_eq!(
        value("quick_click_uses"),
        "used=[105] card_open=false still_open=false"
    );
    // The figures and their comparison with the worn item.
    assert_eq!(
        value("stats_damage_row"),
        "Damage | 1d8 +1  (avg 5.5) | +2 | good=1"
    );
    assert_eq!(value("stats_attack_row"), "0 | -1 | good=-1");
    // The whole damage in the member's hand.
    assert_eq!(value("stats_dice_text"), "1d8 +1 +2d6");
    assert_eq!(
        value("stats_total_row"),
        "Total damage | 8-25  (avg 16.5)  with Strength +4 | +9 | good=1"
    );
    assert_eq!(value("stats_total_critical"), "19-20 x2  (15-41 damage)");
    assert_eq!(value("gather_total"), "9.0 6.0 [[11, 1, 5], [11, 2, 5]]");
    assert_eq!(value("stats_no_compare"), "true");
    assert_eq!(value("stats_colours"), "true true");
    assert_eq!(value("stats_armour"), "1 -3 | cap none no cap");
    assert_eq!(
        value("prop_diff"),
        "Ability Bonus: Dexterity, 2  (was 1) | Immunity: Fear  (new) | 0 | Damage Resistance: Fire, 5  (lost)"
    );
    // Penalty lines: bigger red (-1), smaller green (1), new red, lost green; "-2" vs "2" by magnitude.
    assert_eq!(value("prop_penalty"), "-1 1 -1 -1 1");
    assert_eq!(
        value("prop_penalty_text"),
        "Skill Penalty: Stealth, 2  (new) | Decreased Saving Throws: Will, 2  (lost) | Decreased Ability Score: Strength, -1  (was -2)"
    );
    assert_eq!(value("prop_penalty_magnitude"), "-1");
    assert_eq!(value("prop_unsigned"), "1");
    assert_eq!(value("stats_armour_nothing_worn"), "1 +1 good=1 | cap");
    assert_eq!(value("stats_cap_none_vs_capped"), "no cap good=1");
    assert_eq!(value("stats_other_kind"), "true");
    // The hover tooltip and card text builders (item_tooltip.gd), the shared gather, the
    // comparison target (inventory hover and store card) and the styled tile tooltip.
    // The whole description, and the simulated use effects off.
    assert_eq!(value("tip_description_whole"), "true");
    assert_eq!(value("tip_use_effects_off"), "true");
    assert_eq!(value("tip_escape"), "a [lb]b] c");
    assert_eq!(value("tip_effects"), "true true true");
    assert_eq!(value("tip_effects_none"), "true");
    assert_eq!(value("tip_full"), "true true true true true true");
    assert_eq!(value("tip_description_whole_in_tip"), "true");
    assert_eq!(value("tip_bare"), "true true");
    assert_eq!(value("gather_compare"), "Old sword [] weapon");
    assert_eq!(value("gather_same_item"), "true");
    assert_eq!(value("gather_no_effects_call"), "true");
    assert_eq!(value("gather_effects_not_ok"), "true");
    assert_eq!(value("gather_kind_mismatch"), "name=''");
    assert_eq!(value("compare_default"), "Old sword");
    assert_eq!(value("compare_slot_first"), "Off");
    assert_eq!(value("compare_empty_slot"), "true");
    assert_eq!(value("compare_no_legal"), "true");
    assert_eq!(value("compare_not_legal"), "Worn armour");
    assert_eq!(value("tile_custom_tooltip"), "true Vibroblade");
    // The container panel: its name, one list, a click takes; Put in... swaps the list.
    assert_eq!(value("container_title"), "Footlocker");
    assert_eq!(value("take_all_label"), "Take all (R)");
    assert_eq!(value("container_rows"), "Credits x40,Lens");
    assert_eq!(value("container_put_hidden"), "true toggle=Put in...");
    assert_eq!(value("container_click_takes"), r#"[["take", 202]]"#);
    assert_eq!(
        value("container_put_mode"),
        "Medpac x7,Sword,Robe,blade,Mask,Scrap | take_all_visible=false toggle=Back to contents"
    );
    assert_eq!(
        value("container_click_puts"),
        r#"[["take", 202], ["put", 105]]"#
    );
    assert_eq!(value("container_back"), "Credits x40,Lens | put_mode=false");
}

/// The synthetic DLG of smoke/dialogue_panel.gd: entry 0 "First synthetic line." offers
/// replies Alpha/Beta/Gamma; Alpha leads to entry 1 (no text, reply Delta), Delta to entry 2
/// ("Second synthetic line.", replies Beta/Gamma); Beta leads to entry 3 "Goodbye."; Gamma
/// ends it.
fn write_dialogue_panel_module(dir: &Path) -> (PathBuf, PathBuf) {
    use dialogue_common::{embedded, entry, link, module_with, reply};

    let (content, cache) = write_synthetic_module(dir);
    let entries = vec![
        entry(
            embedded("First synthetic line."),
            vec![link(0), link(1), link(2)],
        ),
        entry(None, vec![link(3)]),
        entry(embedded("Second synthetic line."), vec![link(1), link(2)]),
        entry(embedded("Goodbye."), vec![]),
    ];
    let replies = vec![
        reply(embedded("Alpha."), vec![link(1)]),
        reply(embedded("Beta."), vec![link(3)]),
        reply(embedded("Gamma, <abutton>."), vec![]),
        reply(embedded("Delta."), vec![link(2)]),
    ];
    let mut dlg = dialogue_common::conversation(entries, replies, vec![link(0)]);
    dlg.header.skippable = Some(1);
    let m = module_with(&dlg);
    for (name, bytes) in m.files() {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    (content, cache)
}

/// The conversation panel (scripts/dialogue_panel.gd): the heading, reply rows as Buttons,
/// the reply safety delay, click, digit and Up/Down+Enter answers, a line without text
/// hidden, and the history log.
#[test]
fn godot_headless_synthetic_conversation_panel() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) = godot_or_skip("godot_headless_synthetic_conversation_panel") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_dialogue_panel_module(dir.path());
    let lab = dir.path().join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/dialogue_panel.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1", "--mute"])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "dialogue_panel failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let checks = [
        "dlg_heading_is_name",
        "dlg_rows_disabled_while_speaking",
        "dlg_line_is_italic_text",
        "dlg_panel_click_skips",
        "dlg_rows_are_buttons",
        "dlg_click_locked_ignored",
        "dlg_digit_locked_ignored",
        "dlg_reply_names_its_key",
        "dlg_click_selects",
        "dlg_empty_line_hidden",
        "dlg_digit_selects",
        "dlg_wheel_opens_history",
        "dlg_catcher_closes_history",
        "dlg_h_toggles_history",
        "dlg_history_has_reply",
        "dlg_esc_closes_then_passes",
        "dlg_up_down_enter",
        "dlg_hidden_after_end",
        "dlg_history_cleared",
        "dlg_bars_slide_in",
        "dlg_bars_slide_out",
        "dlg_line_font_is_saira_italic",
        "dlg_tag_split",
        "dlg_tag_any_case",
        "dlg_stage_direction_stays",
    ];
    let has = |expected: &str| out.text.lines().any(|l| l.trim() == expected);
    for check in checks {
        assert!(has(&format!("dialogue_smoke: {check}=true")), "{check}");
    }
    assert!(has(&format!(
        "dialogue_smoke: done=checks={}",
        checks.len()
    )));
}

/// Windowed look at the conversation panel on a synthetic module (opens a window, so ignored):
/// check tags as badges and a spent reply. Saves `<base>_tagged_line.png` and
/// `<base>_spent_reply.png`, the base from `COTOROID_SMOKE_PNG`, else
/// `screenshots/conversation-panel` of the test target folder. Never into the repository.
#[test]
#[ignore = "opens a window"]
fn godot_windowed_conversation_panel_screenshot() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use dialogue_common::{embedded, entry, link, module_with, reply};

    let Some(godot) = godot_or_skip("godot_windowed_conversation_panel_screenshot") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let base = std::env::var_os("COTOROID_SMOKE_PNG")
        .map(PathBuf::from)
        .unwrap_or_else(|| default_picture("conversation-panel"));
    if let Some(dir) = base.parent() {
        std::fs::create_dir_all(dir).expect("create screenshot directory");
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    let entries = vec![
        entry(
            embedded(
                "Synthetic line: the landing fee is two hundred credits, and nobody gets an \
                 exception, however long they stand at this counter.",
            ),
            vec![link(0), link(1), link(2), link(3), link(4)],
        ),
        entry(
            embedded("[Success] Synthetic line: very well, this once."),
            vec![link(5)],
        ),
    ];
    let replies = vec![
        reply(embedded("What does the fee cover?"), vec![link(1)]),
        reply(
            embedded("[Persuade] Surely a ship in this state gets a discount."),
            vec![],
        ),
        reply(embedded("[Lie] I am here on official business."), vec![]),
        reply(embedded("[Force Persuade] You will waive the fee."), vec![]),
        reply(embedded("Fine. Here is the money."), vec![]),
        reply(embedded("Back."), vec![link(0)]),
    ];
    let dlg = dialogue_common::conversation(entries, replies, vec![link(0)]);
    for (name, bytes) in module_with(&dlg).files() {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    let lab = dir.path().join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let out = run(
        common::godot_command(&godot)
            .args(["--resolution"])
            .arg(std::env::var("COTOROID_SMOKE_RES").unwrap_or_else(|_| "1920x1080".into()))
            .args(["--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/dialogue_shot.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--mute"])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .arg(format!("--shot={}", base.display()))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "dialogue_shot failed:\n{}", out.text);
    assert!(out.text.contains("dialogue_shot: tagged_line=0"));
    assert!(out.text.contains("dialogue_shot: spent_reply=0"));
}

/// A computer conversation (ConversationType 1) for smoke/terminal_panel.gd: a long first
/// screen (the typewriter has something to type) offering Yes/No, Yes leading to a second
/// screen whose Back returns to the first. The player starts with one repair part (base item
/// 56); the first screen's Parts reply comes back to the same screen and destroys the part
/// half a second later, while that screen stays up.
fn write_terminal_module(dir: &Path, computer_type: u8) -> (PathBuf, PathBuf) {
    use cotoroid_formats::gff::{FileType, Gff, ResRef, Value};
    use dialogue_common::{embedded, entry, link, module_with, reply, start_from_creature};
    use scripts_common::{E, act, call, d, s};

    let (content, cache) = write_synthetic_module(dir);
    let entries = vec![
        entry(
            embedded(
                "Synthetic terminal text: a long enough passage that it takes the typewriter a \
                 noticeable moment to show it in full, and the line is spoken for several \
                 seconds before the replies can be chosen.",
            ),
            vec![link(0), link(1), link(4), link(6)],
        ),
        entry(
            embedded("Second synthetic terminal screen."),
            vec![link(2), link(3)],
        ),
        // The synthetic area's static camera, as a terminal's "view" reply shows it.
        {
            let mut feed = entry(embedded("Third synthetic terminal screen."), vec![link(5)]);
            feed.camera_angle = Some(6);
            feed.camera_id = Some(1);
            feed
        },
    ];
    let replies = vec![
        reply(embedded("Yes."), vec![link(1)]),
        reply(embedded("No."), vec![]),
        reply(embedded("Back."), vec![link(0)]),
        reply(embedded("Done."), vec![]),
        reply(embedded("Info."), vec![link(2)]),
        // A wordless reply stored as an empty embedded string (K1CP does this).
        reply(embedded(""), vec![link(0)]),
        // Spends the part and returns to the first screen.
        {
            let mut parts = reply(embedded("Parts."), vec![link(0)]);
            parts.script = Some(ResRef::new("term_spend"));
            parts
        },
    ];
    let mut dlg = dialogue_common::conversation(entries, replies, vec![link(0)]);
    dlg.header.conversation_type = Some(1);
    dlg.header.computer_type = Some(computer_type);
    let mut m = module_with(&dlg);
    let pc = || call("GetFirstPC", vec![]);
    // A repair part is found by its tag, not by a base item of its own (it is a plot
    // usable item, 64); the droid repair kit (base item 56) beside it is not a part.
    let uti = |resref: &str, base: i32, tag: &str| {
        let mut g = Gff::new(FileType(*b"UTI "));
        g.root
            .push("TemplateResRef", Value::ResRef(ResRef::new(resref)));
        g.root.push("BaseItem", Value::Int(base));
        g.root.push("Tag", Value::ExoString(tag.into()));
        g.to_bytes().expect("uti")
    };
    m.file("term_part.uti", uti("term_part", 64, "K_REPAIR_PART"));
    m.file("term_kit.uti", uti("term_kit", 56, "TERM_KIT"));
    let mut start = vec![
        d("CreateItemOnObject", vec![s("term_part"), pc(), E::I(1)]),
        d("CreateItemOnObject", vec![s("term_kit"), pc(), E::I(1)]),
    ];
    start.extend(start_from_creature(dialogue_common::DLG));
    m.script("syn_start", start);
    // A moment after the screen is back, so only a header that reads the pack again sees it.
    m.script(
        "term_spend",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "DestroyObject",
                    vec![call("GetItemPossessedBy", vec![pc(), s("K_REPAIR_PART")])],
                )]),
            ],
        )],
    );
    for (name, bytes) in m.files() {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    (content, cache)
}

/// The computer terminal (scripts/terminal_panel.gd): shown for a computer conversation with
/// no letterbox, the typewriter finished by a key, reply rows as Buttons after it, the reply
/// safety delay, click and digit answers, and no delay on a screen seen before.
#[test]
fn godot_headless_synthetic_terminal_panel() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) = godot_or_skip("godot_headless_synthetic_terminal_panel") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_terminal_module(dir.path(), 0);
    let lab = dir.path().join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/terminal_panel.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1", "--mute"])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "terminal_panel failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let v = |n: &str| smoke_value(&out, "term_smoke", n);
    for n in [
        "term_kind",
        "term_shown",
        "term_no_letterbox",
        "term_heading_terminal",
        "term_backdrop_takes_strength",
        "term_rows_are_buttons",
        "term_lock_holds",
        "term_hidden_after",
    ] {
        assert_eq!(v(n), "true", "{n}");
    }
    // The scene behind the screen stays visible under the grid.
    assert_eq!(v("term_backdrop_strength"), "0.1");
    assert_eq!(
        v("term_reveal_completes_on_key"),
        "typing=true used=true done=true node_same=true shown=true"
    );
    assert_eq!(
        v("term_rows_after_reveal"),
        "count=4 visible=true awaiting=true"
    );
    assert_eq!(v("term_click_selects"), "moved=true");
    assert_eq!(v("term_digit_consumed"), "used=true node_same=true");
    assert_eq!(v("term_digit_selects"), "back=true new_node=true");
    assert_eq!(v("term_revisit_no_lock"), "moved=true");
    assert_eq!(v("term_no_feed_at_first"), "true");
    assert_eq!(v("term_camera_feed"), "feed=true kind=static dim=false");
    assert_eq!(v("term_blank_reply"), "> 1  [Continue]");
    assert!(
        v("term_repair_header").starts_with("PARTS 1"),
        "{}",
        v("term_repair_header")
    );
    // A part spent on a screen that comes back unchanged is counted off the header.
    assert_eq!(v("term_parts_spent"), "same_text=true header=PARTS 0");
    assert_eq!(v("term_feed_ends"), "feed=false dim=true");
    assert_eq!(
        v("term_spent_reply"),
        "yes=false no=false info=true prompt=true"
    );
    assert_eq!(v("term_spent_stays_dim"), "true");
    assert_eq!(v("term_computer_type"), "0");
    assert_eq!(v("term_phosphor"), "7cffc4");
    assert_eq!(v("term_ended"), "true");
}

/// A terminal of computer type 1 tints the screen blue; a standard one stays
/// green. Stops after the first screen (`--phosphor-only`).
#[test]
fn godot_headless_synthetic_terminal_panel_computer_type() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) = godot_or_skip("godot_headless_synthetic_terminal_panel_computer_type") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_terminal_module(dir.path(), 1);
    let lab = dir.path().join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/terminal_panel.tscn")
            .arg("--")
            .args([
                "--no-model-sprites",
                "--hold-clock=1",
                "--mute",
                "--phosphor-only",
            ])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "computer type 1 terminal failed:
{}",
        out.text
    );
    assert!(!out.text.contains("SCRIPT ERROR"), "{}", out.text);
    assert_eq!(smoke_value(&out, "term_smoke", "term_computer_type"), "1");
    // A terminal of computer type 1 keeps the standard phosphor.
    assert_eq!(smoke_value(&out, "term_smoke", "term_phosphor"), "7cffc4");
}

/// Windowed look at the computer terminal on the synthetic module (opens a window, so
/// ignored): saves the screen with its replies to `COTOROID_SMOKE_PNG`, else to
/// `screenshots/terminal-panel.png` of the test target folder. Never into the repository.
#[test]
#[ignore = "opens a window"]
fn godot_windowed_terminal_panel_screenshot() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) = godot_or_skip("godot_windowed_terminal_panel_screenshot") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out_path = std::env::var_os("COTOROID_SMOKE_PNG")
        .map(PathBuf::from)
        .unwrap_or_else(|| default_picture("terminal-panel.png"));
    if let Some(dir) = out_path.parent() {
        std::fs::create_dir_all(dir).expect("create screenshot directory");
    }
    let _ = std::fs::remove_file(&out_path);
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_terminal_module(dir.path(), 0);
    let lab = dir.path().join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let out = run(
        common::godot_command(&godot)
            .args(["--resolution", "1920x1080", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/terminal_panel.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--mute"])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .arg(format!("--shot={}", out_path.display()))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "terminal_panel failed:\n{}", out.text);
    let bytes = std::fs::read(&out_path).expect("screenshot was not written");
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 1_000);
    println!("screenshot: {}", out_path.display());
}

// ---- the party selection screen's opening frames ----

/// The synthetic module whose load script makes two companions available (the template is a
/// copy of the synthetic creature's) and opens the party selection screen, written as loose
/// content. Returns `(content, cache)`.
fn write_party_screen_module(dir: &Path) -> (PathBuf, PathBuf) {
    use cotoroid_formats::gff::Value;
    use scripts_common::{E, d, s};

    let (content, cache) = write_synthetic_module(dir);
    let mut m = party_common::module();
    let utc = m.current("syn_c.utc").expect("template");
    m.file("pa_t.utc", utc);
    m.set("pa_t.utc", "Tag", Value::ExoString("PA_T".to_owned()));
    m.script(
        "ps_load",
        vec![
            d("AddAvailableNPCByTemplate", vec![E::I(0), s("pa_t")]),
            d("AddAvailableNPCByTemplate", vec![E::I(1), s("pa_t")]),
            d("ShowPartySelectionGUI", vec![s(""), E::I(-1), E::I(-1)]),
        ],
    )
    .on_module_load("ps_load");
    for (name, bytes) in m.files() {
        std::fs::write(content.join(name), bytes).expect("write content file");
    }
    (content, cache)
}

/// Runs `smoke/party_screen_frames.tscn` on that module (`windowed`: a window and a read-back
/// of every picture, else headless) and returns the output.
fn run_party_screen_frames(godot: &Path, windowed: bool) -> common::Output {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    setup(godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_party_screen_module(dir.path());
    let lab = dir.path().join("lab");
    std::fs::create_dir_all(&lab).expect("lab dir");
    let mut cmd = common::godot_command(godot);
    if windowed {
        cmd.args(["--resolution", "1280x720"]);
    } else {
        cmd.arg("--headless");
    }
    let out = run(
        cmd.args(["--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/party_screen_frames.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1", "--mute"])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}"))
            .env("KOTOR_LAB_ROOT", &lab),
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "party_screen_frames failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    out
}

fn assert_party_screen_frames(out: &common::Output, windowed: bool) {
    let value = |name: &str| smoke_value(out, "party_frames", name);
    // The frame the core opens the screen is the frame the panel shows.
    assert_eq!(value("gap_frames"), "0");
    assert_eq!(value("empty_frames"), "0");
    assert_eq!(value("covered_frames"), "0");
    assert_eq!(value("rows"), "2");
    // A portrait is cut to the well's shape, never stretched to it.
    assert_eq!(value("cover_aspect_kept"), "true");
    // Every card has its model or waits in the queue; a member not yet in the area waits.
    let first: usize = value("models_first_frame").parse().expect("a number");
    let queued: usize = value("queued_first_frame").parse().expect("a number");
    assert_eq!(first + queued, 2);
    // The shell is whole in its first frame, with every model still to build; the models come
    // after it, one a frame.
    assert_eq!(value("models_first_frame"), "0");
    assert_eq!(value("queued_first_frame"), "2");
    let drained: usize = value("queue_drained_after").parse().expect("a number");
    // With a renderer, worker threads read the models' files first, for as many frames as it takes.
    let most = if windowed { 60 } else { 3 };
    assert!(
        (1..=most).contains(&drained),
        "queue drained after {drained} frames"
    );
    let per_frame: usize = value("models_per_frame_max").parse().expect("a number");
    assert!(per_frame <= 1, "models per frame {per_frame}");
    assert_eq!(value("closed"), "true");
}

/// The party selection screen opens in the frame the core reports it and in that frame already
/// lists its cards; the 3D models are built on the frames after, one a frame, with the screen
/// on show (not over a black picture while they build). A synthetic module, no game files.
#[test]
fn godot_headless_synthetic_party_screen_opens_without_an_empty_frame() {
    let Some(godot) =
        godot_or_skip("godot_headless_synthetic_party_screen_opens_without_an_empty_frame")
    else {
        return;
    };
    let out = run_party_screen_frames(&godot, false);
    assert_party_screen_frames(&out, false);
    assert_eq!(smoke_value(&out, "party_frames", "black_frames"), "n/a");
}

/// The same in a window, reading every picture back: none is black (opens a window, so ignored).
#[test]
#[ignore = "opens a window; run with --ignored"]
fn godot_windowed_synthetic_party_screen_has_no_black_frame() {
    let Some(godot) = godot_or_skip("godot_windowed_synthetic_party_screen_has_no_black_frame")
    else {
        return;
    };
    let out = run_party_screen_frames(&godot, true);
    assert_party_screen_frames(&out, true);
    assert_eq!(smoke_value(&out, "party_frames", "black_frames"), "0");
}

/// The modern bolt's size and colour come from the model's data and the saber's glow planes are
/// drawn: `smoke/fx_bolt_look_smoke.tscn`, synthetic fixtures only.
#[test]
fn godot_fx_bolt_look_smoke_runs_and_passes() {
    let Some(godot) = godot_or_skip("godot_fx_bolt_look_smoke_runs_and_passes") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/fx_bolt_look_smoke.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "fx_bolt_look_smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("FX_BOLT_LOOK_SMOKE_OK"),
        "no OK line:\n{}",
        out.text
    );
}

/// Effects hold with the world's clock and the smoke density rules:
/// `smoke/fx_clock.tscn`, synthetic data only.
#[test]
fn godot_fx_clock_smoke_runs_and_passes() {
    let Some(godot) = godot_or_skip("godot_fx_clock_smoke_runs_and_passes") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/fx_clock.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "fx_clock_smoke failed:\n{}", out.text);
    assert!(
        out.text.contains("FX_CLOCK_SMOKE_OK"),
        "no OK line:\n{}",
        out.text
    );
}

/// The store card's figures and hover tooltip against a stand-in world: stat rows, property
/// lines, the effects when used, the comparison with what the leader wears, and the styled
/// tooltip of a row (no module, no content, no game files).
#[test]
fn godot_headless_store_card_shows_item_figures_and_comparison() {
    let Some(godot) = godot_or_skip("godot_headless_store_card_shows_item_figures_and_comparison")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/store_tips.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "store_tips failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "store_tips", name);
    assert_eq!(value("card_rows"), "true true true");
    assert_eq!(value("card_compare"), "true");
    assert_eq!(value("card_no_effects_for_weapon"), "true");
    assert_eq!(value("card_no_use_effects"), "true");
    assert_eq!(value("card_visible"), "true");
    assert_eq!(value("row_tip"), "true true true true");
    assert_eq!(value("row_tooltip_panel"), "true");
    assert_eq!(value("tip_without_calls"), "true");
}

/// The area's camera style as the orbit camera's default framing (effects-gaps,
/// provisional until confirmed against the original game): the ARE names row 2 of a
/// synthetic `camerastyle.2da`, the camera takes distance and pitch from it on
/// entering the area, and puts itself back in that framing after a
/// conversation. It sees as wide as the row says, and the player's zoom and
/// tilt stay near it. Fails without the change: the camera would keep the
/// hard-coded 3 m / 0.3 rad.
#[test]
fn godot_headless_module_orbit_camera_takes_the_area_camera_style() {
    use cotoroid_core::synthetic::{SYNTHETIC_AREA, SYNTHETIC_MODULE};
    use cotoroid_formats::gff::{Gff, Value};
    use cotoroid_formats::twoda::TwoDa;

    let Some(godot) =
        godot_or_skip("godot_headless_module_orbit_camera_takes_the_area_camera_style")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_synthetic_module(dir.path());
    // The ARE names CameraStyle 2; the content brings the table (made-up rows).
    let are_path = content.join(format!("{SYNTHETIC_AREA}.are"));
    let mut are = Gff::parse(&std::fs::read(&are_path).expect("read are")).expect("are parses");
    are.root.push("CameraStyle", Value::Int(2));
    std::fs::write(&are_path, are.to_bytes().expect("are encodes")).expect("write are");
    let mut table = TwoDa::new(
        ["name", "distance", "pitch", "height", "viewangle"]
            .map(str::to_owned)
            .to_vec(),
    );
    for row in [
        ["Default", "3.2", "83", "0.45", "55"],
        ["Other", "6.0", "80", "2", "55"],
        ["SynStyle", "4.0", "80", "1.0", "50"],
    ] {
        table.push_row(row.iter().map(|c| Some((*c).to_owned())).collect());
    }
    std::fs::write(
        content.join("camerastyle.2da"),
        table.to_binary().expect("2da encodes"),
    )
    .expect("write camerastyle");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/camera_style.tscn")
            .arg("--")
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}")),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    let value = |name: &str| -> String {
        out.text
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("camera_style: {name}=")))
            .unwrap_or_else(|| panic!("no `camera_style: {name}=` line (exit {:?})", out.status))
            .to_owned()
    };
    let number = |name: &str| -> f64 { value(name).parse().expect("a number") };
    // Row 2: run 4.0 m, rise 1.0 + (1.6 - 1.2) = 1.4 m. Radius sqrt(4.0^2 + 1.4^2) and pitch
    // -atan(1.4 / 4.0), written out (the workspace bans libm calls, ADR-0006).
    let (radius, pitch) = (4.237_924_020_083_42_f64, -0.336_674_819_386_73_f64);
    assert_eq!(value("view_row"), "2", "the core resolved row 2");
    assert!(
        (number("distance") - radius).abs() < 1e-3,
        "distance {}",
        value("distance")
    );
    assert!(
        (number("pitch") - pitch).abs() < 1e-3,
        "pitch {}",
        value("pitch")
    );
    assert!(
        (number("behind_distance") - radius).abs() < 1e-3,
        "cut to the default"
    );
    assert!(
        (number("behind_pitch") - pitch).abs() < 1e-3,
        "the area's pitch again"
    );
    // The row's view angle, also after a shot of a conversation had another.
    assert!((number("fov") - 50.0).abs() < 1e-3, "fov {}", value("fov"));
    assert!((number("fov_after_shot") - 50.0).abs() < 1e-3);
    // The player's own zoom and tilt stay near the row: 1.25 times as far, and
    // 20 degrees below the row's pitch, which is 10 below level.
    assert!((number("wheel_out") - radius * 1.25).abs() < 1e-3);
    assert!((number("wheel_in") - 2.0).abs() < 1e-3);
    let lowest = -30.0_f64.to_radians();
    assert!((number("drag_down") - lowest).abs() < 1e-3);
    // Mouse look sees the floor before the leader's feet, and the camera is no higher for it: only
    // its target is, by the 0.3 m of the shoulder.
    assert!((number("look_down") + 1.5).abs() < 1e-3);
    let (dragged, looked) = (number("rise_drag"), number("rise_look"));
    assert!(dragged > 0.5, "the camera rises {dragged}");
    assert!(
        looked > 0.5 && looked < dragged + 0.31,
        "the camera rises {looked}, and {dragged} after a drag"
    );
    assert_eq!(value("styled"), "1");
    assert_eq!(value("fallback"), "0");
    assert_eq!(value("clamped"), "0");
    for check in [
        "fov_missing_ok",
        "empty_is_empty",
        "bad_is_empty",
        "extreme_clamped",
        "tight_zoom_floor_ok",
    ] {
        assert_eq!(value(check), "true", "{check}");
    }
    assert!(number("tight_distance") >= 1.2, "the floor of a default");
}

/// The head turn's maths and its controller on a hand-built rig (effects-gaps,
/// provisional until confirmed against the original game): the angles and their
/// limits, the easing, the modifier over a keyed and an unkeyed pose, and the
/// controller's refusals and its return to rest. No game content.
#[test]
fn godot_headless_head_turn_smoke_runs_and_passes() {
    let Some(godot) = godot_or_skip("godot_headless_head_turn_smoke_runs_and_passes") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/head_turn.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "head turn smoke failed:\n{}", out.text);
    assert!(out.text.contains("HEAD_TURN_SMOKE_OK"), "{}", out.text);
    assert!(!out.text.contains("head_turn_smoke FAIL"), "{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
}

/// The clock hold on resting loops (A3) pauses and resumes only the players
/// that drive a clip: a dead creature's stopped head stays stopped after a
/// panel closes (a corpse's head looked around).
/// Hand-built players, no game content.
#[test]
fn godot_headless_clock_hold_smoke_runs_and_passes() {
    let Some(godot) = godot_or_skip("godot_headless_clock_hold_smoke_runs_and_passes") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/clock_hold.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "clock hold smoke failed:\n{}",
        out.text
    );
    assert!(out.text.contains("CLOCK_HOLD_SMOKE_OK"), "{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
}

/// A placeable's step from one one-frame pose loop to another slides
/// (the Hrakert Rift kolto pods' levels), and playing the
/// same pose again keeps the slide going. Hand-built players, no game content.
#[test]
fn godot_headless_pose_slide_smoke_runs_and_passes() {
    let Some(godot) = godot_or_skip("godot_headless_pose_slide_smoke_runs_and_passes") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/pose_slide.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "pose slide smoke failed:\n{}",
        out.text
    );
    assert!(out.text.contains("POSE_SLIDE_SMOKE_OK"), "{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
}

/// A conversation reaches the head turn through the real core: the player
/// follows the speaking creature, the creature looks at the player, nobody
/// follows anything outside a conversation, and a participant that cannot turn
/// (the synthetic appearance table has no `headtrack` column, and its models
/// have no head) is counted, not skipped silently.
#[test]
fn godot_headless_module_conversation_gives_heads_a_target() {
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;

    let Some(godot) = godot_or_skip("godot_headless_module_conversation_gives_heads_a_target")
    else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_skip_module(dir.path(), true);
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", &fixed_fps(), "--path"])
            .arg(project_dir())
            .arg("res://smoke/head_turn_module.tscn")
            .arg("--")
            .args(["--no-model-sprites", "--hold-clock=1", "--mute"])
            .arg(format!("--content={}", content.display()))
            .arg(format!("--cache={}", cache.display()))
            .arg(format!("--module={SYNTHETIC_MODULE}")),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    let value = |name: &str| -> String {
        out.text
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("head_turn_module: {name}=")))
            .unwrap_or_else(|| {
                panic!(
                    "no `head_turn_module: {name}=` line (exit {:?})",
                    out.status
                )
            })
            .to_owned()
    };
    assert_eq!(value("active"), "true");
    for check in [
        "entities",
        "player_follows_creature",
        "creature_looks_at_player",
        "refused",
        "appearance_known",
    ] {
        assert_eq!(value(check), "true", "{check}");
    }
}

/// The shared texture loader (`scripts/cache_textures.gd`, converter v19): loads the
/// synthetic fixture caches of both layouts (DDS and PNG) through one loader and checks
/// formats, mip counts, shared instances, the glTF texture and the version switch.
#[test]
fn godot_headless_cache_textures_load_both_layouts_through_one_loader() {
    let Some(godot) = godot_or_skip("godot_headless_cache_textures_load_both_layouts") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    cotoroid_assets::fixture::write_texture_fixture(dir.path()).expect("write the texture fixture");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/cache_textures.tscn")
            .arg("--")
            .arg(format!("--fixture={}", dir.path().display())),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "cache_textures smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("CACHE_TEXTURES_OK"),
        "cache_textures smoke did not print CACHE_TEXTURES_OK:\n{}",
        out.text
    );
}

/// ADR-0031 amendment 26: the "other content" modal of `scripts/save_forward.gd` in headless
/// Godot, with a stand-in world: its words and buttons for a save that can be brought forward and
/// for one that cannot, with and without the save's own content; a save of the content in use
/// loads unchecked; the choices reach the load; Esc chooses nothing; a refusal after a failed
/// exact load keeps its reason; the title's request carries the mode; a failed build of the kept
/// modules after an exact load ends the run with the choice (amendment 34).
#[test]
fn godot_headless_save_forward_modal() {
    let Some(godot) = godot_or_skip("godot_headless_save_forward_modal") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/save_forward.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "save_forward failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    assert!(out.text.contains("SAVE_FORWARD_OK"), "{}", out.text);
    let value = |name: &str| smoke_value(&out, "save_forward", name);
    assert_eq!(
        value("forward_buttons"),
        "Bring forward,Load without mods,Cancel"
    );
    let text = value("forward_text");
    assert!(
        text.contains("made with other content (k1-patched)")
            && text.contains("14 items changed: talk table, 12 conversations, 3 scripts"),
        "{text}"
    );
    assert_eq!(value("forward_no_own"), "Bring forward,Cancel");
    assert_eq!(
        value("modded_own_label"),
        "Bring forward,Load with its mods,Cancel"
    );
    assert_eq!(value("unsafe_buttons"), "Load without mods,Cancel");
    assert_eq!(value("unsafe_says_why"), "true");
    assert_eq!(value("unsafe_no_own"), "Cancel");
    assert_eq!(value("unsafe_no_own_reason"), "true");
    assert_eq!(
        value("same_content"),
        "modal=false chosen=[\"exact\"] checks=0"
    );
    assert_eq!(
        value("other_but_exact"),
        "modal=false chosen=[\"exact\"] checks=1"
    );
    assert_eq!(
        value("forward_modal"),
        "modal=true chosen=[] buttons=Forward,Own,Cancel focus=Forward"
    );
    assert_eq!(value("forward_own_chosen"), "chosen=[\"own\"] freed=true");
    assert_eq!(value("cancelled"), "chosen=[] freed=true");
    assert_eq!(value("forward_chosen"), "chosen=[\"forward\"]");
    assert_eq!(value("failure_refused"), "modal=false failed=[true]");
    assert_eq!(
        value("failure_unsafe"),
        "modal=true failed=[] buttons=Own,Cancel"
    );
    // The check on its worker: a notice from the start until it ends.
    assert_eq!(
        value("notice_up"),
        "name=SaveCheck buttons=Cancel bar=0.5 modal=false checks=0"
    );
    assert_eq!(
        value("notice_then_modal"),
        "notice=false modal=true chosen=[]"
    );
    assert_eq!(value("cancel_forgets"), "1");
    assert_eq!(value("forward_keeps"), "chosen=[\"forward\"] forgets=1");
    assert_eq!(
        value("notice_cancelled"),
        "notice=false modal=false chosen=[] cancels=1"
    );
    assert_eq!(value("notice_exact"), "modal=false chosen=[\"exact\"]");
    assert_eq!(
        value("notice_kept"),
        "paused=true buttons= back=[] then paused=false back=[true] choice=true"
    );
    assert_eq!(
        value("notice_veil"),
        "note=true bar=true got=0 then fit=forward"
    );
    assert_eq!(value("request_mode"), "forward");
    assert_eq!(value("choice"), "file=a.cotsav fit=unsafe again=true");
    // ADR-0031 amendment 34: the kept modules' build failed after an exact load.
    assert_eq!(
        value("kept_forward"),
        concat!(
            "back=[true] checked=1 file=pt.cotsav fit=forward ",
            "notice=Load failed: the content differs (content:program) ",
            "taken=Load failed: the content differs (content:program)"
        )
    );
    assert_eq!(
        value("kept_refused"),
        "back=[true] choice=false notice=Load failed: the kept modules' thread did not start"
    );
    assert_eq!(value("kept_no_file"), "back=[true] checked=0 choice=false");
}

/// Glowing (additive) surfaces in a transparent model view (the inventory) add their colour over the screen
/// behind and leaves dark texels see-through (the glow planes drew a black
/// star): `smoke/saber_ui_alpha.tscn` reads back rendered pixels, so it needs a window.
#[test]
#[ignore = "opens a window; run with --ignored"]
fn godot_saber_ui_alpha_renders_see_through() {
    let Some(godot) = godot_or_skip("godot_saber_ui_alpha_renders_see_through") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--resolution", "128x192", "--path"])
            .arg(project_dir())
            .arg("res://smoke/saber_ui_alpha.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "saber_ui_alpha failed:\n{}", out.text);
    assert!(
        out.text.contains("SABER_UI_ALPHA_OK"),
        "no OK line:\n{}",
        out.text
    );
}

/// The hover outline never shows through walls, yet still shows beside the box and
/// along its bottom edge against the floor: `smoke/halo_wall_look.tscn` reads back rendered pixels,
/// so it needs a window. It also compiles the outline shader for real.
#[test]
#[ignore = "opens a window; run with --ignored"]
fn godot_halo_wall_look_hides_the_outline_behind_a_wall() {
    let Some(godot) = godot_or_skip("godot_halo_wall_look_hides_the_outline_behind_a_wall") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--resolution", "256x256", "--path"])
            .arg(project_dir())
            .arg("res://smoke/halo_wall_look.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "halo_wall_look failed:\n{}", out.text);
    assert!(
        out.text.contains("HALO_WALL_LOOK_OK"),
        "no OK line:\n{}",
        out.text
    );
}

/// Character creation and the party screen's fallback style their preview bodies with the scene's
/// lighting node, as the world styles its models (modern drawing everywhere):
/// `smoke/preview_lighting.tscn`, synthetic models only.
#[test]
fn godot_preview_lighting_smoke_runs_and_passes() {
    let Some(godot) = godot_or_skip("godot_preview_lighting_smoke_runs_and_passes") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/preview_lighting.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "preview_lighting failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("PREVIEW_LIGHTING_SMOKE_OK"),
        "no OK line:\n{}",
        out.text
    );
}

/// An additive surface takes no fog: `smoke/additive_fog_look.tscn` draws additive quads
/// in fog and reads back pixels, so it needs a window.
#[test]
#[ignore = "opens a window; run with --ignored"]
fn godot_additive_fog_look_adds_no_fog() {
    let Some(godot) = godot_or_skip("godot_additive_fog_look_adds_no_fog") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--resolution", "96x96", "--path"])
            .arg(project_dir())
            .arg("res://smoke/additive_fog_look.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "additive_fog_look failed:
{}",
        out.text
    );
    assert!(
        out.text.contains("ADDITIVE_FOG_LOOK_OK"),
        "no OK line:
{}",
        out.text
    );
    assert!(
        !out.text.contains("SHADER ERROR") && !out.text.contains("SCRIPT ERROR"),
        "a script or shader failed:
{}",
        out.text
    );
}

/// In a fogged area the empty background shows as fully fogged geometry does:
/// `smoke/fog_background_look.tscn` renders a wall past the fog's end beside an empty half and reads
/// back pixels, so it needs a window.
#[test]
#[ignore = "opens a window; run with --ignored"]
fn godot_fog_background_look_matches_fog() {
    let Some(godot) = godot_or_skip("godot_fog_background_look_matches_fog") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--resolution", "96x96", "--path"])
            .arg(project_dir())
            .arg("res://smoke/fog_background_look.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "fog_background_look failed:
{}",
        out.text
    );
    assert!(
        out.text.contains("FOG_BACKGROUND_LOOK_OK"),
        "no OK line:
{}",
        out.text
    );
    assert!(
        !out.text.contains("SHADER ERROR") && !out.text.contains("SCRIPT ERROR"),
        "a script or shader failed:
{}",
        out.text
    );
}

/// The directional room light on actors (`shaders/actor_ambient.gdshaderinc`):
/// `smoke/actor_ambient_look.tscn` renders a synthetic sphere with Godot's own material and with
/// the converted one, and reads back pixels, so it needs a window.
#[test]
#[ignore = "opens a window; run with --ignored"]
fn godot_actor_ambient_look_matches_and_lights() {
    let Some(godot) = godot_or_skip("godot_actor_ambient_look_matches_and_lights") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--resolution", "96x96", "--path"])
            .arg(project_dir())
            .arg("res://smoke/actor_ambient_look.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "actor_ambient_look failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("ACTOR_AMBIENT_LOOK_OK"),
        "no OK line:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SHADER ERROR"),
        "a shader failed to compile:\n{}",
        out.text
    );
}

/// The brightness of a lightmapped surface (`shaders/lightmap_light.gdshaderinc`):
/// `smoke/baked_light_look.tscn` draws synthetic greys with both lightmap shaders and reads back
/// pixels, so it needs a window.
#[test]
#[ignore = "opens a window; run with --ignored"]
fn godot_baked_light_look_is_the_stored_product() {
    let Some(godot) = godot_or_skip("godot_baked_light_look_is_the_stored_product") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--resolution", "96x96", "--path"])
            .arg(project_dir())
            .arg("res://smoke/baked_light_look.tscn"),
        Duration::from_secs(90),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "baked_light_look failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("BAKED_LIGHT_LOOK_OK"),
        "no OK line:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SHADER ERROR"),
        "a shader failed to compile:\n{}",
        out.text
    );
}

// ---- KotOR II crafting screen (ADR-0065) ----

/// The crafting tabs of the upgrade screen against a stand-in world: which tabs the
/// core's station and flags leave, the recipe list and its greyed rows, Create, the
/// breakdown with its confirm step, the footer's lines, a lab station (no module, no
/// content, no game files).
#[test]
fn godot_headless_craft_screen_stand_in_world() {
    let Some(godot) = godot_or_skip("godot_headless_craft_screen_stand_in_world") else {
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/craft_smoke.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "craft_smoke failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let value = |name: &str| smoke_value(&out, "craft_smoke", name);
    assert_eq!(
        value("workbench_tabs"),
        "Upgrade,Create,Break down shown=true tab=upgrade title=Workbench"
    );
    assert_eq!(
        value("create_order"),
        "Beta kit,Gamma kit,Alpha kit,Zeta kit"
    );
    assert_eq!(value("create_row_sub"), "4  /  Repair 2");
    assert_eq!(value("create_icons"), "false,false,false,true");
    assert_eq!(value("create_header"), "Components  20");
    assert_eq!(
        value("create_blocked"),
        "Beta=false,Gamma=true,Alpha=true,Zeta=false"
    );
    assert_eq!(
        value("create_enabled_first"),
        "true cost=Cost: 4 components (you have 20)"
    );
    assert_eq!(value("create_command"), "[[\"craft\", 1]]");
    assert_eq!(
        value("create_blocked_detail"),
        "disabled=true skill=true pieces=true"
    );
    assert_eq!(value("short_of_pieces"), "true");
    assert_eq!(value("made_message"), "Made Beta kit. ok=true");
    assert_eq!(
        value("craft_refusal"),
        "Your skill is too low to make that. red=true"
    );
    assert_eq!(value("break_list"), "2 first=Old blaster/+3");
    assert_eq!(value("break_gives"), "true");
    assert_eq!(value("break_asks"), "confirm=true warning=true calls=0");
    assert_eq!(value("break_cancel"), "back=true calls=0");
    assert_eq!(value("break_command"), "[[\"break\", 51]]");
    assert_eq!(value("broke_message"), "Broken down into 7 components.");
    assert_eq!(value("break_refusal"), "Take its upgrades out first.");
    assert_eq!(value("break_rebuilds"), "1 chosen=Gives 3 components");
    assert_eq!(value("break_empty"), "true");
    assert_eq!(value("close"), "[[\"close\"]]");
    assert_eq!(value("upgrade_off"), "Create,Break down tab=create");
    assert_eq!(value("upgrade_off_refuses_tab"), "create");
    assert_eq!(
        value("creation_off"),
        "tabs=[\"upgrade\"] shown=false tab=upgrade"
    );
    assert_eq!(
        value("lab"),
        "Create,Break down tab=create title=Lab station head=Chemicals  20"
    );
    assert_eq!(value("lab_cost"), "true");
    assert_eq!(
        value("no_crafting"),
        "tabs=[\"upgrade\"] shown=false title=Upgrade items"
    );
}
