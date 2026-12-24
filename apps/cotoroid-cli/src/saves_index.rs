// SPDX-License-Identifier: GPL-3.0-or-later

//! The save index (`<lab>/private/saves/index/saves.json`) and `saves query`.
//!
//! The index is the only thing tools and tests query for saves (PLAN section
//! 3). It is deterministic: no timestamps, sorted entries, `BTreeMap`s only,
//! paths relative to the lab root with forward slashes. Every classification
//! in it is marked `inferred`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, bail};
use cotoroid_save::classify::{Classification, ProfileVerdict, SaveClass};
use cotoroid_save::digest::FolderDigest;
use cotoroid_save::{Completeness, FileKind, OriginalSave, Part, SlotKind};
use serde::{Deserialize, Serialize};

/// Schema version of `saves.json`.
pub const INDEX_SCHEMA: u32 = 1;

/// The whole index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveIndex {
    /// [`INDEX_SCHEMA`].
    pub schema: u32,
    /// Number of entries.
    pub count: usize,
    /// Entries sorted by `(path, id)`.
    pub saves: Vec<IndexEntry>,
}

/// One unique save (by content hash).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexEntry {
    /// First 16 hex digits of the content hash.
    pub id: String,
    /// SHA-256 over the folder's file lines (see `cotoroid_save::digest`).
    pub content_hash: String,
    /// The first location, relative to the lab root.
    pub path: String,
    /// Other locations with identical content, sorted.
    pub also_at: Vec<String>,
    /// The folder name.
    pub folder: String,
    /// The folder name as a slot.
    pub slot: Option<SlotEntry>,
    /// `complete` or `partial`.
    pub completeness: String,
    /// Missing required files (tags), when partial.
    pub missing: Vec<String>,
    /// `LASTMODULE`, lowercase.
    pub module: Option<String>,
    /// `AREANAME`.
    pub area: Option<String>,
    /// `TIMEPLAYED`, seconds.
    pub play_time_seconds: Option<u32>,
    /// `SAVEGAMENAME`.
    pub save_name: Option<String>,
    /// Party facts.
    pub party: Option<PartyEntry>,
    /// Player facts from the last module's IFO (or `pifo.ifo`).
    pub player: Option<PlayerEntry>,
    /// Global variable counts.
    pub globals: Option<GlobalsEntry>,
    /// Entries of `SAVEGAME.sav`, and facts about its layout.
    pub container: Option<ContainerEntry>,
    /// Per-file status, keyed by the file's tag.
    pub files: BTreeMap<String, FileEntry>,
    /// Warnings of the typed views (count).
    pub warnings: usize,
    /// The classification (always inferred).
    pub classification: ClassificationEntry,
}

/// A folder name as a slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotEntry {
    /// The leading number.
    pub number: u32,
    /// `quick`, `auto` or `game`.
    pub kind: String,
    /// `n` of `Game<n>`.
    pub game_index: Option<u32>,
}

/// Party facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartyEntry {
    /// Members including the player character.
    pub size: usize,
    /// `PT_MEMBER_ID` of the members other than the player character.
    pub member_ids: Vec<i32>,
    /// `PORTRAIT0..` resrefs.
    pub portraits: Vec<String>,
    /// Credits.
    pub gold: u32,
    /// `PT_XP_POOL`.
    pub xp_pool: i32,
    /// KotOR II's additions, when the party table carries them (left out of
    /// the index for a KotOR I save, so its entries are unchanged).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kotor2: Option<KotorTwoEntry>,
}

/// Counts of KotOR II's party-table additions (no names or text).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KotorTwoEntry {
    /// Companion slots marked available (`PT_AVAIL_NPCS`).
    pub available_companions: usize,
    /// Influence values set (not `-1`).
    pub influence_set: usize,
    /// The components pool.
    pub components: Option<u32>,
    /// The chemicals pool.
    pub chemicals: Option<u32>,
    /// Puppet slots marked available (`PT_AVAIL_PUPS`).
    pub available_puppets: usize,
    /// Puppets on the active roster (`PT_PUPPETS`).
    pub active_puppets: usize,
    /// Swoop rows saved (`PT_SWOOP1..3`).
    pub swoop_rows: usize,
}

/// Player facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerEntry {
    /// Sum of the class levels.
    pub level: i32,
    /// The class list.
    pub classes: Vec<ClassEntry>,
}

/// One class of the player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassEntry {
    /// Row of `classes.2da`.
    pub class: i32,
    /// Level in that class.
    pub level: i16,
}

/// Global variable counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobalsEntry {
    /// Booleans.
    pub booleans: usize,
    /// Numbers.
    pub numbers: usize,
    /// Locations.
    pub locations: usize,
    /// Strings.
    pub strings: usize,
    /// All.
    pub total: usize,
}

/// `SAVEGAME.sav` facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContainerEntry {
    /// Top-level entries.
    pub entries: usize,
    /// Nested module archives.
    pub modules: usize,
    /// Whether a rewrite is predicted byte-identical.
    pub canonical_layout: bool,
}

/// Status of one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileEntry {
    /// `ok`, `absent` or `failed`.
    pub status: String,
    /// Size in bytes when present.
    pub size: Option<u64>,
    /// Error code when failed.
    pub error: Option<String>,
}

/// A classification in the index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassificationEntry {
    /// One of the class names.
    pub class: String,
    /// Always true.
    pub inferred: bool,
    /// Reason for `invalid`.
    pub reason: Option<String>,
    /// The checks against the vanilla profile.
    pub vanilla: Option<VerdictEntry>,
    /// The checks against the K1CP profile.
    pub k1cp: Option<VerdictEntry>,
}

/// One profile's verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerdictEntry {
    /// `true`, `false`, or null when nothing could be checked.
    pub consistent: Option<bool>,
    /// Per check: how many references were checked, missing, unknown.
    pub checks: BTreeMap<String, CheckEntry>,
}

/// Counts of one check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckEntry {
    /// Answered references.
    pub checked: usize,
    /// Of which missing.
    pub missing: usize,
    /// Not answerable.
    pub unknown: usize,
}

fn verdict_entry(v: &ProfileVerdict) -> Option<VerdictEntry> {
    if v.outcomes.is_empty() {
        return None;
    }
    Some(VerdictEntry {
        consistent: v.consistent(),
        checks: v
            .outcomes
            .iter()
            .map(|o| {
                (
                    o.kind.tag().to_owned(),
                    CheckEntry {
                        checked: o.checked,
                        missing: o.missing,
                        unknown: o.unknown,
                    },
                )
            })
            .collect(),
    })
}

/// Build the classification entry.
#[must_use]
pub fn classification_entry(c: &Classification) -> ClassificationEntry {
    ClassificationEntry {
        class: c.class.as_str().to_owned(),
        inferred: c.inferred,
        reason: c.invalid_reason.clone(),
        vanilla: verdict_entry(&c.vanilla),
        k1cp: verdict_entry(&c.k1cp),
    }
}

/// A path relative to `lab_root` with forward slashes, or the absolute path.
#[must_use]
pub fn display_path(lab_root: &Path, path: &Path) -> String {
    let shown = path.strip_prefix(lab_root).unwrap_or(path);
    shown.to_string_lossy().replace('\\', "/")
}

/// The short id of a content hash.
#[must_use]
pub fn id_of(content_hash: &str) -> String {
    content_hash.chars().take(16).collect()
}

/// Build an entry from an opened save.
#[must_use]
pub fn build_entry(
    lab_root: &Path,
    save: &OriginalSave,
    digest: Option<&FolderDigest>,
    class: &Classification,
) -> IndexEntry {
    let path = display_path(lab_root, &save.path);
    let content_hash = digest.map_or_else(
        || {
            // Unhashable folder: derive a stable id from its path instead.
            let mut h = <sha2::Sha256 as sha2::Digest>::new();
            sha2::Digest::update(&mut h, format!("path:{path}").as_bytes());
            cotoroid_save::digest::to_hex(&sha2::Digest::finalize(h))
        },
        |d| d.content_hash.clone(),
    );
    let info = save.info.loaded();
    let party = save.party.loaded();
    let player = save
        .savegame
        .loaded()
        .zip(info)
        .and_then(|(sg, i)| sg.module_summary_by_name(&i.last_module).ok().flatten())
        .and_then(|m| m.player)
        .or_else(|| save.pifo.loaded().and_then(|p| p.player.clone()))
        .map(|p| PlayerEntry {
            level: p.total_level(),
            classes: p
                .classes
                .iter()
                .map(|c| ClassEntry {
                    class: c.class,
                    level: c.level,
                })
                .collect(),
        });
    let mut files = BTreeMap::new();
    for k in FileKind::ALL {
        let (status, error) = if save.is_absent(k) {
            ("absent", None)
        } else if let Some(e) = save.error_of(k) {
            ("failed", Some(e.code().to_owned()))
        } else {
            ("ok", None)
        };
        files.insert(
            k.tag().to_owned(),
            FileEntry {
                status: status.to_owned(),
                size: save.file_size(k),
                error,
            },
        );
    }
    let (completeness, missing) = match &save.completeness {
        Completeness::Complete => ("complete".to_owned(), Vec::new()),
        Completeness::Partial { missing } => (
            "partial".to_owned(),
            missing.iter().map(|k| k.tag().to_owned()).collect(),
        ),
    };
    IndexEntry {
        id: id_of(&content_hash),
        content_hash,
        path,
        also_at: Vec::new(),
        folder: save.folder_name.clone(),
        slot: save.slot.map(|s| SlotEntry {
            number: s.number,
            kind: match s.kind {
                SlotKind::Quick => "quick",
                SlotKind::Auto => "auto",
                SlotKind::Game(_) => "game",
            }
            .to_owned(),
            game_index: match s.kind {
                SlotKind::Game(n) => Some(n),
                _ => None,
            },
        }),
        completeness,
        missing,
        module: info.map(|i| i.last_module.clone()),
        area: info.map(|i| i.area_name.clone()),
        play_time_seconds: info.map(|i| i.time_played_seconds),
        save_name: info.and_then(|i| i.save_name.clone()),
        party: party.map(|p| PartyEntry {
            size: p.party_size(),
            member_ids: p.members.iter().map(|m| m.id).collect(),
            portraits: info.map(|i| i.portraits.clone()).unwrap_or_default(),
            gold: p.gold,
            xp_pool: p.xp_pool,
            kotor2: p.is_kotor2().then(|| KotorTwoEntry {
                available_companions: p.available_npcs.iter().filter(|n| n.available).count(),
                influence_set: p.influence.iter().filter(|v| **v >= 0).count(),
                components: p.components,
                chemicals: p.chemicals,
                available_puppets: p.available_puppets.iter().filter(|n| n.available).count(),
                active_puppets: p.puppets.len(),
                swoop_rows: p.swoop.iter().flatten().count(),
            }),
        }),
        player,
        globals: save.globals.loaded().map(|g| {
            let c = g.counts();
            GlobalsEntry {
                booleans: c.booleans,
                numbers: c.numbers,
                locations: c.locations,
                strings: c.strings,
                total: c.total(),
            }
        }),
        container: save.savegame.loaded().map(|sg| {
            let s = sg.summary();
            ContainerEntry {
                entries: s.entries,
                modules: s.modules,
                canonical_layout: s.canonical_layout,
            }
        }),
        files,
        warnings: save.warnings().len(),
        classification: classification_entry(class),
    }
}

/// Sort entries and wrap them.
#[must_use]
pub fn make_index(mut saves: Vec<IndexEntry>) -> SaveIndex {
    for s in &mut saves {
        s.also_at.sort();
        s.also_at.dedup();
    }
    saves.sort_by(|a, b| (&a.path, &a.id).cmp(&(&b.path, &b.id)));
    SaveIndex {
        schema: INDEX_SCHEMA,
        count: saves.len(),
        saves,
    }
}

/// Serialise deterministically (pretty JSON, trailing newline).
///
/// # Errors
///
/// Serialisation cannot fail for these types; the error is for completeness.
pub fn to_json(index: &SaveIndex) -> anyhow::Result<String> {
    let mut s = serde_json::to_string_pretty(index).context("cannot serialise the index")?;
    s.push('\n');
    Ok(s)
}

/// Write `index` to `path` (via a temporary file in the same directory).
///
/// # Errors
///
/// I/O errors.
pub fn write_index(path: &Path, index: &SaveIndex) -> anyhow::Result<()> {
    let dir = path.parent().context("index path has no parent")?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let tmp = dir.join(".saves.json.tmp");
    std::fs::write(&tmp, to_json(index)?)
        .with_context(|| format!("cannot write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("cannot replace {}", path.display()))?;
    Ok(())
}

/// Read an index.
///
/// # Errors
///
/// I/O or JSON errors, or an unknown schema version.
pub fn read_index(path: &Path) -> anyhow::Result<SaveIndex> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read the index {}", path.display()))?;
    let index: SaveIndex = serde_json::from_str(&text).context("the index is not valid")?;
    if index.schema != INDEX_SCHEMA {
        bail!(
            "index schema {} is not supported (expected {INDEX_SCHEMA})",
            index.schema
        );
    }
    Ok(index)
}

// ---------------------------------------------------------------------------
// Query

/// The keys `saves query` understands.
pub const QUERY_KEYS: &[&str] = &[
    "area",
    "class",
    "classes",
    "completeness",
    "folder",
    "gold",
    "id",
    "kind",
    "level",
    "module",
    "name",
    "party_size",
    "path",
    "played",
    "portrait",
    "reason",
    "slot",
    "xp",
];

/// One `key=value` or `key!=value` term.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    /// The key.
    pub key: String,
    /// True for `!=`.
    pub negate: bool,
    /// The wanted value (compared ASCII case-insensitively).
    pub value: String,
}

/// Parse a query: terms separated by whitespace, each `key=value` or
/// `key!=value`; all must hold (AND).
///
/// # Errors
///
/// A term without `=`, or an unknown key.
pub fn parse_query<S: AsRef<str>>(parts: &[S]) -> anyhow::Result<Vec<Term>> {
    let mut terms = Vec::new();
    for part in parts {
        for raw in part.as_ref().split_whitespace() {
            let (key, negate, value) = if let Some((k, v)) = raw.split_once("!=") {
                (k, true, v)
            } else if let Some((k, v)) = raw.split_once('=') {
                (k, false, v)
            } else {
                bail!("query term `{raw}` is not key=value");
            };
            let key = key.to_ascii_lowercase();
            if !QUERY_KEYS.contains(&key.as_str()) {
                bail!(
                    "unknown query key `{key}`; known keys: {}",
                    QUERY_KEYS.join(", ")
                );
            }
            terms.push(Term {
                key,
                negate,
                value: value.to_owned(),
            });
        }
    }
    Ok(terms)
}

impl IndexEntry {
    /// The values a key has for this entry (several for list-valued keys).
    #[must_use]
    pub fn values(&self, key: &str) -> Vec<String> {
        let opt = |v: Option<String>| v.into_iter().collect::<Vec<_>>();
        match key {
            "id" => vec![self.id.clone()],
            "path" => vec![self.path.clone()],
            "folder" => vec![self.folder.clone()],
            "module" => opt(self.module.clone()),
            "area" => opt(self.area.clone()),
            "name" => opt(self.save_name.clone()),
            "class" => vec![self.classification.class.clone()],
            "completeness" => vec![self.completeness.clone()],
            "reason" => opt(self.classification.reason.clone()),
            "kind" => opt(self.slot.as_ref().map(|s| s.kind.clone())),
            "slot" => opt(self.slot.as_ref().map(|s| s.number.to_string())),
            "level" => opt(self.player.as_ref().map(|p| p.level.to_string())),
            "classes" => self
                .player
                .iter()
                .flat_map(|p| p.classes.iter().map(|c| c.class.to_string()))
                .collect(),
            "party_size" => opt(self.party.as_ref().map(|p| p.size.to_string())),
            "gold" => opt(self.party.as_ref().map(|p| p.gold.to_string())),
            "xp" => opt(self.party.as_ref().map(|p| p.xp_pool.to_string())),
            "played" => opt(self.play_time_seconds.map(|v| v.to_string())),
            "portrait" => self
                .party
                .iter()
                .flat_map(|p| p.portraits.iter().cloned())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Whether every term holds.
    #[must_use]
    pub fn matches(&self, terms: &[Term]) -> bool {
        terms.iter().all(|t| {
            let hit = self
                .values(&t.key)
                .iter()
                .any(|v| v.eq_ignore_ascii_case(&t.value));
            hit != t.negate
        })
    }
}

/// The entries matching all terms, in index order.
#[must_use]
pub fn query<'a>(index: &'a SaveIndex, terms: &[Term]) -> Vec<&'a IndexEntry> {
    index.saves.iter().filter(|e| e.matches(terms)).collect()
}

/// The class names an entry can have, for reports.
#[must_use]
pub fn all_class_names() -> Vec<&'static str> {
    [
        SaveClass::VanillaConsistent,
        SaveClass::K1cpConsistent,
        SaveClass::Either,
        SaveClass::ReferencesUnknownContent,
        SaveClass::Invalid,
        SaveClass::Unclassified,
    ]
    .iter()
    .map(|c| c.as_str())
    .collect()
}

/// Whether a part counted as loaded (helper for stats).
#[must_use]
pub fn part_status<T>(p: &Part<T>) -> &'static str {
    match p {
        Part::Absent => "absent",
        Part::Loaded(_) => "ok",
        Part::Failed(_) => "failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, class: &str, module: &str, level: i32) -> IndexEntry {
        IndexEntry {
            id: path.into(),
            content_hash: path.into(),
            path: path.into(),
            also_at: vec![],
            folder: path.into(),
            slot: Some(SlotEntry {
                number: 2,
                kind: "game".into(),
                game_index: Some(1),
            }),
            completeness: "complete".into(),
            missing: vec![],
            module: Some(module.into()),
            area: Some("Area".into()),
            play_time_seconds: Some(1),
            save_name: None,
            party: None,
            player: Some(PlayerEntry {
                level,
                classes: vec![ClassEntry { class: 0, level: 2 }],
            }),
            globals: None,
            container: None,
            files: BTreeMap::new(),
            warnings: 0,
            classification: ClassificationEntry {
                class: class.into(),
                inferred: true,
                reason: None,
                vanilla: None,
                k1cp: None,
            },
        }
    }

    #[test]
    fn queries_and_terms() {
        let idx = make_index(vec![
            entry("b", "k1cp-consistent", "end_m01aa", 3),
            entry("a", "either", "end_m01aa", 2),
            entry("c", "k1cp-consistent", "tar_m02aa", 5),
        ]);
        assert_eq!(idx.saves[0].path, "a");
        let q = |s: &str| {
            let terms = parse_query(&[s]).unwrap();
            query(&idx, &terms)
                .into_iter()
                .map(|e| e.path.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(q("class=k1cp-consistent module=end_m01aa"), vec!["b"]);
        assert_eq!(q("CLASS=K1CP-CONSISTENT"), vec!["b", "c"]);
        assert_eq!(q("class!=either"), vec!["b", "c"]);
        assert_eq!(q("level=5"), vec!["c"]);
        assert_eq!(q("classes=0"), vec!["a", "b", "c"]);
        assert_eq!(q("kind=game slot=2 module!=end_m01aa"), vec!["c"]);
        // A missing value never equals anything, and always differs.
        assert_eq!(q("name=x"), Vec::<String>::new());
        assert_eq!(q("name!=x").len(), 3);
        assert_eq!(q(""), vec!["a", "b", "c"]);
        let two = parse_query(&["class=either", "module=end_m01aa"]).unwrap();
        assert_eq!(two.len(), 2);
    }

    #[test]
    fn bad_queries_are_errors() {
        assert!(parse_query(&["classeither"]).is_err());
        let e = parse_query(&["colour=red"]).unwrap_err().to_string();
        assert!(e.contains("unknown query key"));
    }

    #[test]
    fn index_is_deterministic_and_round_trips() {
        let idx = make_index(vec![
            entry("b", "either", "m", 1),
            entry("a", "either", "m", 1),
        ]);
        let json = to_json(&idx).unwrap();
        assert_eq!(json, to_json(&idx).unwrap());
        assert!(json.ends_with("}\n"));
        let back: SaveIndex = serde_json::from_str(&json).unwrap();
        assert_eq!(back, idx);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("index/saves.json");
        write_index(&p, &idx).unwrap();
        assert_eq!(read_index(&p).unwrap(), idx);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), json);
    }

    #[test]
    fn display_path_is_relative_with_forward_slashes() {
        let lab = Path::new("C:/lab");
        assert_eq!(
            display_path(lab, Path::new("C:/lab/private/saves/x y")),
            "private/saves/x y"
        );
        assert_eq!(display_path(lab, Path::new("D:/other/x")), "D:/other/x");
        assert_eq!(id_of(&"ab".repeat(32)), "abababababababab");
        assert_eq!(all_class_names().len(), 6);
    }
}
