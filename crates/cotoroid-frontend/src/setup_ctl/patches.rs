// SPDX-License-Identifier: GPL-3.0-or-later

//! The community patches in the setup controller (ADR-0064 amendment 9,
//! ADR-0061 amendments 8 and 11): what each game has of K1CP, TSLRCM and K2CP, in its
//! folder and in the mod list; the first-run Patches step's model; and the one
//! notice the title shows about them. Cotoroid never goes online for a patch:
//! the player opens the mod's page in their browser and runs its own installer
//! on the game folder. On Linux, where that installer does not run, Cotoroid
//! applies K1CP from its download unless the game folder already has it.
//!
//! The game folder is looked at again each time the title opens, so a patch
//! installed (or undone by a store repair) after Cotoroid was set up is
//! noticed: the stored install follows it and asks for a rebuild of the
//! converted files. A developer checkout reads its configuration file instead,
//! and nothing is recorded.

use cotoroid_mods::ModManager;
use cotoroid_mods::list::ModList;
use cotoroid_resources::overlay::read_applied;
use cotoroid_setup::check::check_install_for;
use cotoroid_setup::error::SetupError;
use cotoroid_setup::identify::Identity;
use cotoroid_setup::identify::{PatchState, identify_game};
use cotoroid_setup::k1cp::add_patch_download;
use cotoroid_setup::releases::{CommunityPatch, InModList, PatchMemo, in_mod_list};
use cotoroid_setup::stored::set_content_profile;

use super::*;

/// What the active game has of one patch.
#[derive(Debug, Clone)]
struct PatchNow {
    patch: CommunityPatch,
    folder: PatchState,
    list: InModList,
}

impl PatchNow {
    fn present(&self) -> bool {
        self.folder.is_present() || self.list.enabled
    }

    /// The version in effect, when known.
    fn version(&self) -> Option<&str> {
        if self.list.enabled {
            self.list.version.as_deref()
        } else {
            self.folder.version()
        }
    }

    fn value(&self) -> Value {
        json!({
            "patch": self.patch.id(),
            "title": self.patch.title(),
            "url": self.patch.page_url(),
            "installer": self.patch.is_installer(),
            "in_folder": self.folder.is_present(),
            "in_mod_list": self.list.enabled,
            "version": self.version(),
        })
    }
}

/// The one thing to tell the player about the patches.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Notice {
    /// What "Don't show again" turns off; empty when it cannot be.
    key: String,
    /// `problem`, `double` or `get`.
    kind: &'static str,
    patch: CommunityPatch,
    label: String,
    /// The card's heading and its one or two sentences.
    heading: String,
    short: String,
    text: String,
}

fn recommend_text(patch: CommunityPatch, archives: bool) -> &'static str {
    let add = takes_archive(archives, patch);
    match patch {
        CommunityPatch::K1cp if add => {
            "K1CP, the KotOR I Community Patch, fixes many bugs. Cotoroid is made to be played with it. Choose \"Get K1CP\" to open its page, download it, then choose \"Add the download\": Cotoroid applies it to its own copy and leaves your game folder as it is. After that it builds its game data again."
        }
        CommunityPatch::K1cp => {
            "K1CP, the KotOR I Community Patch, fixes many bugs. Cotoroid is made to be played with it. Choose \"Get K1CP\" to open its page, download it and run its installer on your KotOR I folder, so the original game gets it too. Then choose \"I have installed it\": Cotoroid builds its game data again for the patched game."
        }
        CommunityPatch::Tslrcm if archives => {
            "TSLRCM, The Sith Lords Restored Content Mod, restores the content cut from KotOR II and fixes many bugs. Cotoroid is made to be played with it. Choose \"Get TSLRCM\" to open its page and download its installer. It is a Windows program: run it with Wine or Protontricks, and paste the folder below when it asks where to install. Start a new game after installing it: a game begun without it does not get all of it."
        }
        CommunityPatch::K2cp if add => {
            "K2CP, the KotOR II Community Patch, fixes bugs that remain with TSLRCM. Choose \"Get K2CP\" to open its page, download it, then choose \"Add the download\": Cotoroid applies it to its own copy and leaves your game folder as it is. After that it builds its game data again."
        }
        CommunityPatch::Tslrcm => {
            "TSLRCM, The Sith Lords Restored Content Mod, restores the content cut from KotOR II and fixes many bugs. Cotoroid is made to be played with it. Choose \"Get TSLRCM\" to open its page, download its installer and run it on your KotOR II folder, so the original game gets it too. Start a new game after installing it: a game begun without it does not get all of it."
        }
        CommunityPatch::K2cp => {
            "K2CP, the KotOR II Community Patch, fixes bugs that remain with TSLRCM. Choose \"Get K2CP\" to open its page, download it and run its installer on your KotOR II folder, after TSLRCM. Then choose \"I have installed it\": Cotoroid builds its game data again for the patched game."
        }
    }
}

/// Picks the notice: a patch applied twice, then the first patch that is
/// missing. A missing TSLRCM hides K2CP, which needs it, also when its own
/// notice is turned off.
fn pick_notice(
    now: &[PatchNow],
    archives: bool,
    dismissed: &dyn Fn(&str) -> bool,
) -> Option<Notice> {
    let shown = |n: Notice| (!dismissed(&n.key)).then_some(n);
    for p in now {
        if p.folder.is_present() && p.list.enabled {
            let t = p.patch.title();
            let n = Notice {
                key: format!("double:{}", p.patch.id()),
                kind: "double",
                patch: p.patch,
                label: "Open Mods".to_owned(),
                heading: format!("{t} is applied twice"),
                short: "It is in your game folder and in the mod list.".to_owned(),
                text: format!(
                    "{t} is in your game folder and also turned on in Cotoroid's mod list, so it is applied twice. Turn it off on the Mods page and apply."
                ),
            };
            if let Some(n) = shown(n) {
                return Some(n);
            }
        }
    }
    let p = now.iter().find(|p| !p.present())?;
    let t = p.patch.title();
    shown(Notice {
        key: format!("get:{}", p.patch.id()),
        kind: "get",
        patch: p.patch,
        label: format!("Get {t}"),
        heading: format!("{t} is not installed"),
        short: match p.patch {
            CommunityPatch::Tslrcm => "Recommended: it restores cut content and fixes many bugs.",
            _ => "Recommended: it fixes many bugs.",
        }
        .to_owned(),
        text: recommend_text(p.patch, archives).to_owned(),
    })
}

/// What the game folder has of `patch`.
fn folder_state(patch: CommunityPatch, id: &Identity) -> PatchState {
    match patch {
        CommunityPatch::K1cp => match &id.k1cp {
            K1cpState::Found { version, hotfix } => PatchState::Found {
                version: hotfix.clone().unwrap_or_else(|| version.clone()),
            },
            K1cpState::FoundUnknownVersion => PatchState::FoundUnknownVersion,
            K1cpState::NotFound => PatchState::NotFound,
        },
        _ => id
            .patch(patch.id())
            .cloned()
            .unwrap_or(PatchState::NotFound),
    }
}

/// Whether Cotoroid applies `patch` from its download here (ADR-0061 amendments
/// 11 and 12): K1CP, and K2CP over a folder that has TSLRCM. TSLRCM itself is an
/// installer program.
fn takes_archive(archives: bool, patch: CommunityPatch) -> bool {
    archives && !patch.is_installer()
}

/// `root` as a patch's own installer needs it. Where that Windows program runs
/// under Wine (`wine`), the whole file system is its drive `Z:`.
fn installer_root(root: &Path, wine: bool) -> String {
    let text = root.to_string_lossy();
    if wine && text.starts_with('/') {
        format!("Z:{}", text.replace('/', "\\"))
    } else {
        text.into_owned()
    }
}

/// One row of the first-run Patches step: `installed`, `unknown_version`,
/// `missing`, or `waiting` (K2CP while TSLRCM is missing: it needs it).
/// `applied` is the patch as Cotoroid applies it from the mod list.
fn setup_row(
    patch: CommunityPatch,
    folder: &PatchState,
    applied: &InModList,
    tslrcm_in: bool,
    archives: bool,
) -> Value {
    let by_cotoroid = !folder.is_present() && applied.enabled;
    let state = match folder {
        PatchState::NotFound if by_cotoroid => "installed",
        PatchState::Found { .. } => "installed",
        PatchState::FoundUnknownVersion => "unknown_version",
        PatchState::NotFound if patch == CommunityPatch::K2cp && !tslrcm_in => "waiting",
        PatchState::NotFound => "missing",
    };
    let by_download = takes_archive(archives, patch);
    json!({
        "patch": patch.id(),
        "title": patch.title(),
        "url": patch.page_url(),
        "state": state,
        "version": if by_cotoroid { applied.version.as_deref() } else { folder.version() },
        "by_cotoroid": by_cotoroid,
        "add": by_download && !folder.is_present() && state != "waiting",
        "by_download": by_download,
        "why": match patch {
            CommunityPatch::Tslrcm => "Restores the content cut from KotOR II and fixes many bugs.",
            CommunityPatch::K2cp => "Fixes bugs that remain with TSLRCM.",
            CommunityPatch::K1cp => "Fixes many bugs. Cotoroid is made to be played with it.",
        },
    })
}

impl SetupCtl {
    fn active_config(&self) -> Result<cotoroid_resources::ResolvedConfig, String> {
        self.resolve_for(None)
    }

    /// Where the notices the player turned off are kept. (The folder is the
    /// one Cotoroid once downloaded patches into; the file stays where it was.)
    pub(super) fn memo_path(&self) -> Result<PathBuf, String> {
        Ok(self
            .active_config()?
            .cache_root
            .join("downloads")
            .join("patches.json"))
    }

    pub(super) fn edit_memo(&self, change: impl FnOnce(&mut PatchMemo)) -> Result<(), String> {
        let path = self.memo_path()?;
        let mut memo = PatchMemo::load(&path);
        change(&mut memo);
        memo.save(&path).map_err(|e| e.to_string())
    }

    /// The stored install of `game`, when the configuration in use is setup's
    /// own file (not a developer's, which is never written).
    fn recorded(&self, game: GameId) -> Option<StoredInstall> {
        let own = self.layout.as_ref()?.paths_file();
        let used = self.config_file()?;
        if normalize_path(&own) != normalize_path(&used) {
            return None;
        }
        match game {
            GameId::K1 => self.stored(),
            GameId::K2 => self.stored_k2(),
        }
    }

    /// `stored` brought up to date with what was identified in its folder, or
    /// `None` when there is nothing to store. Without an identity manifest every
    /// patch looks as if it were gone, so what is stored stays.
    fn rechecked(&self, stored: &StoredInstall, id: &Identity) -> Option<StoredInstall> {
        if self.manifest.is_empty() || id.k2_patch_problem().is_some() {
            return None;
        }
        stored.recheck(id)
    }

    /// Writes `next` as the stored install of its game. The active game stays:
    /// a KotOR I record would otherwise make KotOR I's profile the active one.
    fn record(&mut self, next: StoredInstall, active: ProfileId) -> Result<(), String> {
        let layout = self.layout()?.clone();
        write_all(&layout, &next).map_err(|e| e.to_string())?;
        if active.game() != next.game {
            set_content_profile(&layout.paths_file(), active).map_err(|e| e.to_string())?;
        }
        match next.game {
            GameId::K1 => *lock(&self.stored) = Some(next),
            GameId::K2 => *lock(&self.stored_k2) = Some(next),
        }
        Ok(())
    }

    /// What the title shows about the active game's patches:
    /// `{game, root, installer_root, wine, patches: [{patch, title, url,
    /// installer, in_folder, in_mod_list, version}], notice: null | {key, kind, patch, label,
    /// heading, short, text}, rebuild, unbuilt}`. Looks at the game folder again
    /// and records what changed since the last time; `rebuild` is true until the
    /// converted files were built for it, `unbuilt` while there are none at all
    /// (the first build was not finished, or the cache folder was deleted). A
    /// mod set's cache is the Mods page's, and a developer's is never asked for.
    ///
    /// # Errors
    ///
    /// The configuration cannot be read, the game folder fails its check, or
    /// the record cannot be written.
    pub fn patch_status(&mut self) -> Result<Value, String> {
        let cfg = self.active_config()?;
        let game = cfg.game;
        let recorded = self.recorded(game);
        let root = recorded.as_ref().map_or_else(
            || cfg.install_root(cfg.content_profile).to_path_buf(),
            |s| s.root.clone(),
        );
        check_install_for(game, &root).map_err(|e| e.to_string())?;
        let id = identify_game(game, &root, &self.manifest);
        let problem = (game == GameId::K2)
            .then(|| id.k2_patch_problem())
            .flatten();
        let mut rebuild = false;
        let mut unbuilt = false;
        if let Some(stored) = recorded {
            let next = self.rechecked(&stored, &id);
            rebuild = next.as_ref().unwrap_or(&stored).rebuild;
            if let Some(next) = next {
                self.record(next, cfg.content_profile)?;
            }
            let active = self.active_config()?;
            let modded = ProfileId::modded_of(game);
            let built = |id| {
                if id == modded {
                    crate::mods_ctl::modded_cache_built(
                        &active.cache_root,
                        &active.mods_cache_root(game),
                        active.install_root(modded),
                        game,
                    )
                } else {
                    crate::session::has_base_cache(&active.cache_root, id)
                }
            };
            // The mod set is the configured content only when setup applied K1CP
            // or K2CP itself (ADR-0061 amendments 11 and 12); one the player turns on is the Mods page's.
            if crate::game_files::are_live() {
                // Nothing converted is out of date when the install changes.
                rebuild = false;
            }
            rebuild |= !built(active.content_profile);
            unbuilt = !built(active.content_profile)
                && ![Profile::Vanilla, Profile::Patched]
                    .into_iter()
                    .any(|p| built(games::profile_id(game, p)));
        }
        // Mods go over the base; only what is in that folder can be doubled.
        let mods = ModList::load(&cfg.mod_list)
            .map(|l| l.mods)
            .map_err(|e| e.to_string())?;
        let same_base = cfg.install_root(ProfileId::modded_of(game)) == root;
        let now: Vec<PatchNow> = CommunityPatch::of(game)
            .iter()
            .map(|&patch| {
                let folder = folder_state(patch, &id);
                let mut list = in_mod_list(patch, &mods);
                if folder.is_present() && !same_base {
                    list = InModList::default();
                }
                PatchNow {
                    patch,
                    folder,
                    list,
                }
            })
            .collect();
        let memo = PatchMemo::load(&self.memo_path()?);
        let notice = match problem {
            Some(text) => Some(Notice {
                key: String::new(),
                kind: "problem",
                patch: CommunityPatch::Tslrcm,
                label: "Repair TSLRCM".to_owned(),
                heading: "TSLRCM needs a look".to_owned(),
                short: "Part of it is missing from your KotOR II folder.".to_owned(),
                text,
            }),
            // Without identities nothing in the folder can be recognised, and
            // an installed patch would be recommended again.
            None if self.manifest.is_empty() => None,
            None => pick_notice(&now, self.options.patch_archives, &|k| {
                memo.dismissed.contains(k)
            }),
        };
        Ok(json!({
            "game": game.as_str(),
            "root": root.to_string_lossy(),
            "installer_root": installer_root(&root, self.options.patch_archives),
            "wine": self.options.patch_archives,
            "patches": now.iter().map(PatchNow::value).collect::<Vec<_>>(),
            "notice": notice.map(|n| json!({
                "key": n.key,
                "kind": n.kind,
                "patch": n.patch.id(),
                "title": n.patch.title(),
                "url": n.patch.page_url(),
                "installer": n.patch.is_installer(),
                "add": n.kind == "get" && takes_archive(self.options.patch_archives, n.patch),
                "label": n.label,
                "heading": n.heading,
                "short": n.short,
                "text": n.text,
            })),
            "rebuild": rebuild,
            "unbuilt": unbuilt,
        }))
    }

    // ---- K1CP and K2CP from their downloads (ADR-0061 amendments 11, 12) ----

    /// Starts applying `patch` (K1CP or K2CP) from the downloads `files` (the
    /// release, its hotfix, or both) on a worker thread (job kind `patch`): into
    /// its game's mod list, first, then the list resolved over the game folder.
    /// The stored install becomes `k1-modded` or `k2-modded` and is marked for a
    /// build; nothing is converted here, so the
    /// one build that follows is for the patched content. The game folder and
    /// the player's downloads are only read. The result is `{names, version,
    /// hotfix}`. A failure or a cancel leaves the mod list, the applied set and
    /// the stored install as they were.
    ///
    /// # Errors
    ///
    /// Not offered here, TSLRCM (an installer program), no stored install of the
    /// patch's game in setup's own configuration, a game folder that already has
    /// the patch (it would be applied twice), K2CP over a folder without TSLRCM,
    /// or a job is already running.
    pub fn add_patch(&self, patch: &str, files: &[PathBuf]) -> Result<(), String> {
        let patch = CommunityPatch::parse(patch)
            .filter(|p| takes_archive(self.options.patch_archives, *p))
            .ok_or_else(|| format!("`{patch}` is installed with its own installer"))?;
        let game = patch.game();
        let title = patch.title();
        if game == GameId::K2 {
            self.require_k2()?;
        }
        let cfg = self.active_config()?;
        let stored = self
            .recorded(game)
            // A KotOR I record would make it the active game.
            .filter(|_| game == GameId::K2 || cfg.game == GameId::K1)
            .ok_or_else(|| format!("no {} install has been chosen yet", game.title()))?;
        self.require_manifest()?;
        let id = identify_game(game, &stored.root, &self.manifest);
        if folder_state(patch, &id).is_present() {
            return Err(format!("{title} is already in your game folder"));
        }
        if game == GameId::K2 && !id.is_k2_patched() {
            return Err(format!("{title} goes over TSLRCM: install TSLRCM first"));
        }
        let layout = self.layout()?.clone();
        let manifest = self.manifest.clone();
        let files = files.to_vec();
        let cell = Arc::clone(match game {
            GameId::K1 => &self.stored,
            GameId::K2 => &self.stored_k2,
        });
        let progress = Arc::clone(&self.mods_progress);
        let cache = cfg.mods_cache_root(game);
        let manifest_root = cfg.manifest_root;
        self.spawn("patch", move |ctx| {
            ctx.step("Reading the download");
            let list_file = layout.mod_list_file_for(game);
            let mods_root = layout.for_game(game).mods_root;
            let list_before = std::fs::read(&list_file).ok();
            let applied_before = read_applied(&cache).ok().flatten();
            let work = || -> Result<Value, SetupError> {
                std::fs::create_dir_all(&mods_root)?;
                let mut mods =
                    ModManager::new(Some(&mods_root), &cache, &list_file).with_game(game);
                mods.progress = Some(Arc::clone(&progress));
                let added = add_patch_download(&mods, patch, &files, &manifest)?;
                mods.apply(&stored.root, Some(&manifest_root), false)?;
                mods.progress = None;
                mods.acknowledge()?;
                let mut next = stored.clone();
                next.profile = Profile::Modded;
                next.rebuild = true;
                if patch == CommunityPatch::K1cp
                    && let Some(version) = added.version.clone()
                {
                    next.k1cp = K1cpState::Found {
                        version,
                        hotfix: added.hotfix.clone(),
                    };
                }
                write_all(&layout, &next)?;
                *lock(&cell) = Some(next);
                Ok(json!({
                    "names": added.names,
                    "version": added.version,
                    "hotfix": added.hotfix,
                }))
            };
            match work() {
                Ok(v) => ctx.finish_done(v),
                Err(e) => {
                    let _ = match list_before {
                        Some(bytes) => std::fs::write(&list_file, bytes),
                        None => std::fs::remove_file(&list_file),
                    };
                    crate::mods_ctl::restore_applied(&cache, applied_before.as_deref());
                    if progress.is_cancelled() {
                        ctx.finish_cancelled("Cancelled. Nothing was changed.");
                    } else {
                        ctx.finish_failed(format!("{title} was not applied: {e}"));
                    }
                }
            }
        })
    }

    /// Turns the notice `key` off for good.
    ///
    /// # Errors
    ///
    /// It cannot be written.
    pub fn dismiss_patch_notice(&self, key: &str) -> Result<Value, String> {
        self.edit_memo(|m| {
            m.dismissed.insert(key.to_owned());
        })?;
        Ok(json!({}))
    }

    /// Starts the build of the active game's converted files, after
    /// [`Self::patch_status`] said `rebuild`. [`Self::rebuild_done`] ends it.
    ///
    /// # Errors
    ///
    /// As [`Self::start_build`].
    pub fn start_rebuild(&self) -> Result<(), String> {
        match self.active_config()?.game {
            GameId::K1 => self.start_build(),
            GameId::K2 => self.start_build_k2(),
        }
    }

    /// Records that the converted files fit the game folder again.
    ///
    /// # Errors
    ///
    /// The record cannot be written.
    pub fn rebuild_done(&mut self) -> Result<Value, String> {
        let active = self.active_config()?.content_profile;
        if let Some(mut s) = self.recorded(active.game())
            && s.rebuild
        {
            s.rebuild = false;
            self.record(s, active)?;
        }
        Ok(json!({}))
    }

    // ---- the first-run Patches step (ADR-0061 amendment 8) ----

    /// The first-run Patches step's model, for each chosen game:
    /// `{games: [{game, title, root, installer_root, wine, problem, patches:
    /// [{patch, title, url, state, version, by_cotoroid, by_download, add,
    /// why}]}], missing, blocked}`. `by_download`: Cotoroid applies this patch
    /// from its download here, and `add` that it can now ([`Self::add_patch`]);
    /// `by_cotoroid`: it is turned on in the mod list, put there by setup or by
    /// the player on the Mods page, and the game folder does not have it.
    /// `installer_root` is the folder as a patch's own installer needs it, which
    /// runs under Wine where `wine` is true. Looks at each game folder
    /// again and makes the stored install follow it (its rebuild mark is set
    /// when it changed; the first-run build clears it through [`Self::built`]).
    /// `missing` counts the patches not installed (K2CP waiting for TSLRCM
    /// included); `blocked` is true while a folder fails its patch check.
    ///
    /// # Errors
    ///
    /// No KotOR I install chosen, or a record cannot be written.
    pub fn setup_patches(&mut self) -> Result<Value, String> {
        self.setup_patches_for(None)
    }

    /// [`Self::setup_patches`] for one game only (`Some`), as adding KotOR II
    /// after the first run shows it (ADR-0064 amendment 12); `None` is every
    /// chosen game.
    ///
    /// # Errors
    ///
    /// The game has no stored install (with `None`: KotOR I has none), or a
    /// record cannot be written.
    pub fn setup_patches_for(&mut self, only: Option<GameId>) -> Result<Value, String> {
        let stored = match only {
            None => {
                let mut all = vec![self.require_stored()?];
                if self.k2_enabled()
                    && let Some(k2) = self.stored_k2()
                {
                    all.push(k2);
                }
                all
            }
            Some(GameId::K1) => vec![self.require_stored()?],
            Some(GameId::K2) => {
                self.require_k2()?;
                vec![
                    self.stored_k2()
                        .ok_or_else(|| "no KotOR II install has been chosen yet".to_owned())?,
                ]
            }
        };
        let mut games = Vec::new();
        let mut missing = 0usize;
        let mut blocked = false;
        for s in stored {
            let game = s.game;
            let id = identify_game(game, &s.root, &self.manifest);
            let problem = (game == GameId::K2)
                .then(|| id.k2_patch_problem())
                .flatten();
            if let Some(next) = self.rechecked(&s, &id) {
                // KotOR I stays the active game while the first run lasts,
                // and keeps the profile it is configured with (a KotOR II
                // added later must not turn `k1-modded` into `k1-patched`).
                let active = match game {
                    GameId::K1 => games::profile_id(GameId::K1, next.profile),
                    GameId::K2 => self
                        .resolve_for(None)
                        .ok()
                        .map(|c| c.content_profile)
                        .filter(|p| p.game() == GameId::K1)
                        .or_else(|| {
                            self.stored()
                                .map(|k| games::profile_id(GameId::K1, k.profile))
                        })
                        .unwrap_or(ProfileId::default_of(GameId::K1)),
                };
                self.record(next, active)?;
            }
            blocked |= problem.is_some();
            let tslrcm_in = folder_state(CommunityPatch::Tslrcm, &id).is_present();
            // Whoever put a patch there: setup itself, or the player on the Mods page.
            let mods = ModList::load(&self.layout()?.mod_list_file_for(game))
                .map_err(|e| e.to_string())?
                .mods;
            let rows: Vec<Value> = CommunityPatch::of(game)
                .iter()
                .map(|&p| {
                    let folder = folder_state(p, &id);
                    let applied = in_mod_list(p, &mods);
                    if !folder.is_present() && !applied.enabled {
                        missing += 1;
                    }
                    setup_row(p, &folder, &applied, tslrcm_in, self.options.patch_archives)
                })
                .collect();
            games.push(json!({
                "game": game.as_str(),
                "title": match game {
                    GameId::K1 => "KotOR I",
                    GameId::K2 => "KotOR II",
                },
                "root": s.root.to_string_lossy(),
                "installer_root": installer_root(&s.root, self.options.patch_archives),
                "wine": self.options.patch_archives,
                "problem": problem,
                "patches": rows,
            }));
        }
        Ok(json!({ "games": games, "missing": missing, "blocked": blocked }))
    }

    /// Records that the converted files of `game`'s stored install were just
    /// built for what its folder holds: its rebuild mark is cleared.
    ///
    /// # Errors
    ///
    /// An unknown game, or the record cannot be written.
    pub fn built(&mut self, game: &str) -> Result<Value, String> {
        let game = GameId::parse(game).ok_or_else(|| format!("unknown game `{game}`"))?;
        let stored = match game {
            GameId::K1 => self.stored(),
            GameId::K2 => self.stored_k2(),
        };
        if let Some(mut s) = stored.filter(|s| s.rebuild) {
            s.rebuild = false;
            let active = self.active_config()?.content_profile;
            self.record(s, active)?;
        }
        Ok(json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup_ctl::tests::make_install;
    use cotoroid_setup::identify::{K1cpEntry, K2CP, PatchEntry, TSLRCM, make_identity_entry};
    use cotoroid_setup::registry::FakeRegistry;
    use std::fs;

    fn now(patch: CommunityPatch, folder: Option<&str>, list: Option<&str>) -> PatchNow {
        PatchNow {
            patch,
            folder: folder.map_or(PatchState::NotFound, |v| PatchState::Found {
                version: v.to_owned(),
            }),
            list: InModList {
                enabled: list.is_some(),
                version: list.map(str::to_owned),
            },
        }
    }

    #[test]
    fn the_notice_is_the_first_thing_that_matters() {
        use CommunityPatch::{K1cp, K2cp, Tslrcm};
        let pick = |now: &[PatchNow]| {
            pick_notice(now, false, &|_| false).map(|n| (n.kind, n.patch, n.key))
        };
        let none = || (now(Tslrcm, None, None), now(K2cp, None, None));
        let (t, k) = none();
        assert_eq!(pick(&[t, k]), Some(("get", Tslrcm, "get:tslrcm".into())));
        assert_eq!(
            pick(&[now(Tslrcm, Some("1.8.6"), None), now(K2cp, None, None)]),
            Some(("get", K2cp, "get:k2cp".into()))
        );
        assert_eq!(
            pick(&[
                now(Tslrcm, Some("1.8.6"), None),
                now(K2cp, None, Some("1.7.0"))
            ]),
            None
        );
        // A newer release is not announced: nothing reads the release pages.
        assert_eq!(pick(&[now(K1cp, Some("1.0.0"), None)]), None);
        assert_eq!(
            pick(&[now(K1cp, Some("1.10.1"), Some("1.10.1"))])
                .unwrap()
                .0,
            "double"
        );
        // TSLRCM turned off: K2CP, which needs it, is not offered either.
        let (t, k) = none();
        assert_eq!(pick_notice(&[t, k], false, &|k| k == "get:tslrcm"), None);
    }

    struct Fx {
        dir: tempfile::TempDir,
        manifest: IdentityManifest,
    }

    impl Fx {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for (game, exe) in [("k1", "swkotor.exe"), ("k2", "swkotor2.exe")] {
                let p = dir.path().join(game);
                make_install(&p);
                fs::create_dir_all(p.join("override")).unwrap();
                if exe != "swkotor.exe" {
                    fs::remove_file(p.join("swkotor.exe")).unwrap();
                }
                fs::write(p.join(exe), b"exe").unwrap();
            }
            let scratch = dir.path().join("scratch");
            fs::create_dir_all(&scratch).unwrap();
            fs::write(scratch.join("t.mod"), b"tslrcm").unwrap();
            fs::write(scratch.join("k.mdl"), b"k2cp").unwrap();
            let entry = |name: &str, version: &str, dir: &str, file: &str| {
                let mut files = make_identity_entry(&scratch, &[file]);
                files[0].path = format!("{dir}/{file}");
                PatchEntry {
                    game: GameId::K2,
                    name: name.to_owned(),
                    version: version.to_owned(),
                    files,
                }
            };
            let manifest = IdentityManifest {
                patches: vec![
                    entry(TSLRCM, "1.8.6", "modules", "t.mod"),
                    entry(K2CP, "1.6.3", "override", "k.mdl"),
                ],
                ..IdentityManifest::default()
            };
            Self { dir, manifest }
        }

        fn game(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn ctl(&self) -> SetupCtl {
            let mut ctl = SetupCtl::with_environment(
                SetupOptions {
                    layout_root: Some(self.dir.path().join("root")),
                    force_first_run: false,
                    project_dir: self.dir.path().join("project"),
                    identities: None,
                    patch_archives: false,
                },
                Box::new(FakeRegistry::new()),
                BTreeMap::from([("COTOROID_K2".to_owned(), "1".to_owned())]),
                Vec::new(),
            );
            ctl.manifest = self.manifest.clone();
            ctl
        }

        /// A finished (empty) asset cache of `profile`, as a build leaves it.
        fn write_cache(&self, ctl: &SetupCtl, profile: &str) {
            let assets = ctl
                .active_config()
                .unwrap()
                .cache_root
                .join(profile)
                .join("assets");
            fs::create_dir_all(assets.join("fp")).unwrap();
            fs::write(assets.join("LATEST"), "fp\n").unwrap();
            fs::write(assets.join("fp").join("index.json"), "{}").unwrap();
        }

        fn install_tslrcm(&self) {
            let m = self.game("k2").join("modules");
            fs::create_dir_all(&m).unwrap();
            fs::write(m.join("t.mod"), b"tslrcm").unwrap();
        }
    }

    #[test]
    fn tslrcm_installed_after_cotoroid_is_noticed_and_asks_for_a_rebuild() {
        let fx = Fx::new();
        let mut ctl = fx.ctl();
        ctl.choose(&fx.game("k1")).unwrap();
        ctl.choose_k2(&fx.game("k2")).unwrap();
        // The first run built it.
        fx.write_cache(&ctl, "k2-vanilla");
        ctl.built("k2").unwrap();
        ctl.switch_game("k2").unwrap();
        let s = ctl.patch_status().unwrap();
        assert_eq!(s["game"], "k2");
        assert_eq!(s["notice"]["patch"], "tslrcm", "{s}");
        assert_eq!(s["notice"]["kind"], "get");
        assert_eq!(s["rebuild"], false);
        // The player runs the TSLRCM installer and starts Cotoroid again.
        fx.install_tslrcm();
        let mut ctl = fx.ctl();
        let s = ctl.patch_status().unwrap();
        assert_eq!(s["rebuild"], true);
        assert_eq!(s["unbuilt"], false, "the patches changed: an update");
        assert_eq!(s["patches"][0]["version"], "1.8.6");
        assert_eq!(s["notice"]["patch"], "k2cp");
        assert_eq!(ctl.install_k2()["profile"], "k2-patched");
        assert_eq!(
            ctl.resolve_for(None).unwrap().content_profile,
            ProfileId::K2Patched
        );
        // Asked for until it is done, also after a restart.
        let mut ctl = fx.ctl();
        assert_eq!(ctl.patch_status().unwrap()["rebuild"], true);
        fx.write_cache(&ctl, "k2-patched");
        ctl.rebuild_done().unwrap();
        assert_eq!(ctl.patch_status().unwrap()["rebuild"], false);
        assert_eq!(fx.ctl().patch_status().unwrap()["rebuild"], false);
        // KotOR I's record is untouched, and it is asked about on its own.
        ctl.switch_game("k1").unwrap();
        let s = ctl.patch_status().unwrap();
        assert_eq!(
            (&s["game"], &s["notice"]["patch"]),
            (&json!("k1"), &json!("k1cp"))
        );
    }

    #[test]
    fn without_an_identity_manifest_the_stored_patches_stay_as_they_are() {
        let mut fx = Fx::new();
        fs::write(fx.game("k1").join("override/c.mdl"), b"k1cp").unwrap();
        fx.manifest.k1cp.push(K1cpEntry {
            game: GameId::K1,
            version: "1.10.0".to_owned(),
            hotfix: Some("1.10.1".to_owned()),
            files: make_identity_entry(&fx.game("k1"), &["override/c.mdl"]),
        });
        fx.install_tslrcm();
        let mut ctl = fx.ctl();
        ctl.choose(&fx.game("k1")).unwrap();
        ctl.choose_k2(&fx.game("k2")).unwrap();
        for (game, profile) in [("k1", "k1-patched"), ("k2", "k2-patched")] {
            fx.write_cache(&ctl, profile);
            ctl.built(game).unwrap();
        }
        let layout = ctl.layout().unwrap().clone();
        let files = [
            layout.install_file_for(GameId::K1),
            layout.install_file_for(GameId::K2),
            layout.paths_file(),
        ];
        let read = || files.clone().map(|f| fs::read_to_string(f).unwrap());

        for game in ["k1", "k2"] {
            ctl.switch_game(game).unwrap();
            let before = read();
            let mut blind = fx.ctl();
            blind.manifest = IdentityManifest::default();
            // The title asks for no patch and no build.
            let s = blind.patch_status().unwrap();
            assert_eq!(s["rebuild"], false, "{s}");
            assert!(s["notice"].is_null(), "{s}");
            blind.setup_patches().unwrap();
            // What would have to store a status says why it does not.
            for refused in [
                blind.rescan().unwrap_err(),
                blind.choose(&fx.game("k1")).unwrap_err(),
                blind.choose_k2(&fx.game("k2")).unwrap_err(),
            ] {
                assert!(refused.contains("cannot be recognised"), "{refused}");
            }
            assert_eq!(read(), before);
        }
        // With it, nothing has changed either.
        let s = fx.ctl().patch_status().unwrap();
        assert_eq!(s["rebuild"], false, "{s}");
    }

    #[test]
    fn a_folder_with_k2cp_alone_is_a_problem_and_is_not_recorded() {
        let fx = Fx::new();
        let mut ctl = fx.ctl();
        ctl.choose_k2(&fx.game("k2")).unwrap();
        fx.write_cache(&ctl, "k2-vanilla");
        ctl.built("k2").unwrap();
        fs::write(fx.game("k2").join("override/k.mdl"), b"k2cp").unwrap();
        let s = ctl.patch_status().unwrap();
        assert_eq!(s["notice"]["kind"], "problem");
        assert_eq!(s["notice"]["key"], "");
        assert_eq!(s["rebuild"], false);
        assert_eq!(ctl.install_k2()["profile"], "k2-vanilla");
    }

    #[test]
    fn a_notice_can_be_turned_off_and_an_old_memo_is_read() {
        let fx = Fx::new();
        let mut ctl = fx.ctl();
        fx.install_tslrcm();
        ctl.choose_k2(&fx.game("k2")).unwrap();
        let s = ctl.patch_status().unwrap();
        assert_eq!(s["notice"]["key"], "get:k2cp", "{s}");
        assert!(s.get("check_due").is_none() && s["patches"][1].get("latest").is_none());
        ctl.dismiss_patch_notice("get:k2cp").unwrap();
        assert!(fx.ctl().patch_status().unwrap()["notice"].is_null());
        // A memo written when Cotoroid still read the release pages keeps what
        // was turned off and ignores the rest.
        let memo = ctl.memo_path().unwrap();
        fs::write(
            memo,
            r#"{"checked": 9, "latest": {"tslrcm": "9.9.9"}, "dismissed": ["get:k2cp"]}"#,
        )
        .unwrap();
        let s = fx.ctl().patch_status().unwrap();
        assert!(s["notice"].is_null(), "{s}");
    }

    #[test]
    fn the_patches_step_follows_the_folders_and_the_first_build_clears_the_mark() {
        let fx = Fx::new();
        let mut ctl = fx.ctl();
        ctl.choose(&fx.game("k1")).unwrap();
        ctl.choose_k2(&fx.game("k2")).unwrap();
        let s = ctl.setup_patches().unwrap();
        let k2 = &s["games"][1];
        assert_eq!(k2["game"], "k2", "{s}");
        assert_eq!(k2["patches"][0]["state"], "missing");
        assert_eq!(k2["patches"][1]["state"], "waiting", "K2CP needs TSLRCM");
        assert_eq!(s["games"][0]["patches"][0]["state"], "missing");
        assert_eq!(s["missing"], 3);
        assert_eq!(s["blocked"], false);
        // The player runs TSLRCM's installer while the page shows.
        fx.install_tslrcm();
        let s = ctl.setup_patches().unwrap();
        assert_eq!(s["games"][1]["patches"][0]["state"], "installed");
        assert_eq!(s["games"][1]["patches"][0]["version"], "1.8.6");
        assert_eq!(s["games"][1]["patches"][1]["state"], "missing");
        assert_eq!(s["missing"], 2);
        assert_eq!(ctl.install_k2()["profile"], "k2-patched");
        // KotOR I stays the active game.
        assert_eq!(ctl.resolve_for(None).unwrap().game, GameId::K1);
        // Nothing built yet is marked, and the first-run build clears it, so
        // the title does not ask for the same build again.
        assert!(ctl.stored_k2().unwrap().rebuild);
        fx.write_cache(&ctl, "k2-patched");
        ctl.built("k2").unwrap();
        assert!(!ctl.stored_k2().unwrap().rebuild);
        ctl.switch_game("k2").unwrap();
        assert_eq!(fx.ctl().patch_status().unwrap()["rebuild"], false);
        assert!(ctl.built("k3").is_err());
    }

    #[test]
    fn game_data_that_was_never_built_or_was_deleted_is_asked_for() {
        let fx = Fx::new();
        let mut ctl = fx.ctl();
        ctl.choose(&fx.game("k1")).unwrap();
        // Chosen, and Cotoroid closed before the build ended.
        let mut ctl = fx.ctl();
        let s = ctl.patch_status().unwrap();
        assert_eq!((&s["rebuild"], &s["unbuilt"]), (&json!(true), &json!(true)));
        // The build ends: nothing is asked any more.
        fx.write_cache(&ctl, "k1-vanilla");
        ctl.rebuild_done().unwrap();
        let s = fx.ctl().patch_status().unwrap();
        assert_eq!(
            (&s["rebuild"], &s["unbuilt"]),
            (&json!(false), &json!(false))
        );
        // A rescan of the folder keeps a build that is still to be done.
        ctl.choose(&fx.game("k1")).unwrap();
        ctl.rescan().unwrap();
        assert!(ctl.stored().unwrap().rebuild);
        ctl.built("k1").unwrap();
        ctl.rescan().unwrap();
        assert!(!ctl.stored().unwrap().rebuild);
        // The cache folder is deleted, with nothing marked.
        let caches = ctl.active_config().unwrap().cache_root.join("k1-vanilla");
        fs::remove_dir_all(caches).unwrap();
        let s = fx.ctl().patch_status().unwrap();
        assert_eq!((&s["rebuild"], &s["unbuilt"]), (&json!(true), &json!(true)));
    }

    #[test]
    fn a_folder_that_fails_its_patch_check_blocks_the_step_and_is_not_recorded() {
        let fx = Fx::new();
        let mut ctl = fx.ctl();
        ctl.choose(&fx.game("k1")).unwrap();
        ctl.choose_k2(&fx.game("k2")).unwrap();
        fs::write(fx.game("k2").join("override/k.mdl"), b"k2cp").unwrap();
        let s = ctl.setup_patches().unwrap();
        assert_eq!(s["blocked"], true, "{s}");
        assert!(s["games"][1]["problem"].is_string());
        assert_eq!(ctl.install_k2()["profile"], "k2-vanilla");
    }

    // ---- K1CP from its download (ADR-0061 amendment 11) ----

    const K1CP_ZIP: &str = "K1_Community_Patch_v1.10.0.zip";

    fn zip_at(path: &Path, files: &[(&str, &str)]) -> PathBuf {
        use std::io::Write as _;
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        path.to_path_buf()
    }

    fn wait(ctl: &SetupCtl) -> Value {
        for _ in 0..2000 {
            let p = ctl.poll();
            if p["state"] != "running" {
                return p;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the job did not end");
    }

    /// A download with one loose-file step, the smallest K1CP stand-in.
    fn k1cp_zip(fx: &Fx) -> PathBuf {
        zip_at(
            &fx.dir.path().join("Downloads").join(K1CP_ZIP),
            &[
                (
                    "tslpatchdata/changes.ini",
                    "[Settings]\nLookupGameFolder=0\n[InstallList]\ninstall_folder0=Override\n[install_folder0]\nFile0=cp_test.txi\n",
                ),
                ("tslpatchdata/cp_test.txi", "x"),
            ],
        )
    }

    fn mark(fx: &Fx, dir: &str, file: &str, body: &[u8]) {
        fs::write(fx.game("k2").join(dir).join(file), body).unwrap();
    }

    #[test]
    fn k2cp_from_its_download_goes_over_tslrcm_and_leaves_kotor_i_the_active_game() {
        let fx = Fx::new();
        let zip = zip_at(
            &fx.dir.path().join("Downloads").join("K2CP_v1.6.3.zip"),
            &[
                (
                    "K2CP/tslpatchdata/changes.ini",
                    "[Settings]\nLookupGameFolder=0\n[InstallList]\ninstall_folder0=Override\n[install_folder0]\nFile0=cp_test.txi\n",
                ),
                ("K2CP/tslpatchdata/cp_test.txi", "x"),
            ],
        );
        let mut ctl = linux(&fx);
        ctl.choose_k2(&fx.game("k2")).unwrap();
        // Without TSLRCM it waits, and is refused when forced.
        let page = ctl.setup_patches_for(Some(GameId::K2)).unwrap();
        let k2cp = &page["games"][0]["patches"][1];
        assert_eq!(
            (&k2cp["state"], &k2cp["add"], &k2cp["by_download"]),
            (&json!("waiting"), &json!(false), &json!(true))
        );
        let tslrcm = &page["games"][0]["patches"][0];
        assert_eq!(
            (&tslrcm["add"], &tslrcm["by_download"]),
            (&json!(false), &json!(false))
        );
        let e = ctl
            .add_patch("k2cp", std::slice::from_ref(&zip))
            .unwrap_err();
        assert!(e.contains("install TSLRCM first"), "{e}");
        // The player's installer put TSLRCM in the folder.
        mark(&fx, "modules", "t.mod", b"tslrcm");
        let page = ctl.setup_patches_for(Some(GameId::K2)).unwrap();
        assert_eq!(page["games"][0]["patches"][1]["add"], true, "{page}");
        ctl.add_patch("k2cp", std::slice::from_ref(&zip)).unwrap();
        let p = wait(&ctl);
        assert_eq!(p["state"], "done", "{p}");
        assert_eq!(p["result"]["version"], "1.6.3");
        assert!(!fx.game("k2").join("override").join("cp_test.txi").exists());
        let page = ctl.setup_patches_for(Some(GameId::K2)).unwrap();
        let row = &page["games"][0]["patches"][1];
        assert_eq!(
            (&row["state"], &row["version"], &row["by_cotoroid"]),
            (&json!("installed"), &json!("1.6.3"), &json!(true))
        );
        assert_eq!(page["missing"], 0);
        // KotOR II's own install and content follow; KotOR I stays the active game.
        assert_eq!(ctl.install_k2()["profile"], "k2-modded");
        assert!(ctl.stored_k2().unwrap().rebuild);
        assert_eq!(ctl.install()["profile"], "k1-vanilla");
        assert_eq!(ctl.active_config().unwrap().game, GameId::K1);
        let cfg = ctl.resolve_for(Some("k2-modded")).unwrap();
        assert_eq!(cfg.install_root(ProfileId::K2Modded), fx.game("k2"));
        assert!(ctl.setup_patches().unwrap()["games"][0]["patches"][0]["by_cotoroid"] == false);
        // Switched to, KotOR II runs with it and asks for its build.
        ctl.switch_game("k2").unwrap();
        assert_eq!(
            ctl.active_config().unwrap().content_profile,
            ProfileId::K2Modded
        );
        let s = ctl.patch_status().unwrap();
        assert_eq!(s["rebuild"], true);
        assert!(s["notice"].is_null(), "{s}");
        // The same folder chosen again keeps it; a new start reads it back.
        ctl.choose_k2(&fx.game("k2")).unwrap();
        assert_eq!(ctl.install_k2()["profile"], "k2-modded");
        assert_eq!(fx.ctl().install_k2()["profile"], "k2-modded");
        // TSLRCM gone from the folder: K2CP cannot go over it any more.
        fs::remove_file(fx.game("k2").join("modules").join("t.mod")).unwrap();
        ctl.setup_patches_for(Some(GameId::K2)).unwrap();
        assert_eq!(ctl.install_k2()["profile"], "k2-vanilla");
    }

    #[test]
    fn a_patch_installer_under_wine_gets_the_folder_on_drive_z() {
        let deck = Path::new("/home/deck/.local/share/Steam/x y/steamassets");
        assert_eq!(
            installer_root(deck, true),
            r"Z:\home\deck\.local\share\Steam\x y\steamassets"
        );
        assert_eq!(
            installer_root(deck, false),
            "/home/deck/.local/share/Steam/x y/steamassets"
        );
        assert_eq!(
            installer_root(Path::new(r"C:\Games\KotOR"), true),
            r"C:\Games\KotOR"
        );
        let fx = Fx::new();
        let mut ctl = linux(&fx);
        assert_eq!(ctl.setup_patches().unwrap()["games"][0]["wine"], true);
        assert_eq!(ctl.patch_status().unwrap()["wine"], true);
        ctl.options.patch_archives = false;
        assert_eq!(ctl.setup_patches().unwrap()["games"][0]["wine"], false);
    }

    /// A controller that takes K1CP's download, with KotOR I chosen.
    fn linux(fx: &Fx) -> SetupCtl {
        let mut ctl = fx.ctl();
        ctl.options.patch_archives = true;
        ctl.choose(&fx.game("k1")).unwrap();
        ctl
    }

    #[test]
    fn k1cp_from_its_download_is_in_before_the_one_build() {
        let fx = Fx::new();
        let zip = k1cp_zip(&fx);
        // An empty but readable BIF: this test builds.
        let mut bif = b"BIFFV1  ".to_vec();
        for word in [0u32, 0, 20] {
            bif.extend_from_slice(&word.to_le_bytes());
        }
        fs::write(fx.game("k1").join("data").join("a.bif"), bif).unwrap();
        let folder_before = fs::read_dir(fx.game("k1").join("override"))
            .unwrap()
            .count();
        let mut ctl = linux(&fx);
        let page = ctl.setup_patches().unwrap();
        assert_eq!(page["games"][0]["patches"][0]["add"], true, "{page}");
        assert_eq!(page["missing"], 1);
        ctl.add_patch("k1cp", std::slice::from_ref(&zip)).unwrap();
        let p = wait(&ctl);
        assert_eq!(p["state"], "done", "{p}");
        assert_eq!(p["result"]["version"], "1.10.0");
        assert!(zip.is_file(), "the download stays where it was");
        assert_eq!(
            fs::read_dir(fx.game("k1").join("override"))
                .unwrap()
                .count(),
            folder_before,
            "the game folder is not written"
        );
        let page = ctl.setup_patches().unwrap();
        let row = &page["games"][0]["patches"][0];
        assert_eq!(
            (&row["state"], &row["version"], &row["by_cotoroid"]),
            (&json!("installed"), &json!("1.10.0"), &json!(true))
        );
        assert_eq!(page["missing"], 0);
        // The build that follows is for the patched content; until it ended,
        // the title asks for it.
        assert_eq!(ctl.install()["profile"], "k1-modded");
        assert_eq!(
            ctl.active_config().unwrap().content_profile,
            ProfileId::K1Modded
        );
        let s = ctl.patch_status().unwrap();
        assert_eq!((&s["rebuild"], &s["unbuilt"]), (&json!(true), &json!(true)));
        assert!(s["notice"].is_null(), "{s}");
        ctl.start_build().unwrap();
        let p = wait(&ctl);
        assert_eq!(p["state"], "done", "{p}");
        ctl.built("k1").unwrap();
        let s = ctl.patch_status().unwrap();
        assert_eq!(
            (&s["rebuild"], &s["unbuilt"]),
            (&json!(false), &json!(false))
        );
        assert!(!crate::session::has_base_cache(
            &ctl.active_config().unwrap().cache_root,
            ProfileId::K1Vanilla
        ));
        // Going back and choosing the same folder again keeps it.
        ctl.choose(&fx.game("k1")).unwrap();
        assert_eq!(ctl.setup_patches().unwrap()["missing"], 0);
    }

    #[test]
    fn a_k1cp_already_in_the_game_folder_is_found_and_no_download_is_asked_for() {
        let fx = Fx::new();
        let zip = k1cp_zip(&fx);
        fs::write(fx.game("k1").join("override").join("cp_mark.2da"), b"k1cp").unwrap();
        let mut ctl = fx.ctl();
        ctl.options.patch_archives = true;
        ctl.manifest.k1cp = vec![cotoroid_setup::identify::K1cpEntry {
            game: GameId::K1,
            version: "1.10.0".to_owned(),
            hotfix: None,
            files: make_identity_entry(&fx.game("k1"), &["override/cp_mark.2da"]),
        }];
        ctl.choose(&fx.game("k1")).unwrap();
        let page = ctl.setup_patches().unwrap();
        let row = &page["games"][0]["patches"][0];
        assert_eq!(
            (&row["state"], &row["add"]),
            (&json!("installed"), &json!(false))
        );
        assert_eq!(page["missing"], 0);
        assert_eq!(ctl.install()["profile"], "k1-patched");
        assert!(ctl.patch_status().unwrap()["notice"].is_null());
        let e = ctl.add_patch("k1cp", &[zip]).unwrap_err();
        assert!(e.contains("already in your game folder"), "{e}");
    }

    #[test]
    fn a_patch_the_player_added_on_the_mods_page_counts_as_installed() {
        let fx = Fx::new();
        fx.install_tslrcm();
        let mut ctl = fx.ctl();
        ctl.choose(&fx.game("k1")).unwrap();
        ctl.choose_k2(&fx.game("k2")).unwrap();
        assert_eq!(ctl.setup_patches().unwrap()["missing"], 2);
        let write_list = |ctl: &SetupCtl, game: GameId, name: &str, enabled: bool| {
            let file = ctl.layout().unwrap().mod_list_file_for(game);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(
                file,
                format!(
                    "version = 1\n\n[[mod]]\nname = \"{name}\"\nsha256 = \"\"\nsize = 1\nmtime = 1\nenabled = {enabled}\n"
                ),
            )
            .unwrap();
        };
        // In the list but turned off, it is not applied.
        write_list(&ctl, GameId::K1, K1CP_ZIP, false);
        assert_eq!(ctl.setup_patches().unwrap()["missing"], 2);
        assert_eq!(ctl.patch_status().unwrap()["notice"]["key"], "get:k1cp");
        // Turned on by the player: setup had no part in it, so the stored
        // install stays as it was, and neither page asks for the patch.
        write_list(&ctl, GameId::K1, K1CP_ZIP, true);
        write_list(&ctl, GameId::K2, "K2CP_v1.6.3.zip", true);
        let page = ctl.setup_patches().unwrap();
        assert_eq!(page["missing"], 0, "{page}");
        for (game, patch, version) in [(0, 0, "1.10.0"), (1, 1, "1.6.3")] {
            let row = &page["games"][game]["patches"][patch];
            assert_eq!(
                (&row["state"], &row["version"], &row["by_cotoroid"]),
                (&json!("installed"), &json!(version), &json!(true))
            );
        }
        assert_eq!(ctl.install()["profile"], "k1-vanilla");
        assert!(ctl.patch_status().unwrap()["notice"].is_null());
        ctl.switch_game("k2").unwrap();
        assert!(ctl.patch_status().unwrap()["notice"].is_null());
    }

    #[test]
    fn a_download_that_cannot_be_applied_leaves_everything_as_it_was() {
        let fx = Fx::new();
        let mut ctl = linux(&fx);
        let dl = fx.dir.path().join("Downloads");
        let other = zip_at(&dl.join("Other.zip"), &[("a.2da", "x")]);
        // The step names a file the archive does not hold.
        let broken = zip_at(
            &dl.join(K1CP_ZIP),
            &[(
                "tslpatchdata/changes.ini",
                "[Settings]\nLookupGameFolder=0\n[InstallList]\ninstall_folder0=Override\n[install_folder0]\nFile0=gone.txi\n",
            )],
        );
        for file in [other, broken, dl.join("K1CP_v1.zip")] {
            ctl.add_patch("k1cp", &[file]).unwrap();
            let p = wait(&ctl);
            assert_eq!(p["state"], "failed", "{p}");
            assert_eq!(ctl.install()["profile"], "k1-vanilla");
            let page = ctl.setup_patches().unwrap();
            assert_eq!(page["games"][0]["patches"][0]["state"], "missing");
        }
    }

    #[test]
    fn a_download_is_taken_only_for_its_own_patch_and_where_installers_do_not_run() {
        let fx = Fx::new();
        let zip = k1cp_zip(&fx);
        let mut ctl = linux(&fx);
        let notice = ctl.patch_status().unwrap()["notice"].clone();
        assert_eq!(notice["add"], true);
        assert!(
            notice["text"]
                .as_str()
                .unwrap()
                .contains("Add the download")
        );
        for patch in ["tslrcm", "k2cp", "other"] {
            assert!(ctl.add_patch(patch, std::slice::from_ref(&zip)).is_err());
        }
        ctl.options.patch_archives = false;
        assert!(ctl.add_patch("k1cp", &[zip]).is_err());
        assert_eq!(ctl.patch_status().unwrap()["notice"]["add"], false);
        let page = ctl.setup_patches().unwrap();
        assert_eq!(page["games"][0]["patches"][0]["add"], false);
    }
}
