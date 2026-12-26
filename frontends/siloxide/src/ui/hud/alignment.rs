// SPDX-License-Identifier: GPL-3.0-or-later
//! What is said when the player moves towards a side of the Force (`alignment_text.gd`).

const MASTERIES: [(&str, &str); 6] = [
    ("light_guardian", "Light side mastery: +3 Strength"),
    ("light_consular", "Light side mastery: +3 Charisma"),
    ("light_sentinel", "Light side mastery: +3 Constitution"),
    ("dark_guardian", "Dark side mastery: +1d8 weapon damage"),
    ("dark_consular", "Dark side mastery: +50 Force points"),
    ("dark_sentinel", "Dark side mastery: immune to poison"),
];

/// What a mastery gives, by the core's word for it.
#[must_use]
pub fn mastery(word: &str) -> Option<&'static str> {
    let known = MASTERIES.iter().find(|(name, _)| *name == word);
    known.map(|(_, text)| *text)
}

/// The words for a notice of the core, if it is about that.
#[must_use]
pub fn text(kind: &str, reason: &str) -> Option<String> {
    let side = if reason.starts_with("light") {
        "Light"
    } else {
        "Dark"
    };
    match kind {
        "alignment_changed" => Some(format!(
            "You moved closer to the {} side of the Force",
            side.to_lowercase()
        )),
        "mastery_gained" => {
            let usual = || format!("{side} side mastery");
            Some(mastery(reason).map_or_else(usual, str::to_owned))
        }
        "mastery_lost" => Some(format!("{side} side mastery lost")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::text;

    #[test]
    fn a_change_is_told_by_its_side() {
        let told = text("alignment_changed", "dark");
        assert_eq!(
            told.as_deref(),
            Some("You moved closer to the dark side of the Force")
        );
        let told = text("mastery_gained", "light_guardian");
        assert_eq!(told.as_deref(), Some("Light side mastery: +3 Strength"));
        assert_eq!(text("enemy_sighted", ""), None);
    }
}
