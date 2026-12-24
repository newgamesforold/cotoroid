// SPDX-License-Identifier: GPL-3.0-or-later

//! The player character flags of `module load|run` and the sheet reports
//! (ADR-0019, `specs/creature.md`). Output is numbers and class labels or
//! rows; never text from the files.

use std::fmt::Write as _;

use clap::Args;
use cotoroid_core::{LoadedModule, PlayerSpec};
use cotoroid_protocol::EntityKind;

/// The player character as a run parameter (ADR-0019 decision 3). The flags
/// enter the run header, so the same flags give the same hash.
#[derive(Debug, Args, Clone, Default)]
pub struct PcFlags {
    /// A class of the player: a `classes.2da` row or label, optionally
    /// `:LEVEL` (default 1). Repeat for a multiclass character (at most 3).
    /// Without it the player is the `scout` class (found by label in
    /// `classes.2da`; the first player class when the table has no such
    /// row), level 1.
    #[arg(long = "pc-class", value_name = "ROW|LABEL[:LEVEL]")]
    pc_class: Vec<String>,
    /// The player's gender: `male` (0), `female` (1) or a number. Default:
    /// `female`.
    #[arg(long = "pc-gender", value_name = "male|female|N")]
    pc_gender: Option<String>,
    /// A row of `appearance.2da` for the player's model. Default: the first
    /// player portrait of the gender in `portraits.2da`, in the build for
    /// the first class (so `--pc-class soldier` gets a soldier body).
    #[arg(long = "pc-appearance", value_name = "ROW")]
    pc_appearance: Option<i32>,
    /// Base ability scores, six numbers in the order STR,DEX,CON,INT,WIS,CHA
    /// (default: the first class's defaults).
    #[arg(long = "pc-abilities", value_name = "S,D,C,I,W,CH")]
    pc_abilities: Option<String>,
    /// A Force power the player knows: a `spells.2da` row, repeatable
    /// (ADR-0028). Default: none.
    #[arg(long = "pc-power", value_name = "ROW")]
    pc_power: Vec<i32>,
    /// The player's Force points, current and maximum (ADR-0028; no
    /// formula gives them). Default: 0.
    #[arg(long = "pc-force-points", value_name = "N")]
    pc_force_points: Option<i32>,
    /// A skill the player starts with ranks in: `ROW:RANKS`, a row of
    /// `skills.2da` (ADR-0030), repeatable. Default: no ranks.
    #[arg(long = "pc-skill", value_name = "ROW:RANKS")]
    pc_skill: Vec<String>,
    /// The player's name, `First[:Last]` (ADR-0044): the name tokens of
    /// conversation text and `GetName` of the player answer it. Default: no
    /// name (the tokens stay as written).
    #[arg(long = "pc-name", value_name = "FIRST[:LAST]")]
    pc_name: Option<String>,
    /// A row of `portraits.2da` (ADR-0044): without `--pc-appearance` the
    /// player's body is that portrait's build for the first class.
    #[arg(long = "pc-portrait", value_name = "ROW")]
    pc_portrait: Option<String>,
    /// A feat the player picked: a `feat.2da` row, repeatable (ADR-0044).
    /// Default: the level-1 picks by the recommended policy.
    #[arg(long = "pc-feat", value_name = "ROW")]
    pc_feat: Vec<String>,
}

impl PcFlags {
    /// The spec the flags describe.
    ///
    /// # Errors
    ///
    /// Malformed class, gender or ability text.
    pub fn spec(&self) -> anyhow::Result<PlayerSpec> {
        let mut spec = PlayerSpec::from_args(
            &self.pc_class,
            self.pc_gender.as_deref(),
            self.pc_appearance,
            self.pc_abilities.as_deref(),
        )?
        .with_force(self.pc_power.clone(), self.pc_force_points.unwrap_or(0));
        for word in &self.pc_skill {
            let (row, ranks) = word
                .split_once(':')
                .and_then(|(r, n)| {
                    Some((r.trim().parse::<i32>().ok()?, n.trim().parse::<i32>().ok()?))
                })
                .ok_or_else(|| anyhow::anyhow!("bad --pc-skill `{word}`: expected ROW:RANKS"))?;
            spec.skills.push((row, ranks));
        }
        Ok(spec.with_creation_args(
            self.pc_name.as_deref(),
            self.pc_portrait.as_deref(),
            &self.pc_feat,
        )?)
    }
}

/// The run-header line for the player spec.
#[must_use]
pub fn render_header(spec: &PlayerSpec) -> String {
    format!("{}\n", spec.header_line())
}

/// The run-header notes of a load: lines that say the default player is not
/// a design decision because the profile's tables lack what it needs
/// (empty for a normal run; the Godot frontend prints the same lines).
#[must_use]
pub fn render_header_notes(loaded: &LoadedModule) -> String {
    loaded
        .report
        .sheets
        .header_notes()
        .into_iter()
        .map(|line| format!("{line}\n"))
        .collect()
}

/// The sheet lines of a load: the player's sheet as numbers and the counts
/// of the creature sheets.
#[must_use]
pub fn render_sheets(loaded: &LoadedModule) -> String {
    let mut out = String::new();
    let r = &loaded.report.sheets;
    if let Some(p) = loaded.world.player().and_then(|p| loaded.world.sheet(p)) {
        let classes: Vec<String> = p
            .classes
            .iter()
            .map(|c| format!("{}:{}", c.class, c.level))
            .collect();
        let a = p.abilities.to_array();
        let max = loaded
            .world
            .player()
            .and_then(|id| loaded.world.max_vitality(id))
            .unwrap_or((p.max_hit_points, p.max_force_points));
        let _ = writeln!(
            out,
            "player sheet: classes [{}]; abilities str {} dex {} con {} int {} wis {} cha {}; hp {}/{}; fp {}/{}; gender {} race {} subrace {} faction {} appearance {}",
            classes.join(" "),
            a[0],
            a[1],
            a[2],
            a[3],
            a[4],
            a[5],
            p.hit_points,
            max.0,
            p.force_points,
            max.1,
            p.gender,
            p.race,
            p.subrace,
            p.faction,
            p.appearance
        );
    }
    if let Some(p) = loaded
        .world
        .module_view()
        .and_then(|v| v.entities.iter().find(|e| e.kind == EntityKind::Player))
    {
        let _ = writeln!(
            out,
            "player model: body {}; head {}",
            if p.model.is_some() {
                "resolved"
            } else {
                "none"
            },
            if p.head.is_some() { "resolved" } else { "none" },
        );
    }
    let missing: Vec<String> = r.missing.iter().map(|(k, n)| format!("{k}={n}")).collect();
    let _ = writeln!(
        out,
        "creature sheets: {} (with template {}, without {}); no classes {}, class entries unreadable {} / dropped {}; default abilities {}, no hit points {}; class table {}",
        r.sheets,
        r.with_template,
        r.without_template,
        r.no_classes,
        r.class_entries_unreadable,
        r.class_entries_dropped,
        r.sheets_with_default_abilities,
        r.sheets_without_hit_points,
        if r.class_table_unavailable {
            "unavailable"
        } else {
            "read"
        }
    );
    let _ = writeln!(
        out,
        "missing template fields: {}",
        if missing.is_empty() {
            "none".to_owned()
        } else {
            missing.join(" ")
        }
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Debug, Parser)]
    struct W {
        #[command(flatten)]
        pc: PcFlags,
    }

    fn spec(args: &[&str]) -> anyhow::Result<PlayerSpec> {
        let mut argv = vec!["t"];
        argv.extend_from_slice(args);
        W::try_parse_from(argv)?.pc.spec()
    }

    #[test]
    fn no_flags_is_the_default_spec() {
        assert_eq!(spec(&[]).unwrap(), PlayerSpec::default());
    }

    #[test]
    fn flags_describe_the_spec() {
        let s = spec(&[
            "--pc-class",
            "scout:3",
            "--pc-class",
            "5",
            "--pc-gender",
            "Female",
            "--pc-appearance",
            "12",
            "--pc-abilities",
            "10,11,12,13,14,15",
        ])
        .unwrap();
        assert_eq!(s.classes.len(), 2);
        assert_eq!(s.classes[0].to_string(), "scout:3");
        assert_eq!(s.classes[1].to_string(), "5:1");
        assert_eq!((s.gender, s.appearance), (Some(1), Some(12)));
        assert_eq!(s.abilities.unwrap().to_array(), [10, 11, 12, 13, 14, 15]);
        assert_eq!(spec(&["--pc-gender", "4"]).unwrap().gender, Some(4));
    }

    #[test]
    fn force_flags_enter_the_spec_and_the_header() {
        let s = spec(&[
            "--pc-power",
            "5",
            "--pc-power",
            "2",
            "--pc-force-points",
            "30",
        ])
        .unwrap();
        let force = s.force.clone().unwrap();
        assert_eq!((force.powers, force.points), (vec![5, 2], 30));
        assert!(render_header(&s).contains("\"force\""));
        // Without them the header is the one of the spec before ADR-0028.
        assert!(!render_header(&spec(&[]).unwrap()).contains("force"));
        assert!(spec(&["--pc-force-points", "0"]).unwrap().force.is_none());
    }

    #[test]
    fn creation_flags_enter_the_spec_and_only_then_the_header() {
        let s = spec(&[
            "--pc-name=Ana:Vel",
            "--pc-portrait=3",
            "--pc-feat",
            "7",
            "--pc-feat",
            "9",
        ])
        .unwrap();
        let name = s.name.clone().unwrap();
        assert_eq!((name.first.as_str(), name.last.as_str()), ("Ana", "Vel"));
        assert_eq!((s.portrait, s.feats.clone()), (Some(3), vec![7, 9]));
        let header = render_header(&s);
        assert!(header.contains("\"name\"") && header.contains("\"portrait\":3"));
        assert_eq!(spec(&["--pc-name=Solo"]).unwrap().name.unwrap().last, "");
        // Without them the header is the one before ADR-0044.
        let plain = render_header(&spec(&[]).unwrap());
        assert!(!plain.contains("name") && !plain.contains("portrait"));
        assert!(!plain.contains("feats") && !plain.contains("creation"));
        assert!(spec(&["--pc-portrait=x"]).is_err());
        assert!(spec(&["--pc-feat=x"]).is_err());
    }

    #[test]
    fn bad_flags_are_errors() {
        assert!(spec(&["--pc-class", "a:0"]).is_err());
        assert!(spec(&["--pc-gender", "x"]).is_err());
        assert!(spec(&["--pc-abilities", "1,2,3"]).is_err());
    }

    #[test]
    fn the_header_changes_with_the_flags() {
        let a = render_header(&spec(&[]).unwrap());
        let b = render_header(&spec(&["--pc-class", "1"]).unwrap());
        assert_ne!(a, b);
        assert_eq!(a, render_header(&PlayerSpec::default()));
    }

    #[test]
    fn the_header_notes_and_the_player_model_line_report_what_the_tables_lack() {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        // The synthetic content has no portraits.2da: the default player has no
        // appearance, and the header says so.
        let notes = render_header_notes(&loaded);
        assert!(notes.starts_with("run header: note: "), "{notes}");
        assert!(notes.contains("portraits.2da"), "{notes}");
        let sheets = render_sheets(&loaded);
        assert!(
            sheets.contains("player model: body none; head none"),
            "{sheets}"
        );
    }
}
