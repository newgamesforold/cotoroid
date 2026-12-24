// SPDX-License-Identifier: GPL-3.0-or-later

//! `ncs run`: execute scripts on the NCS VM with the recording stub host.
//!
//! * `ncs run <resref|file>` runs one script and prints its outcome, the
//!   instruction count, the engine actions it called (by name) and the
//!   continuations it captured. `--trace` adds every executed offset and
//!   mnemonic (never operands, so no content text).
//! * `ncs run --all` runs every script that wins in some context of the
//!   stack (the global stack, then each module; with `--module` only that
//!   module's capsule scripts) and prints outcome counts, the abort
//!   histogram with example resrefs, instruction-count percentiles,
//!   continuation counts and the most frequent actions. It writes a per-script
//!   TSV and the summary to the output directory (game-derived names: it
//!   defaults to `private/logs/ncs-run`).
//!
//! Only the world-free engine actions of `cotoroid-ncs::actions` are
//! implemented (`--stub-only` turns them off): they run against a seeded
//! in-memory environment. The stub answers every other routine with the
//! typed default of its return type, so outcomes describe the VM and the
//! scripts' structure, not gameplay.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::Args;
use cotoroid_formats::ncs::Opcode;
use cotoroid_ncs::actions::{SimpleEnv, world_free_binding};
use cotoroid_ncs::vm::{
    ActionHandler, DEFAULT_INSTRUCTION_BUDGET, Limits, ObjectId, Outcome, Program, RunReport,
    ScriptContext, StubHost, Value, Vm, VmError,
};
use cotoroid_ncs::{ActionRegistry, Binding};
use cotoroid_resources::{
    ContentProfile, ProviderId, ProviderKind, ResRef, ResourceKey, ResourceManager, SharedProvider,
    StackOptions,
};
use rayon::prelude::*;

use crate::context::{ConfigArgs, load_from_cwd};
use crate::formats_scan::NCS_TYPE_ID;
use crate::ncs_cmd::load_registry;

/// The caller (`OBJECT_SELF`) the survey runs scripts with: an arbitrary
/// valid-looking object id.
pub const SURVEY_CALLER: ObjectId = ObjectId(0x0001_0000);

/// Arguments of `ncs run`.
#[derive(Debug, Args)]
pub struct RunArgs {
    /// Script to run: a resref (resolved through the profile's stack) or a
    /// path to an `.ncs` file.
    #[arg(required_unless_present = "all", conflicts_with = "all")]
    script: Option<String>,
    /// Run every winning script of the profile (global stack and every
    /// module).
    #[arg(long)]
    all: bool,
    /// Module context: a resref is resolved with this module loaded; with
    /// `--all`, only this module's capsule scripts run.
    #[arg(long, value_name = "NAME")]
    module: Option<String>,
    /// Instruction budget per run.
    #[arg(long, default_value_t = DEFAULT_INSTRUCTION_BUDGET)]
    budget: u64,
    /// Print every executed offset and mnemonic (single script only).
    #[arg(long)]
    trace: bool,
    /// Print the decoded instructions with operands (routine names for
    /// `ACTION`), then stop; nothing is run (single script only).
    #[arg(long)]
    disasm: bool,
    /// Run each continuation the stub receives, nested, up to this depth
    /// (0: record only).
    #[arg(long, default_value_t = 0)]
    follow: usize,
    /// Directory for the `--all` logs (default: <private>/logs/ncs-run).
    #[arg(long, value_name = "DIR")]
    out_dir: Option<PathBuf>,
    /// How many action routines the `--all` ranking shows.
    #[arg(long, default_value_t = 40)]
    top: usize,
    /// Answer every routine with the typed default, as before the world-free handlers,
    /// instead of running the world-free handlers of `cotoroid-ncs::actions`.
    #[arg(long)]
    stub_only: bool,
}

/// Upper bound on continuations run per script when following.
const MAX_FOLLOWED: usize = 64;

/// The world-free handlers bound to a registry, as the stub host uses them.
pub type WorldFree = Binding<ActionHandler<SimpleEnv>>;

/// Binds the world-free handlers to `registry`.
///
/// # Errors
///
/// A handler is registered twice, or a handler's signature differs from the
/// registry's (this `nwscript.nss` is not the one the handler was written
/// for, ADR-0009; the handler would not be bound). Handlers for routines the
/// registry lacks (`extra`: expected with a synthetic registry) are reported
/// on stderr and left unbound.
pub fn bind_world_free(registry: &ActionRegistry) -> anyhow::Result<WorldFree> {
    let binding = world_free_binding::<SimpleEnv>(registry)?;
    let report = binding.report();
    if !report.mismatched.is_empty() {
        bail!(
            "world-free handlers do not match this nwscript.nss: {} mismatched signature(s), first: {}",
            report.mismatched.len(),
            report.mismatched[0].name
        );
    }
    if !report.extra.is_empty() {
        eprintln!(
            "note: {} world-free handler(s) have no routine in this nwscript.nss and stay unbound",
            report.extra.len()
        );
    }
    Ok(binding)
}

/// Seed of the random source every survey run starts from.
pub const SURVEY_SEED: u64 = 0;

/// The outcome of one script under the stub host.
#[derive(Debug, Clone)]
pub struct ScriptRun {
    /// `global` or the module name the script was reached from.
    pub context: String,
    /// Winning provider.
    pub provider: String,
    /// Resref (lowercase).
    pub resref: String,
    /// The VM report (`None`: the script did not decode).
    pub report: Option<RunReport>,
    /// Decode error text, when it did not decode.
    pub decode_error: Option<String>,
    /// Action call counts by routine id.
    pub calls: BTreeMap<u16, u64>,
    /// Continuations received by the stub.
    pub continuations: u64,
    /// Continuations received, by routine id.
    pub continuations_by_routine: BTreeMap<u16, u64>,
    /// Outcomes of followed continuations, by kind.
    pub followed: BTreeMap<String, u64>,
    /// Calls whose argument count lies outside the prototype's range, by
    /// `(routine, count)`.
    pub argc_mismatches: BTreeMap<(u16, u8), u64>,
    /// Executed instructions by opcode (top-level run only).
    pub opcodes: BTreeMap<Opcode, u64>,
    /// Action calls answered by a world-free handler.
    pub handled_calls: u64,
}

/// What one stub-host run produced.
#[derive(Debug, Clone)]
pub struct StubRun {
    /// The VM report.
    pub report: RunReport,
    /// Action calls by routine id (followed continuations included).
    pub calls: BTreeMap<u16, u64>,
    /// Continuations received, by routine id.
    pub continuations: BTreeMap<u16, u64>,
    /// Followed continuation outcomes by kind.
    pub followed: BTreeMap<String, u64>,
    /// Calls whose argument count lies outside the prototype's range.
    pub argc_mismatches: BTreeMap<(u16, u8), u64>,
    /// Action calls answered by a world-free handler.
    pub handled_calls: u64,
}

/// Runs one decoded program with the stub host; with `handlers` the routines
/// that have a world-free handler run it (against a fresh [`SimpleEnv`]
/// seeded with [`SURVEY_SEED`]).
#[must_use]
pub fn run_program(
    vm: Vm<'_>,
    program: &Program,
    follow: usize,
    handlers: Option<&WorldFree>,
) -> StubRun {
    let mut host = if follow > 0 {
        StubHost::following(vm, program, follow, MAX_FOLLOWED)
    } else {
        StubHost::new()
    };
    if let Some(b) = handlers {
        host = host.with_handlers(b, SimpleEnv::with_seed(SURVEY_SEED));
    }
    let report = vm.run(program, &ScriptContext::new(SURVEY_CALLER), &mut host);
    let mut calls = BTreeMap::new();
    for c in host.calls() {
        *calls.entry(c.routine).or_insert(0) += 1;
    }
    let mut conts = BTreeMap::new();
    for c in host.continuations() {
        *conts.entry(c.routine).or_insert(0) += 1;
    }
    let mut followed = BTreeMap::new();
    for f in host.followed() {
        let key = match &f.outcome {
            Outcome::Aborted { error } => abort_detail(error, vm.registry()),
            other => other.kind().to_owned(),
        };
        *followed.entry(key).or_insert(0) += 1;
    }
    let mut argc_mismatches = BTreeMap::new();
    for c in host.calls() {
        if let Some(r) = vm.registry().routine(c.routine) {
            let declared = r.params.len();
            let required = r
                .params
                .iter()
                .rposition(|p| p.default.is_none())
                .map_or(0, |i| i + 1);
            let n = usize::from(c.supplied);
            if n > declared || n < required {
                *argc_mismatches.entry((c.routine, c.supplied)).or_insert(0) += 1;
            }
        }
    }
    let handled_calls = host.calls().iter().filter(|c| c.handled).count() as u64;
    StubRun {
        report,
        calls,
        continuations: conts,
        followed,
        argc_mismatches,
        handled_calls,
    }
}

fn routine_name(registry: &ActionRegistry, id: u16) -> String {
    registry
        .routine(id)
        .map_or_else(|| format!("#{id}"), |r| r.name.clone())
}

/// A sub-category for the abort histogram: the error kind plus the
/// instruction (stack and type errors) or the routine (action errors).
#[must_use]
pub fn abort_detail(error: &VmError, registry: &ActionRegistry) -> String {
    let kind = error.kind();
    match error {
        VmError::StackUnderflow { opcode, .. }
        | VmError::Misaligned { opcode, .. }
        | VmError::BadStackAccess { opcode, .. }
        | VmError::DivisionByZero { opcode, .. }
        | VmError::IntegerOverflow { opcode, .. } => format!("{kind} {}", opcode.mnemonic()),
        VmError::TypeMismatch {
            opcode,
            expected,
            found,
            ..
        } => format!(
            "{kind} {} expected {expected} found {found}",
            opcode.mnemonic()
        ),
        VmError::ArgumentCount {
            routine, supplied, ..
        } => format!(
            "{kind} {} argc={supplied}",
            routine_name(registry, *routine)
        ),
        VmError::UnknownRoutine { routine, .. }
        | VmError::NoStoredState { routine, .. }
        | VmError::BadParameter { routine, .. }
        | VmError::ReturnType { routine, .. } => {
            format!("{kind} {}", routine_name(registry, *routine))
        }
        VmError::BadObjectConstant { value, .. } => format!("{kind} {value:#x}"),
        _ => kind.to_owned(),
    }
}

fn describe_value(v: &Value) -> String {
    match v {
        Value::Int(i) => format!("int {i}"),
        Value::Float(_) => "float".to_owned(),
        Value::String(s) => format!("string ({} bytes)", s.len()),
        Value::Object(o) => format!("object {o}"),
        Value::Engine(t, h) => format!("{} handle {}", t.nss_type(), h.0),
    }
}

fn describe_outcome(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Completed { return_value } => match return_value {
            Some(v) => format!("completed (top of stack: {})", describe_value(v)),
            None => "completed (empty stack)".to_owned(),
        },
        Outcome::Aborted { error } => format!("aborted: {}: {error}", error.kind()),
        Outcome::BudgetExhausted => "budget exhausted".to_owned(),
    }
}

// ---- single script ---------------------------------------------------------------

fn run_single(
    args: &RunArgs,
    manager: &mut ResourceManager,
    registry: &ActionRegistry,
    target: &str,
) -> anyhow::Result<ExitCode> {
    let path = Path::new(target);
    let (name, bytes, source) = if path.is_file() {
        let bytes = std::fs::read(path).with_context(|| format!("cannot read {target}"))?;
        let stem = path
            .file_stem()
            .map_or_else(|| target.to_owned(), |s| s.to_string_lossy().to_lowercase());
        (stem, bytes, format!("file {}", path.display()))
    } else {
        if let Some(m) = &args.module {
            let module: ResRef = m
                .parse()
                .with_context(|| format!("bad module name `{m}`"))?;
            manager
                .set_module_by_name(Some(&module))
                .with_context(|| format!("cannot load module `{m}`"))?;
        }
        let resref = target.trim_end_matches(".ncs").to_lowercase();
        let key = ResourceKey::parse(&format!("{resref}.ncs"))
            .with_context(|| format!("bad resref `{target}`"))?;
        let resolved = manager
            .resolve(&key)?
            .with_context(|| format!("{resref}.ncs is not in the stack"))?;
        (
            resref,
            resolved.bytes,
            format!("provider {}", resolved.provider),
        )
    };
    let program = Program::from_bytes(&name, &bytes)
        .with_context(|| format!("{name} does not decode as NCS"))?;
    if args.disasm {
        print_disassembly(&program, registry);
        return Ok(ExitCode::SUCCESS);
    }
    let limits = Limits {
        instruction_budget: args.budget,
        ..Limits::default()
    };
    let vm = Vm::new(registry).with_limits(limits).with_trace(args.trace);
    let handlers = if args.stub_only {
        None
    } else {
        Some(bind_world_free(registry)?)
    };
    let StubRun {
        report,
        calls,
        continuations: conts,
        followed,
        argc_mismatches,
        handled_calls,
    } = run_program(vm, &program, args.follow, handlers.as_ref());

    println!("script: {name} ({source})");
    println!(
        "sha256: {}  instructions in file: {}",
        program.script().digest,
        program.instructions().len()
    );
    println!("outcome: {}", describe_outcome(&report.outcome));
    println!(
        "instructions executed: {}  peak stack cells: {}  peak call depth: {}",
        report.instructions, report.peak_stack_cells, report.peak_call_depth
    );
    let total: u64 = calls.values().sum();
    println!(
        "action calls: {total} ({} routines), {handled_calls} answered by world-free handlers",
        calls.len()
    );
    let mut ranked: Vec<(&u16, &u64)> = calls.iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for (id, n) in ranked {
        println!("  {n:>6}  {id:>4}  {}", routine_name(registry, *id));
    }
    let ncont: u64 = conts.values().sum();
    println!("continuations captured: {ncont}");
    for (id, n) in &conts {
        println!("  {n:>6}  via {}", routine_name(registry, *id));
    }
    for ((id, argc), n) in &argc_mismatches {
        println!(
            "argument count outside the prototype: {n} call(s) of {} with {argc}",
            routine_name(registry, *id)
        );
    }
    if let Some(p) = &report.pending_state {
        println!(
            "pending STORE_STATE (not consumed): resume {} globals {} locals {}",
            p.resume_offset,
            p.globals.len(),
            p.locals.len()
        );
    }
    if args.follow > 0 {
        println!("followed continuations (depth <= {}):", args.follow);
        for (kind, n) in &followed {
            println!("  {n:>6}  {kind}");
        }
    }
    if args.trace {
        println!("trace:");
        for step in &report.trace {
            println!("  {:08}  {}", step.offset, step.opcode.mnemonic());
        }
    }
    Ok(ExitCode::SUCCESS)
}

// ---- --all -----------------------------------------------------------------------

/// The NCS keys of a set of providers.
fn ncs_keys<'a>(
    providers: impl Iterator<Item = &'a SharedProvider>,
) -> anyhow::Result<BTreeSet<ResourceKey>> {
    let mut keys = BTreeSet::new();
    for p in providers {
        keys.extend(
            p.keys()?
                .into_iter()
                .filter(|k| k.restype.id() == NCS_TYPE_ID),
        );
    }
    Ok(keys)
}

/// Runs the winners among `keys` in the manager's current context that have
/// not run yet.
#[allow(clippy::too_many_arguments)]
fn run_context(
    manager: &ResourceManager,
    vm: Vm<'_>,
    follow: usize,
    handlers: Option<&WorldFree>,
    context: &str,
    keys: BTreeSet<ResourceKey>,
    seen: &mut BTreeSet<(String, ResourceKey)>,
    out: &mut Vec<ScriptRun>,
) -> anyhow::Result<()> {
    let mut fresh: Vec<(ProviderId, ResourceKey)> = Vec::new();
    for key in keys {
        let Some(found) = manager.lookup(&key)? else {
            continue;
        };
        if seen.insert((found.provider.to_string(), key)) {
            fresh.push((found.provider, key));
        }
    }
    let runs: Vec<ScriptRun> = fresh
        .par_iter()
        .map(|(provider, key)| {
            let resref = key.resref.to_string();
            let mut run = ScriptRun {
                context: context.to_owned(),
                provider: provider.to_string(),
                resref: resref.clone(),
                report: None,
                decode_error: None,
                calls: BTreeMap::new(),
                continuations: 0,
                continuations_by_routine: BTreeMap::new(),
                followed: BTreeMap::new(),
                argc_mismatches: BTreeMap::new(),
                opcodes: BTreeMap::new(),
                handled_calls: 0,
            };
            let bytes = match manager.read_from(provider, key) {
                Ok(Some(b)) => b,
                Ok(None) => {
                    run.decode_error = Some("not found in its provider".into());
                    return run;
                }
                Err(e) => {
                    run.decode_error = Some(e.to_string());
                    return run;
                }
            };
            match Program::from_bytes(&resref, &bytes) {
                Ok(program) => {
                    let mut s = run_program(vm, &program, follow, handlers);
                    for step in std::mem::take(&mut s.report.trace) {
                        *run.opcodes.entry(step.opcode).or_insert(0) += 1;
                    }
                    run.continuations = s.continuations.values().sum();
                    run.continuations_by_routine = s.continuations;
                    run.calls = s.calls;
                    run.followed = s.followed;
                    run.argc_mismatches = s.argc_mismatches;
                    run.handled_calls = s.handled_calls;
                    run.report = Some(s.report);
                }
                Err(e) => run.decode_error = Some(e.to_string()),
            }
            run
        })
        .collect();
    out.extend(runs);
    Ok(())
}

/// Runs every winning script of `profile` (or only `module`'s capsule
/// scripts).
///
/// # Errors
///
/// Opening the profile, switching modules, or provider errors.
pub fn run_all(
    profile: &ContentProfile,
    registry: &ActionRegistry,
    limits: Limits,
    follow: usize,
    handlers: Option<&WorldFree>,
    module: Option<&ResRef>,
) -> anyhow::Result<Vec<ScriptRun>> {
    let (mut manager, _) = ResourceManager::open_profile(profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let vm = Vm::new(registry).with_limits(limits).with_trace(true);
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let names: Vec<ResRef> = match module {
        Some(m) => vec![*m],
        None => {
            let global = ncs_keys(manager.providers())?;
            run_context(
                &manager, vm, follow, handlers, "global", global, &mut seen, &mut out,
            )?;
            manager.module_names()?
        }
    };
    for name in &names {
        manager
            .set_module_by_name(Some(name))
            .with_context(|| format!("cannot load module `{name}`"))?;
        let keys = ncs_keys(
            [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips]
                .into_iter()
                .flat_map(|k| manager.layer(k).iter()),
        )?;
        run_context(
            &manager,
            vm,
            follow,
            handlers,
            &name.to_string(),
            keys,
            &mut seen,
            &mut out,
        )?;
    }
    manager.set_module_by_name(None)?;
    Ok(out)
}

/// Aggregates of a `--all` run.
#[derive(Debug, Default)]
pub struct RunAllSummary {
    /// Scripts attempted.
    pub scripts: usize,
    /// Scripts that did not decode.
    pub decode_failures: usize,
    /// Outcome kind -> count.
    pub outcomes: BTreeMap<String, usize>,
    /// Abort kind -> (count, example resrefs).
    pub aborts: BTreeMap<String, (usize, BTreeSet<String>)>,
    /// Abort detail -> (count, example resrefs).
    pub abort_details: BTreeMap<String, (usize, BTreeSet<String>)>,
    /// Completed runs by what was left on top of the stack.
    pub returns: BTreeMap<String, usize>,
    /// Instruction counts, sorted.
    pub instructions: Vec<u64>,
    /// Routine id -> (calls, distinct scripts).
    pub routines: BTreeMap<u16, (u64, usize)>,
    /// Continuations received in total.
    pub continuations: u64,
    /// Scripts that produced at least one continuation.
    pub scripts_with_continuations: usize,
    /// Continuations by receiving routine.
    pub continuations_by_routine: BTreeMap<u16, u64>,
    /// Followed continuation outcomes.
    pub followed: BTreeMap<String, u64>,
    /// Scripts left with an unconsumed `STORE_STATE`.
    pub pending_states: usize,
    /// Executed instructions by opcode over all top-level runs.
    pub opcodes: BTreeMap<Opcode, u64>,
    /// Largest stack depth of any run, in cells.
    pub peak_cells: usize,
    /// Deepest `JSR` nesting of any run.
    pub peak_depth: usize,
    /// Calls with an argument count outside the prototype, by
    /// `(routine, count)`: (calls, example resrefs).
    pub argc_mismatches: BTreeMap<(u16, u8), (u64, BTreeSet<String>)>,
    /// Action calls answered by a world-free handler.
    pub handled_calls: u64,
}

const EXAMPLES: usize = 5;

impl RunAllSummary {
    /// Aggregates `runs`.
    #[must_use]
    pub fn of(runs: &[ScriptRun], registry: &ActionRegistry) -> Self {
        let mut s = Self {
            scripts: runs.len(),
            ..Self::default()
        };
        for run in runs {
            let Some(report) = &run.report else {
                s.decode_failures += 1;
                continue;
            };
            *s.outcomes
                .entry(report.outcome.kind().to_owned())
                .or_insert(0) += 1;
            match &report.outcome {
                Outcome::Aborted { error } => {
                    let add = |map: &mut BTreeMap<String, (usize, BTreeSet<String>)>,
                               key: String| {
                        let e = map.entry(key).or_default();
                        e.0 += 1;
                        if e.1.len() < EXAMPLES {
                            e.1.insert(run.resref.clone());
                        }
                    };
                    add(&mut s.aborts, error.kind().to_owned());
                    add(&mut s.abort_details, abort_detail(error, registry));
                }
                Outcome::Completed { return_value } => {
                    let key = match (report.stack.len(), return_value) {
                        (0, _) | (_, None) => "empty stack".to_owned(),
                        (1, Some(Value::Int(_))) => "one int cell".to_owned(),
                        (n, Some(v)) => format!("{n} cells, {} on top", v.ty()),
                    };
                    *s.returns.entry(key).or_insert(0) += 1;
                }
                Outcome::BudgetExhausted => {}
            }
            if report.pending_state.is_some() {
                s.pending_states += 1;
            }
            s.instructions.push(report.instructions);
            s.peak_cells = s.peak_cells.max(report.peak_stack_cells);
            s.peak_depth = s.peak_depth.max(report.peak_call_depth);
            for (id, n) in &run.calls {
                let e = s.routines.entry(*id).or_default();
                e.0 += n;
                e.1 += 1;
            }
            s.handled_calls += run.handled_calls;
            s.continuations += run.continuations;
            if run.continuations > 0 {
                s.scripts_with_continuations += 1;
            }
            for (id, n) in &run.continuations_by_routine {
                *s.continuations_by_routine.entry(*id).or_insert(0) += n;
            }
            for (k, n) in &run.followed {
                *s.followed.entry(k.clone()).or_insert(0) += n;
            }
            for (op, n) in &run.opcodes {
                *s.opcodes.entry(*op).or_insert(0) += n;
            }
            for (key, n) in &run.argc_mismatches {
                let e = s.argc_mismatches.entry(*key).or_default();
                e.0 += n;
                if e.1.len() < EXAMPLES {
                    e.1.insert(run.resref.clone());
                }
            }
        }
        s.instructions.sort_unstable();
        s
    }

    fn percentile(&self, p: usize) -> u64 {
        if self.instructions.is_empty() {
            return 0;
        }
        let idx = (self.instructions.len() - 1) * p / 100;
        self.instructions.get(idx).copied().unwrap_or(0)
    }

    /// Text report.
    #[must_use]
    pub fn render(&self, registry: &ActionRegistry, top: usize, header: &str) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{header}");
        let ran = self.scripts - self.decode_failures;
        let _ = writeln!(
            out,
            "scripts: {}  ran: {ran}  did not decode: {}",
            self.scripts, self.decode_failures
        );
        let _ = writeln!(out, "outcomes:");
        let completed = self.outcomes.get("completed").copied().unwrap_or(0);
        let budget = self.outcomes.get("budget_exhausted").copied().unwrap_or(0);
        let aborted: usize = self.aborts.values().map(|(n, _)| n).sum();
        let _ = writeln!(out, "  completed         {completed:>7}");
        for (k, n) in &self.returns {
            let _ = writeln!(out, "    {k:<16} {n:>7}");
        }
        let _ = writeln!(out, "  aborted           {aborted:>7}");
        let _ = writeln!(out, "  budget exhausted  {budget:>7}");
        let _ = writeln!(
            out,
            "unconsumed STORE_STATE at the end: {}",
            self.pending_states
        );
        let _ = writeln!(
            out,
            "abort kinds (count, up to {EXAMPLES} example resrefs):"
        );
        for (k, (n, ex)) in &self.aborts {
            let ex: Vec<&str> = ex.iter().map(String::as_str).collect();
            let _ = writeln!(out, "  {k:<24} {n:>6}  {}", ex.join(" "));
        }
        let _ = writeln!(out, "abort details:");
        let mut details: Vec<_> = self.abort_details.iter().collect();
        details.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(b.0)));
        for (k, (n, ex)) in details {
            let ex: Vec<&str> = ex.iter().map(String::as_str).collect();
            let _ = writeln!(out, "  {n:>6}  {k}  [{}]", ex.join(" "));
        }
        let _ = writeln!(
            out,
            "calls with an argument count outside the prototype (filled or popped; strict mode would abort):"
        );
        for ((id, argc), (n, ex)) in &self.argc_mismatches {
            let ex: Vec<&str> = ex.iter().map(String::as_str).collect();
            let _ = writeln!(
                out,
                "  {n:>6}  {} argc={argc}  [{}]",
                routine_name(registry, *id),
                ex.join(" ")
            );
        }
        let _ = writeln!(
            out,
            "instructions per run: p50 {}  p90 {}  p99 {}  max {}  total {}",
            self.percentile(50),
            self.percentile(90),
            self.percentile(99),
            self.instructions.last().copied().unwrap_or(0),
            self.instructions.iter().sum::<u64>()
        );
        let _ = writeln!(
            out,
            "peak stack cells: {}  peak call depth: {}",
            self.peak_cells, self.peak_depth
        );
        let _ = writeln!(
            out,
            "continuations: {} from {} scripts",
            self.continuations, self.scripts_with_continuations
        );
        for (id, n) in &self.continuations_by_routine {
            let _ = writeln!(out, "  {n:>7}  via {}", routine_name(registry, *id));
        }
        if !self.followed.is_empty() {
            let _ = writeln!(out, "followed continuations:");
            for (k, n) in &self.followed {
                let _ = writeln!(out, "  {n:>7}  {k}");
            }
        }
        let _ = writeln!(
            out,
            "opcodes executed: {} of {} kinds",
            self.opcodes.len(),
            Opcode::ALL.len()
        );
        for op in Opcode::ALL {
            let n = self.opcodes.get(op).copied().unwrap_or(0);
            let _ = writeln!(out, "  {:<14} {n:>9}", op.mnemonic());
        }
        let calls: u64 = self.routines.values().map(|(n, _)| n).sum();
        let _ = writeln!(
            out,
            "action calls answered by world-free handlers: {} of {calls}",
            self.handled_calls
        );
        let _ = writeln!(
            out,
            "action calls executed: {calls} over {} routines; top {top} by calls (calls, scripts, id, name):",
            self.routines.len()
        );
        let mut ranked: Vec<(&u16, &(u64, usize))> = self.routines.iter().collect();
        ranked.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(b.0)));
        for (id, (n, scripts)) in ranked.into_iter().take(top) {
            let _ = writeln!(
                out,
                "  {n:>8}  {scripts:>6}  {id:>4}  {}",
                routine_name(registry, *id)
            );
        }
        out
    }
}

/// One TSV line per script.
#[must_use]
pub fn render_tsv(runs: &[ScriptRun], registry: &ActionRegistry) -> String {
    let mut out = String::from(
        "context\tprovider\tresref\toutcome\tinstructions\tcalls\tcontinuations\tdetail\n",
    );
    for r in runs {
        let (outcome, instructions, detail) = match &r.report {
            None => (
                "decode_failed".to_owned(),
                0,
                r.decode_error.clone().unwrap_or_default(),
            ),
            Some(rep) => {
                let detail = match &rep.outcome {
                    Outcome::Aborted { error } => abort_detail(error, registry),
                    _ => String::new(),
                };
                (rep.outcome.kind().to_owned(), rep.instructions, detail)
            }
        };
        let calls: u64 = r.calls.values().sum();
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{outcome}\t{instructions}\t{calls}\t{}\t{detail}",
            r.context, r.provider, r.resref, r.continuations
        );
    }
    out
}

/// The distinct routines called (by name), with call counts.
#[must_use]
pub fn routines_called(runs: &[ScriptRun], registry: &ActionRegistry) -> Vec<(String, u64)> {
    let mut by: BTreeMap<u16, u64> = BTreeMap::new();
    for r in runs {
        for (id, n) in &r.calls {
            *by.entry(*id).or_insert(0) += n;
        }
    }
    let mut v: Vec<(String, u64)> = by
        .into_iter()
        .map(|(id, n)| (routine_name(registry, id), n))
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

fn write_file(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
}

/// Runs `ncs run`.
///
/// # Errors
///
/// Configuration, resource and I/O errors.
pub fn run(args: &RunArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let registry = load_registry(&manager)?.registry;
    if !args.all {
        let Some(target) = &args.script else {
            bail!("name a script or pass --all");
        };
        return run_single(args, &mut manager, &registry, target);
    }
    drop(manager);
    let module: Option<ResRef> = match &args.module {
        Some(m) => Some(
            m.parse()
                .with_context(|| format!("bad module name `{m}`"))?,
        ),
        None => None,
    };
    let limits = Limits {
        instruction_budget: args.budget,
        ..Limits::default()
    };
    let handlers = if args.stub_only {
        None
    } else {
        Some(bind_world_free(&registry)?)
    };
    let runs = run_all(
        &profile,
        &registry,
        limits,
        args.follow,
        handlers.as_ref(),
        module.as_ref(),
    )?;
    let summary = RunAllSummary::of(&runs, &registry);
    let scope = module
        .as_ref()
        .map_or_else(|| "all modules".to_owned(), |m| format!("module {m}"));
    let header = format!(
        "profile: {}  scope: {scope}  budget: {}  follow depth: {}  handlers: {}\nregistry: {} routines, fingerprint {}",
        profile.id,
        args.budget,
        args.follow,
        if args.stub_only {
            "stub only"
        } else {
            "world-free"
        },
        registry.routines().len(),
        registry.fingerprint()
    );
    let text = summary.render(&registry, args.top, &header);
    print!("{text}");
    let dir = args
        .out_dir
        .clone()
        .unwrap_or_else(|| loaded.config.private_root.join("logs").join("ncs-run"));
    let stem = match &module {
        Some(m) => format!("{}_run_{m}", profile.id),
        None => format!("{}_run_all", profile.id),
    };
    let stem = if args.follow > 0 {
        format!("{stem}_follow{}", args.follow)
    } else {
        stem
    };
    write_file(
        &dir.join(format!("{stem}.tsv")),
        &render_tsv(&runs, &registry),
    )?;
    write_file(&dir.join(format!("{stem}.txt")), &text)?;
    println!(
        "\nwritten: {}",
        dir.join(format!("{stem}.{{tsv,txt}}")).display()
    );
    Ok(if summary.decode_failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// `--disasm`: one line per instruction (offset, mnemonic, operands; routine
/// names for `ACTION`), for reading what a script does without running it.
fn print_disassembly(program: &Program, registry: &ActionRegistry) {
    use cotoroid_formats::ncs::Operands;
    for ins in program.instructions() {
        let operands = match &ins.operands {
            Operands::None => String::new(),
            Operands::Stack { offset, size } => format!("{offset} {size}"),
            Operands::Int(v) => v.to_string(),
            Operands::Float(bits) => f32::from_bits(*bits).to_string(),
            Operands::Str(bytes) => format!("{:?}", String::from_utf8_lossy(bytes)),
            Operands::Object(v) => v.to_string(),
            Operands::Action { routine, arg_count } => {
                format!("{} args {arg_count}", routine_name(registry, *routine))
            }
            other => format!("{other:?}"),
        };
        println!(
            "{:08}  {:<10} {operands}",
            ins.offset,
            ins.opcode.mnemonic()
        );
    }
}
