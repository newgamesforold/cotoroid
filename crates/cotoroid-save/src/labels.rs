// SPDX-License-Identifier: GPL-3.0-or-later

//! The GFF labels KotOR II adds to a save, as they
//! are **in the file**.
//!
//! A GFF label is at most 16 bytes, so a longer name is cut to its first 16
//! bytes when the game writes it. KotOR I's reader already meets this
//! (`PT_CONTROLLED_NP` for `PT_CONTROLLED_NPC`, `PT_COST_MULT_LIS` for
//! `PT_COST_MULT_LIST`), and the research states KotOR II's names in full, so
//! every label here is written once, already cut, next to the research's name
//! in [`LABELS`]. The test `every_label_is_the_research_name_cut_to_16_bytes`
//! checks that table: no label is longer than [`MAX_LABEL_BYTES`] and each is
//! exactly its research name cut at that length. A label of a reader or a
//! writer that is not in this file must be cut the same way
//! ([`fit`]).
//!
//! The labels are **unverified against a real KotOR II save** (the owner's
//! install holds none); they are the research's, cut.

/// The longest GFF label, in bytes.
pub const MAX_LABEL_BYTES: usize = cotoroid_formats::gff::MAX_LABEL_LEN;

/// A research name cut to what the file holds.
#[must_use]
pub fn fit(research_name: &str) -> &str {
    let mut end = research_name.len().min(MAX_LABEL_BYTES);
    while !research_name.is_char_boundary(end) {
        end -= 1;
    }
    &research_name[..end]
}

// ---- PARTYTABLE.res -------------------------------------------------

/// `PT_PCNAME` (`CExoString`).
pub const PT_PCNAME: &str = "PT_PCNAME";
/// `PT_ITEM_COMPONENT` (`DWORD`), cut.
pub const PT_ITEM_COMPONENT: &str = "PT_ITEM_COMPONEN";
/// `PT_ITEM_CHEMICAL` (`DWORD`).
pub const PT_ITEM_CHEMICAL: &str = "PT_ITEM_CHEMICAL";
/// `PT_SWOOP1` to `PT_SWOOP3` (`DWORD`).
pub const PT_SWOOP: [&str; 3] = ["PT_SWOOP1", "PT_SWOOP2", "PT_SWOOP3"];
/// `PT_NUM_PUPPETS` (`BYTE`).
pub const PT_NUM_PUPPETS: &str = "PT_NUM_PUPPETS";
/// `PT_PUPPETS` (list).
pub const PT_PUPPETS: &str = "PT_PUPPETS";
/// `PT_PUPPET_ID` (`INT`).
pub const PT_PUPPET_ID: &str = "PT_PUPPET_ID";
/// `PT_AVAIL_PUPS` (list of 3).
pub const PT_AVAIL_PUPS: &str = "PT_AVAIL_PUPS";
/// `PT_PUP_AVAIL` (`BYTE`).
pub const PT_PUP_AVAIL: &str = "PT_PUP_AVAIL";
/// `PT_PUP_SELECT` (`BYTE`).
pub const PT_PUP_SELECT: &str = "PT_PUP_SELECT";
/// `PT_INFLUENCE` (list of 12).
pub const PT_INFLUENCE: &str = "PT_INFLUENCE";
/// `PT_NPC_INFLUENCE` (`INT`).
pub const PT_NPC_INFLUENCE: &str = "PT_NPC_INFLUENCE";
/// `PT_DISABLEMAP` (`INT`).
pub const PT_DISABLEMAP: &str = "PT_DISABLEMAP";
/// `PT_DISABLEREGEN` (`INT`).
pub const PT_DISABLEREGEN: &str = "PT_DISABLEREGEN";
/// `FORFEITVIOL` (`INT`).
pub const FORFEITVIOL: &str = "FORFEITVIOL";
/// `FORFEITCONDS` (`INT`).
pub const FORFEITCONDS: &str = "FORFEITCONDS";
/// `PT_CONTROLLED_NPC`, cut (KotOR I's reader uses the same label).
pub const PT_CONTROLLED_NPC: &str = "PT_CONTROLLED_NP";
/// `PT_COST_MULT_LIST`, cut (KotOR I's reader uses the same label).
pub const PT_COST_MULT_LIST: &str = "PT_COST_MULT_LIS";

// ---- savenfo.res ----------------------------------------------------

/// `PCNAME` (`CExoString`).
pub const NFO_PCNAME: &str = "PCNAME";
/// `TIMESTAMP` (`DWORD64`).
pub const NFO_TIMESTAMP: &str = "TIMESTAMP";
/// `REBOOTAUTOSAVE` (`BYTE`).
pub const NFO_REBOOTAUTOSAVE: &str = "REBOOTAUTOSAVE";
/// `PCAUTOSAVE` (`BYTE`).
pub const NFO_PCAUTOSAVE: &str = "PCAUTOSAVE";
/// `STORYHINT0` to `STORYHINT9` (`BYTE`).
pub const NFO_STORYHINT: [&str; 10] = [
    "STORYHINT0",
    "STORYHINT1",
    "STORYHINT2",
    "STORYHINT3",
    "STORYHINT4",
    "STORYHINT5",
    "STORYHINT6",
    "STORYHINT7",
    "STORYHINT8",
    "STORYHINT9",
];
/// `LIVECONTENT` (`BYTE`, a presence mask over `LIVE1..`).
pub const NFO_LIVECONTENT: &str = "LIVECONTENT";
/// `LIVE1` to `LIVE8` (`CExoString`); the mask is a byte, so there are at
/// most eight.
pub const NFO_LIVE: [&str; 8] = [
    "LIVE1", "LIVE2", "LIVE3", "LIVE4", "LIVE5", "LIVE6", "LIVE7", "LIVE8",
];

// ---- creature structs -----------------------------------------------

/// `CurrentForm` (`DWORD`).
pub const CURRENT_FORM: &str = "CurrentForm";
/// `BonusForcePoints` (`INT`), 16 bytes.
pub const BONUS_FORCE_POINTS: &str = "BonusForcePoints";
/// `AssignedPup` (`INT`).
pub const ASSIGNED_PUP: &str = "AssignedPup";
/// `BaseCNPCAlignment` (`CHAR`), cut.
pub const BASE_CNPC_ALIGNMENT: &str = "BaseCNPCAlignmen";
/// `MaxForcePoints` (`SHORT`).
pub const MAX_FORCE_POINTS: &str = "MaxForcePoints";
/// `ItemComponent` (`DWORD`).
pub const ITEM_COMPONENT: &str = "ItemComponent";
/// `Chemicals` (`DWORD`).
pub const CHEMICALS: &str = "Chemicals";
/// `PlayerCreated` (`INT`).
pub const PLAYER_CREATED: &str = "PlayerCreated";
/// `FuryDamageBonus` (`CHAR`), 15 bytes.
pub const FURY_DAMAGE_BONUS: &str = "FuryDamageBonus";
/// `DuplicatingHead` (`BYTE`).
pub const DUPLICATING_HEAD: &str = "DuplicatingHead";
/// `UseBackupHead` (`BYTE`).
pub const USE_BACKUP_HEAD: &str = "UseBackupHead";
/// The prefix of `KnownRemoveList<n>` (a list in a `LvlStatList` entry).
pub const KNOWN_REMOVE_LIST: &str = "KnownRemoveList";

/// Every label of this file with the research's name, for the test that
/// checks the cut. `(research name, label in the file)`.
pub const LABELS: &[(&str, &str)] = &[
    ("PT_PCNAME", PT_PCNAME),
    ("PT_ITEM_COMPONENT", PT_ITEM_COMPONENT),
    ("PT_ITEM_CHEMICAL", PT_ITEM_CHEMICAL),
    ("PT_SWOOP1", PT_SWOOP[0]),
    ("PT_SWOOP2", PT_SWOOP[1]),
    ("PT_SWOOP3", PT_SWOOP[2]),
    ("PT_NUM_PUPPETS", PT_NUM_PUPPETS),
    ("PT_PUPPETS", PT_PUPPETS),
    ("PT_PUPPET_ID", PT_PUPPET_ID),
    ("PT_AVAIL_PUPS", PT_AVAIL_PUPS),
    ("PT_PUP_AVAIL", PT_PUP_AVAIL),
    ("PT_PUP_SELECT", PT_PUP_SELECT),
    ("PT_INFLUENCE", PT_INFLUENCE),
    ("PT_NPC_INFLUENCE", PT_NPC_INFLUENCE),
    ("PT_DISABLEMAP", PT_DISABLEMAP),
    ("PT_DISABLEREGEN", PT_DISABLEREGEN),
    ("FORFEITVIOL", FORFEITVIOL),
    ("FORFEITCONDS", FORFEITCONDS),
    ("PT_CONTROLLED_NPC", PT_CONTROLLED_NPC),
    ("PT_COST_MULT_LIST", PT_COST_MULT_LIST),
    ("PCNAME", NFO_PCNAME),
    ("TIMESTAMP", NFO_TIMESTAMP),
    ("REBOOTAUTOSAVE", NFO_REBOOTAUTOSAVE),
    ("PCAUTOSAVE", NFO_PCAUTOSAVE),
    ("STORYHINT0", NFO_STORYHINT[0]),
    ("STORYHINT1", NFO_STORYHINT[1]),
    ("STORYHINT2", NFO_STORYHINT[2]),
    ("STORYHINT3", NFO_STORYHINT[3]),
    ("STORYHINT4", NFO_STORYHINT[4]),
    ("STORYHINT5", NFO_STORYHINT[5]),
    ("STORYHINT6", NFO_STORYHINT[6]),
    ("STORYHINT7", NFO_STORYHINT[7]),
    ("STORYHINT8", NFO_STORYHINT[8]),
    ("STORYHINT9", NFO_STORYHINT[9]),
    ("LIVECONTENT", NFO_LIVECONTENT),
    ("LIVE1", NFO_LIVE[0]),
    ("LIVE2", NFO_LIVE[1]),
    ("LIVE3", NFO_LIVE[2]),
    ("LIVE4", NFO_LIVE[3]),
    ("LIVE5", NFO_LIVE[4]),
    ("LIVE6", NFO_LIVE[5]),
    ("LIVE7", NFO_LIVE[6]),
    ("LIVE8", NFO_LIVE[7]),
    ("CurrentForm", CURRENT_FORM),
    ("BonusForcePoints", BONUS_FORCE_POINTS),
    ("AssignedPup", ASSIGNED_PUP),
    ("BaseCNPCAlignment", BASE_CNPC_ALIGNMENT),
    ("MaxForcePoints", MAX_FORCE_POINTS),
    ("ItemComponent", ITEM_COMPONENT),
    ("Chemicals", CHEMICALS),
    ("PlayerCreated", PLAYER_CREATED),
    ("FuryDamageBonus", FURY_DAMAGE_BONUS),
    ("DuplicatingHead", DUPLICATING_HEAD),
    ("UseBackupHead", USE_BACKUP_HEAD),
    ("KnownRemoveList", KNOWN_REMOVE_LIST),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_is_the_research_name_cut_to_16_bytes() {
        for (research, label) in LABELS {
            assert!(
                label.len() <= MAX_LABEL_BYTES,
                "{label} is longer than a GFF label can be"
            );
            assert_eq!(*label, fit(research), "{research}");
        }
        // The names that are actually cut.
        let cut: Vec<_> = LABELS.iter().filter(|(r, l)| r != l).collect();
        assert_eq!(cut.len(), 4, "{cut:?}");
        assert_eq!(PT_ITEM_COMPONENT, "PT_ITEM_COMPONEN");
        assert_eq!(BASE_CNPC_ALIGNMENT, "BaseCNPCAlignmen");
        assert_eq!(PT_CONTROLLED_NPC, "PT_CONTROLLED_NP");
        assert_eq!(PT_COST_MULT_LIST, "PT_COST_MULT_LIS");
    }

    #[test]
    fn a_label_a_writer_makes_survives_the_gff_label_limit() {
        // The format layer refuses (or cuts) a label over 16 bytes: the
        // labels of this file must go through it unchanged.
        let mut s = cotoroid_formats::gff::Struct::new(0);
        for (_, label) in LABELS {
            s.push(*label, cotoroid_formats::gff::Value::Byte(1));
        }
        let mut gff = cotoroid_formats::gff::Gff::new(cotoroid_formats::gff::FileType(*b"PT  "));
        gff.root = s;
        let back = cotoroid_formats::gff::Gff::parse(&gff.to_bytes().unwrap()).unwrap();
        for (_, label) in LABELS {
            assert!(back.root.get(label).is_some(), "{label}");
        }
    }

    #[test]
    fn fit_never_splits_a_character() {
        assert_eq!(fit("short"), "short");
        assert_eq!(fit("0123456789abcdefXYZ"), "0123456789abcdef");
        assert_eq!(fit("0123456789abcde\u{e9}"), "0123456789abcde");
    }
}
