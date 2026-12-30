// SPDX-License-Identifier: GPL-3.0-or-later
//
// Semantics ported from PyKotor tslpatcher/reader.py (ConfigReader) and
// tslpatcher/mods/template.py (pop_tslpatcher_vars), LGPL-3.0, commit a17105870.
// PyKotor is Copyright (c) Nick Hugi and th3w1zard1, LGPL-3.0-or-later.

//! Reads a `changes.ini` into a [`PatcherConfig`].
//!
//! The order of reading, the defaults and the quirks follow PyKotor's
//! `ConfigReader.load`. Where PyKotor raises (and HoloPatcher refuses the
//! whole namespace), this reader records an error in
//! [`PatcherConfig::errors`] and carries on, so that every problem is
//! reported at once; a namespace with any error is never applied. Unknown
//! `!` keys are warnings. Reading never panics (untrusted input).
//!
//! Deliberate differences from PyKotor, all on malformed input only:
//! * `!`-prefixed keys that no list understands are skipped with a warning
//!   (PyKotor treats them as file names or field paths, or fails);
//! * `AddField` sections that nest more than [`MAX_ADDFIELD_DEPTH`] deep
//!   (a cycle) are an error (PyKotor recurses until the stack overflows).

use std::collections::BTreeSet;

use crate::ini::{Ini, Section};

use super::model::{
    CompileEntry, FieldValue, GffConstant, GffFieldType, GffModifier, GffMods, GffPath, HackEdit,
    HackEntry, HackKind, InstallFile, LocStringDelta, OverrideType, PatchTarget, PatcherConfig,
    Requirement, RowTarget, RowTargetKind, RowTargetValue, RowValue, Settings, SsfModifier,
    SsfMods, TlkModifier, TlkMods, TokenValue, TwoDaModifier, TwoDaMods,
};

/// Deepest `AddField` nesting accepted.
pub const MAX_ADDFIELD_DEPTH: usize = 64;

/// The `[SSFList]` slot names, in slot order (PyKotor
/// `resolve_tslpatcher_ssf_sound`).
pub const SSF_SLOT_NAMES: [&str; 28] = [
    "Battlecry 1",
    "Battlecry 2",
    "Battlecry 3",
    "Battlecry 4",
    "Battlecry 5",
    "Battlecry 6",
    "Selected 1",
    "Selected 2",
    "Selected 3",
    "Attack 1",
    "Attack 2",
    "Attack 3",
    "Pain 1",
    "Pain 2",
    "Low health",
    "Death",
    "Critical hit",
    "Target immune",
    "Place mine",
    "Disarm mine",
    "Stealth on",
    "Search",
    "Pick lock start",
    "Pick lock fail",
    "Pick lock done",
    "Leave party",
    "Rejoin party",
    "Poisoned",
];

/// `[Settings]` keys TSLPatcher or HoloPatcher know (lowercase); others warn.
const KNOWN_SETTINGS: &[&str] = &[
    "windowcaption",
    "confirmmessage",
    "loglevel",
    "installermode",
    "backupfiles",
    "plaintextlog",
    "lookupgamefolder",
    "lookupgamenumber",
    "saveprocessedscripts",
    "ignoreextensions",
];

/// Reads a parsed ini.
#[must_use]
pub fn read_config(ini: &Ini) -> PatcherConfig {
    let mut r = Reader {
        ini,
        parsed: BTreeSet::new(),
        cfg: PatcherConfig {
            settings: Settings::default(),
            install_list: Vec::new(),
            tlk: None,
            twoda: Vec::new(),
            gff: Vec::new(),
            compile: Vec::new(),
            hack: Vec::new(),
            ssf: Vec::new(),
            notes: Vec::new(),
            warnings: Vec::new(),
            errors: Vec::new(),
        },
    };
    r.load_settings();
    r.load_tlk_list();
    r.load_install_list();
    r.load_2da_list();
    r.load_gff_list();
    r.load_compile_list();
    r.load_hack_list();
    r.load_ssf_list();
    let orphans: Vec<&str> = ini
        .sections()
        .iter()
        .filter(|s| !r.parsed.contains(&s.name.to_ascii_lowercase()))
        .map(|s| s.name.as_str())
        .collect();
    if !orphans.is_empty() {
        r.cfg
            .notes
            .push(format!("orphaned ini sections: {}", orphans.join(", ")));
    }
    r.cfg
}

/// Reads `changes.ini` bytes (HoloPatcher's ini dialect).
#[must_use]
pub fn read_config_bytes(bytes: &[u8]) -> PatcherConfig {
    read_config(&Ini::parse_patcher_bytes(bytes))
}

// ---------------------------------------------------------------- helpers

/// A section's keys with case-insensitive `pop` (PyKotor's `CaseInsensitiveDict`).
#[derive(Debug, Clone, Default)]
struct Dict(Vec<(String, String)>);

impl Dict {
    fn of(section: &Section) -> Self {
        Self(section.entries().to_vec())
    }

    fn pop(&mut self, key: &str) -> Option<String> {
        let i = self
            .0
            .iter()
            .position(|(k, _)| k.eq_ignore_ascii_case(key))?;
        Some(self.0.remove(i).1)
    }

    fn contains(&self, key: &str) -> bool {
        self.0.iter().any(|(k, _)| k.eq_ignore_ascii_case(key))
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

/// `s` without an ASCII case-insensitive `prefix`.
fn strip_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

fn starts_ci(s: &str, prefix: &str) -> bool {
    strip_ci(s, prefix).is_some()
}

/// Python `int(text)` for the decimal forms mods use.
fn py_int(text: &str) -> Option<i64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<i64>().ok()
}

/// Python `float(text)`.
fn py_float(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok()
}

fn token_id(text: &str, what: &str) -> Result<u32, String> {
    py_int(text)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| format!("`{what}` has no valid token number"))
}

/// TSLPatcher's line-break escapes.
fn crlf(text: &str) -> String {
    text.replace("<#LF#>", "\n").replace("<#CR#>", "\r")
}

fn ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

struct Reader<'a> {
    ini: &'a Ini,
    parsed: BTreeSet<String>,
    cfg: PatcherConfig,
}

impl<'a> Reader<'a> {
    /// The section named `name` (case-insensitive); marks it as read.
    fn section(&mut self, name: &str) -> Option<&'a Section> {
        let s = self.ini.section(name.trim())?;
        self.parsed.insert(s.name.to_ascii_lowercase());
        Some(s)
    }

    fn error(&mut self, msg: impl Into<String>) {
        self.cfg.errors.push(msg.into());
    }

    fn warn(&mut self, msg: impl Into<String>) {
        self.cfg.warnings.push(msg.into());
    }

    fn note(&mut self, msg: impl Into<String>) {
        self.cfg.notes.push(msg.into());
    }

    fn missing_section(&mut self, name: &str, key: &str, value: &str, parent: &str) {
        self.error(format!(
            "the [{name}] section was not found in the ini, referenced by '{key}={value}' in [{parent}]"
        ));
    }

    /// Warns about `!` keys left in a dict after the known ones were popped.
    fn warn_unknown_bang(&mut self, dict: &Dict, section: &str) {
        for (k, v) in &dict.0 {
            if k.starts_with('!') {
                self.warn(format!("unknown key '{k}={v}' in [{section}] ignored"));
            }
        }
    }

    /// `PatcherModifications.pop_tslpatcher_vars`.
    fn pop_vars(
        target: &mut PatchTarget,
        dict: &mut Dict,
        default_destination: &str,
        default_sourcefolder: &str,
    ) {
        if let Some(v) = dict.pop("!SourceFile") {
            target.sourcefile = v;
        }
        // Both keys are popped (Python evaluates the inner pop first);
        // `!Filename` wins.
        let save_as = dict.pop("!SaveAs");
        let file_name = dict.pop("!Filename");
        if let Some(v) = file_name.or(save_as) {
            target.saveas = v;
        }
        target.destination = dict
            .pop("!Destination")
            .unwrap_or_else(|| default_destination.to_owned());
        if let Some(v) = dict.pop("!ReplaceFile") {
            target.replace_file = v == "1";
        }
        target.override_type = OverrideType::parse(
            &dict
                .pop("!OverrideType")
                .unwrap_or_else(|| "warn".to_owned()),
        );
        target.sourcefolder = dict
            .pop("!SourceFolder")
            .unwrap_or_else(|| default_sourcefolder.to_owned());
    }

    // ------------------------------------------------------------ settings

    fn load_settings(&mut self) {
        let Some(section) = self.section("Settings") else {
            self.warn("[Settings] section missing from ini");
            return;
        };
        let dict = Dict::of(section);
        let mut s = Settings {
            window_caption: dict.get("WindowCaption").unwrap_or("").to_owned(),
            confirm_message: dict.get("ConfirmMessage").unwrap_or("").to_owned(),
            ..Settings::default()
        };
        // Required# and RequiredMsg# belong together by number, not by position.
        let mut required: Vec<(String, Vec<String>)> = Vec::new();
        let mut messages: Vec<(String, String, String)> = Vec::new();
        for (key, value) in &dict.0 {
            let lower = key.to_ascii_lowercase();
            if let Some(rest) = lower.strip_prefix("required") {
                let (number, is_message) = match rest.strip_prefix("msg") {
                    Some(n) => (n, true),
                    None => (rest, false),
                };
                if !number.is_empty() && !ascii_digits(number) {
                    self.error(format!(
                        "key '{key}' improperly defined in [Settings]; expected Required# or RequiredMsg#"
                    ));
                    continue;
                }
                let number = number.to_owned();
                if is_message {
                    messages.push((number, key.clone(), value.trim().to_owned()));
                } else {
                    // A blank key names no file: TSLPatcher's own way to say
                    // that nothing is required.
                    let files: Vec<String> = value
                        .split(',')
                        .map(str::trim)
                        .filter(|f| !f.is_empty())
                        .map(str::to_owned)
                        .collect();
                    if !files.is_empty() {
                        required.push((number, files));
                    }
                }
            } else if !KNOWN_SETTINGS.contains(&lower.as_str()) {
                self.warn(format!("unknown [Settings] key '{key}' ignored"));
            }
        }
        // A message without a file has nothing to check (TSLPatcher shows it
        // only for a missing `Required` file). HoloPatcher refuses the mod.
        for (number, key, text) in &messages {
            if !text.is_empty() && !required.iter().any(|(n, _)| n == number) {
                self.warn(format!(
                    "[Settings] {key} has no Required{number} file to go with it; nothing is checked"
                ));
            }
        }
        s.required = required
            .into_iter()
            .map(|(number, files)| Requirement {
                files,
                message: messages
                    .iter()
                    .find(|(n, _, text)| *n == number && !text.is_empty())
                    .map(|(_, _, text)| text.clone()),
            })
            .collect();
        let int_key = |r: &mut Self, key: &str, default: i64| -> i64 {
            match dict.get(key) {
                None => default,
                Some(v) => py_int(v).unwrap_or_else(|| {
                    r.error(format!("[Settings] {key}={v} is not an integer"));
                    default
                }),
            }
        };
        s.save_processed_scripts = int_key(self, "SaveProcessedScripts", 0);
        s.log_level = int_key(self, "LogLevel", 3);
        s.lookup_game_folder = int_key(self, "LookupGameFolder", 0) == 1;
        s.ignore_file_extensions = dict.get("IgnoreExtensions").is_some_and(|v| !v.is_empty());
        if let Some(n) = dict
            .get("LookupGameNumber")
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            match n {
                "1" => s.game_number = Some(1),
                "2" => s.game_number = Some(2),
                other => self.error(format!(
                    "invalid 'LookupGameNumber={other}' in [Settings]; must be 1 or 2"
                )),
            }
        }
        self.cfg.settings = s;
    }

    // ------------------------------------------------------------ InstallList

    fn load_install_list(&mut self) {
        let Some(list) = self.section("InstallList") else {
            self.note("[InstallList] section missing from ini");
            return;
        };
        for (folder_key, foldername) in list.entries() {
            if folder_key.starts_with('!') {
                self.warn(format!(
                    "unknown key '{folder_key}' in [InstallList] ignored"
                ));
                continue;
            }
            let Some(folder_section) = self.section(folder_key) else {
                self.missing_section(folder_key, folder_key, foldername, &list.name);
                continue;
            };
            let mut folder = Dict::of(folder_section);
            let sourcefolder = folder
                .pop("!SourceFolder")
                .unwrap_or_else(|| ".".to_owned());
            for (file_key, filename) in &folder.0 {
                if file_key.starts_with('!') {
                    self.warn(format!(
                        "unknown key '{file_key}={filename}' in [{}] ignored",
                        folder_section.name
                    ));
                    continue;
                }
                let mut target =
                    PatchTarget::new(filename, starts_ci(file_key, "replace"), foldername);
                target.sourcefolder.clone_from(&sourcefolder);
                target.skip_if_not_replace = true;
                if let Some(file_section) = self.section(filename) {
                    let mut dict = Dict::of(file_section);
                    Self::pop_vars(&mut target, &mut dict, foldername, &sourcefolder);
                    self.warn_unknown_bang(&dict, &file_section.name);
                }
                self.cfg.install_list.push(InstallFile { target });
            }
        }
    }

    // ------------------------------------------------------------ TLKList

    /// `ModificationsTLK.pop_tslpatcher_vars`.
    fn pop_tlk_vars(&mut self, tlk: &mut TlkMods, dict: &mut Dict, dest: &str, sf: &str) {
        if dict.contains("!ReplaceFile") {
            self.error("!ReplaceFile is not supported in [TLKList]");
            dict.pop("!ReplaceFile");
        }
        if dict.contains("!OverrideType") {
            self.error("!OverrideType is not supported in [TLKList]");
            dict.pop("!OverrideType");
        }
        tlk.sourcefile_f = dict
            .pop("!SourceFileF")
            .unwrap_or_else(|| "appendf.tlk".to_owned());
        Self::pop_vars(&mut tlk.target, dict, dest, sf);
    }

    fn load_tlk_list(&mut self) {
        let Some(list) = self.section("TLKList") else {
            self.note("[TLKList] section missing from ini");
            return;
        };
        let mut dict = Dict::of(list);
        let dest = dict
            .pop("!DefaultDestination")
            .unwrap_or_else(|| ".".to_owned());
        let sf = dict
            .pop("!DefaultSourceFolder")
            .unwrap_or_else(|| ".".to_owned());
        let mut tlk = TlkMods {
            target: PatchTarget {
                saveas: "dialog.tlk".to_owned(),
                ..PatchTarget::new("append.tlk", false, ".")
            },
            sourcefile_f: "appendf.tlk".to_owned(),
            modifiers: Vec::new(),
        };
        self.pop_tlk_vars(&mut tlk, &mut dict, &dest, &sf);

        for (key, value) in &dict.0 {
            let lower = key.to_ascii_lowercase();
            if key.starts_with('!') {
                self.warn(format!("unknown key '{key}={value}' in [TLKList] ignored"));
            } else if let Some(n) = lower.strip_prefix("strref") {
                match (
                    py_int(n).and_then(|v| u32::try_from(v).ok()),
                    py_int(value).and_then(|v| u32::try_from(v).ok()),
                ) {
                    (Some(token_id), Some(mod_index)) => tlk.modifiers.push(TlkModifier {
                        token_id,
                        mod_index,
                        is_replacement: false,
                        source_tlk: Some(join_rel(
                            &tlk.target.sourcefolder,
                            &tlk.target.sourcefile,
                        )),
                        text: String::new(),
                        sound: String::new(),
                    }),
                    _ => self.error(format!("could not parse '{key}={value}' in [TLKList]")),
                }
            } else if lower.starts_with("replace") || lower.starts_with("append") {
                let is_replacement = lower.starts_with("replace");
                let Some(file_section) = self.section(value) else {
                    self.missing_section(value, key, value, &list.name);
                    continue;
                };
                let mut sub = Dict::of(file_section);
                self.pop_tlk_vars(&mut tlk, &mut sub, &dest, &sf);
                for (k, v) in &sub.0 {
                    if k.starts_with('!') {
                        self.warn(format!(
                            "unknown key '{k}={v}' in [{}] ignored",
                            file_section.name
                        ));
                        continue;
                    }
                    let index = |s: &str| {
                        strip_ci(s, "strref")
                            .map_or_else(|| py_int(s), py_int)
                            .and_then(|v| u32::try_from(v).ok())
                    };
                    match (index(k), index(v)) {
                        (Some(token_id), Some(mod_index)) => tlk.modifiers.push(TlkModifier {
                            token_id,
                            mod_index,
                            is_replacement,
                            source_tlk: Some(join_rel(
                                &tlk.target.sourcefolder,
                                &file_section.name,
                            )),
                            text: String::new(),
                            sound: String::new(),
                        }),
                        _ => self.error(format!(
                            "could not parse '{k}={v}' in [{}]",
                            file_section.name
                        )),
                    }
                }
            } else if lower.contains('\\') || lower.contains('/') {
                let parts: Vec<&str> = lower.split(['\\', '/']).collect();
                let parsed = match parts.as_slice() {
                    [id, prop] => py_int(id)
                        .and_then(|v| u32::try_from(v).ok())
                        .map(|id| (id, *prop)),
                    _ => None,
                };
                match parsed {
                    Some((token_id, "text")) => tlk.modifiers.push(TlkModifier {
                        token_id,
                        mod_index: token_id,
                        is_replacement: true,
                        source_tlk: None,
                        text: value.clone(),
                        sound: String::new(),
                    }),
                    Some((token_id, "sound")) => tlk.modifiers.push(TlkModifier {
                        token_id,
                        mod_index: token_id,
                        is_replacement: true,
                        source_tlk: None,
                        text: String::new(),
                        sound: value.clone(),
                    }),
                    _ => self.error(format!(
                        "invalid [TLKList] syntax '{key}={value}'; expected <index>\\Text or <index>\\Sound"
                    )),
                }
            } else {
                self.error(format!(
                    "invalid syntax in [TLKList] '{key}={value}'; expected AppendFile, ReplaceFile, StrRef, Text or Sound"
                ));
            }
        }
        if !tlk.modifiers.is_empty() {
            self.cfg.tlk = Some(tlk);
        }
    }

    // ------------------------------------------------------------ 2DAList

    fn load_2da_list(&mut self) {
        let Some(list) = self.section("2DAList") else {
            self.note("[2DAList] section missing from ini");
            return;
        };
        let mut dict = Dict::of(list);
        let dest = dict
            .pop("!DefaultDestination")
            .unwrap_or_else(|| "Override".to_owned());
        let sf = dict
            .pop("!DefaultSourceFolder")
            .unwrap_or_else(|| ".".to_owned());
        for (identifier, file) in &dict.0 {
            if identifier.starts_with('!') {
                self.warn(format!(
                    "unknown key '{identifier}={file}' in [2DAList] ignored"
                ));
                continue;
            }
            let Some(file_section) = self.section(file) else {
                self.missing_section(file, identifier, file, &list.name);
                continue;
            };
            let mut mods = TwoDaMods {
                target: PatchTarget::new(file, false, "Override"),
                modifiers: Vec::new(),
            };
            let mut fdict = Dict::of(file_section);
            Self::pop_vars(&mut mods.target, &mut fdict, &dest, &sf);
            for (key, modification_id) in &fdict.0 {
                if key.starts_with('!') {
                    self.warn(format!(
                        "unknown key '{key}={modification_id}' in [{}] ignored",
                        file_section.name
                    ));
                    continue;
                }
                let Some(mod_section) = self.section(modification_id) else {
                    self.missing_section(modification_id, key, modification_id, &file_section.name);
                    continue;
                };
                match discern_2da(key, &mod_section.name, Dict::of(mod_section)) {
                    Ok(m) => mods.modifiers.push(m),
                    Err(e) => self.error(format!("[{}]: {e}", mod_section.name)),
                }
            }
            self.cfg.twoda.push(mods);
        }
    }

    // ------------------------------------------------------------ SSFList

    fn load_ssf_list(&mut self) {
        let Some(list) = self.section("SSFList") else {
            self.note("[SSFList] section missing from ini");
            return;
        };
        let mut dict = Dict::of(list);
        let dest = dict
            .pop("!DefaultDestination")
            .unwrap_or_else(|| "Override".to_owned());
        let sf = dict
            .pop("!DefaultSourceFolder")
            .unwrap_or_else(|| ".".to_owned());
        for (identifier, file) in &dict.0 {
            if identifier.starts_with('!') {
                self.warn(format!(
                    "unknown key '{identifier}={file}' in [SSFList] ignored"
                ));
                continue;
            }
            let Some(file_section) = self.section(file) else {
                self.missing_section(file, identifier, file, &list.name);
                continue;
            };
            let mut mods = SsfMods {
                target: PatchTarget::new(file, starts_ci(identifier, "replace"), "Override"),
                modifiers: Vec::new(),
            };
            let mut fdict = Dict::of(file_section);
            Self::pop_vars(&mut mods.target, &mut fdict, &dest, &sf);
            for (name, value) in &fdict.0 {
                if name.starts_with('!') {
                    self.warn(format!(
                        "unknown key '{name}={value}' in [{}] ignored",
                        file_section.name
                    ));
                    continue;
                }
                let token = if let Some(n) = strip_ci(value, "2damemory") {
                    token_id(n, value).map(TokenValue::Memory2da)
                } else if let Some(n) = strip_ci(value, "strref") {
                    token_id(n, value).map(TokenValue::StrRef)
                } else {
                    py_int(value)
                        .map(TokenValue::Literal)
                        .ok_or_else(|| format!("'{name}={value}' is not an integer"))
                };
                let slot = SSF_SLOT_NAMES
                    .iter()
                    .position(|s| s.eq_ignore_ascii_case(name.trim()));
                match (token, slot) {
                    (Ok(value), Some(slot)) => mods.modifiers.push(SsfModifier {
                        slot,
                        name: SSF_SLOT_NAMES[slot].to_owned(),
                        value,
                    }),
                    (Err(e), _) => self.error(format!("[{}]: {e}", file_section.name)),
                    (_, None) => self.error(format!(
                        "[{}]: unknown sound set slot '{name}'",
                        file_section.name
                    )),
                }
            }
            self.cfg.ssf.push(mods);
        }
    }

    // ------------------------------------------------------------ GFFList

    fn load_gff_list(&mut self) {
        let Some(list) = self.section("GFFList") else {
            self.note("[GFFList] section missing from ini");
            return;
        };
        let mut dict = Dict::of(list);
        let dest = dict
            .pop("!DefaultDestination")
            .unwrap_or_else(|| "Override".to_owned());
        let sf = dict
            .pop("!DefaultSourceFolder")
            .unwrap_or_else(|| ".".to_owned());
        for (identifier, file) in &dict.0 {
            if identifier.starts_with('!') {
                self.warn(format!(
                    "unknown key '{identifier}={file}' in [GFFList] ignored"
                ));
                continue;
            }
            let Some(file_section) = self.section(file) else {
                self.missing_section(file, identifier, file, &list.name);
                continue;
            };
            let mut mods = GffMods {
                target: PatchTarget::new(file, starts_ci(identifier, "replace"), "Override"),
                modifiers: Vec::new(),
            };
            let mut fdict = Dict::of(file_section);
            Self::pop_vars(&mut mods.target, &mut fdict, &dest, &sf);
            self.negative_languages(&mut fdict, &file_section.name);
            for (key, value) in &fdict.0 {
                if key.starts_with('!') {
                    self.warn(format!(
                        "unknown key '{key}={value}' in [{}] ignored",
                        file_section.name
                    ));
                    continue;
                }
                let result = if starts_ci(key, "addfield") {
                    match self.section(value) {
                        None => {
                            self.missing_section(value, key, value, &file_section.name);
                            continue;
                        }
                        Some(next) => self.add_field(&next.name, Dict::of(next), None, 0),
                    }
                } else if let Some(n) = strip_ci(key, "2damemory") {
                    gff_memory_top(file, key, n, value)
                } else {
                    modify_field_gff(&file_section.name, key, value)
                };
                match result {
                    Ok(m) => mods.modifiers.push(m),
                    Err(e) => self.error(format!("[{}]: {e}", file_section.name)),
                }
            }
            self.cfg.gff.push(mods);
        }
    }

    /// Reads a negative language number, `Field(lang-1)` or `lang-1`, as
    /// `lang0`, English, with a warning. Text the mod gives as `lang0` itself
    /// wins over it. (HoloPatcher takes -1 for English too, but stores the
    /// text as its female form, 1, which a male character may never see.)
    fn negative_languages(&mut self, dict: &mut Dict, section: &str) {
        let mut i = 0;
        while i < dict.0.len() {
            let key = dict.0[i].0.clone();
            let Some(english) = english_for_negative(&key) else {
                i += 1;
                continue;
            };
            if dict.contains(&english) {
                self.warn(format!(
                    "[{section}]: '{key}' has no such language and '{english}' is given too; ignored"
                ));
                dict.0.remove(i);
            } else {
                self.warn(format!(
                    "[{section}]: '{key}' has no such language; read as '{english}' (English)"
                ));
                dict.0[i].0 = english;
                i += 1;
            }
        }
    }

    /// `ConfigReader.add_field_gff`.
    fn add_field(
        &mut self,
        identifier: &str,
        mut dict: Dict,
        current_path: Option<&GffPath>,
        depth: usize,
    ) -> Result<GffModifier, String> {
        if depth > MAX_ADDFIELD_DEPTH {
            return Err(format!(
                "AddField sections nest deeper than {MAX_ADDFIELD_DEPTH} at [{identifier}] (a cycle?)"
            ));
        }
        let raw_type = dict
            .pop("FieldType")
            .ok_or_else(|| format!("FieldType missing in [{identifier}]"))?;
        let label = dict
            .pop("Label")
            .ok_or_else(|| format!("Label missing in [{identifier}]"))?
            .trim()
            .to_owned();
        let field_type = GffFieldType::parse(&raw_type)
            .ok_or_else(|| format!("unknown FieldType={raw_type} in [{identifier}]"))?;
        let raw_path = dict.pop("Path").unwrap_or_default();
        let mut path = GffPath::parse(raw_path.trim());
        if path.name().is_empty()
            && let Some(cur) = current_path.filter(|c| !c.name().is_empty())
        {
            path = cur.clone();
        }
        if field_type == GffFieldType::Struct {
            path.0.push(GffPath::INDEX_IN_LIST.to_owned());
        }

        let mut modifiers: Vec<GffModifier> = Vec::new();
        let mut index_to_token = None;
        for (key, value) in dict.0.clone() {
            if let Some(n) = strip_ci(&key, "2damemory") {
                let lv = value.to_ascii_lowercase();
                if lv == "listindex" {
                    index_to_token = Some(token_id(n, &key)?);
                } else if lv == "!fieldpath" {
                    modifiers.insert(
                        0,
                        GffModifier::Memory2da {
                            identifier: identifier.to_owned(),
                            path: path.join(&label),
                            dst_token: token_id(n, &key)?,
                            src_token: None,
                        },
                    );
                } else if let Some(src) = strip_ci(&value, "2damemory") {
                    modifiers.insert(
                        0,
                        GffModifier::Memory2da {
                            identifier: identifier.to_owned(),
                            path: path.clone(),
                            dst_token: token_id(n, &key)?,
                            src_token: Some(token_id(src, &value)?),
                        },
                    );
                }
            }
            if starts_ci(&key, "addfield") {
                let next = self.section(&value).ok_or_else(|| {
                    format!(
                        "the [{value}] section was not found in the ini, referenced by '{key}={value}' in [{identifier}]"
                    )
                })?;
                let nested = self.add_field(
                    &next.name,
                    Dict::of(next),
                    Some(&path.join(&label)),
                    depth + 1,
                )?;
                modifiers.push(nested);
            }
        }

        if field_type == GffFieldType::ExoLocString {
            self.negative_languages(&mut dict, identifier);
        }
        let value = addfield_value(&mut dict, field_type, identifier)?;
        if label.is_empty() && field_type == GffFieldType::Struct {
            return Ok(GffModifier::AddStructToList {
                identifier: identifier.to_owned(),
                value,
                path,
                index_to_token,
                modifiers,
            });
        }
        if label.is_empty() {
            return Err(format!(
                "Label must be set for FieldType={raw_type} in [{identifier}]"
            ));
        }
        Ok(GffModifier::AddField {
            identifier: identifier.to_owned(),
            label,
            field_type,
            value,
            path,
            modifiers,
        })
    }

    // ------------------------------------------------------------ Compile/HACK

    fn load_compile_list(&mut self) {
        let Some(list) = self.section("CompileList") else {
            self.note("[CompileList] section missing from ini");
            return;
        };
        let mut dict = Dict::of(list);
        let dest = dict
            .pop("!DefaultDestination")
            .unwrap_or_else(|| "Override".to_owned());
        let sf = dict
            .pop("!DefaultSourceFolder")
            .unwrap_or_else(|| ".".to_owned());
        for (identifier, file) in &dict.0 {
            if identifier.starts_with('!') {
                self.warn(format!(
                    "unknown key '{identifier}={file}' in [CompileList] ignored"
                ));
                continue;
            }
            let mut target = PatchTarget::new(file, starts_ci(identifier, "replace"), &dest);
            // `ModificationsNSS.__init__`: the output is the script name with
            // `.ncs`; `!SaveAs` / `!Filename` in the file's own section can override it.
            target.saveas = match target.saveas.rsplit_once('.') {
                Some((stem, _)) => format!("{stem}.ncs"),
                None => format!("{}.ncs", target.saveas),
            };
            target.sourcefolder.clone_from(&sf);
            target.skip_if_not_replace = true;
            if let Some(section) = self.section(file) {
                let mut fdict = Dict::of(section);
                Self::pop_vars(&mut target, &mut fdict, &dest, &sf);
            }
            self.cfg.compile.push(CompileEntry { target });
        }
    }

    /// `_parse_ncs_hack_entries`: `offset=value` lines. A bad line is an
    /// error (the namespace is refused), not a panic.
    fn parse_hack_edits(&mut self, dict: &Dict, file: &str) -> Vec<HackEdit> {
        let mut edits = Vec::new();
        for (key, value) in &dict.0 {
            match parse_hack_line(key, value) {
                Ok((edit, warning)) => {
                    if let Some(w) = warning {
                        self.warn(format!("[{file}] {key}={value}: {w}"));
                    }
                    edits.push(edit);
                }
                Err(e) => self.error(format!("[{file}] {key}={value}: {e}")),
            }
        }
        edits
    }

    fn load_hack_list(&mut self) {
        let Some(list) = self.section("HACKList") else {
            self.note("[HACKList] section missing from ini");
            return;
        };
        let mut dict = Dict::of(list);
        let dest = dict
            .pop("!DefaultDestination")
            .unwrap_or_else(|| "Override".to_owned());
        let sf = dict
            .pop("!DefaultSourceFolder")
            .unwrap_or_else(|| ".".to_owned());
        for (identifier, file) in &dict.0 {
            if identifier.starts_with('!') {
                self.warn(format!(
                    "unknown key '{identifier}={file}' in [HACKList] ignored"
                ));
                continue;
            }
            let Some(section) = self.section(file) else {
                self.missing_section(file, identifier, file, &list.name);
                continue;
            };
            let mut target = PatchTarget::new(file, starts_ci(identifier, "replace"), "Override");
            let mut fdict = Dict::of(section);
            Self::pop_vars(&mut target, &mut fdict, &dest, &sf);
            let edits = self.parse_hack_edits(&fdict, file);
            self.cfg.hack.push(HackEntry { target, edits });
        }
    }
}

/// An integer as PyKotor `_parse_int_value`: `0x` hex or decimal (sign allowed).
fn parse_hack_int(text: &str) -> Result<i64, String> {
    let t = text.trim();
    let (neg, body) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let n = if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16)
    } else {
        body.parse::<i64>()
    }
    .map_err(|_| format!("`{t}` is not an integer"))?;
    Ok(if neg { -n } else { n })
}

/// One `[HACKList]` file-section line (`_parse_ncs_hack_entries` and
/// `_create_modify_ncs_from_value`). The key is a hex or decimal offset; the
/// value is `StrRef#`, `2DAMEMORY#` or an integer, optionally `u8:`, `u16:` or
/// `u32:` prefixed (default `u16`). Returns the edit and an optional warning.
fn parse_hack_line(key: &str, value: &str) -> Result<(HackEdit, Option<String>), String> {
    let offset = u32::try_from(parse_hack_int(key)?)
        .map_err(|_| format!("offset `{key}` is not a valid file offset"))?;
    let (spec, body) = value.split_once(':').unwrap_or(("u16", value));
    let spec = spec.trim().to_ascii_lowercase();
    let body = body.trim();
    let lower = body.to_ascii_lowercase();
    let token = |prefix: &str| -> Result<u32, String> {
        let n = parse_hack_int(&body[prefix.len()..])?;
        u32::try_from(n).map_err(|_| format!("token number `{n}` is out of range"))
    };
    if lower.starts_with("strref") {
        let edit = HackEdit {
            offset,
            kind: HackKind::StrRef32,
            value: TokenValue::StrRef(token("strref")?),
        };
        return Ok((edit, None));
    }
    if lower.starts_with("2damemory") {
        let edit = HackEdit {
            offset,
            kind: HackKind::Memory2da32,
            value: TokenValue::Memory2da(token("2damemory")?),
        };
        return Ok((edit, None));
    }
    let (kind, warning) = match spec.as_str() {
        "u8" => (HackKind::Uint8, None),
        "u32" => (HackKind::Uint32, None),
        "u16" => (HackKind::Uint16, None),
        other => (
            HackKind::Uint16,
            Some(format!("unknown type `{other}`, writing 16 bits")),
        ),
    };
    let edit = HackEdit {
        offset,
        kind,
        value: TokenValue::Literal(parse_hack_int(body)?),
    };
    Ok((edit, warning))
}

/// `folder/file` with `.` folders dropped.
fn join_rel(folder: &str, file: &str) -> String {
    let folder = folder.trim();
    if folder.is_empty() || folder == "." {
        file.to_owned()
    } else {
        format!("{folder}/{file}")
    }
}

// ---------------------------------------------------------------- GFF values

/// `2DAMEMORY#=!FieldPath` / `2DAMEMORY#=2DAMEMORY#` at the top of a GFF file section.
fn gff_memory_top(file: &str, key: &str, n: &str, value: &str) -> Result<GffModifier, String> {
    let dst_token = token_id(n, key)?;
    if value.eq_ignore_ascii_case("!fieldpath") {
        return Ok(GffModifier::Memory2da {
            identifier: file.to_owned(),
            path: GffPath::default(),
            dst_token,
            src_token: None,
        });
    }
    if let Some(src) = strip_ci(value, "2damemory") {
        return Ok(GffModifier::Memory2da {
            identifier: file.to_owned(),
            path: GffPath::default(),
            dst_token,
            src_token: Some(token_id(src, value)?),
        });
    }
    Err(format!(
        "cannot parse '{key}={value}'; GFFList only supports 2DAMEMORY#=!FieldPath and 2DAMEMORY#=2DAMEMORY#"
    ))
}

/// `ConfigReader.field_value_from_memory`.
fn field_value_from_memory(raw: &str) -> Option<Result<FieldValue, String>> {
    if let Some(n) = strip_ci(raw, "strref") {
        return Some(token_id(n, raw).map(FieldValue::StrRef));
    }
    if let Some(n) = strip_ci(raw, "2damemory") {
        return Some(token_id(n, raw).map(FieldValue::Memory2da));
    }
    None
}

/// `ConfigReader.field_value_from_unknown` (the value of `path=value`).
pub fn field_value_from_unknown(raw: &str) -> Result<FieldValue, String> {
    if let Some(v) = field_value_from_memory(raw) {
        return v;
    }
    if let Some(i) = py_int(raw) {
        return Ok(FieldValue::Constant(GffConstant::Int(i)));
    }
    let normalized = raw.replace(',', ".");
    if let Some(f) = py_float(&normalized) {
        return Ok(FieldValue::Constant(GffConstant::Float(f)));
    }
    let pipes = raw.matches('|').count();
    if pipes == 0 {
        return Ok(FieldValue::Constant(GffConstant::String(crlf(raw))));
    }
    let comps: Option<Vec<f64>> = normalized.split('|').map(py_float).collect();
    let Some(comps) = comps else {
        return Ok(FieldValue::Constant(GffConstant::String(crlf(raw))));
    };
    match comps.as_slice() {
        [a, b, c] => Ok(FieldValue::Constant(GffConstant::Vector3([*a, *b, *c]))),
        [a, b, c, d] => Ok(FieldValue::Constant(GffConstant::Vector4([*a, *b, *c, *d]))),
        _ => Err(format!("cannot determine type/value from '{raw}'")),
    }
}

/// `ConfigReader.field_value_from_type` (the `Value=` of an `AddField`).
pub fn field_value_from_type(raw: &str, ft: GffFieldType) -> Result<FieldValue, String> {
    if let Some(v) = field_value_from_memory(raw) {
        return v;
    }
    let bad = || format!("could not parse '{raw}' as {ft:?}");
    let floats = |n: usize| -> Result<Vec<f64>, String> {
        let v: Option<Vec<f64>> = raw
            .split('|')
            .map(|a| py_float(&a.replace(',', ".")))
            .collect();
        v.filter(|v| v.len() == n).ok_or_else(bad)
    };
    let c = match ft {
        GffFieldType::ResRef => {
            if raw.chars().count() > 16 {
                return Err(format!("resref '{raw}' is longer than 16 characters"));
            }
            GffConstant::ResRef(raw.to_owned())
        }
        GffFieldType::ExoString => GffConstant::String(crlf(raw)),
        GffFieldType::Byte
        | GffFieldType::Char
        | GffFieldType::Word
        | GffFieldType::Short
        | GffFieldType::Dword
        | GffFieldType::Int
        | GffFieldType::Int64 => GffConstant::Int(py_int(raw).ok_or_else(bad)?),
        GffFieldType::Float | GffFieldType::Double => {
            GffConstant::Float(py_float(&raw.replace(',', ".")).ok_or_else(bad)?)
        }
        GffFieldType::Position => {
            let v = floats(3)?;
            GffConstant::Vector3([v[0], v[1], v[2]])
        }
        GffFieldType::Orientation => {
            let v = floats(4)?;
            GffConstant::Vector4([v[0], v[1], v[2], v[3]])
        }
        GffFieldType::Binary => GffConstant::Binary(parse_binary(raw).ok_or_else(bad)?),
        GffFieldType::ExoLocString | GffFieldType::Struct | GffFieldType::List => {
            return Err(format!("could not parse fieldtype {ft:?} from Value={raw}"));
        }
    };
    Ok(FieldValue::Constant(c))
}

/// HoloPatcher's `Binary` value: bit string, `0x` hex, or base64.
fn parse_binary(raw: &str) -> Option<Vec<u8>> {
    let t = raw.trim();
    if t.bytes().all(|b| b == b'0' || b == b'1') {
        return t
            .as_bytes()
            .chunks(8)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 2).ok())
            .collect();
    }
    if let Some(hex) = strip_ci(t, "0x") {
        let mut digits: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
        if digits.len() % 2 == 1 {
            digits.insert(0, '0');
        }
        return (0..digits.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(digits.get(i..i + 2)?, 16).ok())
            .collect();
    }
    base64_decode(t)
}

/// Lenient base64 (Python `base64.b64decode` without `validate`: characters
/// outside the alphabet are skipped).
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        Some(u32::from(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        }))
    }
    let body = text.split('=').next().unwrap_or("");
    let vals: Vec<u32> = body.bytes().filter_map(val).collect();
    if vals.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for chunk in vals.chunks(4) {
        let mut acc = 0u32;
        for (i, v) in chunk.iter().enumerate() {
            acc |= v << (18 - 6 * i);
        }
        let bytes = acc.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Some(out)
}

/// The `lang0` form of a key with a negative language number.
fn english_for_negative(key: &str) -> Option<String> {
    let lower = key.to_ascii_lowercase();
    if let Some(pos) = lower.find("(lang") {
        let number = lower[pos + 5..].strip_suffix(')')?;
        return (py_int(number)? < 0).then(|| format!("{}(lang0)", &key[..pos]));
    }
    (py_int(lower.strip_prefix("lang")?)? < 0).then(|| "lang0".to_owned())
}

/// `ConfigReader.modify_field_gff`.
fn modify_field_gff(identifier: &str, key: &str, raw: &str) -> Result<GffModifier, String> {
    let mut value = field_value_from_unknown(raw)?;
    let lower = key.to_ascii_lowercase();
    let mut key = key;
    if let Some(pos) = lower.find("(strref)") {
        value = FieldValue::Constant(GffConstant::LocString(LocStringDelta {
            stringref: Some(Box::new(value)),
            substrings: Vec::new(),
        }));
        key = &key[..pos];
    } else if let Some(pos) = lower.find("(lang") {
        let id = key
            .get(pos + 5..key.len().saturating_sub(1))
            .and_then(py_int)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("bad language id in '{key}'"))?;
        value = FieldValue::Constant(GffConstant::LocString(LocStringDelta {
            stringref: None,
            substrings: vec![(id, raw.to_owned())],
        }));
        key = &key[..pos];
    }
    Ok(GffModifier::ModifyField {
        identifier: identifier.to_owned(),
        path: GffPath::parse(key),
        value,
    })
}

/// `ConfigReader._get_addfield_value`.
fn addfield_value(
    dict: &mut Dict,
    ft: GffFieldType,
    identifier: &str,
) -> Result<FieldValue, String> {
    if let Some(raw) = dict.pop("Value") {
        return field_value_from_type(&raw, ft).map_err(|e| format!("[{identifier}]: {e}"));
    }
    match ft {
        GffFieldType::ExoLocString => {
            let raw = dict
                .pop("StrRef")
                .ok_or_else(|| format!("StrRef missing in [{identifier}]"))?;
            let stringref = match field_value_from_memory(&raw) {
                Some(v) => v?,
                None => FieldValue::Constant(GffConstant::Int(
                    py_int(&raw).ok_or_else(|| format!("StrRef={raw} is not an integer"))?,
                )),
            };
            let mut substrings = Vec::new();
            for (k, text) in &dict.0 {
                if let Some(n) = strip_ci(k, "lang") {
                    let id = py_int(n)
                        .and_then(|v| u32::try_from(v).ok())
                        .ok_or_else(|| format!("bad language key '{k}' in [{identifier}]"))?;
                    substrings.push((id, crlf(text)));
                }
            }
            Ok(FieldValue::Constant(GffConstant::LocString(
                LocStringDelta {
                    stringref: Some(Box::new(stringref)),
                    substrings,
                },
            )))
        }
        GffFieldType::List => Ok(FieldValue::Constant(GffConstant::EmptyList)),
        GffFieldType::Struct => {
            let raw = dict
                .pop("TypeId")
                .unwrap_or_else(|| "0".to_owned())
                .trim()
                .to_owned();
            match py_int(&raw) {
                Some(id) => u32::try_from(id)
                    .map(|id| FieldValue::Constant(GffConstant::Struct(id)))
                    .map_err(|_| format!("TypeId={raw} out of range in [{identifier}]")),
                None if raw.eq_ignore_ascii_case("listindex") => Ok(FieldValue::ListIndex),
                None => Err(format!(
                    "invalid TypeId '{raw}' in [{identifier}]; expected an integer or ListIndex"
                )),
            }
        }
        _ => Err(format!("no Value for FieldType {ft:?} in [{identifier}]")),
    }
}

// ---------------------------------------------------------------- 2DA

/// `ConfigReader.discern_2da`.
fn discern_2da(key: &str, identifier: &str, mut d: Dict) -> Result<TwoDaModifier, String> {
    let id = identifier.to_owned();
    if starts_ci(key, "changerow") {
        let target = target_2da(&mut d)?;
        let (cells, store_2da, store_tlk) = cells_2da(&d)?;
        Ok(TwoDaModifier::ChangeRow {
            identifier: id,
            target,
            cells,
            store_2da,
            store_tlk,
        })
    } else if starts_ci(key, "addrow") {
        let exclusive_column = d.pop("ExclusiveColumn");
        let row_label = row_label_2da(&mut d);
        let (cells, store_2da, store_tlk) = cells_2da(&d)?;
        Ok(TwoDaModifier::AddRow {
            identifier: id,
            exclusive_column,
            row_label,
            cells,
            store_2da,
            store_tlk,
        })
    } else if starts_ci(key, "copyrow") {
        let target = target_2da(&mut d)?;
        let exclusive_column = d.pop("ExclusiveColumn");
        let row_label = row_label_2da(&mut d);
        let (cells, store_2da, store_tlk) = cells_2da(&d)?;
        Ok(TwoDaModifier::CopyRow {
            identifier: id,
            target,
            exclusive_column,
            row_label,
            cells,
            store_2da,
            store_tlk,
        })
    } else if starts_ci(key, "addcolumn") {
        let header = d.pop("ColumnLabel").ok_or("missing 'ColumnLabel'")?;
        let default = d.pop("DefaultValue").ok_or("missing 'DefaultValue'")?;
        let default = if default == "****" {
            String::new()
        } else {
            default
        };
        let mut index_insert = Vec::new();
        let mut label_insert = Vec::new();
        let mut store_2da = Vec::new();
        for (k, v) in &d.0 {
            let value = if let Some(n) = strip_ci(v, "2damemory") {
                RowValue::Memory2da(token_id(n, v)?)
            } else if let Some(n) = strip_ci(v, "strref") {
                RowValue::StrRef(token_id(n, v)?)
            } else {
                RowValue::Constant(v.clone())
            };
            if let Some(n) = strip_ci(k, "i") {
                let index = py_int(n)
                    .and_then(|i| u64::try_from(i).ok())
                    .ok_or_else(|| format!("bad row index key '{k}'"))?;
                upsert(&mut index_insert, index, value);
            } else if let Some(label) = strip_ci(k, "l") {
                upsert(&mut label_insert, label.to_owned(), value);
            } else if let Some(n) = strip_ci(k, "2damemory") {
                upsert(&mut store_2da, token_id(n, k)?, v.clone());
            }
        }
        Ok(TwoDaModifier::AddColumn {
            identifier: id,
            header,
            default,
            index_insert,
            label_insert,
            store_2da,
        })
    } else {
        Err(format!(
            "could not parse key '{key}={identifier}'; expecting ChangeRow, AddColumn, AddRow or CopyRow"
        ))
    }
}

/// Inserts or replaces by key, keeping the first position (a Python dict).
fn upsert<K: PartialEq, V>(list: &mut Vec<(K, V)>, key: K, value: V) {
    if let Some(slot) = list.iter_mut().find(|(k, _)| *k == key) {
        slot.1 = value;
    } else {
        list.push((key, value));
    }
}

/// `ConfigReader.target_2da`.
fn target_2da(d: &mut Dict) -> Result<RowTarget, String> {
    let (kind, key) = if d.contains("RowIndex") {
        (RowTargetKind::RowIndex, "RowIndex")
    } else if d.contains("RowLabel") {
        (RowTargetKind::RowLabel, "RowLabel")
    } else if d.contains("LabelIndex") {
        (RowTargetKind::LabelColumn, "LabelIndex")
    } else {
        return Err("no line set to be modified (RowIndex, RowLabel or LabelIndex)".into());
    };
    let raw = d.pop(key).unwrap_or_default();
    let value = if let Some(n) = strip_ci(&raw, "strref").filter(|n| ascii_digits(n)) {
        RowTargetValue::StrRef(token_id(n, &raw)?)
    } else if let Some(n) = strip_ci(&raw, "2damemory").filter(|n| ascii_digits(n)) {
        RowTargetValue::Memory2da(token_id(n, &raw)?)
    } else if kind == RowTargetKind::RowIndex {
        RowTargetValue::Index(
            py_int(&raw).ok_or_else(|| format!("RowIndex={raw} is not an integer"))?,
        )
    } else {
        RowTargetValue::Text(raw)
    };
    Ok(RowTarget { kind, value })
}

/// `ConfigReader.row_label_2da` (both keys are popped; `RowLabel` wins).
fn row_label_2da(d: &mut Dict) -> Option<String> {
    let new_label = d.pop("NewRowLabel");
    d.pop("RowLabel").or(new_label)
}

type Cells = (
    Vec<(String, RowValue)>,
    Vec<(u32, RowValue)>,
    Vec<(u32, RowValue)>,
);

/// `ConfigReader.cells_2da`, quirks included: a `StrRef#=` store is only
/// recognised with a lowercase `strref` key, as in PyKotor.
fn cells_2da(d: &Dict) -> Result<Cells, String> {
    let mut cells = Vec::new();
    let mut store_2da = Vec::new();
    let mut store_tlk = Vec::new();
    for (modifier, value) in &d.0 {
        let lower_mod = modifier.trim().to_ascii_lowercase();
        let lower_val = value.to_ascii_lowercase();
        let store_2da_id = strip_ci(modifier, "2damemory").filter(|n| ascii_digits(n));
        let store_tlk_id = modifier.strip_prefix("strref").filter(|n| ascii_digits(n));
        let is_row_label = lower_mod == "rowlabel" || lower_mod == "newrowlabel";
        let row_value = if let Some(n) = strip_ci(value, "2damemory") {
            RowValue::Memory2da(token_id(n, value)?)
        } else if let Some(n) = strip_ci(value, "strref") {
            RowValue::StrRef(token_id(n, value)?)
        } else if lower_val == "high()" {
            RowValue::High((modifier != "rowlabel").then(|| modifier.clone()))
        } else if lower_val == "rowindex" {
            RowValue::RowIndex
        } else if lower_val == "rowlabel" {
            RowValue::RowLabel
        } else if store_2da_id.is_some() || store_tlk_id.is_some() {
            RowValue::RowCell(value.clone())
        } else if value == "****" {
            RowValue::Constant(String::new())
        } else {
            RowValue::Constant(value.clone())
        };
        if let Some(n) = store_2da_id {
            upsert(&mut store_2da, token_id(n, modifier)?, row_value);
        } else if let Some(n) = store_tlk_id {
            upsert(&mut store_tlk, token_id(n, modifier)?, row_value);
        } else if !is_row_label {
            upsert(&mut cells, modifier.clone(), row_value);
        }
    }
    Ok((cells, store_2da, store_tlk))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn read(text: &str) -> PatcherConfig {
        read_config(&Ini::parse_patcher_str(text))
    }

    #[test]
    fn settings_and_install_list() {
        let c = read(
            "[Settings]\nWindowCaption=Mod\nLookupGameNumber=1\nRequired=a.2da, b.2da\nRequiredMsg=need it\nBogus=1\n\
             [InstallList]\ninstall_folder0=Override\ninstall_folder1=Modules\\tar_m02aa.mod\n\
             [install_folder0]\n!SourceFolder=tex\nFile0=a.tga\nReplace0=b.tga\n\
             [install_folder1]\nFile0=x.dlg\n\
             [b.tga]\n!SaveAs=c.tga\n!OverrideType=rename\n!Weird=1\n",
        );
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        assert_eq!(c.settings.window_caption, "Mod");
        assert_eq!(c.settings.game_number, Some(1));
        assert_eq!(
            c.settings.required,
            [requirement(&["a.2da", "b.2da"], Some("need it"))]
        );
        assert_eq!(c.install_list.len(), 3);
        let a = &c.install_list[0].target;
        assert_eq!(
            (
                a.sourcefile.as_str(),
                a.replace_file,
                a.sourcefolder.as_str()
            ),
            ("a.tga", false, "tex")
        );
        assert!(a.skip_if_not_replace);
        let b = &c.install_list[1].target;
        assert!(b.replace_file);
        assert_eq!(b.saveas, "c.tga");
        assert_eq!(b.destination, "Override");
        assert_eq!(b.override_type, OverrideType::Rename);
        assert_eq!(
            c.install_list[2].target.destination,
            "Modules\\tar_m02aa.mod"
        );
        assert!(c.warnings.iter().any(|w| w.contains("Bogus")));
        assert!(c.warnings.iter().any(|w| w.contains("!Weird")));
    }

    fn requirement(files: &[&str], message: Option<&str>) -> Requirement {
        Requirement {
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            message: message.map(str::to_owned),
        }
    }

    #[test]
    fn a_required_message_without_a_file_is_a_warning() {
        for ini in [
            "[Settings]\nRequiredMsg=Install the base mod.\n",
            "[Settings]\nRequired=\nRequiredMsg=Install the base mod.\n",
        ] {
            let c = read(ini);
            assert!(c.errors.is_empty(), "{:?}", c.errors);
            assert!(c.settings.required.is_empty());
            assert_eq!(c.warnings.len(), 1, "{:?}", c.warnings);
            assert!(c.warnings[0].contains("RequiredMsg"));
        }
        // The blank pair an editor leaves behind says nothing at all.
        let c = read("[Settings]\nRequired=\nRequiredMsg=\n");
        assert!(c.errors.is_empty() && c.warnings.is_empty());
        assert!(c.settings.required.is_empty());
    }

    #[test]
    fn a_required_file_without_a_message_is_still_required() {
        let c = read("[Settings]\nRequired=a.2da,\nRequired1=b.2da\nRequiredMsg1=\n");
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        assert_eq!(
            c.settings.required,
            [requirement(&["a.2da"], None), requirement(&["b.2da"], None)]
        );
    }

    #[test]
    fn required_files_and_messages_pair_by_number() {
        // Listed out of order, with a stray message that no file has.
        let c = read(
            "[Settings]\nRequiredMsg=stray\nRequiredMsg2=two\nRequired1=one.2da\n\
             Required2=two.2da\nREQUIREDMSG1=one\n",
        );
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        assert_eq!(
            c.settings.required,
            [
                requirement(&["one.2da"], Some("one")),
                requirement(&["two.2da"], Some("two")),
            ]
        );
        assert_eq!(c.warnings.len(), 1, "{:?}", c.warnings);
        // As many messages as files, but of other numbers.
        let c = read("[Settings]\nRequired1=one.2da\nRequiredMsg2=two\n");
        assert_eq!(c.settings.required, [requirement(&["one.2da"], None)]);
        assert_eq!(c.warnings.len(), 1, "{:?}", c.warnings);
    }

    #[test]
    fn a_required_key_with_a_malformed_number_is_an_error() {
        for key in ["Requiredx", "RequiredMsgx", "Required 1"] {
            let c = read(&format!("[Settings]\n{key}=a.2da\n"));
            assert_eq!(c.errors.len(), 1, "{key}: {:?}", c.errors);
        }
    }

    #[test]
    fn tlk_list_forms() {
        let c = read(
            "[TLKList]\nStrRef0=0\nStrRef1=1\nAppendFile0=other.tlk\nReplaceFile0=fix.tlk\n12\\Text=Hello\n12\\Sound=vo_x\n\
             [other.tlk]\n5=2\nStrRef6=StrRef3\n[fix.tlk]\n100=0\n",
        );
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        let t = c.tlk.expect("tlk");
        assert_eq!(t.target.saveas, "dialog.tlk");
        assert_eq!(t.target.destination, ".");
        let m: Vec<_> = t
            .modifiers
            .iter()
            .map(|m| {
                (
                    m.token_id,
                    m.mod_index,
                    m.is_replacement,
                    m.source_tlk.clone(),
                )
            })
            .collect();
        assert_eq!(
            m,
            [
                (0, 0, false, Some("append.tlk".into())),
                (1, 1, false, Some("append.tlk".into())),
                (5, 2, false, Some("other.tlk".into())),
                (6, 3, false, Some("other.tlk".into())),
                (100, 0, true, Some("fix.tlk".into())),
                (12, 12, true, None),
                (12, 12, true, None),
            ]
        );
        assert_eq!(t.modifiers[5].text, "Hello");
        assert_eq!(t.modifiers[6].sound, "vo_x");
    }

    #[test]
    fn tlk_errors_are_collected() {
        let c = read("[TLKList]\nStrRefX=1\nFoo=2\n3\\Bogus=x\nAppendFile0=missing\n");
        assert_eq!(c.errors.len(), 4, "{:?}", c.errors);
        assert!(c.tlk.is_none());
    }

    #[test]
    fn twoda_list_is_typed() {
        let c = read(
            "[2DAList]\nTable0=spells.2da\n[spells.2da]\nChangeRow0=cr\nAddRow0=ar\nCopyRow0=cp\nAddColumn0=ac\n\
             [cr]\nRowIndex=5\nname=StrRef3\n2DAMEMORY1=RowIndex\nimpactscript=****\n\
             [ar]\nExclusiveColumn=label\nRowLabel=high()\nlabel=NEW\nid=high()\n2DAMEMORY2=id\nstrref4=name\nStrRef5=x\n\
             [cp]\nLabelIndex=2DAMEMORY1\nNewRowLabel=x\nforcepoints=2DAMEMORY2\n\
             [ac]\nColumnLabel=newcol\nDefaultValue=****\nI0=1\nLfoo=StrRef0\n2DAMEMORY7=I0\n",
        );
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        let mods = &c.twoda[0];
        assert_eq!(mods.target.sourcefile, "spells.2da");
        assert_eq!(mods.modifiers.len(), 4);
        match &mods.modifiers[0] {
            TwoDaModifier::ChangeRow {
                target,
                cells,
                store_2da,
                ..
            } => {
                assert_eq!(target.value, RowTargetValue::Index(5));
                assert_eq!(cells[0], ("name".into(), RowValue::StrRef(3)));
                assert_eq!(
                    cells[1],
                    ("impactscript".into(), RowValue::Constant(String::new()))
                );
                assert_eq!(store_2da[0], (1, RowValue::RowIndex));
            }
            other => panic!("{other:?}"),
        }
        match &mods.modifiers[1] {
            TwoDaModifier::AddRow {
                exclusive_column,
                row_label,
                cells,
                store_2da,
                store_tlk,
                ..
            } => {
                assert_eq!(exclusive_column.as_deref(), Some("label"));
                assert_eq!(row_label.as_deref(), Some("high()"));
                assert!(cells.contains(&("id".into(), RowValue::High(Some("id".into())))));
                assert_eq!(store_2da[0], (2, RowValue::RowCell("id".into())));
                assert_eq!(store_tlk[0], (4, RowValue::RowCell("name".into())));
                // PyKotor only recognises lowercase `strref` stores.
                assert!(cells.contains(&("StrRef5".into(), RowValue::Constant("x".into()))));
            }
            other => panic!("{other:?}"),
        }
        match &mods.modifiers[2] {
            TwoDaModifier::CopyRow {
                target,
                row_label,
                cells,
                ..
            } => {
                assert_eq!(target.kind, RowTargetKind::LabelColumn);
                assert_eq!(target.value, RowTargetValue::Memory2da(1));
                assert_eq!(row_label.as_deref(), Some("x"));
                assert_eq!(cells[0], ("forcepoints".into(), RowValue::Memory2da(2)));
            }
            other => panic!("{other:?}"),
        }
        match &mods.modifiers[3] {
            TwoDaModifier::AddColumn {
                header,
                default,
                index_insert,
                label_insert,
                store_2da,
                ..
            } => {
                assert_eq!(header, "newcol");
                assert_eq!(default, "");
                assert_eq!(index_insert[0], (0, RowValue::Constant("1".into())));
                assert_eq!(label_insert[0], ("foo".into(), RowValue::StrRef(0)));
                assert_eq!(store_2da[0], (7, "I0".into()));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn twoda_without_target_is_an_error() {
        let c = read("[2DAList]\nT=a.2da\n[a.2da]\nChangeRow0=x\n[x]\nfoo=1\n");
        assert_eq!(c.errors.len(), 1);
    }

    /// The substrings of the only modifier of the only GFF file.
    fn only_substrings(c: &PatcherConfig) -> Vec<(u32, String)> {
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        assert_eq!(c.gff[0].modifiers.len(), 1);
        match &c.gff[0].modifiers[0] {
            GffModifier::ModifyField {
                value: FieldValue::Constant(GffConstant::LocString(d)),
                ..
            }
            | GffModifier::AddField {
                value: FieldValue::Constant(GffConstant::LocString(d)),
                ..
            } => d.substrings.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_negative_language_is_english_with_a_warning() {
        let english = [(0, "Hi".to_owned())];
        for (ini, warnings) in [
            ("Desc(lang-1)=Hi\n", 1),
            ("Desc(LANG-2)=Hi\n", 1),
            // Text given as English wins, wherever it stands.
            ("Desc(lang0)=Hi\nDesc(lang-1)=no\n", 1),
            ("Desc(lang-1)=no\nDesc(lang0)=Hi\n", 1),
            ("Desc(lang0)=Hi\n", 0),
            (
                "AddField0=f\n[f]\nFieldType=ExoLocString\nLabel=Desc\nStrRef=-1\nlang-1=Hi\n",
                1,
            ),
            (
                "AddField0=f\n[f]\nFieldType=ExoLocString\nLabel=Desc\nStrRef=-1\nlang-1=no\nlang0=Hi\n",
                1,
            ),
        ] {
            let c = read(&format!(
                "[Settings]\n[GFFList]\nFile0=a.uti\n[a.uti]\n{ini}"
            ));
            assert_eq!(only_substrings(&c), english, "{ini}");
            assert_eq!(c.warnings.len(), warnings, "{ini}: {:?}", c.warnings);
        }
        // One field's English text does not silence another field's.
        let c = read("[GFFList]\nFile0=a.uti\n[a.uti]\nName(lang0)=A\nDesc(lang-1)=B\n");
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        assert_eq!(c.gff[0].modifiers.len(), 2);
    }

    #[test]
    fn a_language_that_is_no_number_is_an_error() {
        for key in ["Desc(langx)", "Desc(lang)", "Desc(lang4294967296)"] {
            let c = read(&format!("[GFFList]\nFile0=a.uti\n[a.uti]\n{key}=Hi\n"));
            assert_eq!(c.errors.len(), 1, "{key}: {:?}", c.errors);
        }
    }

    #[test]
    fn gff_list_is_typed() {
        let c = read(
            "[GFFList]\nFile0=a.utc\nReplace0=b.dlg\n[a.utc]\n!Destination=Modules\\x.mod\n\
             Tag=new_tag\nHitPoints=12\nX=1,5\nPos=1|2|3\nFirstName(strref)=StrRef2\nLastName(lang3)=Smith\n\
             2DAMEMORY4=!FieldPath\nAddField0=af\n\
             [b.dlg]\nAddField0=entry\n\
             [af]\nFieldType=ExoLocString\nLabel=Desc\nStrRef=-1\nlang0=Hi<#LF#>there\n\
             [entry]\nFieldType=Struct\nPath=EntryList\nLabel=\nTypeId=ListIndex\n2DAMEMORY5=ListIndex\nAddField0=text\n\
             [text]\nFieldType=ExoString\nLabel=Speaker\nValue=2DAMEMORY4\n2DAMEMORY6=!FieldPath\n",
        );
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        let a = &c.gff[0];
        assert_eq!(a.target.destination, "Modules\\x.mod");
        assert!(!a.target.replace_file);
        assert!(c.gff[1].target.replace_file);
        let m = &a.modifiers;
        assert!(
            matches!(&m[0], GffModifier::ModifyField { path, value: FieldValue::Constant(GffConstant::String(s)), .. } if path.0 == ["Tag"] && s == "new_tag")
        );
        assert!(matches!(
            &m[1],
            GffModifier::ModifyField {
                value: FieldValue::Constant(GffConstant::Int(12)),
                ..
            }
        ));
        assert!(
            matches!(&m[2], GffModifier::ModifyField { value: FieldValue::Constant(GffConstant::Float(f)), .. } if (*f - 1.5).abs() < 1e-9)
        );
        assert!(matches!(
            &m[3],
            GffModifier::ModifyField {
                value: FieldValue::Constant(GffConstant::Vector3(_)),
                ..
            }
        ));
        match &m[4] {
            GffModifier::ModifyField {
                path,
                value: FieldValue::Constant(GffConstant::LocString(d)),
                ..
            } => {
                assert_eq!(path.0, ["FirstName"]);
                assert_eq!(d.stringref.as_deref(), Some(&FieldValue::StrRef(2)));
            }
            other => panic!("{other:?}"),
        }
        match &m[5] {
            GffModifier::ModifyField {
                path,
                value: FieldValue::Constant(GffConstant::LocString(d)),
                ..
            } => {
                assert_eq!(path.0, ["LastName"]);
                assert_eq!(d.substrings, [(3, "Smith".to_owned())]);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            &m[6],
            GffModifier::Memory2da {
                dst_token: 4,
                src_token: None,
                ..
            }
        ));
        match &m[7] {
            GffModifier::AddField {
                label,
                field_type: GffFieldType::ExoLocString,
                value: FieldValue::Constant(GffConstant::LocString(d)),
                ..
            } => {
                assert_eq!(label, "Desc");
                assert_eq!(d.substrings, [(0, "Hi\nthere".to_owned())]);
            }
            other => panic!("{other:?}"),
        }
        match &c.gff[1].modifiers[0] {
            GffModifier::AddStructToList {
                path,
                value,
                index_to_token,
                modifiers,
                ..
            } => {
                assert_eq!(path.0, ["EntryList", GffPath::INDEX_IN_LIST]);
                assert_eq!(value, &FieldValue::ListIndex);
                assert_eq!(*index_to_token, Some(5));
                match &modifiers[0] {
                    GffModifier::AddField {
                        label,
                        path,
                        value,
                        modifiers,
                        ..
                    } => {
                        assert_eq!(label, "Speaker");
                        assert_eq!(path.0, ["EntryList", GffPath::INDEX_IN_LIST]);
                        assert_eq!(value, &FieldValue::Memory2da(4));
                        assert!(
                            matches!(&modifiers[0], GffModifier::Memory2da { dst_token: 6, path, .. } if path.0 == ["EntryList", GffPath::INDEX_IN_LIST, "Speaker"])
                        );
                    }
                    other => panic!("{other:?}"),
                }
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn addfield_cycle_is_an_error_not_a_crash() {
        let c = read(
            "[GFFList]\nF=a.utc\n[a.utc]\nAddField0=loop\n[loop]\nFieldType=Struct\nLabel=S\nAddField0=loop\n",
        );
        assert_eq!(c.errors.len(), 1, "{:?}", c.errors);
    }

    #[test]
    fn ssf_compile_and_hack() {
        let c = read(
            "[SSFList]\nFile0=a.ssf\nReplace0=b.ssf\n[a.ssf]\nBattlecry 1=StrRef0\ndeath=-1\nPoisoned=2DAMEMORY3\n[b.ssf]\nSearch=5\n\
             [CompileList]\nFile0=k_x.nss\n[HACKList]\nFile0=k_y.ncs\n[k_y.ncs]\n0x10=5\n",
        );
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        let a = &c.ssf[0];
        assert!(!a.target.replace_file && c.ssf[1].target.replace_file);
        assert_eq!(a.modifiers[0].slot, 0);
        assert_eq!(a.modifiers[0].value, TokenValue::StrRef(0));
        assert_eq!(a.modifiers[1].slot, 15);
        assert_eq!(a.modifiers[1].value, TokenValue::Literal(-1));
        assert_eq!(a.modifiers[2].value, TokenValue::Memory2da(3));

        assert_eq!(c.hack.len(), 1);
        assert_eq!(c.compile.len(), 1);
        assert_eq!(
            c.hack[0].edits,
            [HackEdit {
                offset: 0x10,
                kind: HackKind::Uint16,
                value: TokenValue::Literal(5)
            }]
        );
    }

    #[test]
    fn binary_values() {
        assert_eq!(parse_binary("0000000111111111"), Some(vec![1, 255]));
        assert_eq!(parse_binary("0xABC"), Some(vec![0x0A, 0xBC]));
        assert_eq!(base64_decode("aGVsbG8="), Some(b"hello".to_vec()));
        assert_eq!(base64_decode("aGk"), Some(b"hi".to_vec()));
    }

    #[test]
    fn orphans_are_noted() {
        let c = read("[Settings]\n[Lonely]\na=1\n");
        assert!(c.notes.iter().any(|n| n.contains("Lonely")));
    }

    proptest! {
        #[test]
        fn arbitrary_ini_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
            let _ = read_config_bytes(&bytes);
        }

        #[test]
        fn structured_ini_never_panics(
            lines in proptest::collection::vec(
                prop_oneof![
                    Just("[Settings]".to_owned()),
                    Just("[TLKList]".to_owned()),
                    Just("[InstallList]".to_owned()),
                    Just("[2DAList]".to_owned()),
                    Just("[GFFList]".to_owned()),
                    Just("[SSFList]".to_owned()),
                    Just("[a]".to_owned()),
                    Just("[b]".to_owned()),
                    "[A-Za-z0-9!#\\\\/()|.,_ -]{0,12}=[A-Za-z0-9!#\\\\/()|.,*_ -]{0,12}",
                    prop_oneof![
                        Just("File0=a"), Just("AddField0=a"), Just("AddField1=b"),
                        Just("ChangeRow0=a"), Just("AddRow0=b"), Just("AddColumn0=a"),
                        Just("CopyRow0=b"), Just("FieldType=Struct"), Just("Label="),
                        Just("RowIndex=2DAMEMORY1"), Just("StrRef0=1"), Just("AppendFile0=a"),
                        Just("2DAMEMORY1=!FieldPath"), Just("Value=StrRef9"), Just("T=b"),
                    ].prop_map(str::to_owned),
                ],
                0..60,
            )
        ) {
            let text = lines.join("\n");
            let c = read(&text);

            let _ = c.operation_count();
        }
    }
}

#[cfg(test)]
mod hack_tests {
    use super::*;

    fn edit(key: &str, value: &str) -> Result<HackEdit, String> {
        parse_hack_line(key, value).map(|(e, _)| e)
    }

    #[test]
    fn hack_lines_parse_as_pykotor() {
        let e = edit("0x1A", "StrRef5").unwrap();
        assert_eq!(
            (e.offset, e.kind, e.value),
            (26, HackKind::StrRef32, TokenValue::StrRef(5))
        );
        let e = edit("26", "2damemory03").unwrap();
        assert_eq!(
            (e.kind, e.value),
            (HackKind::Memory2da32, TokenValue::Memory2da(3))
        );
        assert_eq!(edit("0", "u8:7").unwrap().kind, HackKind::Uint8);
        assert_eq!(
            edit("0", "u32:0x10").unwrap().value,
            TokenValue::Literal(16)
        );
        assert_eq!(edit("0", "9").unwrap().kind, HackKind::Uint16);
        let (e, w) = parse_hack_line("0", "q9:1").unwrap();
        assert_eq!(e.kind, HackKind::Uint16);
        assert!(w.is_some());
    }

    #[test]
    fn bad_hack_lines_are_errors() {
        for (k, v) in [
            ("zz", "1"),
            ("-1", "1"),
            ("99999999999", "1"),
            ("0", "x"),
            ("0", "StrRef"),
            ("0", "StrRef-1"),
            ("0", ""),
        ] {
            assert!(edit(k, v).is_err(), "{k}={v}");
        }
        let c = read_config(&Ini::parse_patcher_str(
            "[HACKList]
File0=a.ncs
[a.ncs]
nope=1
",
        ));
        assert_eq!(c.errors.len(), 1, "{:?}", c.errors);
    }

    proptest::proptest! {
        #[test]
        fn hack_lines_never_panic(k in ".{0,12}", v in ".{0,16}") {
            let _ = parse_hack_line(&k, &v);
        }
    }
}
