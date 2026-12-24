// SPDX-License-Identifier: GPL-3.0-or-later

//! The saved GIT: made readable by the content loader's GIT view, compared
//! with the content GIT, and its objects' inline blueprints (ADR-0021
//! decision 2, "objects").
//!
//! A saved GIT object is a complete object struct with no template reference
//! (observed: no `TemplateResRef` on any saved object of the four Endar
//! Spire saves). The GIT view of `cotoroid-formats` needs the template field,
//! so [`sanitize`] adds an empty one, which the view reads as "no template";
//! the module loader then uses the struct itself as the blueprint
//! ([`inline_template`]). An object the view still cannot read (a missing
//! position, a mistyped field) is dropped and counted, never a panic and
//! never an error for the whole save.

use std::collections::BTreeMap;

use cotoroid_formats::blueprint::{Blueprint, BlueprintKind};
use cotoroid_formats::gff::{Field, FileType, Gff, ResRef as GffResRef, Struct, Value};
use cotoroid_formats::git::{Git, GitKind, GitObject};
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

use super::report::ObjectReport;
use crate::geometry::quantise_mm;

/// The blueprint kind of a GIT kind (`None` for cameras).
fn blueprint_kind(kind: GitKind) -> Option<BlueprintKind> {
    Some(match kind {
        GitKind::Creature => BlueprintKind::Utc,
        GitKind::Door => BlueprintKind::Utd,
        GitKind::Placeable => BlueprintKind::Utp,
        GitKind::Waypoint => BlueprintKind::Utw,
        GitKind::Trigger => BlueprintKind::Utt,
        GitKind::Sound => BlueprintKind::Uts,
        GitKind::Encounter => BlueprintKind::Ute,
        GitKind::Store => BlueprintKind::Utm,
        GitKind::Camera => return None,
    })
}

fn resource_type(kind: BlueprintKind) -> ResourceType {
    match kind {
        BlueprintKind::Utc => ResourceType::Utc,
        BlueprintKind::Utd => ResourceType::Utd,
        BlueprintKind::Utp => ResourceType::Utp,
        BlueprintKind::Utw => ResourceType::Utw,
        BlueprintKind::Utt => ResourceType::Utt,
        BlueprintKind::Uts => ResourceType::Uts,
        BlueprintKind::Ute => ResourceType::Ute,
        BlueprintKind::Utm => ResourceType::Utm,
    }
}

/// The template field of a GIT kind (as the GIT view reads it).
fn template_label(kind: GitKind) -> Option<&'static str> {
    match kind {
        GitKind::Camera => None,
        GitKind::Store => Some("ResRef"),
        _ => Some("TemplateResRef"),
    }
}

/// The blueprint of a saved GIT object: the object's own struct read as a
/// template of its kind. `None` for cameras and for a struct that lacks a
/// field the blueprint view requires (counted by the caller).
pub(crate) fn inline_template(object: &GitObject) -> Option<Blueprint> {
    let kind = blueprint_kind(object.kind)?;
    let gff = Gff {
        file_type: FileType(kind.file_type()),
        root: object.fields.clone(),
    };
    Blueprint::from_gff(&gff, kind).ok()
}

/// The saved GIT made readable by the GIT view, and what that took.
#[derive(Debug, Clone)]
pub(crate) struct Sanitized {
    /// The GIT the module loader reads.
    pub(crate) gff: Gff,
    /// The view of it.
    pub(crate) git: Git,
}

fn readable(kind: GitKind, s: &Struct) -> bool {
    let mut probe = Gff::new(FileType(*b"GIT "));
    probe
        .root
        .push(kind.list_label(), Value::List(vec![s.clone()]));
    Git::from_gff(&probe).is_ok()
}

/// Makes the saved GIT readable: adds an empty template field to objects
/// without one, drops objects the view cannot read and root fields of the
/// wrong type, and counts all three in `report`.
pub(crate) fn sanitize(saved: &Gff, report: &mut ObjectReport) -> Sanitized {
    let mut out = Gff {
        file_type: saved.file_type,
        root: Struct::new(saved.root.id),
    };
    for field in &saved.root.fields {
        let kind = GitKind::ALL
            .into_iter()
            .find(|k| k.list_label() == field.label);
        match (kind, &field.value) {
            (Some(kind), Value::List(items)) => {
                let mut keep = Vec::with_capacity(items.len());
                for item in items {
                    let mut s = item.clone();
                    if let Some(label) = template_label(kind)
                        && s.get(label).is_none()
                    {
                        s.push(label, Value::ResRef(GffResRef::new("")));
                        report.inline += 1;
                    }
                    if readable(kind, &s) {
                        keep.push(s);
                    } else {
                        *report.unreadable.entry(kind.name()).or_insert(0) += 1;
                    }
                }
                out.root
                    .fields
                    .push(Field::new(field.label.clone(), Value::List(keep)));
            }
            (Some(_), _) => report.fields_dropped += 1,
            (None, value) if field.label == "AreaProperties" => {
                if matches!(value, Value::Struct(_)) {
                    out.root.fields.push(field.clone());
                } else {
                    report.fields_dropped += 1;
                }
            }
            (None, _) => out.root.fields.push(field.clone()),
        }
    }
    // Every remaining field is readable on its own, so the whole view is.
    let git = Git::from_gff(&out).unwrap_or(Git {
        objects: Vec::new(),
        area_properties: None,
        other_fields: Vec::new(),
        notes: Vec::new(),
    });
    for kind in GitKind::ALL {
        let n = git.count(kind);
        if n > 0 {
            report.saved.insert(kind.name(), n);
        }
    }
    Sanitized { gff: out, git }
}

/// What a matched pair is compared on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Facts {
    position: [i32; 3],
    open: Option<bool>,
    locked: Option<bool>,
}

fn facts(object: &GitObject) -> Facts {
    let flag = |label: &str| object.fields.get_integer(label).map(|v| v != 0);
    let open = match object.kind {
        GitKind::Door => flag("OpenState"),
        GitKind::Placeable => flag("Open"),
        _ => None,
    };
    let locked = match object.kind {
        GitKind::Door | GitKind::Placeable => flag("Locked"),
        _ => None,
    };
    Facts {
        position: object.position.map(quantise_mm),
        open,
        locked,
    }
}

/// The tag of a content GIT object ([`crate::module::placed_tag`]).
fn content_tag(manager: &ResourceManager, object: &GitObject) -> Option<String> {
    let own = object.tag.as_deref().filter(|t| !t.trim().is_empty());
    let template = match object.kind {
        _ if own.is_none() => template_tag(manager, object),
        GitKind::Trigger | GitKind::Door => template_tag(manager, object),
        _ => None,
    };
    crate::module::placed_tag(manager.game(), object.kind, own, template.as_deref())
        .map(|t| t.trim().to_ascii_lowercase())
}

fn template_tag(manager: &ResourceManager, object: &GitObject) -> Option<String> {
    let kind = blueprint_kind(object.kind)?;
    let name = ResRef::new(object.template.as_deref()?).ok()?;
    let bytes = manager
        .resolve(&ResourceKey::new(name, resource_type(kind)))
        .ok()??
        .bytes;
    let gff = Gff::parse(&bytes).ok()?;
    gff.root.get_string("Tag").map(|t| t.trim().to_owned())
}

fn saved_tag(object: &GitObject) -> Option<String> {
    object.tag.as_deref().map(|t| t.trim().to_ascii_lowercase())
}

type Key = (GitKind, String);

/// Pairs the saved and content objects of one key: first each saved object
/// with a content object at the same position (in list order), then the
/// rest in list order, marked as moved.
fn pair_up<'a>(a: &'a [Facts], b: &'a [Facts]) -> Vec<(&'a Facts, &'a Facts, bool)> {
    let mut used = vec![false; b.len()];
    let mut pairs = Vec::new();
    let mut rest = Vec::new();
    for x in a {
        match (0..b.len()).find(|&j| !used[j] && b[j].position == x.position) {
            Some(j) => {
                used[j] = true;
                pairs.push((x, &b[j], false));
            }
            None => rest.push(x),
        }
    }
    let mut free = (0..b.len()).filter(|&j| !used[j]);
    for x in rest {
        if let Some(j) = free.next() {
            pairs.push((x, &b[j], true));
        }
    }
    pairs
}

/// The content GIT of `area`, when it is there and readable.
fn content_git(manager: &ResourceManager, area: &str) -> Option<Git> {
    let name = ResRef::new(area).ok()?;
    let found = manager
        .resolve(&ResourceKey::new(name, ResourceType::Git))
        .ok()??;
    Git::from_gff(&Gff::parse(&found.bytes).ok()?).ok()
}

/// Where each saved object that stays in its place stands in the content
/// GIT's list of its kind: the index of the content object of the same kind,
/// tag and position, `None` for one the area does not place. The original
/// writes a list in an order of its own, so a saved index says nothing about
/// the content. Creatures are left out (they move, and the dead are missing),
/// and everything when the content GIT cannot be read.
pub(crate) fn content_indices(
    manager: &ResourceManager,
    area: &str,
    saved: &Git,
) -> ContentIndices {
    let mut out = ContentIndices::new();
    let Some(content) = content_git(manager, area) else {
        return out;
    };
    let stays = |o: &&GitObject| !matches!(o.kind, GitKind::Creature | GitKind::Camera);
    let place = |o: &GitObject, tag: Option<String>| {
        (o.kind, tag.unwrap_or_default(), o.position.map(quantise_mm))
    };
    let mut theirs: BTreeMap<_, std::collections::VecDeque<usize>> = BTreeMap::new();
    for o in content.objects.iter().filter(stays) {
        theirs
            .entry(place(o, content_tag(manager, o)))
            .or_default()
            .push_back(o.index);
    }
    for o in saved.objects.iter().filter(stays) {
        let index = theirs
            .get_mut(&place(o, saved_tag(o)))
            .and_then(std::collections::VecDeque::pop_front)
            .and_then(|i| u32::try_from(i).ok());
        out.insert((o.kind, o.index), index);
    }
    out
}

/// The content GIT's index of a saved object, by kind and saved index
/// ([`content_indices`]).
pub(crate) type ContentIndices = BTreeMap<(GitKind, usize), Option<u32>>;

/// Compares the saved objects with the content GIT of `area` by kind and tag
/// (a multiset: the n-th saved object of a key pairs with the n-th content
/// object of that key).
pub(crate) fn compare(
    manager: &ResourceManager,
    area: &str,
    saved: &Git,
    report: &mut ObjectReport,
) {
    let Some(content) = content_git(manager, area) else {
        report.content_unreadable = true;
        return;
    };
    let mut theirs: BTreeMap<Key, Vec<Facts>> = BTreeMap::new();
    for o in &content.objects {
        *report.content.entry(o.kind.name()).or_insert(0) += 1;
        let tag = content_tag(manager, o).unwrap_or_default();
        theirs.entry((o.kind, tag)).or_default().push(facts(o));
    }
    let mut ours: BTreeMap<Key, Vec<Facts>> = BTreeMap::new();
    for o in &saved.objects {
        let tag = saved_tag(o).unwrap_or_default();
        ours.entry((o.kind, tag)).or_default().push(facts(o));
    }
    let empty = Vec::new();
    let keys: std::collections::BTreeSet<&Key> = theirs.keys().chain(ours.keys()).collect();
    for key in keys {
        let a = ours.get(key).unwrap_or(&empty);
        let b = theirs.get(key).unwrap_or(&empty);
        let name = key.0.name();
        let pairs = a.len().min(b.len());
        let add = |map: &mut BTreeMap<&'static str, usize>, n: usize| {
            if n > 0 {
                *map.entry(name).or_insert(0) += n;
            }
        };
        add(&mut report.matched, pairs);
        add(&mut report.save_only, a.len() - pairs);
        add(&mut report.content_only, b.len() - pairs);
        for (x, y, moved) in pair_up(a, b) {
            if moved {
                *report.moved.entry(name).or_insert(0) += 1;
            }
            report.open_changed += usize::from(x.open.unwrap_or(false) != y.open.unwrap_or(false));
            report.lock_changed +=
                usize::from(x.locked.unwrap_or(false) != y.locked.unwrap_or(false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creature(with_template: bool, x: f32) -> Struct {
        let mut s = Struct::new(4);
        if with_template {
            s.push("TemplateResRef", Value::ResRef(GffResRef::new("syn_c")));
        }
        s.push("Tag", Value::ExoString("SYN_A".into()));
        s.push("Appearance_Type", Value::Word(0));
        s.push("XPosition", Value::Float(x));
        s.push("YPosition", Value::Float(0.0));
        s.push("ZPosition", Value::Float(0.0));
        s
    }

    #[test]
    fn objects_without_a_template_are_kept_inline_and_broken_ones_are_dropped() {
        let mut g = Gff::new(FileType(*b"GIT "));
        let mut broken = creature(false, 1.0);
        broken.fields.retain(|f| f.label != "YPosition");
        g.root.push(
            "Creature List",
            Value::List(vec![creature(false, 1.0), broken, creature(true, 2.0)]),
        );
        g.root
            .push("Door List", Value::ExoString("not a list".into()));
        g.root.push("SWVarTable", Value::Struct(Box::default()));
        let mut r = ObjectReport::default();
        let s = sanitize(&g, &mut r);
        assert_eq!(r.inline, 2);
        assert_eq!(r.unreadable.get("creature"), Some(&1));
        assert_eq!(r.fields_dropped, 1);
        assert_eq!(r.saved.get("creature"), Some(&2));
        assert_eq!(s.git.objects.len(), 2);
        assert!(s.git.objects[0].template.is_none());
        let bp = inline_template(&s.git.objects[0]).expect("inline blueprint");
        assert_eq!(bp.appearance, Some(0));
        // The unknown root field is kept.
        assert!(s.gff.root.get("SWVarTable").is_some());
    }
}
