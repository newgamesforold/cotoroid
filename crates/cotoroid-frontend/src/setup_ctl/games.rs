// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II in the setup controller (ADR-0064 decision 10, phase K2-1): the
//! first-run step that finds and stores a KotOR II install, the game switch
//! of the title screen, and the profile the command line's `--game` names.
//!
//! Everything here is behind the `[k2] enabled` switch, which the Game files
//! page of the Settings screen writes ([`SetupCtl::set_k2_enabled`]) and
//! `COTOROID_K2` overrides: with it off no call reports a KotOR II install, offers the switch or accepts
//! `--game=k2` (the refusal is `ConfigError::GameDisabled`, never a silent
//! fall back to KotOR I). An install with K2CP but not TSLRCM is refused with
//! `Identity::k2_patch_problem()` and never stored.

use cotoroid_resources::{
    CliOverrides, ResolvedConfig, ValueSource, ensure_game_enabled, home_from_env,
    k2_enabled as k2_flag, load_config_file, main_checkout, resolve_in,
};
use cotoroid_setup::check::{check_install_for, is_kotor_ii, resolve_picked_for};
use cotoroid_setup::discover::discover_game;
use cotoroid_setup::identify::{K2CP, PatchState, identify_game};
use cotoroid_setup::releases::PatchMemo;
use cotoroid_setup::stored::{set_content_profile, set_k2_enabled as write_k2_enabled};

use super::*;

/// The patch memo's key of the title's "KotOR II found" notice, once turned off.
const K2_FOUND_KEY: &str = "k2-found";

/// The `ProfileId` of a stored profile of `game`.
pub(super) fn profile_id(game: GameId, profile: Profile) -> ProfileId {
    match (game, profile) {
        (GameId::K1, Profile::Vanilla) => ProfileId::K1Vanilla,
        (GameId::K1, Profile::Patched) => ProfileId::K1Patched,
        (GameId::K1, Profile::Modded) => ProfileId::K1Modded,
        (GameId::K2, Profile::Patched) => ProfileId::K2Patched,
        (GameId::K2, Profile::Modded) => ProfileId::K2Modded,
        (GameId::K2, Profile::Vanilla) => ProfileId::K2Vanilla,
    }
}

/// The game a `--game=` value names (`k1` or `k2`, any case).
fn parse_game(text: &str) -> Result<GameId, String> {
    GameId::parse(text).ok_or_else(|| format!("unknown game `{text}` (expected `k1` or `k2`)"))
}

fn patches_text(id: &Identity) -> String {
    if id.patches.is_empty() {
        return "no patch information".to_owned();
    }
    let found: Vec<String> = id
        .patches
        .iter()
        .filter(|p| p.state.is_present())
        .map(|p| {
            let name = p.name.to_uppercase();
            match p.state.version() {
                Some(v) => format!("{name} {v}"),
                None => format!("{name}, unknown version"),
            }
        })
        .collect();
    if found.is_empty() {
        return "not patched".to_owned();
    }
    found.join(" and ")
}

impl SetupCtl {
    /// The configuration file the runtime reads for this setup: the setup's
    /// `paths.toml` under an explicit layout root, else the developer's
    /// `config/local.paths.toml` found upward from the project, else the
    /// installed one.
    pub(super) fn config_file(&self) -> Option<PathBuf> {
        if let Some(explicit) = &self.explicit_config {
            return Some(explicit.clone());
        }
        if self.options.layout_root.is_some() {
            return self.layout.as_ref().map(ShippedLayout::paths_file);
        }
        find_config_file(&self.options.project_dir).or_else(|| installed_config_file(&self.env))
    }

    /// The configuration resolved with `profile` (`None`: the configured one)
    /// over this controller's environment.
    pub(super) fn resolve_for(&self, profile: Option<&str>) -> Result<ResolvedConfig, String> {
        let file = match self.config_file() {
            Some(p) => load_config_file(&p).map_err(|e| e.to_string())?,
            None => None,
        };
        resolve_in(
            file.as_ref(),
            &self.env,
            home_from_env(&self.env).as_deref(),
            &CliOverrides {
                content_profile: profile.map(str::to_owned),
                ..CliOverrides::default()
            },
            main_checkout(&self.options.project_dir).as_deref(),
        )
        .map_err(|e| e.to_string())
    }

    /// Reads and writes the configuration file `path` (the one the caller's world
    /// reads, `--config=`) instead of searching; `None` goes back to searching.
    pub fn use_config_file(&mut self, path: Option<PathBuf>) {
        self.explicit_config = path;
    }

    /// Whether KotOR II is turned on (`[k2] enabled` in the configuration, or
    /// `COTOROID_K2`). Default off.
    #[must_use]
    pub fn k2_enabled(&self) -> bool {
        let file = self
            .config_file()
            .and_then(|p| load_config_file(&p).ok().flatten());
        k2_flag(file.as_ref(), &self.env).is_ok_and(|(on, _)| on)
    }

    /// Why the Settings screen cannot turn KotOR II on or off (`on`) now;
    /// `None` when it can.
    fn k2_fixed_why(&self, on: bool) -> Option<String> {
        let Some(path) = self.config_file().filter(|p| p.is_file()) else {
            return Some("Finish the first-run setup first.".to_owned());
        };
        let file = match load_config_file(&path) {
            Ok(file) => file,
            Err(e) => return Some(e.to_string()),
        };
        if !matches!(
            k2_flag(file.as_ref(), &self.env),
            Ok((_, ValueSource::File | ValueSource::Default))
        ) {
            return Some("Set by COTOROID_K2 in the environment.".to_owned());
        }
        // Off while its own profile is the configured one, nothing could be played.
        let current = file
            .as_ref()
            .and_then(|f| f.content_profile.as_deref())
            .and_then(ProfileId::parse)
            .map(ProfileId::game);
        if !on && current == Some(GameId::K2) {
            return Some(
                "KotOR II is the game in use. Switch to KotOR I on the main menu to turn it off."
                    .to_owned(),
            );
        }
        None
    }

    /// The KotOR II switch of the Game files page (ADR-0064 amendment 13):
    /// `{on, can_change, why, ready, problem, lost}`. `why` says why it cannot be
    /// changed (empty when it can); `ready` is true when KotOR II is on and
    /// its install can be played, else `problem` says what is missing (empty
    /// while it is off). `lost` is the stored folder when it is no longer a
    /// KotOR II install (empty otherwise).
    #[must_use]
    pub fn k2_setting(&self) -> Value {
        let on = self.k2_enabled();
        let why = self.k2_fixed_why(!on);
        let problem = if on {
            self.game_ready(GameId::K2).err().unwrap_or_default()
        } else {
            String::new()
        };
        json!({
            "on": on,
            "can_change": why.is_none(),
            "why": why.unwrap_or_default(),
            "ready": on && problem.is_empty(),
            "problem": problem,
            "lost": match self.stored_k2() {
                Some(s) if on && self.usable_k2().is_none() => s.root.to_string_lossy().into_owned(),
                _ => String::new(),
            },
        })
    }

    /// Turns KotOR II on or off: writes `[k2] enabled` in the configuration
    /// file, nothing else in it. Its install, saves and converted files stay
    /// where they are, so turning it on again brings it back as it was.
    ///
    /// # Errors
    ///
    /// It cannot be changed now ([`Self::k2_setting`]'s `why`), or the file
    /// cannot be written.
    pub fn set_k2_enabled(&self, on: bool) -> Result<Value, String> {
        if let Some(why) = self.k2_fixed_why(on) {
            return Err(why);
        }
        let file = self
            .config_file()
            .ok_or_else(|| "there is no configuration file to write".to_owned())?;
        write_k2_enabled(&file, on).map_err(|e| e.to_string())?;
        Ok(self.k2_setting())
    }

    /// The stored KotOR II install, while its folder still passes the check.
    fn usable_k2(&self) -> Option<StoredInstall> {
        self.stored_k2().filter(|s| check_k2(&s.root).is_ok())
    }

    pub(super) fn require_k2(&self) -> Result<(), String> {
        ensure_game_enabled(GameId::K2, self.k2_enabled()).map_err(|e| e.to_string())
    }

    // ---- first run: finding KotOR II ----

    /// [`SetupCtl::scan`] for KotOR II: `{candidates, suggested}`, each row as
    /// a KotOR I row plus `patched` (TSLRCM found), `patches`
    /// (words) and `patch_problem` (`null`, or why the install
    /// cannot be used). The suggested one is a patched install, else the first
    /// usable one.
    ///
    /// # Errors
    ///
    /// KotOR II is off.
    pub fn scan_k2(&mut self) -> Result<Value, String> {
        self.require_k2()?;
        self.candidates_k2 = discover_game(
            GameId::K2,
            self.registry.0.as_ref(),
            &self.env,
            &self.drives,
        );
        let rows: Vec<Value> = self
            .candidates_k2
            .iter()
            .map(|c| self.describe_k2(c))
            .collect();
        let usable = |r: &Value| r["check"]["ok"] == true && r["patch_problem"].is_null();
        let suggested = rows
            .iter()
            .position(|r| usable(r) && r["patched"] == true)
            .or_else(|| rows.iter().position(usable));
        Ok(json!({
            "candidates": rows,
            "suggested": suggested.map_or(-1, |i| i64::try_from(i).unwrap_or(-1)),
        }))
    }

    fn describe_k2(&self, c: &Candidate) -> Value {
        let (check, id) = match check_install_for(GameId::K2, &c.path) {
            Ok(ch) => (
                check_value(&ch),
                Some(identify_game(GameId::K2, &c.path, &self.manifest)),
            ),
            Err(e) => (json!({ "ok": false, "error": e.to_string() }), None),
        };
        json!({
            "path": c.path.to_string_lossy(),
            "found_by": found_by_value(&c.found_by),
            "found_by_text": found_by_text(&c.found_by),
            "check": check,
            "identity": id.as_ref().map_or(Value::Null, identity_value),
            "patched": id.as_ref().is_some_and(Identity::is_k2_patched),
            "patches": id.as_ref().map(patches_text),
            "patch_problem": id.as_ref().and_then(Identity::k2_patch_problem),
        })
    }

    /// [`SetupCtl::pick_folder`] for KotOR II.
    ///
    /// # Errors
    ///
    /// KotOR II is off, or nothing there looks like KotOR II.
    pub fn pick_folder_k2(&mut self, picked: &Path) -> Result<Value, String> {
        self.require_k2()?;
        let candidate = picked_candidate_k2(picked)?;
        let row = self.describe_k2(&candidate);
        let key = normalize_path(&candidate.path);
        self.candidates_k2
            .retain(|c| normalize_path(&c.path) != key);
        self.candidates_k2.push(candidate);
        Ok(row)
    }

    /// Chooses the KotOR II install at `path` and stores it (`install.k2.toml`
    /// and the `[k2]` table of `paths.toml`; KotOR I's keys stay).
    ///
    /// # Errors
    ///
    /// KotOR II is off, the folder is not a usable KotOR II install, or it is
    /// partly patched (the message is `k2_patch_problem()`'s; nothing is
    /// stored), there is no identity manifest, or the files cannot be written.
    pub fn choose_k2(&mut self, path: &Path) -> Result<Value, String> {
        self.require_k2()?;
        let key = normalize_path(path);
        let candidate = match self
            .candidates_k2
            .iter()
            .find(|c| normalize_path(&c.path) == key)
        {
            Some(c) => c.clone(),
            None => picked_candidate_k2(path)?,
        };
        check_k2(&candidate.path)?;
        self.require_manifest()?;
        let id = identify_game(GameId::K2, &candidate.path, &self.manifest);
        if let Some(problem) = id.k2_patch_problem() {
            return Err(problem);
        }
        let layout = self.layout()?.clone();
        let mut next =
            StoredInstall::from_candidate_for(GameId::K2, &candidate, &self.manifest, false);
        // Nothing is converted for it yet: until a build clears the mark
        // (`built`, `rebuild_done`), the title asks for one before KotOR II
        // is played (ADR-0064 amendment 12).
        next.rebuild = true;
        // The same folder chosen again keeps the K2CP Cotoroid applied over it.
        if id.is_k2_patched()
            && !id.patch(K2CP).is_some_and(PatchState::is_present)
            && self.stored_k2().is_some_and(|s| {
                s.profile == Profile::Modded
                    && normalize_path(&s.root) == normalize_path(&next.root)
            })
        {
            next.profile = Profile::Modded;
        }
        write_all(&layout, &next).map_err(|e| e.to_string())?;
        *lock(&self.stored_k2) = Some(next);
        Ok(self.install_k2())
    }

    /// The stored KotOR II install (`{chosen: false}` before a choice, with
    /// KotOR II off, or when its folder is gone).
    #[must_use]
    pub fn install_k2(&self) -> Value {
        let Some(s) = self.usable_k2().filter(|_| self.k2_enabled()) else {
            return json!({ "chosen": false });
        };
        json!({
            "chosen": true,
            "root": s.root.to_string_lossy(),
            "found_by_text": found_by_text(&s.found_by),
            "edition": s.edition,
            "language": s.language_id.map(language_name),
            "profile": s.profile.as_str_for(GameId::K2),
        })
    }

    /// Starts the cache build for the stored KotOR II install on a worker
    /// thread, as [`SetupCtl::start_build`] does for KotOR I.
    ///
    /// # Errors
    ///
    /// KotOR II is off, no KotOR II install is stored, or a job is running.
    pub fn start_build_k2(&self) -> Result<(), String> {
        self.require_k2()?;
        let stored = self
            .stored_k2()
            .ok_or_else(|| "no KotOR II install has been chosen yet".to_owned())?;
        let paths = self.layout()?.paths_file();
        let search_from = self.options.project_dir.clone();
        let progress = Arc::clone(&self.progress);
        self.spawn("build", move |ctx| {
            ctx.step("Preparing the KotOR II build");
            match build_profile(GameId::K2, &paths, &search_from, stored.profile, &progress) {
                Ok((note, encoder)) => ctx.finish_done(json!({ "note": note, "encoder": encoder })),
                Err(AssetError::Cancelled) => {
                    ctx.finish_cancelled("Cancelled. Building again continues where this stopped.");
                }
                Err(e) => ctx.finish_failed(format!("The build failed: {e}")),
            }
        })
    }

    // ---- adding KotOR II after the first run (ADR-0064 amendment 12) ----

    /// [`SetupCtl::space`] for the stored KotOR II install.
    ///
    /// # Errors
    ///
    /// KotOR II is off or not chosen, or its folder fails its check.
    pub fn space_k2(&self) -> Result<Value, String> {
        self.require_k2()?;
        let s = self
            .stored_k2()
            .ok_or_else(|| "no KotOR II install has been chosen yet".to_owned())?;
        let layout = self.layout()?;
        let check = check_k2(&s.root)?;
        let estimate = estimate_cache_bytes(&check);
        let free = free_space(&layout.cache_root);
        Ok(json!({
            "cache_root": layout.cache_root.to_string_lossy(),
            "free_bytes": free,
            "estimate_bytes": estimate,
            "enough": free.is_none_or(|f| f >= estimate),
            "known": free.is_some(),
        }))
    }

    /// Whether KotOR II can be added now: it is on, the configuration in use
    /// is setup's own (a developer's file is never written), KotOR I is set
    /// up and no KotOR II install is stored, or the stored one's folder is
    /// gone. `Err` says why not.
    fn k2_addable_why(&self) -> Result<(), String> {
        self.require_k2()?;
        let own = self.layout.as_ref().map(ShippedLayout::paths_file);
        let used = self.config_file();
        match (own, used) {
            (Some(own), Some(used)) if normalize_path(&own) == normalize_path(&used) => {}
            _ => return Err("the configuration in use is not setup's own".to_owned()),
        }
        self.require_stored()?;
        if self.usable_k2().is_some() {
            return Err("KotOR II is already set up".to_owned());
        }
        Ok(())
    }

    /// Whether the Game files page offers "Add KotOR II" (see
    /// [`Self::k2_addable_why`]).
    #[must_use]
    pub fn k2_addable(&self) -> bool {
        self.k2_addable_why().is_ok()
    }

    /// The title's notice of a KotOR II install that is not set up:
    /// `{offer, path, reason}`. `offer` is true when KotOR II can be added
    /// ([`Self::k2_addable`]), the notice was not turned off, and discovery
    /// finds a folder that passes the KotOR II check; `path` is the first
    /// such folder. Only the check runs, not the identification, so the
    /// title opens no slower than discovery. `reason` is empty while KotOR II
    /// is off, so a standard install logs nothing about it.
    pub fn k2_found(&mut self) -> Value {
        let off = |reason: String| json!({ "offer": false, "path": Value::Null, "reason": reason });
        if !self.k2_enabled() {
            return off(String::new());
        }
        if let Err(e) = self.k2_addable_why() {
            return off(e);
        }
        match self.memo_path() {
            Ok(p) if PatchMemo::load(&p).dismissed.contains(K2_FOUND_KEY) => {
                return off("the notice was turned off".to_owned());
            }
            Ok(_) => {}
            Err(e) => return off(e),
        }
        self.candidates_k2 = discover_game(
            GameId::K2,
            self.registry.0.as_ref(),
            &self.env,
            &self.drives,
        );
        match self
            .candidates_k2
            .iter()
            .find(|c| check_k2(&c.path).is_ok())
        {
            Some(c) => json!({ "offer": true, "path": c.path.to_string_lossy(), "reason": "" }),
            None => off("no KotOR II install was found".to_owned()),
        }
    }

    /// Turns the title's "KotOR II found" notice off for good.
    ///
    /// # Errors
    ///
    /// It cannot be written.
    pub fn dismiss_k2_found(&self) -> Result<Value, String> {
        self.edit_memo(|m| {
            m.dismissed.insert(K2_FOUND_KEY.to_owned());
        })?;
        Ok(json!({}))
    }

    // ---- the game switch and --game ----

    /// The profile `game` runs with: the configured one when it is `game`'s,
    /// else the stored install's profile, else the game's default
    /// (`ProfileId::default_of`: `k1-patched`, `k2-patched`). This is what
    /// `--game=` and the title's game switch use.
    ///
    /// # Errors
    ///
    /// `game` is KotOR II and it is off (`ConfigError::GameDisabled`'s text).
    pub fn profile_for_game(&self, game: GameId) -> Result<ProfileId, String> {
        ensure_game_enabled(game, self.k2_enabled()).map_err(|e| e.to_string())?;
        let file = self
            .config_file()
            .and_then(|p| load_config_file(&p).ok().flatten());
        if let Some(p) = file
            .as_ref()
            .and_then(|f| f.content_profile.as_deref())
            .and_then(ProfileId::parse)
            .filter(|p| p.game() == game)
        {
            return Ok(p);
        }
        if let Some(s) = self
            .layout
            .as_ref()
            .and_then(|l| read_install_for(l, game).ok().flatten())
            && let Some(p) = ProfileId::parse(s.profile.as_str_for(game))
        {
            return Ok(p);
        }
        Ok(ProfileId::default_of(game))
    }

    /// [`SetupCtl::profile_for_game`] for a `--game=` value, as the profile
    /// text.
    ///
    /// # Errors
    ///
    /// An unknown game name, or KotOR II while it is off.
    pub fn profile_for_game_name(&self, name: &str) -> Result<String, String> {
        let game = parse_game(name)?;
        Ok(self.profile_for_game(game)?.as_str().to_owned())
    }

    /// Whether `game` has an install the switch can go to: its profile's root
    /// passes the check.
    fn game_ready(&self, game: GameId) -> Result<ProfileId, String> {
        let profile = self.profile_for_game(game)?;
        let cfg = self.resolve_for(Some(profile.as_str()))?;
        check_install_for(game, cfg.install_root(profile)).map_err(|e| {
            format!(
                "{} has no usable install configured: {e}",
                game.traits().executable
            )
        })?;
        Ok(profile)
    }

    /// What the title's "Switch game" entry needs:
    /// `{available, k2_enabled, current, current_title, other, other_title,
    /// profile, reason}`. `available` is true only with KotOR II on and both
    /// games installed; `reason` says why not (empty when available or when
    /// KotOR II is off, which shows nothing at all).
    #[must_use]
    pub fn game_switch(&self) -> Value {
        if !self.k2_enabled() {
            return json!({ "available": false, "k2_enabled": false, "reason": "" });
        }
        let current = match self.resolve_for(None) {
            Ok(cfg) => cfg.game,
            Err(e) => {
                return json!({ "available": false, "k2_enabled": true, "reason": e });
            }
        };
        let other = match current {
            GameId::K1 => GameId::K2,
            GameId::K2 => GameId::K1,
        };
        let (available, profile, reason) = match self.game_ready(other) {
            Ok(p) => (true, p.as_str().to_owned(), String::new()),
            Err(e) => (false, String::new(), e),
        };
        json!({
            "available": available,
            "k2_enabled": true,
            "current": current.as_str(),
            "current_title": current.title(),
            "other": other.as_str(),
            "other_title": other.title(),
            "profile": profile,
            "reason": reason,
        })
    }

    /// Switches to `game`: writes its profile as `content_profile` in the
    /// configuration file (nothing else in it changes). The caller reloads
    /// the title.
    ///
    /// # Errors
    ///
    /// An unknown game, KotOR II while it is off, a game with no usable
    /// install, or no configuration file to write.
    pub fn switch_game(&self, name: &str) -> Result<Value, String> {
        let game = parse_game(name)?;
        let profile = self.game_ready(game)?;
        let file = self
            .config_file()
            .ok_or_else(|| "there is no configuration file to write the game into".to_owned())?;
        set_content_profile(&file, profile).map_err(|e| e.to_string())?;
        Ok(json!({ "game": game.as_str(), "profile": profile.as_str() }))
    }
}

fn picked_candidate_k2(picked: &Path) -> Result<Candidate, String> {
    let root = resolve_picked_for(GameId::K2, picked).ok_or_else(|| {
        format!(
            "{} does not look like a KotOR II folder (no swkotor2.exe or chitin.key at or above it)",
            picked.display()
        )
    })?;
    check_k2(&root)?;
    Ok(Candidate {
        path: root,
        found_by: FoundBy::Picked,
    })
}

/// The check of a KotOR II folder: the shared files, and what tells it from
/// KotOR I, whose folder is refused when picked here ([`is_kotor_ii`]:
/// `swkotor2.exe`, or the layout of the native Linux build, which has none).
fn check_k2(root: &Path) -> Result<InstallCheck, String> {
    let check = check_install_for(GameId::K2, root).map_err(|e| e.to_string())?;
    if !is_kotor_ii(root) {
        return Err(format!(
            "{} has no swkotor2.exe and is not laid out as KotOR II, so it is not a KotOR II install (is it KotOR I's folder?)",
            root.display()
        ));
    }
    Ok(check)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup_ctl::SetupOptions;
    use crate::setup_ctl::tests::make_install;
    use cotoroid_setup::identify::{K2CP, PatchEntry, TSLRCM, make_identity_entry};
    use cotoroid_setup::registry::FakeRegistry;

    struct Fx {
        dir: tempfile::TempDir,
    }

    impl Fx {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
            }
        }

        fn k1(&self) -> PathBuf {
            let p = self.dir.path().join("games").join("k1");
            make_install(&p);
            p
        }

        fn k2(&self) -> PathBuf {
            let p = self.dir.path().join("games").join("k2");
            make_install(&p);
            fs::remove_file(p.join("swkotor.exe")).unwrap();
            fs::write(p.join("swkotor2.exe"), b"exe").unwrap();
            p
        }

        fn root(&self) -> PathBuf {
            self.dir.path().join("root")
        }

        fn paths_file(&self) -> PathBuf {
            ShippedLayout::under(&self.root()).paths_file()
        }

        fn k2_file(&self) -> PathBuf {
            ShippedLayout::under(&self.root()).install_file_for(GameId::K2)
        }

        /// The folder discovery searches as `ProgramFiles` ([`Self::ctl_searching`]).
        fn program_files(&self) -> PathBuf {
            self.dir.path().join("pf")
        }

        /// A KotOR II install where discovery finds it (a common folder).
        fn k2_to_discover(&self) -> PathBuf {
            let p = self.program_files().join("LucasArts").join("SWKotOR2");
            make_install(&p);
            fs::remove_file(p.join("swkotor.exe")).unwrap();
            fs::write(p.join("swkotor2.exe"), b"exe").unwrap();
            p
        }

        fn ctl(&self, k2: bool) -> SetupCtl {
            self.ctl_with(k2, BTreeMap::new())
        }

        /// KotOR II on, and discovery searching [`Self::program_files`].
        fn ctl_searching(&self) -> SetupCtl {
            let mut env = BTreeMap::new();
            env.insert(
                "ProgramFiles".to_owned(),
                self.program_files().to_string_lossy().into_owned(),
            );
            self.ctl_with(true, env)
        }

        fn ctl_with(&self, k2: bool, mut env: BTreeMap<String, String>) -> SetupCtl {
            if k2 {
                env.insert("COTOROID_K2".to_owned(), "1".to_owned());
            }
            SetupCtl::with_environment(
                SetupOptions {
                    layout_root: Some(self.root()),
                    force_first_run: false,
                    project_dir: self.dir.path().join("project"),
                    identities: None,
                    patch_archives: false,
                },
                Box::new(FakeRegistry::new()),
                env,
                Vec::new(),
            )
        }

        fn profile_in_paths_file(&self) -> Option<String> {
            let text = fs::read_to_string(self.paths_file()).ok()?;
            cotoroid_resources::LocalPaths::parse(&text)
                .ok()?
                .content_profile
        }
    }

    #[test]
    fn kotor_ii_is_invisible_and_refused_while_it_is_off() {
        let fx = Fx::new();
        let k2 = fx.k2();
        let mut ctl = fx.ctl(false);
        assert!(!ctl.k2_enabled());
        for refused in [
            ctl.scan_k2().unwrap_err(),
            ctl.pick_folder_k2(&k2).unwrap_err(),
            ctl.choose_k2(&k2).unwrap_err(),
            ctl.profile_for_game_name("k2").unwrap_err(),
            ctl.switch_game("k2").unwrap_err(),
        ] {
            assert!(refused.contains("KotOR II is not enabled"), "{refused}");
        }
        assert_eq!(ctl.install_k2()["chosen"], false);
        let switch = ctl.game_switch();
        assert_eq!(switch["available"], false);
        assert_eq!(switch["k2_enabled"], false);
        assert!(!fx.k2_file().exists());
        // KotOR I is never refused, and an unknown name is.
        assert_eq!(ctl.profile_for_game_name("k1").unwrap(), "k1-patched");
        assert!(
            ctl.profile_for_game_name("k3")
                .unwrap_err()
                .contains("unknown game")
        );
    }

    #[test]
    fn the_settings_switch_turns_kotor_ii_on_and_off_and_keeps_its_install() {
        let fx = Fx::new();
        let (k1, k2) = (fx.k1(), fx.k2());
        let mut ctl = fx.ctl(false);
        // Before KotOR I is set up there is no file to write.
        assert_eq!(ctl.k2_setting()["can_change"], false);
        assert!(ctl.set_k2_enabled(true).is_err());
        ctl.choose(&k1).unwrap();
        let s = ctl.k2_setting();
        assert_eq!((&s["on"], &s["can_change"]), (&json!(false), &json!(true)));
        assert_eq!(s["problem"], "", "nothing is wrong with a game that is off");
        // On: KotOR II can be added at once, and is until then not ready.
        let s = ctl.set_k2_enabled(true).unwrap();
        assert_eq!((&s["on"], &s["ready"]), (&json!(true), &json!(false)));
        assert_ne!(s["problem"], "");
        assert!(ctl.k2_addable());
        ctl.choose_k2(&k2).unwrap();
        assert_eq!(ctl.k2_setting()["ready"], true);
        assert_eq!(ctl.game_switch()["available"], true);
        // A later KotOR I write keeps it on, and so does a new start.
        ctl.choose(&k1).unwrap();
        assert!(fx.ctl(false).k2_enabled());
        // Off: gone from sight; on again: back without being added again.
        ctl.set_k2_enabled(false).unwrap();
        assert_eq!(ctl.game_switch()["available"], false);
        assert_eq!(ctl.install_k2()["chosen"], false);
        assert!(!ctl.k2_addable());
        assert!(fx.k2_file().is_file());
        ctl.set_k2_enabled(true).unwrap();
        assert_eq!(ctl.game_switch()["available"], true);
        assert_eq!(fx.profile_in_paths_file().as_deref(), Some("k1-vanilla"));
    }

    #[test]
    fn a_kotor_ii_whose_folder_is_gone_can_be_added_again() {
        let fx = Fx::new();
        let (k1, k2) = (fx.k1(), fx.k2());
        let mut ctl = fx.ctl(false);
        ctl.choose(&k1).unwrap();
        ctl.set_k2_enabled(true).unwrap();
        ctl.choose_k2(&k2).unwrap();
        assert_eq!(ctl.k2_setting()["lost"], "");
        assert!(!ctl.k2_addable());
        // Moved in the file system: not set up any more, and the page says where it was.
        let moved = fx.dir.path().join("moved-k2");
        fs::rename(&k2, &moved).unwrap();
        let mut ctl = fx.ctl(false);
        let s = ctl.k2_setting();
        assert_eq!(s["ready"], false);
        assert_eq!(s["lost"], k2.to_string_lossy().as_ref());
        assert_eq!(ctl.install_k2()["chosen"], false);
        assert!(ctl.k2_addable());
        ctl.choose_k2(&moved).unwrap();
        let s = ctl.k2_setting();
        assert_eq!((&s["ready"], &s["lost"]), (&json!(true), &json!("")));
        assert!(!ctl.k2_addable());
        assert_eq!(fx.profile_in_paths_file().as_deref(), Some("k1-vanilla"));
    }

    #[test]
    fn kotor_ii_is_not_turned_off_while_it_is_the_game_in_use() {
        let fx = Fx::new();
        let (k1, k2) = (fx.k1(), fx.k2());
        let mut ctl = fx.ctl(false);
        ctl.choose(&k1).unwrap();
        ctl.set_k2_enabled(true).unwrap();
        ctl.choose_k2(&k2).unwrap();
        ctl.switch_game("k2").unwrap();
        let s = ctl.k2_setting();
        assert_eq!((&s["on"], &s["can_change"]), (&json!(true), &json!(false)));
        assert!(
            ctl.set_k2_enabled(false)
                .unwrap_err()
                .contains("Switch to KotOR I")
        );
        assert!(ctl.k2_enabled());
        // A file left with KotOR II's profile and the switch off can be put right.
        let text = fs::read_to_string(fx.paths_file()).unwrap();
        fs::write(
            fx.paths_file(),
            text.replace("enabled = true", "enabled = false"),
        )
        .unwrap();
        assert!(!ctl.k2_enabled());
        assert_eq!(ctl.k2_setting()["can_change"], true);
        ctl.set_k2_enabled(true).unwrap();
        assert_eq!(ctl.k2_setting()["ready"], true);
        ctl.switch_game("k1").unwrap();
        assert_eq!(ctl.k2_setting()["can_change"], true);
    }

    #[test]
    fn the_environment_decides_over_the_settings_switch() {
        let fx = Fx::new();
        let k1 = fx.k1();
        let mut ctl = fx.ctl(true);
        ctl.choose(&k1).unwrap();
        let s = ctl.k2_setting();
        assert_eq!((&s["on"], &s["can_change"]), (&json!(true), &json!(false)));
        assert!(s["why"].as_str().unwrap().contains("COTOROID_K2"));
        let before = fs::read_to_string(fx.paths_file()).unwrap();
        assert!(ctl.set_k2_enabled(false).is_err());
        assert_eq!(fs::read_to_string(fx.paths_file()).unwrap(), before);
    }

    #[test]
    fn a_kotor_ii_install_is_stored_beside_kotor_one_and_leaves_it_alone() {
        let fx = Fx::new();
        let (k1, k2) = (fx.k1(), fx.k2());
        let mut ctl = fx.ctl(true);
        ctl.choose(&k1).unwrap();
        assert_eq!(fx.profile_in_paths_file().as_deref(), Some("k1-vanilla"));
        let row = ctl.pick_folder_k2(&k2.join("modules")).unwrap();
        assert_eq!(row["check"]["ok"], true);
        assert!(row["patch_problem"].is_null());
        let stored = ctl.choose_k2(&k2).unwrap();
        assert_eq!(stored["chosen"], true);
        assert_eq!(stored["profile"], "k2-vanilla");
        assert!(fx.k2_file().is_file());
        // KotOR I's profile is still the active one; the stored install of each game stays.
        assert_eq!(fx.profile_in_paths_file().as_deref(), Some("k1-vanilla"));
        assert_eq!(ctl.install()["chosen"], true);
        // A new controller reads both back.
        assert_eq!(fx.ctl(true).install_k2()["chosen"], true);
        // Without the switch the stored install is not reported.
        assert_eq!(fx.ctl(false).install_k2()["chosen"], false);
    }

    #[test]
    fn a_kotor_i_folder_is_not_taken_for_kotor_ii() {
        let fx = Fx::new();
        let k1 = fx.k1();
        let mut ctl = fx.ctl(true);
        let e = ctl.pick_folder_k2(&k1).unwrap_err();
        assert!(e.contains("swkotor2.exe"), "{e}");
        let e = ctl.choose_k2(&k1).unwrap_err();
        assert!(e.contains("swkotor2.exe"), "{e}");
        assert_eq!(ctl.install_k2()["chosen"], false);
    }

    #[test]
    fn steams_native_linux_kotor_ii_is_taken_without_its_windows_program() {
        let fx = Fx::new();
        let k1 = fx.k1();
        let game = fx.dir.path().join("Knights of the Old Republic II");
        let assets = game.join("steamassets");
        fs::create_dir_all(&game).unwrap();
        fs::rename(fx.k2(), &assets).unwrap();
        fs::remove_file(assets.join("swkotor2.exe")).unwrap();
        let mut ctl = fx.ctl(false);
        ctl.choose(&k1).unwrap();
        ctl.set_k2_enabled(true).unwrap();
        // The folder Steam names is picked; the game's files are one down.
        let row = ctl.pick_folder_k2(&game).unwrap();
        assert_eq!(row["path"], assets.to_string_lossy().as_ref());
        assert_eq!(row["check"]["ok"], true);
        ctl.choose_k2(&game).unwrap();
        assert_eq!(ctl.install_k2()["root"], assets.to_string_lossy().as_ref());
        assert_eq!(ctl.k2_setting()["ready"], true);
        assert_eq!(ctl.game_switch()["available"], true);
    }

    #[test]
    fn k2cp_without_tslrcm_is_refused_and_tslrcm_is_enough() {
        let fx = Fx::new();
        let k2 = fx.k2();
        let scratch = tempfile::tempdir().unwrap();
        fs::create_dir_all(scratch.path().join("modules")).unwrap();
        fs::create_dir_all(scratch.path().join("override")).unwrap();
        fs::write(scratch.path().join("modules").join("a.mod"), b"tslrcm").unwrap();
        fs::write(scratch.path().join("override").join("m1.mdl"), b"k2cp").unwrap();
        let entry = |name: &str, version: &str, file: &str| PatchEntry {
            game: GameId::K2,
            name: name.to_owned(),
            version: version.to_owned(),
            files: make_identity_entry(scratch.path(), &[file]),
        };
        let mut ctl = fx.ctl(true);
        ctl.manifest.patches = vec![
            entry(TSLRCM, "1.8.6", "modules/a.mod"),
            entry(K2CP, "1.6.3", "override/m1.mdl"),
        ];
        // K2CP alone.
        fs::create_dir_all(k2.join("override")).unwrap();
        fs::write(k2.join("override").join("m1.mdl"), b"k2cp").unwrap();
        let row = ctl.pick_folder_k2(&k2).unwrap();
        assert_eq!(row["patched"], false);
        assert!(
            row["patch_problem"]
                .as_str()
                .is_some_and(|p| p.contains("not TSLRCM")),
            "{row}"
        );
        let e = ctl.choose_k2(&k2).unwrap_err();
        assert!(e.contains("not TSLRCM"), "{e}");
        assert_eq!(ctl.install_k2()["chosen"], false);
        assert!(!fx.k2_file().exists());
        // Both, then TSLRCM alone: stored as k2-patched.
        fs::create_dir_all(k2.join("modules")).unwrap();
        fs::write(k2.join("modules").join("a.mod"), b"tslrcm").unwrap();
        let stored = ctl.choose_k2(&k2).unwrap();
        assert_eq!(stored["profile"], "k2-patched");
        fs::remove_file(k2.join("override").join("m1.mdl")).unwrap();
        let row = ctl.pick_folder_k2(&k2).unwrap();
        assert_eq!(row["patches"], "TSLRCM 1.8.6");
        assert_eq!(ctl.choose_k2(&k2).unwrap()["profile"], "k2-patched");
    }

    #[test]
    fn kotor_ii_can_be_added_after_kotor_i_is_set_up_and_its_notice_turned_off() {
        let fx = Fx::new();
        let k1 = fx.k1();
        // Off, or KotOR I not set up yet: nothing to add.
        assert!(!fx.ctl(false).k2_addable());
        assert_eq!(fx.ctl(false).k2_found()["offer"], false);
        assert_eq!(fx.ctl(false).k2_found()["reason"], "");
        let mut ctl = fx.ctl_searching();
        assert!(!ctl.k2_addable());
        ctl.choose(&k1).unwrap();
        assert!(ctl.k2_addable());
        // Nothing installed where discovery looks: no notice.
        let found = ctl.k2_found();
        assert_eq!(found["offer"], false, "{found}");
        assert_eq!(found["reason"], "no KotOR II install was found");
        // Installed later: the next title open finds it.
        let k2 = fx.k2_to_discover();
        let mut ctl = fx.ctl_searching();
        let found = ctl.k2_found();
        assert_eq!(found["offer"], true, "{found}");
        assert_eq!(
            normalize_path(Path::new(found["path"].as_str().unwrap())),
            normalize_path(&k2)
        );
        // Turned off, it stays off for a new controller too; adding stays possible.
        ctl.dismiss_k2_found().unwrap();
        let mut ctl = fx.ctl_searching();
        let found = ctl.k2_found();
        assert_eq!(found["offer"], false);
        assert_eq!(found["reason"], "the notice was turned off");
        assert!(ctl.k2_addable());
        // Once stored, nothing is offered; it waits for its build.
        ctl.choose_k2(&k2).unwrap();
        assert!(!ctl.k2_addable());
        assert!(ctl.stored_k2().unwrap().rebuild);
        ctl.built("k2").unwrap();
        assert!(!ctl.stored_k2().unwrap().rebuild);
        assert!(!fx.ctl(true).stored_k2().unwrap().rebuild);
        assert_eq!(fx.ctl_searching().k2_found()["offer"], false);
    }

    #[test]
    fn a_developer_configuration_is_never_offered_kotor_ii_to_add() {
        let fx = Fx::new();
        let k1 = fx.k1();
        fx.k2_to_discover();
        let mut ctl = fx.ctl_searching();
        ctl.choose(&k1).unwrap();
        let other = fx.dir.path().join("dev.paths.toml");
        fs::copy(fx.paths_file(), &other).unwrap();
        ctl.use_config_file(Some(other));
        assert!(!ctl.k2_addable());
        let found = ctl.k2_found();
        assert_eq!(found["offer"], false);
        assert_eq!(
            found["reason"],
            "the configuration in use is not setup's own"
        );
    }

    #[test]
    fn kotor_ii_added_later_shows_only_its_patches_and_keeps_kotor_i_s_profile() {
        let fx = Fx::new();
        let (k1, k2) = (fx.k1(), fx.k2());
        let scratch = tempfile::tempdir().unwrap();
        fs::create_dir_all(scratch.path().join("modules")).unwrap();
        fs::write(scratch.path().join("modules").join("a.mod"), b"tslrcm").unwrap();
        let mut ctl = fx.ctl(true);
        ctl.manifest.patches = vec![PatchEntry {
            game: GameId::K2,
            name: TSLRCM.to_owned(),
            version: "1.8.6".to_owned(),
            files: make_identity_entry(scratch.path(), &["modules/a.mod"]),
        }];
        ctl.choose(&k1).unwrap();
        // The player plays KotOR I with mods.
        set_content_profile(&fx.paths_file(), ProfileId::K1Modded).unwrap();
        assert!(ctl.setup_patches_for(Some(GameId::K2)).is_err());
        assert!(ctl.space_k2().is_err());
        assert_eq!(ctl.choose_k2(&k2).unwrap()["profile"], "k2-vanilla");
        let space = ctl.space_k2().unwrap();
        assert!(space["estimate_bytes"].as_u64().is_some(), "{space}");
        // TSLRCM installed while the page shows: the stored KotOR II follows it.
        fs::write(k2.join("modules").join("a.mod"), b"tslrcm").unwrap();
        let model = ctl.setup_patches_for(Some(GameId::K2)).unwrap();
        let games = model["games"].as_array().unwrap();
        assert_eq!(games.len(), 1, "{model}");
        assert_eq!(games[0]["game"], "k2");
        assert_eq!(ctl.install_k2()["profile"], "k2-patched");
        // KotOR I is still the active game, with the profile the player chose.
        assert_eq!(fx.profile_in_paths_file().as_deref(), Some("k1-modded"));
        // Both games, as the first run asks.
        let both = ctl.setup_patches().unwrap();
        assert_eq!(both["games"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn the_switch_goes_to_the_other_game_and_back_changing_only_content_profile() {
        let fx = Fx::new();
        let (k1, k2) = (fx.k1(), fx.k2());
        let mut ctl = fx.ctl(true);
        // One game installed: no switch.
        ctl.choose(&k1).unwrap();
        let s = ctl.game_switch();
        assert_eq!(s["available"], false, "{s}");
        assert_eq!(s["current"], "k1");
        ctl.choose_k2(&k2).unwrap();
        let s = ctl.game_switch();
        assert_eq!(s["available"], true, "{s}");
        assert_eq!(s["other"], "k2");
        assert_eq!(s["other_title"], "KotOR II");
        assert_eq!(s["profile"], "k2-vanilla");
        let before = fs::read_to_string(fx.paths_file()).unwrap();
        let made = ctl.switch_game("k2").unwrap();
        assert_eq!(made["profile"], "k2-vanilla");
        assert_eq!(fx.profile_in_paths_file().as_deref(), Some("k2-vanilla"));
        let after = fs::read_to_string(fx.paths_file()).unwrap();
        assert_eq!(
            after.replace("k2-vanilla", "k1-vanilla"),
            before,
            "only content_profile changes"
        );
        // Now on KotOR II: the switch offers KotOR I, as its stored profile.
        let s = ctl.game_switch();
        assert_eq!(
            (s["current"].as_str(), s["other"].as_str()),
            (Some("k2"), Some("k1"))
        );
        assert_eq!(s["profile"], "k1-vanilla");
        assert_eq!(ctl.switch_game("k1").unwrap()["profile"], "k1-vanilla");
        assert_eq!(fx.profile_in_paths_file().as_deref(), Some("k1-vanilla"));
        // `--game=` follows the same rule.
        assert_eq!(ctl.profile_for_game_name("K2").unwrap(), "k2-vanilla");
        assert_eq!(ctl.profile_for_game_name("k1").unwrap(), "k1-vanilla");
    }

    #[test]
    fn the_switch_writes_the_configuration_file_the_caller_names() {
        let fx = Fx::new();
        let (k1, k2) = (fx.k1(), fx.k2());
        let config = fx.dir.path().join("custom.toml");
        let lab = fx
            .dir
            .path()
            .join("lab")
            .to_string_lossy()
            .replace('\\', "/");
        let (k1s, k2s) = (
            k1.to_string_lossy().replace('\\', "/"),
            k2.to_string_lossy().replace('\\', "/"),
        );
        fs::write(
            &config,
            format!(
                "# mine\nlab_root = \"{lab}\"\nvanilla_reference = \"{k1s}\"\nk1cp_reference = \"{k1s}\"\ncontent_profile = \"k1-patched\" # keep\n\n[k2]\nenabled = true\npatched_reference = \"{k2s}\"\n"
            ),
        )
        .unwrap();
        let mut ctl = fx.ctl(false);
        ctl.use_config_file(Some(config.clone()));
        assert!(ctl.k2_enabled(), "[k2] enabled in the file");
        let s = ctl.game_switch();
        assert_eq!(s["available"], true, "{s}");
        assert_eq!(s["profile"], "k2-patched", "the game's default profile");
        ctl.switch_game("k2").unwrap();
        let text = fs::read_to_string(&config).unwrap();
        assert!(text.starts_with("# mine\n"), "{text}");
        assert!(
            text.contains("content_profile = \"k2-patched\" # keep"),
            "{text}"
        );
        assert!(text.contains("[k2]\nenabled = true"), "{text}");
        // The other game's profile comes from the default (no stored install here).
        assert_eq!(ctl.game_switch()["profile"], "k1-patched");
    }
}
