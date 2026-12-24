// SPDX-License-Identifier: GPL-3.0-or-later

//! `PARTYTABLE.res` (GFF `PT  `): party, gold, experience, journal, galaxy
//! map and Pazaak state.
//!
//! Only what `specs/saves.md` section 4 confirms from the owner's files and
//! the references is interpreted. Player level and class are not here (they
//! are in the module's `Mod_PlayerList`, see [`crate::module`]).

use cotoroid_formats::gff::{Gff, Struct, Value};

use crate::error::{FileKind, SaveError, Warning};
use crate::gffutil::{int, new_gff, opt_int, opt_list, parse_gff, req_int, req_list};
use crate::labels as l;
use crate::limits::MAX_PT_LIST_ENTRIES;

const FILE: FileKind = FileKind::PartyTable;
const TAG: &[u8; 4] = b"PT  ";

/// A party member other than the player character (`PT_MEMBERS` entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyMember {
    /// `PT_MEMBER_ID`: an index into the companion list.
    pub id: i32,
    /// `PT_IS_LEADER`.
    pub is_leader: bool,
}

/// One companion slot (`PT_AVAIL_NPCS` entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvailableNpc {
    /// `PT_NPC_AVAIL`: the companion has been recruited.
    pub available: bool,
    /// `PT_NPC_SELECT`: the companion can be selected for the party.
    pub selectable: bool,
}

/// The galaxy map state (`GlxyMap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GalaxyMap {
    /// `GlxyMapNumPnts`.
    pub points: u32,
    /// `GlxyMapPlntMsk`: bit `i` is planet `i`.
    pub planet_mask: u32,
    /// `GlxyMapSelPnt`.
    pub selected: i32,
}

impl GalaxyMap {
    /// Whether planet `i` (0 to 31) is available on the map.
    #[must_use]
    pub const fn has_planet(&self, i: u32) -> bool {
        i < 32 && (self.planet_mask >> i) & 1 == 1
    }
}

/// A journal entry (`JNL_Entries`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    /// `JNL_PlotID`, lowercased.
    pub plot_id: String,
    /// `JNL_State`.
    pub state: i32,
    /// `JNL_Date`.
    pub date: u32,
    /// `JNL_Time`.
    pub time: u32,
}

/// The typed view of `PARTYTABLE.res`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyTable {
    /// `PT_GOLD`: credits.
    pub gold: u32,
    /// `PT_XP_POOL`.
    pub xp_pool: i32,
    /// `PT_PLAYEDSECONDS` (duplicate of the play time in `savenfo.res`).
    pub played_seconds: Option<u32>,
    /// `PT_CONTROLLED_NP`.
    pub controlled_npc: Option<i32>,
    /// `PT_SOLOMODE`.
    pub solo_mode: bool,
    /// `PT_CHEAT_USED`.
    pub cheat_used: bool,
    /// `PT_NUM_MEMBERS`: the number of members as declared.
    pub declared_members: u8,
    /// `PT_MEMBERS`.
    pub members: Vec<PartyMember>,
    /// `PT_AVAIL_NPCS` (the game writes 9).
    pub available_npcs: Vec<AvailableNpc>,
    /// `PT_AISTATE`.
    pub ai_state: Option<i32>,
    /// `PT_FOLLOWSTATE`.
    pub follow_state: Option<i32>,
    /// `GlxyMap`.
    pub galaxy_map: Option<GalaxyMap>,
    /// `PT_PAZAAKCARDS` counts (each entry is INT or BYTE in real files).
    pub pazaak_cards: Vec<i32>,
    /// `PT_PAZSIDELIST` cards.
    pub pazaak_side_list: Vec<i32>,
    /// `PT_TUT_WND_SHOWN`: raw bytes, bit `j` of byte `i` is tutorial window
    /// `8 * i + j` (**LSB first**, unlike `GLOBALVARS`).
    pub tutorial_shown: Vec<u8>,
    /// `JNL_SortOrder`.
    pub journal_sort_order: Option<i32>,
    /// `JNL_Entries`.
    pub journal: Vec<JournalEntry>,
    /// Entries of `PT_FB_MSG_LIST` (feedback ring buffer), counted only.
    pub feedback_messages: usize,
    /// Entries of `PT_DLG_MSG_LIST` (dialogue history), counted only.
    pub dialogue_messages: usize,
    /// Entries of `PT_COST_MULT_LIS`, counted only.
    pub cost_multipliers: usize,
    /// `PT_PCNAME` (KotOR II): the player character's name.
    pub player_name: Option<String>,
    /// `PT_ITEM_COMPONENT` (KotOR II): the components pool.
    pub components: Option<u32>,
    /// `PT_ITEM_CHEMICAL` (KotOR II): the chemicals pool.
    pub chemicals: Option<u32>,
    /// `PT_SWOOP1` to `PT_SWOOP3` (KotOR II): the equipped swoop part rows.
    pub swoop: [Option<u32>; 3],
    /// `PT_NUM_PUPPETS` (KotOR II): the number of active puppets as declared.
    pub declared_puppets: Option<u8>,
    /// `PT_PUPPETS` (KotOR II): the slot ids of the active puppets.
    pub puppets: Vec<i32>,
    /// `PT_AVAIL_PUPS` (KotOR II; the game writes 3): the puppet slots.
    pub available_puppets: Vec<AvailableNpc>,
    /// `PT_INFLUENCE` (KotOR II; the game writes 12), one value per companion
    /// slot; an entry without a readable value is `-1` (never set).
    pub influence: Vec<i32>,
    /// `PT_DISABLEMAP` (KotOR II).
    pub disable_map: Option<i32>,
    /// `PT_DISABLEREGEN` (KotOR II).
    pub disable_regen: Option<i32>,
    /// `FORFEITVIOL` (KotOR II).
    pub forfeit_violations: Option<i32>,
    /// `FORFEITCONDS` (KotOR II).
    pub forfeit_conditions: Option<i32>,
    /// Non-fatal observations.
    pub warnings: Vec<Warning>,
}

impl PartyTable {
    /// Read the typed view from `PARTYTABLE.res` bytes.
    ///
    /// # Errors
    ///
    /// [`SaveError`] if the GFF is malformed, has the wrong tag, lacks
    /// `PT_GOLD`, `PT_XP_POOL`, `PT_NUM_MEMBERS` or `PT_MEMBERS`, or a list is
    /// over its limit.
    pub fn parse(bytes: &[u8]) -> Result<Self, SaveError> {
        Self::from_gff(&parse_gff(bytes, FILE, TAG)?)
    }

    /// Read the typed view from a parsed GFF.
    ///
    /// # Errors
    ///
    /// As [`PartyTable::parse`], without the parse errors.
    pub fn from_gff(gff: &Gff) -> Result<Self, SaveError> {
        let root = &gff.root;
        let mut warnings = Vec::new();
        let max = MAX_PT_LIST_ENTRIES;

        let members: Vec<PartyMember> = req_list(root, FILE, "PT_MEMBERS", max)?
            .iter()
            .map(|s| PartyMember {
                id: req_i32(s, "PT_MEMBER_ID").unwrap_or(-1),
                is_leader: int(s, "PT_IS_LEADER").is_some_and(|v| v != 0),
            })
            .collect();
        let declared_members: u8 = req_int(root, FILE, "PT_NUM_MEMBERS")?;
        if usize::from(declared_members) != members.len() {
            warnings.push(Warning::new(
                "member-count",
                format!(
                    "PT_NUM_MEMBERS is {declared_members} but PT_MEMBERS has {}",
                    members.len()
                ),
            ));
        }

        let available_npcs = opt_list(root, FILE, "PT_AVAIL_NPCS", max)?
            .unwrap_or(&[])
            .iter()
            .map(|s| AvailableNpc {
                available: int(s, "PT_NPC_AVAIL").is_some_and(|v| v != 0),
                selectable: int(s, "PT_NPC_SELECT").is_some_and(|v| v != 0),
            })
            .collect();

        let galaxy_map = match root.get("GlxyMap") {
            Some(Value::Struct(s)) => Some(GalaxyMap {
                points: int(s, "GlxyMapNumPnts")
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0),
                planet_mask: int(s, "GlxyMapPlntMsk")
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0),
                selected: int(s, "GlxyMapSelPnt")
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(-1),
            }),
            Some(_) => {
                warnings.push(Warning::new("galaxy-map", "GlxyMap is not a struct"));
                None
            }
            None => None,
        };

        let ints = |label: &'static str, field: &'static str| -> Result<Vec<i32>, SaveError> {
            Ok(opt_list(root, FILE, label, max)?
                .unwrap_or(&[])
                .iter()
                .map(|s| {
                    int(s, field)
                        .and_then(|v| i32::try_from(v).ok())
                        .unwrap_or(0)
                })
                .collect())
        };
        let pazaak_cards = ints("PT_PAZAAKCARDS", "PT_PAZAAKCOUNT")?;
        let pazaak_side_list = ints("PT_PAZSIDELIST", "PT_PAZSIDECARD")?;

        let tutorial_shown = match root.get("PT_TUT_WND_SHOWN") {
            Some(Value::Void(b)) => {
                if b.len() > max {
                    return Err(SaveError::TooMany {
                        file: FILE,
                        what: "PT_TUT_WND_SHOWN",
                        count: b.len(),
                        max,
                    });
                }
                b.clone()
            }
            _ => Vec::new(),
        };

        let mut journal = Vec::new();
        for s in opt_list(root, FILE, "JNL_Entries", max)?.unwrap_or(&[]) {
            journal.push(JournalEntry {
                plot_id: match s.get("JNL_PlotID") {
                    Some(Value::ExoString(p)) => p.to_ascii_lowercase(),
                    _ => String::new(),
                },
                state: int(s, "JNL_State")
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0),
                date: int(s, "JNL_Date")
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0),
                time: int(s, "JNL_Time")
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0),
            });
        }

        let count = |label: &'static str| -> Result<usize, SaveError> {
            Ok(opt_list(root, FILE, label, max)?.map_or(0, <[Struct]>::len))
        };

        let k2 = K2Fields::read(root, max, &mut warnings)?;
        if let Some(n) = k2.declared_puppets
            && usize::from(n) != k2.puppets.len()
        {
            warnings.push(Warning::new(
                "puppet-count",
                format!(
                    "PT_NUM_PUPPETS is {n} but PT_PUPPETS has {}",
                    k2.puppets.len()
                ),
            ));
        }

        Ok(Self {
            gold: req_int(root, FILE, "PT_GOLD")?,
            xp_pool: req_int(root, FILE, "PT_XP_POOL")?,
            played_seconds: opt_int(root, FILE, "PT_PLAYEDSECONDS")?,
            controlled_npc: opt_int(root, FILE, l::PT_CONTROLLED_NPC)?,
            solo_mode: int(root, "PT_SOLOMODE").is_some_and(|v| v != 0),
            cheat_used: int(root, "PT_CHEAT_USED").is_some_and(|v| v != 0),
            declared_members,
            members,
            available_npcs,
            ai_state: opt_int(root, FILE, "PT_AISTATE")?,
            follow_state: opt_int(root, FILE, "PT_FOLLOWSTATE")?,
            galaxy_map,
            pazaak_cards,
            pazaak_side_list,
            tutorial_shown,
            journal_sort_order: opt_int(root, FILE, "JNL_SortOrder")?,
            journal,
            feedback_messages: count("PT_FB_MSG_LIST")?,
            dialogue_messages: count("PT_DLG_MSG_LIST")?,
            cost_multipliers: count(l::PT_COST_MULT_LIST)?,
            player_name: k2.player_name,
            components: k2.components,
            chemicals: k2.chemicals,
            swoop: k2.swoop,
            declared_puppets: k2.declared_puppets,
            puppets: k2.puppets,
            available_puppets: k2.available_puppets,
            influence: k2.influence,
            disable_map: k2.disable_map,
            disable_regen: k2.disable_regen,
            forfeit_violations: k2.forfeit_violations,
            forfeit_conditions: k2.forfeit_conditions,
            warnings,
        })
    }

    /// Whether the table carries any of KotOR II's additions (the pools,
    /// swoop rows, puppets, the influence list, the map and regeneration
    /// switches, the forfeit fields). A KotOR I table has none of them.
    /// `PT_PCNAME` is not counted: some references read it for KotOR I.
    #[must_use]
    pub fn is_kotor2(&self) -> bool {
        self.components.is_some()
            || self.chemicals.is_some()
            || self.swoop.iter().any(Option::is_some)
            || self.declared_puppets.is_some()
            || !self.puppets.is_empty()
            || !self.available_puppets.is_empty()
            || !self.influence.is_empty()
            || self.disable_map.is_some()
            || self.disable_regen.is_some()
            || self.forfeit_violations.is_some()
            || self.forfeit_conditions.is_some()
    }

    /// Writes KotOR II's additions, those that are set; a KotOR I table
    /// writes nothing here, so its bytes stay as they were.
    fn push_k2(&self, r: &mut Struct) {
        if let Some(n) = &self.player_name {
            r.push(l::PT_PCNAME, Value::ExoString(n.clone()));
        }
        if let Some(v) = self.components {
            r.push(l::PT_ITEM_COMPONENT, Value::Dword(v));
        }
        if let Some(v) = self.chemicals {
            r.push(l::PT_ITEM_CHEMICAL, Value::Dword(v));
        }
        for (i, v) in self.swoop.iter().enumerate() {
            if let Some(v) = v {
                r.push(l::PT_SWOOP[i], Value::Dword(*v));
            }
        }
        if let Some(n) = self.declared_puppets {
            r.push(l::PT_NUM_PUPPETS, Value::Byte(n));
        }
        if self.declared_puppets.is_some() || !self.puppets.is_empty() {
            r.push(
                l::PT_PUPPETS,
                Value::List(
                    self.puppets
                        .iter()
                        .map(|&id| {
                            let mut s = Struct::new(0);
                            s.push(l::PT_PUPPET_ID, Value::Int(id));
                            s
                        })
                        .collect(),
                ),
            );
        }
        if !self.available_puppets.is_empty() {
            r.push(
                l::PT_AVAIL_PUPS,
                Value::List(
                    self.available_puppets
                        .iter()
                        .map(|p| {
                            let mut s = Struct::new(0);
                            s.push(l::PT_PUP_AVAIL, Value::Byte(u8::from(p.available)));
                            s.push(l::PT_PUP_SELECT, Value::Byte(u8::from(p.selectable)));
                            s
                        })
                        .collect(),
                ),
            );
        }
        if !self.influence.is_empty() {
            r.push(
                l::PT_INFLUENCE,
                Value::List(
                    self.influence
                        .iter()
                        .map(|&v| {
                            let mut s = Struct::new(0);
                            s.push(l::PT_NPC_INFLUENCE, Value::Int(v));
                            s
                        })
                        .collect(),
                ),
            );
        }
        // As in the original: the switches in the last entry of the cost list
        // (written with `cost_multipliers` empty entries when the table has
        // some), the forfeit fields in the last entry of the side deck; with
        // no entry to hold them they go in the root, which the reader also
        // accepts.
        put_in_last_entry(
            r,
            l::PT_COST_MULT_LIST,
            self.cost_multipliers,
            &[
                (l::PT_DISABLEMAP, self.disable_map),
                (l::PT_DISABLEREGEN, self.disable_regen),
            ],
        );
        put_in_last_entry(
            r,
            "PT_PAZSIDELIST",
            0,
            &[
                (l::FORFEITVIOL, self.forfeit_violations),
                (l::FORFEITCONDS, self.forfeit_conditions),
            ],
        );
    }

    /// Whether tutorial window `i` has been shown (LSB-first bit array).
    #[must_use]
    pub fn tutorial_window_shown(&self, i: usize) -> Option<bool> {
        self.tutorial_shown
            .get(i / 8)
            .map(|b| (b >> (i % 8)) & 1 == 1)
    }

    /// The party size including the player character.
    #[must_use]
    pub fn party_size(&self) -> usize {
        self.members.len() + 1
    }

    /// Build a GFF holding the interpreted fields, in the file order of real
    /// saves. The ring-buffer lists are written empty; this exists for
    /// synthetic fixtures, not to reproduce a file.
    #[must_use]
    pub fn to_gff(&self) -> Gff {
        let mut gff = new_gff(TAG);
        let r = &mut gff.root;
        r.push("PT_GOLD", Value::Dword(self.gold));
        r.push("PT_XP_POOL", Value::Int(self.xp_pool));
        if let Some(v) = self.played_seconds {
            r.push("PT_PLAYEDSECONDS", Value::Dword(v));
        }
        if let Some(v) = self.controlled_npc {
            r.push(l::PT_CONTROLLED_NPC, Value::Int(v));
        }
        r.push("PT_SOLOMODE", Value::Byte(u8::from(self.solo_mode)));
        r.push("PT_CHEAT_USED", Value::Byte(u8::from(self.cheat_used)));
        r.push("PT_NUM_MEMBERS", Value::Byte(self.declared_members));
        r.push(
            "PT_MEMBERS",
            Value::List(
                self.members
                    .iter()
                    .map(|m| {
                        let mut s = Struct::new(0);
                        s.push("PT_MEMBER_ID", Value::Int(m.id));
                        s.push("PT_IS_LEADER", Value::Byte(u8::from(m.is_leader)));
                        s
                    })
                    .collect(),
            ),
        );
        r.push(
            "PT_AVAIL_NPCS",
            Value::List(
                self.available_npcs
                    .iter()
                    .map(|n| {
                        let mut s = Struct::new(0);
                        s.push("PT_NPC_AVAIL", Value::Byte(u8::from(n.available)));
                        s.push("PT_NPC_SELECT", Value::Byte(u8::from(n.selectable)));
                        s
                    })
                    .collect(),
            ),
        );
        if let Some(v) = self.ai_state {
            r.push("PT_AISTATE", Value::Int(v));
        }
        if let Some(v) = self.follow_state {
            r.push("PT_FOLLOWSTATE", Value::Int(v));
        }
        if let Some(g) = self.galaxy_map {
            let mut s = Struct::new(0);
            s.push("GlxyMapNumPnts", Value::Dword(g.points));
            s.push("GlxyMapPlntMsk", Value::Dword(g.planet_mask));
            s.push("GlxyMapSelPnt", Value::Int(g.selected));
            r.push("GlxyMap", Value::Struct(Box::new(s)));
        }
        r.push(
            "PT_PAZAAKCARDS",
            Value::List(
                self.pazaak_cards
                    .iter()
                    .map(|&c| {
                        let mut s = Struct::new(0);
                        s.push("PT_PAZAAKCOUNT", Value::Int(c));
                        s
                    })
                    .collect(),
            ),
        );
        r.push(
            "PT_PAZSIDELIST",
            Value::List(
                self.pazaak_side_list
                    .iter()
                    .map(|&c| {
                        let mut s = Struct::new(0);
                        s.push("PT_PAZSIDECARD", Value::Int(c));
                        s
                    })
                    .collect(),
            ),
        );
        r.push("PT_TUT_WND_SHOWN", Value::Void(self.tutorial_shown.clone()));
        if let Some(v) = self.journal_sort_order {
            r.push("JNL_SortOrder", Value::Int(v));
        }
        r.push(
            "JNL_Entries",
            Value::List(
                self.journal
                    .iter()
                    .map(|j| {
                        let mut s = Struct::new(0);
                        s.push("JNL_PlotID", Value::ExoString(j.plot_id.clone()));
                        s.push("JNL_State", Value::Int(j.state));
                        s.push("JNL_Date", Value::Dword(j.date));
                        s.push("JNL_Time", Value::Dword(j.time));
                        s
                    })
                    .collect(),
            ),
        );
        self.push_k2(&mut gff.root);
        gff
    }
}

/// KotOR II's additions to `PARTYTABLE.res`, read
/// leniently: the labels and types are the research's, unverified against a
/// real file, so a field of another kind or out of range is dropped with a
/// [`Warning`] (the load report counts warnings) and the rest still loads.
/// Only a list over [`MAX_PT_LIST_ENTRIES`] is an error, as for every list.
#[derive(Default)]
struct K2Fields {
    player_name: Option<String>,
    components: Option<u32>,
    chemicals: Option<u32>,
    swoop: [Option<u32>; 3],
    declared_puppets: Option<u8>,
    puppets: Vec<i32>,
    available_puppets: Vec<AvailableNpc>,
    influence: Vec<i32>,
    disable_map: Option<i32>,
    disable_regen: Option<i32>,
    forfeit_violations: Option<i32>,
    forfeit_conditions: Option<i32>,
}

/// An optional integer field that fits `T`; anything else is a warning.
fn lenient<T: TryFrom<i128>>(
    s: &Struct,
    label: &'static str,
    warnings: &mut Vec<Warning>,
) -> Option<T> {
    let v = s.get(label)?;
    let got = v.as_integer().and_then(|i| T::try_from(i).ok());
    if got.is_none() {
        warnings.push(Warning::new(
            "k2-field",
            format!("{label} is not an integer that fits its type; ignored"),
        ));
    }
    got
}

/// Writes the set `fields` into the last entry of the list `list`; a missing
/// list is created with `create` empty entries when that is above 0; with no
/// entry the fields go in the root.
fn put_in_last_entry(
    root: &mut Struct,
    list: &str,
    create: usize,
    fields: &[(&'static str, Option<i32>)],
) {
    let set: Vec<_> = fields
        .iter()
        .filter_map(|&(l, v)| v.map(|v| (l, v)))
        .collect();
    if set.is_empty() {
        return;
    }
    if create > 0 && root.get(list).is_none() {
        root.push(list.to_owned(), Value::List(vec![Struct::new(0); create]));
    }
    let last = root
        .fields
        .iter_mut()
        .find(|f| f.label == list)
        .and_then(|f| match &mut f.value {
            Value::List(entries) => entries.last_mut(),
            _ => None,
        });
    if let Some(entry) = last {
        for (label, v) in set {
            entry.push(label, Value::Int(v));
        }
    } else {
        for (label, v) in set {
            root.push(label, Value::Int(v));
        }
    }
}

/// The last struct of a list field, when the field is a non-empty list.
fn last_entry<'a>(root: &'a Struct, label: &str) -> Option<&'a Struct> {
    match root.get(label) {
        Some(Value::List(list)) => list.last(),
        _ => None,
    }
}

/// [`lenient`] on the list entry that holds the field in the original, else
/// on the root.
fn lenient_in<T: TryFrom<i128>>(
    entry: Option<&Struct>,
    root: &Struct,
    label: &'static str,
    warnings: &mut Vec<Warning>,
) -> Option<T> {
    match entry {
        Some(e) if e.get(label).is_some() => lenient(e, label, warnings),
        _ => lenient(root, label, warnings),
    }
}

/// An optional list, bounded; a field that is not a list is a warning.
fn lenient_list<'a>(
    s: &'a Struct,
    label: &'static str,
    max: usize,
    warnings: &mut Vec<Warning>,
) -> Result<&'a [Struct], SaveError> {
    match s.get(label) {
        None => Ok(&[]),
        Some(Value::List(list)) => {
            if list.len() > max {
                return Err(SaveError::TooMany {
                    file: FILE,
                    what: label,
                    count: list.len(),
                    max,
                });
            }
            Ok(list)
        }
        Some(_) => {
            warnings.push(Warning::new(
                "k2-field",
                format!("{label} is not a list; ignored"),
            ));
            Ok(&[])
        }
    }
}

impl K2Fields {
    fn read(root: &Struct, max: usize, warnings: &mut Vec<Warning>) -> Result<Self, SaveError> {
        let player_name = match root.get(l::PT_PCNAME) {
            None => None,
            Some(Value::ExoString(n)) => Some(n.clone()),
            Some(_) => {
                warnings.push(Warning::new(
                    "k2-field",
                    "PT_PCNAME is not a string; ignored",
                ));
                None
            }
        };
        let swoop = [0, 1, 2].map(|i| lenient::<u32>(root, l::PT_SWOOP[i], warnings));
        let puppets = lenient_list(root, l::PT_PUPPETS, max, warnings)?
            .iter()
            .map(|s| lenient::<i32>(s, l::PT_PUPPET_ID, warnings).unwrap_or(-1))
            .collect();
        let available_puppets = lenient_list(root, l::PT_AVAIL_PUPS, max, warnings)?
            .iter()
            .map(|s| AvailableNpc {
                available: lenient::<i64>(s, l::PT_PUP_AVAIL, warnings).is_some_and(|v| v != 0),
                selectable: lenient::<i64>(s, l::PT_PUP_SELECT, warnings).is_some_and(|v| v != 0),
            })
            .collect();
        let influence = lenient_list(root, l::PT_INFLUENCE, max, warnings)?
            .iter()
            .map(|s| lenient::<i32>(s, l::PT_NPC_INFLUENCE, warnings).unwrap_or(-1))
            .collect();
        // The original keeps the map and regeneration switches in the last entry
        // of `PT_COST_MULT_LIS` and the forfeit fields in the last entry of
        // `PT_PAZSIDELIST` (measured in original saves); the root is read as a
        // fallback. The list readers above only look at each entry's own
        // fields, so the extra ones change neither the cost count nor the
        // side deck.
        let cost_last = last_entry(root, l::PT_COST_MULT_LIST);
        let side_last = last_entry(root, "PT_PAZSIDELIST");
        Ok(Self {
            player_name,
            components: lenient(root, l::PT_ITEM_COMPONENT, warnings),
            chemicals: lenient(root, l::PT_ITEM_CHEMICAL, warnings),
            swoop,
            declared_puppets: lenient(root, l::PT_NUM_PUPPETS, warnings),
            puppets,
            available_puppets,
            influence,
            disable_map: lenient_in(cost_last, root, l::PT_DISABLEMAP, warnings),
            disable_regen: lenient_in(cost_last, root, l::PT_DISABLEREGEN, warnings),
            forfeit_violations: lenient_in(side_last, root, l::FORFEITVIOL, warnings),
            forfeit_conditions: lenient_in(side_last, root, l::FORFEITCONDS, warnings),
        })
    }
}

fn req_i32(s: &Struct, label: &'static str) -> Result<i32, SaveError> {
    req_int(s, FILE, label)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PartyTable {
        PartyTable {
            gold: 1234,
            xp_pool: 99,
            played_seconds: Some(3600),
            controlled_npc: Some(-1),
            solo_mode: false,
            cheat_used: false,
            declared_members: 2,
            members: vec![
                PartyMember {
                    id: 3,
                    is_leader: false,
                },
                PartyMember {
                    id: 5,
                    is_leader: false,
                },
            ],
            available_npcs: vec![
                AvailableNpc {
                    available: true,
                    selectable: true,
                },
                AvailableNpc {
                    available: false,
                    selectable: false,
                },
            ],
            ai_state: Some(0),
            follow_state: Some(0),
            galaxy_map: Some(GalaxyMap {
                points: 3,
                planet_mask: 0b101,
                selected: 2,
            }),
            pazaak_cards: vec![1, 0, 2],
            pazaak_side_list: vec![4, 4],
            tutorial_shown: vec![0b0000_0101, 0xFF],
            journal_sort_order: Some(0),
            journal: vec![JournalEntry {
                plot_id: "a_plot".into(),
                state: 10,
                date: 1,
                time: 2,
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
        }
    }

    /// A KotOR II table: the same, plus every addition.
    fn sample_k2() -> PartyTable {
        let mut t = sample();
        t.player_name = Some("Synthetic".into());
        t.components = Some(120);
        t.chemicals = Some(45);
        t.swoop = [Some(0), Some(3), Some(9)];
        t.declared_puppets = Some(2);
        t.puppets = vec![0, 2];
        t.available_puppets = vec![
            AvailableNpc {
                available: true,
                selectable: true,
            },
            AvailableNpc {
                available: false,
                selectable: false,
            },
            AvailableNpc {
                available: true,
                selectable: false,
            },
        ];
        t.influence = vec![-1, 50, 0, 100, -1, -1, -1, -1, -1, -1, -1, 75];
        t.disable_map = Some(1);
        t.disable_regen = Some(1);
        t.forfeit_violations = Some(2);
        t.forfeit_conditions = Some(3);
        t
    }

    fn set_field(gff: &mut Gff, label: &str, value: Value) {
        match gff.root.fields.iter_mut().find(|f| f.label == label) {
            Some(f) => f.value = value,
            None => gff.root.push(label, value),
        }
    }

    #[test]
    fn a_kotor_ii_table_round_trips_under_the_cut_labels() {
        let t = sample_k2();
        assert!(t.is_kotor2() && !sample().is_kotor2());
        let gff = t.to_gff();
        // The writer refuses a label over 16 bytes, so these are the cut ones.
        for label in [
            "PT_ITEM_COMPONEN",
            "PT_ITEM_CHEMICAL",
            "PT_SWOOP1",
            "PT_NUM_PUPPETS",
            "PT_AVAIL_PUPS",
            "PT_INFLUENCE",
            "PT_DISABLEREGEN",
        ] {
            assert!(gff.root.get(label).is_some(), "{label}");
        }
        let back = PartyTable::parse(&gff.to_bytes().unwrap()).unwrap();
        assert_eq!(back, t);
        assert_eq!(back.influence.len(), 12);
    }

    fn entry_with(fields: &[(&'static str, i32)]) -> Struct {
        let mut s = Struct::new(0);
        for &(label, v) in fields {
            s.push(label, Value::Int(v));
        }
        s
    }

    #[test]
    fn the_switches_and_forfeit_fields_are_read_from_the_last_list_entries() {
        let mut t = sample_k2();
        t.disable_map = None;
        t.disable_regen = None;
        t.forfeit_violations = None;
        t.forfeit_conditions = None;
        t.pazaak_side_list = vec![4, 5, 6];
        let mut gff = t.to_gff();
        set_field(
            &mut gff,
            "PT_COST_MULT_LIS",
            Value::List(vec![
                entry_with(&[]),
                entry_with(&[("PT_DISABLEMAP", 1), ("PT_DISABLEREGEN", 1)]),
            ]),
        );
        let side = Value::List(
            [4, 5, 6]
                .iter()
                .enumerate()
                .map(|(i, &c)| {
                    let mut s = entry_with(&[("PT_PAZSIDECARD", c)]);
                    if i == 2 {
                        s.push("FORFEITVIOL", Value::Int(3));
                        s.push("FORFEITCONDS", Value::Int(5));
                    }
                    s
                })
                .collect(),
        );
        set_field(&mut gff, "PT_PAZSIDELIST", side);
        let back = PartyTable::from_gff(&gff).unwrap();
        assert_eq!(back.disable_map, Some(1));
        assert_eq!(back.disable_regen, Some(1));
        assert_eq!(back.forfeit_violations, Some(3));
        assert_eq!(back.forfeit_conditions, Some(5));
        assert_eq!(back.cost_multipliers, 2);
        assert_eq!(back.pazaak_side_list, vec![4, 5, 6]);
        assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    }

    #[test]
    fn a_field_in_the_last_entry_wins_over_the_root_and_the_root_is_the_fallback() {
        let mut gff = sample_k2().to_gff();
        set_field(&mut gff, "PT_DISABLEREGEN", Value::Int(0));
        set_field(
            &mut gff,
            "PT_COST_MULT_LIS",
            Value::List(vec![entry_with(&[("PT_DISABLEREGEN", 1)])]),
        );
        let t = PartyTable::from_gff(&gff).unwrap();
        assert_eq!(t.disable_regen, Some(1));
        // Not in the list: the root's value.
        assert_eq!(t.disable_map, Some(1));
    }

    #[test]
    fn the_writer_puts_the_fields_where_the_original_does() {
        let mut t = sample_k2();
        t.cost_multipliers = 3;
        let gff = t.to_gff();
        assert!(gff.root.get("PT_DISABLEMAP").is_none());
        assert!(gff.root.get("FORFEITVIOL").is_none());
        let Some(Value::List(cost)) = gff.root.get("PT_COST_MULT_LIS") else {
            panic!("no cost list");
        };
        assert_eq!(cost.len(), 3);
        assert!(cost[0].get("PT_DISABLEMAP").is_none());
        assert!(cost[2].get("PT_DISABLEMAP").is_some() && cost[2].get("PT_DISABLEREGEN").is_some());
        let Some(Value::List(side)) = gff.root.get("PT_PAZSIDELIST") else {
            panic!("no side list");
        };
        assert!(side[0].get("FORFEITVIOL").is_none());
        assert!(side[1].get("FORFEITVIOL").is_some() && side[1].get("FORFEITCONDS").is_some());
        let back = PartyTable::parse(&gff.to_bytes().unwrap()).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn a_kotor_i_table_writes_no_kotor_ii_label_and_keeps_its_bytes() {
        let gff = sample().to_gff();
        for (research, label) in crate::labels::LABELS {
            if !research.starts_with("PT_CONTROLLED") && !research.starts_with("PT_COST") {
                assert!(gff.root.get(label).is_none(), "{label}");
            }
        }
        let bytes = gff.to_bytes().unwrap();
        let back = PartyTable::parse(&bytes).unwrap();
        assert_eq!(back, sample());
        assert_eq!(back.to_gff().to_bytes().unwrap(), bytes);
    }

    #[test]
    fn a_kotor_ii_field_of_the_wrong_kind_is_dropped_with_a_warning() {
        // No side deck entry: the forfeit fields sit in the root.
        let mut t = sample_k2();
        t.pazaak_side_list.clear();
        let mut gff = t.to_gff();
        set_field(&mut gff, "PT_ITEM_COMPONEN", Value::ExoString("x".into()));
        set_field(&mut gff, "PT_SWOOP2", Value::Dword(1));
        set_field(&mut gff, "PT_PCNAME", Value::Int(4));
        set_field(&mut gff, "PT_DISABLEMAP", Value::Float(1.0));
        set_field(&mut gff, "PT_NUM_PUPPETS", Value::Int(1000));
        set_field(&mut gff, "FORFEITVIOL", Value::Int(-4));
        set_field(&mut gff, "PT_PUPPETS", Value::Int(1));
        let t = PartyTable::from_gff(&gff).unwrap();
        assert_eq!(t.components, None);
        assert_eq!(t.swoop[1], Some(1));
        assert_eq!(t.player_name, None);
        assert_eq!(t.disable_map, None);
        assert_eq!(t.declared_puppets, None);
        assert_eq!(t.forfeit_violations, Some(-4));
        assert!(t.puppets.is_empty());
        assert_eq!(t.warnings.len(), 5, "{:?}", t.warnings);
        assert!(t.warnings.iter().all(|w| w.code == "k2-field"));
        // The pools are unsigned: a negative value does not fit.
        let mut gff = sample_k2().to_gff();
        set_field(&mut gff, "PT_ITEM_CHEMICAL", Value::Int(-1));
        assert_eq!(PartyTable::from_gff(&gff).unwrap().chemicals, None);
    }

    #[test]
    fn a_kotor_ii_list_is_bounded_and_an_entry_without_a_value_is_unset() {
        let mut gff = sample_k2().to_gff();
        set_field(
            &mut gff,
            "PT_INFLUENCE",
            Value::List(vec![Struct::new(0); MAX_PT_LIST_ENTRIES]),
        );
        let t = PartyTable::from_gff(&gff).unwrap();
        assert_eq!(t.influence.len(), MAX_PT_LIST_ENTRIES);
        assert!(t.influence.iter().all(|&v| v == -1));
        for label in ["PT_INFLUENCE", "PT_AVAIL_PUPS", "PT_PUPPETS"] {
            let mut gff = sample_k2().to_gff();
            set_field(
                &mut gff,
                label,
                Value::List(vec![Struct::new(0); MAX_PT_LIST_ENTRIES + 1]),
            );
            assert!(
                matches!(
                    PartyTable::from_gff(&gff),
                    Err(SaveError::TooMany { what, .. }) if what == label
                ),
                "{label}"
            );
        }
    }

    #[test]
    fn typed_round_trip() {
        let t = sample();
        let back = PartyTable::parse(&t.to_gff().to_bytes().unwrap()).unwrap();
        assert_eq!(back, t);
        assert_eq!(back.party_size(), 3);
    }

    #[test]
    fn tutorial_bits_are_lsb_first_and_galaxy_mask_bit_i_is_planet_i() {
        let t = sample();
        assert_eq!(t.tutorial_window_shown(0), Some(true));
        assert_eq!(t.tutorial_window_shown(1), Some(false));
        assert_eq!(t.tutorial_window_shown(2), Some(true));
        assert_eq!(t.tutorial_window_shown(8), Some(true));
        assert_eq!(t.tutorial_window_shown(16), None);
        let g = t.galaxy_map.unwrap();
        assert!(g.has_planet(0) && !g.has_planet(1) && g.has_planet(2));
        assert!(!g.has_planet(32));
    }

    #[test]
    fn pazaak_count_accepts_int_or_byte_entries() {
        let mut gff = sample().to_gff();
        for f in &mut gff.root.fields {
            if f.label == "PT_PAZAAKCARDS"
                && let Value::List(l) = &mut f.value
                && let Some(last) = l.last_mut()
            {
                last.fields[0].value = Value::Byte(7);
            }
        }
        let t = PartyTable::from_gff(&gff).unwrap();
        assert_eq!(t.pazaak_cards, vec![1, 0, 7]);
    }

    #[test]
    fn member_count_mismatch_warns() {
        let mut t = sample();
        t.declared_members = 1;
        let back = PartyTable::from_gff(&t.to_gff()).unwrap();
        assert_eq!(back.warnings.len(), 1);
        assert_eq!(back.warnings[0].code, "member-count");
    }

    #[test]
    fn required_fields_and_list_limits() {
        let mut gff = sample().to_gff();
        gff.root.fields.retain(|f| f.label != "PT_GOLD");
        assert!(matches!(
            PartyTable::from_gff(&gff),
            Err(SaveError::MissingField {
                label: "PT_GOLD",
                ..
            })
        ));
        let mut gff = sample().to_gff();
        for f in &mut gff.root.fields {
            if f.label == "JNL_Entries" {
                f.value = Value::List(vec![Struct::new(0); MAX_PT_LIST_ENTRIES + 1]);
            }
        }
        assert!(matches!(
            PartyTable::from_gff(&gff),
            Err(SaveError::TooMany { .. })
        ));
        let mut gff = sample().to_gff();
        for f in &mut gff.root.fields {
            if f.label == "JNL_Entries" {
                f.value = Value::List(vec![Struct::new(0); MAX_PT_LIST_ENTRIES]);
            }
        }
        assert!(PartyTable::from_gff(&gff).is_ok());
        let mut gff = sample().to_gff();
        for f in &mut gff.root.fields {
            if f.label == "PT_MEMBERS" {
                f.value = Value::Int(1);
            }
        }
        assert!(matches!(
            PartyTable::from_gff(&gff),
            Err(SaveError::WrongFieldType { .. })
        ));
    }
}
