// SPDX-License-Identifier: GPL-3.0-or-later

//! Mutated synthetic saves never panic a save start, and the same bytes
//! always give the same outcome (ADR-0021 decision 3; a save is untrusted
//! input, ADR-0008 section 2). No game content.

use crate::save_common;

use std::path::Path;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, load_from_save, run_scheduled};
use cotoroid_formats::erf::ErfKind;
use cotoroid_save::container::{ErfArchive, ErfEntry, TYPE_ARE, TYPE_GIT, TYPE_IFO, TYPE_SAV};
use cotoroid_save::{OriginalSave, SaveImage};
use proptest::prelude::*;
use save_common::{TestModule, content, module_state, save};

/// Where a mutation lands.
#[derive(Debug, Clone, Copy)]
enum Target {
    Nfo,
    Globals,
    Party,
    SaveGame,
    /// The saved GIT, inside the nested module archive.
    Git,
    /// The saved module IFO, inside the nested module archive.
    Ifo,
}

fn target() -> impl Strategy<Value = Target> {
    prop_oneof![
        Just(Target::Nfo),
        Just(Target::Globals),
        Just(Target::Party),
        Just(Target::SaveGame),
        Just(Target::Git),
        Just(Target::Ifo),
    ]
}

/// A mutation: flip bytes at the given positions (modulo the length) and
/// optionally truncate to a fraction (per mille) of the length.
#[derive(Debug, Clone)]
struct Mutation {
    flips: Vec<(usize, u8)>,
    keep_per_mille: Option<u16>,
}

fn mutation() -> impl Strategy<Value = Mutation> {
    (
        proptest::collection::vec((any::<usize>(), 1u8..=255), 0..6),
        proptest::option::of(0u16..1000),
    )
        .prop_map(|(flips, keep_per_mille)| Mutation {
            flips,
            keep_per_mille,
        })
}

fn mutate(bytes: &mut Vec<u8>, m: &Mutation) {
    if bytes.is_empty() {
        return;
    }
    for (at, x) in &m.flips {
        let i = at % bytes.len();
        bytes[i] ^= x;
    }
    if let Some(k) = m.keep_per_mille {
        let keep = bytes.len() * usize::from(k) / 1000;
        bytes.truncate(keep);
    }
}

fn write_mutated(dir: &Path, m: &TestModule, t: Target, mu: &Mutation) -> std::path::PathBuf {
    let state = module_state(m, true);
    let s = save();
    let path = state.write_save(&s, dir).expect("writes");
    let file = |name: &str| path.join(name);
    let rewrite = |name: &str| {
        let mut b = std::fs::read(file(name)).expect("read");
        mutate(&mut b, mu);
        std::fs::write(file(name), b).expect("write");
    };
    match t {
        Target::Nfo => rewrite("savenfo.res"),
        Target::Globals => rewrite("GLOBALVARS.res"),
        Target::Party => rewrite("PARTYTABLE.res"),
        Target::SaveGame => rewrite("SAVEGAME.sav"),
        Target::Git | Target::Ifo => {
            let mut nested = ErfArchive::new(ErfKind::Mod, 125, 200);
            let mut ifo = state
                .ifo
                .clone()
                .expect("ifo")
                .to_bytes()
                .expect("ifo bytes");
            let mut git = state.git.to_bytes().expect("git bytes");
            match t {
                Target::Git => mutate(&mut git, mu),
                _ => mutate(&mut ifo, mu),
            }
            nested
                .entries
                .extend(ErfEntry::new("Module", TYPE_IFO, ifo));
            nested.entries.extend(ErfEntry::new(
                &state.area,
                TYPE_ARE,
                state.are.to_bytes().expect("are"),
            ));
            nested
                .entries
                .extend(ErfEntry::new(&state.area, TYPE_GIT, git));
            let mut outer = s.savegame_archive();
            if let Some(e) = outer
                .entries
                .iter_mut()
                .find(|e| e.res_type == TYPE_SAV && e.name() == s.info.last_module)
            {
                e.data = nested.to_bytes().expect("nested");
            }
            std::fs::write(file("SAVEGAME.sav"), outer.to_bytes().expect("outer")).expect("write");
        }
    }
    path
}

/// The outcome of a start and a short run: the hash and the report, or the
/// refusal's code.
fn outcome(m: &TestModule, path: &Path) -> Result<(String, String), String> {
    let save = OriginalSave::open(path).map_err(|e| format!("open:{}", e.code()))?;
    let image = SaveImage::read(&save).map_err(|e| e.code())?;
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Fallback,
            ..ScriptConfig::default()
        },
    };
    let started = load_from_save(&m.manager(), &image, 3, &options).map_err(|e| e.code())?;
    let report = format!("{:?}", started.report);
    let run = run_scheduled(started.loaded.world, &[], 30).map_err(|e| e.to_string())?;
    Ok((run.hash, report))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn mutated_saves_never_panic_and_start_deterministically(t in target(), mu in mutation()) {
        let m = content();
        let a = tempfile::tempdir().expect("tmp");
        let b = tempfile::tempdir().expect("tmp");
        let pa = write_mutated(a.path(), &m, t, &mu);
        let pb = write_mutated(b.path(), &m, t, &mu);
        let first = outcome(&m, &pa);
        let again = outcome(&m, &pa);
        let copy = outcome(&m, &pb);
        prop_assert_eq!(&first, &again);
        prop_assert_eq!(&first, &copy);
    }
}
