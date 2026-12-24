// SPDX-License-Identifier: GPL-3.0-or-later

//! The profile's talk table, the text-length rule and token resolution.
//!
//! The core never stores or hashes talk-table text, and no event or snapshot
//! carries any. A talk table attached to a world
//! ([`crate::World::attach_talk_table`]) serves three purposes:
//!
//! * the **text-length rule** of the line timer reads the byte length of a
//!   talk-table entry (a number; ADR-0018 decision 5);
//! * the **dialogue text query** (ADR-0016 decision 6) resolves the current
//!   line and its replies for display, substituting the custom tokens that
//!   were in force when the line was entered (`<CUSTOMn>`), and the player's
//!   name tokens `<FullName>`, `<FirstName>` and `<LastName>` when the player
//!   has a name (ADR-0044); without one they, and every other token, are left
//!   as written.
//! * the **item text** of the inventory, equipment and store queries (ADR-0025
//!   amendment 2, `items/text.rs`) resolves an item's name and description.
//!
//! Attaching a talk table changes the length of lines without voice-over or
//! `Delay`, so two runs compare equal only when both attach the same table
//! (the CLI and the Godot adapter both attach the profile's `dialog.tlk`).

use std::fmt;
use std::sync::Arc;

use cotoroid_formats::gff::LocString;
use cotoroid_formats::tlk::{TlkError, TlkIndex};
use cotoroid_protocol::TokenValue;

use crate::creature::PlayerName;

/// A parsed talk table with its bytes.
#[derive(Clone)]
pub struct TalkTable {
    index: TlkIndex,
    data: Arc<[u8]>,
    digest: String,
    notes_hidden: bool,
}

impl fmt::Debug for TalkTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TalkTable")
            .field("entries", &self.index.len())
            .field("digest", &self.digest)
            .finish()
    }
}

impl TalkTable {
    /// Parses a `dialog.tlk`.
    ///
    /// # Errors
    ///
    /// The bytes are not a talk table.
    pub fn parse(bytes: Vec<u8>) -> Result<Self, TlkError> {
        let index = TlkIndex::parse(&bytes)?;
        let digest = super::library::sha256_hex(&bytes);
        Ok(Self {
            index,
            data: Arc::from(bytes.into_boxed_slice()),
            digest,
            notes_hidden: false,
        })
    }

    /// The table with its writers' notes hidden or not
    /// (`GameTraits::braces_hold_notes`): every text and text length then
    /// reads as if the notes were not there ([`without_notes`]).
    #[must_use]
    pub fn hiding_notes(mut self, hidden: bool) -> Self {
        self.notes_hidden = hidden;
        self
    }

    /// Whether [`Self::hiding_notes`] is on.
    #[must_use]
    pub fn notes_hidden(&self) -> bool {
        self.notes_hidden
    }

    /// Whether entry `strref` has text and all of it is writers' notes.
    #[must_use]
    pub fn only_notes(&self, strref: u32) -> bool {
        self.holds_note(strref) && self.text(strref).is_some_and(|t| t.is_empty())
    }

    /// Whether notes are hidden and entry `strref` may hold one.
    fn holds_note(&self, strref: u32) -> bool {
        self.notes_hidden
            && self
                .index
                .text_bytes(&self.data, strref)
                .is_some_and(|b| b.contains(&b'{'))
    }

    /// The table's language id (the header field).
    #[must_use]
    pub fn language_id(&self) -> u32 {
        self.index.language_id()
    }

    /// SHA-256 of the file (lowercase hex).
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// No entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// The byte length of an entry's text (`None`: no such entry or no
    /// text). Of a text with hidden notes, the characters that are left.
    #[must_use]
    pub fn text_len(&self, strref: u32) -> Option<u64> {
        let e = self.index.entry(strref)?;
        if self.holds_note(strref) {
            let left = self.text(strref)?.chars().count();
            return Some(u64::try_from(left).unwrap_or(u64::MAX));
        }
        e.has_text().then_some(u64::from(e.length))
    }

    /// An entry's voice-over resref, lowercase (`None`: no such entry or no
    /// sound). The sound sets of creatures (SSF) name their lines by StrRef
    /// and the sound lives here (presentation only).
    #[must_use]
    pub fn sound_resref(&self, strref: u32) -> Option<String> {
        self.index
            .entry(strref)?
            .sound()
            .map(|r| r.to_text().to_ascii_lowercase())
    }

    /// An entry's text, decoded, without its notes when they are hidden.
    #[must_use]
    pub fn text(&self, strref: u32) -> Option<String> {
        let text = self.index.text(&self.data, strref).ok().flatten()?;
        Some(if self.notes_hidden {
            without_notes(text)
        } else {
            text
        })
    }
}

/// `text` without its writers' notes: each `{` up to the next `}` goes, and
/// where one went, the spaces round what is left. A brace without its partner
/// stays, and a text without notes is returned as it was.
#[must_use]
pub fn without_notes(text: String) -> String {
    let mut out = String::new();
    let mut rest = text.as_str();
    let mut found = false;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        out.push_str(&rest[..open]);
        rest = &rest[open + close + 1..];
        found = true;
    }
    if !found {
        return text;
    }
    out.push_str(rest);
    out.trim().to_owned()
}

/// `text` as it stands in a resource itself (not in the talk table), for
/// display: without its writers' notes when `talk` hides them.
#[must_use]
pub fn own_text(talk: Option<&TalkTable>, text: &str) -> String {
    let text = text.to_owned();
    if talk.is_some_and(TalkTable::notes_hidden) {
        without_notes(text)
    } else {
        text
    }
}

/// Whether a node's text is there but holds nothing except writers' notes, so
/// that the player is shown no words (`talk` hides notes).
#[must_use]
pub fn only_notes(talk: Option<&TalkTable>, text: Option<&LocString>) -> bool {
    let (Some(talk), Some(text)) = (talk.filter(|t| t.notes_hidden), text) else {
        return false;
    };
    if let Some(s) = text.strref
        && talk.text_len(s).is_some()
    {
        return talk.only_notes(s);
    }
    text.substrings
        .first()
        .is_some_and(|s| s.text.contains('{') && without_notes(s.text.clone()).is_empty())
}

/// Whether a node's text names an entry that `talk` has but that holds no
/// words, and the node brings none of its own: a line left blank on purpose,
/// unlike a reference the table does not have.
#[must_use]
pub fn blank_reference(talk: Option<&TalkTable>, text: Option<&LocString>) -> bool {
    let (Some(talk), Some(text)) = (talk, text) else {
        return false;
    };
    text.strref.is_some_and(|s| {
        (s as usize) < talk.len() && talk.text(s).is_none_or(|t| t.trim().is_empty())
    }) && text.substrings.iter().all(|s| s.text.trim().is_empty())
}

/// The length in characters of a node's text: the talk-table entry when it
/// has text, else the first embedded substring, else 0 for a blank entry of
/// the table ([`blank_reference`]). `None` when unknown.
#[must_use]
pub fn text_chars(talk: Option<&TalkTable>, text: Option<&LocString>) -> Option<u64> {
    let text = text?;
    if let (Some(t), Some(s)) = (talk, text.strref)
        && let Some(n) = t.text_len(s)
    {
        return Some(n);
    }
    text.substrings
        .first()
        .map(|s| u64::try_from(own_text(talk, &s.text).chars().count()).unwrap_or(u64::MAX))
        .or_else(|| blank_reference(talk, Some(text)).then_some(0))
}

/// A node's text for display: the talk-table entry, else the first embedded
/// substring, with `<CUSTOMn>` replaced by the token values and the player's
/// name tokens by `name` ([`substitute_name`]). Empty for a blank entry of
/// the table ([`blank_reference`]); `None` for a text that cannot be found.
#[must_use]
pub fn resolve(
    talk: Option<&TalkTable>,
    text: Option<&LocString>,
    tokens: &[TokenValue],
    name: Option<&PlayerName>,
) -> Option<String> {
    let text = text?;
    let raw = text
        .strref
        .and_then(|s| talk.and_then(|t| t.text(s)))
        .or_else(|| Some(own_text(talk, &text.substrings.first()?.text)))
        .or_else(|| blank_reference(talk, Some(text)).then(String::new))?;
    Some(substitute_name(&substitute(&raw, tokens), name))
}

/// The player-name tokens (ADR-0044): `<FullName>` (first, a space, last),
/// `<FirstName>` and `<LastName>`, matched exactly as written. The content's
/// conversations were not counted for other name tokens (no inspection
/// command reads talk-table text), so these three are the supported set.
pub const NAME_TOKENS: [&str; 3] = ["<FullName>", "<FirstName>", "<LastName>"];

/// Replaces the player-name tokens with `name`; with no name the text is
/// returned as it was.
#[must_use]
pub fn substitute_name(raw: &str, name: Option<&PlayerName>) -> String {
    let Some(name) = name else {
        return raw.to_owned();
    };
    raw.replace(NAME_TOKENS[0], &name.full())
        .replace(NAME_TOKENS[1], &name.first)
        .replace(NAME_TOKENS[2], &name.last)
}

/// Replaces every `<CUSTOMn>` whose number has a value; other tokens stay.
#[must_use]
pub fn substitute(raw: &str, tokens: &[TokenValue]) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("<CUSTOM") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "<CUSTOM".len()..];
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        let closes = after[digits.len()..].starts_with('>');
        let value = digits
            .parse::<i32>()
            .ok()
            .filter(|_| closes)
            .and_then(|n| tokens.iter().find(|t| t.number == n));
        if let Some(v) = value {
            out.push_str(&v.value);
            rest = &after[digits.len() + 1..];
        } else {
            out.push_str("<CUSTOM");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_tokens_are_substituted_and_others_kept() {
        let tokens = vec![TokenValue {
            number: 3,
            value: "x".into(),
        }];
        assert_eq!(substitute("a<CUSTOM3>b", &tokens), "axb");
        assert_eq!(substitute("<CUSTOM4>", &tokens), "<CUSTOM4>");
        assert_eq!(substitute("<CUSTOM3", &tokens), "<CUSTOM3");
        assert_eq!(substitute("<FullName>", &tokens), "<FullName>");
        assert_eq!(substitute("<CUSTOM3><CUSTOM3>", &tokens), "xx");
    }

    #[test]
    fn notes_in_braces_are_cut_out_and_lone_braces_stay() {
        let cut = |s: &str| without_notes(s.to_owned());
        assert_eq!(cut("{angry}Go away."), "Go away.");
        assert_eq!(cut("[Tag] {angry} Go. {beat} Now."), "[Tag]  Go.  Now.");
        assert_eq!(cut("{a}{b} "), "");
        assert_eq!(cut(" as { it is"), " as { it is");
        assert_eq!(cut("as } it {is} "), "as } it");
        assert_eq!(cut(""), "");
    }

    #[test]
    fn a_blank_entry_of_the_table_is_no_words_and_a_missing_one_is_unknown() {
        use cotoroid_formats::tlk::{Tlk, TlkRecord};
        let mut tlk = Tlk::new(0);
        tlk.entries.push(TlkRecord::with_text("Go.").unwrap());
        // An entry whose flags name no text, and one whose text is a space.
        let mut unset = TlkRecord::with_text("").unwrap();
        unset.flags = 0;
        tlk.entries.push(unset);
        tlk.entries.push(TlkRecord::with_text(" ").unwrap());
        let talk = TalkTable::parse(tlk.to_bytes().unwrap()).unwrap();
        let at = |strref: u32| LocString {
            strref: Some(strref),
            ..LocString::default()
        };
        let shown = |strref| resolve(Some(&talk), Some(&at(strref)), &[], None);
        assert!(!blank_reference(Some(&talk), Some(&at(0))));
        assert!(blank_reference(Some(&talk), Some(&at(1))));
        assert!(blank_reference(Some(&talk), Some(&at(2))));
        assert_eq!(shown(1).as_deref(), Some(""));
        assert_eq!(text_chars(Some(&talk), Some(&at(1))), Some(0));
        // Beyond the table, or without one, nothing is known.
        assert!(!blank_reference(Some(&talk), Some(&at(3))));
        assert!(!blank_reference(None, Some(&at(1))));
        assert_eq!(shown(3), None);
        assert_eq!(text_chars(Some(&talk), Some(&at(3))), None);
    }

    #[test]
    fn a_table_hides_notes_only_when_told_to_and_counts_what_is_left() {
        use cotoroid_formats::tlk::{Tlk, TlkRecord};
        let mut tlk = Tlk::new(0);
        for text in ["{shout}Halt", "{camera pans}", "plain "] {
            tlk.entries.push(TlkRecord::with_text(text).unwrap());
        }
        let shown = TalkTable::parse(tlk.to_bytes().unwrap()).unwrap();
        assert_eq!(shown.text(0).as_deref(), Some("{shout}Halt"));
        assert_eq!(shown.text_len(1), Some(13));
        assert!(!shown.only_notes(1));
        let hidden = shown.hiding_notes(true);
        assert_eq!(hidden.text(0).as_deref(), Some("Halt"));
        assert_eq!(hidden.text_len(0), Some(4));
        assert_eq!(hidden.text_len(1), Some(0));
        assert!(hidden.only_notes(1) && !hidden.only_notes(0));
        assert_eq!(hidden.text(2).as_deref(), Some("plain "));
        assert_eq!(hidden.text_len(2), Some(6));
        assert_eq!(hidden.text(3), None);
        let own = |text: &str| LocString {
            strref: None,
            substrings: vec![cotoroid_formats::gff::LocSubstring {
                id: 0,
                text: text.into(),
            }],
        };
        assert!(only_notes(Some(&hidden), Some(&own("{x}"))));
        assert!(!only_notes(Some(&hidden), Some(&own(""))));
        assert!(!only_notes(None, Some(&own("{x}"))));
        assert_eq!(text_chars(Some(&hidden), Some(&own("{x}ab"))), Some(2));
        assert_eq!(
            resolve(Some(&hidden), Some(&own("{x}ab")), &[], None).as_deref(),
            Some("ab")
        );
    }

    #[test]
    fn an_entrys_sound_is_its_lowercase_resref_and_absent_without_the_bit() {
        use cotoroid_formats::resref::ResRef16;
        use cotoroid_formats::tlk::{Tlk, TlkRecord};
        let mut tlk = Tlk::new(0);
        tlk.entries.push(TlkRecord::with_text("a").unwrap());
        tlk.entries.push(
            TlkRecord::with_text("b")
                .unwrap()
                .with_sound(ResRef16::new("VO_Grunt").unwrap()),
        );
        let table = TalkTable::parse(tlk.to_bytes().unwrap()).unwrap();
        assert_eq!(table.sound_resref(0), None);
        assert_eq!(table.sound_resref(1).as_deref(), Some("vo_grunt"));
        assert_eq!(table.sound_resref(2), None);
    }

    #[test]
    fn name_tokens_take_the_players_name_and_stay_without_one() {
        let name = PlayerName {
            first: "Ana".into(),
            last: "Vel".into(),
        };
        let raw = "Hi <FullName>, or <FirstName> of <LastName>. <PlayerName>";
        assert_eq!(
            substitute_name(raw, Some(&name)),
            "Hi Ana Vel, or Ana of Vel. <PlayerName>"
        );
        assert_eq!(substitute_name(raw, None), raw);
        let first_only = PlayerName {
            first: "Ana".into(),
            last: String::new(),
        };
        assert_eq!(
            substitute_name("<FullName>|<LastName>", Some(&first_only)),
            "Ana|"
        );
        // Custom tokens first, then the name; a custom value is not re-read
        // as a name token's source but its text is substituted too.
        let tokens = vec![TokenValue {
            number: 1,
            value: "<FirstName>".into(),
        }];
        let loc = LocString {
            strref: None,
            substrings: vec![cotoroid_formats::gff::LocSubstring {
                id: 0,
                text: "<CUSTOM1>!".into(),
            }],
        };
        assert_eq!(
            resolve(None, Some(&loc), &tokens, Some(&name)).as_deref(),
            Some("Ana!")
        );
        assert_eq!(
            resolve(None, Some(&loc), &tokens, None).as_deref(),
            Some("<FirstName>!")
        );
    }
}
