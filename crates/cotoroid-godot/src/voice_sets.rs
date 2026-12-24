// SPDX-License-Identifier: GPL-3.0-or-later

//! The voice of a creature: battle cries, attack grunts, pain, death, the
//! answer to a click, lock results. Presentation only: nothing here reaches
//! the core, the protocol or a save.
//!
//! The chain is read from the profile (the one `KotOR.js` follows in
//! `ModuleCreature.loadSoundSet` and reone in `Creature::loadSoundSetFromUTC`).
//! The only resrefs written here are the two sets of the created player, who
//! has no template to name one ([`player_ssf`]):
//!
//! * the creature template (UTC) names `SoundSetFile`, a row of
//!   `soundset.2da` (`0xFFFF` for none);
//! * that row's `resref` column is an SSF file;
//! * each slot of the SSF is a StrRef of `dialog.tlk`, and the entry's sound
//!   is the voice-over WAV.
//!
//! Which slot is meant when is the business of `scripts/creature_voice.gd`
//! (provisional until confirmed against the original game).

use std::collections::BTreeMap;

use cotoroid_core::TalkTable;
use cotoroid_formats::gff::Gff;
use cotoroid_formats::ssf::{SLOT_NAMES, Ssf};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

/// `SoundSetFile` value meaning "no sound set".
pub const NO_SOUND_SET: i128 = 0xFFFF;

/// One creature's voice: slot name (`SLOT_NAMES`) to lowercase voice-over
/// resref. A slot with no StrRef, no talk-table entry or no sound is absent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VoiceSet {
    /// Slot name to resref.
    pub lines: BTreeMap<String, String>,
    /// Named slots that had a StrRef but nothing to play (no talk-table
    /// entry, or one without a sound): counted, never silent.
    pub unresolved: usize,
}

/// The voice of the sound set that `ssf` describes. `sound_of` gives the
/// voice-over resref of a StrRef.
#[must_use]
pub fn voice_of_ssf(ssf: &Ssf, sound_of: impl Fn(u32) -> Option<String>) -> VoiceSet {
    let mut set = VoiceSet::default();
    for (slot, name) in SLOT_NAMES.iter().enumerate() {
        let Some(strref) = ssf.strref(slot) else {
            continue;
        };
        match sound_of(strref).filter(|r| !r.is_empty()) {
            Some(resref) => {
                set.lines.insert((*name).to_owned(), resref);
            }
            None => set.unresolved += 1,
        }
    }
    set
}

fn read_2da(manager: &ResourceManager, name: &str) -> Option<TwoDa> {
    let key = ResourceKey::new(ResRef::new(name).ok()?, ResourceType::TwoDa);
    TwoDa::parse(&manager.resolve(&key).ok()??.bytes).ok()
}

/// The SSF resref of `soundset.2da` row `row` (`resref` column), lowercase.
#[must_use]
pub fn ssf_name(table: &TwoDa, row: usize) -> Option<String> {
    let v = table.cell_by_name(row, "resref")?.trim();
    (!v.is_empty() && v != "****").then(|| v.to_ascii_lowercase())
}

/// The voice of `soundset.2da` row `row`, read through the resource stack.
/// Empty when anything on the chain is missing (a synthetic module has none
/// of it).
#[must_use]
pub fn resolve_row(manager: &ResourceManager, talk: Option<&TalkTable>, row: usize) -> VoiceSet {
    let (Some(talk), Some(table)) = (talk, read_2da(manager, "soundset")) else {
        return VoiceSet::default();
    };
    let Some(name) = ssf_name(&table, row) else {
        return VoiceSet::default();
    };
    let ssf = ResRef::new(&name)
        .ok()
        .and_then(|r| {
            manager
                .resolve(&ResourceKey::new(r, ResourceType::Ssf))
                .ok()
                .flatten()
        })
        .and_then(|found| Ssf::parse(&found.bytes).ok());
    match ssf {
        Some(ssf) => voice_of_ssf(&ssf, |s| talk.sound_resref(s)),
        None => VoiceSet::default(),
    }
}

/// The `SoundSetFile` of creature template `template`, `None` when the
/// template is missing, unreadable or names no set.
#[must_use]
pub fn template_sound_set(manager: &ResourceManager, template: &str) -> Option<usize> {
    let found = manager
        .resolve(&ResourceKey::new(
            ResRef::new(template).ok()?,
            ResourceType::Utc,
        ))
        .ok()??;
    let gff = Gff::parse(&found.bytes).ok()?;
    let row = gff.root.get_integer("SoundSetFile")?;
    if row == NO_SOUND_SET {
        return None;
    }
    usize::try_from(row).ok()
}

/// The voice of creature template `template`.
#[must_use]
pub fn resolve(manager: &ResourceManager, talk: Option<&TalkTable>, template: &str) -> VoiceSet {
    match template_sound_set(manager, template) {
        Some(row) => resolve_row(manager, talk, row),
        None => VoiceSet::default(),
    }
}

/// The SSF of the created player's sound set by gender (0 male, 1 female).
/// The player has no template to name a set, and character creation offers no
/// voice. Design decision: these two, of the four
/// `soundset.2da` rows made for the player they are the two whose lines are
/// playable in the K1CP stack. Provisional until confirmed against the original game.
#[must_use]
pub fn player_ssf(gender: i32) -> Option<&'static str> {
    match gender {
        0 => Some("p_playermw"),
        1 => Some("p_playerfw"),
        _ => None,
    }
}

/// The first row of `soundset.2da` whose `resref` column is the SSF `name`.
#[must_use]
pub fn row_of_ssf(table: &TwoDa, name: &str) -> Option<usize> {
    (0..table.rows.len()).find(|&row| ssf_name(table, row).as_deref() == Some(name))
}

/// The voice of the created player of `gender`. Empty when the gender has no
/// set or the table has no such row; the frontend counts that as a creature
/// without a voice.
#[must_use]
pub fn resolve_player(
    manager: &ResourceManager,
    talk: Option<&TalkTable>,
    gender: i32,
) -> VoiceSet {
    let row = player_ssf(gender)
        .zip(read_2da(manager, "soundset"))
        .and_then(|(name, table)| row_of_ssf(&table, name));
    match row {
        Some(row) => resolve_row(manager, talk, row),
        None => VoiceSet::default(),
    }
}

/// How many of one kind of sound the mixer lets play at once, from one row of
/// `prioritygroups.2da` (`maxplaying`, `volume`, `interrupt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PriorityGroup {
    /// Most sounds of the group playing at once (0: the table gives none).
    pub max_playing: u32,
    /// Group volume, 0 to 127.
    pub volume: u32,
    /// The sound may not be interrupted.
    pub no_interrupt: bool,
    /// Pitch variance in thousandths of an octave (`playbackvariance`).
    pub variance_permille: u32,
}

/// The rows of `prioritygroups.2da` that carry voices. The table's own
/// comment says its row order matches hardcoded constants of the sound
/// engine and may not change; the numbers are those `KotOR.js` names in
/// `AudioPriorityGroup` (8 player chat, 9 non-player chat, 16 and 17 the
/// large and the medium and small creature vocalisations).
pub const PRIORITY_ROWS: [(&str, usize); 4] = [
    ("player_chat", 8),
    ("non_player_chat", 9),
    ("large_creature", 16),
    ("small_creature", 17),
];

/// Full-volume and cutoff radius in metres of each voice channel:
/// inside the first a line is at full gain, between the two it fades linearly,
/// at or beyond the second it is culled. By group name.
pub const CHANNEL_RADII: [(&str, f32, f32); 4] = [
    ("player_chat", 5.0, 20.0),
    ("non_player_chat", 5.0, 20.0),
    ("large_creature", 30.0, 50.0),
    ("small_creature", 15.0, 25.0),
];

/// The channel a creature's line goes to: the controlled
/// creature `player_chat`, any other party member `non_player_chat`, and every
/// other creature by its `appearance.2da` `soundapptype`: above 3 the large
/// channel, else (also when unknown) the small one.
#[must_use]
pub fn channel_for(controlled: bool, party: bool, soundapptype: Option<i32>) -> &'static str {
    if controlled {
        "player_chat"
    } else if party {
        "non_player_chat"
    } else if soundapptype.is_some_and(|t| t > 3) {
        "large_creature"
    } else {
        "small_creature"
    }
}

/// The `soundapptype` of `appearance.2da` row `appearance`.
#[must_use]
pub fn soundapptype(manager: &ResourceManager, appearance: i32) -> Option<i32> {
    let table = read_2da(manager, "appearance")?;
    let row = usize::try_from(appearance).ok()?;
    table.cell_by_name(row, "soundapptype")?.trim().parse().ok()
}

/// The voice priority groups present in `table`, by name.
#[must_use]
pub fn priority_groups(table: &TwoDa) -> BTreeMap<String, PriorityGroup> {
    let number = |row: usize, column: &str| -> Option<u32> {
        table.cell_by_name(row, column)?.trim().parse().ok()
    };
    PRIORITY_ROWS
        .iter()
        .filter_map(|(name, row)| {
            let max_playing = number(*row, "maxplaying")?;
            Some((
                (*name).to_owned(),
                PriorityGroup {
                    max_playing,
                    volume: number(*row, "volume").unwrap_or(127).min(127),
                    no_interrupt: number(*row, "interrupt").unwrap_or(0) != 0,
                    variance_permille: table
                        .cell_by_name(*row, "playbackvariance")
                        .and_then(|v| v.trim().parse::<f32>().ok())
                        .map_or(0, |v| (v.clamp(0.0, 1.0) * 1000.0).round() as u32),
                },
            ))
        })
        .collect()
}

/// The voice priority groups of the profile's `prioritygroups.2da`; empty
/// when the table is missing.
#[must_use]
pub fn resolve_priority_groups(manager: &ResourceManager) -> BTreeMap<String, PriorityGroup> {
    read_2da(manager, "prioritygroups")
        .map(|t| priority_groups(&t))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::twoda::TwoDaRow;

    fn table(columns: &[&str], rows: &[&[&str]]) -> TwoDa {
        TwoDa {
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            rows: rows
                .iter()
                .enumerate()
                .map(|(i, r)| TwoDaRow {
                    label: i.to_string(),
                    cells: r
                        .iter()
                        .map(|c| (*c != "****").then(|| (*c).to_owned()))
                        .collect(),
                })
                .collect(),
        }
    }

    #[test]
    fn slots_become_named_lines_and_unresolved_ones_are_counted() {
        let mut ssf = Ssf::new_empty();
        ssf.slots[9] = 100; // attack_grunt_1
        ssf.slots[12] = 101; // pain_grunt_1
        ssf.slots[15] = 102; // dead: its entry has no sound
        ssf.slots[24] = 103; // unlock_success
        let set = voice_of_ssf(&ssf, |s| match s {
            100 => Some("a_grunt".into()),
            101 => Some("a_pain".into()),
            103 => Some("a_unlock".into()),
            _ => None,
        });
        assert_eq!(set.lines.len(), 3);
        assert_eq!(set.lines["attack_grunt_1"], "a_grunt");
        assert_eq!(set.lines["pain_grunt_1"], "a_pain");
        assert_eq!(set.lines["unlock_success"], "a_unlock");
        assert!(!set.lines.contains_key("dead"));
        assert_eq!(set.unresolved, 1);
    }

    #[test]
    fn extra_slots_beyond_the_named_ones_are_not_played() {
        // Slots 28 and up are unnamed and kept raw.
        let mut ssf = Ssf::new_empty();
        ssf.slots.push(7);
        let set = voice_of_ssf(&ssf, |_| Some("x".into()));
        assert!(set.lines.is_empty());
        assert_eq!(set.unresolved, 0);
    }

    #[test]
    fn the_set_file_comes_from_the_resref_column_in_lowercase() {
        let t = table(&["label", "resref"], &[&["a", "SS_Male_1"], &["b", "****"]]);
        assert_eq!(ssf_name(&t, 0).as_deref(), Some("ss_male_1"));
        assert_eq!(ssf_name(&t, 1), None);
        assert_eq!(ssf_name(&t, 9), None);
    }

    #[test]
    fn the_created_player_takes_the_set_of_their_gender() {
        let t = table(
            &["label", "resref"],
            &[
                &["a", "****"],
                &["fb", "p_playerfb"],
                &["fw", "P_PlayerFW"],
                &["mw", "p_playermw"],
            ],
        );
        let row = |gender| player_ssf(gender).and_then(|name| row_of_ssf(&t, name));
        assert_eq!(row(0), Some(3));
        assert_eq!(row(1), Some(2));
        assert_eq!(row(2), None, "no set for another gender");
        let without = table(&["label", "resref"], &[&["a", "other"]]);
        assert_eq!(row_of_ssf(&without, "p_playerfw"), None);
    }

    #[test]
    fn channels_follow_control_party_and_soundapptype() {
        assert_eq!(channel_for(true, true, Some(9)), "player_chat");
        assert_eq!(channel_for(false, true, Some(9)), "non_player_chat");
        assert_eq!(channel_for(false, false, Some(4)), "large_creature");
        assert_eq!(channel_for(false, false, Some(3)), "small_creature");
        assert_eq!(channel_for(false, false, None), "small_creature");
        for (name, full, cutoff) in CHANNEL_RADII {
            assert!(full < cutoff, "{name}");
        }
    }

    #[test]
    fn priority_groups_read_their_rows_and_skip_missing_ones() {
        let mut rows: Vec<Vec<String>> = (0..10)
            .map(|_| vec!["0".into(), "0".into(), "0".into(), "0".into()])
            .collect();
        rows[8] = vec!["3".into(), "100".into(), "1".into(), "0.05".into()];
        rows[9] = vec!["5".into(), "999".into(), "0".into(), "0".into()];
        let refs: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect();
        let slices: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
        let t = table(
            &["maxplaying", "volume", "interrupt", "playbackvariance"],
            &slices,
        );
        let groups = priority_groups(&t);
        // Rows 16 and 17 do not exist in this table.
        assert_eq!(groups.len(), 2);
        assert_eq!(
            groups["player_chat"],
            PriorityGroup {
                max_playing: 3,
                volume: 100,
                no_interrupt: true,
                variance_permille: 50
            }
        );
        assert_eq!(groups["non_player_chat"].volume, 127, "volume is clamped");
    }
}
