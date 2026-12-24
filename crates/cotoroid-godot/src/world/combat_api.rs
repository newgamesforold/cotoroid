// SPDX-License-Identifier: GPL-3.0-or-later

//! The combat calls of `CotoroidWorld`: the HUD text of recent attacks and
//! the hit points of those who fought, and the projectile and sound content
//! of an attack. Glue only; the core resolved everything.

use godot::prelude::*;

use super::CotoroidWorld;
use crate::combat_fx::FxInfo;
use crate::stepper::Stepper;

fn strings(list: &[String]) -> PackedStringArray {
    list.iter().map(|s| GString::from(s.as_str())).collect()
}

/// The dictionary of `combat_fx`: every key is always present.
fn fx_to_dict(info: &FxInfo) -> VarDictionary {
    let mut d = VarDictionary::new();
    let text = |s: &str| GString::from(s).to_variant();
    d.set("ranged", info.ranged);
    d.set("projectile_model", &text(&info.projectile_model));
    d.set("projectile_model_alt", &text(&info.projectile_model_alt));
    d.set("muzzle_flash_model", &text(&info.muzzle_flash_model));
    d.set("shield_hit", info.shield_hit);
    d.set("shot_sounds", &strings(&info.shot_sounds));
    d.set("impact_sounds", &strings(&info.impact_sounds));
    d.set("swing_sounds", &strings(&info.swing_sounds));
    d.set("swing_short_sounds", &strings(&info.swing_short_sounds));
    d.set("swing_long_sounds", &strings(&info.swing_long_sounds));
    d.set("swing_twirl_sounds", &strings(&info.swing_twirl_sounds));
    d.set("hit_sounds", &strings(&info.hit_sounds));
    d.set("miss_sounds", &strings(&info.miss_sounds));
    d.set("parry_sounds", &strings(&info.parry_sounds));
    d.set("clash_sounds", &strings(&info.clash_sounds));
    d.set("critical_sounds", &strings(&info.critical_sounds));
    d.set(
        "defender_parry_sounds",
        &strings(&info.defender_parry_sounds),
    );
    d.set(
        "defender_clash_sounds",
        &strings(&info.defender_clash_sounds),
    );
    d.set("target_material", &text(&info.target_material));
    d.set("material_guessed", info.material_guessed);
    d
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// (Protocol v27) A core position in millimetres as a frontend point in
    /// metres (the same mapping every snapshot position gets).
    #[func]
    fn core_point_m(&self, x_mm: i64, y_mm: i64, z_mm: i64) -> Vector3 {
        super::core_point(cotoroid_protocol::Position { x_mm, y_mm, z_mm })
    }

    /// (Protocol v27) The model resref of a `VFX_*` number, a row of
    /// `visualeffects.2da` ("" when the row is missing or names no model), for
    /// `scripts/visual_fx.gd`.
    #[func]
    fn visual_effect_model(&self, effect: i64) -> GString {
        self.stepper.as_ref().map_or_else(GString::new, |s| {
            GString::from(s.visual_effect_model(effect).as_str())
        })
    }

    /// (ADR-0026 amendment 30) The `VFX_*` constant name of a visual effect
    /// number in the profile's `nwscript.nss` (e.g. `VFX_BEAM_FLAME_SPRAY`), ""
    /// when none: beams and grenades pick their look by it.
    #[func]
    fn visual_effect_name(&self, effect: i64) -> GString {
        self.stepper.as_ref().map_or_else(GString::new, |s| {
            GString::from(s.visual_effect_name(effect).as_str())
        })
    }

    /// The visual effect numbers `visual_effect_name` calls `name`, ascending
    /// (one call instead of asking for the name of every number).
    #[func]
    fn visual_effects_named(&self, name: GString) -> PackedInt64Array {
        self.stepper
            .as_ref()
            .map(|s| {
                s.visual_effects_named(&name.to_string())
                    .into_iter()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// (fx-redesign 1.7) The `FORCE_POWER_*` constant name of `spells.2da`
    /// row `spell` in the profile's `nwscript.nss` (e.g.
    /// `FORCE_POWER_FORCE_PUSH`), "" when none: the redesigned power looks
    /// (`scripts/fx_redesign/`) are keyed by it, never by a row number.
    #[func]
    fn spell_constant_name(&self, spell: i64) -> GString {
        self.stepper.as_ref().map_or_else(GString::new, |s| {
            GString::from(s.spell_constant_name(spell).as_str())
        })
    }

    /// (ADR-0062 V6) Whether `visualeffects.2da` names model `resref` while no
    /// install layer ships it: a gap in the game data, not a cache fault. The
    /// frontend says so instead of reporting a missing cache file.
    #[func]
    fn visual_model_unshipped(&self, resref: GString) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.visual_model_unshipped(&resref.to_string()))
    }

    /// (ADR-0062 V4) The `visualeffects.2da` label of `VFX_*` number
    /// `effect` ("" when it is not a `VFX_*` name): a family's row looks are
    /// matched by the constant name and by this label.
    #[func]
    fn visual_effect_label(&self, effect: i64) -> GString {
        self.stepper.as_ref().map_or_else(GString::new, |s| {
            GString::from(s.visual_effect_label(effect).as_str())
        })
    }

    /// (ADR-0062 V4) The `spells.2da` row of a `FORCE_POWER_*` constant
    /// name in the profile's `nwscript.nss`, -1 when it declares none: a
    /// family's target-only look takes its power's side and phases from it.
    #[func]
    fn spell_of_constant(&self, name: GString) -> i64 {
        self.stepper
            .as_ref()
            .map_or(-1, |s| s.spell_of_constant(&name.to_string()))
    }

    /// (fx-redesign 1.2a) The side of `spells.2da` row `spell` from its
    /// `goodevil` cell: "light", "dark" or "universal". A designed power look
    /// takes its accent colour from it.
    #[func]
    fn spell_side(&self, spell: i64) -> GString {
        self.stepper.as_ref().map_or_else(
            || GString::from("universal"),
            |s| GString::from(s.spell_side(spell)),
        )
    }

    /// (fx-redesign 11) The phase lengths of `spells.2da` row `spell` in
    /// ticks: `{conjure, cast, catch}`; empty for no such row. The caster's
    /// arm is up until `conjure + cast` after the cast's start.
    #[func]
    fn power_phase_ticks(&self, spell: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let Some((conjure, cast, catch)) = self
            .stepper
            .as_ref()
            .and_then(|s| s.power_phase_ticks(spell))
        {
            let t = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
            d.set("conjure", t(conjure));
            d.set("cast", t(cast));
            d.set("catch", t(catch));
        }
        d
    }

    /// (ADR-0026 amendment 30) The damage types set in `DAMAGE_TYPE_*` bits,
    /// lowercase without the prefix (`fire`, `cold`, `ion`, ...): typed hits
    /// pick their colour by them.
    #[func]
    fn damage_type_names(&self, bits: i64) -> PackedStringArray {
        let mut out = PackedStringArray::new();
        if let Some(s) = self.stepper.as_ref() {
            for name in s.damage_type_names(bits) {
                out.push(&GString::from(name.as_str()));
            }
        }
        out
    }

    /// The beam model resref of a `VFX_*` number (from the row's
    /// `progfx_duration`), "" when it names none, for `scripts/beam_fx.gd`.
    #[func]
    fn visual_effect_beam_model(&self, effect: i64) -> GString {
        self.stepper.as_ref().map_or_else(GString::new, |s| {
            GString::from(s.visual_effect_beam_model(effect).as_str())
        })
    }

    /// The models of a `VFX_*` number by phase for a target of `size`
    /// (`entity_size_category`; 0 for none), for `scripts/visual_fx.gd`
    /// (C1/C2 of the effects-gaps audit). Every key is always present:
    /// `lasting` (bool, the row is a duration row), `impact`, `duration` and
    /// `cessation` (arrays of `{model, at}` with `at` `root`, `impact` or
    /// `head`), `size_fallback` (bool, a blank size variant was replaced by
    /// another) and `prog` (C3: the row's engine-coded `progfx_*` numbers, each
    /// `{phase, number, kind, texture}` with `kind` `shell` (the body drawn again with
    /// the texture), `beam` or `unmapped`). Provisional.
    #[func]
    fn visual_effect_phases(&self, effect: i64, size: i64) -> VarDictionary {
        // With no module loaded, a profile opened alone (`open_profile`) answers from its own
        // tables: the effects board plays effect rows that way. (A world in the tree always has
        // a stepper, an empty one until a module loads, so the stepper answers only with one.)
        let module = self.stepper.as_ref().filter(|s| s.module_view().is_some());
        let found = match (module, self.profile_fx.as_ref()) {
            (Some(s), _) => s.visual_effect_phases(effect, size),
            (None, Some(fx)) => fx.visual_effect_phases(effect, size),
            (None, None) => crate::combat_fx::VisualPhases::default(),
        };
        let list = |models: &[crate::combat_fx::VisualModel]| -> VarArray {
            models
                .iter()
                .map(|m| {
                    let mut d = VarDictionary::new();
                    d.set("model", &GString::from(m.resref.as_str()));
                    d.set("at", &GString::from(m.at.as_str()));
                    d.to_variant()
                })
                .collect()
        };
        let mut d = VarDictionary::new();
        d.set("lasting", found.lasting);
        d.set("impact", &list(&found.impact));
        d.set("duration", &list(&found.duration));
        d.set("cessation", &list(&found.cessation));
        d.set("size_fallback", found.size_fallback);
        let prog: VarArray = found
            .prog
            .iter()
            .map(|p| {
                let mut e = VarDictionary::new();
                e.set("phase", &GString::from(p.phase));
                e.set("number", p.number);
                let (kind, texture) = match &p.kind {
                    crate::combat_fx::ProgKind::Shell { texture } => ("shell", texture.as_str()),
                    crate::combat_fx::ProgKind::Beam => ("beam", ""),
                    crate::combat_fx::ProgKind::Unmapped => ("unmapped", ""),
                };
                e.set("kind", &GString::from(kind));
                e.set("texture", &GString::from(texture));
                e.to_variant()
            })
            .collect();
        d.set("prog", &prog);
        d
    }

    /// The absolute path of the PNG of the flat texture `resref` (an effect
    /// shell texture, a lens flare), converted into the cache on first use; ""
    /// when the stack holds no such 2D texture or no profile is open.
    #[func]
    fn effect_texture_path(&self, resref: GString) -> GString {
        let name = resref.to_string().to_ascii_lowercase();
        self.icon_file_path(Some(name.as_str()))
    }

    /// The flipbook texture `resref` (`proceduretype cycle` in its TXI, as the
    /// body shells of `visualeffects.2da` are): `path` of a PNG with the frames
    /// in their grid, `numx`, `numy` and `fps`. Empty when the texture is not a
    /// flipbook; [`Self::effect_texture_path`] then has the picture.
    #[func]
    fn effect_texture_flipbook(&self, resref: GString) -> VarDictionary {
        let mut d = VarDictionary::new();
        let name = resref.to_string().to_ascii_lowercase();
        let found = self
            .cache_dir
            .as_deref()
            .and_then(|dir| self.audio_resources.as_ref()?.flipbook_file(dir, &name));
        if let Some((path, book)) = found {
            d.set("path", &GString::from(path.to_string_lossy().as_ref()));
            d.set("numx", i64::from(book.numx));
            d.set("numy", i64::from(book.numy));
            d.set("fps", book.fps);
        }
        d
    }

    /// The `appearance.2da` `sizecategory` of entity `i` (1 tiny to 5 huge), 0
    /// for none.
    #[func]
    fn entity_size_category(&self, i: i64) -> i64 {
        match (self.stepper.as_ref(), usize::try_from(i)) {
            (Some(s), Ok(i)) => s.entity_size_category(i),
            _ => 0,
        }
    }

    /// Recent combat lines under a `combat HP:` header (empty before the
    /// first attack).
    #[func]
    fn combat_text(&self) -> GString {
        self.stepper
            .as_ref()
            .map_or_else(GString::new, |s| GString::from(s.combat_text().as_str()))
    }

    /// The message log, oldest line first: the combat lines of
    /// `combat_text` plus refusals, experience, levels, items, trades,
    /// credits, journal changes and lock attempts (at most 400 lines).
    #[func]
    fn message_log(&self) -> PackedStringArray {
        self.stepper
            .as_ref()
            .map(|s| s.message_log())
            .unwrap_or_default()
            .iter()
            .map(|l| GString::from(l.as_str()))
            .collect()
    }

    /// Counts the lines the log ever got; the panel rebuilds
    /// when it changes.
    #[func]
    fn message_log_serial(&self) -> i64 {
        self.stepper.as_ref().map_or(0, |s| {
            i64::try_from(s.message_log_serial()).unwrap_or(i64::MAX)
        })
    }

    /// Whether the player character is dead, from
    /// `Query::CharacterStatus`. The death screen offers actions only.
    #[func]
    fn player_dead(&self) -> bool {
        self.stepper.as_ref().is_some_and(Stepper::player_dead)
    }

    /// Whether a script ended the game (`EndGame`, ADR-0041
    /// amendment 1): the death screen shows a loss, the ending screen the
    /// campaign's end (`game_end_kind`).
    #[func]
    fn game_ended(&self) -> bool {
        self.stepper.as_ref().is_some_and(Stepper::game_ended)
    }

    /// (Protocol v37, ADR-0050) How the game ended: `""` while it goes on,
    /// `"over"` for a loss (the death screen), `"credits"` for the
    /// campaign's end (the ending screen).
    #[func]
    fn game_end_kind(&self) -> GString {
        self.stepper
            .as_ref()
            .map_or("", Stepper::game_end_kind)
            .into()
    }

    /// (ADR-0050) The credits text to roll, from the profile's credits table
    /// and the talk table, in order; empty when either is missing.
    #[func]
    fn credit_lines(&self) -> PackedStringArray {
        self.stepper
            .as_ref()
            .map(Stepper::credit_lines)
            .unwrap_or_default()
            .iter()
            .map(GString::from)
            .collect()
    }

    /// Whether entity `i` is a corpse now (the snapshot's `dead`); false once
    /// it no longer exists. The frontend fades a body that goes from dead to
    /// gone (`scripts/corpse_fade.gd`). Presentation only.
    #[func]
    fn entity_dead(&self, i: i64) -> bool {
        usize::try_from(i).is_ok_and(|i| {
            self.stepper
                .as_ref()
                .and_then(|s| s.entity_view(i))
                .is_some_and(|v| v.dead)
        })
    }

    /// What a combat action key acts on: `hovered`, `selected` and
    /// `current` are entity indices the caller already found valid for the
    /// action (-1 for none). Returns `{index, select}`, or an empty
    /// dictionary when there is no target. `select` is true when the hovered
    /// entity should become the selected target.
    #[func]
    fn action_target(&self, hovered: i64, selected: i64, current: i64) -> VarDictionary {
        let pick = |v: i64| usize::try_from(v).ok();
        let mut d = VarDictionary::new();
        if let Some(t) = crate::input::action_target(pick(hovered), pick(selected), pick(current)) {
            d.set("index", i64::try_from(t.index).unwrap_or(-1));
            d.set("select", t.select);
        }
        d
    }

    /// The hit-point bars to draw: one dictionary per hostile
    /// living creature, `{index, hp, max_hp, in_combat}`. The frontend decides
    /// which show (hurt, in combat or hovered) and where to anchor them.
    #[func]
    fn hp_bars(&self) -> VarArray {
        // Several panels ask each frame: the array is built once until the world or the leader
        // changes. Callers only read it.
        let key = self
            .stepper
            .as_ref()
            .map(|s| (s.world_changes(), s.leader_id()));
        if let Some((kept_key, kept)) = self.hp_bar_array.borrow().as_ref()
            && Some(*kept_key) == key
        {
            return kept.clone();
        }
        let mut out = VarArray::new();
        for b in self
            .stepper
            .as_ref()
            .map(Stepper::hp_bars)
            .unwrap_or_default()
        {
            let mut d = VarDictionary::new();
            d.set("index", i64::try_from(b.index).unwrap_or(-1));
            d.set("hp", b.hp);
            d.set("max_hp", b.max_hp);
            d.set("in_combat", b.in_combat);
            let hovered_default = crate::input::hp_bar_shows(&b, false);
            d.set("shows", hovered_default);
            out.push(&d.to_variant());
        }
        if let Some(key) = key {
            *self.hp_bar_array.borrow_mut() = Some((key, out.clone()));
        }
        out
    }

    /// The projectile model and sound resrefs of an attack, from
    /// the profile's tables. `base_item` is the `baseitems.2da` row of the
    /// event's `WeaponSource::Item { base_item }`, -1 for unarmed, a creature
    /// weapon or unknown. `target_id` is the target's `EntityId` index as in
    /// the event JSON (-1 unknown); it picks the hit sound by armour or
    /// appearance. Every key is always present: `ranged` (bool),
    /// `projectile_model`, `projectile_model_alt`, `muzzle_flash_model`
    /// (String, "" if none), `shield_hit` (bool), the sound lists
    /// `shot_sounds`, `impact_sounds`, `swing_sounds` (by weapon size),
    /// `swing_short_sounds`, `swing_long_sounds`, `swing_twirl_sounds`,
    /// `hit_sounds`, `miss_sounds`, `parry_sounds`, `clash_sounds`,
    /// `critical_sounds`, `defender_parry_sounds`, `defender_clash_sounds`
    /// (PackedStringArray of lowercase resrefs, possibly empty),
    /// `target_material` (String) and `material_guessed` (bool). There is no
    /// bolt colour in the tables, so no `projectile_color`.
    #[func]
    fn combat_fx(&self, base_item: i64, target_id: i64) -> VarDictionary {
        self.combat_fx_ex(base_item, -1, target_id)
    }

    /// `combat_fx` that also knows the attacker (`EntityId` index, -1
    /// unknown): with `base_item` -1 it uses the attacker's natural weapon
    /// (a creature weapon) and, for an unarmed attacker, its appearance's
    /// sound set; the defender's own weapon gives `defender_parry_sounds`.
    #[func]
    fn combat_fx_ex(&self, base_item: i64, attacker_id: i64, target_id: i64) -> VarDictionary {
        let info = self.stepper.as_ref().map_or_else(FxInfo::default, |s| {
            s.combat_fx(base_item, attacker_id, target_id)
        });
        fx_to_dict(&info)
    }
}
