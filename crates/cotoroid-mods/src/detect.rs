// SPDX-License-Identifier: GPL-3.0-or-later

//! Recognising what a mod is (design: "Recognising what a mod is").
//!
//! [`detect`] reads an extracted (or plain-folder) tree and returns a
//! [`Detection`]: the [`ModKind`], the options the owner may choose between and
//! the readmes. All paths in the result are relative to the tree top and use
//! `/`. Option ids are stable strings: a namespace id, or a group folder path
//! relative to the effective root.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ini::Ini;

/// Extensions of KotOR resource files a loose mod may carry (lowercase).
pub const CONTENT_EXTENSIONS: &[&str] = &[
    "tpc", "tga", "txi", "dds", "mdl", "mdx", "wok", "pwk", "dwk", "2da", "dlg", "utc", "uti",
    "utp", "utd", "ute", "utm", "uts", "utt", "utw", "utr", "git", "are", "ifo", "lyt", "vis",
    "ncs", "nss", "ssf", "tlk", "lip", "wav", "mp3", "bik", "mod", "erf", "rim", "jrl", "fac",
    "gui", "ltr", "pth", "bwm", "ndb", "itp", "bic", "cut", "gff", "res", "col", "dft", "plt",
    "mtr", "ics", "gic", "gam",
];

/// Extensions of documents; never game content.
const README_EXTENSIONS: &[&str] = &["txt", "md", "rtf"];

/// Folder names that mark a game folder inside a mod.
const MARKER_FOLDERS: &[&str] = &["override", "streamwaves", "streamvoice", "modules"];

/// Voice-over folder names of the two games (`GameTraits::voice_dir`).
pub(crate) const VOICE_FOLDERS: &[&str] = &["streamwaves", "streamvoice"];

/// True for a folder that stands for a game folder: an exact marker name, or
/// any name with "override" as a word ("FOR OVERRIDE", "Override files",
/// "move_to_override"), which authors use for the folder to copy.
fn is_marker(folder: &str) -> bool {
    MARKER_FOLDERS
        .iter()
        .any(|m| folder.eq_ignore_ascii_case(m))
        || folder
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w.eq_ignore_ascii_case("override"))
}

/// Where a loose file goes in a game folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    /// The game root (`dialog.tlk`).
    GameRoot,
    /// The game's voice-over folder: `streamwaves/`, `streamvoice/` in KotOR II.
    StreamWaves,
    /// `modules/`.
    Modules,
    /// `override/`.
    Override,
}

/// One content file of a loose mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentFile {
    /// Path relative to the tree top.
    pub path: String,
    /// Where it is installed.
    pub dest: Destination,
}

/// A set of loose files that is switched on or off together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LooseGroup {
    /// The folder path relative to the effective root; empty for the always-on
    /// group of files at the root.
    pub id: String,
    /// Its files, sorted by path.
    pub files: Vec<ContentFile>,
}

/// One TSLPatcher namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Namespace {
    /// The namespace section name; also the option id.
    pub id: String,
    /// Display name (`Name`, else the id).
    pub name: String,
    /// `Description` (may be empty).
    pub description: String,
    /// The changes ini, relative to the tree top.
    pub ini: String,
    /// The info file (`InfoName`), when given.
    pub info: Option<String>,
    /// The data folder, relative to the tree top.
    pub data_path: String,
}

/// What a mod is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModKind {
    /// A TSLPatcher/HoloPatcher mod.
    Patcher {
        /// The `tslpatchdata` folder, relative to the tree top.
        patch_dir: String,
        /// True for a lone `changes.ini` (one implicit option, `namespaces` has one entry).
        single: bool,
        /// `[Settings] WindowCaption` of a lone `changes.ini`.
        window_caption: Option<String>,
        /// The namespaces in listed order.
        namespaces: Vec<Namespace>,
    },
    /// Loose game files.
    Loose {
        /// The file groups, root group first.
        groups: Vec<LooseGroup>,
    },
    /// Not recognised; refused with a reason.
    Unknown {
        /// Why.
        reason: String,
    },
}

impl ModKind {
    /// A short label for tables.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Patcher { single: true, .. } => "patcher",
            Self::Patcher { .. } => "patcher-multi",
            Self::Loose { groups } => {
                if groups.iter().filter(|g| !g.id.is_empty()).count() == 0 {
                    "loose"
                } else {
                    "loose-groups"
                }
            }
            Self::Unknown { .. } => "unknown",
        }
    }
}

/// One choice the owner can make for a mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModOption {
    /// Stable id stored in the mod list.
    pub id: String,
    /// Display label.
    pub label: String,
    /// Longer text (may be empty).
    pub description: String,
    /// Whether it is on for a newly found mod.
    pub default_on: bool,
    /// Options sharing an `exclusive_group` are radio choices: exactly one
    /// must be chosen. `None` is an independent checkbox.
    pub exclusive_group: Option<String>,
}

/// The result of detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detection {
    /// The effective root after wrapper folders were stripped, relative to the
    /// tree top (empty when nothing was stripped).
    pub root: String,
    /// What the mod is.
    pub kind: ModKind,
    /// What the owner can choose.
    pub options: Vec<ModOption>,
    /// Readme paths relative to the tree top, sorted.
    pub readmes: Vec<String>,
}

impl Detection {
    fn unknown(root: String, reason: impl Into<String>, readmes: Vec<String>) -> Self {
        Self {
            root,
            kind: ModKind::Unknown {
                reason: reason.into(),
            },
            options: Vec::new(),
            readmes,
        }
    }
}

/// Detection errors.
#[derive(Debug, thiserror::Error)]
pub enum DetectError {
    /// An I/O error.
    #[error("{context}: {source}")]
    Io {
        /// What was being done.
        context: String,
        /// The error.
        #[source]
        source: std::io::Error,
    },
}

fn is_link(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

/// All files under `top` as `/`-joined relative paths, sorted. Links are skipped.
pub(crate) fn walk_files(top: &Path) -> Result<Vec<String>, DetectError> {
    let io = |context: String| move |source| DetectError::Io { context, source };
    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(top.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let rd = fs::read_dir(&dir).map_err(io(format!("cannot read {}", dir.display())))?;
        for entry in rd {
            let entry = entry.map_err(io(format!("cannot read {}", dir.display())))?;
            let meta = fs::symlink_metadata(entry.path())
                .map_err(io(format!("cannot stat {}", entry.path().display())))?;
            if is_link(&meta) {
                continue;
            }
            let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if meta.is_dir() {
                stack.push((entry.path(), format!("{rel}/")));
            } else if meta.is_file() {
                out.push(rel);
            }
        }
    }
    out.sort();
    Ok(out)
}

fn ext_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_content(path: &str) -> bool {
    let ext = ext_of(file_name(path));
    CONTENT_EXTENSIONS.contains(&ext.as_str())
}

fn is_readme(path: &str) -> bool {
    README_EXTENSIONS.contains(&ext_of(file_name(path)).as_str())
}

fn components(path: &str) -> Vec<&str> {
    path.split('/').collect()
}

fn under_tslpatchdata(path: &str) -> bool {
    let parts = components(path);
    parts[..parts.len() - 1]
        .iter()
        .any(|c| c.eq_ignore_ascii_case("tslpatchdata"))
}

/// Strips single wrapper folders. Returns the effective root (without a
/// trailing slash).
fn strip_wrappers(files: &[String]) -> String {
    let mut root = String::new();
    loop {
        let prefix = if root.is_empty() {
            String::new()
        } else {
            format!("{root}/")
        };
        let mut dirs: BTreeSet<&str> = BTreeSet::new();
        let mut has_game_file = false;
        for f in files {
            let Some(rest) = f.strip_prefix(&prefix) else {
                continue;
            };
            match rest.split_once('/') {
                Some((dir, _)) => {
                    dirs.insert(dir);
                }
                None => has_game_file |= is_content(rest),
            }
        }
        let mut it = dirs.into_iter();
        match (it.next(), it.next()) {
            (Some(dir), None)
                if !has_game_file
                    && !is_marker(dir)
                    && !dir.eq_ignore_ascii_case("tslpatchdata") =>
            {
                root = format!("{prefix}{dir}");
            }
            _ => return root,
        }
    }
}

fn destination(path: &str) -> Destination {
    let name = file_name(path).to_ascii_lowercase();
    if name == "dialog.tlk" {
        return Destination::GameRoot;
    }
    let ext = ext_of(&name);
    let parts = components(path);
    let in_streamwaves = parts[..parts.len() - 1]
        .iter()
        .any(|c| VOICE_FOLDERS.iter().any(|v| c.eq_ignore_ascii_case(v)));
    // KotOR II ships voice-over as `.mp3` too.
    if matches!(ext.as_str(), "wav" | "mp3") && in_streamwaves {
        return Destination::StreamWaves;
    }
    if matches!(ext.as_str(), "mod" | "rim" | "erf") {
        return Destination::Modules;
    }
    Destination::Override
}

/// Finds a file by case-insensitive path among `files`.
fn find_ci<'a>(index: &'a BTreeMap<String, &'a str>, path: &str) -> Option<&'a str> {
    index
        .get(
            &path
                .replace('\\', "/")
                .trim_start_matches('/')
                .to_ascii_lowercase(),
        )
        .copied()
}

fn join(a: &str, b: &str) -> String {
    let b = b.replace('\\', "/");
    let b = b.trim_matches('/');
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_owned(),
        (_, true) => a.to_owned(),
        _ => format!("{a}/{b}"),
    }
}

fn detect_patcher(
    top: &Path,
    patch_dir: &str,
    index: &BTreeMap<String, &str>,
    root: String,
    readmes: Vec<String>,
) -> Result<Detection, DetectError> {
    let unknown = |reason: String, readmes| Ok(Detection::unknown(root.clone(), reason, readmes));
    if let Some(ns_path) = find_ci(index, &join(patch_dir, "namespaces.ini")) {
        let bytes = fs::read(top.join(ns_path)).map_err(|source| DetectError::Io {
            context: format!("cannot read {ns_path}"),
            source,
        })?;
        let ini = Ini::parse_bytes(&bytes);
        let Some(list) = ini.section("Namespaces") else {
            return unknown("namespaces.ini has no [Namespaces] section".into(), readmes);
        };
        let ids: Vec<&str> = list
            .entries()
            .iter()
            .filter(|(k, _)| {
                let k = k.to_ascii_lowercase();
                k.strip_prefix("namespace")
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
            .collect();
        if ids.is_empty() {
            return unknown("namespaces.ini lists no namespaces".into(), readmes);
        }
        let mut namespaces = Vec::new();
        for id in ids {
            let Some(section) = ini.section(id) else {
                return unknown(format!("namespace `{id}` has no section"), readmes);
            };
            let ini_name = section.get("IniName").unwrap_or("changes.ini");
            let data_path = section.get("DataPath").unwrap_or("");
            let found = find_ci(index, &join(patch_dir, ini_name))
                .or_else(|| find_ci(index, &join(&join(patch_dir, data_path), ini_name)));
            let Some(found) = found else {
                return unknown(
                    format!("namespace `{id}` names {ini_name}, which is missing"),
                    readmes,
                );
            };
            let info = section
                .get("InfoName")
                .filter(|s| !s.is_empty())
                .and_then(|n| find_ci(index, &join(patch_dir, n)))
                .map(str::to_owned);
            namespaces.push(Namespace {
                id: id.to_owned(),
                name: section
                    .get("Name")
                    .filter(|s| !s.is_empty())
                    .unwrap_or(id)
                    .to_owned(),
                description: section.get("Description").unwrap_or("").to_owned(),
                ini: found.to_owned(),
                info,
                data_path: join(patch_dir, data_path),
            });
        }
        let options = namespaces
            .iter()
            .enumerate()
            .map(|(i, ns)| ModOption {
                id: ns.id.clone(),
                label: ns.name.clone(),
                description: ns.description.clone(),
                default_on: i == 0,
                exclusive_group: None,
            })
            .collect();
        return Ok(Detection {
            root,
            kind: ModKind::Patcher {
                patch_dir: patch_dir.to_owned(),
                single: false,
                window_caption: None,
                namespaces,
            },
            options,
            readmes,
        });
    }
    if let Some(ini_path) = find_ci(index, &join(patch_dir, "changes.ini")) {
        let bytes = fs::read(top.join(ini_path)).map_err(|source| DetectError::Io {
            context: format!("cannot read {ini_path}"),
            source,
        })?;
        let caption = Ini::parse_bytes(&bytes)
            .get("Settings", "WindowCaption")
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        return Ok(Detection {
            root,
            kind: ModKind::Patcher {
                patch_dir: patch_dir.to_owned(),
                single: true,
                window_caption: caption.clone(),
                namespaces: vec![Namespace {
                    id: "changes.ini".to_owned(),
                    name: caption.unwrap_or_default(),
                    description: String::new(),
                    ini: ini_path.to_owned(),
                    info: None,
                    data_path: patch_dir.to_owned(),
                }],
            },
            options: Vec::new(),
            readmes,
        });
    }
    unknown(
        "tslpatchdata has neither namespaces.ini nor changes.ini".into(),
        readmes,
    )
}

struct UnionFind(Vec<usize>);

impl UnionFind {
    fn find(&mut self, x: usize) -> usize {
        if self.0[x] != x {
            let r = self.find(self.0[x]);
            self.0[x] = r;
        }
        self.0[x]
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.0[ra.max(rb)] = ra.min(rb);
        }
    }
}

fn last_component(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

fn detect_loose(files: &[String], root: String, readmes: Vec<String>) -> Detection {
    let prefix = if root.is_empty() {
        String::new()
    } else {
        format!("{root}/")
    };
    // (group id, file) for every content file below the effective root.
    let candidates: Vec<(&str, &String)> = files
        .iter()
        .filter(|f| !under_tslpatchdata(f))
        .filter_map(|f| f.strip_prefix(&prefix).map(|rel| (rel, f)))
        .filter(|(rel, _)| is_content(rel))
        .collect();
    let marker_index = |rel: &str| -> Option<usize> {
        let parts = components(rel);
        parts[..parts.len() - 1].iter().position(|c| is_marker(c))
    };
    let any_marker = candidates
        .iter()
        .any(|(rel, _)| marker_index(rel).is_some());
    let mut by_group: BTreeMap<String, Vec<ContentFile>> = BTreeMap::new();
    for (rel, full) in candidates {
        let parts = components(rel);
        let group = if any_marker {
            match marker_index(rel) {
                Some(i) => parts[..i].join("/"),
                None if parts.len() == 1 => String::new(),
                None => continue,
            }
        } else {
            parts[..parts.len() - 1].join("/")
        };
        by_group.entry(group).or_default().push(ContentFile {
            path: full.clone(),
            dest: destination(rel),
        });
    }
    if by_group.is_empty() {
        let reason = if files.iter().any(|f| crate::scan::is_archive_name(f)) {
            "contains a nested archive; extract it first"
        } else if files.iter().any(|f| ext_of(f) == "exe") {
            "only an installer executable, no game files or tslpatchdata"
        } else {
            "no recognised game files"
        };
        return Detection::unknown(root, reason, readmes);
    }
    let groups: Vec<LooseGroup> = by_group
        .into_iter()
        .map(|(id, mut files)| {
            files.sort_by(|a, b| a.path.cmp(&b.path));
            LooseGroup { id, files }
        })
        .collect();
    let mut options = Vec::new();
    if groups.len() > 1 {
        let named: Vec<usize> = (0..groups.len())
            .filter(|&i| !groups[i].id.is_empty())
            .collect();
        let mut uf = UnionFind((0..named.len()).collect());
        let mut owner: BTreeMap<String, usize> = BTreeMap::new();
        for (slot, &gi) in named.iter().enumerate() {
            for f in &groups[gi].files {
                let name = file_name(&f.path).to_ascii_lowercase();
                match owner.get(&name) {
                    Some(&other) => uf.union(other, slot),
                    None => {
                        owner.insert(name, slot);
                    }
                }
            }
        }
        for (slot, &gi) in named.iter().enumerate() {
            let rep = uf.find(slot);
            let size = (0..named.len()).filter(|&s| uf.find(s) == rep).count();
            let id = groups[gi].id.clone();
            options.push(ModOption {
                label: last_component(&id).to_owned(),
                description: format!("{} file(s)", groups[gi].files.len()),
                default_on: size < 2,
                exclusive_group: (size >= 2).then(|| groups[named[rep]].id.clone()),
                id,
            });
        }
        // Options that share a label (sibling folders ending in the same name)
        // are told apart by their whole path.
        let labels: Vec<String> = options.iter().map(|o| o.label.clone()).collect();
        for o in &mut options {
            if labels.iter().filter(|l| **l == o.label).count() > 1 {
                o.label.clone_from(&o.id);
            }
        }
    }
    Detection {
        root,
        kind: ModKind::Loose { groups },
        options,
        readmes,
    }
}

/// Detects what the tree at `top` is.
///
/// # Errors
///
/// I/O errors while walking or reading ini files.
pub fn detect(top: &Path) -> Result<Detection, DetectError> {
    let files = walk_files(top)?;
    let readmes: Vec<String> = files
        .iter()
        .filter(|f| is_readme(f) && !under_tslpatchdata(f))
        .cloned()
        .collect();
    let root = strip_wrappers(&files);
    let prefix = if root.is_empty() {
        String::new()
    } else {
        format!("{root}/")
    };
    let in_root: Vec<String> = files
        .iter()
        .filter(|f| f.starts_with(&prefix))
        .cloned()
        .collect();

    // The shallowest `tslpatchdata` folder.
    let mut best: Option<(usize, String)> = None;
    for f in &in_root {
        let parts = components(f);
        if let Some(i) = parts[..parts.len() - 1]
            .iter()
            .position(|c| c.eq_ignore_ascii_case("tslpatchdata"))
        {
            let candidate = (i, parts[..=i].join("/"));
            if best.as_ref().is_none_or(|b| candidate < *b) {
                best = Some(candidate);
            }
        }
    }
    if let Some((_, patch_dir)) = best {
        let index: BTreeMap<String, &str> = files
            .iter()
            .map(|f| (f.to_ascii_lowercase(), f.as_str()))
            .collect();
        return detect_patcher(top, &patch_dir, &index, root, readmes);
    }
    Ok(detect_loose(&in_root, root, readmes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        for (rel, body) in files {
            let p = dir.path().join(rel);
            fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
            fs::write(p, body).expect("write");
        }
        dir
    }

    fn loose(d: &Detection) -> &Vec<LooseGroup> {
        match &d.kind {
            ModKind::Loose { groups } => groups,
            other => panic!("not loose: {other:?}"),
        }
    }

    #[test]
    fn single_changes_ini_is_a_patcher_with_no_options() {
        let t = tree(&[
            (
                "TSLPatchData/Changes.ini",
                "[Settings]\nWindowCaption=Cool Mod\n",
            ),
            ("tslpatchdata/x.2da", ""),
            ("Readme.txt", "r"),
            ("INSTALL.exe", ""),
        ]);
        let d = detect(t.path()).expect("detect");
        let ModKind::Patcher {
            single,
            window_caption,
            namespaces,
            patch_dir,
        } = &d.kind
        else {
            panic!("{d:?}")
        };
        assert!(*single);
        assert_eq!(window_caption.as_deref(), Some("Cool Mod"));
        assert_eq!(namespaces.len(), 1);
        assert_eq!(patch_dir, "TSLPatchData");
        assert!(d.options.is_empty());
        assert_eq!(d.readmes, ["Readme.txt"]);
    }

    #[test]
    fn namespaces_are_read_in_order_and_only_the_first_is_default() {
        let t = tree(&[
            (
                "Mod/tslpatchdata/namespaces.ini",
                "[Namespaces]\nNamespace1=main\nNamespace2=k1cp\nNamespace3=extra\n\
                 [main]\nIniName=changes_main.ini\nInfoName=info.rtf\nDataPath=\nName=Main\nDescription=Select this option first\n\
                 [k1cp]\nIniName=changes_k.ini\nDataPath=k\nName=K1CP patch\n\
                 [extra]\nIniName=changes_e.ini\n",
            ),
            ("Mod/tslpatchdata/changes_main.ini", ""),
            ("Mod/tslpatchdata/info.rtf", ""),
            ("Mod/tslpatchdata/k/changes_k.ini", ""),
            ("Mod/tslpatchdata/CHANGES_E.INI", ""),
        ]);
        let d = detect(t.path()).expect("detect");
        assert_eq!(d.root, "Mod");
        let ModKind::Patcher {
            namespaces, single, ..
        } = &d.kind
        else {
            panic!("{d:?}")
        };
        assert!(!single);
        let ids: Vec<_> = namespaces.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["main", "k1cp", "extra"]);
        assert_eq!(namespaces[0].ini, "Mod/tslpatchdata/changes_main.ini");
        assert_eq!(
            namespaces[0].info.as_deref(),
            Some("Mod/tslpatchdata/info.rtf")
        );
        assert_eq!(namespaces[0].description, "Select this option first");
        assert_eq!(namespaces[1].ini, "Mod/tslpatchdata/k/changes_k.ini");
        assert_eq!(namespaces[1].data_path, "Mod/tslpatchdata/k");
        assert_eq!(namespaces[2].ini, "Mod/tslpatchdata/CHANGES_E.INI");
        assert_eq!(namespaces[2].name, "extra");
        let defaults: Vec<_> = d.options.iter().map(|o| o.default_on).collect();
        assert_eq!(defaults, [true, false, false]);
        assert!(d.options.iter().all(|o| o.exclusive_group.is_none()));
    }

    #[test]
    fn a_namespace_whose_ini_is_missing_makes_the_mod_unknown() {
        let t = tree(&[
            (
                "tslpatchdata/namespaces.ini",
                "[Namespaces]\nNamespace1=a\n[a]\nIniName=gone.ini\n",
            ),
            ("tslpatchdata/other.ini", ""),
        ]);
        let d = detect(t.path()).expect("detect");
        let ModKind::Unknown { reason } = &d.kind else {
            panic!("{d:?}")
        };
        assert!(reason.contains("gone.ini"), "{reason}");
    }

    #[test]
    fn tslpatchdata_without_an_ini_is_unknown() {
        let t = tree(&[("tslpatchdata/a.2da", "")]);
        assert!(matches!(
            detect(t.path()).expect("detect").kind,
            ModKind::Unknown { .. }
        ));
    }

    #[test]
    fn the_shallowest_tslpatchdata_wins() {
        let t = tree(&[
            ("a/b/tslpatchdata/changes.ini", ""),
            ("tslpatchdata/changes.ini", ""),
            ("z.txt", ""),
        ]);
        let d = detect(t.path()).expect("detect");
        let ModKind::Patcher { patch_dir, .. } = &d.kind else {
            panic!("{d:?}")
        };
        assert_eq!(patch_dir, "tslpatchdata");
    }

    #[test]
    fn wrapper_folders_are_stripped_repeatedly_but_override_is_kept() {
        let t = tree(&[
            ("Outer/Inner/Override/a.tga", ""),
            ("Outer/Inner/Override/b.TPC", ""),
            ("Outer/readme.txt", ""),
        ]);
        let d = detect(t.path()).expect("detect");
        assert_eq!(d.root, "Outer/Inner");
        let groups = loose(&d);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].id, "");
        assert_eq!(groups[0].files.len(), 2);
        assert!(d.options.is_empty());
        assert_eq!(d.kind.label(), "loose");
        assert_eq!(d.readmes, ["Outer/readme.txt"]);
    }

    #[test]
    fn a_root_with_game_files_is_not_a_wrapper() {
        let t = tree(&[("a.tga", ""), ("sub/b.tga", "")]);
        let d = detect(t.path()).expect("detect");
        assert_eq!(d.root, "");
        let ids: Vec<_> = loose(&d).iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["", "sub"]);
        // Root group is always on (no option); `sub` is an independent checkbox.
        assert_eq!(d.options.len(), 1);
        assert_eq!(d.options[0].id, "sub");
        assert!(d.options[0].default_on && d.options[0].exclusive_group.is_none());
    }

    #[test]
    fn same_names_in_sibling_folders_are_exclusive_without_a_default() {
        let t = tree(&[
            ("Corrections only/dialog.tlk", "1"),
            ("PC Response Moderation/dialog.tlk", "2"),
            ("readme.txt", ""),
        ]);
        let d = detect(t.path()).expect("detect");
        let groups = loose(&d);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].files[0].dest, Destination::GameRoot);
        assert_eq!(d.options.len(), 2);
        for o in &d.options {
            assert_eq!(o.exclusive_group.as_deref(), Some("Corrections only"));
            assert!(!o.default_on);
        }
    }

    #[test]
    fn disjoint_names_are_independent_and_overlap_is_transitive() {
        let t = tree(&[
            ("A/one.tga", ""),
            ("B/two.tga", ""),
            ("C/Two.TGA", ""),
            ("C/three.tga", ""),
            ("D/three.tga", ""),
            ("E/solo.tga", ""),
        ]);
        let d = detect(t.path()).expect("detect");
        let by_id: BTreeMap<_, _> = d.options.iter().map(|o| (o.id.as_str(), o)).collect();
        assert!(by_id["A"].exclusive_group.is_none() && by_id["A"].default_on);
        assert!(by_id["E"].exclusive_group.is_none() && by_id["E"].default_on);
        let x = by_id["B"].exclusive_group.clone();
        assert_eq!(x.as_deref(), Some("B"));
        assert_eq!(by_id["C"].exclusive_group, x);
        assert_eq!(by_id["D"].exclusive_group, x);
        assert!(!by_id["B"].default_on);
    }

    #[test]
    fn destinations_follow_the_file_type() {
        let t = tree(&[
            ("dialog.tlk", ""),
            ("StreamWaves/vo/line.wav", ""),
            ("StreamVoice/vo/two.mp3", ""),
            ("Override/music.wav", ""),
            ("modules/tar_m02aa.mod", ""),
            ("Override/a.tpc", ""),
            ("Override/b.2da", ""),
        ]);
        let d = detect(t.path()).expect("detect");
        let all: BTreeMap<_, _> = loose(&d)
            .iter()
            .flat_map(|g| g.files.iter())
            .map(|f| (f.path.as_str(), f.dest))
            .collect();
        assert_eq!(all["dialog.tlk"], Destination::GameRoot);
        assert_eq!(all["StreamWaves/vo/line.wav"], Destination::StreamWaves);
        assert_eq!(all["StreamVoice/vo/two.mp3"], Destination::StreamWaves);
        assert_eq!(all["Override/music.wav"], Destination::Override);
        assert_eq!(all["modules/tar_m02aa.mod"], Destination::Modules);
        assert_eq!(all["Override/a.tpc"], Destination::Override);
    }

    #[test]
    fn override_folders_per_variant_form_groups() {
        let t = tree(&[
            ("Opt A/Override/x.tga", ""),
            ("Opt B/Override/x.tga", ""),
            ("Opt B/docs/guide.pdf", ""),
        ]);
        let d = detect(t.path()).expect("detect");
        let ids: Vec<_> = loose(&d).iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["Opt A", "Opt B"]);
        assert!(d.options.iter().all(|o| o.exclusive_group.is_some()));
    }

    #[test]
    fn folders_named_for_override_are_markers_under_a_wrapper() {
        // One wrapper, then variants that each hold a "FOR OVERRIDE" folder.
        let t = tree(&[
            ("Wrap/VANILLA/FOR OVERRIDE/a.tpc", "1"),
            ("Wrap/UPSCALED/FOR OVERRIDE/a.tpc", "2"),
            ("Wrap/UPSCALED - ALT/FOR OVERRIDE/a.tpc", "3"),
        ]);
        let d = detect(t.path()).expect("detect");
        assert_eq!(d.root, "Wrap");
        let ids: Vec<_> = loose(&d).iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["UPSCALED", "UPSCALED - ALT", "VANILLA"]);
        let labels: Vec<_> = d.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["UPSCALED", "UPSCALED - ALT", "VANILLA"]);
        assert!(d.options.iter().all(|o| o.exclusive_group.is_some()));
        assert!(
            loose(&d)
                .iter()
                .all(|g| g.files.len() == 1 && g.files[0].dest == Destination::Override)
        );
    }

    #[test]
    fn a_lone_override_named_folder_is_not_stripped_as_a_wrapper() {
        let t = tree(&[("Wrap/Override Files/a.tga", "")]);
        let d = detect(t.path()).expect("detect");
        assert_eq!(d.root, "Wrap");
        assert_eq!(loose(&d)[0].id, "");
        assert!(d.options.is_empty());
    }

    #[test]
    fn options_that_share_a_label_show_their_path() {
        let t = tree(&[("A/files/x.tga", "1"), ("B/files/x.tga", "2")]);
        let d = detect(t.path()).expect("detect");
        let labels: Vec<_> = d.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["A/files", "B/files"]);
    }

    #[test]
    fn unknown_when_nothing_matches() {
        let exe = tree(&[("setup.exe", ""), ("readme.txt", "")]);
        let d = detect(exe.path()).expect("detect");
        let ModKind::Unknown { reason } = &d.kind else {
            panic!("{d:?}")
        };
        assert!(reason.contains("installer"), "{reason}");
        assert_eq!(d.readmes, ["readme.txt"]);

        let nested = tree(&[("inner.zip", "")]);
        let ModKind::Unknown { reason } = detect(nested.path()).expect("detect").kind else {
            panic!()
        };
        assert!(reason.contains("nested archive"));

        let empty = tree(&[]);
        assert!(matches!(
            detect(empty.path()).expect("detect").kind,
            ModKind::Unknown { .. }
        ));
    }

    #[test]
    fn documents_are_not_content() {
        let t = tree(&[("a.png", ""), ("b.html", ""), ("c.doc", ""), ("d.ini", "")]);
        assert!(matches!(
            detect(t.path()).expect("detect").kind,
            ModKind::Unknown { .. }
        ));
    }

    #[test]
    fn detection_is_deterministic() {
        let t = tree(&[("B/a.tga", ""), ("A/a.tga", ""), ("C/c.tga", "")]);
        assert_eq!(
            detect(t.path()).expect("detect"),
            detect(t.path()).expect("detect")
        );
    }
}
