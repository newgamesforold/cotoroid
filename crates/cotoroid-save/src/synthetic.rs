// SPDX-License-Identifier: GPL-3.0-or-later

//! Hand-built synthetic save folders for tests (AGENTS.md rule 1: no game
//! content in the repository). Everything here is invented: resource names,
//! variable names and values carry no relation to the game's data. The layout
//! imitates what `specs/saves.md` documents: the six files, upper-case
//! archive entry names, nested module archives with `Module`, an `are` and a
//! `git`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cotoroid_formats::erf::ErfKind;
use cotoroid_formats::gff::{FileType, Gff, Struct, Value};

use crate::container::{
    ErfArchive, ErfEntry, TYPE_ARE, TYPE_FAC, TYPE_GIT, TYPE_IFO, TYPE_RES, TYPE_SAV, TYPE_UTC,
};
use crate::globals::{GlobalVars, Location};
use crate::info::SaveInfo;
use crate::party::{AvailableNpc, GalaxyMap, JournalEntry, PartyMember, PartyTable};

/// A synthetic nested module archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntheticModule {
    /// The entry name inside `SAVEGAME.sav`.
    pub name: String,
    /// `(class id, level)` of the player in `Mod_PlayerList[0]`.
    pub classes: Vec<(i32, i16)>,
    /// Whether to include `Module.ifo`.
    pub with_ifo: bool,
}

/// A synthetic save folder.
#[derive(Debug, Clone, PartialEq)]
pub struct SyntheticSave {
    /// `savenfo.res`.
    pub info: SaveInfo,
    /// `GLOBALVARS.res`.
    pub globals: GlobalVars,
    /// `PARTYTABLE.res`.
    pub party: PartyTable,
    /// Nested module archives, in table order.
    pub modules: Vec<SyntheticModule>,
    /// `AVAILNPCn` slots to include.
    pub avail_npcs: Vec<u8>,
    /// Creature structs for some of those slots (a slot without one gets
    /// the one-field default).
    pub avail_creatures: std::collections::BTreeMap<u8, Struct>,
    /// `AVAILPUPn` slots to include (KotOR II).
    pub avail_pups: Vec<u8>,
    /// Creature structs for some of those puppet slots.
    pub avail_pup_creatures: std::collections::BTreeMap<u8, Struct>,
    /// Item template resrefs for `INVENTORY.res`.
    pub inventory: Vec<i32>,
    /// Include `PC.utc`.
    pub has_pc: bool,
    /// Write `Screen.tga` (a short dummy; only its size matters).
    pub screen: bool,
    /// Build year/day of the outer archive.
    pub build: (u32, u32),
    /// The folder name.
    pub folder_name: String,
}

fn creature_gff() -> Gff {
    let mut g = Gff::new(FileType(*b"UTC "));
    g.root.push("Tag", Value::ExoString("synthetic".into()));
    g
}

impl SyntheticSave {
    /// A small valid save whose `LASTMODULE` is `last_module`.
    #[must_use]
    pub fn new(last_module: &str) -> Self {
        let mut globals = GlobalVars::new();
        globals.push_boolean("GB_ONE", true);
        globals.push_boolean("GB_TWO", false);
        globals.push_number("GN_ONE", 3);
        globals.push_location(
            "GL_ONE",
            Location {
                position: [1.0, 2.0, 3.0],
                orientation: [0.0, 1.0, 0.0],
            },
        );
        globals.push_string("GS_ONE", "text");
        let party = PartyTable {
            gold: 100,
            xp_pool: 10,
            played_seconds: Some(61),
            controlled_npc: Some(-1),
            solo_mode: false,
            cheat_used: false,
            declared_members: 1,
            members: vec![PartyMember {
                id: 1,
                is_leader: false,
            }],
            available_npcs: vec![
                AvailableNpc {
                    available: true,
                    selectable: true,
                };
                2
            ],
            ai_state: Some(0),
            follow_state: Some(0),
            galaxy_map: Some(GalaxyMap {
                points: 1,
                planet_mask: 1,
                selected: 0,
            }),
            pazaak_cards: vec![0; 3],
            pazaak_side_list: vec![0; 2],
            tutorial_shown: vec![0x01, 0, 0, 0, 0, 0],
            journal_sort_order: Some(0),
            journal: vec![JournalEntry {
                plot_id: "synthetic_plot".into(),
                state: 1,
                date: 0,
                time: 0,
            }],
            feedback_messages: 0,
            dialogue_messages: 0,
            cost_multipliers: 0,
            player_name: None,
            components: None,
            chemicals: None,
            swoop: [None; 3],
            declared_puppets: None,
            puppets: Vec::new(),
            available_puppets: Vec::new(),
            influence: Vec::new(),
            disable_map: None,
            disable_regen: None,
            forfeit_violations: None,
            forfeit_conditions: None,
            warnings: Vec::new(),
        };
        Self {
            info: SaveInfo {
                area_name: "Synthetic Area".into(),
                last_module: last_module.to_ascii_lowercase(),
                time_played_seconds: 61,
                cheat_used: false,
                save_name: Some("Synthetic".into()),
                portraits: vec!["po_synth_a".into(), "po_synth_b".into()],
                gameplay_hint: 0,
                story_hint: 0,
                has_autosave_fields: false,
                player_name: None,
                time_stamp: None,
                reboot_autosave: None,
                pc_autosave: None,
                story_hints: Vec::new(),
                live_content: None,
                live_entries: 0,
                warnings: Vec::new(),
            },
            globals,
            party,
            modules: vec![SyntheticModule {
                name: last_module.to_owned(),
                classes: vec![(0, 2)],
                with_ifo: true,
            }],
            avail_npcs: vec![0, 1],
            avail_creatures: std::collections::BTreeMap::new(),
            avail_pups: Vec::new(),
            avail_pup_creatures: std::collections::BTreeMap::new(),
            inventory: vec![5, 7],
            has_pc: false,
            screen: true,
            build: (125, 200),
            folder_name: "000002 - Game1".into(),
        }
    }

    /// A small valid **KotOR II** save: [`SyntheticSave::new`] with the
    /// additions (every list at the size the game writes:
    /// twelve companion slots, three puppet slots, twelve influence values,
    /// three swoop rows). Pools, swoop rows and influence are the invented
    /// values 120, 45, `[0, 3, 9]` and 50 for slot 1. Labels are the cut ones
    /// of [`crate::labels`].
    #[must_use]
    pub fn new_k2(last_module: &str) -> Self {
        let mut s = Self::new(last_module);
        let slot = |available: bool| AvailableNpc {
            available,
            selectable: available,
        };
        s.party.available_npcs = (0..12).map(|i| slot(i < 2)).collect();
        s.party.player_name = Some("Synthetic".into());
        s.party.components = Some(120);
        s.party.chemicals = Some(45);
        s.party.swoop = [Some(0), Some(3), Some(9)];
        s.party.declared_puppets = Some(0);
        s.party.available_puppets = (0..3).map(|_| slot(false)).collect();
        s.party.influence = (0..12).map(|i| if i == 1 { 50 } else { -1 }).collect();
        s.party.disable_map = Some(0);
        s.party.disable_regen = Some(0);
        s.party.forfeit_violations = Some(0);
        s.party.forfeit_conditions = Some(0);
        s.info.player_name = Some("Synthetic".into());
        s.info.time_stamp = Some(1);
        s.info.reboot_autosave = Some(false);
        s.info.pc_autosave = Some(false);
        s.info.story_hints = vec![0; 10];
        s.info.live_content = Some(0);
        s.folder_name = "000002 - Game1".into();
        s
    }

    /// The nested archive bytes of a synthetic module.
    #[must_use]
    pub fn module_bytes(m: &SyntheticModule) -> Vec<u8> {
        let mut a = ErfArchive::new(ErfKind::Mod, 125, 200);
        a.header.description_strref = 0;
        if m.with_ifo {
            let mut ifo = Gff::new(FileType(*b"IFO "));
            let mut player = Struct::new(0);
            player.push(
                "ClassList",
                Value::List(
                    m.classes
                        .iter()
                        .map(|&(c, l)| {
                            let mut s = Struct::new(0);
                            s.push("Class", Value::Int(c));
                            s.push("ClassLevel", Value::Short(l));
                            s
                        })
                        .collect(),
                ),
            );
            ifo.root.push("Mod_PlayerList", Value::List(vec![player]));
            ifo.root
                .push("Mod_Area_list", Value::List(vec![Struct::new(0)]));
            a.entries.extend(ErfEntry::new(
                "Module",
                TYPE_IFO,
                ifo.to_bytes().unwrap_or_default(),
            ));
        }
        let area = format!("{}_a", m.name);
        a.entries.extend(ErfEntry::new(&area, TYPE_ARE, vec![0; 8]));
        a.entries
            .extend(ErfEntry::new(&area, TYPE_GIT, vec![0; 16]));
        a.to_bytes().unwrap_or_default()
    }

    /// The outer `SAVEGAME.sav` archive.
    #[must_use]
    pub fn savegame_archive(&self) -> ErfArchive {
        let mut a = ErfArchive::new(ErfKind::Mod, self.build.0, self.build.1);
        for m in &self.modules {
            a.entries
                .extend(ErfEntry::new(&m.name, TYPE_SAV, Self::module_bytes(m)));
        }
        let mut inv = Gff::new(FileType(*b"INV "));
        inv.root.push(
            "ItemList",
            Value::List(
                self.inventory
                    .iter()
                    .map(|i| {
                        let mut s = Struct::new(0);
                        s.push("BaseItem", Value::Int(*i));
                        s
                    })
                    .collect(),
            ),
        );
        a.entries.extend(ErfEntry::new(
            "INVENTORY",
            TYPE_RES,
            inv.to_bytes().unwrap_or_default(),
        ));
        let mut fac = Gff::new(FileType(*b"FAC "));
        fac.root.push("FactionList", Value::List(Vec::new()));
        a.entries.extend(ErfEntry::new(
            "REPUTE",
            TYPE_FAC,
            fac.to_bytes().unwrap_or_default(),
        ));
        for n in &self.avail_npcs {
            let gff = self.avail_creatures.get(n).map_or_else(creature_gff, |s| {
                let mut g = Gff::new(FileType(*b"UTC "));
                g.root = s.clone();
                g
            });
            a.entries.extend(ErfEntry::new(
                &format!("AVAILNPC{n}"),
                TYPE_UTC,
                gff.to_bytes().unwrap_or_default(),
            ));
        }
        for n in &self.avail_pups {
            let gff = self
                .avail_pup_creatures
                .get(n)
                .map_or_else(creature_gff, |s| {
                    let mut g = Gff::new(FileType(*b"UTC "));
                    g.root = s.clone();
                    g
                });
            a.entries.extend(ErfEntry::new(
                &format!("AVAILPUP{n}"),
                TYPE_UTC,
                gff.to_bytes().unwrap_or_default(),
            ));
        }
        if self.has_pc {
            a.entries.extend(ErfEntry::new(
                "PC",
                TYPE_UTC,
                creature_gff().to_bytes().unwrap_or_default(),
            ));
        }
        a
    }

    /// Write the folder `<parent>/<folder_name>` and return its path.
    ///
    /// # Errors
    ///
    /// Any I/O error.
    pub fn write_to(&self, parent: &Path) -> io::Result<PathBuf> {
        let dir = parent.join(&self.folder_name);
        fs::create_dir_all(&dir)?;
        let w = |name: &str, bytes: Vec<u8>| fs::write(dir.join(name), bytes);
        let gff = |g: Gff| {
            g.to_bytes()
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
        };
        w("savenfo.res", gff(self.info.to_gff())?)?;
        w("GLOBALVARS.res", gff(self.globals.to_gff())?)?;
        w("PARTYTABLE.res", gff(self.party.to_gff())?)?;
        w(
            "SAVEGAME.sav",
            self.savegame_archive()
                .to_bytes()
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?,
        )?;
        if self.screen {
            w("Screen.tga", vec![0u8; 18 + 4 * 4 * 3])?;
        }
        Ok(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::{Completeness, OriginalSave};

    #[test]
    fn a_synthetic_save_opens_completely_and_round_trips_the_container() {
        let dir = tempfile::tempdir().unwrap();
        let s = SyntheticSave::new("syn_m01aa");
        let path = s.write_to(dir.path()).unwrap();
        let save = OriginalSave::open(&path).unwrap();
        assert_eq!(save.completeness, Completeness::Complete);
        assert!(save.is_fully_loaded(), "{:?}", save.failures());
        assert_eq!(save.info.loaded().unwrap().last_module, "syn_m01aa");
        assert_eq!(save.globals.loaded().unwrap().counts().total(), 5);
        assert_eq!(save.party.loaded().unwrap().gold, 100);
        let sg = save.savegame.loaded().unwrap();
        let summary = sg.summary();
        assert_eq!(summary.modules, 1);
        assert!(summary.has_inventory && summary.has_repute && !summary.has_pc);
        assert_eq!(summary.avail_npc_slots, vec![0, 1]);
        assert!(summary.canonical_layout);
        let m = sg.module_summary_by_name("SYN_M01AA").unwrap().unwrap();
        assert_eq!(m.player.unwrap().total_level(), 2);
        assert_eq!(sg.inventory_base_items().unwrap().unwrap(), vec![5, 7]);
        // Byte-identical container rewrite.
        let on_disk = std::fs::read(path.join("SAVEGAME.sav")).unwrap();
        let archive = sg.read_archive().unwrap();
        assert_eq!(archive.to_bytes().unwrap(), on_disk);
        assert_eq!(ErfArchive::from_bytes(&on_disk, 1).unwrap(), archive);
    }
}
