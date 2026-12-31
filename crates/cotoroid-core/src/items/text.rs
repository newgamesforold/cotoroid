// SPDX-License-Identifier: GPL-3.0-or-later

//! Item text (ADR-0025 amendment 2, protocol v20): the name and the two
//! descriptions of an item, as a `CExoLocString` each, and how a talk table
//! resolves them.
//!
//! * The text of an item made from a template **stays in the template**
//!   (`ItemStatic::templates`, content, re-read by name on restore). An item
//!   that carries its own fields (read from an original save, which has no
//!   template to look up) keeps its three strings in [`Item::text`] and
//!   saves them with it; a world without such items saves the bytes it saved
//!   before.
//! * Which description applies is chosen from the data alone (the item's
//!   `identified` flag and whether each description has a reference or an
//!   embedded string), never from the talk table, so the references a view
//!   reports are the same in every language.
//! * A string resolves as the dialogue text does (`dialogue/text.rs`): the
//!   talk-table entry of the reference when the table has text for it, else
//!   an embedded substring. The substring is the one whose language is the
//!   table's (gender 0 first), else the first.
//! * Nothing here is saved, hashed or reported as text by the core's step:
//!   the strings are produced by [`World::item_text`] for a query answer.
//!
//! [`Item::text`]: super::Item

use cotoroid_formats::gff::LocString;
use cotoroid_formats::uti::Uti;
use cotoroid_protocol::{ItemId, ItemText};
use serde::{Deserialize, Serialize};

use crate::dialogue::text::substitute_name;

use crate::dialogue::TalkTable;
use crate::dialogue::text::own_text;
use crate::world::World;

/// One `CExoLocString`, as stored: a reference and the embedded substrings
/// (`language * 2 + gender`, text).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocText {
    /// The talk-table reference, when the string has one.
    pub strref: Option<u32>,
    /// The embedded substrings, in file order.
    pub embedded: Vec<(u32, String)>,
}

impl LocText {
    /// The stored form of a parsed string.
    #[must_use]
    pub fn from_loc(loc: &LocString) -> Self {
        Self {
            strref: loc.strref,
            embedded: loc
                .substrings
                .iter()
                .map(|s| (s.id, s.text.clone()))
                .collect(),
        }
    }

    /// No reference and no embedded text: the string says nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.strref.is_none() && self.embedded.iter().all(|(_, t)| t.is_empty())
    }

    /// The text in one language only: the talk-table entry of the reference
    /// when the table has non-empty text for it, else the embedded substring of
    /// the table's language (English without a table), the masculine or neutral
    /// form first. `None` when there is no text in that language.
    #[must_use]
    pub fn in_language(&self, talk: Option<&TalkTable>) -> Option<String> {
        if let (Some(t), Some(s)) = (talk, self.strref)
            && let Some(text) = t.text(s).filter(|x| !x.is_empty())
        {
            return Some(text);
        }
        let language = talk.map_or(0, TalkTable::language_id);
        self.embedded
            .iter()
            .filter(|(id, t)| id / 2 == language && !t.is_empty())
            .min_by_key(|(id, _)| id % 2)
            .map(|(_, t)| own_text(talk, t))
    }

    /// The text for display: the talk-table entry of the reference when the
    /// table has non-empty text for it, else an embedded substring (the
    /// table's language first, gender 0 first, else the first non-empty).
    #[must_use]
    pub fn resolve(&self, talk: Option<&TalkTable>) -> Option<String> {
        if let (Some(t), Some(s)) = (talk, self.strref)
            && let Some(text) = t.text(s).filter(|x| !x.is_empty())
        {
            return Some(text);
        }
        let usable = || self.embedded.iter().filter(|(_, t)| !t.is_empty());
        if let Some(t) = talk {
            let language = t.language_id();
            if let Some((_, text)) = usable()
                .filter(|(id, _)| id / 2 == language)
                .min_by_key(|(id, _)| id % 2)
            {
                return Some(own_text(talk, text));
            }
        }
        usable().next().map(|(_, t)| own_text(talk, t))
    }
}

/// The three strings of an item.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemTexts {
    /// `LocalizedName`.
    pub name: LocText,
    /// `Description`: shown while the item is not identified.
    pub description: LocText,
    /// `DescIdentified`: shown once it is.
    pub desc_identified: LocText,
}

impl ItemTexts {
    /// The strings of a UTI; `None` when it has none.
    #[must_use]
    pub fn from_uti(uti: &Uti) -> Option<Self> {
        let loc = |l: &Option<LocString>| l.as_ref().map(LocText::from_loc).unwrap_or_default();
        let texts = Self {
            name: loc(&uti.name),
            description: loc(&uti.description),
            desc_identified: loc(&uti.desc_identified),
        };
        (!texts.is_empty()).then_some(texts)
    }

    /// All three strings say nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.name.is_empty() && self.description.is_empty() && self.desc_identified.is_empty()
    }

    /// The description that applies (ADR-0025 amendment 2): the
    /// identified one for an identified item, the plain one otherwise; the
    /// other when the first says nothing.
    #[must_use]
    pub fn description_for(&self, identified: bool) -> &LocText {
        let (first, second) = if identified {
            (&self.desc_identified, &self.description)
        } else {
            (&self.description, &self.desc_identified)
        };
        if first.is_empty() { second } else { first }
    }
}

impl World {
    /// The strings of an item: the template's, else the item's own.
    fn item_texts(&self, id: ItemId) -> Option<ItemTexts> {
        self.texts_of(self.items.store.get(id)?)
    }

    fn texts_of(&self, item: &super::Item) -> Option<ItemTexts> {
        match item.template.as_ref() {
            Some(t) => self
                .items
                .stat
                .templates
                .get(t)
                .and_then(ItemTexts::from_uti),
            None => item.text.as_deref().cloned(),
        }
    }

    /// The text of an item as an event carries it: the identified flag and
    /// the references, no resolved string. The same in every language.
    #[must_use]
    pub fn item_text_refs(&self, id: ItemId) -> ItemText {
        let Some(item) = self.items.store.get(id) else {
            return ItemText::default();
        };
        let identified = item.identified;
        let texts = self.item_texts(id).unwrap_or_default();
        ItemText {
            identified,
            name_ref: texts.name.strref,
            description_ref: texts.description_for(identified).strref,
            name: None,
            description: None,
        }
    }

    /// The text of an item as a query answers it: the references and the
    /// strings resolved through the attached talk table (`None` for a string
    /// the table and the item's embedded text cannot give).
    #[must_use]
    pub fn item_text(&self, id: ItemId) -> ItemText {
        let mut text = self.item_text_refs(id);
        let Some(item) = self.items.store.get(id) else {
            return text;
        };
        if let Some(texts) = self.item_texts(id) {
            let talk = self.talk.as_deref();
            text.name = self.named(texts.name.resolve(talk));
            text.description = self.named(texts.description_for(item.identified).resolve(talk));
        }
        text.name = self.display_name(text.name, &item.tag, item.base_item);
        text
    }

    /// The text of an item that is not in the store (an installed
    /// upgrade), resolved like [`Self::item_text`].
    #[must_use]
    pub(crate) fn text_of_item(&self, item: &super::Item) -> ItemText {
        let texts = self.texts_of(item).unwrap_or_default();
        let talk = self.talk.as_deref();
        ItemText {
            identified: item.identified,
            name_ref: texts.name.strref,
            description_ref: texts.description_for(item.identified).strref,
            name: self.display_name(
                self.named(texts.name.resolve(talk)),
                &item.tag,
                item.base_item,
            ),
            description: self.named(texts.description_for(item.identified).resolve(talk)),
        }
    }

    /// The text with the player's name in place of its tokens (ADR-0044): KotOR II has items named after the player.
    fn named(&self, text: Option<String>) -> Option<String> {
        let sheet = self.player().and_then(|player| self.sheet(player));
        let name = sheet.and_then(|sheet| sheet.name.as_ref());
        text.map(|text| substitute_name(&text, name))
    }
}

/// Whether a resolved name is a script identifier and not text for a
/// player: empty, the item's own tag written as an identifier is (all in
/// one case: `SYNSWORD` or `holocron`, but not `Holocron`, the real name of
/// the plot item tagged `holocron`), or one word with an underscore (a
/// resref such as a developer's placeholder in the talk table).
fn is_identifier_name(name: &str, tag: &str) -> bool {
    let n = name.trim();
    let mixed_case = n.chars().any(char::is_uppercase) && n.chars().any(char::is_lowercase);
    n.is_empty()
        || (n.eq_ignore_ascii_case(tag.trim()) && !mixed_case)
        || (n.contains('_') && !n.contains(char::is_whitespace))
}

impl World {
    /// The name of a base item (`baseitems.2da` `name`) through the talk
    /// table; `None` without rules, a reference or text.
    fn base_item_name(&self, base_item: i32) -> Option<String> {
        let row = self
            .rules
            .as_ref()?
            .base_items
            .get(cotoroid_rules::BaseItemId(u32::try_from(base_item).ok()?))?;
        let r = u32::try_from(row.name_strref?).ok()?;
        let text = self.talk.as_deref()?.text(r)?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// The name a player sees: the resolved item name, unless it is missing
    /// or only an identifier (the tag or a resref-like string), in which
    /// case the base item's name; the identifier itself only when even that
    /// is unavailable (so a row is never blank).
    fn display_name(&self, resolved: Option<String>, tag: &str, base_item: i32) -> Option<String> {
        match resolved {
            Some(n) if !is_identifier_name(&n, tag) => Some(n),
            other => self.base_item_name(base_item).or(other),
        }
    }
}
