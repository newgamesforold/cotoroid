// SPDX-License-Identifier: GPL-3.0-or-later
//! Which preset of the graphics suits a card. It is only known by its name and its kind, so this is no more than a good
//! guess; the rules are those of `frontends/godot/scripts/gpu_preset.gd`.

use siloxide::gpu::AdapterKind;

/// The titles of the presets, from the least to the most.
pub const PRESETS: [&str; 4] = ["Low", "Medium", "High", "Ultra"];

/// The preset for a card, and why.
#[must_use]
pub fn suggest(name: &str, kind: AdapterKind) -> (&'static str, &'static str) {
    match kind {
        AdapterKind::Software => (
            "Low",
            "No real graphics card was found (software or virtual rendering), so Low is the safe choice.",
        ),
        AdapterKind::Integrated => (
            "Low",
            "Your graphics are built into the processor, so Low keeps the game smooth.",
        ),
        AdapterKind::Discrete => {
            let parts = parts(name);
            let is_laptop = parts.iter().any(|part| part == "laptop");
            if let Some(why) = why_older(&parts) {
                ("Medium", why)
            } else if !is_laptop && is_top(&parts) {
                (
                    "Ultra",
                    "This is a top graphics card, so Ultra is within reach.",
                )
            } else {
                (
                    "High",
                    "Your graphics card is a good match for the High preset.",
                )
            }
        }
        AdapterKind::Other => (
            "Medium",
            "Your graphics card could not be identified, so Medium is a cautious choice.",
        ),
    }
}

/// The words and the numbers of a name, also where nothing is between them.
fn parts(name: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut before = ' ';
    for letter in name.to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            match parts.last_mut() {
                Some(part)
                    if before.is_ascii_alphanumeric()
                        && before.is_ascii_digit() == letter.is_ascii_digit() =>
                {
                    part.push(letter);
                }
                _ => parts.push(letter.to_string()),
            }
        }
        before = letter;
    }
    parts
}

/// The numbers that come after a word.
fn after<'a>(parts: &'a [String], word: &'a str) -> impl Iterator<Item = u32> + 'a {
    parts
        .windows(2)
        .filter(move |pair| pair[0] == word)
        .filter_map(|pair| pair[1].parse().ok())
}

fn why_older(parts: &[String]) -> Option<&'static str> {
    let has = |word: &str| parts.iter().any(|part| part == word);
    if after(parts, "gt")
        .chain(after(parts, "mx"))
        .any(|number| (100..1000).contains(&number))
    {
        return Some(
            "This is an entry-level or older graphics card, so Medium keeps the game smooth.",
        );
    }
    let gtx = after(parts, "gtx")
        .any(|number| matches!(number, 650..=799 | 900..=999 | 1000..=1099 | 1600..=1699));
    let rx = after(parts, "rx").any(|number| matches!(number, 400..=599 | 5500 | 5600));
    // Such as "R9 390".
    let r = parts.windows(3).any(|three| {
        three[0] == "r"
            && ["5", "7", "9"].contains(&three[1].as_str())
            && three[2]
                .parse()
                .is_ok_and(|number: u32| (200..400).contains(&number))
    });
    let is_old = gtx || rx || r || has("vega") || (has("radeon") && has("hd"));
    is_old.then_some("This is an older graphics card, so Medium keeps the game smooth.")
}

fn is_top(parts: &[String]) -> bool {
    let rtx = after(parts, "rtx").any(|number| matches!(number, 4080 | 4090 | 5080 | 5090));
    let rx = parts.windows(3).any(|three| {
        three[0] == "rx" && (three[1] == "7900" || (three[1] == "9070" && three[2] == "xt"))
    });
    rtx || rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_gets_the_preset_that_suits_it() {
        let preset = |name: &str| suggest(name, AdapterKind::Discrete).0;
        assert_eq!(preset("NVIDIA GeForce GTX 1060 6GB"), "Medium");
        assert_eq!(preset("NVIDIA GeForce GTX1660Ti"), "Medium");
        assert_eq!(preset("NVIDIA GeForce MX450"), "Medium");
        assert_eq!(preset("AMD Radeon RX 580 Series"), "Medium");
        assert_eq!(preset("AMD Radeon R9 390"), "Medium");
        assert_eq!(preset("AMD Radeon RX 5700 XT"), "High");
        assert_eq!(preset("NVIDIA GeForce RTX 3060"), "High");
        assert_eq!(preset("NVIDIA GeForce RTX 4090"), "Ultra");
        assert_eq!(preset("NVIDIA GeForce RTX 4090 Laptop GPU"), "High");
        assert_eq!(preset("AMD Radeon RX 7900 XTX (RADV NAVI31)"), "Ultra");
        assert_eq!(suggest("Intel Iris Xe", AdapterKind::Integrated).0, "Low");
        assert_eq!(suggest("llvmpipe", AdapterKind::Software).0, "Low");
    }
}
