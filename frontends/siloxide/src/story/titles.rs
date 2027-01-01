// SPDX-License-Identifier: GPL-3.0-or-later
//! What the films are called. Each game has a table with a name for most of them, by their files.

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceType};
use siloxide::prelude::*;

use crate::menu::{creation, title::Title};

const TABLE: &str = "movies";
/// The films before the title, which are in no table.
const BEFORE: [(&str, &str); 4] = [
    ("legal", "Legal notice"),
    ("biologo", "BioWare"),
    ("leclogo", "LucasArts"),
    ("obsidianent", "Obsidian Entertainment"),
];

/// The names of the films by their files, which are in lower case. A film without one is not there.
#[must_use]
pub fn read(tree: &Tree) -> BTreeMap<String, String> {
    let table = || {
        let profile = tree.resource::<Title>()?.profile.as_ref()?;
        let key = ResourceKey::new(ResRef::new(TABLE).ok()?, ResourceType::TwoDa);
        TwoDa::parse(&profile.audio.manager.resolve(&key).ok()??.bytes).ok()
    };
    let Some((table, talk)) = table().zip(creation::talk(tree)) else {
        return before();
    };
    let mut names = before();
    names.extend(of(&table, |text| {
        talk.text(text).map(|text| text.to_string())
    }));
    names
}

fn before() -> BTreeMap<String, String> {
    BEFORE
        .map(|(film, name)| (film.to_owned(), name.to_owned()))
        .into()
}

fn of(table: &TwoDa, text: impl Fn(u32) -> Option<String>) -> BTreeMap<String, String> {
    let name = |row| {
        let name = text(table.cell_by_name(row, "strrefname")?.trim().parse().ok()?)?;
        let name = name.trim();
        (!name.is_empty()).then(|| name.to_owned())
    };
    let rows = table.rows.iter().enumerate();
    rows.filter_map(|(row, film)| Some((film.label.to_ascii_lowercase(), name(row)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn films_without_a_text_have_no_name() {
        let mut table = TwoDa::new(vec!["strrefname".into()]);
        for (film, text) in [("Syn_A", Some("7")), ("syn_b", None), ("syn_c", Some("8"))] {
            table.push_row(vec![text.map(str::to_owned)]);
            if let Some(row) = table.rows.last_mut() {
                film.clone_into(&mut row.label);
            }
        }
        let names = of(&table, |text| (text == 7).then(|| " The start ".to_owned()));
        assert_eq!(
            names.into_iter().collect::<Vec<_>>(),
            [("syn_a".to_owned(), "The start".to_owned())]
        );
    }
}
