// SPDX-License-Identifier: GPL-3.0-or-later

//! The main-menu calls of `CotoroidWorld`: a content profile opened without a
//! module, then GUI palettes, GUI sounds and audio streams read from its
//! resource stack. A second `#[godot_api]` block. Glue only; the counting and
//! lookup logic lives in `crate::menu`.

use std::path::Path;

use godot::classes::{AudioStream, AudioStreamMp3, AudioStreamWav, ProjectSettings};
use godot::prelude::*;

use super::CotoroidWorld;
use crate::menu;
use crate::session::{self, SessionError};
use cotoroid_formats::gff::Gff;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::ResourceType;

impl CotoroidWorld {
    /// The configuration, found as `load_module` and `list_saves` find it.
    pub(super) fn menu_configuration(
        &self,
        profile: &str,
    ) -> Result<cotoroid_resources::ResolvedConfig, SessionError> {
        let explicit = self.config_file.to_string();
        let project = ProjectSettings::singleton()
            .globalize_path("res://")
            .to_string();
        session::resolve_config(
            (!explicit.is_empty()).then(|| Path::new(&explicit)),
            Path::new(&project),
            profile,
        )
    }

    /// Reads one resource through the opened profile's (or loaded module's)
    /// resource stack. `Ok(None)` when the resource is absent; an error when
    /// no stack is open.
    fn menu_read(
        &self,
        name: &str,
        restype: ResourceType,
    ) -> Result<Option<Vec<u8>>, SessionError> {
        match self.audio_resources.as_ref() {
            Some(resources) => resources.read(name, restype),
            None => Err(SessionError(
                "no content profile is open (call open_profile first)".into(),
            )),
        }
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Opens content `profile` (`k1-vanilla`, `k1-patched`, or empty for the configured
    /// one) without loading a module: reads the configuration (the
    /// `config_file` property, else `config/local.paths.toml` found upward from
    /// the project, as `load_module` does), opens the resource stack with no
    /// module layer and reads the profile's asset cache index (`LATEST`,
    /// `index.json`). Afterwards `model_path`, `prepare_audio`, `sound_stream`,
    /// `gui_palette` and `gui_sound` work, and `load_module` may follow on this
    /// or another world. When a module is already loaded nothing is replaced
    /// (its stack already serves the same calls) and the result is true.
    /// Returns `false` (see `last_error()`) when the configuration, content or
    /// cache are missing; never crashes.
    #[func]
    fn open_profile(&mut self, profile: GString) -> bool {
        if self.has_module() {
            self.last_error.clear();
            return true;
        }
        let explicit = self.config_file.to_string();
        let project = ProjectSettings::singleton()
            .globalize_path("res://")
            .to_string();
        match session::open_profile_only(
            (!explicit.is_empty()).then(|| Path::new(&explicit)),
            Path::new(&project),
            &profile.to_string(),
        ) {
            Ok(opened) => {
                self.opened_profile = opened.profile;
                // The stunt index is read meanwhile (the first load's stunt lookups wait for it).
                super::stunt_prefetch_api::prepare_stunt_variants(&opened.cache_dir);
                self.cache_dir = Some(opened.cache_dir);
                self.models = opened.models;
                self.models_serial = 0;
                self.profile_fx = Some(crate::combat_fx::CombatFx::from_manager(
                    &opened.audio.manager,
                ));
                self.audio_resources = Some(opened.audio);
                self.creation_data = None;
                self.audio_cache = Some(opened.audio_cache);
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

    /// The content profile id `open_profile("")` would use (the configured
    /// `content_profile`), or the one already opened. Empty when the
    /// configuration cannot be read.
    #[func]
    fn active_profile(&self) -> GString {
        if !self.opened_profile.is_empty() {
            return GString::from(self.opened_profile.as_str());
        }
        self.menu_configuration("").map_or_else(
            |_| GString::new(),
            |c| GString::from(c.active_profile().id.to_string().as_str()),
        )
    }

    /// The game (`k1` or `k2`) of the opened content profile, or of the
    /// configured one before a profile is opened. Empty when the
    /// configuration cannot be read (a KotOR II profile while KotOR II is
    /// off is such a case: the configuration refuses it). The frontend's
    /// per-game title assets are keyed by this (`game_assets.gd`).
    #[func]
    fn active_game(&self) -> GString {
        let profile = self.active_profile().to_string();
        cotoroid_resources::ProfileId::parse(&profile)
            .map_or_else(GString::new, |p| GString::from(p.game().as_str()))
    }

    /// The colours a `.gui` layout uses, from `<gui>.gui` read through the
    /// resource stack: `{"found": bool, "text": Color, "border": Color,
    /// "highlight": Color}`. Each colour is the most frequent `TEXT`, `BORDER`
    /// or `HILIGHT` `COLOR` of the whole control tree, ignoring unset (negative)
    /// and pure black vectors; a role with no colour has no key. `found` is
    /// false (and `last_error()` set) when no stack is open or the GUI cannot be
    /// read or parsed.
    #[func]
    fn gui_palette(&mut self, gui: GString) -> VarDictionary {
        let mut out = VarDictionary::new();
        let name = gui.to_string().to_ascii_lowercase();
        let parsed = self
            .menu_read(&name, ResourceType::Gui)
            .and_then(|bytes| {
                bytes
                    .ok_or_else(|| SessionError(format!("{name}.gui is not in the resource stack")))
            })
            .and_then(|bytes| {
                Gff::parse(&bytes).map_err(|e| SessionError(format!("malformed {name}.gui: {e}")))
            });
        match parsed {
            Ok(gff) => {
                let palette = menu::gui_palette(&gff);
                out.set("found", true);
                for (key, colour) in [
                    ("text", palette.text),
                    ("border", palette.border),
                    ("highlight", palette.highlight),
                ] {
                    if let Some([r, g, b]) = colour {
                        out.set(key, Color::from_rgb(r, g, b));
                    }
                }
                self.last_error.clear();
            }
            Err(e) => {
                self.last_error = e.0;
                out.set("found", false);
            }
        }
        out
    }

    /// Absolute path of the cached PNG of texture `resref` (for example the
    /// game logo), read from the asset cache index opened by `open_profile`
    /// (or a loaded module). Empty when no cache is open or it holds no such
    /// texture. Load it with `Image.load_from_file`.
    #[func]
    fn texture_path(&self, resref: GString) -> GString {
        self.cache_dir
            .as_deref()
            .and_then(|dir| session::texture_file(dir, &resref.to_string()))
            .map_or_else(GString::new, |p| {
                GString::from(p.to_string_lossy().as_ref())
            })
    }

    /// The alpha-test threshold (0..1) the asset cache recorded for texture `resref`:
    /// the original cuts the texture's pixels below it rather than blending them. -1.0
    /// when no cache is open or the texture has none.
    #[func]
    fn texture_alpha_test(&self, resref: GString) -> f64 {
        self.cache_dir
            .as_deref()
            .and_then(|dir| session::texture_alpha_test(dir, &resref.to_string()))
            .unwrap_or(-1.0)
    }

    /// The `soundresref` of the `guisounds.2da` row whose `label` equals
    /// `label` (case-insensitive); empty when the row, the table or an open
    /// profile is missing. Pass it to `sound_stream` or `prepare_audio`.
    #[func]
    fn gui_sound(&self, label: GString) -> GString {
        let table = self
            .menu_read("guisounds", ResourceType::TwoDa)
            .ok()
            .flatten()
            .and_then(|bytes| TwoDa::parse(&bytes).ok());
        table.map_or_else(GString::new, |t| {
            GString::from(menu::gui_sound_ref(&t, &label.to_string()).as_str())
        })
    }

    /// The module a new game starts in: the config key `new_game_module`, else
    /// the original engine's fixed start (`end_m01aa`, provisional).
    #[func]
    fn new_game_module(&self) -> GString {
        let config = self.menu_configuration("").ok();
        GString::from(menu::new_game_module(config.as_ref()).as_str())
    }

    /// A playable stream for the WAV/MP3/BMU resource `resref` (a music track
    /// in `streammusic`, a GUI sound, ...), resolved and converted as
    /// `prepare_audio` does and loaded with Godot's own stream loaders. Works
    /// after `open_profile` alone. Null when the resource is missing or cannot
    /// be loaded. Not looping; set `loop` on an `AudioStreamMp3` result for
    /// music.
    #[func]
    fn sound_stream(&mut self, resref: GString) -> Option<Gd<AudioStream>> {
        let asset = self.prepare_audio(resref);
        let path = asset.get("path")?;
        let encoding = asset.get("encoding")?;
        if matches!(encoding.to_string().as_str(), "mp3") {
            AudioStreamMp3::load_from_file(&path).map(|s| s.upcast())
        } else {
            AudioStreamWav::load_from_file(&path).map(|s| s.upcast())
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::session::open_profile_only;

    /// A configuration whose lab root is an empty directory has no install and
    /// no asset cache: opening is an error value, never a panic.
    #[test]
    fn open_profile_fails_cleanly_without_content() {
        let dir = tempfile::tempdir().expect("temp");
        let config = dir.path().join("local.paths.toml");
        let lab = dir.path().join("lab").to_string_lossy().replace('\\', "/");
        std::fs::write(&config, format!("lab_root = \"{lab}\"\n")).expect("write");
        let e = open_profile_only(Some(&config), dir.path(), "").unwrap_err();
        assert!(!e.0.is_empty(), "{e}");
        let bad = dir.path().join("bad.toml");
        std::fs::write(&bad, "not = [valid").expect("write");
        let e = open_profile_only(Some(&bad), dir.path(), "").unwrap_err();
        assert!(e.0.contains("config"), "{e}");
    }
}
