// SPDX-License-Identifier: GPL-3.0-or-later

//! The character creation calls of `CotoroidWorld` (ADR-0044, piece d): a
//! second `#[godot_api]` block, valid after `open_profile` with no module
//! loaded. Glue only: the draft dictionary becomes a [`Draft`], the answers of
//! `crate::creation` ([`Val`] trees) become Godot values, and the profile's
//! tables are loaded once (`CreationData`) and kept until another profile or
//! module is installed. Every call is safe without a profile.

use godot::prelude::*;

use super::CotoroidWorld;
use crate::creation::{CreationData, Draft, Val};
use cotoroid_core::TalkTable;

fn variant_of(v: &Val) -> Variant {
    match v {
        Val::Bool(b) => b.to_variant(),
        Val::Int(n) => n.to_variant(),
        Val::Str(s) => GString::from(s.as_str()).to_variant(),
        Val::Arr(items) => {
            let mut out = VarArray::new();
            for item in items {
                out.push(&variant_of(item));
            }
            out.to_variant()
        }
        Val::Map(entries) => {
            let mut out = VarDictionary::new();
            for (k, item) in entries {
                out.set(k.as_str(), &variant_of(item));
            }
            out.to_variant()
        }
        Val::IntMap(entries) => {
            let mut out = VarDictionary::new();
            for (k, item) in entries {
                out.set(*k, &variant_of(item));
            }
            out.to_variant()
        }
    }
}

fn dict_of(v: &Val) -> VarDictionary {
    variant_of(v).try_to().unwrap_or_default()
}

fn int_of(v: &Variant) -> Option<i32> {
    i32::try_from(v.try_to::<i64>().ok()?).ok()
}

fn ints_of(v: &Variant) -> Option<Vec<i32>> {
    if let Ok(a) = v.try_to::<VarArray>() {
        return a.iter_shared().map(|x| int_of(&x)).collect();
    }
    v.try_to::<PackedInt32Array>()
        .ok()
        .map(|p| p.as_slice().to_vec())
}

fn text_of(v: Option<Variant>) -> String {
    v.and_then(|v| v.try_to::<GString>().ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// The draft a dictionary describes (keys of the adapter contract). A missing
/// key or a value of the wrong type counts as missing; a negative class,
/// portrait or gender is the default.
fn draft_of(d: &VarDictionary) -> Draft {
    let int = |key: &str| d.get(key).as_ref().and_then(int_of).filter(|n| *n >= 0);
    let abilities = d
        .get("abilities")
        .as_ref()
        .and_then(ints_of)
        .and_then(|a| <[i32; 6]>::try_from(a).ok());
    let mut skills: Vec<(i32, i32)> = d
        .get("skills")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .map(|s| {
            s.iter_shared()
                .filter_map(|(k, v)| Some((int_of(&k)?, int_of(&v)?)))
                .collect()
        })
        .unwrap_or_default();
    skills.sort_unstable();
    Draft {
        class: int("class"),
        gender: int("gender"),
        portrait: int("portrait"),
        abilities,
        skills,
        feats: d
            .get("feats")
            .as_ref()
            .and_then(ints_of)
            .unwrap_or_default(),
        first: text_of(d.get("first")),
        last: text_of(d.get("last")),
    }
}

fn failed(error: &str) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("ok", false);
    d.set("error", &GString::from(error).to_variant());
    d
}

fn text_variant(s: &str) -> Variant {
    GString::from(s).to_variant()
}

const NO_PROFILE: &str = "no content profile is open (call open_profile first)";

impl CotoroidWorld {
    /// Loads the profile's creation tables on first use; the error text when
    /// they cannot be had.
    fn ensure_creation(&mut self) -> Result<(), String> {
        if self.creation_data.is_some() {
            return Ok(());
        }
        let Some(resources) = self.audio_resources.as_ref() else {
            return Err(NO_PROFILE.to_owned());
        };
        // The talk table, through the profile's accessor (it sees the
        // `k1-modded` overlay, ADR-0054 decision 8).
        let talk = self
            .menu_configuration(&self.opened_profile)
            .ok()
            .and_then(|c| {
                let bytes = c.active_profile().talk_table_bytes().ok()??;
                let hide = c.active_profile().game().traits().braces_hold_notes;
                Some(TalkTable::parse(bytes).ok()?.hiding_notes(hide))
            });
        match CreationData::load(&resources.manager, talk) {
            Ok(data) => {
                self.creation_data = Some(Box::new(data));
                Ok(())
            }
            Err(e) => Err(e.0),
        }
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// (Character creation) Everything the creator shows for `draft`: the
    /// creation classes, the portraits for the gender, the point buy, the
    /// recommended build, the skills, granted and candidate feats, the derived
    /// sheet and the readable issues. The keys are the adapter contract of
    /// the character-creation design; names and
    /// descriptions come from the profile's `dialog.tlk`. `ok` is false (and
    /// `error` says why) when no profile is open.
    #[func]
    fn creation_view(&mut self, draft: VarDictionary) -> VarDictionary {
        if let Err(e) = self.ensure_creation() {
            self.last_error.clone_from(&e);
            return failed(&e);
        }
        self.creation_data.as_ref().map_or_else(
            || failed(NO_PROFILE),
            |d| dict_of(&d.view(&draft_of(&draft))),
        )
    }

    /// (Character creation) The readable issues of `draft` as the creation
    /// check finds them; an empty array means the build is legal. Without an
    /// open profile the array holds one sentence saying so (a build nothing
    /// could check is not legal).
    #[func]
    fn creation_check(&mut self, draft: VarDictionary) -> Array<GString> {
        let issues = match self.ensure_creation() {
            Ok(()) => self.creation_data.as_ref().map_or_else(
                || vec![NO_PROFILE.to_owned()],
                |d| d.check(&draft_of(&draft).spec()),
            ),
            Err(e) => vec![e],
        };
        issues.iter().map(|s| GString::from(s.as_str())).collect()
    }

    /// (Character creation) The `pc_*` values for `module.gd`, as strings in
    /// the forms the `--pc-*` options take: `pc_class` (PackedStringArray, empty
    /// for the default class), `pc_gender`, `pc_portrait`, `pc_abilities`
    /// (`a,b,c,d,e,f`), `pc_skill` (`row:ranks` each), `pc_feat`, `pc_name`
    /// (`First[:Last]`) and `pc_creation` (true). Values the draft leaves out
    /// stay empty. Needs no profile.
    #[func]
    fn creation_args(&self, draft: VarDictionary) -> VarDictionary {
        let a = draft_of(&draft).args();
        let strings = |v: &[String]| -> PackedStringArray {
            v.iter().map(|s| GString::from(s.as_str())).collect()
        };
        let mut d = VarDictionary::new();
        d.set("pc_class", &strings(&a.pc_class).to_variant());
        d.set("pc_gender", &text_variant(&a.pc_gender));
        d.set("pc_portrait", &text_variant(&a.pc_portrait));
        d.set("pc_abilities", &text_variant(&a.pc_abilities));
        d.set("pc_skill", &strings(&a.pc_skill).to_variant());
        d.set("pc_feat", &strings(&a.pc_feat).to_variant());
        d.set("pc_name", &text_variant(&a.pc_name));
        d.set("pc_creation", a.pc_creation);
        d
    }

    /// (Character creation) The run-header JSON of the spec `draft` gives
    /// (`PlayerSpec::header`), the text build codes are made from. Needs no
    /// profile.
    #[func]
    fn creation_header(&self, draft: VarDictionary) -> GString {
        GString::from(draft_of(&draft).spec().header().as_str())
    }

    /// (Character creation) A random name for `gender` (0 male, 1 female) from
    /// the profile's name tables (`humanm` or `humanf`, and `humanl`), each part
    /// at most 8 letters, retrying with the next seed while `namefilter.2da`
    /// refuses it: `{first, last}`. Both empty when the tables are missing or no
    /// profile is open.
    #[func]
    fn random_name(&mut self, gender: i64, seed: i64) -> VarDictionary {
        let (first, last) = if self.ensure_creation().is_ok() {
            self.creation_data
                .as_ref()
                .map_or_else(Default::default, |d| {
                    d.random_name(i32::try_from(gender).unwrap_or(0), seed)
                })
        } else {
            Default::default()
        };
        let mut d = VarDictionary::new();
        d.set("first", &text_variant(&first));
        d.set("last", &text_variant(&last));
        d
    }

    /// The body of a creature template that may not be in the area (the party
    /// selection screen's companions), in the armour it wears: the keys of
    /// `player_body`, and `head_texture`, the dark-side face of the companion
    /// made from it ("" for the usual one; `dark_looks.rs`). `ok` is false
    /// without a profile or when the template or its appearance gives no
    /// model.
    #[func]
    fn template_body(&mut self, template: GString) -> VarDictionary {
        let wearing = self
            .audio_resources
            .as_ref()
            .and_then(|r| r.template_body(&template.to_string()))
            .or_else(|| {
                // Its file is in another module's archive: the core knows the
                // companion (ADR-0027 amendment 48).
                let s = self.stepper.as_ref()?;
                s.companion_body(s.template_npc(&template.to_string())?)
            });
        let appearance = wearing.as_ref().map(|(row, _)| *row);
        let alignment = {
            let template = template.to_string();
            self.stepper
                .as_ref()
                .and_then(|s| s.template_alignment(&template))
                .or_else(|| {
                    let r = self.audio_resources.as_ref()?;
                    r.template_face(&template)?.good_evil
                })
                .unwrap_or(cotoroid_core::creature::NEUTRAL_GOOD_EVIL)
        };
        let body = if self.ensure_creation().is_ok() {
            wearing
                .zip(self.creation_data.as_ref())
                .map(|((appearance, armour), d)| d.template_body(appearance, armour, alignment))
        } else {
            None
        }
        .unwrap_or_default();
        let mut d = VarDictionary::new();
        d.set("ok", body.ok);
        d.set("model", &text_variant(&body.model));
        d.set("texture", &text_variant(&body.texture));
        d.set("fallback_model", &text_variant(&body.fallback_model));
        d.set("head", &text_variant(&body.head));
        let head_texture = self.audio_resources.as_ref().and_then(|r| {
            let stage = cotoroid_core::alignment::dark_stage(alignment);
            r.dark_looks()
                .head_texture(appearance?, &body.head, stage)
                .map(str::to_owned)
        });
        d.set(
            "head_texture",
            &text_variant(head_texture.as_deref().unwrap_or_default()),
        );
        d
    }

    /// (Effects board, `smoke/effects_board.tscn`) Every `appearance.2da` row
    /// that gives a body, in row order: `{row, label, player, split, model,
    /// cached}` — `player` when the portraits offer it to the player, `split`
    /// for a body with a separate head, `cached` when the asset cache holds its
    /// model. Empty without a profile.
    #[func]
    fn appearance_rows(&mut self) -> VarArray {
        let mut out = VarArray::new();
        if self.ensure_creation().is_err() {
            return out;
        }
        let Some(data) = self.creation_data.as_ref() else {
            return out;
        };
        for e in data.appearance_list() {
            let cached = self
                .models
                .get(&e.body.model.to_ascii_lowercase())
                .is_some_and(|p| p.is_file());
            let mut d = VarDictionary::new();
            d.set("row", i64::from(e.row));
            d.set("label", &GString::from(e.label.as_str()));
            d.set("player", e.player);
            d.set("split", !e.body.head.is_empty());
            d.set("model", &text_variant(&e.body.model));
            d.set("cached", cached);
            out.push(&d.to_variant());
        }
        out
    }

    /// (Effects board) The body of an `appearance.2da` row with no armour:
    /// the keys of `template_body`.
    #[func]
    fn appearance_body(&mut self, row: i64) -> VarDictionary {
        let body = if self.ensure_creation().is_ok() {
            self.creation_data.as_ref().map(|d| {
                d.template_body(
                    i32::try_from(row).unwrap_or(-1),
                    None,
                    cotoroid_core::creature::NEUTRAL_GOOD_EVIL,
                )
            })
        } else {
            None
        }
        .unwrap_or_default();
        let mut d = VarDictionary::new();
        d.set("ok", body.ok);
        d.set("model", &text_variant(&body.model));
        d.set("texture", &text_variant(&body.texture));
        d.set("fallback_model", &text_variant(&body.fallback_model));
        d.set("head", &text_variant(&body.head));
        d
    }

    /// (Character creation) The preview body of an `appearance.2da` row, in
    /// the preview clothes: `{ok, model, texture, fallback_model, head,
    /// model_cached, head_cached}`. `ok` is false when the row is not a split
    /// body (or no profile is open). The cached flags say whether the asset
    /// cache holds the model (`model_path` is not empty); load the paths with
    /// `model_path`.
    #[func]
    fn player_body(&mut self, appearance: i64) -> VarDictionary {
        let body = if self.ensure_creation().is_ok() {
            self.creation_data
                .as_ref()
                .map(|d| d.body(i32::try_from(appearance).unwrap_or(-1)))
        } else {
            None
        }
        .unwrap_or_default();
        let cached = |resref: &str| {
            !resref.is_empty()
                && self
                    .models
                    .get(&resref.to_ascii_lowercase())
                    .is_some_and(|p| p.is_file())
        };
        let mut d = VarDictionary::new();
        d.set("ok", body.ok);
        d.set("model", &text_variant(&body.model));
        d.set("texture", &text_variant(&body.texture));
        d.set("fallback_model", &text_variant(&body.fallback_model));
        d.set("head", &text_variant(&body.head));
        d.set("model_cached", cached(&body.model));
        d.set("head_cached", cached(&body.head));
        d
    }
}
