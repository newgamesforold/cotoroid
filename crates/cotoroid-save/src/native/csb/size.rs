// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a CSB blob's bytes go: the encoded size of every value, summed by
//! the path of field names that leads to it, and the subtrees whose bytes
//! repeat. A diagnostic for save size (`saves cotoroid size`). It reads only
//! the blob's own names, so it needs no knowledge of the types and cannot be
//! out of date with them.
//!
//! A path is the field names from the root, joined by `.`, with `[]` for the
//! elements of a sequence, `{}` for the values of a map, `{key}` for its keys
//! and `<Variant>` for the body of an enum variant. An option is its value.
//! Every value's bytes count at its own path, so a parent's bytes include its
//! children's.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use super::{
    CsbError, Decoder, Result, T_BYTES, T_CHAR, T_ENUM, T_F32, T_F64, T_FALSE, T_I, T_I128,
    T_IDENT, T_MAP, T_NONE, T_SEQ, T_SOME, T_STR, T_STRUCT, T_TRUE, T_U, T_U128, T_UNIT,
};

/// The bytes and number of values at one path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PathSize {
    /// Encoded bytes of every value at the path, children included.
    pub bytes: u64,
    /// How many values are at the path.
    pub count: u64,
}

/// A subtree whose encoded bytes occur more than once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repeat {
    /// The path of its first occurrence.
    pub first_path: String,
    /// The encoded size of one copy.
    pub bytes: u64,
    /// How many copies.
    pub count: u64,
    /// How many distinct paths hold a copy.
    pub paths: u64,
}

impl Repeat {
    /// The bytes all copies but one take.
    #[must_use]
    pub const fn extra_bytes(&self) -> u64 {
        self.bytes.saturating_mul(self.count.saturating_sub(1))
    }
}

/// Where a blob's bytes go.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SizeProfile {
    /// The blob's length.
    pub total: u64,
    /// The bytes of the name table at the front.
    pub names: u64,
    /// Bytes and counts by path (the root value is the path `""`).
    pub paths: BTreeMap<String, PathSize>,
    /// For maps with string keys: the bytes of each value, by
    /// `<map path>{=<key>}`.
    pub keyed: BTreeMap<String, u64>,
    /// Subtrees of at least the profile's minimum size that occur more than
    /// once, largest extra bytes first.
    pub repeats: Vec<Repeat>,
    /// For each struct field chosen by the profile's `group` test: the
    /// structs that hold it, grouped by the field's text (a string or a
    /// unit variant), as (count, the structs' bytes), by `<field path>=<text>`.
    pub groups: BTreeMap<String, PathSize>,
}

#[derive(Debug, Default)]
struct Node {
    seg: String,
    parent: usize,
    group: bool,
    size: PathSize,
    children: BTreeMap<String, usize>,
}

#[derive(Debug)]
struct Seen {
    first: usize,
    bytes: u64,
    count: u64,
    nodes: Vec<usize>,
}

struct Walk<'p, 'de> {
    dec: Decoder<'de>,
    nodes: Vec<Node>,
    keyed: BTreeMap<(usize, &'de str), u64>,
    seen: BTreeMap<[u8; 32], Seen>,
    repeat_min: usize,
    group: &'p dyn Fn(&str) -> bool,
    groups: BTreeMap<(usize, &'de str), PathSize>,
}

impl<'de> Walk<'_, 'de> {
    fn child(&mut self, at: usize, seg: &str) -> usize {
        if let Some(&i) = self.nodes.get(at).and_then(|n| n.children.get(seg)) {
            return i;
        }
        let i = self.nodes.len();
        let path = if at == 0 {
            seg.to_owned()
        } else {
            format!("{}.{seg}", self.path(at))
        };
        let group = (self.group)(&path);
        self.nodes.push(Node {
            seg: seg.to_owned(),
            parent: at,
            group,
            ..Node::default()
        });
        if let Some(n) = self.nodes.get_mut(at) {
            n.children.insert(seg.to_owned(), i);
        }
        i
    }

    /// Walks one value at node `at`; returns its text when it is a string
    /// or a unit variant.
    fn value(&mut self, at: usize) -> Result<Option<&'de str>> {
        let start = self.dec.pos;
        let tag = self.dec.byte()?;
        let mut text = None;
        match tag {
            T_UNIT | T_FALSE | T_TRUE | T_NONE => {}
            T_SOME => {
                self.dec.enter()?;
                // An option is its value: walk it at the same node, then
                // take back the count it added there.
                self.value(at)?;
                if let Some(n) = self.nodes.get_mut(at) {
                    n.size.count = n.size.count.saturating_sub(1);
                    n.size.bytes = n.size.bytes.saturating_sub(
                        (self.dec.pos.saturating_sub(start).saturating_sub(1)) as u64,
                    );
                }
                self.dec.leave();
            }
            T_U | T_I => {
                self.dec.varint()?;
            }
            T_U128 | T_I128 => {
                self.dec.take(16)?;
            }
            T_F32 => {
                self.dec.take(4)?;
            }
            T_F64 => {
                self.dec.take(8)?;
            }
            T_CHAR => {
                self.dec.char_body()?;
            }
            T_STR => text = Some(self.dec.str_body()?),
            T_BYTES => {
                let n = self.dec.count(1, "byte length")?;
                self.dec.take(n)?;
            }
            T_SEQ => {
                let n = self.dec.count(1, "elements")?;
                self.dec.enter()?;
                let item = self.child(at, "[]");
                for _ in 0..n {
                    self.value(item)?;
                }
                self.dec.leave();
            }
            T_MAP => {
                let n = self.dec.count(2, "elements")?;
                self.dec.enter()?;
                let key_node = self.child(at, "{key}");
                let value_node = self.child(at, "{}");
                for _ in 0..n {
                    let key = self.value(key_node)?;
                    let from = self.dec.pos;
                    self.value(value_node)?;
                    if let Some(key) = key {
                        *self.keyed.entry((at, key)).or_default() +=
                            self.dec.pos.saturating_sub(from) as u64;
                    }
                }
                self.dec.leave();
            }
            T_STRUCT => {
                let n = self.dec.count(2, "elements")?;
                self.dec.enter()?;
                let mut labels = Vec::new();
                for _ in 0..n {
                    let name = self.dec.name()?;
                    let field = self.child(at, name);
                    let text = self.value(field)?;
                    if let Some(text) = text
                        && self.nodes.get(field).is_some_and(|f| f.group)
                    {
                        labels.push((field, text));
                    }
                }
                self.dec.leave();
                let bytes = self.dec.pos.saturating_sub(start) as u64;
                for label in labels {
                    let g = self.groups.entry(label).or_default();
                    g.count += 1;
                    g.bytes += bytes;
                }
            }
            T_IDENT => text = Some(self.dec.name()?),
            T_ENUM => {
                let name = self.dec.name()?;
                self.dec.enter()?;
                let body = self.child(at, &format!("<{name}>"));
                self.value(body)?;
                self.dec.leave();
            }
            other => return Err(self.dec.unexpected(other, "a value")),
        }
        let end = self.dec.pos;
        let bytes = end.saturating_sub(start);
        if let Some(n) = self.nodes.get_mut(at) {
            n.size.bytes += bytes as u64;
            n.size.count += 1;
        }
        if bytes >= self.repeat_min && tag != T_SOME {
            let span = self
                .dec
                .input
                .get(start..end)
                .ok_or_else(|| CsbError::at(start, "out of range"))?;
            let digest: [u8; 32] = Sha256::digest(span).into();
            let seen = self.seen.entry(digest).or_insert(Seen {
                first: at,
                bytes: bytes as u64,
                count: 0,
                nodes: Vec::new(),
            });
            seen.count += 1;
            if !seen.nodes.contains(&at) {
                seen.nodes.push(at);
            }
        }
        Ok(text)
    }

    fn path(&self, mut at: usize) -> String {
        let mut segs = Vec::new();
        while at != 0 {
            let Some(n) = self.nodes.get(at) else { break };
            segs.push(n.seg.as_str());
            at = n.parent;
        }
        segs.reverse();
        segs.join(".")
    }
}

/// Where the bytes of the blob `bytes` go. Subtrees of at least
/// `repeat_min` bytes (at least 1) are checked for repeats.
///
/// # Errors
///
/// [`CsbError`] as [`super::validate`].
pub fn size_profile(bytes: &[u8], repeat_min: usize) -> Result<SizeProfile> {
    size_profile_grouped(bytes, repeat_min, &|_| false)
}

/// [`size_profile`], and for each struct field whose path passes `group`,
/// the structs that hold it grouped by the field's text
/// ([`SizeProfile::groups`]).
///
/// # Errors
///
/// [`CsbError`] as [`super::validate`].
pub fn size_profile_grouped(
    bytes: &[u8],
    repeat_min: usize,
    group: &dyn Fn(&str) -> bool,
) -> Result<SizeProfile> {
    let dec = Decoder::new(bytes)?;
    let names = dec.pos as u64;
    let mut walk = Walk {
        dec,
        nodes: vec![Node::default()],
        keyed: BTreeMap::new(),
        seen: BTreeMap::new(),
        repeat_min: repeat_min.max(1),
        group,
        groups: BTreeMap::new(),
    };
    walk.value(0)?;
    if walk.dec.pos != walk.dec.input.len() {
        return Err(CsbError::at(
            walk.dec.pos,
            format!("{} trailing bytes", walk.dec.input.len() - walk.dec.pos),
        ));
    }
    let paths = (0..walk.nodes.len())
        .filter_map(|i| {
            let size = walk.nodes.get(i)?.size;
            (size.count > 0).then(|| (walk.path(i), size))
        })
        .collect();
    let keyed = walk
        .keyed
        .iter()
        .map(|((at, key), b)| (format!("{}{{={key}}}", walk.path(*at)), *b))
        .collect();
    let mut repeats: Vec<Repeat> = walk
        .seen
        .values()
        .filter(|s| s.count > 1)
        .map(|s| Repeat {
            first_path: walk.path(s.first),
            bytes: s.bytes,
            count: s.count,
            paths: s.nodes.len() as u64,
        })
        .collect();
    repeats.sort_by(|a, b| {
        b.extra_bytes()
            .cmp(&a.extra_bytes())
            .then_with(|| a.first_path.cmp(&b.first_path))
    });
    let mut groups: BTreeMap<String, PathSize> = BTreeMap::new();
    for ((at, text), size) in &walk.groups {
        let g = groups
            .entry(format!("{}={text}", walk.path(*at)))
            .or_default();
        g.count += size.count;
        g.bytes += size.bytes;
    }
    Ok(SizeProfile {
        total: bytes.len() as u64,
        names,
        paths,
        keyed,
        repeats,
        groups,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::csb::to_vec;
    use proptest::prelude::*;
    use serde::Serialize;

    #[derive(Serialize)]
    struct Table {
        rows: Vec<u32>,
        name: String,
    }

    #[derive(Serialize)]
    struct Part {
        table: Table,
        extra: Option<Vec<u8>>,
    }

    #[derive(Serialize)]
    struct Whole {
        parts: BTreeMap<String, Part>,
        tick: u64,
    }

    fn table() -> Table {
        Table {
            rows: (0..500).collect(),
            name: "t".into(),
        }
    }

    fn whole() -> Whole {
        let mut parts = BTreeMap::new();
        for k in ["a", "b", "c"] {
            parts.insert(
                k.to_owned(),
                Part {
                    table: table(),
                    extra: (k == "a").then(|| vec![1, 2, 3]),
                },
            );
        }
        Whole { parts, tick: 7 }
    }

    #[test]
    fn bytes_add_up_by_path() {
        let blob = to_vec(&whole()).expect("encodes");
        let p = size_profile(&blob, 256).expect("profiles");
        assert_eq!(p.total, blob.len() as u64);
        let root = p.paths.get("").expect("root");
        assert_eq!(root.count, 1);
        assert_eq!(p.names + root.bytes, p.total, "names + root = the blob");
        let parts = p.paths.get("parts").expect("parts").bytes;
        let keys = p.paths.get("parts.{key}").expect("keys").bytes;
        let values = p.paths.get("parts.{}").expect("values").bytes;
        assert!(
            keys + values < parts && parts - keys - values <= 3,
            "tag and count"
        );
        assert_eq!(p.paths.get("parts.{}").expect("values").count, 3);
        assert_eq!(
            p.paths.get("parts.{}.table.rows.[]").expect("rows").count,
            1500
        );
        let extra = p.paths.get("parts.{}.extra").expect("extra");
        assert_eq!(extra.count, 3, "an option counts once, Some or None");
        assert_eq!(
            p.paths.get("parts.{}.extra.[]").expect("bytes").count,
            3,
            "the Some's value is under the option's path"
        );
        let keyed: u64 = ["a", "b", "c"]
            .iter()
            .map(|k| {
                p.keyed
                    .get(&format!("parts{{={k}}}"))
                    .copied()
                    .expect("keyed")
            })
            .sum();
        assert_eq!(keyed, values);
    }

    #[test]
    fn repeated_tables_are_found() {
        let blob = to_vec(&whole()).expect("encodes");
        let p = size_profile(&blob, 256).expect("profiles");
        let r = p
            .repeats
            .iter()
            .find(|r| r.first_path == "parts.{}.table")
            .expect("the table repeats");
        assert_eq!(r.count, 3);
        assert_eq!(r.paths, 1);
        assert_eq!(r.extra_bytes(), 2 * r.bytes);
        let rows = p.paths.get("parts.{}.table").expect("tables").bytes;
        assert_eq!(rows, 3 * r.bytes);
    }

    #[test]
    fn enum_bodies_are_named() {
        #[derive(Serialize)]
        enum Job {
            Wait(u32),
            Go { to: (f32, f32) },
        }
        let blob = to_vec(&vec![Job::Wait(1), Job::Go { to: (1.0, 2.0) }]).expect("encodes");
        let p = size_profile(&blob, 1 << 20).expect("profiles");
        assert_eq!(p.paths.get("[].<Wait>").expect("wait").count, 1);
        assert_eq!(p.paths.get("[].<Go>.to.[]").expect("go").count, 2);
        assert!(p.repeats.is_empty());
    }

    #[test]
    fn structs_group_by_a_field_text() {
        #[derive(Serialize)]
        enum Ty {
            Effect,
            Location,
        }
        #[derive(Serialize)]
        struct Rec {
            ty: Ty,
            name: String,
            args: Vec<u32>,
        }
        let recs = vec![
            Rec {
                ty: Ty::Effect,
                name: "a".into(),
                args: vec![1, 2],
            },
            Rec {
                ty: Ty::Effect,
                name: "b".into(),
                args: vec![],
            },
            Rec {
                ty: Ty::Location,
                name: "a".into(),
                args: vec![3],
            },
        ];
        let blob = to_vec(&recs).expect("encodes");
        let p = size_profile_grouped(&blob, 1 << 20, &|path| path == "[].ty" || path == "[].name")
            .expect("profiles");
        let get = |k: &str| p.groups.get(k).copied().expect(k);
        assert_eq!(get("[].ty=Effect").count, 2);
        assert_eq!(get("[].ty=Location").count, 1);
        assert_eq!(get("[].name=a").count, 2);
        let all = p.paths.get("[]").expect("records").bytes;
        assert_eq!(get("[].ty=Effect").bytes + get("[].ty=Location").bytes, all);
    }

    proptest! {
        #[test]
        fn never_panics_and_agrees_with_validate(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
            let profiled = size_profile(&bytes, 8);
            let validated = super::super::validate(&bytes);
            prop_assert_eq!(profiled.is_ok(), validated.is_ok());
        }
    }
}
