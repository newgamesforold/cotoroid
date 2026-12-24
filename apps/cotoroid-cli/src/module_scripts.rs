// SPDX-License-Identifier: GPL-3.0-or-later

//! Script reports of `module run` and `module scripts` (ADR-0012).
//!
//! Output is counts, routine names (an interface, ADR-0009), script and
//! hook resref names and labels; never text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cotoroid_core::script::{ScriptLoadReport, ScriptStats};
use cotoroid_core::{LoadedModule, RunReport};
use cotoroid_protocol::{CoreEvent, ScriptObject, ScriptOutcome, ScriptSource};

fn pairs(map: &BTreeMap<String, u64>) -> String {
    if map.is_empty() {
        return "none".into();
    }
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn index_counts(map: &BTreeMap<i32, u64>) -> String {
    let total: u64 = map.values().sum();
    if total == 0 {
        return "0".into();
    }
    let list: Vec<String> = map.iter().map(|(i, n)| format!("[{i}]={n}")).collect();
    format!("{total} ({})", list.join(" "))
}

fn percent(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "n/a".into();
    }
    // Two decimals with integer arithmetic.
    let bp = part.saturating_mul(10_000) / whole;
    format!("{}.{:02}%", bp / 100, bp % 100)
}

/// The script lines of a load (`module load` and `module run`).
#[must_use]
pub fn render_script_load(s: &ScriptLoadReport) -> String {
    let mut out = String::new();
    if !s.enabled {
        let _ = writeln!(
            out,
            "scripts: off ({})",
            s.disabled_reason.as_deref().unwrap_or("not requested")
        );
        return out;
    }
    let fp = s.fingerprint.as_deref().unwrap_or("");
    let _ = writeln!(
        out,
        "scripts: on; registry {} routines (fingerprint {}...), {} implemented ({} by the core, {} world-free from cotoroid-ncs)",
        s.routines,
        &fp[..fp.len().min(16)],
        s.implemented,
        s.implemented_core,
        s.implemented_world_free
    );
    let a = &s.animations;
    let _ = writeln!(
        out,
        "animation timing: {} entity models read ({} with animations, {} files missing, {} unreadable)",
        a.models, a.with_animations, a.missing, a.unreadable
    );
    let fired = s.hooks.iter().filter(|h| h.fired).count();
    let instance = s.hooks.iter().filter(|h| h.from_instance).count();
    let _ = writeln!(
        out,
        "hooks: {} fields ({} fired by the core, {} from GIT instances, {} mistyped); scripts named {}, loaded {}, missing {}, unreadable {}",
        s.hooks.len(),
        fired,
        instance,
        s.mistyped_hooks,
        s.scripts_named,
        s.scripts_loaded,
        s.scripts_missing.len(),
        s.scripts_unreadable.len()
    );
    let globals: Vec<String> = s.globals.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let _ = writeln!(
        out,
        "globals declared: {}; local tables read {}; polygons {} (occupied at load {}); jobs queued at load {}",
        if globals.is_empty() {
            "none".into()
        } else {
            globals.join(" ")
        },
        s.var_tables,
        s.polygons,
        s.inside_at_load,
        s.queued_at_load
    );
    out.push_str(&crate::module_dialogue::render_totals(&s.dialogues));
    out.push('\n');
    out
}

/// Counts derived from the event stream of a run.
#[derive(Debug, Default)]
struct EventCounts {
    runs: u64,
    by_source: BTreeMap<String, u64>,
    outcomes: BTreeMap<String, u64>,
    unimplemented: BTreeMap<String, u64>,
    dropped: BTreeMap<String, u64>,
    budget_hits: u64,
    destroyed: u64,
    entered: u64,
    exited: u64,
}

fn source_label(s: &ScriptSource) -> String {
    match s {
        ScriptSource::Hook(h) => format!("{h:?}"),
        ScriptSource::Delay => "delay".into(),
        ScriptSource::Assign => "assign".into(),
        ScriptSource::DoCommand => "do_command".into(),
        ScriptSource::Dialogue(role) => format!("dialogue:{role:?}"),
        ScriptSource::Spell(spell) => format!("spell:{spell}"),
        ScriptSource::PartySelection => "party_selection".into(),
        ScriptSource::GalaxyMap => "galaxy_map".into(),
        ScriptSource::Pazaak => "pazaak".into(),
        ScriptSource::RapidTransit => "rapid_transit".into(),
        ScriptSource::MapOpened => "map_opened".into(),
    }
}

pub(crate) fn outcome_label(o: &ScriptOutcome) -> String {
    match o {
        ScriptOutcome::Completed => "completed".into(),
        ScriptOutcome::BudgetExhausted => "budget_exhausted".into(),
        ScriptOutcome::Aborted { kind, .. } => format!("aborted:{kind}"),
    }
}

fn count_events(events: &[CoreEvent]) -> EventCounts {
    let mut c = EventCounts::default();
    let bump = |m: &mut BTreeMap<String, u64>, k: String| *m.entry(k).or_insert(0) += 1;
    for e in events {
        match e {
            CoreEvent::ScriptRan {
                source, outcome, ..
            } => {
                c.runs += 1;
                bump(&mut c.by_source, source_label(source));
                bump(&mut c.outcomes, outcome_label(outcome));
            }
            CoreEvent::ScriptActionUnimplemented { routine, .. } => {
                bump(&mut c.unimplemented, routine.clone());
            }
            CoreEvent::ContinuationDropped { reason, .. } => {
                bump(&mut c.dropped, format!("{reason:?}"));
            }
            CoreEvent::ScriptBudgetHit { .. } => c.budget_hits += 1,
            CoreEvent::EntityDestroyed { .. } => c.destroyed += 1,
            CoreEvent::TriggerEntered { .. } => c.entered += 1,
            CoreEvent::TriggerExited { .. } => c.exited += 1,
            _ => {}
        }
    }
    c
}

/// The top `n` entries of a count map, largest first, ties by name.
#[must_use]
pub fn top(map: &BTreeMap<String, u64>, n: usize) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = map.iter().map(|(k, c)| (k.clone(), *c)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(n);
    v
}

/// The script summary of a `module run`.
#[must_use]
pub fn render_script_run(
    load: &ScriptLoadReport,
    stats: Option<&ScriptStats>,
    report: &RunReport,
    top_n: usize,
) -> String {
    let mut out = render_script_load(load);
    let Some(stats) = stats else {
        return out;
    };
    let ev = count_events(&report.events);
    let aborted: u64 = stats.aborted.values().sum();
    let _ = writeln!(
        out,
        "script runs: {} (completed {}, aborted {}, budget exhausted {}); per-tick budget hits {}",
        stats.runs, stats.completed, aborted, stats.budget_exhausted, stats.tick_budget_hits
    );
    let _ = writeln!(out, "aborted by reason: {}", pairs(&stats.aborted));
    for ((script, kind), offset) in &stats.abort_sites {
        let at = offset.map_or_else(|| "-".to_owned(), |o| o.to_string());
        let _ = writeln!(out, "abort site: {script} {kind} at offset {at}");
    }
    let _ = writeln!(out, "runs by source: {}", pairs(&ev.by_source));
    let _ = writeln!(
        out,
        "continuations: scheduled {}; run {}; dropped {}",
        pairs(&stats.continuations_scheduled),
        stats.continuations_run,
        pairs(&stats.continuations_dropped)
    );
    let total = stats.implemented_calls + stats.fallback_calls;
    let _ = writeln!(
        out,
        "action calls: {} (implemented {}, fallback {}; implemented share {}); distinct implemented {}, distinct fallback {}",
        total,
        stats.implemented_calls,
        stats.fallback_calls,
        percent(stats.implemented_calls, total),
        stats.implemented_by_routine.len(),
        stats.fallback_by_routine.len()
    );
    let _ = writeln!(
        out,
        "world-free calls (answered by cotoroid-ncs handlers): {}; animations started {}, length unavailable {}, unknown constants {}, on non-entities {}; log entries dropped {}",
        stats.world_free_calls,
        stats.animations_started,
        stats.animation_length_unavailable,
        index_counts(&stats.animations_unknown),
        stats.animation_no_entity,
        stats.log_dropped
    );
    let ex = &stats.execute;
    let depths = ex
        .by_depth
        .iter()
        .map(|(d, n)| format!("{d}={n}"))
        .collect::<Vec<_>>()
        .join(" ");
    let _ = writeln!(
        out,
        "execute script: load sites {} (constant {}), names {}, newly loaded {}, missing {}, unreadable {}; calls {}, started {} (failed {}), refused {}, invalid target {}, missing at run time {}; depth {}; run-var reads {}, listen-pattern reads {}",
        load.execute.sites,
        load.execute.sites_constant,
        load.execute.named,
        load.execute.loaded,
        load.execute.missing.len(),
        load.execute.unreadable.len(),
        ex.calls,
        ex.started,
        ex.failed,
        ex.refused,
        ex.invalid_target,
        pairs(&ex.missing),
        if depths.is_empty() { "none" } else { &depths },
        ex.run_var_reads,
        ex.listen_pattern_reads
    );
    let _ = writeln!(out, "top fallback routines:");
    for (i, (name, n)) in top(&stats.fallback_by_routine, top_n).iter().enumerate() {
        let _ = writeln!(out, "  {:>2}. {name} {n}", i + 1);
    }
    let _ = writeln!(out, "top implemented routines:");
    for (i, (name, n)) in top(&stats.implemented_by_routine, top_n.min(10))
        .iter()
        .enumerate()
    {
        let _ = writeln!(out, "  {:>2}. {name} {n}", i + 1);
    }
    let _ = writeln!(
        out,
        "world: destroyed {}, destroy refused {}, triggers entered {} / exited {}, moves failed {}, refused (not commandable) {}",
        stats.destroyed,
        stats.destroy_refused,
        ev.entered,
        ev.exited,
        stats.moves_failed,
        stats.refused_uncommandable
    );
    let _ = writeln!(
        out,
        "anomalies: tag case mismatches {}, local booleans out of range {}, local numbers out of range {} / beyond index 0 {}, global numbers wrapped {}",
        stats.tag_case_mismatches,
        index_counts(&stats.local_boolean_out_of_range),
        stats.local_number_out_of_range,
        index_counts(&stats.local_number_beyond_declared),
        stats.global_number_wrapped
    );
    let _ = writeln!(
        out,
        "instructions: longest run {}, busiest tick {}",
        stats.max_run_instructions, stats.max_tick_instructions
    );
    // Cross-check: the counters and the event stream agree.
    if ev.runs != stats.runs {
        let _ = writeln!(
            out,
            "WARNING: {} ScriptRan events but {} counted runs",
            ev.runs, stats.runs
        );
    }
    let unimplemented: u64 = ev.unimplemented.values().sum();
    let dropped: u64 = ev.dropped.values().sum();
    let _ = writeln!(
        out,
        "script events: ScriptRan {} ({}), ScriptActionUnimplemented {}, ContinuationDropped {} ({}), ScriptBudgetHit {}, EntityDestroyed {}",
        ev.runs,
        pairs(&ev.outcomes),
        unimplemented,
        dropped,
        pairs(&ev.dropped),
        ev.budget_hits,
        ev.destroyed
    );
    out
}

pub(crate) fn caller_label(c: &ScriptObject) -> String {
    match c {
        ScriptObject::Module => "module".into(),
        ScriptObject::Area => "area".into(),
        ScriptObject::Entity(id) => format!("#{}", id.index),
    }
}

/// One line per script run and per dropped continuation (`--trace-scripts`).
#[must_use]
pub fn render_trace(events: &[CoreEvent]) -> String {
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::ScriptRan {
                tick,
                script,
                caller,
                source,
                outcome,
                instructions,
            } => {
                let _ = writeln!(
                    out,
                    "trace: tick {} {} on {} via {} -> {} ({} instructions)",
                    tick.0,
                    script,
                    caller_label(caller),
                    source_label(source),
                    outcome_label(outcome),
                    instructions
                );
            }
            CoreEvent::ContinuationDropped {
                tick,
                script,
                reason,
            } => {
                let _ = writeln!(
                    out,
                    "trace: tick {} {} dropped ({reason:?})",
                    tick.0, script
                );
            }
            CoreEvent::ScriptActionUnimplemented {
                tick,
                script,
                routine,
            } => {
                let _ = writeln!(
                    out,
                    "trace: tick {} {} called unimplemented {}",
                    tick.0, script, routine
                );
            }
            CoreEvent::EntityDestroyed { tick, entity } => {
                let _ = writeln!(out, "trace: tick {} destroyed #{}", tick.0, entity.index);
            }
            CoreEvent::TriggerEntered {
                tick,
                trigger,
                entity,
            } => {
                let _ = writeln!(
                    out,
                    "trace: tick {} #{} entered trigger #{}",
                    tick.0, entity.index, trigger.index
                );
            }
            CoreEvent::TriggerExited {
                tick,
                trigger,
                entity,
            } => {
                let _ = writeln!(
                    out,
                    "trace: tick {} #{} left trigger #{}",
                    tick.0, entity.index, trigger.index
                );
            }
            _ => {}
        }
    }
    out
}

/// `module scripts`: hook fields per object kind, with resref names.
#[must_use]
pub fn render_hooks(loaded: &LoadedModule) -> String {
    let s = &loaded.report.scripts;
    let mut out = render_script_load(s);
    type Key<'a> = (&'a str, &'a str, bool);
    let mut per: BTreeMap<Key<'_>, (usize, BTreeMap<&str, usize>)> = BTreeMap::new();
    for h in &s.hooks {
        let e = per.entry((h.owner, h.label, h.fired)).or_default();
        e.0 += 1;
        *e.1.entry(h.script.as_str()).or_insert(0) += 1;
    }
    for ((owner, label, fired), (n, scripts)) in &per {
        let list: Vec<String> = scripts
            .iter()
            .map(|(name, k)| {
                let missing = if s.scripts_missing.iter().any(|m| m == name) {
                    " (missing)"
                } else {
                    ""
                };
                if *k > 1 {
                    format!("{name} x{k}{missing}")
                } else {
                    format!("{name}{missing}")
                }
            })
            .collect();
        let _ = writeln!(
            out,
            "hook: {owner} {label} ({}): {n} object(s): {}",
            if *fired { "fired" } else { "not fired yet" },
            list.join(", ")
        );
    }
    for m in &s.scripts_missing {
        let _ = writeln!(out, "missing script: {m}");
    }
    for m in &s.scripts_unreadable {
        let _ = writeln!(out, "unreadable script: {m}");
    }
    out
}

/// The counters of the script animation rules (ADR-0012 amendment 10): not
/// saved, so a run resumed from a Cotoroid save counts from the resume.
#[must_use]
pub fn render_animation_counters(world: &cotoroid_core::World) -> String {
    let Some(s) = world.scripts() else {
        return String::new();
    };
    let c = &s.animation_counters;
    format!(
        "animation rules: immediate plays {} (actions cleared {}, committed kept {}), direct requests {}, fell to default {}, non-positive lengths {}, speeds negative {} zero {}, long-request followers dropped {}, queue cap refusals {}\n",
        c.immediate_plays,
        c.immediate_cleared,
        c.immediate_kept_committed,
        c.direct_requests,
        c.fell_back_to_default,
        c.nonpositive_length,
        c.negative_speed,
        c.zero_speed,
        c.followers_dropped,
        c.queue_cap_refused
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_and_top() {
        assert_eq!(percent(1, 3), "33.33%");
        assert_eq!(percent(0, 0), "n/a");
        let mut m = BTreeMap::new();
        m.insert("b".to_owned(), 2);
        m.insert("a".to_owned(), 2);
        m.insert("c".to_owned(), 5);
        assert_eq!(top(&m, 2), vec![("c".to_owned(), 5), ("a".to_owned(), 2)]);
    }
}
