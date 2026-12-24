// SPDX-License-Identifier: GPL-3.0-or-later

//! `module scripts` and the script summary of `module run` on the synthetic
//! module with hand-assembled scripts (ADR-0012). No game content.

// The core's synthetic script module and statement compiler (test-only).
use crate::scripts_common;

use cotoroid_cli::module_scripts::{render_hooks, render_script_run, render_trace};
use cotoroid_core::run_scheduled_keep;
use cotoroid_core::script::ScriptMode;
use scripts_common::{E, TestModule, act, d, print};

fn module() -> TestModule {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            print("load"),
            d("TestNotImplemented", vec![E::I(1)]),
            d("DelayCommand", vec![E::F(1.0), act(vec![print("later")])]),
        ],
    )
    .script("t_hb", vec![d("TestNotImplemented", vec![E::I(2)])])
    .on_module_load("t_load")
    .hook("syn_c.utc", "ScriptHeartbeat", "t_hb")
    .hook("syn_p.utp", "OnUserDefined", "t_missing");
    m
}

#[test]
fn module_scripts_lists_hooks_by_owner_with_resref_names() {
    let loaded = module().load(ScriptMode::Fallback);
    let text = render_hooks(&loaded);
    println!("{text}");
    assert!(text.starts_with("scripts: on; registry "), "{text}");
    assert!(
        text.contains("scripts named 3, loaded 2, missing 1, unreadable 0"),
        "{text}"
    );
    assert!(
        text.contains("Mod_OnModLoad (fired): 1 object(s): t_load"),
        "{text}"
    );
    assert!(
        text.contains("ScriptHeartbeat (fired): 1 object(s): t_hb"),
        "{text}"
    );
    assert!(text.contains("t_missing (missing)"), "{text}");
    assert!(text.contains("missing script: t_missing"), "{text}");
    assert!(
        text.contains("globals declared: boolean=1 number=1 string=1"),
        "{text}"
    );
}

#[test]
fn module_run_summary_counts_runs_continuations_and_fallbacks() {
    let loaded = module().load(ScriptMode::Fallback);
    let (report, world) = run_scheduled_keep(loaded.world, &[], 720).expect("run");
    let text = render_script_run(&loaded.report.scripts, world.script_stats(), &report, 5);
    println!("{text}");
    // t_load at tick 1, its continuation at tick 61, and the heartbeat of a creature, which
    // falls every 3.0 to 4.2 s, three times in 720 ticks with this seed.
    assert!(
        text.contains("script runs: 5 (completed 5, aborted 0, budget exhausted 0)"),
        "{text}"
    );
    assert!(
        text.contains("runs by source: Heartbeat=3 ModuleLoad=1 delay=1"),
        "{text}"
    );
    assert!(
        text.contains("continuations: scheduled delay=1; run 1; dropped none"),
        "{text}"
    );
    assert!(text.contains("   1. TestNotImplemented 4"), "{text}");
    assert!(!text.contains("WARNING"), "{text}");
    let trace = render_trace(&report.events);
    assert!(
        trace.contains("trace: tick 1 t_load on module via ModuleLoad -> completed"),
        "{trace}"
    );
    assert!(
        trace.contains("trace: tick 61 t_load on module via delay -> completed"),
        "{trace}"
    );

    // Strict mode aborts the scripts at the unimplemented routine instead (t_load and the
    // creature's three heartbeats).
    let strict = module().load(ScriptMode::Strict);
    let (report, world) = run_scheduled_keep(strict.world, &[], 720).expect("run");
    let text = render_script_run(&strict.report.scripts, world.script_stats(), &report, 5);
    assert!(
        text.contains("script runs: 4 (completed 0, aborted 4,"),
        "{text}"
    );
    assert!(text.contains("continuations: scheduled none"), "{text}");
}
