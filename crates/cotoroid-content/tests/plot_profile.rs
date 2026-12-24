// SPDX-License-Identifier: GPL-3.0-or-later

//! `run_profile_with` and the plot-route graph over a synthetic install on
//! disk: a chitin with the registry, a journal and a script, two modules
//! (`.mod` capsules) linked by a door, and the same install without a
//! registry.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use common::{NSS, Obj, add_journal, are, blueprint, git, ifo, jrl, script, start_module};
use cotoroid_content::report::{
    PLOT_JOURNAL_END_REACHABLE, PLOT_MODULES_REACHABLE, PLOT_TRANSITIONS_TARGET,
};
use cotoroid_content::{RunOptions, Selection, run_profile, run_profile_with};
use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::erf::{Erf, ErfKind};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::resref::ResRef16;
use cotoroid_resources::{ContentProfile, ProfileId, StackOptions};

const NSS_TYPE: u16 = 2009;
const NCS: u16 = 2010;
const IFO: u16 = 2014;
const ARE: u16 = 2012;
const GIT: u16 = 2023;
const JRL: u16 = 2056;
const UTD: u16 = 2042;

fn mod_with(items: Vec<(&str, u16, Vec<u8>)>) -> Vec<u8> {
    let mut m = Erf::new(ErfKind::Mod);
    for (n, t, d) in items {
        m.push(ResRef16::new(n).unwrap(), t, d);
    }
    m.to_bytes().unwrap()
}

fn install(root: &Path, with_registry: bool) {
    let reg = common::registry();
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::create_dir_all(root.join("modules")).unwrap();
    let mut resources = vec![BifResource {
        res_type: u32::from(JRL),
        data: jrl(&[("q1", &[(1, false), (2, true)])]),
    }];
    let mut names = vec![("global", JRL)];
    if with_registry {
        resources.push(BifResource {
            res_type: u32::from(NSS_TYPE),
            data: NSS.as_bytes().to_vec(),
        });
        names.push(("nwscript", NSS_TYPE));
    }
    let bif = Bif { resources };
    let bytes = bif.to_bytes_as(0).unwrap();
    std::fs::write(root.join("data/a.bif"), &bytes).unwrap();
    let key = KeyFile {
        bifs: vec![KeyBifEntry {
            file_size: u32::try_from(bytes.len()).unwrap(),
            name: r"data\a.bif".into(),
            drives: 1,
        }],
        resources: names
            .iter()
            .enumerate()
            .map(|(i, (n, t))| KeyEntry {
                resref: ResRef16::new(n).unwrap(),
                res_type: *t,
                resource_id: KeyEntry::make_id(0, u32::try_from(i).unwrap()),
            })
            .collect(),
        ..KeyFile::default()
    };
    std::fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();

    // m01: a door to m02 and to a module that does not exist; its load
    // script sets q1 entry 1.
    let load = script(&add_journal(&reg, "q1", 1));
    let go = script(&start_module(&reg, "m02", "wp"));
    let m01 = mod_with(vec![
        ("module", IFO, ifo(&["a1"], &[("Mod_OnModLoad", "s_load")])),
        ("a1", ARE, are(&[])),
        (
            "a1",
            GIT,
            git(&[
                Obj {
                    list: "Door List",
                    template: "d1",
                    tag: "D1",
                    link_module: "m02",
                    link_to: "WP",
                },
                Obj {
                    list: "Door List",
                    template: "d1",
                    tag: "D2",
                    link_module: "m_nowhere",
                    link_to: "WP",
                },
            ]),
        ),
        ("d1", UTD, blueprint("UTD ", "D1", &[], "")),
        ("s_load", NCS, common::bytes(&load)),
        ("s_go", NCS, common::bytes(&go)),
    ]);
    std::fs::write(root.join("modules/m01.mod"), m01).unwrap();
    // m02: sets the end entry.
    let end = script(&add_journal(&reg, "q1", 2));
    let m02 = mod_with(vec![
        ("module", IFO, ifo(&["a2"], &[("Mod_OnModLoad", "s_end")])),
        ("a2", ARE, are(&[])),
        ("a2", GIT, git(&[])),
        ("s_end", NCS, common::bytes(&end)),
    ]);
    std::fs::write(root.join("modules/m02.mod"), m02).unwrap();
}

fn profile(root: &Path) -> ContentProfile {
    ContentProfile {
        id: ProfileId::K1Patched,
        install_root: root.to_path_buf(),
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    }
}

#[test]
fn all_with_plot_adds_the_plot_invariants() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), true);
    let p = profile(dir.path());
    let opts = RunOptions {
        plot: true,
        plot_from: None,
    };
    let r = run_profile_with(&p, &Selection::All, StackOptions::default(), &opts).unwrap();
    assert!(r.notes.iter().all(|n| !n.contains("plot")), "{:?}", r.notes);
    let plot = r.plot.as_ref().expect("plot ran");
    let cf = |id: &str| {
        let x = &plot.report.results[id];
        (x.checked, x.failed)
    };
    // m01 leads to m02 and to m_nowhere; m01 is the only root.
    assert_eq!(plot.summary.start.modules, vec!["m01".to_owned()]);
    assert_eq!(cf(PLOT_MODULES_REACHABLE), (2, 0));
    assert_eq!(cf(PLOT_JOURNAL_END_REACHABLE), (1, 0));
    assert_eq!(cf(PLOT_TRANSITIONS_TARGET), (2, 1));
    assert_eq!(plot.summary.end_entries, 1);
    assert_eq!(plot.summary.end_entries_reached, 1);

    // Starting at m02 alone: m01 is not reached.
    let opts = RunOptions {
        plot: true,
        plot_from: Some("M02".into()),
    };
    let r = run_profile_with(&p, &Selection::All, StackOptions::default(), &opts).unwrap();
    let plot = r.plot.unwrap();
    assert_eq!(plot.summary.start.how, "requested");
    assert_eq!(plot.report.results[PLOT_MODULES_REACHABLE].failed, 1);
}

#[test]
fn the_plot_is_off_by_default_and_for_a_module_selection() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), true);
    let p = profile(dir.path());
    let r = run_profile(&p, &Selection::All, StackOptions::default()).unwrap();
    assert!(r.plot.is_none());
    let opts = RunOptions {
        plot: true,
        plot_from: None,
    };
    let r = run_profile_with(
        &p,
        &Selection::Modules(vec!["m01".into()]),
        StackOptions::default(),
        &opts,
    )
    .unwrap();
    assert!(r.plot.is_none());
}

#[test]
fn a_missing_registry_is_a_note_not_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), false);
    let opts = RunOptions {
        plot: true,
        plot_from: None,
    };
    let r = run_profile_with(
        &profile(dir.path()),
        &Selection::All,
        StackOptions::default(),
        &opts,
    )
    .unwrap();
    assert!(r.plot.is_none());
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("plot-route graph was not built") && n.contains("nwscript.nss")),
        "{:?}",
        r.notes
    );
}
