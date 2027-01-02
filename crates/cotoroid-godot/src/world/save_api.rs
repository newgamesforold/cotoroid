// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::play_clock::Picture;
use crate::session_save;
use cotoroid_core::world_save::{HostStamp, NoPhases, SaveInfo, save_world};
use cotoroid_save::native::{NativeSave, runs};
use godot::classes::image::Interpolation;

impl CotoroidWorld {
    pub(super) fn save_configuration(
        &self,
        profile: &str,
    ) -> Result<cotoroid_resources::ResolvedConfig, SessionError> {
        let explicit = self.config_file.to_string();
        let project = ProjectSettings::singleton()
            .globalize_path("res://")
            .to_string();
        session_save::configuration(
            (!explicit.is_empty()).then(|| Path::new(&explicit)),
            Path::new(&project),
            profile,
        )
    }

    /// Writes the world under the bare `name` in the game's run (ADR-0067),
    /// whose folder the first save makes, named after the main character.
    fn save_to(&mut self, name: &str) -> Result<(), SessionError> {
        let (cfg, mut save) = self.make_save()?;
        let (run, made) = match &self.save_origin.run {
            Some(run) => {
                session_save::run_folder(&cfg, run)?;
                (run.clone(), false)
            }
            None => (session_save::new_run(&cfg, &save.header)?, true),
        };
        if let Err(e) = self.write_save(&cfg, &mut save, &runs::join(&run, name)) {
            if made {
                session_save::drop_empty_run(&cfg, &run);
            }
            return Err(e);
        }
        self.save_origin.run = Some(run);
        Ok(())
    }

    /// The world as a save not yet written, and the configuration that says
    /// where saves go.
    pub(super) fn make_save(
        &mut self,
    ) -> Result<(cotoroid_resources::ResolvedConfig, NativeSave), SessionError> {
        // (ADR-0031 amendment 34) A save needs every kept module's content.
        self.finish_kept(true);
        if let Some(why) = &self.kept_failed {
            return Err(SessionError(why.clone()));
        }
        let stepper = self
            .stepper
            .as_ref()
            .ok_or_else(|| SessionError("no world loaded".into()))?;
        // A tool's own name for synthetic content is no content profile; where saves go
        // does not depend on it.
        let known = cotoroid_resources::ProfileId::parse(&self.save_info.profile)
            .map_or("", |_| self.save_info.profile.as_str());
        let cfg = self.save_configuration(known)?;
        let info = SaveInfo {
            driver: None,
            ..self.save_info.clone()
        };
        let mut save =
            save_world(&stepper.world, &info).map_err(|e| SessionError(e.to_string()))?;
        save.header.parent.clone_from(&self.save_origin.parent);
        // (ADR-0068) The host stamps the date, the play time and the picture.
        // A picture that cannot be had or is refused leaves the save without
        // one; it never refuses the save.
        let tick = save.header.tick;
        let thumbnail = match self.pending_thumbnail.take() {
            Some((at, picture)) if at == tick => Some(picture),
            _ => self.capture_thumbnail(),
        };
        let stamp = HostStamp {
            unix_seconds: crate::play_clock::unix_seconds_now(),
            play_seconds: Some(self.play_clock.seconds()),
            thumbnail,
        };
        if let Some(why) = crate::play_clock::stamp_save(&mut save, stamp) {
            godot_warn!("CotoroidWorld: the save has no thumbnail: {why}");
        }
        Ok((cfg, save))
    }

    /// The picture a save carries: the viewport's current frame scaled to fit
    /// 320 x 180 (aspect kept, never enlarged), as a PNG and its size. `None`,
    /// with a warning, when there is no frame (a headless run) or it cannot be
    /// encoded.
    fn capture_thumbnail(&self) -> Option<Picture> {
        let Some(mut image) = self
            .base()
            .get_viewport()
            .and_then(|v| v.get_texture())
            .and_then(|t| t.get_image())
        else {
            godot_warn!("CotoroidWorld: no frame to take a thumbnail from");
            return None;
        };
        let (w, h) = (image.get_width(), image.get_height());
        let Some((tw, th)) = thumbnail_size(w, h) else {
            godot_warn!("CotoroidWorld: the frame is empty ({w}x{h}); no thumbnail");
            return None;
        };
        if (tw, th) != (w, h) {
            image
                .resize_ex(tw, th)
                .interpolation(Interpolation::LANCZOS)
                .done();
        }
        let png = image.save_png_to_buffer();
        if png.is_empty() {
            godot_warn!("CotoroidWorld: the thumbnail could not be encoded");
            return None;
        }
        Some((
            png.to_vec(),
            u32::try_from(tw).ok()?,
            u32::try_from(th).ok()?,
        ))
    }

    /// Writes `save` to `path` (see `session_save::destination`); the saves
    /// that follow go on from it.
    fn write_save(
        &mut self,
        cfg: &cotoroid_resources::ResolvedConfig,
        save: &mut NativeSave,
        path: &str,
    ) -> Result<(), SessionError> {
        let path = session_save::destination(cfg, path)?;
        let bytes = save
            .write(&path)
            .map_err(|e| SessionError(format!("{}: {e}", e.code())))?;
        self.save_origin.parent = Some(save.header.payload_sha256.clone());
        // A save carries the story's title value to the
        // game's title record; a game without that global leaves it alone.
        if let Some(value) = self
            .stepper
            .as_ref()
            .and_then(|s| session_save::title_sith_lord_of(&s.world))
            && let Err(e) = session_save::write_title_sith_lord(&cfg.cotoroid_saves, value)
        {
            godot_error!("CotoroidWorld: the title record was not written: {e}");
        }
        godot_print!(
            "native save written: tick {} bytes {} hash={}",
            save.header.tick,
            bytes,
            save.header.snapshot_hash
        );
        Ok(())
    }

    /// Restores the save of that name or path exactly.
    fn restore_listed(&mut self, profile: &str, path: &str) -> bool {
        let result = self
            .save_configuration(profile)
            .and_then(|cfg| session_save::open_saved(&cfg, path, false, 0));
        let mut controller = self.classic.clone();
        controller.invalidate();
        if self.install(result) {
            self.classic = controller;
            true
        } else {
            false
        }
    }

    pub(super) fn saved_error(&mut self, result: Result<(), SessionError>) -> bool {
        match result {
            Ok(()) => {
                self.last_error.clear();
                true
            }
            Err(e) => {
                godot_error!("CotoroidWorld: {e}");
                self.last_error = e.0;
                false
            }
        }
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Save the core between ticks, for the tools: a bare name goes straight in
    /// the configured native-save directory, in no run.
    #[func]
    fn save_world_to(&mut self, path: GString) -> bool {
        let result = self
            .make_save()
            .and_then(|(cfg, mut save)| self.write_save(&cfg, &mut save, &path.to_string()));
        self.saved_error(result)
    }

    // ---- the pause menu's saves: named, not placed ----

    /// Why `name` cannot name a new save (empty: it can). A bare name only:
    /// letters, digits, spaces, `-` and `_`; the tooling chooses the folder
    /// and adds `.cotsav`.
    #[func]
    fn save_name_problem(&self, name: GString) -> GString {
        match session_save::save_name(&name.to_string()) {
            Ok(_) => GString::new(),
            Err(e) => GString::from(e.0.as_str()),
        }
    }

    /// Whether a save of that bare name is already in the game's run (the
    /// menu asks before overwriting). False for an invalid name or when the
    /// configuration cannot be read (`last_error` says why).
    #[func]
    fn save_named_exists(&mut self, profile: GString, name: GString) -> bool {
        let result = self
            .save_configuration(&profile.to_string())
            .and_then(|cfg| {
                let run = self.save_origin.run.as_deref();
                session_save::save_exists(&cfg, run, &name.to_string())
            });
        match result {
            Ok(exists) => exists,
            Err(e) => {
                self.last_error = e.0;
                false
            }
        }
    }

    /// Captures the current frame now for the next save, before a menu draws
    /// over it. A save made at this core tick uses it; a save at any other
    /// tick takes its own frame. A frame that cannot be taken leaves the next
    /// save without a thumbnail (a warning is logged); no save is refused.
    #[func]
    fn capture_save_thumbnail(&mut self) {
        let tick = self.stepper.as_ref().map_or(0, |s| s.tick().0);
        self.pending_thumbnail = self.capture_thumbnail().map(|picture| (tick, picture));
    }

    /// Saves the world under a bare `name` (validated, then written to the
    /// configured native-save folder). On refusal (an invalid name, or the
    /// core refusing a save inside a step) it returns false and
    /// `last_error()` has the reason.
    #[func]
    fn save_named(&mut self, name: GString) -> bool {
        let result =
            session_save::save_name(&name.to_string()).and_then(|name| self.save_to(&name));
        self.saved_error(result)
    }

    /// Saves the world into the next rotating autosave file of its run
    /// (`autosave 1`.. `autosave 3`: a free one, else the oldest) and returns its name. An
    /// empty string means nothing was written; `last_error()` says why.
    #[func]
    fn autosave(&mut self) -> GString {
        let known = cotoroid_resources::ProfileId::parse(&self.save_info.profile)
            .map_or("", |_| self.save_info.profile.as_str())
            .to_string();
        let result = self.save_configuration(&known).and_then(|cfg| {
            let name = match &self.save_origin.run {
                Some(run) => session_save::autosave_name(&session_save::run_folder(&cfg, run)?),
                None => "autosave 1".to_owned(),
            };
            self.save_to(&name).map(|()| name)
        });
        match result {
            Ok(name) => {
                self.last_error.clear();
                GString::from(name.as_str())
            }
            Err(e) => {
                godot_warn!("CotoroidWorld: autosave refused: {e}");
                self.last_error = e.0;
                GString::new()
            }
        }
    }

    /// The lab root of the default configuration, resolved as a module start
    /// resolves it (`config/local.paths.toml`, `KOTOR_LAB_ROOT`, else the
    /// per-user configuration of the first-run setup, whose root is the data
    /// folder). For the development tools; empty when the configuration cannot
    /// be resolved.
    #[func]
    fn lab_root() -> GString {
        let project = ProjectSettings::singleton()
            .globalize_path("res://")
            .to_string();
        session_save::configuration(None, Path::new(&project), "")
            .map(|cfg| GString::from(cfg.lab_root.to_string_lossy().as_ref()))
            .unwrap_or_default()
    }

    /// Whether `name` is one of the rotating autosave names.
    #[func]
    fn is_autosave_name(name: GString) -> bool {
        session_save::is_autosave_name(&name.to_string())
    }

    /// The Cotoroid saves of the configured folder, newest first, one
    /// dictionary each, from the headers alone (no restore): `name`, `file`
    /// (pass it to `load_saved`), `modified` (seconds since the epoch: the header's date when it has one, else the file's time), `saved_at` (the header's RFC 3339 text, empty when absent), `play_seconds` (-1 when absent), `size`,
    /// `module`, `area`, `area_name` (readable, empty when the profile does not
    /// have it), `tick`, `profile`, `protocol` (the header's, 0 when
    /// unreadable), `loadable` (this build would try it) and `reason` (why
    /// not: another protocol or profile, or the file is not a readable save,
    /// `unreadable` true then). Content that changed since the save was made
    /// shows only when it is loaded. (ADR-0067) `run` is the run's folder
    /// (empty: in none) and `file` is then `run/file`; `character`,
    /// `class_name` and `level` are the main character's (empty and 0 when the
    /// save does not say). Empty (and `last_error()` set) when the
    /// configuration cannot be read.
    /// The Sith Lord KotOR II's title shows, from the record
    /// the last save of `profile`'s game wrote; -1 when there is none.
    #[func]
    fn title_sith_lord(&mut self, profile: GString) -> i32 {
        self.save_configuration(&profile.to_string())
            .ok()
            .and_then(|cfg| session_save::read_title_sith_lord(&cfg.cotoroid_saves))
            .unwrap_or(-1)
    }

    #[func]
    fn list_saves(&mut self, profile: GString) -> Array<VarDictionary> {
        let mut out = Array::new();
        let cfg = match self.save_configuration(&profile.to_string()) {
            Ok(cfg) => cfg,
            Err(e) => {
                self.last_error = e.0;
                return out;
            }
        };
        let current = cfg.active_profile().id.to_string();
        if self
            .area_names
            .as_ref()
            .is_none_or(|names| names.profile() != current)
        {
            self.area_names = session_save::AreaNames::open(&cfg).ok();
        }
        for row in session_save::list_saves(&cfg.cotoroid_saves, &current) {
            let mut d = VarDictionary::new();
            let text = |s: &str| GString::from(s).to_variant();
            d.set("name", &text(&row.name));
            d.set("file", &text(&row.file));
            d.set("run", &text(&row.run));
            // The save the running game last loaded or wrote.
            d.set("current", self.save_origin.is_at(&row));
            let character = row.header.as_ref().and_then(|h| h.character.as_ref());
            let name = row.header.as_ref().and_then(runs::character_name);
            d.set("character", &text(name.as_deref().unwrap_or("")));
            let class = character
                .zip(self.area_names.as_ref())
                .map(|(c, names)| names.class_text(&c.classes))
                .unwrap_or_default();
            d.set("class_name", &text(&class));
            d.set("level", i64::from(character.map_or(0, |c| c.level())));
            d.set("modified", i64::try_from(row.modified).unwrap_or(i64::MAX));
            // (ADR-0068) The header's date text (empty: the save has none) and
            // the run's play time in seconds (-1: none).
            let header = row.header.as_ref();
            d.set(
                "saved_at",
                &text(header.and_then(|h| h.saved_at.as_deref()).unwrap_or("")),
            );
            let play = header.and_then(|h| h.play_seconds);
            d.set(
                "play_seconds",
                play.map_or(-1, |s| i64::try_from(s).unwrap_or(i64::MAX)),
            );
            d.set("size", i64::try_from(row.size).unwrap_or(i64::MAX));
            let (module, area, tick, profile, protocol) = row.header.as_ref().map_or_else(
                || (String::new(), String::new(), 0, String::new(), 0),
                |h| {
                    (
                        h.module.clone(),
                        h.area.clone(),
                        h.tick,
                        h.profile.clone(),
                        h.protocol_version,
                    )
                },
            );
            d.set("module", &text(&module));
            d.set("area", &text(&area));
            let area_name = self
                .area_names
                .as_mut()
                .and_then(|names| names.name(&module, &area));
            d.set("area_name", &text(area_name.as_deref().unwrap_or("")));
            d.set("tick", i64::try_from(tick).unwrap_or(i64::MAX));
            d.set("profile", &text(&profile));
            d.set("protocol", i64::from(protocol));
            d.set("loadable", row.refusal.is_empty());
            d.set("unreadable", row.unreadable);
            d.set("reason", &text(&row.refusal));
            out.push(&d);
        }
        out
    }

    /// Loads a save the menu listed, by its `file` name from `list_saves`
    /// (never a path). Like `restore_world_from`: a failed load leaves the
    /// current world intact and `last_error()` has the core's reason.
    #[func]
    fn load_saved(&mut self, profile: GString, file: GString) -> bool {
        match session_save::saved_file(&file.to_string()) {
            Ok(file) => self.restore_listed(&profile.to_string(), &file),
            Err(e) => self.saved_error(Err(e)),
        }
    }

    /// (ADR-0031 amendment 26) How a save the menu listed (`file`, from
    /// `list_saves`) fits the content of `profile`, from a trial restore that
    /// is dropped (the running world is not touched): `fit` is `exact`,
    /// `forward` (its content differs and it can be brought forward),
    /// `unsafe` (saved state points into what changed) or `refused`;
    /// `summary` counts what differs (`talk table, 12 conversations, 3
    /// scripts`) and `count` is its number of items; `changed` lists them
    /// (`kind`, `name`, `change`); `unsafe` lists the unsafe items (`kind`,
    /// `name`, `why`) and `why` is the first one in words; `reason` is a
    /// refusal's; `saved_with` and `current` name the save's content and the
    /// run's; `own` says whether `load_saved_mode(.., "own")` can load it on
    /// its own content, `own_label` that content and `own_reason` why not.
    /// Empty, with `last_error()` set, when the save or the profile cannot be
    /// read.
    #[func]
    fn check_saved(&mut self, profile: GString, file: GString) -> VarDictionary {
        let checked = session_save::saved_file(&file.to_string()).and_then(|file| {
            self.save_configuration(&profile.to_string())
                .and_then(|cfg| {
                    session_save::check_saved_observed(&cfg, &file, &mut |_| {
                        (Box::new(NoPhases), Box::new(NoPhases))
                    })
                })
        });
        self.checked_dictionary(checked)
    }

    /// What `check_saved` answers for `checked`; what it brought forward is
    /// kept for the load (`check_job_api`).
    pub(super) fn checked_dictionary(
        &mut self,
        checked: Result<check_job_api::Checked, SessionError>,
    ) -> VarDictionary {
        match checked {
            Ok((check, forward)) => {
                check_job_api::keep_checked(forward);
                self.last_error.clear();
                check_dictionary(&check)
            }
            Err(e) => {
                self.last_error = e.0;
                VarDictionary::new()
            }
        }
    }

    /// (ADR-0031 amendment 26) Whether the listed save `file` was made on
    /// another profile or mod set than `profile`'s, from its header alone
    /// (cheap): the load screen then calls `check_saved` before loading. A
    /// save whose header matches is loaded exactly first. False, with
    /// `last_error()` set, when the header cannot be read.
    #[func]
    fn save_from_other_content(&mut self, profile: GString, file: GString) -> bool {
        let result = session_save::saved_file(&file.to_string()).and_then(|file| {
            self.save_configuration(&profile.to_string())
                .and_then(|cfg| session_save::made_with_other_content(&cfg, &file))
        });
        match result {
            Ok(other) => other,
            Err(e) => {
                self.last_error = e.0;
                false
            }
        }
    }

    /// Loads a save the menu listed like `load_saved`, in `mode`: `exact`
    /// (`load_saved`), `forward` (bring its content forward onto `profile`'s,
    /// ADR-0031 amendment 26) or `own` (on the content it was made with, for
    /// this game only). A failed load leaves the current world intact.
    #[func]
    fn load_saved_mode(&mut self, profile: GString, file: GString, mode: GString) -> bool {
        let Some(mode) = session_save::LoadMode::parse(&mode.to_string()) else {
            self.last_error = format!("no load mode `{mode}`: exact, forward or own");
            return false;
        };
        let result = session_save::saved_file(&file.to_string()).and_then(|file| {
            self.save_configuration(&profile.to_string())
                .and_then(|cfg| {
                    let checked = check_job_api::take_checked();
                    session_save::open_saved_observed(
                        &cfg,
                        &file,
                        false,
                        0,
                        mode,
                        checked,
                        &mut |_, _| Box::new(NoPhases),
                    )
                })
        });
        self.install_saved(result, mode, &file.to_string())
    }

    /// Installs what a load of the listed save `file` in `mode` opened; a
    /// failed one leaves the current world intact.
    pub(super) fn install_saved(
        &mut self,
        result: Result<crate::session::ModuleSession, SessionError>,
        mode: session_save::LoadMode,
        file: &str,
    ) -> bool {
        let mut controller = self.classic.clone();
        controller.invalidate();
        if !self.install(result) {
            return false;
        }
        self.classic = controller;
        if mode == session_save::LoadMode::BringForward {
            self.save_forward_copy(file);
        }
        true
    }

    /// A save brought forward is written again at once on the content in
    /// use, as `<name> <profile>` (`session_save::forward_copy_name`): the
    /// next load of it, a reload after death included, is exact. The content
    /// note names the copy; a copy that cannot be written says why there and
    /// the game goes on.
    fn save_forward_copy(&mut self, file: &str) {
        let name = session_save::forward_copy_name(file, &self.save_info.profile);
        let written = self.save_to(&name);
        let line = match &written {
            Ok(()) => format!("Saved as \"{name}\", which loads without bringing it forward."),
            Err(e) => format!("Could not save a copy as \"{name}\": {}", e.0),
        };
        godot_print!("content: {line}");
        if !self.content_note.is_empty() {
            self.content_note.push(' ');
        }
        self.content_note.push_str(&line);
    }

    /// (ADR-0031 amendment 26) What the last load says about its content:
    /// what was brought forward, or that the game runs on the content it was
    /// saved with (mods off for this game). Empty for an exact restore and a
    /// new game.
    #[func]
    fn content_note(&self) -> GString {
        GString::from(self.content_note.as_str())
    }

    /// The content profile the running game uses (`k1-patched`, `k1-vanilla`,
    /// `k1-modded`; empty before any): after a load on the save's own content,
    /// the save's.
    #[func]
    fn running_profile(&self) -> GString {
        GString::from(self.save_info.profile.as_str())
    }

    /// Deletes a save the menu listed, by its `file` name from `list_saves`
    /// (never a path), with the files that travel with it. The running world
    /// is not touched. On refusal it returns false and `last_error()` has the
    /// reason.
    #[func]
    fn delete_saved(&mut self, profile: GString, file: GString) -> bool {
        let result = self
            .save_configuration(&profile.to_string())
            .and_then(|cfg| {
                let file = file.to_string();
                session_save::delete_save(&cfg, &file)?;
                // The running game's folder stays for its next save.
                if let Some((Some(run), _)) = runs::split(&file)
                    && self.save_origin.run.as_deref() != Some(run)
                {
                    session_save::drop_empty_run(&cfg, run);
                }
                Ok(())
            });
        self.saved_error(result)
    }

    /// Renames a save the menu listed (`file`, from `list_saves`) to the bare
    /// name `new_name`. The modification time stays. The running world is not
    /// touched. On refusal (a bad name, a name that is taken) it returns false
    /// and `last_error()` has the reason.
    #[func]
    fn rename_saved(&mut self, profile: GString, file: GString, new_name: GString) -> bool {
        let result = self
            .save_configuration(&profile.to_string())
            .and_then(|cfg| {
                session_save::rename_save(&cfg, &file.to_string(), &new_name.to_string())
            })
            .map(|_| ());
        self.saved_error(result)
    }

    /// The run the game saves into: its folder's name. Empty before a new
    /// game's first save, which makes one, and after the load of a save in none.
    #[func]
    fn current_run(&self) -> GString {
        GString::from(self.save_origin.run.as_deref().unwrap_or(""))
    }

    /// Renames the run `run` (from `list_saves`), its folder, to `new_name`. A
    /// game running in it goes on saving there. On refusal it returns false and
    /// `last_error()` has the reason.
    #[func]
    fn rename_run(&mut self, profile: GString, run: GString, new_name: GString) -> bool {
        let run = run.to_string();
        let result = self
            .save_configuration(&profile.to_string())
            .and_then(|cfg| session_save::rename_run(&cfg, &run, &new_name.to_string()));
        if let Ok(name) = &result
            && self.save_origin.run.as_deref() == Some(run.as_str())
        {
            self.save_origin.run = Some(name.clone());
        }
        self.saved_error(result.map(|_| ()))
    }

    /// Deletes the run `run` (from `list_saves`): every save in it, and its
    /// folder. A game running in it starts a new run with its next save. On
    /// refusal it returns false and `last_error()` has the reason.
    #[func]
    fn delete_run(&mut self, profile: GString, run: GString) -> bool {
        let run = run.to_string();
        let result = self
            .save_configuration(&profile.to_string())
            .and_then(|cfg| session_save::delete_run(&cfg, &run));
        if result.is_ok() && self.save_origin.run.as_deref() == Some(run.as_str()) {
            self.save_origin.run = None;
        }
        self.saved_error(result.map(|_| ()))
    }

    /// Restore a native save, for the tools: a bare name is one straight in the
    /// saves folder, in no run. A failed restore leaves the current world intact.
    #[func]
    fn restore_world_from(&mut self, profile: GString, path: GString) -> bool {
        self.restore_listed(&profile.to_string(), &path.to_string())
    }

    /// Loads the save of the bare `name` in the running game's run (quick
    /// load). False, with `last_error()` set, when the run has none.
    #[func]
    fn restore_named(&mut self, profile: GString, name: GString) -> bool {
        let name = name.to_string();
        let found = self
            .save_configuration(&profile.to_string())
            .and_then(|cfg| {
                let run = self.save_origin.run.clone().unwrap_or_default();
                if session_save::save_exists(&cfg, self.save_origin.run.as_deref(), &name)? {
                    return Ok(runs::join(&run, &name));
                }
                Err(SessionError(format!(
                    "this run has no save named `{name}` yet"
                )))
            });
        match found {
            Ok(file) => self.restore_listed(&profile.to_string(), &file),
            Err(e) => self.saved_error(Err(e)),
        }
    }

    /// Start from an original-save index id/hash prefix or folder (ADR-0021).
    #[func]
    fn load_original_save(&mut self, profile: GString, id: GString) -> bool {
        let result = if self.player_spec().is_ok_and(|s| s == PlayerSpec::default()) {
            self.save_configuration(&profile.to_string())
                .and_then(|cfg| {
                    session_save::open_saved(
                        &cfg,
                        &id.to_string(),
                        true,
                        u64::from_ne_bytes(self.seed.to_ne_bytes()),
                    )
                })
        } else {
            Err(SessionError(
                "--pc-* cannot be combined with --from-save: the save supplies the player".into(),
            ))
        };
        for note in result
            .as_ref()
            .map(|s| s.notes.as_slice())
            .unwrap_or_default()
        {
            godot_print!("{note}");
        }
        self.install(result)
    }

    /// Core snapshot hash at the current tick, identical to the CLI save invariant.
    #[func]
    fn snapshot_hash(&self) -> GString {
        self.stepper
            .as_ref()
            .and_then(|s| cotoroid_core::world_save::snapshot_hash(&s.world).ok())
            .map_or_else(GString::new, |h| GString::from(h.as_str()))
    }
}

/// The dictionary of `check_saved` (see there).
fn check_dictionary(check: &session_save::SaveCheck) -> VarDictionary {
    use session_save::SaveFit;
    let text = |s: &str| GString::from(s).to_variant();
    let mut d = VarDictionary::new();
    let (fit, summary, reason) = match &check.fit {
        SaveFit::Exact => ("exact", String::new(), String::new()),
        SaveFit::Forward(report) => ("forward", report.summary(), String::new()),
        SaveFit::Unsafe(_) => ("unsafe", String::new(), String::new()),
        SaveFit::Refused(why) => ("refused", String::new(), why.clone()),
    };
    d.set("fit", &text(fit));
    d.set("summary", &text(&summary));
    d.set("reason", &text(&reason));
    let mut changed = Array::<VarDictionary>::new();
    if let SaveFit::Forward(report) = &check.fit {
        for c in &report.changed {
            let mut item = VarDictionary::new();
            item.set("kind", &text(&c.kind));
            item.set("name", &text(&c.name));
            item.set("change", &text(c.change.as_str()));
            changed.push(&item);
        }
    }
    d.set("count", i64::try_from(changed.len()).unwrap_or(i64::MAX));
    d.set("changed", &changed.to_variant());
    let mut unsafe_items = Array::<VarDictionary>::new();
    let mut why = String::new();
    if let SaveFit::Unsafe(items) = &check.fit {
        why = items.first().map(unsafe_words).unwrap_or_default();
        for u in items {
            let mut item = VarDictionary::new();
            item.set("kind", &text(&u.kind));
            item.set("name", &text(&u.name));
            item.set("why", &text(&u.why));
            unsafe_items.push(&item);
        }
    }
    d.set("unsafe", &unsafe_items.to_variant());
    d.set("why", &text(&why));
    d.set("saved_with", &text(&check.saved_with));
    d.set("current", &text(&check.current));
    d.set("own", check.own.is_ok());
    d.set(
        "own_label",
        &text(check.own.as_ref().map_or("", String::as_str)),
    );
    d.set(
        "own_reason",
        &text(check.own.as_ref().err().map_or("", String::as_str)),
    );
    d
}

/// An unsafe item in the player's words.
fn unsafe_words(item: &cotoroid_core::world_save::UnsafeItem) -> String {
    match item.kind.as_str() {
        "dialogue" => {
            "You saved during a conversation that the current content changes.".to_owned()
        }
        "program" => format!(
            "A script that was waiting to resume when you saved ({}) is different in the current content.",
            item.name
        ),
        "nwscript" => {
            "The current content changes the game's engine-action table (nwscript.nss).".to_owned()
        }
        "module" => format!(
            "It needs the area {}, which is not in the current content.",
            item.name
        ),
        "spawn kit" => format!(
            "A party member's template ({}) is missing from the current content.",
            item.name
        ),
        _ => format!("{} `{}`: {}", item.kind, item.name, item.why),
    }
}

/// The thumbnail's bounding box.
const THUMBNAIL_WIDTH: i32 = 320;
const THUMBNAIL_HEIGHT: i32 = 180;

/// The size a `w` x `h` frame is scaled to so that it fits the thumbnail's
/// box with its aspect ratio kept (never enlarged); `None` for an empty frame.
fn thumbnail_size(w: i32, h: i32) -> Option<(i32, i32)> {
    if w <= 0 || h <= 0 {
        return None;
    }
    if w <= THUMBNAIL_WIDTH && h <= THUMBNAIL_HEIGHT {
        return Some((w, h));
    }
    // w / THUMBNAIL_WIDTH against h / THUMBNAIL_HEIGHT, without floats.
    if i64::from(w) * i64::from(THUMBNAIL_HEIGHT) >= i64::from(h) * i64::from(THUMBNAIL_WIDTH) {
        let th = (i64::from(h) * i64::from(THUMBNAIL_WIDTH) / i64::from(w)).max(1);
        Some((THUMBNAIL_WIDTH, i32::try_from(th).ok()?))
    } else {
        let tw = (i64::from(w) * i64::from(THUMBNAIL_HEIGHT) / i64::from(h)).max(1);
        Some((i32::try_from(tw).ok()?, THUMBNAIL_HEIGHT))
    }
}

#[cfg(test)]
mod tests {
    use super::thumbnail_size;

    #[test]
    fn a_frame_is_scaled_to_fit_the_box_keeping_its_shape() {
        assert_eq!(thumbnail_size(1920, 1080), Some((320, 180)));
        assert_eq!(thumbnail_size(2560, 1080), Some((320, 135)));
        assert_eq!(thumbnail_size(1000, 1000), Some((180, 180)));
        assert_eq!(thumbnail_size(100, 50), Some((100, 50)));
        assert_eq!(thumbnail_size(0, 50), None);
    }
}
