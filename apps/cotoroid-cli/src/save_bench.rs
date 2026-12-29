// SPDX-License-Identifier: GPL-3.0-or-later

//! `saves cotoroid bench-load NAME...`: where the time of a save load goes.
//!
//! Each run reads the file, opens the profile, reads the talk table and
//! restores the world exactly ([`restore_world_observed`]), timing the
//! restore's own phases ([`RestorePhases`]) with a clock that lives here, not
//! in the core (AGENTS.md rule 6). An exact restore checks the snapshot hash
//! and the payload bytes itself, so a run that succeeds reproduced the save.
//! Prints times only: no content.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// Wall-clock time is allowed in the CLI (only the simulation crates ban it).
#[allow(clippy::disallowed_methods)]
fn now() -> Instant {
    Instant::now()
}

use anyhow::Context;
use cotoroid_core::world_save::{
    RestoreContext, RestoreMode, RestorePhases, fit_check_observed, probe_reattach_world,
    restore_world_observed,
};
use cotoroid_resources::{ResRef, ResolvedConfig, ResourceManager};
use cotoroid_save::native::NativeSave;

use crate::cotoroid_saves::read_talk;
use crate::resources_cmd::stack_options;

/// Phase times of one or more restores.
#[derive(Debug, Default)]
pub struct PhaseClock {
    current: Option<(&'static str, Instant)>,
    world: Option<(String, Instant)>,
    /// Total time per phase, in the order first seen.
    pub phases: Vec<(&'static str, Duration)>,
    /// Total time per world (by module; worlds of the same module add up).
    pub worlds: BTreeMap<String, Duration>,
    /// The last restore's counts.
    pub counts: String,
    /// How many worlds were entered.
    pub world_count: usize,
    /// Each world's time, in the order restored (all runs, one after the other).
    pub order: Vec<(String, Duration)>,
}

impl PhaseClock {
    fn close_phase(&mut self, now: Instant) {
        if let Some((name, start)) = self.current.take() {
            let d = now - start;
            match self.phases.iter_mut().find(|(n, _)| *n == name) {
                Some((_, t)) => *t += d,
                None => self.phases.push((name, d)),
            }
        }
    }

    fn close_world(&mut self, now: Instant) {
        if let Some((name, start)) = self.world.take() {
            *self.worlds.entry(name.clone()).or_default() += now - start;
            self.order.push((name, now - start));
        }
    }

    /// Ends the open phase and world.
    pub fn finish(&mut self) {
        let now = now();
        self.close_phase(now);
        self.close_world(now);
    }

    /// Starts a phase measured outside the core (file read, profile open).
    pub fn outside(&mut self, phase: &'static str) {
        self.mark(phase);
    }
}

impl RestorePhases for PhaseClock {
    fn mark(&mut self, phase: &'static str) {
        let now = now();
        self.close_phase(now);
        // The phases after the last world's are not the world's.
        if matches!(
            phase,
            "select current module" | "debug section" | "manifest" | "checks"
        ) {
            self.close_world(now);
        }
        self.current = Some((phase, now));
    }

    fn world(&mut self, module: Option<&str>) {
        let now = now();
        self.close_world(now);
        self.world_count += 1;
        self.world = Some((module.unwrap_or("(none)").to_owned(), now));
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Restores `path` once, timing it into `clock`; returns the total.
///
/// # Errors
///
/// The file, the profile or the restore refuses.
pub fn bench_once(
    cfg: &ResolvedConfig,
    path: &Path,
    clock: &mut PhaseClock,
) -> anyhow::Result<Duration> {
    let start = now();
    clock.outside("read file");
    let save = NativeSave::read(path)
        .map_err(|e| anyhow::anyhow!("{}: {} ({})", path.display(), e, e.code()))?;
    clock.outside("open profile");
    let profile = cfg.active_profile();
    let (mut manager, _report) =
        ResourceManager::open_profile(&profile, stack_options(None, false)?)
            .with_context(|| format!("cannot open the {} profile", profile.id))?;
    if !save.header.module.is_empty() {
        let name = ResRef::new(&save.header.module)
            .with_context(|| format!("`{}` is not a module name", save.header.module))?;
        manager
            .set_module_by_name(Some(&name))
            .with_context(|| format!("cannot open module `{}`", save.header.module))?;
    }
    clock.outside("talk table");
    let talk = read_talk(&profile)?;
    let profile_id = profile.id.to_string();
    let restored = restore_world_observed(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: &profile_id,
            talk,
            module_source: None,
        },
        RestoreMode::Exact,
        clock,
    )
    .map_err(|e| anyhow::anyhow!("{}", crate::cotoroid_saves::restore_refusal(&e)))?;
    clock.outside("drop");
    let c = &restored.content;
    clock.counts = format!(
        "programs {} (from other modules {}), conversations {}, item templates {} (from other modules {}), rules {}, spawn templates {}, kits {}, kit builds {} (shared {})",
        c.programs,
        c.programs_from_other_modules,
        c.dialogues,
        c.item_templates,
        c.item_templates_from_other_modules,
        c.rules,
        c.spawn_templates,
        c.kits,
        c.kit_builds,
        c.kit_builds_shared
    );
    drop(restored);
    drop(manager);
    clock.finish();
    Ok(start.elapsed())
}

/// Runs `runs` restores of `path` and renders the table.
///
/// # Errors
///
/// As [`bench_once`].
pub fn bench(
    cfg: &ResolvedConfig,
    path: &Path,
    runs: usize,
    per_world: bool,
) -> anyhow::Result<String> {
    use std::fmt::Write as _;
    let save = NativeSave::read(path)
        .map_err(|e| anyhow::anyhow!("{}: {} ({})", path.display(), e, e.code()))?;
    let runs = runs.max(1);
    let mut totals = Vec::with_capacity(runs);
    let mut clock = PhaseClock::default();
    for _ in 0..runs {
        totals.push(bench_once(cfg, path, &mut clock)?);
    }
    let n = runs as f64;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "bench-load: {} (tick {}, {} kept modules, {} bytes on disk)",
        path.file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default(),
        save.header.tick,
        save.header.kept_modules.len(),
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
    );
    let _ = writeln!(
        out,
        "runs: {runs}; total ms: {}",
        totals
            .iter()
            .map(|t| format!("{:.0}", ms(*t)))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(out, "worlds restored per run: {}", clock.world_count / runs);
    let _ = writeln!(out, "read again: {}", clock.counts);
    let all: f64 = totals.iter().map(|t| ms(*t)).sum::<f64>() / n;
    let _ = writeln!(
        out,
        "{:<40} {:>10} {:>7}",
        "phase (mean over runs)", "ms", "share"
    );
    for (name, d) in &clock.phases {
        let m = ms(*d) / n;
        let _ = writeln!(out, "{name:<40} {m:>10.1} {:>6.1}%", 100.0 * m / all);
    }
    let mut worlds: Vec<_> = clock.worlds.iter().collect();
    worlds.sort_by(|a, b| b.1.cmp(a.1));
    let _ = writeln!(out, "slowest worlds (mean ms over runs):");
    for (name, d) in worlds.iter().take(5) {
        let _ = writeln!(out, "  {name:<20} {:>8.1}", ms(**d) / n);
    }
    if per_world {
        // The last run's worlds, in order: the current world first.
        let worlds = clock.world_count / runs;
        let last = &clock.order[clock.order.len().saturating_sub(worlds)..];
        let kept_in_full: Duration = last.iter().skip(1).map(|(_, d)| *d).sum();
        let full = totals.last().copied().unwrap_or_default();
        out.push_str(&per_world_report(cfg, &save, full, kept_in_full)?);
    }
    Ok(out)
}

/// `bench-load --fit`: the check before a load of `path` once, with the phases
/// of the exact trial and of the one brought forward, and what the world it
/// gives comes to (a hash of its state and the content that differs), to
/// compare two builds.
///
/// # Errors
///
/// As [`bench_once`]; a save that cannot be brought forward either.
pub fn bench_fit(cfg: &ResolvedConfig, path: &Path) -> anyhow::Result<String> {
    use std::fmt::Write as _;
    let save = NativeSave::read(path)
        .map_err(|e| anyhow::anyhow!("{}: {} ({})", path.display(), e, e.code()))?;
    let profile = cfg.active_profile();
    let (mut manager, _report) =
        ResourceManager::open_profile(&profile, stack_options(None, false)?)
            .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let talk = read_talk(&profile)?;
    let profile_id = profile.id.to_string();
    let (mut exact, mut forward) = (PhaseClock::default(), PhaseClock::default());
    let start = now();
    let fitted = fit_check_observed(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: &profile_id,
            talk,
            module_source: None,
        },
        &mut exact,
        &mut forward,
    );
    let total = start.elapsed();
    forward.finish();
    exact.finish();
    // The exact trial's last phase was open while the second one ran.
    let second: Duration = forward.phases.iter().map(|(_, d)| *d).sum();
    if let Some((_, last)) = exact.phases.last_mut() {
        *last = last.saturating_sub(second);
    }
    let mut out = String::new();
    let _ = writeln!(
        out,
        "bench-load --fit: {} ({} kept modules): {:.0} ms",
        path.file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default(),
        save.header.kept_modules.len(),
        ms(total),
    );
    for (name, clock) in [("exact", &exact), ("brought forward", &forward)] {
        let all: Duration = clock.phases.iter().map(|(_, d)| *d).sum();
        let _ = writeln!(
            out,
            "{name}: {:.0} ms, {} worlds",
            ms(all),
            clock.world_count
        );
        for (phase, d) in clock.phases.iter().filter(|(_, d)| ms(*d) >= 50.0) {
            let _ = writeln!(out, "  {phase:<40} {:>10.0} ms", ms(*d));
        }
    }
    let fitted = fitted
        .map_err(|e| anyhow::anyhow!("{out}{}", crate::cotoroid_saves::restore_refusal(&e)))?;
    let _ = writeln!(
        out,
        "world: {}\ncontent: {:?}\nreport: {}",
        fitted.header.snapshot_hash,
        fitted.brought_forward,
        format_args!("{:?}", fitted.content),
    );
    Ok(out)
}

/// Each world of the save reattached alone (`probe_reattach_world`): what a
/// restore that built a kept module only when it is entered would pay at the
/// load (the current world) and at each return (every other world).
fn per_world_report(
    cfg: &ResolvedConfig,
    save: &NativeSave,
    full: Duration,
    kept_in_full: Duration,
) -> anyhow::Result<String> {
    use std::fmt::Write as _;
    let profile = cfg.active_profile();
    let (mut manager, _report) =
        ResourceManager::open_profile(&profile, stack_options(None, false)?)
            .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let talk = read_talk(&profile)?;
    let profile_id = profile.id.to_string();
    let mut times: Vec<(String, Duration)> = Vec::new();
    let mut index = 0;
    loop {
        let mut clock = PhaseClock::default();
        let worlds = probe_reattach_world(
            save,
            RestoreContext {
                manager: &mut manager,
                profile: &profile_id,
                talk: talk.clone(),
                module_source: None,
            },
            index,
            &mut clock,
        )
        .map_err(|e| {
            anyhow::anyhow!(
                "world {index}: {}",
                crate::cotoroid_saves::restore_refusal(&e)
            )
        })?;
        clock.finish();
        if let Some(w) = clock.order.first() {
            times.push(w.clone());
        }
        index += 1;
        if index >= worlds {
            break;
        }
    }
    let mut out = String::new();
    let Some((current, current_alone)) = times.first().cloned() else {
        return Ok(out);
    };
    let mut kept: Vec<Duration> = times.iter().skip(1).map(|(_, d)| *d).collect();
    kept.sort();
    let pick = |q: f64| -> f64 {
        if kept.is_empty() {
            return 0.0;
        }
        let i = ((kept.len() - 1) as f64 * q).round() as usize;
        ms(kept[i.min(kept.len() - 1)])
    };
    let sum: Duration = kept.iter().copied().sum();
    let _ = writeln!(out, "per world, each reattached alone (nothing shared):");
    let _ = writeln!(
        out,
        "  current world {current}: {:.0} ms alone",
        ms(current_alone)
    );
    let _ = writeln!(
        out,
        "  kept worlds: {}, alone each: median {:.0} ms, 90th {:.0} ms, max {:.0} ms, sum {:.0} ms",
        kept.len(),
        pick(0.5),
        pick(0.9),
        pick(1.0),
        ms(sum)
    );
    let mut slowest: Vec<_> = times.iter().skip(1).collect();
    slowest.sort_by_key(|w| std::cmp::Reverse(w.1));
    for (name, d) in slowest.iter().take(5) {
        let _ = writeln!(out, "    {name:<20} {:>8.0} ms", ms(*d));
    }
    let _ = writeln!(
        out,
        "  full restore (last run) {:.0} ms, of which kept worlds {:.0} ms: without them about {:.0} ms",
        ms(full),
        ms(kept_in_full),
        ms(full.saturating_sub(kept_in_full))
    );
    Ok(out)
}

/// `bench-load --deferred`: restores `path` in full, and again with the kept
/// modules' content left for later (`restore_world_deferring`, ADR-0031
/// amendment 34) and then built (`attach_deferred`) and put in; times both
/// and checks that the two worlds save to the same payload bytes.
///
/// # Errors
///
/// A restore refuses, or a world does not save.
pub fn bench_deferred(cfg: &ResolvedConfig, path: &Path) -> anyhow::Result<String> {
    use cotoroid_core::world_save::{
        NoPhases, SaveInfo, attach_deferred, restore_world_deferring, save_world,
    };
    use std::fmt::Write as _;
    let save = NativeSave::read(path)
        .map_err(|e| anyhow::anyhow!("{}: {} ({})", path.display(), e, e.code()))?;
    let profile = cfg.active_profile();
    let open = || -> anyhow::Result<ResourceManager> {
        let (mut manager, _) = ResourceManager::open_profile(&profile, stack_options(None, false)?)
            .with_context(|| format!("cannot open the {} profile", profile.id))?;
        let name = ResRef::new(&save.header.module)
            .with_context(|| format!("`{}` is not a module name", save.header.module))?;
        manager.set_module_by_name(Some(&name))?;
        Ok(manager)
    };
    let talk = read_talk(&profile)?;
    let id = profile.id.to_string();
    let refused = |e: cotoroid_core::world_save::RestoreError| {
        anyhow::anyhow!("{}", crate::cotoroid_saves::restore_refusal(&e))
    };
    let mut manager = open()?;
    let t = now();
    let full = restore_world_observed(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: &id,
            talk: talk.clone(),
            module_source: None,
        },
        RestoreMode::Exact,
        &mut NoPhases,
    )
    .map_err(refused)?;
    let full_ms = ms(t.elapsed());
    let mut manager = open()?;
    let mut clock = PhaseClock::default();
    let t = now();
    let mut lazy = restore_world_deferring(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: &id,
            talk: talk.clone(),
            module_source: None,
        },
        &mut clock,
    )
    .map_err(refused)?;
    clock.finish();
    let load_ms = ms(t.elapsed());
    let (later_ms, put) = match lazy.deferred.take() {
        Some(deferred) => {
            let mut background = manager.share_layers();
            let t = now();
            let attached = attach_deferred(
                &deferred,
                RestoreContext {
                    manager: &mut background,
                    profile: &id,
                    talk,
                    module_source: None,
                },
                &mut NoPhases,
            )
            .map_err(refused)?;
            let later = ms(t.elapsed());
            (
                later,
                lazy.world
                    .install_deferred_kept(deferred.originals(), attached),
            )
        }
        None => (0.0, 0),
    };
    let info = |driver| SaveInfo {
        profile: id.clone(),
        origin: save.header.origin.clone(),
        driver,
        mod_set: None,
    };
    let a = save_world(&full.world, &info(full.driver.clone()))?;
    let b = save_world(&lazy.world, &info(lazy.driver.clone()))?;
    let same = a.payload == b.payload;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "deferred: full restore {full_ms:.0} ms; load {load_ms:.0} ms, then {later_ms:.0} ms for {put} kept modules; saves equal: {same}"
    );
    let _ = writeln!(out, "phases of the load, ms:");
    for (name, d) in &clock.phases {
        let _ = writeln!(out, "{name:<40} {:>10.1}", ms(*d));
    }
    if !same {
        anyhow::bail!("{out}the deferred restore saves other bytes than the full one");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_adds_up_repeated_phases_and_closes_worlds_at_the_tail() {
        let mut c = PhaseClock::default();
        c.mark("decode");
        c.world(Some("a"));
        c.mark("programs");
        c.world(Some("b"));
        c.mark("programs");
        c.mark("manifest");
        c.finish();
        let names: Vec<_> = c.phases.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["decode", "programs", "manifest"]);
        assert_eq!(c.world_count, 2);
        assert_eq!(c.worlds.keys().collect::<Vec<_>>(), ["a", "b"]);
    }
}
