// SPDX-License-Identifier: GPL-3.0-or-later

//! `ExecuteScript` and `GetRunScriptVar` (ADR-0012 amendment 4,
//! `specs/scheduler.md` section 14).
//!
//! `ExecuteScript(sScript, oTarget, nScriptVar)` runs the named script now,
//! nested in the caller, with `OBJECT_SELF` set to the target (reone
//! `ScriptRunner::run`; the `nwscript.nss` comment: "Make oTarget run
//! sScript and then return execution to the calling script"). The nested
//! run is bounded by the same nesting limit and tick budget as a
//! synchronous `SignalEvent`.
//!
//! The scripts a loaded script can name by a constant are loaded with the
//! module ([`close_over_execute`]): the programs of a world are immutable
//! after the load, so a script that is only ever named inside another
//! script is found by scanning the loaded programs for `ExecuteScript`
//! calls whose script argument is a string constant.
//!
//! Nothing here names a script, module or tag of the game.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::ncs::{Opcode, Operands};
use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, Program};
use cotoroid_protocol::{ScriptObject, ScriptSource};

use super::host::{RunEnd, bump};
use super::objects;
use super::state::ScriptState;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of the routines of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("ExecuteScript", Void, &[S, O, I], execute_script),
    ("GetRunScriptVar", I, &[], get_run_script_var),
    // The generic AI script that creature hooks hand off to asks which
    // listen pattern matched before it starts a conversation.
    ("GetListenPatternNumber", I, &[], get_listen_pattern_number),
];

/// The longest script name the engine reads (a resref is at most 16
/// characters; xoreos truncates the argument of `ExecuteScript` to it).
pub const MAX_SCRIPT_NAME: usize = 16;

/// Counters of `ExecuteScript` (tooling; not part of the determinism hash).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExecuteStats {
    /// Calls of `ExecuteScript`.
    pub calls: u64,
    /// Nested runs started (the program was found and the run was not
    /// refused).
    pub started: u64,
    /// Calls whose target was `OBJECT_INVALID` or gone: nothing happens.
    pub invalid_target: u64,
    /// Calls naming a script the world did not load, by (lowercase) name:
    /// nothing happens.
    pub missing: BTreeMap<String, u64>,
    /// Runs refused by the nesting limit or the tick budget (also counted
    /// in `ScriptStats::continuations_dropped`).
    pub refused: u64,
    /// Nested runs that did not complete (aborted or out of instructions).
    pub failed: u64,
    /// Calls by the deepest nesting they reached: `nesting depth -> calls`
    /// (the depth of the run that was started, outermost run = 1).
    pub by_depth: BTreeMap<usize, u64>,
    /// `GetRunScriptVar` calls.
    pub run_var_reads: u64,
    /// `GetListenPatternNumber` calls (always `-1`).
    pub listen_pattern_reads: u64,
}

/// What the module load found when it closed the loaded programs over
/// `ExecuteScript` (names and counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecuteLoadReport {
    /// `ExecuteScript` call sites in the loaded programs.
    pub sites: usize,
    /// Of those, with a string constant as the script (the rest are
    /// computed and cannot be found without running the script).
    pub sites_constant: usize,
    /// Distinct script names the constant sites name.
    pub named: usize,
    /// Of those, newly loaded by the closure (not named by a hook or a
    /// conversation).
    pub loaded: usize,
    /// Named but not in the resource stack.
    pub missing: Vec<String>,
    /// In the stack but not decodable.
    pub unreadable: Vec<String>,
}

/// Normalises a script argument the way the engine reads a resref:
/// lowercase, cut at 16 characters.
fn script_name(raw: &[u8]) -> String {
    let mut name = String::from_utf8_lossy(raw).trim().to_ascii_lowercase();
    if name.len() > MAX_SCRIPT_NAME {
        // Resrefs are ASCII; cut on a char boundary all the same.
        let mut cut = MAX_SCRIPT_NAME;
        while !name.is_char_boundary(cut) {
            cut -= 1;
        }
        name.truncate(cut);
    }
    name
}

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => -1,
    }
}

fn state(w: &mut World) -> Result<&mut ScriptState, HostError> {
    w.script.as_deref_mut().ok_or(HostError::Failed {
        routine: 0,
        message: "scripts are not enabled on this world".into(),
    })
}

/// `ExecuteScript`: see the module docs and ADR-0012 amendment 4.
fn execute_script(w: &mut World, c: ActionCall<'_>) -> R {
    let name = match c.args.first() {
        Some(HostValue::String(s)) => script_name(s.as_bytes()),
        _ => String::new(),
    };
    let var = arg_int(&c, 2);
    let target = match c.args.get(1) {
        Some(HostValue::Object(o)) => objects::decode(*o).filter(|o| w.object_exists(*o)),
        _ => None,
    };
    let s = state(w)?;
    s.stats.execute.calls += 1;
    let Some(target) = target else {
        s.stats.execute.invalid_target += 1;
        return Ok(HostValue::Void);
    };
    let Some(program) = s.engine.program(&name).cloned() else {
        let first = !s.stats.execute.missing.contains_key(&name);
        bump(&mut s.stats.execute.missing, &name);
        if first {
            let tick = w.tick();
            w.push_script_log(tick.0, format!("warning: script {name} not run: not found"));
        }
        return Ok(HostValue::Void);
    };
    let data = s.current_data();
    run_nested(w, &program, target, var, data);
    Ok(HostValue::Void)
}

fn run_nested(
    w: &mut World,
    program: &Arc<Program>,
    target: ScriptObject,
    var: i32,
    data: super::state::EventData,
) {
    let depth = w.script.as_ref().map_or(0, |s| s.frames.len()) + 1;
    // The nested run reports as an `Assign` run: another object is
    // `OBJECT_SELF` (ADR-0012 amendment 4; a source of its own would be a
    // protocol change).
    let end = w.run_program_var(program, None, target, ScriptSource::Assign, data, Some(var));
    if let Some(s) = w.script.as_deref_mut() {
        let e = &mut s.stats.execute;
        match end {
            RunEnd::Refused => e.refused += 1,
            RunEnd::Completed(_) => {
                e.started += 1;
                *e.by_depth.entry(depth).or_insert(0) += 1;
            }
            RunEnd::Aborted | RunEnd::BudgetExhausted => {
                e.started += 1;
                e.failed += 1;
                *e.by_depth.entry(depth).or_insert(0) += 1;
            }
        }
    }
}

/// `GetRunScriptVar`: the `nScriptVar` of the `ExecuteScript` call that
/// started this run (`-1` for a run started by anything else; reone
/// `ExecutionContext::scriptVar`). A continuation keeps the variable of the
/// run that created it.
fn get_run_script_var(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(s) = w.script.as_deref_mut() {
        s.stats.execute.run_var_reads += 1;
    }
    Ok(HostValue::Int(c.context.script_var))
}

/// `GetListenPatternNumber`: the number of the listen pattern that matched
/// (`-1` if no string matched). Shouts and listen patterns are not modelled
/// (`SpeakString` delivers a shout to a listener with the
/// number of the pattern it matched; every other run reads `-1`). The creature hooks that hand off to
/// the generic AI script take their conversation branch on this value.
fn get_listen_pattern_number(w: &mut World, _c: ActionCall<'_>) -> R {
    let mut number = -1;
    if let Some(s) = w.script.as_deref_mut() {
        s.stats.execute.listen_pattern_reads += 1;
        number = s.current_data().listen_pattern.unwrap_or(-1);
    }
    Ok(HostValue::Int(number))
}

/// The `ExecuteScript` call sites of `program`: the script name when the
/// script argument is a string constant (the instruction before the
/// `ACTION`, since arguments are pushed last first), else `None`.
fn sites(program: &Program, routine: u16) -> Vec<Option<String>> {
    let ins = program.instructions();
    let mut out = Vec::new();
    for (i, x) in ins.iter().enumerate() {
        let Operands::Action { routine: r, .. } = &x.operands else {
            continue;
        };
        if x.opcode != Opcode::Action || *r != routine {
            continue;
        }
        let name = i.checked_sub(1).and_then(|p| ins.get(p)).and_then(|p| {
            match (&p.opcode, &p.operands) {
                (Opcode::ConstS, Operands::Str(s)) => Some(script_name(s)),
                _ => None,
            }
        });
        out.push(name);
    }
    out
}

/// `scripts` and the scripts they hand off to with routine `routine`
/// (`ExecuteScript`) by a constant name, closed, of those `program` holds.
pub(crate) fn executed_closure(
    scripts: &BTreeSet<String>,
    routine: Option<u16>,
    program: &dyn Fn(&str) -> Option<Arc<Program>>,
) -> BTreeMap<String, Arc<Program>> {
    let mut found: BTreeMap<String, Arc<Program>> = BTreeMap::new();
    let mut todo: Vec<String> = scripts.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        if found.contains_key(&name) {
            continue;
        }
        let Some(p) = program(&name) else {
            continue;
        };
        if let Some(routine) = routine {
            todo.extend(sites(&p, routine).into_iter().flatten());
        }
        found.insert(name, p);
    }
    found
}

/// Loads, into `programs`, every script that a loaded script names as a
/// string constant in a call of routine `routine` (`ExecuteScript`), and
/// the scripts those name in turn. `read` returns a script's bytes.
pub(crate) fn close_over_execute(
    programs: &mut BTreeMap<String, Arc<Program>>,
    routine: u16,
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> ExecuteLoadReport {
    let mut report = ExecuteLoadReport::default();
    let mut named: BTreeSet<String> = BTreeSet::new();
    let mut missing: BTreeSet<String> = BTreeSet::new();
    let mut unreadable: BTreeSet<String> = BTreeSet::new();
    let mut scanned: BTreeSet<String> = BTreeSet::new();
    loop {
        // Programs not scanned yet, in name order.
        let todo: Vec<(String, Arc<Program>)> = programs
            .iter()
            .filter(|(n, _)| !scanned.contains(*n))
            .map(|(n, p)| (n.clone(), p.clone()))
            .collect();
        if todo.is_empty() {
            break;
        }
        for (name, program) in todo {
            scanned.insert(name);
            for site in sites(&program, routine) {
                report.sites += 1;
                let Some(target) = site else {
                    continue;
                };
                report.sites_constant += 1;
                named.insert(target.clone());
                if programs.contains_key(&target)
                    || missing.contains(&target)
                    || unreadable.contains(&target)
                {
                    continue;
                }
                match read(&target) {
                    None => {
                        missing.insert(target);
                    }
                    Some(bytes) => match Program::from_bytes(&target, &bytes) {
                        Ok(p) => {
                            programs.insert(target, Arc::new(p));
                            report.loaded += 1;
                        }
                        Err(_) => {
                            unreadable.insert(target);
                        }
                    },
                }
            }
        }
    }
    report.named = named.len();
    report.missing = missing.into_iter().collect();
    report.unreadable = unreadable.into_iter().collect();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_ncs::vm::ObjectId;

    #[test]
    fn names_are_lowercase_and_cut_at_sixteen() {
        assert_eq!(script_name(b" K_Test_Script "), "k_test_script");
        assert_eq!(script_name(b"ABCDEFGHIJKLMNOPQRS"), "abcdefghijklmnop");
        assert_eq!(script_name(b""), "");
        assert_eq!(script_name(&[0xff, b'a']).len(), 4);
    }

    #[test]
    fn invalid_object_ids_do_not_decode() {
        assert!(objects::decode(ObjectId::INVALID).is_none());
    }
}
