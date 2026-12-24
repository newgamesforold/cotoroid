// SPDX-License-Identifier: GPL-3.0-or-later

//! `CotoroidUpdate`: the updater's view of `cotoroid_setup::update`
//! (ADR-0061 amendment 7). The frontend fetches (Godot's `HTTPRequest`); this
//! class decides, verifies, remembers and starts the install. A failed call
//! returns `{"error": "..."}`.
//!
//! Start-up arguments (after `--`): `--setup-root=<dir>` keeps the updates
//! folder under `<dir>` (as `CotoroidSetup`), `--update-version=<v>` stands in
//! for the build's version and `--update-key=<hex>` for its release key
//! (tests against a stand-in release server).
//!
//! ```gdscript
//! var up := CotoroidUpdate.new()
//! if up.available().get("ok", false) and up.check_due(Time.get_unix_time_from_system()):
//!     # GET up.releases_url() ... then:
//!     var d: Dictionary = up.decide(body, false)   # {state: "offer", version, package: {...}, ...}
//! ```
#![allow(missing_debug_implementations)] // the type gdext generates for `#[godot_api]` has no Debug

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cotoroid_setup::layout::ShippedLayout;
use cotoroid_setup::update::{
    self, Decision, Platform, Ready, ReleaseKey, UpdateError, UpdateState,
};
use godot::classes::{IRefCounted, ProjectSettings, RefCounted};
use godot::prelude::*;
use serde_json::{Value, json};

use crate::setup_api::{arg_value, to_dictionary};

/// Checks for, downloads and installs updates of Cotoroid itself.
#[derive(GodotClass)]
#[class(base=RefCounted)]
pub struct CotoroidUpdate {
    /// Keep the updates folder under this one (empty = the shipped layout,
    /// or the `--setup-root=` argument).
    #[export]
    layout_root: GString,
    /// The base of the release list's address (empty = GitHub's API); a
    /// stand-in server for tests.
    #[export]
    api_base: GString,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for CotoroidUpdate {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            layout_root: GString::new(),
            api_base: GString::new(),
            base,
        }
    }
}

fn error(e: impl ToString) -> VarDictionary {
    to_dictionary(&json!({ "error": e.to_string() }))
}

impl CotoroidUpdate {
    fn version() -> String {
        arg_value("--update-version=").unwrap_or_else(|| {
            ProjectSettings::singleton()
                .get_setting("application/config/version")
                .to_string()
        })
    }

    fn key() -> Result<ReleaseKey, UpdateError> {
        match arg_value("--update-key=") {
            Some(k) => ReleaseKey::from_file_text(&k),
            None => ReleaseKey::built_in(),
        }
    }

    fn dir(&self) -> Option<PathBuf> {
        let explicit = self.layout_root.to_string();
        let root = if explicit.is_empty() {
            arg_value("--setup-root=")
        } else {
            Some(explicit)
        }
        .filter(|s| !s.is_empty());
        let layout = match root {
            Some(r) => ShippedLayout::under(Path::new(&r)),
            None => {
                let env: BTreeMap<String, String> = std::env::vars().collect();
                ShippedLayout::from_env(&env)?
            }
        };
        Some(layout.data_root.join("updates"))
    }

    fn state_json(state: &UpdateState) -> Value {
        json!({
            "last_check": state.last_check,
            "last_error": state.last_error,
            "ready": state.ready.as_ref().map(|r| json!({
                "version": r.version,
                "file": r.file.to_string_lossy(),
                "notes": r.notes,
                "page_url": r.page_url,
            })),
        })
    }

    fn with_state(&self, f: impl FnOnce(&mut UpdateState)) -> VarDictionary {
        let Some(dir) = self.dir() else {
            return error("no folder for updates (LOCALAPPDATA or HOME is not set)");
        };
        let mut state = UpdateState::load(&dir);
        f(&mut state);
        match state.save(&dir) {
            Ok(()) => to_dictionary(&Self::state_json(&state)),
            Err(e) => error(e),
        }
    }
}

#[godot_api]
impl CotoroidUpdate {
    /// Whether this build updates itself: `{ok: true, version}` or
    /// `{ok: false, reason}` (a development build, no release key, a
    /// platform without packages, no updates folder).
    #[func]
    fn available(&self) -> VarDictionary {
        let version = Self::version();
        let reason = if !update::is_release_version(&version) {
            Some(
                UpdateError::NotARelease(if version.is_empty() {
                    "no version".into()
                } else {
                    version.clone()
                })
                .to_string(),
            )
        } else if Platform::current().is_none() {
            Some("there are no packages for this platform".to_owned())
        } else if let Err(e) = Self::key() {
            Some(e.to_string())
        } else if self.dir().is_none() {
            Some("no folder for updates (LOCALAPPDATA or HOME is not set)".to_owned())
        } else {
            None
        };
        to_dictionary(&match reason {
            None => json!({ "ok": true, "version": version }),
            Some(r) => json!({ "ok": false, "version": version, "reason": r }),
        })
    }

    /// The address of the release list (newest ten).
    #[func]
    fn releases_url(&self) -> GString {
        let base = self.api_base.to_string();
        let base = if base.is_empty() {
            "https://api.github.com".to_owned()
        } else {
            base
        };
        GString::from(
            format!(
                "{}/repos/{}/releases?per_page=10",
                base.trim_end_matches('/'),
                update::RELEASES_REPO
            )
            .as_str(),
        )
    }

    /// The folder downloads go to (made if missing); empty when there is none.
    #[func]
    fn updates_dir(&self) -> GString {
        self.dir()
            .and_then(|d| std::fs::create_dir_all(&d).ok().map(|()| d))
            .map_or_else(GString::new, |d| {
                GString::from(d.to_string_lossy().as_ref())
            })
    }

    /// The remembered state: `{last_check, last_error, ready}`; `ready` is
    /// `{version, file, notes, page_url}` or null. A waiting update that is no
    /// longer newer, or whose file is gone, is forgotten here.
    #[func]
    fn state(&self) -> VarDictionary {
        let version = Self::version();
        self.with_state(|s| {
            s.ready_for(&version);
        })
    }

    /// The `ETag` of the last list, for `If-None-Match`.
    #[func]
    fn etag(&self) -> GString {
        self.dir().map_or_else(GString::new, |d| {
            GString::from(UpdateState::load(&d).etag.as_str())
        })
    }

    /// Whether the automatic check is due at `now` (Unix seconds).
    #[func]
    fn check_due(&self, now: i64) -> bool {
        self.dir()
            .is_some_and(|d| UpdateState::load(&d).check_due(u64::try_from(now).unwrap_or(0)))
    }

    /// Records a finished check: when, the list's `ETag` (empty keeps the
    /// old one) and its problem ("" when it went through).
    #[func]
    fn record_check(&self, now: i64, etag: GString, problem: GString) -> VarDictionary {
        self.with_state(|s| {
            s.last_check = u64::try_from(now).unwrap_or(0);
            if !etag.is_empty() {
                s.etag = etag.to_string();
            }
            s.last_error = problem.to_string();
        })
    }

    /// Records a problem of a download or an install.
    #[func]
    fn record_problem(&self, problem: GString) -> VarDictionary {
        self.with_state(|s| s.last_error = problem.to_string())
    }

    /// Reads a release list: `{state: "up_to_date"}`, or `{state: "offer",
    /// version, tag, prerelease, notes, page_url, package, sums, signature}`
    /// (each file `{name, url, size}`), or `{error}`.
    #[func]
    fn decide(&self, json_text: GString, include_prereleases: bool) -> VarDictionary {
        let Some(platform) = Platform::current() else {
            return error("there are no packages for this platform");
        };
        let result = update::parse_releases(&json_text.to_string())
            .and_then(|rs| update::decide(&rs, &Self::version(), platform, include_prereleases));
        match result {
            Ok(Decision::UpToDate) => to_dictionary(&json!({ "state": "up_to_date" })),
            Ok(Decision::Offer(o)) => {
                let mut v = serde_json::to_value(&*o).unwrap_or(Value::Null);
                if let Value::Object(m) = &mut v {
                    m.insert("state".into(), json!("offer"));
                }
                to_dictionary(&v)
            }
            Err(e) => error(e),
        }
    }

    /// Checks the downloaded package against the signed list and, when it
    /// passes, records it as the waiting update. `{}`-like state on success
    /// (as [`Self::state`]), `{error}` when refused; a refused package file
    /// is deleted.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn verify(
        &self,
        package: GString,
        package_name: GString,
        sums: GString,
        signature: GString,
        version: GString,
        notes: GString,
        page_url: GString,
    ) -> VarDictionary {
        let key = match Self::key() {
            Ok(k) => k,
            Err(e) => return error(e),
        };
        let file = PathBuf::from(package.to_string());
        if let Err(e) = update::verify_download(
            &file,
            &package_name.to_string(),
            Path::new(&sums.to_string()),
            Path::new(&signature.to_string()),
            &key,
        ) {
            let _ = std::fs::remove_file(&file);
            let text = e.to_string();
            self.with_state(|s| s.last_error = text.clone());
            return error(e);
        }
        self.with_state(|s| {
            s.last_error = String::new();
            s.ready = Some(Ready {
                version: version.to_string(),
                file,
                notes: notes.to_string(),
                page_url: page_url.to_string(),
            });
        })
    }

    /// Removes old downloads and, on Linux, the folder an earlier update set
    /// aside. Call once at start-up.
    #[func]
    fn tidy(&self) {
        if let Some(dir) = self.dir() {
            let mut state = UpdateState::load(&dir);
            state.ready_for(&Self::version());
            let _ = state.save(&dir);
            update::tidy(&dir, &state);
        }
        if Platform::current() == Some(Platform::Linux)
            && let Some(install) = install_dir()
        {
            update::linux_cleanup(&install);
        }
    }

    /// Installs the waiting update. Windows: starts the installer, which
    /// waits for this process to exit; Linux: swaps the folder and starts the
    /// new copy. `{ok: true}` means the caller quits now; `{error}` that
    /// nothing changed.
    #[func]
    fn install(&self) -> VarDictionary {
        let Some(dir) = self.dir() else {
            return error("no folder for updates");
        };
        let mut state = UpdateState::load(&dir);
        let Some(ready) = state.ready_for(&Self::version()).cloned() else {
            return error("no update is waiting");
        };
        let started = match Platform::current() {
            Some(Platform::Windows) => std::process::Command::new(&ready.file)
                .args(update::installer_args(std::process::id()))
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("the installer did not start: {e}")),
            Some(Platform::Linux) => match install_dir() {
                None => Err("the install folder is not known".to_owned()),
                Some(install) => update::linux_swap(&ready.file, &install, &ready.version)
                    .map_err(|e| e.to_string())
                    .and_then(|()| {
                        std::process::Command::new(install.join("cotoroid"))
                            .spawn()
                            .map(|_| ())
                            .map_err(|e| format!("the new copy did not start: {e}"))
                    }),
            },
            None => Err("there are no packages for this platform".to_owned()),
        };
        match started {
            Ok(()) => to_dictionary(&json!({ "ok": true })),
            Err(e) => {
                state.last_error.clone_from(&e);
                let _ = state.save(&dir);
                error(e)
            }
        }
    }
}

/// The folder the running program is in (the portable folder on Linux).
fn install_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
}
