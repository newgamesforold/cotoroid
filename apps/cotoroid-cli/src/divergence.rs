// SPDX-License-Identifier: GPL-3.0-or-later

//! `divergence A.events B.events`: where two `module run --events-out` dumps
//! first differ, and what happened around it. Output is ticks, event types,
//! resrefs and entity handles only.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::Args;
use serde_json::Value;

/// Ticks before the divergence that still count as the same fight.
const FIGHT_WINDOW: u64 = 600;
/// Most combat events listed per side.
const FIGHT_LIST_CAP: usize = 40;

const COMBAT: [&str; 7] = [
    "AttackResolved",
    "Damaged",
    "Died",
    "InitiativeRolled",
    "CombatRoundEnded",
    "CombatRoundVisual",
    "AttackEnded",
];

/// Arguments of `divergence`.
#[derive(Debug, Args)]
pub struct DivergenceArgs {
    /// First events file.
    pub a: PathBuf,
    /// Second events file.
    pub b: PathBuf,
    /// Lines of context printed before the first difference.
    #[arg(long, default_value_t = 3)]
    pub context: usize,
    /// Most module-entry shifts printed.
    #[arg(long, default_value_t = 30)]
    pub max_shifts: usize,
    /// Leave the command ids of `CommandResult` events out of the comparison
    /// (a run whose words were converted to live words sends the same
    /// commands under other ids).
    #[arg(long)]
    pub ignore_command_ids: bool,
}

/// Runs the command: prints the report; exit code 1 if the files differ.
pub fn run(args: &DivergenceArgs) -> anyhow::Result<ExitCode> {
    let (report, differs) = compare_with(
        &args.a,
        &args.b,
        args.context,
        args.max_shifts,
        args.ignore_command_ids,
    )?;
    print!("{report}");
    Ok(if differs {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

struct Parsed<'a> {
    tick: u64,
    variant: &'a str,
    json: &'a str,
}

fn parse_line(line: &str) -> Parsed<'_> {
    let mut parts = line.splitn(3, '\t');
    let tick = parts.next().and_then(|t| t.parse().ok()).unwrap_or(0);
    let variant = parts.next().unwrap_or("");
    let json = parts.next().unwrap_or("");
    Parsed {
        tick,
        variant,
        json,
    }
}

fn collect_handles(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if map.len() == 2
                && let (Some(i), Some(g)) = (
                    map.get("index").and_then(Value::as_u64),
                    map.get("generation").and_then(Value::as_u64),
                )
            {
                out.push(format!("#{i}.{g}"));
                return;
            }
            map.values().for_each(|v| collect_handles(v, out));
        }
        Value::Array(items) => items.iter().for_each(|v| collect_handles(v, out)),
        _ => {}
    }
}

fn handles_of(p: &Parsed<'_>) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(v) = serde_json::from_str::<Value>(p.json) {
        collect_handles(&v, &mut out);
    }
    out
}

fn module_of(p: &Parsed<'_>) -> Option<String> {
    let v = serde_json::from_str::<Value>(p.json).ok()?;
    v.get("ModuleChanged")?
        .get("module")?
        .as_str()
        .map(str::to_string)
}

type FightEvent = (u64, String, Vec<String>);

struct CombatRec {
    tick: u64,
    variant: String,
    handles: Vec<String>,
}

struct ModRec {
    index: u64,
    module: String,
    tick: u64,
}

#[derive(Default)]
struct Side {
    lines: u64,
    module: Option<String>,
    ring: VecDeque<(u64, String)>,
    combat: VecDeque<CombatRec>,
    modules: Vec<ModRec>,
}

impl Side {
    fn push(&mut self, line: &str, keep: usize, tracking: bool) {
        let index = self.lines;
        self.lines += 1;
        let p = parse_line(line);
        if p.variant == "ModuleChanged"
            && let Some(m) = module_of(&p)
        {
            self.modules.push(ModRec {
                index,
                module: m.clone(),
                tick: p.tick,
            });
            self.module = Some(m);
        }
        if !tracking {
            return;
        }
        if COMBAT.contains(&p.variant) {
            self.combat.push_back(CombatRec {
                tick: p.tick,
                variant: p.variant.to_string(),
                handles: handles_of(&p),
            });
            while self
                .combat
                .front()
                .is_some_and(|c| c.tick + FIGHT_WINDOW < p.tick)
            {
                self.combat.pop_front();
            }
        }
        self.ring.push_back((index, line.to_string()));
        while self.ring.len() > keep {
            self.ring.pop_front();
        }
    }
}

struct First {
    index: u64,
    a: Option<String>,
    b: Option<String>,
    module_a: Option<String>,
    module_b: Option<String>,
    context: Vec<(u64, String)>,
    fight_a: Vec<FightEvent>,
    fight_b: Vec<FightEvent>,
}

fn fight_window(side: &Side, line: Option<&str>, div_tick: u64) -> Vec<FightEvent> {
    let lo = div_tick.saturating_sub(FIGHT_WINDOW);
    let mut out: Vec<_> = side
        .combat
        .iter()
        .filter(|c| c.tick >= lo)
        .map(|c| (c.tick, c.variant.clone(), c.handles.clone()))
        .collect();
    if let Some(l) = line {
        let p = parse_line(l);
        if COMBAT.contains(&p.variant) {
            out.push((p.tick, p.variant.to_string(), handles_of(&p)));
        }
    }
    out
}

fn read(reader: &mut impl BufRead, buf: &mut String) -> anyhow::Result<Option<String>> {
    buf.clear();
    if reader.read_line(buf)? == 0 {
        return Ok(None);
    }
    while buf.ends_with('\n') || buf.ends_with('\r') {
        buf.pop();
    }
    Ok(Some(buf.clone()))
}

fn variant_of(line: &Option<String>) -> String {
    line.as_deref()
        .map_or("<end>".to_string(), |l| parse_line(l).variant.to_string())
}

fn tick_of(line: &Option<String>) -> String {
    line.as_deref()
        .map_or_else(|| "-".to_string(), |l| parse_line(l).tick.to_string())
}

/// Compares two events files; returns the report and whether they differ.
#[allow(clippy::too_many_lines)]
pub fn compare(
    a: &Path,
    b: &Path,
    context: usize,
    max_shifts: usize,
) -> anyhow::Result<(String, bool)> {
    compare_with(a, b, context, max_shifts, false)
}

/// Removes the `"id":N` of a `CommandResult` line.
fn without_command_id(line: String) -> String {
    if !line.contains("	CommandResult	") {
        return line;
    }
    let Some(at) = line.find("\"id\":") else {
        return line;
    };
    let tail = &line[at + 5..];
    let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
    format!("{}{}", &line[..at], &tail[digits..])
}

/// [`compare`], optionally ignoring the ids of command results.
///
/// # Errors
///
/// A file cannot be read.
pub fn compare_with(
    a: &Path,
    b: &Path,
    context: usize,
    max_shifts: usize,
    ignore_ids: bool,
) -> anyhow::Result<(String, bool)> {
    let open = |p: &Path| -> anyhow::Result<BufReader<File>> {
        Ok(BufReader::new(
            File::open(p).with_context(|| format!("cannot open {}", p.display()))?,
        ))
    };
    let (mut ra, mut rb) = (open(a)?, open(b)?);
    let (mut sa, mut sb) = (Side::default(), Side::default());
    let (mut ba, mut bb) = (String::new(), String::new());
    let mut first: Option<First> = None;
    let mut diff_by_variant: BTreeMap<String, u64> = BTreeMap::new();
    let mut index = 0u64;
    loop {
        let la = read(&mut ra, &mut ba)?;
        let lb = read(&mut rb, &mut bb)?;
        let (la, lb) = if ignore_ids {
            (la.map(without_command_id), lb.map(without_command_id))
        } else {
            (la, lb)
        };
        if la.is_none() && lb.is_none() {
            break;
        }
        if la != lb {
            if first.is_none() {
                let tick = la
                    .as_deref()
                    .or(lb.as_deref())
                    .map_or(0, |l| parse_line(l).tick);
                first = Some(First {
                    index,
                    a: la.clone(),
                    b: lb.clone(),
                    module_a: sa.module.clone(),
                    module_b: sb.module.clone(),
                    context: sa.ring.iter().cloned().collect(),
                    fight_a: fight_window(&sa, la.as_deref(), tick),
                    fight_b: fight_window(&sb, lb.as_deref(), tick),
                });
            }
            let v = if la.is_some() {
                variant_of(&la)
            } else {
                variant_of(&lb)
            };
            *diff_by_variant.entry(v).or_default() += 1;
        }
        let tracking = first.is_none();
        if let Some(l) = &la {
            sa.push(l, context, tracking);
        }
        if let Some(l) = &lb {
            sb.push(l, context, tracking);
        }
        index += 1;
    }

    let mut out = String::new();
    let _ = writeln!(out, "A: {} lines ({})", sa.lines, a.display());
    let _ = writeln!(out, "B: {} lines ({})", sb.lines, b.display());
    let Some(f) = first else {
        let _ = writeln!(out, "identical");
        return Ok((out, false));
    };
    let _ = writeln!(
        out,
        "first difference: line index {} (tick A {}, tick B {})",
        f.index,
        tick_of(&f.a),
        tick_of(&f.b)
    );
    let _ = writeln!(out, "A: {}", f.a.as_deref().unwrap_or("<end of file>"));
    let _ = writeln!(out, "B: {}", f.b.as_deref().unwrap_or("<end of file>"));
    let _ = writeln!(
        out,
        "module at divergence: A {}, B {}",
        f.module_a.as_deref().unwrap_or("-"),
        f.module_b.as_deref().unwrap_or("-")
    );
    let _ = writeln!(out, "context ({} line(s) before):", f.context.len());
    for (i, l) in &f.context {
        let _ = writeln!(out, "  {i}: {l}");
    }
    let is_combat = [&f.a, &f.b].iter().any(|l| {
        l.as_deref()
            .is_some_and(|l| COMBAT.contains(&parse_line(l).variant))
    });
    if is_combat {
        for (name, fight, line) in [("A", &f.fight_a, &f.a), ("B", &f.fight_b, &f.b)] {
            let mut handles = BTreeSet::new();
            for (_, _, h) in fight {
                handles.extend(h.iter().cloned());
            }
            let own: Vec<String> = line
                .as_deref()
                .map(|l| handles_of(&parse_line(l)))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "fight {name}: {} combat event(s) in the last {FIGHT_WINDOW} ticks; handles in the diverging line: [{}]; creature handles: [{}]",
                fight.len(),
                own.join(" "),
                handles.iter().cloned().collect::<Vec<_>>().join(" ")
            );
            let skip = fight.len().saturating_sub(FIGHT_LIST_CAP);
            for (t, v, h) in fight.iter().skip(skip) {
                let _ = writeln!(out, "  {t} {v} [{}]", h.join(" "));
            }
        }
    }

    let seq_a: Vec<&str> = sa.modules.iter().map(|m| m.module.as_str()).collect();
    let seq_b: Vec<&str> = sb.modules.iter().map(|m| m.module.as_str()).collect();
    if seq_a != seq_b {
        let _ = writeln!(
            out,
            "module sequences differ: A {} entries, B {} entries",
            seq_a.len(),
            seq_b.len()
        );
    }
    let _ = writeln!(out, "module-entry shifts after the first difference:");
    let mut shown = 0usize;
    let mut total = 0usize;
    for (i, ma) in sa.modules.iter().enumerate() {
        let mb = sb.modules.get(i);
        if ma.index < f.index && mb.is_none_or(|m| m.index < f.index) {
            continue;
        }
        total += 1;
        if shown < max_shifts {
            shown += 1;
            if let Some(mb) = mb {
                let shift = i128::from(mb.tick) - i128::from(ma.tick);
                let name = if ma.module == mb.module {
                    ma.module.clone()
                } else {
                    format!("{}|{}", ma.module, mb.module)
                };
                let _ = writeln!(out, "  {name} A {} B {} shift {shift:+}", ma.tick, mb.tick);
            } else {
                let _ = writeln!(out, "  {} A {} B - (missing in B)", ma.module, ma.tick);
            }
        }
    }
    for mb in sb.modules.iter().skip(sa.modules.len()) {
        if mb.index >= f.index {
            total += 1;
            if shown < max_shifts {
                shown += 1;
                let _ = writeln!(out, "  {} A - B {} (missing in A)", mb.module, mb.tick);
            }
        }
    }
    if total > shown {
        let _ = writeln!(out, "  ... {} more", total - shown);
    }
    if total == 0 {
        let _ = writeln!(out, "  none");
    }

    let mut top: Vec<(String, u64)> = diff_by_variant.into_iter().collect();
    top.sort_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
    top.truncate(10);
    let _ = writeln!(
        out,
        "differing lines by variant: {}",
        top.iter()
            .map(|(v, n)| format!("{v}={n}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok((out, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divergence_can_ignore_command_ids() {
        let a = "5	CommandResult	{\"CommandResult\":{\"id\":12,\"outcome\":\"x\",\"tick\":5}}"
            .to_owned();
        let b = a.replace("12", "99");
        assert_ne!(a, b);
        assert_eq!(without_command_id(a), without_command_id(b));
        let other = "5	AttackResolved	{\"id\":3}".to_owned();
        assert_eq!(without_command_id(other.clone()), other);
    }
    use crate::events_out::write_events;
    use cotoroid_protocol::{
        CoreEvent, DamageCause, EntityId, Facing, Position, Tick, TransitionSource,
    };

    fn reached(t: u64, e: u32) -> CoreEvent {
        CoreEvent::TargetReached {
            tick: Tick(t),
            entity: EntityId::new(e, 0),
        }
    }

    fn module(t: u64, m: &str) -> CoreEvent {
        CoreEvent::ModuleChanged {
            tick: Tick(t),
            from: "x".into(),
            module: m.into(),
            area: "a".into(),
            waypoint: "w".into(),
            source: TransitionSource::Door,
            reentered: false,
            arrival: Position::default(),
            facing: Facing::default(),
        }
    }

    fn damaged(t: u64, target: u32, amount: i32) -> CoreEvent {
        CoreEvent::Damaged {
            tick: Tick(t),
            target: EntityId::new(target, 1),
            source: Some(EntityId::new(9, 1)),
            cause: DamageCause::Effect,
            amount,
            damage_type: 4,
            applied: amount,
            prevented: None,
            hit_points: 10,
        }
    }

    fn files(a: &[CoreEvent], b: &[CoreEvent]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let (pa, pb) = (dir.path().join("a.events"), dir.path().join("b.events"));
        write_events(&pa, a).unwrap();
        write_events(&pb, b).unwrap();
        (dir, pa, pb)
    }

    #[test]
    fn divergence_identical_files_report_none() {
        let evs = vec![reached(1, 1), module(2, "m1")];
        let (_d, a, b) = files(&evs, &evs);
        let (report, differs) = compare(&a, &b, 3, 30).unwrap();
        assert!(!differs);
        assert!(report.contains("identical"));
        assert!(report.contains("A: 2 lines"));
    }

    #[test]
    fn divergence_reports_tick_and_handles_of_combat_difference() {
        let a = vec![
            module(1, "m1"),
            reached(5, 1),
            damaged(700, 3, 4),
            damaged(710, 4, 5),
        ];
        let b = vec![
            module(1, "m1"),
            reached(5, 1),
            damaged(700, 3, 4),
            damaged(710, 4, 6),
        ];
        let (_d, pa, pb) = files(&a, &b);
        let (report, differs) = compare(&pa, &pb, 2, 30).unwrap();
        assert!(differs);
        assert!(
            report.contains("line index 3 (tick A 710, tick B 710)"),
            "{report}"
        );
        assert!(report.contains("module at divergence: A m1, B m1"));
        assert!(report.contains("#4.1"));
        assert!(report.contains("#9.1"));
        assert!(report.contains("fight A:"));
        assert!(report.contains("Damaged=1"));
        assert!(report.contains("  2: 700\tDamaged"));
    }

    #[test]
    fn divergence_summarises_module_entry_shifts() {
        let a = vec![reached(1, 1), module(10, "m1"), module(20, "m2")];
        let b = vec![reached(2, 1), module(13, "m1"), module(30, "m2")];
        let (_d, pa, pb) = files(&a, &b);
        let (report, differs) = compare(&pa, &pb, 3, 30).unwrap();
        assert!(differs);
        assert!(report.contains("m1 A 10 B 13 shift +3"), "{report}");
        assert!(report.contains("m2 A 20 B 30 shift +10"), "{report}");
        let (capped, _) = compare(&pa, &pb, 3, 1).unwrap();
        assert!(capped.contains("... 1 more"));
    }

    #[test]
    fn divergence_prefix_file_differs_at_its_end() {
        let a = vec![reached(1, 1), reached(2, 1)];
        let b = vec![reached(1, 1)];
        let (_d, pa, pb) = files(&a, &b);
        let (report, differs) = compare(&pa, &pb, 3, 30).unwrap();
        assert!(differs);
        assert!(
            report.contains("line index 1 (tick A 2, tick B -)"),
            "{report}"
        );
        assert!(report.contains("B: <end of file>"));
    }
}
