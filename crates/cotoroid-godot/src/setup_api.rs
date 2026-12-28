// SPDX-License-Identifier: GPL-3.0-or-later

//! `CotoroidSetup`: the first-run screen's and the Game files page's view of
//! `cotoroid-setup` (ADR-0061). Glue only: every call forwards to
//! [`crate::setup_ctl::SetupCtl`], which returns JSON values that become
//! dictionaries here. A failed call returns `{"error": "..."}`.
//!
//! Start-up arguments (after `--`): `--setup-root=<dir>` keeps every Cotoroid
//! folder under `<dir>` instead of `%LOCALAPPDATA%` (tests, screenshots) and
//! `--first-run` forces the setup screen, and `--patch-archives` makes it take
//! K1CP's download as it does on Linux (tests and screenshots). The exports `layout_root`,
//! `first_run` and `identities_file` do the same from a script.
//!
//! ```gdscript
//! var setup := CotoroidSetup.new()
//! if setup.needs_setup():
//!     var found: Dictionary = setup.scan()     # {candidates: [...], suggested}
//!     setup.choose(found["candidates"][0]["path"])
//!     var patches: Dictionary = setup.setup_patches()  # what each folder has
//!     setup.start_build()                       # a job: poll() until done
//! ```
#![allow(missing_debug_implementations)] // the type gdext generates for `#[godot_api]` has no Debug

use std::path::{Path, PathBuf};

use godot::classes::{IRefCounted, Os, ProjectSettings, RefCounted};
use godot::prelude::*;
use serde_json::Value;

use cotoroid_resources::GameId;

use crate::setup_ctl::{SetupCtl, SetupOptions};

/// First-run setup and the Game files page.
#[derive(GodotClass)]
#[class(base=RefCounted)]
pub struct CotoroidSetup {
    /// Keep every Cotoroid folder under this one (empty = `%LOCALAPPDATA%`,
    /// or the `--setup-root=` argument).
    #[export]
    layout_root: GString,
    /// Force the setup screen (or the `--first-run` argument).
    #[export]
    first_run: bool,
    /// An identity manifest file (empty = search for
    /// `config/install-identities.toml`).
    #[export]
    identities_file: GString,
    ctl: Option<SetupCtl>,
    last_error: GString,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for CotoroidSetup {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            layout_root: GString::new(),
            first_run: false,
            identities_file: GString::new(),
            ctl: None,
            last_error: GString::new(),
            base,
        }
    }
}

fn to_variant(v: &Value) -> Variant {
    match v {
        Value::Null => Variant::nil(),
        Value::Bool(b) => b.to_variant(),
        Value::Number(n) => n.as_i64().map_or_else(
            || n.as_f64().unwrap_or(0.0).to_variant(),
            |i| i.to_variant(),
        ),
        Value::String(s) => GString::from(s.as_str()).to_variant(),
        Value::Array(items) => {
            let mut out = VarArray::new();
            for item in items {
                out.push(&to_variant(item));
            }
            out.to_variant()
        }
        Value::Object(_) => to_dictionary(v).to_variant(),
    }
}

pub(crate) fn to_dictionary(v: &Value) -> VarDictionary {
    let mut out = VarDictionary::new();
    if let Value::Object(map) = v {
        for (key, item) in map {
            out.set(&GString::from(key.as_str()).to_variant(), &to_variant(item));
        }
    }
    out
}

pub(crate) fn arg_value(prefix: &str) -> Option<String> {
    Os::singleton()
        .get_cmdline_user_args()
        .as_slice()
        .iter()
        .find_map(|a| a.to_string().strip_prefix(prefix).map(str::to_owned))
}

fn has_arg(flag: &str) -> bool {
    Os::singleton()
        .get_cmdline_user_args()
        .as_slice()
        .iter()
        .any(|a| a.to_string().eq_ignore_ascii_case(flag))
}

impl CotoroidSetup {
    fn ctl(&mut self) -> &mut SetupCtl {
        let explicit = self.layout_root.to_string();
        let identities = self.identities_file.to_string();
        let first_run = self.first_run;
        self.ctl.get_or_insert_with(|| {
            let project = ProjectSettings::singleton()
                .globalize_path("res://")
                .to_string();
            let layout_root = if explicit.is_empty() {
                arg_value("--setup-root=")
            } else {
                Some(explicit)
            }
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
            SetupCtl::new(SetupOptions {
                layout_root,
                force_first_run: first_run || has_arg("--first-run"),
                project_dir: PathBuf::from(project),
                identities: (!identities.is_empty()).then(|| PathBuf::from(identities)),
                patch_archives: cfg!(target_os = "linux") || has_arg("--patch-archives"),
            })
        })
    }

    fn reply(&mut self, result: Result<Value, String>) -> VarDictionary {
        match result {
            Ok(v) => {
                self.last_error = GString::new();
                to_dictionary(&v)
            }
            Err(e) => {
                self.last_error = GString::from(e.as_str());
                let mut out = VarDictionary::new();
                out.set("error", &GString::from(e.as_str()).to_variant());
                out
            }
        }
    }

    fn started(&mut self, result: Result<(), String>) -> bool {
        match result {
            Ok(()) => {
                self.last_error = GString::new();
                true
            }
            Err(e) => {
                self.last_error = GString::from(e.as_str());
                false
            }
        }
    }
}

#[godot_api]
impl CotoroidSetup {
    /// The arguments before `--` as the program was started with them. Godot's
    /// `OS.get_cmdline_args()` leaves out those that the engine used itself,
    /// such as `--resolution` and `--disable-vsync`.
    #[func]
    fn engine_args() -> PackedStringArray {
        std::env::args_os()
            .skip(1)
            .map(|arg| arg.to_string_lossy().into_owned())
            .take_while(|arg| arg != "--" && arg != "++")
            .map(|arg| GString::from(&arg))
            .collect()
    }

    /// Whether the first-run screen must open: false in a developer checkout
    /// (one with `config/local.paths.toml`) and when an installed configuration's game folder still checks out
    /// (found again, and re-recorded, if it moved).
    #[func]
    fn needs_setup(&mut self) -> bool {
        let needed = self.ctl().needs_setup();
        if let Some(note) = self.ctl().saves_note() {
            godot_print!("saves: {note}");
        }
        needed
    }

    /// Why `needs_setup()` answered as it did (for logs and the screenshots).
    #[func]
    fn reason(&mut self) -> GString {
        GString::from(self.ctl().reason())
    }

    /// `{windows, bits64, data_root, saves_dir, cache_root, identities_loaded,
    /// identities_note, reason}`; the GPU is the screen's to add.
    #[func]
    fn requirements(&mut self) -> VarDictionary {
        let v = self.ctl().requirements();
        self.reply(Ok(v))
    }

    /// Discovers installs: `{candidates: [{path, found_by: {kind, ...},
    /// found_by_text, check: {ok, error | module_count, folders,
    /// has_executable}, identity: {edition, edition_language, language_id,
    /// language, k1cp: {state, version, hotfix}} | null}], suggested (index or
    /// -1)}`.
    #[func]
    fn scan(&mut self) -> VarDictionary {
        let v = self.ctl().scan();
        self.reply(Ok(v))
    }

    /// Describes the folder the player picked (any folder at or inside the
    /// game folder) as one candidate row, or `{error}`.
    #[func]
    fn pick_folder(&mut self, path: GString) -> VarDictionary {
        let r = self.ctl().pick_folder(Path::new(&path.to_string()));
        self.reply(r)
    }

    /// Chooses the install at `path` and writes the stored install and
    /// `paths.toml`; returns `install()`.
    #[func]
    fn choose(&mut self, path: GString) -> VarDictionary {
        let r = self.ctl().choose(Path::new(&path.to_string()));
        self.reply(r)
    }

    /// `{chosen, root, found_by, found_by_text, edition, language_id, language,
    /// profile, k1cp, paths_file}`.
    #[func]
    fn install(&mut self) -> VarDictionary {
        let v = self.ctl().install();
        self.reply(Ok(v))
    }

    /// The `paths.toml` this setup writes (point `CotoroidMods.config_file` at
    /// it for the apply job); "" when the data folder cannot be found.
    #[func]
    fn paths_file(&mut self) -> GString {
        match self.ctl().paths_file() {
            Ok(p) => GString::from(p.to_string_lossy().as_ref()),
            Err(e) => {
                self.last_error = GString::from(e.as_str());
                GString::new()
            }
        }
    }

    /// Counts of the game folder's `override`: `{present, used,
    /// ignored_by_game, unsupported, in_subfolders, long_names,
    /// case_duplicates, total}`.
    #[func]
    fn override_summary(&mut self) -> VarDictionary {
        let r = self.ctl().override_summary();
        self.reply(r)
    }

    /// `{cache_root, free_bytes, estimate_bytes, enough, known}`.
    #[func]
    fn space(&mut self) -> VarDictionary {
        let r = self.ctl().space();
        self.reply(r)
    }

    /// `{cache_root, exists, bytes}`; walks the cache folder.
    #[func]
    fn cache_size(&mut self) -> VarDictionary {
        let r = self.ctl().cache_size();
        self.reply(r)
    }

    /// The Game files page: `{root, found_by_text, configured_by, edition,
    /// language, k1cp, profile, cache_root, still_valid, override: {...},
    /// unused: {unsupported, in_subfolders, long_names, case_duplicates},
    /// report}`. `report` is the Copy report text (names, types, sizes).
    #[func]
    fn game_files(&mut self) -> VarDictionary {
        let r = self.ctl().game_files();
        self.reply(r)
    }

    /// Re-checks and re-records the stored install, finding it again if it
    /// moved; returns `game_files()`.
    #[func]
    fn rescan(&mut self) -> VarDictionary {
        let r = self.ctl().rescan();
        self.reply(r)
    }

    /// Starts the cache build of the stored profile on a worker thread.
    #[func]
    fn start_build(&mut self) -> bool {
        let r = self.ctl().start_build();
        self.started(r)
    }

    /// Where the stored install's original saves are, and what is in them:
    /// `{folders: [{path, source: "game_folder"|"virtual_store", exists}],
    /// saves: [{path, folder_name, name, area, module, time_played_seconds,
    /// kind: "quick"|"auto"|"game"|"other", slot_number, readable, reason,
    /// import_name, imported}], notes}`, newest slot first; or `{error}`.
    #[func]
    fn original_saves(&mut self) -> VarDictionary {
        let r = self.ctl().original_saves();
        self.reply(r)
    }

    /// Imports the original saves at `paths` (their `path` in `original_saves()`)
    /// as Cotoroid saves on a worker thread (job kind `import`; `poll()` says
    /// "Importing 2 of 5"). The result of the finished job is `{imported:
    /// [{path, name, file, not_applied}], failed: [{path, name, reason}],
    /// skipped: [{path, name, reason}]}`.
    #[func]
    fn start_import(&mut self, paths: PackedStringArray) -> bool {
        let list: Vec<PathBuf> = paths
            .as_slice()
            .iter()
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
        let r = self.ctl().start_import(&list);
        self.started(r)
    }

    /// Asks the running job to stop.
    #[func]
    fn cancel(&mut self) {
        self.ctl().cancel();
    }

    /// `{state: idle|running|done|failed|cancelled, kind: patch|build|import, step,
    /// detail, done, total, fraction (-1 unknown), indeterminate, elapsed_ms,
    /// message, result}`.
    #[func]
    fn poll(&mut self) -> VarDictionary {
        let v = self.ctl().poll();
        to_dictionary(&v)
    }

    // ---- KotOR II (ADR-0064 decision 10) ----

    /// Whether KotOR II is turned on (`[k2] enabled`, or `COTOROID_K2`).
    /// Everything about KotOR II below is hidden or refused while it is off.
    #[func]
    fn k2_enabled(&mut self) -> bool {
        self.ctl().k2_enabled()
    }

    /// The Game files page's KotOR II switch: `{on, can_change, why, ready,
    /// problem, lost}` (ADR-0064 amendment 13).
    #[func]
    fn k2_setting(&mut self) -> VarDictionary {
        let v = self.ctl().k2_setting();
        self.reply(Ok(v))
    }

    /// Turns KotOR II on or off (`[k2] enabled` in the configuration file);
    /// `k2_setting()` afterwards, or `{error}`.
    #[func]
    fn set_k2_enabled(&mut self, on: bool) -> VarDictionary {
        let r = self.ctl().set_k2_enabled(on);
        self.reply(r)
    }

    /// `scan()` for KotOR II: rows carry `patched`, `patches` (words) and
    /// `patch_problem` (null, or why a partly patched install is refused);
    /// `{error}` while KotOR II is off.
    #[func]
    fn scan_k2(&mut self) -> VarDictionary {
        let r = self.ctl().scan_k2();
        self.reply(r)
    }

    /// `pick_folder()` for KotOR II (its Windows game or its native Linux build).
    #[func]
    fn pick_folder_k2(&mut self, path: GString) -> VarDictionary {
        let r = self.ctl().pick_folder_k2(Path::new(&path.to_string()));
        self.reply(r)
    }

    /// Chooses and stores the KotOR II install at `path`; `{error}` (the
    /// partly-patched message, nothing stored) or `install_k2()`.
    #[func]
    fn choose_k2(&mut self, path: GString) -> VarDictionary {
        let r = self.ctl().choose_k2(Path::new(&path.to_string()));
        self.reply(r)
    }

    /// `{chosen, root, found_by_text, edition, language, profile}` of the
    /// stored KotOR II install.
    #[func]
    fn install_k2(&mut self) -> VarDictionary {
        let v = self.ctl().install_k2();
        self.reply(Ok(v))
    }

    /// `space()` for the stored KotOR II install.
    #[func]
    fn space_k2(&mut self) -> VarDictionary {
        let r = self.ctl().space_k2();
        self.reply(r)
    }

    /// Whether KotOR II can be added after the first run: it is on, setup's
    /// own configuration is in use, KotOR I is set up and KotOR II is not, or
    /// its folder is gone.
    #[func]
    fn k2_addable(&mut self) -> bool {
        self.ctl().k2_addable()
    }

    /// The title's "KotOR II found" notice: `{offer, path, reason}`; runs
    /// discovery only when KotOR II can be added and the notice is on.
    #[func]
    fn k2_found(&mut self) -> VarDictionary {
        let v = self.ctl().k2_found();
        self.reply(Ok(v))
    }

    /// Turns the "KotOR II found" notice off for good.
    #[func]
    fn dismiss_k2_found(&mut self) -> VarDictionary {
        let r = self.ctl().dismiss_k2_found();
        self.reply(r)
    }

    /// Starts the cache build of the stored KotOR II install (job kind `build`).
    #[func]
    fn start_build_k2(&mut self) -> bool {
        let r = self.ctl().start_build_k2();
        self.started(r)
    }

    /// The title's game switch: `{available, k2_enabled, current, current_title,
    /// other, other_title, profile, reason}`. Not available unless KotOR II is
    /// on and both games have an install.
    #[func]
    fn game_switch(&mut self) -> VarDictionary {
        let v = self.ctl().game_switch();
        self.reply(Ok(v))
    }

    /// Switches to `game` (`k1` or `k2`): writes its profile as
    /// `content_profile` in the configuration file; `{game, profile}` or
    /// `{error}`. The title reloads itself afterwards.
    #[func]
    fn switch_game(&mut self, game: GString) -> VarDictionary {
        let r = self.ctl().switch_game(&game.to_string());
        self.reply(r)
    }

    /// The content profile the `--game=` value `game` names (`k1`, `k2`):
    /// the configured one when it is that game's, else the stored install's,
    /// else the game's default (`k1-patched`, `k2-patched`). Empty, with
    /// `last_error()` set, for an unknown game or for `k2` while KotOR II is off.
    #[func]
    fn profile_for_game(&mut self, game: GString) -> GString {
        match self.ctl().profile_for_game_name(&game.to_string()) {
            Ok(p) => {
                self.last_error = GString::new();
                GString::from(p.as_str())
            }
            Err(e) => {
                self.last_error = GString::from(e.as_str());
                GString::new()
            }
        }
    }

    /// The game (`k1` or `k2`) the content profile `profile` belongs to;
    /// empty for a name that is no profile.
    #[func]
    fn game_of_profile(&mut self, profile: GString) -> GString {
        cotoroid_resources::ProfileId::parse(&profile.to_string())
            .map_or_else(GString::new, |p| GString::from(p.game().as_str()))
    }

    /// Makes this setup read and write the configuration file `path` (the one
    /// the caller's world reads: `--config=`) instead of looking for one; the
    /// game switch writes there. Empty `path` goes back to searching.
    #[func]
    fn use_config_file(&mut self, path: GString) {
        let p = path.to_string();
        self.ctl()
            .use_config_file((!p.is_empty()).then(|| PathBuf::from(p)));
    }

    // ---- the community patches (ADR-0064 amendment 9) ----

    /// What the title shows about the active game's patches (see
    /// `SetupCtl::patch_status`): `{game, root, patches, notice, rebuild,
    /// unbuilt}`,
    /// or `{error}`.
    #[func]
    fn patch_status(&mut self) -> VarDictionary {
        let r = self.ctl().patch_status();
        self.reply(r)
    }

    /// Turns the notice `key` off for good.
    #[func]
    fn dismiss_patch_notice(&mut self, key: GString) -> VarDictionary {
        let r = self.ctl().dismiss_patch_notice(&key.to_string());
        self.reply(r)
    }

    /// Starts applying a patch from the downloads `paths` (job `patch`), where
    /// its row or notice says `add` (ADR-0061 amendments 11 and 12; see
    /// `SetupCtl::add_patch`). A build has to follow.
    #[func]
    fn add_patch(&mut self, patch: GString, paths: PackedStringArray) -> bool {
        let files: Vec<PathBuf> = paths
            .as_slice()
            .iter()
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
        let r = self.ctl().add_patch(&patch.to_string(), &files);
        self.started(r)
    }

    /// Starts building the active game's converted files again (job `build`).
    #[func]
    fn start_rebuild(&mut self) -> bool {
        let r = self.ctl().start_rebuild();
        self.started(r)
    }

    /// Records that the build after a change of the game folder is done.
    #[func]
    fn rebuild_done(&mut self) -> VarDictionary {
        let r = self.ctl().rebuild_done();
        self.reply(r)
    }

    /// The first-run Patches step (ADR-0061 amendment 8): each chosen game's
    /// folder looked at again (see `SetupCtl::setup_patches`): `{games:
    /// [{game, title, root, problem, patches: [{patch, title, url, state,
    /// version, by_cotoroid, add, why}]}], missing, blocked}`, or `{error}`.
    #[func]
    fn setup_patches(&mut self) -> VarDictionary {
        let r = self.ctl().setup_patches();
        self.reply(r)
    }

    /// `setup_patches()` for one game (`k1`, `k2`) only: adding KotOR II
    /// after the first run (ADR-0064 amendment 12).
    #[func]
    fn setup_patches_for(&mut self, game: GString) -> VarDictionary {
        let text = game.to_string();
        let r = match GameId::parse(&text) {
            Some(g) => self.ctl().setup_patches_for(Some(g)),
            None => Err(format!("unknown game `{text}`")),
        };
        self.reply(r)
    }

    /// Records that the first run just built `game`'s (`k1`, `k2`) converted
    /// files, so the title does not ask for the same build again.
    #[func]
    fn built(&mut self, game: GString) -> VarDictionary {
        let r = self.ctl().built(&game.to_string());
        self.reply(r)
    }

    /// The last error text of a failed call ("" when none).
    #[func]
    fn last_error(&self) -> GString {
        self.last_error.clone()
    }
}
