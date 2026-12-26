// SPDX-License-Identifier: GPL-3.0-or-later

//! What a combat attack looks and sounds like, from the profile's tables
//! (the tables and their open points are described in the knowledge base).
//!
//! The core reports an attack as numbers; this resolver says, for a weapon
//! base item and the target, which projectile model and which sound resrefs
//! belong to the shot, impact, swing, hit, parry and clash cues. Presentation
//! only: nothing here reaches the core, the protocol or a save.
//!
//! The mapping, all from the tables (no resref is written into the code):
//!
//! * `baseitems.2da` `rangedweapon` is the ranged flag; `ammunitiontype` is a
//!   row of `ammunitiontypes.2da` (`model` the bolt, `shotsound0/1`,
//!   `impactsound0/1`, `muzzleflash`, `shieldhit`); `weaponmattype` is a row
//!   of `weaponsounds.2da` (melee only); `weaponsize` picks short or long
//!   swings.
//! * `weaponsounds.2da` has a pair or triple of columns per cue group:
//!   `swingshort`, `swinglong`, `swingtwirl`, `parry`, `clash` and one group
//!   per target material (`cloth`, `leather`, `armor`, `forcefield`, `metal`,
//!   `wood`, `stone`); the hit sound is the material group of the target.
//! * The target's material: the `armortype` of its equipped body armour's
//!   base item, else the `armortype` of the `appearancesndset.2da` row that
//!   `appearance.2da` `soundapptype` names, else a guess (see
//!   [`FALLBACK_MATERIAL`]). A group is used only if `weaponsounds.2da` has
//!   columns for it.
//! * An unarmed attacker (no base item) uses the `weapon` column of its
//!   appearance's `appearancesndset.2da` row, else the first `weaponsounds`
//!   row.
//!
//! No table gives a miss sound, a critical sound or a bolt colour: those stay
//! empty. Missing or malformed tables give an empty resolver that answers
//! every query with empty results.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

/// The material assumed for a target whose tables name none (an unarmoured
/// humanoid: its `appearancesndset` row has no `armortype`). KotOR.js plays
/// this group for every hit; it is a guess here too.
pub const FALLBACK_MATERIAL: &str = "leather";

/// What the adapter knows about an attack when it asks for its effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FxQuery {
    /// The attacker's weapon: a `baseitems.2da` row. `None` for an unarmed
    /// attacker or one whose weapon is not known.
    pub base_item: Option<u32>,
    /// The `appearance.2da` row of the attacker (unarmed sound set).
    pub attacker_appearance: Option<i32>,
    /// The base item of the armour the target wears (body slot).
    pub target_armour: Option<u32>,
    /// The `appearance.2da` row of the target.
    pub target_appearance: Option<i32>,
    /// The base item of the weapon the target fights with (its parry and
    /// clash sounds are the deflection cues against a ranged attacker).
    pub defender_weapon: Option<u32>,
}

/// The effects of one attack. Every list holds lowercase resrefs, in column
/// order, without duplicates and without empty cells; the frontend picks one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FxInfo {
    /// The weapon is ranged (`baseitems.2da` `rangedweapon`).
    pub ranged: bool,
    /// The bolt model (`ammunitiontypes.2da` `model`), empty if none.
    pub projectile_model: String,
    /// The alternate bolt model (`model1`; what it is for is not known),
    /// empty if none or equal to the main one.
    pub projectile_model_alt: String,
    /// The muzzle flash model (`muzzleflash`), empty if none.
    pub muzzle_flash_model: String,
    /// `ammunitiontypes.2da` `shieldhit` (its meaning is not known).
    pub shield_hit: bool,
    /// `shotsound0/1`.
    pub shot_sounds: Vec<String>,
    /// `impactsound0/1`.
    pub impact_sounds: Vec<String>,
    /// The swing chosen by the weapon's size (`swingshort` for small and
    /// medium weapons, `swinglong` for large ones).
    pub swing_sounds: Vec<String>,
    /// `swingshort0..2`.
    pub swing_short_sounds: Vec<String>,
    /// `swinglong0..2`.
    pub swing_long_sounds: Vec<String>,
    /// `swingtwirl0/1`.
    pub swing_twirl_sounds: Vec<String>,
    /// The target-material group of the weapon's `weaponsounds` row.
    pub hit_sounds: Vec<String>,
    /// No table has a miss sound.
    pub miss_sounds: Vec<String>,
    /// `parry0/1` of the weapon's row.
    pub parry_sounds: Vec<String>,
    /// `clash0/1` of the weapon's row.
    pub clash_sounds: Vec<String>,
    /// No table has a critical sound.
    pub critical_sounds: Vec<String>,
    /// `parry0/1` of the target's own weapon (the deflection cue).
    pub defender_parry_sounds: Vec<String>,
    /// `clash0/1` of the target's own weapon.
    pub defender_clash_sounds: Vec<String>,
    /// The material group `hit_sounds` came from, empty if none.
    pub target_material: String,
    /// The material was not named by any table ([`FALLBACK_MATERIAL`]).
    pub material_guessed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct ItemFx {
    ranged: bool,
    ammunition: Option<usize>,
    sound_row: Option<usize>,
    large: bool,
    /// `armortype` (a material group name), lowercase.
    armour_material: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct AmmoFx {
    model: String,
    model_alt: String,
    muzzle_flash: String,
    shield_hit: bool,
    shot: Vec<String>,
    impact: Vec<String>,
}

/// One `weaponsounds.2da` row: lowercase column name to lowercase resref.
type SoundRow = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct SoundSet {
    material: Option<String>,
    weapon_row: Option<usize>,
}

/// The combat content of a profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CombatFx {
    items: Vec<ItemFx>,
    ammunition: Vec<Option<AmmoFx>>,
    sounds: Vec<SoundRow>,
    sound_sets: Vec<SoundSet>,
    /// `appearance.2da` row to `appearancesndset.2da` row.
    appearance_sets: Vec<Option<usize>>,
    /// `visualeffects.2da` row label (the `VFX_*` number) to its model resref.
    visual_models: BTreeMap<i64, String>,
    /// `visualeffects.2da` row label to its beam model resref (`progfx_duration`).
    visual_beams: BTreeMap<i64, String>,
    /// `visualeffects.2da` row label to its sound columns.
    visual_sounds: BTreeMap<i64, VisualSounds>,
    /// `visualeffects.2da` row label to its models by phase.
    visual_rows: BTreeMap<i64, VisualRow>,
    /// (ADR-0062) `visualeffects.2da` row label to the row's `label` column
    /// (its `VFX_*` name, upper case), for the rows whose label is one.
    visual_labels: BTreeMap<i64, String>,
    /// (ADR-0062 V6) The models `visualeffects.2da` names that the resource
    /// stack does not hold (lowercase): the game data names them, but no
    /// install ships them, so nothing can draw them.
    unshipped_models: BTreeSet<String>,
    /// `effecticon.2da` row label (what `SetEffectIcon` names) to its row (C8).
    effect_icons: BTreeMap<i64, EffectIconRow>,
}

/// One row of `effecticon.2da` (C8 of the effects-gaps audit): the picture of an effect on a
/// party member's frame. Provisional: which order the icons go in and
/// how many fit are not researched.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EffectIconRow {
    /// `label` (the table's name for the row, upper case), the HUD's tooltip source.
    pub label: String,
    /// `iconresref`, lowercase, empty when the row names none.
    pub icon: String,
    /// `good`: a benefit (the frame tints it green) rather than a harm.
    pub good: bool,
    /// `priority`: the table's own ordering number.
    pub priority: i64,
}

/// The rows of `effecticon.2da` by their label (the number a script passes).
fn effect_icon_rows(table: Option<&TwoDa>) -> BTreeMap<i64, EffectIconRow> {
    let Some(t) = table else {
        return BTreeMap::new();
    };
    (0..t.row_count())
        .filter_map(|r| {
            let label: i64 = t.rows.get(r)?.label.trim().parse().ok()?;
            Some((
                label,
                EffectIconRow {
                    label: t
                        .cell_by_name(r, "label")
                        .map(|v| v.trim().to_owned())
                        .unwrap_or_default(),
                    icon: resref(t, r, "iconresref").unwrap_or_default(),
                    good: number(t, r, "good") == Some(1),
                    priority: number(t, r, "priority").unwrap_or(0),
                },
            ))
        })
        .collect()
}

/// A cell as a lowercase resref, `None` if empty or `****`.
fn resref(table: &TwoDa, row: usize, column: &str) -> Option<String> {
    let v = table.cell_by_name(row, column)?.trim();
    (!v.is_empty() && v != "****").then(|| v.to_ascii_lowercase())
}

fn number(table: &TwoDa, row: usize, column: &str) -> Option<i64> {
    table.cell_by_name(row, column)?.trim().parse().ok()
}

fn index(table: &TwoDa, row: usize, column: &str) -> Option<usize> {
    usize::try_from(number(table, row, column)?).ok()
}

fn push_unique(list: &mut Vec<String>, value: Option<String>) {
    if let Some(v) = value
        && !list.contains(&v)
    {
        list.push(v);
    }
}

/// The columns of `visualeffects.2da` that name a model, best first: the
/// impact at the middle of the target (`imp_root_m_node`), the other impact
/// nodes, then the duration nodes. Any other `*_node` column is the last
/// resort. (Which node a size picks is not known per row.)
const VISUAL_MODEL_COLUMNS: [&str; 6] = [
    "imp_root_m_node",
    "imp_impact_node",
    "imp_headcon_node",
    "imp_root_s_node",
    "imp_root_l_node",
    "imp_root_h_node",
];

/// The sounds of one `visualeffects.2da` row (lowercase resrefs, empty for none).
///
/// `soundimpact` is heard when the effect starts, `soundduration` while a
/// timed effect lasts, `soundcessastion` (the table's spelling) when it ends.
/// The model files carry no sound events of their own: no effect model has a
/// `snd_` clip event but the footstep and ground-hit ones of creatures.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VisualSounds {
    /// `soundimpact`.
    pub impact: String,
    /// `soundduration`.
    pub duration: String,
    /// `soundcessastion`.
    pub cessation: String,
}

/// The sounds of every row of `visualeffects.2da` that has one.
fn visual_sounds(table: Option<&TwoDa>) -> BTreeMap<i64, VisualSounds> {
    let Some(t) = table else {
        return BTreeMap::new();
    };
    (0..t.row_count())
        .filter_map(|r| {
            let number: i64 = t.rows.get(r)?.label.trim().parse().ok()?;
            let sounds = VisualSounds {
                impact: resref(t, r, "soundimpact").unwrap_or_default(),
                duration: resref(t, r, "soundduration").unwrap_or_default(),
                cessation: resref(t, r, "soundcessastion").unwrap_or_default(),
            };
            (sounds != VisualSounds::default()).then_some((number, sounds))
        })
        .collect()
}

/// (ADR-0062 V6) Every model resref `visualeffects.2da` names (its `*_node`
/// columns) and every beam model, lowercase.
fn named_models(table: Option<&TwoDa>, beams: &BTreeMap<i64, String>) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = beams.values().filter(|b| !b.is_empty()).cloned().collect();
    if let Some(t) = table {
        for r in 0..t.row_count() {
            for c in &t.columns {
                if c.to_ascii_lowercase().ends_with("_node")
                    && let Some(m) = resref(t, r, c)
                {
                    out.insert(m);
                }
            }
        }
    }
    out
}

/// (ADR-0062) The `label` column of every row of `visualeffects.2da` that
/// holds a `VFX_*` name (upper case, trimmed).
fn visual_labels(table: Option<&TwoDa>) -> BTreeMap<i64, String> {
    let Some(t) = table else {
        return BTreeMap::new();
    };
    (0..t.row_count())
        .filter_map(|r| {
            let number: i64 = t.rows.get(r)?.label.trim().parse().ok()?;
            let label = t.cell_by_name(r, "label")?.trim().to_ascii_uppercase();
            label.starts_with("VFX_").then_some((number, label))
        })
        .collect()
}

/// The model resref of every row of `visualeffects.2da` (lowercase, empty for a
/// row that names none).
fn visual_models(table: Option<&TwoDa>) -> BTreeMap<i64, String> {
    let Some(t) = table else {
        return BTreeMap::new();
    };
    (0..t.row_count())
        .filter_map(|r| {
            let number: i64 = t.rows.get(r)?.label.trim().parse().ok()?;
            let model = {
                VISUAL_MODEL_COLUMNS
                    .iter()
                    .find_map(|c| resref(t, r, c))
                    .or_else(|| {
                        t.columns
                            .iter()
                            .filter(|c| c.to_ascii_lowercase().ends_with("_node"))
                            .find_map(|c| resref(t, r, c))
                    })
                    .unwrap_or_default()
            };
            Some((number, model))
        })
        .collect()
}

/// Where on its target an effect model hangs (`visualeffects.2da` column
/// family: `*_root_*_node` the target's own origin, `*_impact_node` its
/// `impact` hook, `*_headcon_node` its head conjure hook). Provisional:
/// the reference engine (KotOR.js `EffectVisualEffect.ts`)
/// is the source of the three places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualAt {
    /// The target's origin (its feet), a model drawn around the whole body.
    Root,
    /// The `impact` hook node, the chest.
    Impact,
    /// The `headconjure` hook node (else `headhook`), the head.
    Head,
}

impl VisualAt {
    /// The word the frontend reads (`root`, `impact`, `head`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Impact => "impact",
            Self::Head => "head",
        }
    }
}

/// One model of an effect phase: its lowercase resref and where it hangs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualModel {
    /// The model resref (lowercase).
    pub resref: String,
    /// Where it hangs on the target.
    pub at: VisualAt,
}

/// The models of an effect by phase.
///
/// `visualeffects.2da` has one set of `imp_*` model columns and one set of
/// `ces_*` columns. A row of `type_fd` `F` (fire and forget) shows its `imp_*`
/// models once, when the effect lands (`impact`); a row of `D` shows them while
/// the effect lasts (`duration`); the `ces_*` columns are not read (empty and unused)
/// and `cessation` stays empty. Every present column is a model: a row with an
/// impact node, a root node and a head node shows all three. Provisional: no research covers the table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VisualPhases {
    /// The row has `type_fd` `D`.
    pub lasting: bool,
    /// Models shown once when the effect lands.
    pub impact: Vec<VisualModel>,
    /// Models shown while the effect lasts.
    pub duration: Vec<VisualModel>,
    /// Models shown when the effect ends.
    pub cessation: Vec<VisualModel>,
    /// A size variant (`*_root_s/m/l/h_node`) was wanted and blank, so another
    /// variant of the row stands in for it (counted by the frontend).
    pub size_fallback: bool,
    /// The row's `progfx_*` numbers (C3), each with what it draws. Empty for a
    /// row that names none.
    pub prog: Vec<VisualProg>,
}

/// What the engine-coded `progfx_*` numbers of `visualeffects.2da` draw
/// (C3 of the effects-gaps audit). Provisional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgKind {
    /// 1401 to 1499: the target's own body drawn again, a hair larger, with the
    /// texture `fx_tex_NN` (KotOR.js `EffectVisualEffect.ts` `getProgFXTexture`,
    /// commit 002dfe03). The force shield and stealth looks.
    Shell {
        /// The texture resref.
        texture: String,
    },
    /// 608 to 621: a beam model, drawn by `EffectBeam` (`visual_beams`), not on
    /// an object.
    Beam,
    /// A number no reference explains (12xx, 13xx, 17xx, 18xx, 20xx in the K1CP
    /// profile): counted by the frontend, nothing is drawn.
    Unmapped,
}

/// The texture of a shell number: `1400 + n` names `fx_tex_NN` with `NN` the
/// `n`th texture, skipping 13, except 26 which is `fx_tex_stealth` (the
/// reference's reading, provisional). `None` outside 1401 to 1499.
#[must_use]
pub fn progfx_shell_texture(progfx: i64) -> Option<String> {
    if !(1401..1500).contains(&progfx) {
        return None;
    }
    let n = progfx - 1400;
    if n == 26 {
        return Some("fx_tex_stealth".to_owned());
    }
    let n = if n >= 13 { n + 1 } else { n };
    Some(format!("fx_tex_{n:02}"))
}

/// What a `progfx_*` number draws.
#[must_use]
pub fn progfx_kind(progfx: i64) -> ProgKind {
    if let Some(texture) = progfx_shell_texture(progfx) {
        ProgKind::Shell { texture }
    } else if beam_model_of(progfx).is_some() {
        ProgKind::Beam
    } else {
        ProgKind::Unmapped
    }
}

/// One procedural effect of a row: the number, what it draws and in which
/// phase (`impact` once, `duration` while the effect lasts, `cessation` when
/// it ends).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualProg {
    /// `impact`, `duration` or `cessation`.
    pub phase: &'static str,
    /// The `progfx_*` number.
    pub number: i64,
    /// What it draws.
    pub kind: ProgKind,
}

/// The model columns of one phase of a row: head, impact and the four size
/// variants of the root node (small, medium, large, huge).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct NodeSet {
    head: Option<String>,
    impact: Option<String>,
    root: [Option<String>; 4],
}

impl NodeSet {
    fn read(table: &TwoDa, row: usize, prefix: &str) -> Self {
        let col = |name: &str| resref(table, row, &format!("{prefix}_{name}_node"));
        Self {
            head: col("headcon"),
            impact: col("impact"),
            root: [col("root_s"), col("root_m"), col("root_l"), col("root_h")],
        }
    }

    /// The models for a target of `size` (`appearance.2da` `sizecategory`; 0 for an object
    /// without one, which counts as medium; `-1` for a standalone ground or AoE effect).
    /// Size 4 takes the large root, else the medium; above 4 the huge, else large,
    /// else medium; 3 and below the medium one only; the small root is never used on an attached
    /// effect. The bool says a later variant of the order was used.
    fn models(&self, size: i64) -> (Vec<VisualModel>, bool) {
        let mut out = Vec::new();
        if let Some(r) = &self.head {
            out.push(VisualModel {
                resref: r.clone(),
                at: VisualAt::Head,
            });
        }
        if let Some(r) = &self.impact {
            out.push(VisualModel {
                resref: r.clone(),
                at: VisualAt::Impact,
            });
        }
        // The order of root variants for the target size; the small root
        // (index 0) is never asked for. A standalone ground or AoE effect (`size < 0`)
        // instead shows one model: the first filled of head, impact, root M, S, L, H.
        let order: &[usize] = match size {
            ..=-1 => &[1, 0, 2, 3],
            4 => &[2, 1],
            5.. => &[3, 2, 1],
            _ => &[1],
        };
        let mut fallback = false;
        if size < 0 {
            out.clear();
            let single = self
                .head
                .as_ref()
                .map(|r| (r, VisualAt::Head))
                .or_else(|| self.impact.as_ref().map(|r| (r, VisualAt::Impact)))
                .or_else(|| {
                    order
                        .iter()
                        .find_map(|i| self.root.get(*i).and_then(Option::as_ref))
                        .map(|r| (r, VisualAt::Root))
                });
            if let Some((r, at)) = single {
                out.push(VisualModel {
                    resref: r.clone(),
                    at,
                });
            }
            return (out, false);
        }
        let pick = order
            .iter()
            .position(|i| self.root.get(*i).is_some_and(Option::is_some));
        if let Some(p) = pick {
            fallback = p != 0;
            if let Some(Some(r)) = self.root.get(order[p]) {
                out.push(VisualModel {
                    resref: r.clone(),
                    at: VisualAt::Root,
                });
            }
        }
        (out, fallback)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct VisualRow {
    lasting: bool,
    imp: NodeSet,
    /// `progfx_impact`, `progfx_duration`, `progfx_cessation`.
    prog: [Option<i64>; 3],
}

/// The phase models of every row of `visualeffects.2da`.
fn visual_rows(table: Option<&TwoDa>) -> BTreeMap<i64, VisualRow> {
    let Some(t) = table else {
        return BTreeMap::new();
    };
    (0..t.row_count())
        .filter_map(|r| {
            let label: i64 = t.rows.get(r)?.label.trim().parse().ok()?;
            let row = VisualRow {
                lasting: t
                    .cell_by_name(r, "type_fd")
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("d")),
                imp: NodeSet::read(t, r, "imp"),
                prog: [
                    number(t, r, "progfx_impact"),
                    number(t, r, "progfx_duration"),
                    number(t, r, "progfx_cessation"),
                ],
            };
            Some((label, row))
        })
        .collect()
}

/// The beam model for a `progfx_duration` number of `visualeffects.2da`.
///
/// The engine maps these numbers to models in code, not in a table. The
/// pairs are a transcription of facts from KotOR.js `src/effects/EffectBeam.ts`
/// (commit 002dfe03, GPL-3.0), not ported code.
fn beam_model_of(progfx: i64) -> Option<&'static str> {
    Some(match progfx {
        608 => "v_lightns_dur",
        609 => "v_lightnx_dur",
        610 => "v_drddisab_dur",
        611 => "v_drdkill_dur",
        612 => "v_deathfld_dur",
        613 => "v_drain_dur",
        614 => "v_flame_dur",
        615 => "v_stunray_dur",
        616 => "v_coldray_dur",
        617 => "v_ionray01_dur",
        618 => "v_ionray02_dur",
        619 => "v_fstorm_dur",
        620 => "v_drdstun_dur",
        621 => "v_fshock_dur",
        _ => return None,
    })
}

/// The beam model of every row of `visualeffects.2da` whose `progfx_duration`
/// names one (rows with an unknown number are left out: no fallback model).
fn visual_beams(table: Option<&TwoDa>) -> BTreeMap<i64, String> {
    let Some(t) = table else {
        return BTreeMap::new();
    };
    (0..t.row_count())
        .filter_map(|r| {
            let number: i64 = t.rows.get(r)?.label.trim().parse().ok()?;
            let progfx: i64 = t.cell_by_name(r, "progfx_duration")?.trim().parse().ok()?;
            Some((number, beam_model_of(progfx)?.to_owned()))
        })
        .collect()
}

impl CombatFx {
    /// No tables: every query answers with empty results.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// The model of a `VFX_*` number (a `visualeffects.2da` row), empty when
    /// the row is missing or names none.
    #[must_use]
    pub fn visual_effect_model(&self, effect: i64) -> String {
        self.visual_models.get(&effect).cloned().unwrap_or_default()
    }

    /// (ADR-0062 V6) Whether `visualeffects.2da` names model `resref` while
    /// no install layer ships it (a dangling reference in the game data, not
    /// a cache fault).
    #[must_use]
    pub fn visual_model_unshipped(&self, resref: &str) -> bool {
        self.unshipped_models.contains(&resref.to_ascii_lowercase())
    }

    /// (ADR-0062) The `label` of `VFX_*` number `effect` in `visualeffects.2da`
    /// when it is a `VFX_*` name, "" otherwise.
    #[must_use]
    pub fn visual_effect_label(&self, effect: i64) -> String {
        self.visual_labels.get(&effect).cloned().unwrap_or_default()
    }

    /// The `VFX_*` numbers whose `visualeffects.2da` label is `name`, ascending.
    pub fn visual_effects_labelled(&self, name: &str) -> impl Iterator<Item = i64> {
        self.visual_labels
            .iter()
            .filter(move |(_, label)| *label == name)
            .map(|(effect, _)| *effect)
    }

    /// The models of a `VFX_*` number by phase (impact, duration, cessation)
    /// for a target of `size` (`appearance.2da` `sizecategory`; 0 for none,
    /// as for a door or placeable; `-1` for a standalone ground or AoE effect). Empty for a missing row. Provisional.
    #[must_use]
    pub fn visual_effect_phases(&self, effect: i64, size: i64) -> VisualPhases {
        let Some(row) = self.visual_rows.get(&effect) else {
            return VisualPhases::default();
        };
        let (start, fell) = row.imp.models(size);
        let (impact, duration) = if row.lasting {
            (Vec::new(), start)
        } else {
            (start, Vec::new())
        };
        // C3: a lasting row shows its impact number while the effect lasts, once
        // for the same number as its duration; a fire-and-forget row shows it once.
        let mut prog: Vec<VisualProg> = Vec::new();
        let [p_impact, p_duration, p_cessation] = row.prog;
        let mut push = |phase: &'static str, number: Option<i64>| {
            if let Some(number) = number
                && !prog.iter().any(|p| p.number == number && p.phase == phase)
            {
                prog.push(VisualProg {
                    phase,
                    number,
                    kind: progfx_kind(number),
                });
            }
        };
        push(if row.lasting { "duration" } else { "impact" }, p_impact);
        push("duration", p_duration);
        push("cessation", p_cessation);
        VisualPhases {
            lasting: row.lasting,
            impact,
            duration,
            // The `ces_*` columns are unused by the game; cessation comes
            // from the `cessation` clips of the attached models.
            cessation: Vec::new(),
            size_fallback: fell,
            prog,
        }
    }

    /// The beam model of a `VFX_*` number (a `visualeffects.2da` row), empty when
    /// the row is missing or its `progfx_duration` number names no known beam.
    #[must_use]
    pub fn visual_effect_beam_model(&self, effect: i64) -> String {
        self.visual_beams.get(&effect).cloned().unwrap_or_default()
    }

    /// Every `effecticon.2da` row, by the number a script passes (C8).
    pub fn effect_icon_rows(&self) -> impl Iterator<Item = &EffectIconRow> {
        self.effect_icons.values()
    }

    /// The `effecticon.2da` row a script's icon number names, if the table has it (C8).
    #[must_use]
    pub fn effect_icon(&self, icon: i64) -> Option<&EffectIconRow> {
        self.effect_icons.get(&icon)
    }

    /// The sounds of a `VFX_*` number (a `visualeffects.2da` row); all empty
    /// when the row is missing or names none.
    #[must_use]
    pub fn visual_effect_sounds(&self, effect: i64) -> VisualSounds {
        self.visual_sounds.get(&effect).cloned().unwrap_or_default()
    }

    /// Whether the resolver knows any base item.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Builds the resolver from the tables. Without `baseitems` it is empty;
    /// any other missing table only loses its own cues.
    #[must_use]
    pub fn from_tables(
        baseitems: Option<&TwoDa>,
        ammunitiontypes: Option<&TwoDa>,
        weaponsounds: Option<&TwoDa>,
        appearancesndset: Option<&TwoDa>,
        appearance: Option<&TwoDa>,
    ) -> Self {
        let Some(baseitems) = baseitems else {
            return Self::none();
        };
        let sounds: Vec<SoundRow> = weaponsounds
            .map(|t| {
                (0..t.row_count())
                    .map(|r| {
                        t.columns
                            .iter()
                            .filter(|c| !c.eq_ignore_ascii_case("label"))
                            .filter_map(|c| Some((c.to_ascii_lowercase(), resref(t, r, c)?)))
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default();
        let ammunition = ammunitiontypes
            .map(|t| (0..t.row_count()).map(|r| ammo_row(t, r)).collect())
            .unwrap_or_default();
        let items = (0..baseitems.row_count())
            .map(|r| ItemFx {
                ranged: number(baseitems, r, "rangedweapon") == Some(1),
                ammunition: index(baseitems, r, "ammunitiontype"),
                sound_row: index(baseitems, r, "weaponmattype").filter(|i| *i < sounds.len()),
                large: number(baseitems, r, "weaponsize").is_some_and(|s| s >= 3),
                armour_material: resref(baseitems, r, "armortype"),
            })
            .collect();
        let sound_sets = appearancesndset
            .map(|t| {
                (0..t.row_count())
                    .map(|r| SoundSet {
                        material: resref(t, r, "armortype"),
                        weapon_row: index(t, r, "weapon").filter(|i| *i < sounds.len()),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let appearance_sets = appearance
            .map(|t| {
                (0..t.row_count())
                    .map(|r| index(t, r, "soundapptype"))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            items,
            ammunition,
            sounds,
            sound_sets,
            appearance_sets,
            visual_models: BTreeMap::new(),
            visual_beams: BTreeMap::new(),
            visual_sounds: BTreeMap::new(),
            visual_rows: BTreeMap::new(),
            visual_labels: BTreeMap::new(),
            unshipped_models: BTreeSet::new(),
            effect_icons: BTreeMap::new(),
        }
    }

    /// Reads the five tables from the resource stack. Empty if `baseitems`
    /// is missing or does not parse (a synthetic module has none).
    #[must_use]
    pub fn from_manager(manager: &ResourceManager) -> Self {
        let read = |name: &str| -> Option<TwoDa> {
            let key = ResourceKey::new(ResRef::new(name).ok()?, ResourceType::TwoDa);
            let found = manager.resolve(&key).ok()??;
            TwoDa::parse(&found.bytes).ok()
        };
        let mut fx = Self::from_tables(
            read("baseitems").as_ref(),
            read("ammunitiontypes").as_ref(),
            read("weaponsounds").as_ref(),
            read("appearancesndset").as_ref(),
            read("appearance").as_ref(),
        );
        let visual = read("visualeffects");
        fx.visual_models = visual_models(visual.as_ref());
        fx.visual_beams = visual_beams(visual.as_ref());
        fx.visual_sounds = visual_sounds(visual.as_ref());
        fx.visual_rows = visual_rows(visual.as_ref());
        fx.visual_labels = visual_labels(visual.as_ref());
        fx.unshipped_models = named_models(visual.as_ref(), &fx.visual_beams)
            .into_iter()
            .filter(|m| {
                let Ok(r) = ResRef::new(m) else {
                    return true;
                };
                !matches!(
                    manager.resolve(&ResourceKey::new(r, ResourceType::Mdl)),
                    Ok(Some(_))
                )
            })
            .collect();
        fx.effect_icons = effect_icon_rows(read("effecticon").as_ref());
        fx
    }

    fn sound_set_of(&self, appearance: Option<i32>) -> Option<&SoundSet> {
        let row = *self
            .appearance_sets
            .get(usize::try_from(appearance?).ok()?)?;
        self.sound_sets.get(row?)
    }

    /// The group `name` of a `weaponsounds` row: columns `name0`, `name1`,
    /// `name2`.
    fn group(&self, row: Option<usize>, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(cells) = row.and_then(|r| self.sounds.get(r)) {
            for n in 0..3 {
                push_unique(&mut out, cells.get(&format!("{name}{n}")).cloned());
            }
        }
        out
    }

    fn has_group(&self, row: Option<usize>, name: &str) -> bool {
        row.and_then(|r| self.sounds.get(r))
            .is_some_and(|cells| cells.contains_key(&format!("{name}0")))
    }

    /// The effects of an attack with `query`'s weapon on its target. An
    /// unknown base item (a row past the table) answers with empty results,
    /// not as unarmed.
    #[must_use]
    pub fn resolve(&self, query: &FxQuery) -> FxInfo {
        let mut info = FxInfo::default();
        if self.items.is_empty() {
            return info;
        }
        // The deflection cues belong to the defender's weapon, whatever the
        // attacker holds.
        if let Some(def) = query
            .defender_weapon
            .and_then(|b| self.items.get(b as usize))
        {
            info.defender_parry_sounds = self.group(def.sound_row, "parry");
            info.defender_clash_sounds = self.group(def.sound_row, "clash");
        }
        let (item, sound_row) = match query.base_item {
            Some(b) => {
                let Some(item) = self.items.get(b as usize) else {
                    return info;
                };
                (Some(item), item.sound_row)
            }
            // Unarmed: the attacker's own sound set, else the first row.
            None => (
                None,
                self.sound_set_of(query.attacker_appearance)
                    .and_then(|s| s.weapon_row)
                    .or((!self.sounds.is_empty()).then_some(0)),
            ),
        };
        if let Some(item) = item
            && item.ranged
        {
            info.ranged = true;
            if let Some(ammo) = item
                .ammunition
                .and_then(|a| self.ammunition.get(a))
                .and_then(Option::as_ref)
            {
                info.projectile_model.clone_from(&ammo.model);
                info.projectile_model_alt.clone_from(&ammo.model_alt);
                info.muzzle_flash_model.clone_from(&ammo.muzzle_flash);
                info.shield_hit = ammo.shield_hit;
                info.shot_sounds.clone_from(&ammo.shot);
                info.impact_sounds.clone_from(&ammo.impact);
            }
            return info;
        }
        info.swing_short_sounds = self.group(sound_row, "swingshort");
        info.swing_long_sounds = self.group(sound_row, "swinglong");
        info.swing_twirl_sounds = self.group(sound_row, "swingtwirl");
        info.swing_sounds = if item.is_some_and(|i| i.large) {
            info.swing_long_sounds.clone()
        } else {
            info.swing_short_sounds.clone()
        };
        info.parry_sounds = self.group(sound_row, "parry");
        info.clash_sounds = self.group(sound_row, "clash");
        if sound_row.is_some() {
            let (material, guessed) = self.target_material(query, sound_row);
            info.hit_sounds = self.group(sound_row, &material);
            info.target_material = if info.hit_sounds.is_empty() {
                String::new()
            } else {
                material
            };
            info.material_guessed = guessed && !info.hit_sounds.is_empty();
        }
        info
    }

    /// The material group to play for `query`'s target, and whether it was a
    /// guess. Only groups the `weaponsounds` row has are accepted.
    fn target_material(&self, query: &FxQuery, row: Option<usize>) -> (String, bool) {
        let from_armour = query
            .target_armour
            .and_then(|b| self.items.get(b as usize))
            .and_then(|i| i.armour_material.clone());
        let from_set = || {
            self.sound_set_of(query.target_appearance)
                .and_then(|s| s.material.clone())
        };
        from_armour
            .into_iter()
            .chain(from_set())
            .find(|m| self.has_group(row, m))
            .map_or_else(|| (FALLBACK_MATERIAL.to_owned(), true), |m| (m, false))
    }
}

fn ammo_row(t: &TwoDa, r: usize) -> Option<AmmoFx> {
    let model = resref(t, r, "model").or_else(|| resref(t, r, "model0"));
    let mut shot = Vec::new();
    let mut impact = Vec::new();
    for n in 0..2 {
        push_unique(&mut shot, resref(t, r, &format!("shotsound{n}")));
        push_unique(&mut impact, resref(t, r, &format!("impactsound{n}")));
    }
    if model.is_none() && shot.is_empty() && impact.is_empty() {
        return None;
    }
    let model = model.unwrap_or_default();
    let model_alt = resref(t, r, "model1")
        .filter(|m| *m != model)
        .unwrap_or_default();
    Some(AmmoFx {
        model,
        model_alt,
        muzzle_flash: resref(t, r, "muzzleflash").unwrap_or_default(),
        shield_hit: number(t, r, "shieldhit") == Some(1),
        shot,
        impact,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(columns: &[&str], rows: &[&[&str]]) -> TwoDa {
        let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
        for row in rows {
            t.push_row(
                row.iter()
                    .map(|c| (*c != "****").then(|| (*c).to_owned()))
                    .collect(),
            );
        }
        t
    }

    // Row 0 a sword (mat 0, small), 1 a big sword (mat 1, large), 2 a blaster
    // (ranged, ammo 1), 3 body armour (leather), 4 heavy armour (armor),
    // 5 a rifle with an ammo row that does not exist, 6 an item that is
    // neither.
    fn baseitems() -> TwoDa {
        table(
            &[
                "label",
                "rangedweapon",
                "ammunitiontype",
                "weaponmattype",
                "weaponsize",
                "armortype",
            ],
            &[
                &["sword", "****", "****", "0", "2", "****"],
                &["bigsword", "****", "****", "1", "4", "****"],
                &["blaster", "1", "1", "****", "2", "****"],
                &["robe", "****", "****", "****", "****", "Leather"],
                &["plate", "****", "****", "****", "****", "armor"],
                &["rifle", "1", "4", "****", "4", "****"],
                &["junk", "****", "****", "****", "****", "****"],
            ],
        )
    }

    fn ammo() -> TwoDa {
        table(
            &[
                "label",
                "model",
                "model0",
                "model1",
                "shotsound0",
                "shotsound1",
                "impactsound0",
                "impactsound1",
                "muzzleflash",
                "shieldhit",
            ],
            &[
                &[
                    "none", "****", "****", "****", "****", "****", "****", "****", "****", "****",
                ],
                &[
                    "bolt", "BoltA", "BoltA", "BoltB", "shot_a", "shot_b", "imp_a", "imp_a",
                    "flash", "1",
                ],
            ],
        )
    }

    fn weaponsounds() -> TwoDa {
        table(
            &[
                "label",
                "leather0",
                "leather1",
                "armor0",
                "armor1",
                "parry0",
                "parry1",
                "swingshort0",
                "swingshort1",
                "swingshort2",
                "swinglong0",
                "swinglong1",
                "swinglong2",
                "swingtwirl0",
                "swingtwirl1",
                "clash0",
                "clash1",
            ],
            &[
                &[
                    "generic", "l0", "l1", "a0", "a1", "p0", "p1", "ss0", "ss1", "ss2", "sl0",
                    "sl1", "sl2", "st0", "st1", "c0", "c1",
                ],
                &[
                    "saber", "r_l0", "****", "r_a0", "r_a1", "r_p0", "r_p1", "r_ss0", "r_ss1",
                    "r_ss2", "r_sl0", "r_sl1", "r_sl2", "r_st0", "r_st1", "r_c0", "r_c1",
                ],
            ],
        )
    }

    // Sound sets: 0 none, 1 leather skin with its own weapon row, 2 armour.
    fn sndset() -> TwoDa {
        table(
            &["label", "armortype", "weapon"],
            &[
                &["a", "****", "****"],
                &["b", "leather", "1"],
                &["c", "armor", "****"],
            ],
        )
    }

    // Appearance 0 -> set 0, 1 -> set 1, 2 -> set 2, 3 -> no set.
    fn appearance() -> TwoDa {
        table(
            &["label", "soundapptype"],
            &[&["h", "0"], &["b", "1"], &["d", "2"], &["x", "****"]],
        )
    }

    fn fx() -> CombatFx {
        CombatFx::from_tables(
            Some(&baseitems()),
            Some(&ammo()),
            Some(&weaponsounds()),
            Some(&sndset()),
            Some(&appearance()),
        )
    }

    fn q(base_item: Option<u32>) -> FxQuery {
        FxQuery {
            base_item,
            ..FxQuery::default()
        }
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn visual_effects_name_their_sounds_by_row() {
        let mut t = table(
            &[
                "label",
                "imp_root_m_node",
                "soundimpact",
                "soundduration",
                "soundcessastion",
            ],
            &[
                &["a", "Fx_Boom", "Cb_Boom", "****", "****"],
                &["b", "Fx_Beam", "****", "Beam_Loop", "Beam_End"],
                &["c", "Fx_Quiet", "****", "****", "****"],
            ],
        );
        for (row, label) in t.rows.iter_mut().zip(["3003", "2026", "1001"]) {
            label.clone_into(&mut row.label);
        }
        let mut fx = CombatFx::none();
        fx.visual_sounds = visual_sounds(Some(&t));
        let boom = fx.visual_effect_sounds(3003);
        assert_eq!(boom.impact, "cb_boom");
        assert!(boom.duration.is_empty() && boom.cessation.is_empty());
        let beam = fx.visual_effect_sounds(2026);
        assert!(beam.impact.is_empty());
        assert_eq!(
            (beam.duration.as_str(), beam.cessation.as_str()),
            ("beam_loop", "beam_end")
        );
        // A row with no sound, an unknown row and no table are silent.
        assert_eq!(fx.visual_effect_sounds(1001), VisualSounds::default());
        assert_eq!(fx.visual_effect_sounds(9999), VisualSounds::default());
        assert_eq!(
            CombatFx::none().visual_effect_sounds(3003),
            VisualSounds::default()
        );
        assert_eq!(visual_sounds(None), BTreeMap::new());
    }

    #[test]
    fn visual_effects_name_a_beam_model_by_progfx_number() {
        let mut t = table(
            &["label", "progfx_duration"],
            &[
                &["a", "609"],
                &["b", "621"],
                &["c", "****"],
                &["d", "607"],
                &["e", "622"],
            ],
        );
        for (row, label) in t.rows.iter_mut().zip(["1", "2", "3", "4", "5"]) {
            label.clone_into(&mut row.label);
        }
        let mut fx = CombatFx::none();
        fx.visual_beams = visual_beams(Some(&t));
        assert_eq!(fx.visual_effect_beam_model(1), "v_lightnx_dur");
        assert_eq!(fx.visual_effect_beam_model(2), "v_fshock_dur");
        assert_eq!(fx.visual_effect_beam_model(3), "");
        assert_eq!(fx.visual_effect_beam_model(4), "");
        assert_eq!(fx.visual_effect_beam_model(5), "");
        assert_eq!(fx.visual_effect_beam_model(99), "");
        assert!(visual_beams(None).is_empty());
    }

    // Columns of the phase table: a row of each shape the K1CP profile has, and
    // a sized and a cessation one the profile does not.
    fn phase_table() -> TwoDa {
        let mut t = table(
            &[
                "label",
                "type_fd",
                "imp_headcon_node",
                "imp_impact_node",
                "imp_root_s_node",
                "imp_root_m_node",
                "imp_root_l_node",
                "imp_root_h_node",
                "ces_impact_node",
                "ces_root_m_node",
            ],
            &[
                &[
                    "a", "F", "****", "Hit", "****", "Flare", "****", "****", "****", "****",
                ],
                &[
                    "b", "D", "Halo", "Aura", "****", "Glow", "****", "****", "****", "****",
                ],
                &[
                    "c",
                    "D",
                    "****",
                    "****",
                    "SmallRing",
                    "MedRing",
                    "BigRing",
                    "HugeRing",
                    "Fade",
                    "FadeRoot",
                ],
                &[
                    "d", "F", "****", "****", "****", "****", "****", "****", "****", "****",
                ],
                &[
                    "e", "D", "****", "****", "****", "****", "BigOnly", "****", "****", "****",
                ],
            ],
        );
        for (row, label) in t.rows.iter_mut().zip(["1", "2", "3", "4", "5"]) {
            label.clone_into(&mut row.label);
        }
        t
    }

    fn names(models: &[VisualModel]) -> Vec<(String, &'static str)> {
        models
            .iter()
            .map(|m| (m.resref.clone(), m.at.as_str()))
            .collect()
    }

    #[test]
    fn a_fire_and_forget_row_shows_every_column_once_as_impact() {
        let mut fx = CombatFx::none();
        fx.visual_rows = visual_rows(Some(&phase_table()));
        let p = fx.visual_effect_phases(1, 3);
        assert!(!p.lasting && p.duration.is_empty() && p.cessation.is_empty());
        // The impact node used to hide the root node (one model per row).
        assert_eq!(
            names(&p.impact),
            vec![("hit".to_owned(), "impact"), ("flare".to_owned(), "root")]
        );
        assert!(!p.size_fallback);
    }

    #[test]
    fn a_duration_row_shows_head_impact_and_root_while_it_lasts() {
        let mut fx = CombatFx::none();
        fx.visual_rows = visual_rows(Some(&phase_table()));
        let p = fx.visual_effect_phases(2, 3);
        assert!(p.lasting && p.impact.is_empty());
        assert_eq!(
            names(&p.duration),
            vec![
                ("halo".to_owned(), "head"),
                ("aura".to_owned(), "impact"),
                ("glow".to_owned(), "root")
            ]
        );
    }

    #[test]
    fn the_ces_columns_are_not_read() {
        let mut fx = CombatFx::none();
        fx.visual_rows = visual_rows(Some(&phase_table()));
        let p = fx.visual_effect_phases(3, 3);
        assert!(p.cessation.is_empty());
        assert_eq!(names(&p.duration), vec![("medring".to_owned(), "root")]);
    }

    #[test]
    fn the_target_size_picks_the_root_variant() {
        let mut fx = CombatFx::none();
        fx.visual_rows = visual_rows(Some(&phase_table()));
        let root = |size| {
            let p = fx.visual_effect_phases(3, size);
            p.duration[0].resref.clone()
        };
        // The small root is never used on an attached effect.
        assert_eq!(root(1), "medring");
        assert_eq!(root(2), "medring");
        assert_eq!(root(3), "medring");
        assert_eq!(root(4), "bigring");
        assert_eq!(root(5), "hugering");
        // No size (a door, a placeable): the medium one; above 4 the huge one.
        assert_eq!(root(0), "medring");
        assert_eq!(root(9), "hugering");
        assert!(!fx.visual_effect_phases(3, 3).size_fallback);
        assert!(!fx.visual_effect_phases(3, 1).size_fallback);
    }

    #[test]
    fn a_blank_size_variant_follows_the_research_order_and_says_so() {
        let mut fx = CombatFx::none();
        fx.visual_rows = visual_rows(Some(&phase_table()));
        // Row 5 has only a large root: a large target gets it exactly; a medium one gets none
        // (3 and below read only the medium node); a huge one falls from huge to large.
        let large = fx.visual_effect_phases(5, 4);
        assert_eq!(large.duration[0].resref, "bigonly");
        assert!(!large.size_fallback);
        assert!(fx.visual_effect_phases(5, 3).duration.is_empty());
        let huge = fx.visual_effect_phases(5, 5);
        assert_eq!(huge.duration[0].resref, "bigonly");
        assert!(huge.size_fallback);
        // Row 1 has only a medium root: a huge target gets it, counted.
        let huge = fx.visual_effect_phases(1, 5);
        assert_eq!(huge.impact.last().map(|m| m.resref.as_str()), Some("flare"));
        assert!(huge.size_fallback);
    }

    #[test]
    fn a_ground_effect_shows_one_model_in_the_fixed_order() {
        let mut fx = CombatFx::none();
        fx.visual_rows = visual_rows(Some(&phase_table()));
        let one = |effect| names(&fx.visual_effect_phases(effect, -1).duration);
        // Row 2 (D): head first. Row 3 (D, small, medium, large, huge roots): medium.
        assert_eq!(one(2), vec![("halo".to_owned(), "head")]);
        assert_eq!(one(3), vec![("medring".to_owned(), "root")]);
        // Row 5 has only a large root: the order reaches it last-but-one.
        assert_eq!(one(5), vec![("bigonly".to_owned(), "root")]);
        // Row 1 (F): the impact node, as the single impact model.
        assert_eq!(
            names(&fx.visual_effect_phases(1, -1).impact),
            vec![("hit".to_owned(), "impact")]
        );
    }

    #[test]
    fn a_row_with_no_model_or_no_table_has_no_phases() {
        let mut fx = CombatFx::none();
        fx.visual_rows = visual_rows(Some(&phase_table()));
        assert_eq!(fx.visual_effect_phases(4, 3).impact, Vec::new());
        assert_eq!(fx.visual_effect_phases(99, 3), VisualPhases::default());
        assert!(visual_rows(None).is_empty());
        assert_eq!(
            CombatFx::none().visual_effect_phases(1, 3),
            VisualPhases::default()
        );
    }

    #[test]
    fn shell_numbers_name_their_textures_skipping_thirteen() {
        // KotOR.js getProgFXTexture: 1400 + n is the nth texture, 13 skipped, 26 the stealth one.
        assert_eq!(progfx_shell_texture(1401).as_deref(), Some("fx_tex_01"));
        assert_eq!(progfx_shell_texture(1412).as_deref(), Some("fx_tex_12"));
        assert_eq!(progfx_shell_texture(1413).as_deref(), Some("fx_tex_14"));
        assert_eq!(progfx_shell_texture(1425).as_deref(), Some("fx_tex_26"));
        assert_eq!(
            progfx_shell_texture(1426).as_deref(),
            Some("fx_tex_stealth")
        );
        // Outside 1401 to 1499 there is no shell (1400 and 1500 are the open ends).
        for n in [0, 608, 1201, 1300, 1400, 1500, 1700, 2000, -1401] {
            assert_eq!(progfx_shell_texture(n), None, "{n}");
        }
    }

    #[test]
    fn every_progfx_number_is_a_shell_a_beam_or_counted_as_unmapped() {
        assert!(matches!(progfx_kind(1405), ProgKind::Shell { .. }));
        assert_eq!(progfx_kind(608), ProgKind::Beam);
        assert_eq!(progfx_kind(621), ProgKind::Beam);
        for n in [607, 622, 1201, 1202, 1300, 1700, 1702, 1800, 2000, 2001] {
            assert_eq!(progfx_kind(n), ProgKind::Unmapped, "{n}");
        }
    }

    #[test]
    fn a_row_gives_its_procedural_numbers_by_phase() {
        let mut t = table(
            &[
                "label",
                "type_fd",
                "progfx_impact",
                "progfx_duration",
                "progfx_cessation",
            ],
            &[
                &["a", "D", "1401", "1401", "****"],
                &["b", "F", "1405", "****", "****"],
                &["c", "D", "****", "1700", "****"],
                &["d", "F", "1423", "1800", "1301"],
                &["e", "D", "****", "****", "****"],
                &["f", "D", "1412", "1413", "****"],
            ],
        );
        for (row, label) in t.rows.iter_mut().zip(["1", "2", "3", "4", "5", "6"]) {
            label.clone_into(&mut row.label);
        }
        let mut fx = CombatFx::none();
        fx.visual_rows = visual_rows(Some(&t));
        let phases = |n| {
            fx.visual_effect_phases(n, 3)
                .prog
                .into_iter()
                .map(|p| (p.phase, p.number))
                .collect::<Vec<_>>()
        };
        // The same number twice on a lasting row is one shell.
        assert_eq!(phases(1), vec![("duration", 1401)]);
        // A fire-and-forget row shows its impact number once.
        assert_eq!(phases(2), vec![("impact", 1405)]);
        // A duration number alone, and one with nothing to draw it with, still reach the
        // frontend (so it can count the unmapped one).
        assert_eq!(phases(3), vec![("duration", 1700)]);
        assert_eq!(
            phases(4),
            vec![("impact", 1423), ("duration", 1800), ("cessation", 1301)]
        );
        assert_eq!(phases(5), Vec::new());
        // Two different numbers on a lasting row are two shells.
        assert_eq!(phases(6), vec![("duration", 1412), ("duration", 1413)]);
    }

    #[test]
    fn visual_effects_name_a_model_by_row() {
        let mut t = table(
            &["label", "imp_root_m_node", "imp_impact_node", "other_node"],
            &[
                &["a", "Fx_Boom", "****", "****"],
                &["b", "****", "Fx_Hit", "****"],
                &["c", "****", "****", "Fx_Odd"],
                &["d", "****", "****", "****"],
            ],
        );
        for (row, label) in t.rows.iter_mut().zip(["1001", "1002", "1003", "1004"]) {
            label.clone_into(&mut row.label);
        }
        let mut fx = CombatFx::none();
        fx.visual_models = visual_models(Some(&t));
        assert_eq!(fx.visual_effect_model(1001), "fx_boom");
        assert_eq!(fx.visual_effect_model(1002), "fx_hit");
        assert_eq!(fx.visual_effect_model(1003), "fx_odd");
        assert_eq!(fx.visual_effect_model(1004), "");
        assert_eq!(fx.visual_effect_model(99), "");
        assert_eq!(fx.visual_effect_model(0), "");
        assert_eq!(fx.visual_effect_model(-1), "");
        assert!(visual_models(None).is_empty());
    }

    #[test]
    fn a_model_the_table_names_but_no_layer_ships_is_unshipped_adr0062() {
        use cotoroid_resources::{MemoryProvider, ProviderKind};
        let mut t = TwoDa::new(vec!["label".to_owned(), "imp_impact_node".to_owned()]);
        for (number, model) in [("1001", "fx_here"), ("1002", "fx_gone"), ("1003", "****")] {
            t.push_row(vec![
                Some("VFX_X".to_owned()),
                (model != "****").then(|| model.to_owned()),
            ]);
            if let Some(row) = t.rows.last_mut() {
                number.clone_into(&mut row.label);
            }
        }
        let provider = MemoryProvider::new("synthetic", ProviderKind::Override)
            .with("visualeffects.2da", t.to_binary().expect("2da"))
            .expect("key")
            .with("fx_here.mdl", vec![0_u8; 12])
            .expect("key");
        let mut layers = BTreeMap::new();
        layers.insert(
            ProviderKind::Override,
            vec![std::sync::Arc::new(provider) as _],
        );
        let manager = ResourceManager::from_layers(layers).expect("manager");
        let fx = CombatFx::from_manager(&manager);
        assert!(fx.visual_model_unshipped("fx_gone"));
        assert!(
            fx.visual_model_unshipped("FX_GONE"),
            "resrefs are lowercase"
        );
        assert!(!fx.visual_model_unshipped("fx_here"), "shipped");
        assert!(
            !fx.visual_model_unshipped("never_named"),
            "only what the table names"
        );
    }

    #[test]
    fn a_visual_rows_label_names_it_when_it_is_a_vfx_name_adr0062() {
        let mut t = TwoDa::new(vec!["label".to_owned()]);
        for (number, label) in [
            ("1001", "VFX_IMP_ONE"),
            ("1002", " vfx_imp_two "),
            ("1003", "Not_A_Name"),
            ("1004", "****"),
        ] {
            t.push_row(vec![Some(label.to_owned())]);
            if let Some(row) = t.rows.last_mut() {
                number.clone_into(&mut row.label);
            }
        }
        let mut fx = CombatFx::none();
        fx.visual_labels = visual_labels(Some(&t));
        assert_eq!(fx.visual_effect_label(1001), "VFX_IMP_ONE");
        assert_eq!(fx.visual_effect_label(1002), "VFX_IMP_TWO");
        assert_eq!(fx.visual_effect_label(1003), "");
        assert_eq!(fx.visual_effect_label(1004), "");
        assert_eq!(fx.visual_effect_label(9), "");
        assert!(visual_labels(None).is_empty());
    }

    #[test]
    fn a_ranged_item_resolves_its_bolt_and_shot_and_impact_sounds() {
        let info = fx().resolve(&q(Some(2)));
        assert!(info.ranged);
        assert_eq!(info.projectile_model, "bolta");
        assert_eq!(info.projectile_model_alt, "boltb");
        assert_eq!(info.muzzle_flash_model, "flash");
        assert!(info.shield_hit);
        assert_eq!(info.shot_sounds, strs(&["shot_a", "shot_b"]));
        // Equal impact cells are one entry.
        assert_eq!(info.impact_sounds, strs(&["imp_a"]));
        // A ranged shot has no melee cues.
        assert!(info.swing_sounds.is_empty() && info.hit_sounds.is_empty());
    }

    #[test]
    fn a_ranged_item_whose_ammunition_row_is_missing_is_ranged_without_a_bolt() {
        let info = fx().resolve(&q(Some(5)));
        assert!(info.ranged);
        assert_eq!(info.projectile_model, "");
        assert!(info.shot_sounds.is_empty());
    }

    #[test]
    fn a_melee_item_resolves_swing_by_size_and_hit_by_the_targets_armour() {
        let c = fx();
        let small = c.resolve(&FxQuery {
            target_armour: Some(4),
            ..q(Some(0))
        });
        assert!(!small.ranged);
        assert_eq!(small.swing_sounds, strs(&["ss0", "ss1", "ss2"]));
        assert_eq!(small.swing_long_sounds, strs(&["sl0", "sl1", "sl2"]));
        assert_eq!(small.swing_twirl_sounds, strs(&["st0", "st1"]));
        assert_eq!(small.hit_sounds, strs(&["a0", "a1"]));
        assert_eq!(small.target_material, "armor");
        assert!(!small.material_guessed);
        assert_eq!(small.parry_sounds, strs(&["p0", "p1"]));
        assert_eq!(small.clash_sounds, strs(&["c0", "c1"]));
        // No table gives these.
        assert!(small.miss_sounds.is_empty() && small.critical_sounds.is_empty());

        let large = c.resolve(&q(Some(1)));
        assert_eq!(large.swing_sounds, strs(&["r_sl0", "r_sl1", "r_sl2"]));
        // Empty cells are skipped; the armour's `Leather` is matched in lowercase.
        let robed = c.resolve(&FxQuery {
            target_armour: Some(3),
            ..q(Some(1))
        });
        assert_eq!(robed.hit_sounds, strs(&["r_l0"]));
    }

    #[test]
    fn the_targets_material_comes_from_armour_then_its_sound_set_then_a_guess() {
        let c = fx();
        let by = |armour, appearance| {
            c.resolve(&FxQuery {
                target_armour: armour,
                target_appearance: appearance,
                ..q(Some(0))
            })
        };
        // Armour wins over the sound set.
        assert_eq!(by(Some(3), Some(2)).target_material, "leather");
        // No armour: the appearance's sound set.
        assert_eq!(by(None, Some(2)).target_material, "armor");
        // A set without a material, an unknown appearance and an item that is
        // not armour all fall to the guess.
        for (armour, appearance) in [
            (None, Some(0)),
            (None, Some(3)),
            (None, Some(99)),
            (Some(0), None),
        ] {
            let info = by(armour, appearance);
            assert_eq!(info.target_material, FALLBACK_MATERIAL);
            assert!(info.material_guessed);
            assert!(!info.hit_sounds.is_empty());
        }
    }

    #[test]
    fn an_unarmed_attacker_uses_its_sound_set_row_else_the_first() {
        let c = fx();
        // Appearance 1's set names weapon row 1.
        let own = c.resolve(&FxQuery {
            attacker_appearance: Some(1),
            ..q(None)
        });
        assert!(!own.ranged);
        assert_eq!(own.parry_sounds, strs(&["r_p0", "r_p1"]));
        // No appearance: row 0.
        let plain = c.resolve(&q(None));
        assert_eq!(plain.parry_sounds, strs(&["p0", "p1"]));
        assert!(!plain.hit_sounds.is_empty());
    }

    #[test]
    fn the_defenders_weapon_gives_the_deflection_cues() {
        let info = fx().resolve(&FxQuery {
            defender_weapon: Some(1),
            ..q(Some(2))
        });
        assert!(info.ranged);
        assert_eq!(info.defender_parry_sounds, strs(&["r_p0", "r_p1"]));
        assert_eq!(info.defender_clash_sounds, strs(&["r_c0", "r_c1"]));
        // A defender with a ranged weapon has none.
        let none = fx().resolve(&FxQuery {
            defender_weapon: Some(2),
            ..q(Some(2))
        });
        assert!(none.defender_parry_sounds.is_empty());
    }

    #[test]
    fn an_unknown_or_non_weapon_row_is_empty() {
        let c = fx();
        assert_eq!(c.resolve(&q(Some(500))), FxInfo::default());
        // A row that is no weapon: no ranged flag, no sounds.
        let junk = c.resolve(&q(Some(6)));
        assert!(!junk.ranged);
        assert!(junk.swing_sounds.is_empty() && junk.parry_sounds.is_empty());
        assert!(junk.shot_sounds.is_empty());
    }

    #[test]
    fn missing_tables_are_an_empty_resolver() {
        let none = CombatFx::none();
        assert!(none.is_empty());
        assert_eq!(none.resolve(&q(Some(0))), FxInfo::default());
        assert_eq!(none.resolve(&q(None)), FxInfo::default());
        // Without baseitems nothing else helps.
        let c = CombatFx::from_tables(
            None,
            Some(&ammo()),
            Some(&weaponsounds()),
            Some(&sndset()),
            Some(&appearance()),
        );
        assert!(c.is_empty());
        assert_eq!(c.resolve(&q(Some(2))), FxInfo::default());
        // Without the sound tables a melee item resolves nothing and a ranged
        // one keeps what the ammunition table gives; nothing panics.
        let partial = CombatFx::from_tables(Some(&baseitems()), Some(&ammo()), None, None, None);
        assert!(partial.resolve(&q(Some(0))).swing_sounds.is_empty());
        assert!(partial.resolve(&q(Some(0))).hit_sounds.is_empty());
        assert_eq!(partial.resolve(&q(Some(2))).projectile_model, "bolta");
        // Tables without the expected columns are as good as none.
        let blank = table(&["label"], &[&["a"]]);
        let c = CombatFx::from_tables(
            Some(&blank),
            Some(&blank),
            Some(&blank),
            Some(&blank),
            Some(&blank),
        );
        assert_eq!(c.resolve(&q(Some(0))), FxInfo::default());
        // A synthetic resource stack has none of the tables.
        let manager = cotoroid_core::synthetic::manager().unwrap();
        assert!(CombatFx::from_manager(&manager).is_empty());
    }

    #[test]
    fn a_material_the_weapon_row_has_no_columns_for_is_not_used() {
        // The armour names `armor` but row 1 of this table has only leather.
        let ws = table(&["label", "leather0", "parry0"], &[&["x", "l0", "p0"]]);
        let c = CombatFx::from_tables(Some(&baseitems()), None, Some(&ws), None, None);
        let info = c.resolve(&FxQuery {
            target_armour: Some(4),
            ..q(Some(0))
        });
        assert_eq!(info.target_material, "leather");
        assert!(info.material_guessed);
        assert_eq!(info.hit_sounds, strs(&["l0"]));
    }
}
