// SPDX-License-Identifier: GPL-3.0-or-later

//! Running the content invariants over a content profile.
//!
//! The runner opens the profile's resource stack once, loads `dialog.tlk`
//! and `global.jrl` through it, and then, for every selected module, makes
//! that module current and checks the conversations its capsules hold. The
//! `(global)` scope covers the conversations of every other layer (the
//! Override folder, the BIFs, `patch.erf`), resolved with no module loaded.
//!
//! Nothing is fixed or written: a failure is a count and a few names.

use std::collections::BTreeSet;

use cotoroid_formats::tlk::TlkIndex;
use cotoroid_resources::{
    ContentProfile, ProviderKind, ResRef, ResourceError, ResourceKey, ResourceManager,
    ResourceType, StackOptions,
};

use crate::dialogue::{Checker, JOURNAL_RESREF, TalkTable};
use crate::plot::{PlotSummary, run_plot};
use crate::report::ScopeReport;

/// Why a run could not be made.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ContentError {
    /// The resource stack could not be built or a lookup failed.
    #[error("resources: {0}")]
    Resource(#[from] ResourceError),
    /// A module name that has no capsule files.
    #[error("module `{0}` has no capsule files")]
    UnknownModule(String),
    /// A directory could not be read.
    #[error("i/o: {0}")]
    Io(#[from] std::io::Error),
    /// The plot-route graph could not be built or analysed (no action
    /// registry, no start module).
    #[error("plot: {0}")]
    Plot(String),
}

/// Which scopes to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    /// The `(global)` scope and every module of the install.
    All,
    /// These modules (case-insensitive names).
    Modules(Vec<String>),
}

/// What to run besides the dialogue and journal invariants.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunOptions {
    /// Build the plot-route graph and run the `plot.*` invariants (only with
    /// [`Selection::All`]).
    pub plot: bool,
    /// Start the plot analysis at this module instead of at every root.
    pub plot_from: Option<String>,
}

/// The plot-route invariants and counts of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlotCheck {
    /// The `plot.*` invariants.
    pub report: ScopeReport,
    /// Counts of the graph and the analysis.
    pub summary: PlotSummary,
}

/// The result of a run over one profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileRun {
    /// The profile id.
    pub profile: String,
    /// The journal's own invariants.
    pub journal: ScopeReport,
    /// One report per scope run, in run order (global first, then modules
    /// by name).
    pub scopes: Vec<ScopeReport>,
    /// All scopes folded together (the journal is not included).
    pub total: ScopeReport,
    /// The plot-route invariants, when they were run.
    pub plot: Option<PlotCheck>,
    /// Things worth knowing about the run itself (a talk table that could
    /// not be read, a journal that is missing).
    pub notes: Vec<String>,
}

/// The conversation keys held by the providers of the given layers.
fn dlg_keys(
    manager: &ResourceManager,
    wanted: impl Fn(ProviderKind) -> bool,
) -> Result<Vec<ResourceKey>, ResourceError> {
    let mut set = BTreeSet::new();
    for p in manager.providers().filter(|p| wanted(p.kind())) {
        for k in p.keys()? {
            if k.restype == ResourceType::Dlg {
                set.insert(k);
            }
        }
    }
    Ok(set.into_iter().collect())
}

fn is_module_layer(kind: ProviderKind) -> bool {
    matches!(kind, ProviderKind::ModuleCapsule | ProviderKind::ModuleLips)
}

/// The names of the scripts held by the current module's capsules.
fn module_script_names(manager: &ResourceManager) -> Result<BTreeSet<String>, ResourceError> {
    let mut set = BTreeSet::new();
    for p in manager.providers().filter(|p| is_module_layer(p.kind())) {
        for k in p.keys()? {
            if k.restype == ResourceType::Ncs {
                set.insert(k.resref.to_string());
            }
        }
    }
    Ok(set)
}

/// Load the profile's `dialog.tlk` through its accessor (found
/// case-insensitively in the install root; the `k1-modded` overlay first).
fn load_talk_table(profile: &ContentProfile, notes: &mut Vec<String>) -> Option<TalkTable> {
    let bytes = match profile.talk_table_bytes() {
        Ok(Some(b)) => b,
        Ok(None) => {
            notes.push("dialog.tlk not found in the install root".to_owned());
            return None;
        }
        Err(e) => {
            notes.push(format!("cannot read dialog.tlk: {e}"));
            return None;
        }
    };
    match TlkIndex::parse(&bytes) {
        Ok(index) => Some(TalkTable::from_index(&index)),
        Err(e) => {
            notes.push(format!("dialog.tlk does not parse: {e}"));
            None
        }
    }
}

/// Run the dialogue and journal invariants over `profile`.
///
/// # Errors
///
/// A [`ContentError`] if the stack cannot be opened, a module name is
/// unknown, or the stack cannot be listed. Findings are never errors; they
/// are in the result.
pub fn run_profile(
    profile: &ContentProfile,
    selection: &Selection,
    stack: StackOptions,
) -> Result<ProfileRun, ContentError> {
    run_profile_with(profile, selection, stack, &RunOptions::default())
}

/// [`run_profile`] with options (the plot-route graph).
///
/// # Errors
///
/// As [`run_profile`]. A plot analysis that cannot run (no `nwscript.nss`) is
/// a note, not an error.
pub fn run_profile_with(
    profile: &ContentProfile,
    selection: &Selection,
    stack: StackOptions,
    options: &RunOptions,
) -> Result<ProfileRun, ContentError> {
    let (mut manager, _build) = ResourceManager::open_profile(profile, stack)?;
    let mut run = ProfileRun {
        profile: profile.id.to_string(),
        ..ProfileRun::default()
    };

    let talk = load_talk_table(profile, &mut run.notes);

    manager.set_module_by_name(None)?;
    let journal_key = ResourceKey::new(
        ResRef::new(JOURNAL_RESREF).map_err(ResourceError::from)?,
        ResourceType::Jrl,
    );
    let journal_bytes = manager.resolve(&journal_key)?.map(|r| r.bytes);
    let (journal_report, journal) = Checker::check_journal(journal_bytes.as_deref());
    run.journal = journal_report;
    if journal.is_none() {
        run.notes
            .push("the journal is missing or unreadable: quest references are not checked".into());
    }

    let all_modules = manager.module_names()?;
    let modules: Vec<ResRef> = match selection {
        Selection::All => all_modules,
        Selection::Modules(names) => {
            let mut out = Vec::new();
            for n in names {
                let wanted = ResRef::new(n).map_err(|_| ContentError::UnknownModule(n.clone()))?;
                if !all_modules.contains(&wanted) {
                    return Err(ContentError::UnknownModule(n.clone()));
                }
                out.push(wanted);
            }
            out
        }
    };

    let mut checker = Checker::new(talk.as_ref(), journal.as_ref());
    let mut module_scripts: BTreeSet<String> = BTreeSet::new();
    if *selection == Selection::All {
        let keys = dlg_keys(&manager, |k| !is_module_layer(k))?;
        run.scopes
            .push(checker.check_scope(&manager, "(global)", &keys));
    }
    for module in modules {
        manager.set_module_by_name(Some(&module))?;
        module_scripts.extend(module_script_names(&manager)?);
        let keys = dlg_keys(&manager, is_module_layer)?;
        run.scopes
            .push(checker.check_scope(&manager, &module.to_string(), &keys));
    }
    manager.set_module_by_name(None)?;

    if *selection == Selection::All
        && let Some(global) = run.scopes.first_mut()
    {
        // A conversation of the global layers runs inside whichever module
        // starts it, so a script it names may live in a module capsule.
        let found = global
            .unresolved_scripts
            .iter()
            .filter(|s| module_scripts.contains(*s))
            .count();
        global.count("dlg.scripts.missing_but_in_a_module", found as u64);
    }

    run.total = ScopeReport::new("total");
    for s in &run.scopes {
        run.total.merge(s);
    }

    if options.plot && *selection == Selection::All {
        match run_plot(&mut manager, &run.profile, options.plot_from.as_deref()) {
            Ok(p) => {
                let report = p.analysis.invariants(&p.graph);
                run.plot = Some(PlotCheck {
                    report,
                    summary: p.summary,
                });
            }
            Err(e) => run
                .notes
                .push(format!("the plot-route graph was not built: {e}")),
        }
    }
    Ok(run)
}
