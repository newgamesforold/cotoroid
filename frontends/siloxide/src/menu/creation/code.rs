// SPDX-License-Identifier: GPL-3.0-or-later
//! Characters as a line of text that players can send each other, and those that were kept under a name. The text is the
//! same as that of `frontends/godot/scripts/creation_codes.gd`, so a code from one frontend works in the other.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use cotoroid_frontend::creation::Draft;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use siloxide::app::Folders;
use siloxide::prelude::*;

const VERSION: i64 = 1;
const START: &str = "KCC1-";
/// The longest code that is read, and the most that may come out of it.
const LONGEST_CODE: usize = 4096;
const LONGEST_TEXT: u64 = 8192;
/// The core refuses long names. This only keeps a wrong code from filling the memory.
const LONGEST_NAME: usize = 64;
const MOST_SKILLS: usize = 64;
const MOST_FEATS: usize = 16;

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The code of a character.
#[must_use]
pub fn encode(draft: &Draft) -> String {
    let mut skills = draft.skills.clone();
    skills.sort_unstable();
    let abilities = draft.abilities.map(Vec::from).unwrap_or_default();
    // The keys come out sorted, as the other frontend writes them.
    let text = json!({
        "v": VERSION,
        "class": draft.class.unwrap_or(-1),
        "gender": draft.gender.unwrap_or(1),
        "portrait": draft.portrait.unwrap_or(-1),
        "abilities": abilities,
        "skills": skills,
        "feats": draft.feats,
        "first": draft.first,
        "last": draft.last,
    });
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
    // Writing into memory cannot fail.
    let packed = packer.write_all(text.to_string().as_bytes());
    let packed = packed.and_then(|()| packer.finish()).unwrap_or_default();
    format!("{START}{}", to_base64(&packed))
}

/// The character of a code, or why there is none.
pub fn decode(text: &str) -> Result<Draft, String> {
    let code: String = text
        .chars()
        .filter(|letter| !letter.is_whitespace())
        .collect();
    if code.len() > LONGEST_CODE {
        return Err("The code is too long.".to_owned());
    }
    let body = code.strip_prefix(START).ok_or_else(|| {
        format!("This is not a character build code (it should start with {START}).")
    })?;
    let packed = from_base64(body).ok_or("The code is damaged (not base64).")?;
    if packed.is_empty() {
        return Err("The code is damaged (empty).".to_owned());
    }
    let mut bytes = Vec::new();
    let mut unpacker = ZlibDecoder::new(packed.as_slice()).take(LONGEST_TEXT + 1);
    let is_whole = unpacker.read_to_end(&mut bytes).is_ok();
    if !is_whole || bytes.is_empty() || bytes.len() as u64 > LONGEST_TEXT {
        return Err("The code is damaged (it does not unpack).".to_owned());
    }
    let Ok(Value::Object(all)) = serde_json::from_slice(&bytes) else {
        return Err("The code is damaged (no build inside).".to_owned());
    };
    if all.get("v").and_then(number) != Some(VERSION as i32) {
        return Err("The code is from another version of the creator.".to_owned());
    }
    let row = |key: &str| all.get(key).and_then(number).filter(|row| *row >= 0);
    let name = |key: &str| {
        let name = all.get(key).and_then(Value::as_str).unwrap_or_default();
        name.chars().take(LONGEST_NAME).collect()
    };
    let numbers = |key: &str, most: usize| -> Option<Vec<i32>> {
        match all.get(key) {
            None => Some(Vec::new()),
            Some(Value::Array(all)) if all.len() <= most => all.iter().map(number).collect(),
            Some(_) => None,
        }
    };
    let damaged = |what: &str| format!("The code's {what} are damaged.");
    let abilities = numbers("abilities", 6).ok_or_else(|| damaged("abilities"))?;
    let abilities = match <[i32; 6]>::try_from(abilities) {
        Ok(abilities) => Some(abilities),
        Err(abilities) if abilities.is_empty() => None,
        Err(_) => return Err(damaged("abilities")),
    };
    let skills = match all.get("skills") {
        None => Some(Vec::new()),
        Some(Value::Array(all)) if all.len() <= MOST_SKILLS => all.iter().map(pair).collect(),
        Some(_) => None,
    };
    Ok(Draft {
        class: row("class"),
        gender: Some(row("gender").unwrap_or(1)),
        portrait: row("portrait"),
        abilities,
        skills: skills.ok_or_else(|| damaged("skills"))?,
        feats: numbers("feats", MOST_FEATS).ok_or_else(|| damaged("feats"))?,
        first: name("first"),
        last: name("last"),
    })
}

/// A whole number of a size that could be meant. The other frontend may write it as `3.0`.
fn number(value: &Value) -> Option<i32> {
    let value = value.as_f64()?;
    let is_whole = value.abs() < 1.0e6 && value.fract() == 0.0;
    is_whole.then_some(value as i32)
}

fn pair(value: &Value) -> Option<(i32, i32)> {
    match value.as_array()?.as_slice() {
        [row, ranks] => Some((number(row)?, number(ranks)?)),
        _ => None,
    }
}

fn to_base64(bytes: &[u8]) -> String {
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let at = |at: usize| u32::from(three.get(at).copied().unwrap_or_default());
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for place in 0..4 {
            let six = (bits >> (18 - 6 * place) & 63) as usize;
            text.push(if place <= three.len() {
                char::from(LETTERS[six])
            } else {
                '='
            });
        }
    }
    text
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if text.is_empty() || !text.len().is_multiple_of(4) {
        return None;
    }
    let end = text.len()
        - text
            .iter()
            .rev()
            .take(2)
            .take_while(|b| **b == b'=')
            .count();
    let mut bytes = Vec::new();
    for four in text[..end].chunks(4) {
        let mut bits = 0;
        for place in 0..4 {
            let six = match four.get(place) {
                Some(letter) => LETTERS.iter().position(|known| known == letter)?,
                None => 0,
            };
            bits = bits << 6 | u32::try_from(six).ok()?;
        }
        let three = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
        bytes.extend(three.iter().take(four.len() - 1));
    }
    Some(bytes)
}

/// A character that was kept under a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub code: String,
}

const FILE: &str = "siloxide_characters.json";

fn file(tree: &Tree) -> Option<PathBuf> {
    Some(tree.resource::<Folders>()?.config.join(FILE))
}

/// The characters that were kept, the oldest first.
#[must_use]
pub fn presets(tree: &Tree) -> Vec<Preset> {
    file(tree).map(|file| read(&file)).unwrap_or_default()
}

fn read(file: &Path) -> Vec<Preset> {
    let bytes = fs::read(file).ok();
    bytes
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Keep a character. One of the same name goes.
pub fn keep(tree: &Tree, name: &str, code: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A preset needs a name.".to_owned());
    }
    let mut all = presets(tree);
    match all.iter_mut().find(|preset| preset.name == name) {
        Some(preset) => code.clone_into(&mut preset.code),
        None => all.push(Preset {
            name: name.to_owned(),
            code: code.to_owned(),
        }),
    }
    write(tree, &all)
}

fn write(tree: &Tree, all: &[Preset]) -> Result<(), String> {
    let written = || -> Result<(), BoxError> {
        let file = file(tree).ok_or("there is no folder for it")?;
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(file, serde_json::to_vec_pretty(all)?)?;
        Ok(())
    };
    written().map_err(|error| format!("The presets file could not be written ({error})."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        Draft {
            class: Some(2),
            gender: Some(0),
            portrait: Some(7),
            abilities: Some([10, 14, 12, 16, 8, 14]),
            skills: vec![(4, 2), (1, 4)],
            feats: vec![12],
            first: "Ana".to_owned(),
            last: "Vél".to_owned(),
        }
    }

    #[test]
    fn a_code_holds_all_of_a_character() {
        let code = encode(&draft());
        assert!(code.starts_with("KCC1-"));
        let mut there = draft();
        there.skills.sort_unstable();
        assert_eq!(decode(&code), Ok(there));
        // Mail and chat break lines wherever they like.
        let (one, two) = code.split_at(20);
        assert!(decode(&format!(" {one}\r\n{two} ")).is_ok());
    }

    #[test]
    fn a_code_of_the_recommended_character_leaves_all_to_the_core() {
        let plain = Draft {
            gender: Some(1),
            first: "Ana".to_owned(),
            ..Draft::default()
        };
        assert_eq!(decode(&encode(&plain)), Ok(plain));
    }

    #[test]
    fn what_is_no_code_is_refused_with_a_reason() {
        let pack = |text: &str| {
            let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
            _ = packer.write_all(text.as_bytes());
            format!("{START}{}", to_base64(&packer.finish().unwrap_or_default()))
        };
        for (code, why) in [
            ("hello".to_owned(), "should start with KCC1-"),
            (format!("{START}a!b="), "not base64"),
            (format!("{START}AAAA"), "does not unpack"),
            ("K".repeat(5000), "too long"),
            (pack("[]"), "no build inside"),
            (pack(r#"{"v":2}"#), "another version"),
            (
                pack(r#"{"v":1,"abilities":[1,2]}"#),
                "abilities are damaged",
            ),
            (pack(r#"{"v":1,"skills":[[1]]}"#), "skills are damaged"),
            (pack(r#"{"v":1,"feats":[1.5]}"#), "feats are damaged"),
            (pack(&" ".repeat(9000)), "does not unpack"),
        ] {
            let refused = decode(&code).unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
    }

    #[test]
    fn base64_is_the_usual_one() {
        for (plain, code) in [("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v")] {
            assert_eq!(to_base64(plain.as_bytes()), code);
            assert_eq!(from_base64(code).as_deref(), Some(plain.as_bytes()));
        }
    }
}
