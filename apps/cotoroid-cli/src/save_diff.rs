// SPDX-License-Identifier: GPL-3.0-or-later

//! `saves cotoroid diff A B`: where two saves' payloads differ, by the path of each value. For a
//! seam that came out differently (`chain_cmd`). The payload's encoding names its fields, so
//! this needs no knowledge of the world's types and cannot be out of date with them.

use std::fmt;
use std::fmt::Write as _;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

/// A decoded payload value.
#[derive(Debug, Clone, PartialEq)]
pub enum Tree {
    /// Nothing, or a unit.
    Nil,
    /// A boolean.
    Bool(bool),
    /// An integer.
    Int(i128),
    /// A float.
    Float(f64),
    /// A string or bytes.
    Text(String),
    /// A sequence.
    Seq(Vec<Tree>),
    /// A map or a struct.
    Map(Vec<(Tree, Tree)>),
}

struct TreeVisitor;

impl<'de> Visitor<'de> for TreeVisitor {
    type Value = Tree;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any value")
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Tree, E> {
        Ok(Tree::Bool(v))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Tree, E> {
        Ok(Tree::Int(i128::from(v)))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Tree, E> {
        Ok(Tree::Int(i128::from(v)))
    }
    fn visit_i128<E: de::Error>(self, v: i128) -> Result<Tree, E> {
        Ok(Tree::Int(v))
    }
    fn visit_u128<E: de::Error>(self, v: u128) -> Result<Tree, E> {
        Ok(Tree::Int(i128::try_from(v).unwrap_or(i128::MAX)))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Tree, E> {
        Ok(Tree::Float(v))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Tree, E> {
        Ok(Tree::Text(v.to_owned()))
    }
    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Tree, E> {
        Ok(Tree::Text(format!("{} bytes", v.len())))
    }
    fn visit_none<E: de::Error>(self) -> Result<Tree, E> {
        Ok(Tree::Nil)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Tree, E> {
        Ok(Tree::Nil)
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Tree, D::Error> {
        Tree::deserialize(d)
    }
    fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<Tree, D::Error> {
        Tree::deserialize(d)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Tree, A::Error> {
        let mut out = Vec::new();
        while let Some(v) = seq.next_element()? {
            out.push(v);
        }
        Ok(Tree::Seq(out))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Tree, A::Error> {
        let mut out = Vec::new();
        while let Some(kv) = map.next_entry()? {
            out.push(kv);
        }
        Ok(Tree::Map(out))
    }
}

impl<'de> Deserialize<'de> for Tree {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(TreeVisitor)
    }
}

fn short(t: &Tree) -> String {
    match t {
        Tree::Nil => "nothing".to_owned(),
        Tree::Bool(b) => b.to_string(),
        Tree::Int(i) => i.to_string(),
        Tree::Float(f) => f.to_string(),
        Tree::Text(s) if s.chars().count() <= 40 => s.clone(),
        Tree::Text(s) => format!("text of {} characters", s.chars().count()),
        Tree::Seq(v) => format!("{} items", v.len()),
        Tree::Map(v) => format!("{} fields", v.len()),
    }
}

/// A map key as part of a path.
fn key_text(t: &Tree) -> String {
    match t {
        Tree::Seq(v) => v.iter().map(short).collect::<Vec<_>>().join(","),
        other => short(other),
    }
}

/// Finds the differing leaves, up to `max` of them; `count` holds how many there were.
pub fn differences(
    a: &Tree,
    b: &Tree,
    path: &str,
    max: usize,
    out: &mut Vec<String>,
    count: &mut u64,
) {
    if a == b {
        return;
    }
    let mut note = |line: String, out: &mut Vec<String>| {
        *count += 1;
        if out.len() < max {
            out.push(line);
        }
    };
    match (a, b) {
        (Tree::Seq(x), Tree::Seq(y)) => {
            if x.len() != y.len() {
                note(format!("{path}: {} items, {} items", x.len(), y.len()), out);
            }
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                differences(p, q, &format!("{path}[{i}]"), max, out, count);
            }
        }
        (Tree::Map(x), Tree::Map(y)) => {
            for (k, p) in x {
                match y.iter().find(|(l, _)| l == k) {
                    Some((_, q)) => {
                        differences(p, q, &format!("{path}.{}", key_text(k)), max, out, count);
                    }
                    None => {
                        *count += 1;
                        if out.len() < max {
                            out.push(format!("{path}.{}: only in the first", key_text(k)));
                        }
                    }
                }
            }
            for (k, _) in y {
                if !x.iter().any(|(l, _)| l == k) {
                    *count += 1;
                    if out.len() < max {
                        out.push(format!("{path}.{}: only in the second", key_text(k)));
                    }
                }
            }
        }
        _ => note(format!("{path}: {} , {}", short(a), short(b)), out),
    }
}

/// The report for two payloads.
///
/// # Errors
///
/// A payload that does not decode.
pub fn render(a: &[u8], b: &[u8], max: usize) -> anyhow::Result<String> {
    let ta: Tree = cotoroid_save::native::csb::from_slice(a)
        .map_err(|e| anyhow::anyhow!("the first payload: {e}"))?;
    let tb: Tree = cotoroid_save::native::csb::from_slice(b)
        .map_err(|e| anyhow::anyhow!("the second payload: {e}"))?;
    let mut lines = Vec::new();
    let mut count = 0;
    differences(&ta, &tb, "", max, &mut lines, &mut count);
    let mut out = String::new();
    for l in &lines {
        let _ = writeln!(out, "{l}");
    }
    let _ = writeln!(out, "differences: {count}");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(serde::Serialize)]
    struct S {
        a: u32,
        b: Vec<u32>,
        c: BTreeMap<u32, String>,
    }

    #[test]
    fn two_payloads_differ_by_path() {
        let one = cotoroid_save::native::csb::to_vec(&S {
            a: 1,
            b: vec![1, 2],
            c: BTreeMap::from([(7, "x".to_owned())]),
        })
        .unwrap();
        let two = cotoroid_save::native::csb::to_vec(&S {
            a: 1,
            b: vec![1, 3, 4],
            c: BTreeMap::from([(7, "y".to_owned()), (8, "z".to_owned())]),
        })
        .unwrap();
        assert_eq!(render(&one, &one, 10).unwrap(), "differences: 0\n");
        let text = render(&one, &two, 10).unwrap();
        assert!(text.contains(".b: 2 items, 3 items"), "{text}");
        assert!(text.contains(".b[1]: 2 , 3"), "{text}");
        assert!(text.contains(".c.7: x , y"), "{text}");
        assert!(text.contains(".c.8: only in the second"), "{text}");
        assert!(text.ends_with("differences: 4\n"), "{text}");
        let capped = render(&one, &two, 1).unwrap();
        assert_eq!(capped.lines().count(), 2, "{capped}");
        assert!(capped.ends_with("differences: 4\n"), "{capped}");
    }
}
