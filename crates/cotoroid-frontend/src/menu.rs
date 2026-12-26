// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free pieces of the main menu (title scene), which runs before any
//! module is loaded: the module a new game starts in, the colour palette of a
//! `.gui` layout, and the sound a `guisounds.2da` label names. The Godot
//! wrappers on `CotoroidWorld` (`new_game_module`, `gui_palette`,
//! `gui_sound`) call these over the opened profile's resource stack.

use cotoroid_formats::gff::{Gff, Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::ResolvedConfig;

/// The module a new game starts in when the configuration names none: the
/// original engine's fixed start (the Endar Spire's command deck).
/// Provisional: not yet checked against the original game. The
/// `new_game_module` key of `config/local.paths.toml` overrides it.
pub const NEW_GAME_MODULE: &str = "end_m01aa";

/// The module a new game starts in: the configured `new_game_module` (already
/// lowercased by the resolver, the active game's), else the active game's
/// default ([`cotoroid_resources::GameTraits::default_new_game_module`];
/// [`NEW_GAME_MODULE`] for KotOR I). `None` is a configuration that could
/// not be read, which gives KotOR I's constant.
#[must_use]
pub fn new_game_module(config: Option<&ResolvedConfig>) -> String {
    match config {
        Some(c) => c
            .new_game_module
            .clone()
            .unwrap_or_else(|| c.game.traits().default_new_game_module.to_owned()),
        None => NEW_GAME_MODULE.to_owned(),
    }
}

/// The three colours a menu theme takes from a GUI layout. Each is `None` when
/// the layout has no usable colour for that role.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GuiPalette {
    /// The `TEXT`/`COLOR` colour.
    pub text: Option<[f32; 3]>,
    /// The `BORDER`/`COLOR` colour.
    pub border: Option<[f32; 3]>,
    /// The `HILIGHT`/`COLOR` colour.
    pub highlight: Option<[f32; 3]>,
}

/// Counts of the colours seen for one role, in first-seen order.
#[derive(Debug, Default)]
struct Tally(Vec<([f32; 3], u32)>);

impl Tally {
    fn add(&mut self, colour: [f32; 3]) {
        // A negative component is "unset" (-1); pure black is the default fill
        // of every control and says nothing about the theme.
        if colour.iter().any(|c| *c < 0.0) || colour.iter().all(|c| *c == 0.0) {
            return;
        }
        let same = |seen: &[f32; 3]| {
            seen.iter()
                .zip(&colour)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        };
        match self.0.iter_mut().find(|(seen, _)| same(seen)) {
            Some((_, n)) => *n += 1,
            None => self.0.push((colour, 1)),
        }
    }

    /// The most frequent colour; the first seen wins a tie.
    fn best(&self) -> Option<[f32; 3]> {
        let mut best: Option<([f32; 3], u32)> = None;
        for &(colour, n) in &self.0 {
            if best.is_none_or(|(_, top)| n > top) {
                best = Some((colour, n));
            }
        }
        best.map(|(colour, _)| colour)
    }
}

#[derive(Debug, Default)]
struct Tallies {
    text: Tally,
    border: Tally,
    highlight: Tally,
}

fn walk(s: &Struct, tallies: &mut Tallies) {
    for field in &s.fields {
        if let Value::Struct(inner) = &field.value {
            let tally = match field.label.as_str() {
                "TEXT" => Some(&mut tallies.text),
                "BORDER" => Some(&mut tallies.border),
                "HILIGHT" => Some(&mut tallies.highlight),
                _ => None,
            };
            if let (Some(tally), Some(colour)) = (tally, inner.get_vector("COLOR")) {
                tally.add(colour);
            }
        }
    }
    for field in &s.fields {
        match &field.value {
            Value::Struct(inner) => walk(inner, tallies),
            Value::List(items) => {
                for item in items {
                    walk(item, tallies);
                }
            }
            _ => {}
        }
    }
}

/// The palette of a parsed `.gui`: for each of the `TEXT`, `BORDER` and
/// `HILIGHT` structs carrying a `COLOR` vector anywhere in the control tree
/// (the root `CONTROLS` list, nested `CONTROLS`, `PROTOITEM`, `SCROLLBAR`, ...),
/// the most frequent colour. Vectors with a negative component (unset) and pure
/// black are ignored. A tie goes to the colour seen first in tree order (a
/// struct's own role fields before its children, fields in file order).
#[must_use]
pub fn gui_palette(gff: &Gff) -> GuiPalette {
    let mut tallies = Tallies::default();
    walk(&gff.root, &mut tallies);
    GuiPalette {
        text: tallies.text.best(),
        border: tallies.border.best(),
        highlight: tallies.highlight.best(),
    }
}

/// The `soundresref` of the `guisounds.2da` row whose `label` equals `label`
/// (case-insensitive), lowercased; empty when the row is missing or the cell is
/// blank (`****`).
#[must_use]
pub fn gui_sound_ref(table: &TwoDa, label: &str) -> String {
    (0..table.row_count())
        .find(|&row| {
            table
                .cell_by_name(row, "label")
                .is_some_and(|l| l.eq_ignore_ascii_case(label))
        })
        .and_then(|row| table.cell_by_name(row, "soundresref"))
        .filter(|cell| *cell != "****")
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::FileType;

    fn control(roles: &[(&str, [f32; 3])]) -> Struct {
        let mut c = Struct::new(1);
        for (label, colour) in roles {
            let mut s = Struct::new(0);
            s.push("COLOR", Value::Vector(*colour));
            c.push(*label, Value::Struct(Box::new(s)));
        }
        c
    }

    fn empty() -> Gff {
        Gff::new(FileType(*b"GUI "))
    }

    fn gui(controls: Vec<Struct>) -> Gff {
        let mut g = empty();
        g.root.push("CONTROLS", Value::List(controls));
        g
    }

    const A: [f32; 3] = [0.1, 0.2, 0.3];
    const B: [f32; 3] = [0.4, 0.5, 0.6];

    #[test]
    fn most_frequent_colour_wins_across_nesting() {
        let mut parent = control(&[("TEXT", B), ("BORDER", A)]);
        parent.push(
            "CONTROLS",
            Value::List(vec![control(&[("TEXT", A)]), control(&[("TEXT", A)])]),
        );
        let mut scroll = Struct::new(2);
        scroll.push(
            "PROTOITEM",
            Value::Struct(Box::new(control(&[("HILIGHT", B)]))),
        );
        parent.push("SCROLLBAR", Value::Struct(Box::new(scroll)));
        let p = gui_palette(&gui(vec![parent]));
        assert_eq!(p.text, Some(A));
        assert_eq!(p.border, Some(A));
        assert_eq!(p.highlight, Some(B));
    }

    #[test]
    fn unset_and_black_are_ignored_and_missing_roles_are_none() {
        let g = gui(vec![
            control(&[("TEXT", [-1.0, 0.5, 0.5]), ("BORDER", [0.0, 0.0, 0.0])]),
            control(&[("TEXT", [0.0, 0.0, 0.0])]),
            control(&[("TEXT", B)]),
        ]);
        let p = gui_palette(&g);
        assert_eq!(p.text, Some(B));
        assert_eq!(p.border, None);
        assert_eq!(p.highlight, None);
        assert_eq!(gui_palette(&empty()), GuiPalette::default());
    }

    #[test]
    fn a_tie_goes_to_the_first_seen() {
        let g = gui(vec![
            control(&[("TEXT", B)]),
            control(&[("TEXT", A)]),
            control(&[("TEXT", A)]),
            control(&[("TEXT", B)]),
        ]);
        assert_eq!(gui_palette(&g).text, Some(B));
    }

    #[test]
    fn gui_sound_looks_up_label_case_insensitively() {
        let mut t = TwoDa::new(vec!["label".into(), "soundresref".into()]);
        t.push_row(vec![
            Some("Clicked_Default".into()),
            Some("Syn_Click".into()),
        ]);
        t.push_row(vec![Some("Blank".into()), Some("****".into())]);
        assert_eq!(gui_sound_ref(&t, "clicked_default"), "syn_click");
        assert_eq!(gui_sound_ref(&t, "blank"), "");
        assert_eq!(gui_sound_ref(&t, "nope"), "");
    }

    #[test]
    fn new_game_module_falls_back_to_the_constant() {
        assert_eq!(new_game_module(None), NEW_GAME_MODULE);
        let home = std::env::temp_dir();
        let env = std::collections::BTreeMap::from([(
            "KOTOR_LAB_ROOT".to_owned(),
            home.to_string_lossy().into_owned(),
        )]);
        let cli = cotoroid_resources::CliOverrides::default();
        let plain = cotoroid_resources::resolve(None, &env, Some(&home), &cli).expect("resolves");
        assert_eq!(new_game_module(Some(&plain)), "end_m01aa");
        let file = cotoroid_resources::LocalPaths {
            new_game_module: Some("syn_start".into()),
            ..cotoroid_resources::LocalPaths::default()
        };
        let set =
            cotoroid_resources::resolve(Some(&file), &env, Some(&home), &cli).expect("resolves");
        assert_eq!(new_game_module(Some(&set)), "syn_start");
    }
}
