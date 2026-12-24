// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! T1 (licensed data, local only): every NCS in both reference installs
//! decodes and re-encodes byte for byte, every jump lands on an instruction
//! start, the action registry builds from the install's own `nwscript.nss`,
//! and every `ACTION` id found in a winning script is in the registry.
//!
//! The test does nothing unless the checkout's own `config/local.paths.toml`
//! names the `k1-vanilla` or `k1-patched` install (it prints a `SKIPPED:`
//! line). Output is counts only.
//!
//! ```text
//! cargo test --release -p cotoroid-cli --test integration t1_ncs:: -- --nocapture
//! ```

use std::path::{Path, PathBuf};

use cotoroid_cli::ncs_cmd;
use cotoroid_resources::{ContentProfile, ProfileId, ResourceManager, StackOptions, find_path_ci};

fn installs() -> Vec<(ProfileId, PathBuf)> {
    [ProfileId::K1Vanilla, ProfileId::K1Patched]
        .into_iter()
        .filter_map(|id| {
            cotoroid_resources::developer_install(Path::new(env!("CARGO_MANIFEST_DIR")), id)
                .map(|root| (id, root))
        })
        .filter(|(_, root)| find_path_ci(root, "chitin.key").is_some_and(|p| p.is_file()))
        .collect()
}

#[test]
fn every_ncs_round_trips_and_every_action_id_is_in_the_registry() {
    let found = installs();
    if found.is_empty() {
        eprintln!("SKIPPED: a config/local.paths.toml naming the install is needed");
        return;
    }
    for (id, root) in found {
        let profile = ContentProfile {
            id,
            install_root: root,
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        };
        let scan = ncs_cmd::scan_profile(&profile, StackOptions::default(), true).unwrap();
        let t = scan.totals();
        println!(
            "{id}: ncs {} decoded {} failed {} byte-exact {} bad-jump scripts {} instructions {}",
            t.scripts, t.ok, t.failed, t.byte_exact, t.flow_violations, scan.instructions
        );
        assert!(scan.is_clean(), "{id}: {}", scan.render(&profile));
        assert!(t.scripts > 1000, "{id}: suspiciously few scripts");

        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let loaded = ncs_cmd::load_registry(&manager).unwrap();
        println!(
            "{id}: registry routines {} constants {}",
            loaded.registry.routines().len(),
            loaded.registry.constants().len()
        );
        drop(manager);
        let freq = ncs_cmd::frequency(&profile, StackOptions::default(), &loaded.registry).unwrap();
        println!(
            "{id}: winning scripts {} call sites {} routines called {}",
            freq.scripts,
            freq.call_sites,
            freq.by_routine.len()
        );
        assert_eq!(freq.failed_scripts, 0, "{id}");
        assert_eq!(freq.unknown_id_sites, 0, "{id}");
        assert!(freq.call_sites > 0);
    }
}

/// Every winning script runs on the VM with the stub host. No
/// script fails to decode or runs out of budget, and every abort falls in a
/// category that `specs/ncs-vm.md` section 9 explains (stub zeros reaching a
/// float division; content compiled against another prototype).
#[test]
fn every_winning_script_runs_on_the_stub_host() {
    use cotoroid_cli::ncs_run::{RunAllSummary, run_all};
    use cotoroid_ncs::vm::Limits;
    for (id, root) in installs() {
        let profile = ContentProfile {
            id,
            install_root: root,
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        };
        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let registry = ncs_cmd::load_registry(&manager).unwrap().registry;
        drop(manager);
        let runs = run_all(&profile, &registry, Limits::default(), 1, None, None).unwrap();
        let s = RunAllSummary::of(&runs, &registry);
        println!(
            "{id}: scripts {} completed {:?} aborts {:?} followed {:?}",
            s.scripts,
            s.outcomes.get("completed"),
            s.aborts
                .iter()
                .map(|(k, (n, _))| (k.as_str(), *n))
                .collect::<Vec<_>>(),
            s.followed
        );
        assert!(s.scripts > 1000, "{id}");
        assert_eq!(s.decode_failures, 0, "{id}");
        assert!(!s.outcomes.contains_key("budget_exhausted"), "{id}");
        for kind in s.aborts.keys() {
            assert!(
                ["division_by_zero", "type_mismatch"].contains(&kind.as_str()),
                "{id}: uncategorised abort kind {kind}"
            );
        }
        for detail in s.abort_details.keys() {
            assert!(
                detail == "division_by_zero DIVFF"
                    || detail == "type_mismatch ACTION expected int found object",
                "{id}: uncategorised abort {detail}"
            );
        }
    }
}

/// The world-free handlers bind to the install's own
/// `nwscript.nss` without an extra or mismatched handler (ADR-0009), and with
/// them installed every winning script still runs: nothing fails to decode or
/// runs out of budget, the aborts are the two known categories, and a
/// fraction of the calls is answered by real handlers. The stub-zero `DIVFF`
/// aborts that came from conversions are gone (fewer than the 34 and 35 of
/// the stub-only survey).
#[test]
fn every_winning_script_runs_with_the_world_free_handlers() {
    use cotoroid_cli::ncs_run::{RunAllSummary, bind_world_free, run_all};
    use cotoroid_ncs::vm::Limits;
    for (id, root) in installs() {
        let profile = ContentProfile {
            id,
            install_root: root,
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        };
        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let registry = ncs_cmd::load_registry(&manager).unwrap().registry;
        drop(manager);
        let binding = bind_world_free(&registry).unwrap();
        assert!(binding.report().extra.is_empty(), "{id}");
        assert!(binding.report().mismatched.is_empty(), "{id}");
        assert!(binding.bound_count() > 100, "{id}");
        let runs = run_all(
            &profile,
            &registry,
            Limits::default(),
            1,
            Some(&binding),
            None,
        )
        .unwrap();
        let s = RunAllSummary::of(&runs, &registry);
        println!(
            "{id}: scripts {} completed {:?} aborts {:?} handled {}",
            s.scripts,
            s.outcomes.get("completed"),
            s.aborts
                .iter()
                .map(|(k, (n, _))| (k.as_str(), *n))
                .collect::<Vec<_>>(),
            s.handled_calls
        );
        assert!(s.scripts > 1000, "{id}");
        assert_eq!(s.decode_failures, 0, "{id}");
        assert!(!s.outcomes.contains_key("budget_exhausted"), "{id}");
        assert!(s.handled_calls > 1000, "{id}");
        for detail in s.abort_details.keys() {
            assert!(
                detail == "division_by_zero DIVFF"
                    || detail == "type_mismatch ACTION expected int found object",
                "{id}: uncategorised abort {detail}"
            );
        }
        let divisions = s.aborts.get("division_by_zero").map_or(0, |(n, _)| *n);
        assert!(divisions < 34, "{id}: {divisions} DIVFF aborts");
    }
}
