// SPDX-License-Identifier: GPL-3.0-or-later

//! The content manifest as a save writes it (ADR-0031 amendment 31).
//!
//! Each world of a save lists the programs, conversations, item templates,
//! `CreateObject` templates and spawn kits it holds, by name and digest. A
//! world's lists hold nearly every one of the modules visited before it (a
//! module change merges the whole engine, ADR-0027 decision 4), so the same
//! pairs appeared once per world: 15 MB of an end-game save. The save writes
//! each distinct `(name, digest)` pair and each distinct conversation once,
//! and every world's lists as indexes into those tables. The manifest in
//! memory, its fingerprint and what the restore checks are unchanged.

use std::collections::BTreeMap;

use cotoroid_protocol::EntityId;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::content::{ContentManifest, DialogueRef, NamedDigest, ScriptContentRef, WorldContent};

#[derive(Serialize, Deserialize)]
struct Saved {
    /// Every distinct `(name, digest)` pair of the lists below.
    named: Vec<NamedDigest>,
    /// Every distinct conversation.
    dialogues: Vec<DialogueRef>,
    worlds: Vec<SavedWorld>,
}

#[derive(Serialize, Deserialize)]
struct SavedScripts {
    registry: String,
    programs: Vec<u32>,
    dialogues: Vec<u32>,
    cameras: Vec<(i32, EntityId)>,
}

#[derive(Serialize, Deserialize)]
struct SavedWorld {
    path: Vec<String>,
    module: Option<String>,
    audio: Option<String>,
    scripts: Option<SavedScripts>,
    rules: Option<String>,
    combat_animations: String,
    talk: Option<String>,
    item_templates: Vec<u32>,
    spawn_templates: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encounters: Option<String>,
    plot: Option<String>,
    kits: Vec<u32>,
}

#[derive(Default)]
struct Tables {
    named: Vec<NamedDigest>,
    by_pair: BTreeMap<(String, String), u32>,
    dialogues: Vec<DialogueRef>,
    by_dialogue: BTreeMap<(String, String), Vec<u32>>,
}

impl Tables {
    fn named(&mut self, list: &[NamedDigest]) -> Vec<u32> {
        list.iter()
            .map(|n| {
                let key = (n.name.clone(), n.digest.clone());
                if let Some(i) = self.by_pair.get(&key) {
                    return *i;
                }
                let i = u32::try_from(self.named.len()).unwrap_or(u32::MAX);
                self.named.push(n.clone());
                self.by_pair.insert(key, i);
                i
            })
            .collect()
    }

    fn dialogues(&mut self, list: &[DialogueRef]) -> Vec<u32> {
        list.iter()
            .map(|d| {
                let key = (d.name.clone(), d.digest.clone());
                let same = self.by_dialogue.entry(key).or_default();
                if let Some(i) = same
                    .iter()
                    .find(|i| self.dialogues.get(**i as usize) == Some(d))
                {
                    return *i;
                }
                let i = u32::try_from(self.dialogues.len()).unwrap_or(u32::MAX);
                self.dialogues.push(d.clone());
                same.push(i);
                i
            })
            .collect()
    }
}

/// [`serialize`] for a borrowed field.
///
/// # Errors
///
/// The serializer's.
pub(super) fn serialize_ref<S: Serializer>(
    manifest: &&ContentManifest,
    s: S,
) -> Result<S::Ok, S::Error> {
    serialize(manifest, s)
}

/// Writes `manifest` in the saved form.
///
/// # Errors
///
/// The serializer's.
pub(super) fn serialize<S: Serializer>(
    manifest: &ContentManifest,
    s: S,
) -> Result<S::Ok, S::Error> {
    let mut t = Tables::default();
    let mut worlds = Vec::with_capacity(manifest.worlds.len());
    for w in &manifest.worlds {
        let WorldContent {
            path,
            module,
            audio,
            scripts,
            rules,
            combat_animations,
            talk,
            item_templates,
            spawn_templates,
            encounters,
            plot,
            kits,
        } = w;
        let scripts = scripts.as_ref().map(|sc| {
            let ScriptContentRef {
                registry,
                programs,
                dialogues,
                cameras,
            } = sc;
            SavedScripts {
                registry: registry.clone(),
                programs: t.named(programs),
                dialogues: t.dialogues(dialogues),
                cameras: cameras.clone(),
            }
        });
        worlds.push(SavedWorld {
            path: path.clone(),
            module: module.clone(),
            audio: audio.clone(),
            scripts,
            rules: rules.clone(),
            combat_animations: combat_animations.clone(),
            talk: talk.clone(),
            item_templates: t.named(item_templates),
            spawn_templates: t.named(spawn_templates),
            encounters: encounters.clone(),
            plot: plot.clone(),
            kits: t.named(kits),
        });
    }
    Saved {
        named: t.named,
        dialogues: t.dialogues,
        worlds,
    }
    .serialize(s)
}

fn pick<T: Clone, E: serde::de::Error>(table: &[T], indexes: Vec<u32>) -> Result<Vec<T>, E> {
    indexes
        .into_iter()
        .map(|i| {
            table
                .get(i as usize)
                .cloned()
                .ok_or_else(|| E::custom("a content manifest index out of range"))
        })
        .collect()
}

/// Reads the saved form back into a manifest.
///
/// # Errors
///
/// The deserializer's, or an index that names no table entry.
pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ContentManifest, D::Error> {
    let saved = Saved::deserialize(d)?;
    let mut worlds = Vec::with_capacity(saved.worlds.len());
    for w in saved.worlds {
        let scripts = match w.scripts {
            Some(sc) => Some(ScriptContentRef {
                registry: sc.registry,
                programs: pick(&saved.named, sc.programs)?,
                dialogues: pick(&saved.dialogues, sc.dialogues)?,
                cameras: sc.cameras,
            }),
            None => None,
        };
        worlds.push(WorldContent {
            path: w.path,
            module: w.module,
            audio: w.audio,
            scripts,
            rules: w.rules,
            combat_animations: w.combat_animations,
            talk: w.talk,
            item_templates: pick(&saved.named, w.item_templates)?,
            spawn_templates: pick(&saved.named, w.spawn_templates)?,
            encounters: w.encounters,
            plot: w.plot,
            kits: pick(&saved.named, w.kits)?,
        });
    }
    Ok(ContentManifest { worlds })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Holder {
        #[serde(with = "super")]
        content: ContentManifest,
    }

    fn nd(name: &str, digest: &str) -> NamedDigest {
        NamedDigest {
            name: name.into(),
            digest: digest.into(),
        }
    }

    fn world(programs: Vec<NamedDigest>, path: &[&str]) -> WorldContent {
        WorldContent {
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            module: Some("m".into()),
            audio: None,
            scripts: Some(ScriptContentRef {
                registry: "r".into(),
                programs,
                dialogues: vec![DialogueRef {
                    name: "d".into(),
                    digest: "x".into(),
                    audio: vec![Some((5, 's')), None],
                    camera: None,
                    stunts: Vec::new(),
                }],
                cameras: vec![(1, EntityId::new(2, 0))],
            }),
            rules: Some("rules".into()),
            combat_animations: "c".into(),
            talk: None,
            item_templates: vec![nd("i", "1")],
            spawn_templates: Vec::new(),
            encounters: None,
            plot: Some("p".into()),
            kits: vec![nd("a", "1")],
        }
    }

    #[test]
    fn shared_pairs_are_saved_once_and_the_manifest_comes_back_whole() {
        let content = ContentManifest {
            worlds: vec![
                world(vec![nd("a", "1"), nd("b", "2")], &[]),
                world(vec![nd("a", "1"), nd("b", "3")], &["k"]),
            ],
        };
        let before = content.fingerprint("p");
        let holder = Holder { content };
        let bytes = cotoroid_save::native::csb::to_vec(&holder).expect("encodes");
        let tree = cotoroid_save::native::csb::to_value(&bytes).expect("tree");
        let Some(cotoroid_save::native::CsbValue::Seq(named)) = tree.path(&["content", "named"])
        else {
            panic!("named");
        };
        assert_eq!(
            named.len(),
            4,
            "a:1, b:2, i:1, b:3 (a kit a:1 is the program's pair)"
        );
        let Some(cotoroid_save::native::CsbValue::Seq(dialogues)) =
            tree.path(&["content", "dialogues"])
        else {
            panic!("dialogues");
        };
        assert_eq!(dialogues.len(), 1);
        let back: Holder = cotoroid_save::native::csb::from_slice(&bytes).expect("decodes");
        assert_eq!(back, holder);
        assert_eq!(back.content.fingerprint("p"), before);
        assert_eq!(
            cotoroid_save::native::csb::to_vec(&back).expect("again"),
            bytes
        );
    }
}
