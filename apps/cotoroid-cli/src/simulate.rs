// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulate --synthetic`: run the synthetic world and describe the result.

use std::fmt::Write as _;

use anyhow::Context;
use cotoroid_core::{TICK_RATE_HZ, run_synthetic};
use cotoroid_protocol::PROTOCOL_VERSION;

/// Runs the synthetic scenario and renders a stable, line-oriented report.
///
/// # Errors
///
/// Fails if hashing the output fails.
pub fn render(seed: u64, ticks: u64) -> anyhow::Result<String> {
    let report = run_synthetic(seed, ticks).context("synthetic run failed")?;
    let mut out = String::new();
    writeln!(out, "protocol_version: {PROTOCOL_VERSION}")?;
    writeln!(out, "tick_rate_hz: {TICK_RATE_HZ}")?;
    writeln!(out, "seed: {seed}")?;
    writeln!(out, "ticks: {ticks}")?;
    writeln!(out, "final_tick: {}", report.snapshot.tick.0)?;
    writeln!(out, "entities: {}", report.snapshot.entities.len())?;
    for entity in &report.snapshot.entities {
        let p = entity.position;
        write!(
            out,
            "entity {}:{} position_mm=({}, {}, {}) target_mm=",
            entity.id.index, entity.id.generation, p.x_mm, p.y_mm, p.z_mm
        )?;
        match entity.target {
            Some(t) => writeln!(out, "({}, {}, {})", t.x_mm, t.y_mm, t.z_mm)?,
            None => writeln!(out, "none")?,
        }
    }
    writeln!(out, "events: {}", report.events.len())?;
    writeln!(out, "determinism_hash: {}", report.hash)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash_line(report: &str) -> &str {
        report
            .lines()
            .find(|l| l.starts_with("determinism_hash: "))
            .unwrap()
    }

    #[test]
    fn same_seed_same_report() {
        assert_eq!(render(42, 1000).unwrap(), render(42, 1000).unwrap());
    }

    #[test]
    fn different_seed_different_hash() {
        let a = render(42, 1000).unwrap();
        let b = render(43, 1000).unwrap();
        assert_ne!(hash_line(&a), hash_line(&b));
    }

    #[test]
    fn report_has_expected_shape() {
        let report = render(1, 10).unwrap();
        assert!(report.contains("final_tick: 10\n"));
        assert!(report.contains("entities: 1\n"));
        assert!(report.contains("entity 0:0 position_mm="));
        assert!(report.ends_with('\n'));
    }

    #[test]
    fn hash_matches_core() {
        let report = render(9, 50).unwrap();
        let expected = run_synthetic(9, 50).unwrap().hash;
        assert_eq!(hash_line(&report), format!("determinism_hash: {expected}"));
    }
}
