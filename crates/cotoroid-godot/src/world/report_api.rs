// SPDX-License-Identifier: GPL-3.0-or-later

//! "Report a problem" (ADR-0069): the pause menu's report, as the world writes it.

use super::*;
use crate::issue_report::{self, Words};
use cotoroid_core::debug::{DebugCapture, DebugOptions};
use godot::classes::Os;

impl CotoroidWorld {
    /// The game keeps its last commands from the start, so a report's save can replay the
    /// moments before it (ADR-0069 decision 4). Called whenever a world is installed.
    pub(super) fn keep_recent_commands(&mut self) {
        if let Some(stepper) = self.stepper.as_mut() {
            let options = stepper.world.debug_options().clone();
            if !options.recent_commands {
                stepper.world.set_debug_options(DebugOptions {
                    recent_commands: true,
                    ..options
                });
            }
        }
    }

    /// The world as a report's save: every diagnostic (ADR-0059's Full capture) and the recent
    /// commands. It is written nowhere and changes nothing of the run: no parent, no run
    /// folder, and the menu's thumbnail is kept for the player's next save.
    fn report_save(&mut self) -> Result<Vec<u8>, SessionError> {
        let keep = self.pending_thumbnail.clone();
        let before = self
            .stepper
            .as_ref()
            .map(|s| s.world.debug_options().clone())
            .ok_or_else(|| SessionError("no world loaded".into()))?;
        if let Some(stepper) = self.stepper.as_mut() {
            stepper.world.set_debug_options(DebugOptions {
                capture: DebugCapture::Full,
                ..before.clone()
            });
        }
        let made = self.make_save();
        if let Some(stepper) = self.stepper.as_mut() {
            stepper.world.set_debug_options(before);
        }
        self.pending_thumbnail = keep;
        let (_, mut save) = made?;
        save.to_bytes()
            .map_err(|e| SessionError(format!("{}: {e}", e.code())))
    }

    /// The details the game knows: build, game, profile, area, tick.
    fn report_lines(&self, profile: &str) -> Vec<(String, String)> {
        let version = ProjectSettings::singleton()
            .get_setting("application/config/version")
            .to_string();
        let game = cotoroid_resources::ProfileId::parse(profile)
            .map(|p| p.game().title().to_owned())
            .unwrap_or_default();
        let (module, tick) = self.stepper.as_ref().map_or((String::new(), 0), |s| {
            (
                s.world.module_name().unwrap_or_default().to_owned(),
                s.tick().0,
            )
        });
        vec![
            ("Build".into(), version),
            (
                "Core".into(),
                format!("cotoroid-core {}", env!("CARGO_PKG_VERSION")),
            ),
            ("Game".into(), game),
            ("Profile".into(), profile.to_owned()),
            (
                "Mod set".into(),
                self.save_info.mod_set.clone().unwrap_or_default(),
            ),
            ("Module".into(), module),
            ("Tick".into(), tick.to_string()),
            (
                "Save schema".into(),
                cotoroid_core::world_save::migrate::SAVE_SCHEMA_VERSION.to_string(),
            ),
            (
                "Protocol".into(),
                cotoroid_protocol::PROTOCOL_VERSION.to_string(),
            ),
        ]
    }

    /// Where reports go: `<private_root>/logs/reports/<game>`, with the game's other logs and
    /// never in the repository.
    fn reports_folder(&self, profile: &str) -> Result<PathBuf, SessionError> {
        let cfg = self.save_configuration(profile)?;
        let game =
            cotoroid_resources::ProfileId::parse(profile).map_or("k1", |p| p.game().as_str());
        Ok(cfg.private_root.join("logs").join("reports").join(game))
    }

    /// Texts a report must not carry: home folders, the game's data folder, the lab, the
    /// user's name (ADR-0059 decision 4).
    fn private_texts(&self, profile: &str) -> Vec<String> {
        let mut out: Vec<String> = ["USERPROFILE", "HOME", "USERNAME", "USER"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .collect();
        out.push(Os::singleton().get_user_data_dir().to_string());
        if let Ok(cfg) = self.save_configuration(profile) {
            out.push(cfg.lab_root.to_string_lossy().into_owned());
        }
        out
    }

    /// The tail of this run's log, scrubbed; empty when the game keeps no log file.
    fn report_log(&self, profile: &str) -> String {
        let setting = ProjectSettings::singleton()
            .get_setting("debug/file_logging/log_path")
            .to_string();
        let setting = if setting.is_empty() {
            "user://logs/godot.log".to_owned()
        } else {
            setting
        };
        let path = ProjectSettings::singleton()
            .globalize_path(&setting)
            .to_string();
        match std::fs::read(&path) {
            Ok(bytes) => issue_report::scrub(
                &issue_report::log_tail(&String::from_utf8_lossy(&bytes)),
                &self.private_texts(profile),
            ),
            Err(_) => String::new(),
        }
    }
}

fn text(d: &VarDictionary, key: &str) -> String {
    d.get(key).map(|v| v.to_string()).unwrap_or_default()
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The kinds the report page offers, in order.
    #[func]
    fn report_kinds() -> PackedStringArray {
        issue_report::KINDS
            .iter()
            .map(|k| GString::from(*k))
            .collect()
    }

    /// Prepares a report (ADR-0069). `words` has `title`, `kind` and `what`; `system` is the
    /// frontend's `Name: value` lines (OS, GPU, renderer...), in order. With `write_files`, a
    /// report folder is written: a zip of `report.txt` (and the save when `with_save`), and
    /// `screenshot` (PNG bytes, empty for none) beside it. Without, nothing is written and
    /// the save and screenshot are ignored.
    ///
    /// Returns `id`, `url` (the issue form filled in), `cut` (the description was cut in the
    /// link: put `body` on the clipboard), `body` (the whole issue text), `details`, and when
    /// files were written `folder`, `zip` and `screenshot` (empty when none). On failure only
    /// `error`, in words; nothing half-written is left to attach.
    #[func]
    fn prepare_report(
        &mut self,
        profile: GString,
        words: VarDictionary,
        system: VarDictionary,
        with_save: bool,
        screenshot: PackedByteArray,
        write_files: bool,
    ) -> VarDictionary {
        let profile = profile.to_string();
        let words = Words {
            title: text(&words, "title"),
            kind: text(&words, "kind"),
            what: text(&words, "what"),
        };
        let id = issue_report::stamp(crate::play_clock::unix_seconds_now().unwrap_or(0));
        let mut lines = self.report_lines(&profile);
        for (k, v) in system.iter_shared() {
            lines.push((k.to_string(), v.to_string()));
        }
        let details = issue_report::details(&id, &lines);
        let body = issue_report::issue_body(&words, &details);
        let link = issue_report::issue_link(&words, &details, write_files);
        let mut out = VarDictionary::new();
        out.set("id", id.as_str());
        out.set("url", link.url.as_str());
        out.set("cut", link.cut);
        out.set("body", body.as_str());
        out.set("details", details.as_str());
        if !write_files {
            return out;
        }
        let fail = |e: String| {
            godot_error!("CotoroidWorld: report: {e}");
            let mut d = VarDictionary::new();
            d.set("error", e.as_str());
            d
        };
        let save = if with_save {
            match self.report_save() {
                Ok(bytes) => Some(bytes),
                Err(e) => return fail(format!("the save could not be made: {e}")),
            }
        } else {
            None
        };
        let folder = match self.reports_folder(&profile) {
            Ok(f) => f,
            Err(e) => return fail(e.to_string()),
        };
        let log = self.report_log(&profile);
        let report_txt = if log.is_empty() {
            format!("{body}\n")
        } else {
            format!("{body}\n\n--- Log, last lines ---\n{log}\n")
        };
        let png = screenshot.to_vec();
        let written = match issue_report::write(
            &folder,
            &id,
            &report_txt,
            save.as_deref(),
            (!png.is_empty()).then_some(png.as_slice()),
        ) {
            Ok(w) => w,
            Err(e) => return fail(e.to_string()),
        };
        let path = |p: &Path| GString::from(p.to_string_lossy().as_ref());
        out.set("folder", &path(&written.folder));
        out.set("zip", &path(&written.zip));
        out.set(
            "screenshot",
            &written.screenshot.as_deref().map(path).unwrap_or_default(),
        );
        godot_print!("report {id} written");
        out
    }
}
