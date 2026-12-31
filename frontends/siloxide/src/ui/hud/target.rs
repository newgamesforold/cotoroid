// SPDX-License-Identifier: GPL-3.0-or-later
//! Whom the player looks at, at the top: their health, and how an attack on them would go.

use cotoroid_frontend::stepper::{PreviewRow, TermRow};
use siloxide::prelude::*;

use super::fight::{Fight, Odds, Target};
use crate::ui::kit;
use crate::ui::kit::Ink;
use crate::ui::theme::{COLORS, SIZE};

const WIDE: f32 = 17.0 * SIZE;

/// Whether the mouse is on the panel, which shows more then. On the panel's node.
#[derive(Debug, Default)]
struct Opened(bool);

pub fn panel_of() -> Element<Follow> {
    follow_node(watch, |_, _, shown| {
        let Some((target, odds, shows_terms)) = shown else {
            return Child::from(plain().untouchable());
        };
        build(target, odds, *shows_terms).into()
    })
    .then(|tree, node| _ = tree.insert(node, Opened::default()))
    .on::<MouseEntered>(|tree, node, _| set_opened(tree, node, true))
    .on::<MouseExited>(|tree, node, _| set_opened(tree, node, false))
}

fn set_opened(tree: &mut Tree, node: NodeId, is_opened: bool) {
    if let Some(opened) = tree.get_mut::<Opened>(node) {
        opened.0 = is_opened;
    }
}

fn watch(tree: &Tree, node: NodeId) -> Option<(Target, Odds, bool)> {
    let fight = tree.resource::<Fight>()?;
    let target = fight.target.clone()?;
    let is_opened = tree.get::<Opened>(node).is_some_and(|opened| opened.0);
    let odds = if target.is_enemy {
        fight.odds.clone()
    } else {
        Odds::default()
    };
    Some((target, odds, is_opened || fight.shows_terms))
}

fn build(target: &Target, odds: &Odds, shows_terms: bool) -> Element<Panel> {
    let color = if target.is_enemy {
        COLORS.worse
    } else {
        COLORS.vitality
    };
    let mut head = row().child(
        label(&target.name)
            .name("target")
            .style("Strong")
            .ellipsis()
            .expand_x(),
    );
    if let Some([now, most]) = target.health {
        head = head.child(
            label(&format!("{now}/{most}"))
                .style("HudNumber")
                .tint(if target.is_enemy { color } else { Color::WHITE }),
        );
    }
    let mut words = column().gap(3.0).min_width(WIDE).child(head);
    if let Some([now, most]) = target.health {
        words = words.child(kit::meter(kit::share(now, most), color, SIZE * 0.35));
    }
    if let Some(preview) = &odds.preview {
        words = words.child(label(&odds_text(preview)).name("odds").style("HudOdds"));
    } else if !odds.refusal.is_empty() {
        let text = format!("Cannot attack: {}", odds.refusal);
        words = words.child(label(&text).name("odds").style("HudOdds").ink(COLORS.worse));
    }
    if !odds.hint.is_empty() {
        let color = if odds.is_wasted {
            COLORS.worse
        } else {
            COLORS.highlight
        };
        words = words.child(
            label(&odds.hint)
                .name("hint")
                .style("HudName")
                .wrap(Wrap::WordSmart)
                .ink(color),
        );
    }
    if shows_terms && let Some(preview) = &odds.preview {
        for (text, matters) in terms(preview) {
            let color = if matters { COLORS.text } else { COLORS.text_2 };
            words = words.child(label(&text).style("HudReason").ink(color));
        }
    }
    panel()
        .style("Hud")
        .mouse(MouseFilter::Stop)
        .max_width(WIDE + SIZE)
        .child(words)
}

/// The chance to hit, the damage and what else there is to it, in a line.
#[must_use]
pub fn odds_text(preview: &PreviewRow) -> String {
    let view = &preview.view;
    let mut text = format!(
        "{}% to hit   {}–{} damage",
        view.hit_percent, view.damage.min, view.damage.max
    );
    if view.attacks > 1 {
        text += &format!("   ×{} attacks", view.attacks);
    }
    if view.critical_percent > 0 {
        text += &format!("   crit {}%", view.critical_percent);
    }
    text
}

/// What the chance is made of, and which lines are headings.
fn terms(preview: &PreviewRow) -> Vec<(String, bool)> {
    const PARTS: [(&str, &str); 4] = [
        ("attack", "Your attack"),
        ("defence", "Their defence"),
        ("deflection", "Their deflection roll"),
        ("miss", "Miss chance"),
    ];
    let mut lines = Vec::new();
    if preview.view.assured {
        lines.push(("Every hit lands".to_owned(), true));
    }
    if preview.view.deflected {
        lines.push(("The attack is deflected".to_owned(), true));
    }
    for (kind, title) in PARTS {
        let own: Vec<&TermRow> = preview
            .terms
            .iter()
            .filter(|one| one.kind == kind)
            .collect();
        if own.is_empty() {
            continue;
        }
        let sum: i32 = own.iter().map(|term| term.value).sum();
        let unit = if kind == "miss" { "%" } else { "" };
        lines.push((format!("{title}  {sum:+}{unit}"), true));
        let own = own.iter().filter(|term| term.value != 0);
        lines.extend(own.map(|term| (format!("  {:+}{unit}  {}", term.value, term.source), false)));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{AttackPreviewView, DamageRange, EntityId};

    #[test]
    fn the_odds_are_told_in_one_line() {
        let damage = DamageRange { min: 6, max: 14 };
        let view = AttackPreviewView {
            actor: EntityId::new(1, 0),
            target: EntityId::new(2, 0),
            mode: None,
            ranged: false,
            hit_percent: 78,
            attack_bonus: 5,
            defence: 10,
            needed_roll: 5,
            miss_percent: 0,
            assured: false,
            deflected: false,
            damage,
            threat_from: 20,
            critical_multiplier: 2,
            critical_damage: damage,
            critical_percent: 0,
            attacks: 1,
            terms: Vec::new(),
        };
        let term = |kind, source: &str, value| TermRow {
            kind,
            source: source.to_owned(),
            value,
        };
        let mut preview = PreviewRow {
            view,
            terms: vec![
                term("attack", "Base attack", 3),
                term("attack", "Strength", 2),
                term("attack", "Nothing", 0),
                term("defence", "Base", 10),
            ],
        };
        assert_eq!(odds_text(&preview), "78% to hit   6–14 damage");
        preview.view.attacks = 2;
        preview.view.critical_percent = 10;
        assert_eq!(
            odds_text(&preview),
            "78% to hit   6–14 damage   ×2 attacks   crit 10%"
        );
        let lines: Vec<_> = terms(&preview).into_iter().map(|(line, _)| line).collect();
        assert_eq!(
            lines,
            [
                "Your attack  +5",
                "  +3  Base attack",
                "  +2  Strength",
                "Their defence  +10",
                "  +10  Base"
            ]
        );
    }
}
