// SPDX-License-Identifier: GPL-3.0-or-later

//! From a subtitle to the sounds of its words.
//!
//! A word is looked up in Cotoroid's own list of names, then in CMUdict, then taken apart into a known word
//! and an ending, then into two known words, and last spelled out by rule.

use std::collections::BTreeMap;
use std::io::Read;

/// The sounds: silence, then those of CMUdict. A sound is its place here, which is also its place in the model.
pub(crate) const SOUNDS: [&str; 40] = [
    "sil", "AA", "AE", "AH", "AO", "AW", "AY", "B", "CH", "D", "DH", "EH", "ER", "EY", "F", "G",
    "HH", "IH", "IY", "JH", "K", "L", "M", "N", "NG", "OW", "OY", "P", "R", "S", "SH", "T", "TH",
    "UH", "UW", "V", "W", "Y", "Z", "ZH",
];

const NAMES: &str = include_str!("../../data/names.txt");
/// CMUdict of Carnegie Mellon University; its licence is beside it.
const CMUDICT: &[u8] = include_bytes!("../../data/cmudict.dict.gz");

/// Longer spellings before shorter ones.
const SPELLINGS: [(&str, &str); 73] = [
    ("eigh", "EY"),
    ("tion", "SH AH N"),
    ("sion", "ZH AH N"),
    ("augh", "AO"),
    ("ough", "AO"),
    ("tch", "CH"),
    ("sch", "S K"),
    ("igh", "AY"),
    ("ch", "CH"),
    ("sh", "SH"),
    ("th", "TH"),
    ("ph", "F"),
    ("wh", "W"),
    ("ck", "K"),
    ("ng", "NG"),
    ("qu", "K W"),
    ("kh", "K"),
    ("gh", "G"),
    ("zh", "ZH"),
    ("dh", "D"),
    ("cz", "CH"),
    ("aa", "AA"),
    ("ae", "EY"),
    ("ai", "EY"),
    ("ay", "EY"),
    ("au", "AO"),
    ("aw", "AO"),
    ("ee", "IY"),
    ("ea", "IY"),
    ("ei", "EY"),
    ("ey", "EY"),
    ("ie", "IY"),
    ("ii", "IY"),
    ("oa", "OW"),
    ("oo", "UW"),
    ("ou", "UW"),
    ("ow", "OW"),
    ("oi", "OY"),
    ("oy", "OY"),
    ("ue", "UW"),
    ("ui", "UW"),
    ("uu", "UW"),
    ("ia", "IY AH"),
    ("io", "IY OW"),
    ("ar", "AA R"),
    ("er", "ER"),
    ("ir", "IH R"),
    ("or", "AO R"),
    ("ur", "ER"),
    ("yr", "IH R"),
    ("a", "AE"),
    ("e", "EH"),
    ("i", "IH"),
    ("o", "OW"),
    ("u", "AH"),
    ("y", "IY"),
    ("b", "B"),
    ("c", "K"),
    ("d", "D"),
    ("f", "F"),
    ("g", "G"),
    ("h", "HH"),
    ("j", "JH"),
    ("k", "K"),
    ("l", "L"),
    ("m", "M"),
    ("n", "N"),
    ("p", "P"),
    ("q", "K"),
    ("r", "R"),
    ("s", "S"),
    ("t", "T"),
    ("v", "V"),
];
/// The letters that `SPELLINGS` has no room for.
const LAST_SPELLINGS: [(&str, &str); 3] = [("w", "W"), ("x", "K S"), ("z", "Z")];

/// Words that are seldom stressed in a sentence.
const SMALL_WORDS: &str = " a an the of and or but to for from in on at by with as if than that is are was were be \
    been am i'm it's it he she we you they him her them his my your our their its me us do does did has have had can \
    could will would should shall must some there so ";

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// A sound of a word, and whether it is said weakly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Said {
    pub(crate) sound: u8,
    pub(crate) is_weak: bool,
}

/// One way to say a word.
pub(crate) type Way = Vec<Said>;

/// A word of a line, and whether it is written like a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Word {
    pub(crate) text: String,
    pub(crate) is_name: bool,
}

/// The number of a sound.
///
/// # Panics
/// If there is no such sound.
pub(crate) fn sound(name: &str) -> u8 {
    let place = SOUNDS.iter().position(|own| *own == name);
    place
        .and_then(|place| u8::try_from(place).ok())
        .expect("a sound of the table")
}

fn is(said: Said, names: &[&str]) -> bool {
    names.contains(&SOUNDS[usize::from(said.sound)])
}

/// Sounds that no list says the stress of: only an "uh" is weak.
fn unstressed(names: &str) -> Way {
    names
        .split(' ')
        .map(|name| Said {
            sound: sound(name),
            is_weak: name == "AH",
        })
        .collect()
}

fn with(way: &Way, names: &str) -> Way {
    let ending = names.split(' ').map(|name| Said {
        sound: sound(name),
        is_weak: true,
    });
    way.iter().copied().chain(ending).collect()
}

fn plural(way: &Way) -> Way {
    match way.last() {
        Some(last) if is(*last, &["S", "Z", "SH", "ZH", "CH", "JH"]) => with(way, "IH Z"),
        Some(last) if is(*last, &["P", "T", "K", "F", "TH"]) => with(way, "S"),
        _ => with(way, "Z"),
    }
}

fn past(way: &Way) -> Way {
    match way.last() {
        Some(last) if is(*last, &["T", "D"]) => with(way, "IH D"),
        Some(last) if is(*last, &["P", "K", "F", "S", "SH", "CH", "TH"]) => with(way, "T"),
        _ => with(way, "D"),
    }
}

type Ending = (&'static str, fn(&Way) -> Way);

const ENDINGS: [Ending; 17] = [
    ("'ll", |way| with(way, "AH L")),
    ("'ve", |way| with(way, "AH V")),
    ("'re", |way| with(way, "ER")),
    ("'d", |way| with(way, "D")),
    ("'s", plural),
    ("s'", plural),
    ("es", plural),
    ("s", plural),
    ("ing", |way| with(way, "IH NG")),
    ("in", |way| with(way, "IH N")),
    ("ed", past),
    ("er", |way| with(way, "ER")),
    ("ly", |way| with(way, "L IY")),
    ("ness", |way| with(way, "N AH S")),
    ("less", |way| with(way, "L AH S")),
    ("like", |way| with(way, "L AY K")),
    ("able", |way| with(way, "AH B AH L")),
];

/// The pronunciations of an entry such as `AH0 M`. `None` if it has a sound that is not in the table.
fn read_way(entry: &str) -> Option<Way> {
    let has_stress = entry.bytes().any(|letter| letter.is_ascii_digit());
    entry
        .split_ascii_whitespace()
        .map(|own| {
            let name = own.trim_end_matches(|letter: char| letter.is_ascii_digit());
            let sound = u8::try_from(SOUNDS.iter().position(|known| *known == name)?).ok()?;
            let is_weak = if has_stress {
                own.ends_with('0')
            } else {
                name == "AH"
            };
            Some(Said { sound, is_weak })
        })
        .collect()
}

/// A guess from the letters alone.
fn spell(word: &str) -> Way {
    let mut letters = String::new();
    for letter in word.chars().filter(char::is_ascii_lowercase) {
        // No letter is written more than twice in a row.
        if !(letters.ends_with(letter) && letters[..letters.len() - 1].ends_with(letter)) {
            letters.push(letter);
        }
    }
    let mut way = Way::new();
    let mut at = 0;
    while at < letters.len() {
        let rest = &letters[at..];
        let (letter, next) = (rest.as_bytes()[0], rest.as_bytes().get(1).copied());
        let before = at.checked_sub(1).map(|before| letters.as_bytes()[before]);
        let is_vowel = |letter: u8| b"aeiou".contains(&letter);
        let mut taken = 1;
        match letter {
            b'a' if next.is_none() && at > 0 => way.extend(unstressed("AH")),
            // A silent e.
            b'e' if next.is_none() && at > 2 && !before.is_some_and(is_vowel) => {}
            b'y' if at == 0 => way.extend(unstressed("Y")),
            b'x' if at == 0 => way.extend(unstressed("Z")),
            b'c' if next.is_some_and(|next| b"eiy".contains(&next)) => way.extend(unstressed("S")),
            // A doubled consonant is said once.
            _ if next == Some(letter) && !is_vowel(letter) => {}
            _ => {
                let all = SPELLINGS.iter().chain(&LAST_SPELLINGS);
                if let Some((spelling, said)) = all
                    .into_iter()
                    .find(|(spelling, _)| rest.starts_with(spelling))
                {
                    way.extend(unstressed(said));
                    taken = spelling.len();
                }
            }
        }
        at += taken;
    }
    if way.is_empty() {
        unstressed("AH")
    } else {
        way
    }
}

/// The words of a number.
fn number(digits: &str) -> Vec<&'static str> {
    fn say(value: usize, words: &mut Vec<&'static str>) {
        match value {
            0..20 => words.push(ONES[value]),
            20..100 => {
                words.push(TENS[value / 10 - 2]);
                if value % 10 > 0 {
                    words.push(ONES[value % 10]);
                }
            }
            _ => {
                let (unit, name) = if value < 1000 {
                    (100, "hundred")
                } else {
                    (1000, "thousand")
                };
                say(value / unit, words);
                words.push(name);
                if !value.is_multiple_of(unit) {
                    say(value % unit, words);
                }
            }
        }
    }
    let mut words = Vec::new();
    match digits.parse::<usize>() {
        Ok(value) if value < 1_000_000 => say(value, &mut words),
        _ => words.extend(
            digits
                .bytes()
                .map(|digit| ONES[usize::from(digit.saturating_sub(b'0')).min(9)]),
        ),
    }
    words
}

/// Without what stands in brackets of any kind, which nobody says.
fn spoken(subtitle: &str) -> String {
    let mut text = String::with_capacity(subtitle.len());
    let mut rest = subtitle;
    while let Some(open) = rest.find(['<', '[', '{']) {
        let close = match rest.as_bytes()[open] {
            b'<' => '>',
            b'[' => ']',
            _ => '}',
        };
        text.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find(close) {
            Some(end) => {
                text.push(' ');
                rest = &after[end + 1..];
            }
            None => {
                text.push(' ');
                rest = after;
            }
        }
    }
    text.push_str(rest);
    text.replace(['\u{2018}', '\u{2019}', '\u{91}', '\u{92}'], "'")
}

/// Pronunciations.
#[derive(Debug)]
pub(crate) struct Lexicon {
    names: BTreeMap<String, Vec<Way>>,
    /// The dictionary, and the entries of each of its words.
    text: String,
    words: BTreeMap<Box<str>, Vec<(u32, u32)>>,
}

impl Lexicon {
    /// The lists that come with Cotoroid.
    pub(crate) fn own() -> std::io::Result<Self> {
        let mut text = String::new();
        flate2::read::GzDecoder::new(CMUDICT).read_to_string(&mut text)?;
        Ok(Self::new(NAMES, text))
    }

    /// `names` and `text` have a word and its sounds in each line, and perhaps a comment after `#`. A word with several
    /// pronunciations is there several times, as `word(2)`.
    pub(crate) fn new(names: &str, text: String) -> Self {
        let mut own: BTreeMap<String, Vec<Way>> = BTreeMap::new();
        for (word, entry) in names.lines().filter_map(entry) {
            if let Some(way) = read_way(entry) {
                own.entry(word.to_owned()).or_default().push(way);
            }
        }
        let mut words: BTreeMap<Box<str>, Vec<(u32, u32)>> = BTreeMap::new();
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            if let Some((word, _)) = entry(line)
                && let (Ok(from), Ok(to)) =
                    (u32::try_from(start), u32::try_from(start + line.len()))
            {
                words.entry(word.into()).or_default().push((from, to));
            }
            start += line.len();
        }
        Self {
            names: own,
            text,
            words,
        }
    }

    fn known(&self, word: &str) -> Option<Vec<Way>> {
        if let Some(ways) = self.names.get(word) {
            return Some(ways.clone());
        }
        let mut ways: Vec<Way> = Vec::new();
        for (from, to) in self.words.get(word)? {
            let line = &self.text[*from as usize..*to as usize];
            let Some(way) = entry(line).and_then(|(_, sounds)| read_way(sounds)) else {
                continue;
            };
            // Two that differ only in stress are one.
            let is_new = !ways.iter().any(|own| {
                own.iter()
                    .map(|said| said.sound)
                    .eq(way.iter().map(|said| said.sound))
            });
            if is_new {
                ways.push(way);
            }
        }
        (!ways.is_empty()).then_some(ways)
    }

    /// The ways to say a word; there is at least one. A name is never taken for two words: that finds words in names
    /// that hold none.
    pub(crate) fn ways(&self, word: &Word) -> Vec<Way> {
        let lower = word.text.to_lowercase();
        let mut ways = self.look_up(&lower, word.is_name);
        ways.retain(|way| !way.is_empty());
        if ways.is_empty() {
            ways.push(spell(&lower));
        }
        if SMALL_WORDS.contains(&format!(" {lower} ")) {
            for said in ways.iter_mut().flatten() {
                said.is_weak = true;
            }
        }
        ways
    }

    fn look_up(&self, word: &str, is_name: bool) -> Vec<Way> {
        if let Some(ways) = self.known(word) {
            return ways;
        }
        let bare = word.trim_matches('\'');
        if let Some(ways) = self.known(bare) {
            return ways;
        }
        for (ending, add) in ENDINGS {
            let Some(stem) = bare.strip_suffix(ending) else {
                continue;
            };
            let mut roots = vec![stem.to_owned(), format!("{stem}e")];
            let last: Vec<char> = stem.chars().rev().take(2).collect();
            if stem.chars().count() > 3 && last[0] == last[1] {
                roots.push(stem[..stem.len() - last[0].len_utf8()].to_owned());
            }
            for root in roots.iter().filter(|root| root.chars().count() > 1) {
                if let Some(ways) = self.known(root) {
                    return ways.iter().map(add).collect();
                }
            }
        }
        if !is_name && bare.is_ascii() {
            for cut in 3..bare.len().saturating_sub(2) {
                if let (Some(first), Some(second)) =
                    (self.known(&bare[..cut]), self.known(&bare[cut..]))
                {
                    return vec![[first[0].as_slice(), second[0].as_slice()].concat()];
                }
            }
        }
        if bare.chars().count() < 4 && !bare.contains(['a', 'e', 'i', 'o', 'u', 'y']) {
            let letters: Option<Vec<Way>> = bare
                .chars()
                .map(|letter| Some(self.known(&format!("{letter}."))?.swap_remove(0)))
                .collect();
            if let Some(letters) = letters {
                return vec![letters.concat()];
            }
        }
        vec![spell(bare)]
    }

    /// The spoken words of a subtitle. Tokens and stage directions in brackets are not spoken; the initials of a
    /// droid's name are said letter by letter and its number as a number.
    pub(crate) fn words(&self, subtitle: &str) -> Vec<Word> {
        let text: Vec<char> = spoken(subtitle).chars().collect();
        let plain = |text: &str| Word {
            text: text.to_owned(),
            is_name: false,
        };
        let mut found = Vec::new();
        let mut at = 0;
        while at < text.len() {
            let start = at;
            if text[at].is_ascii_digit() {
                let mut digits = String::new();
                while at < text.len() {
                    let is_group = text[at] == ','
                        && text.len() > at + 3
                        && text[at + 1..at + 4].iter().all(char::is_ascii_digit);
                    if text[at].is_ascii_digit() {
                        digits.push(text[at]);
                    } else if !is_group {
                        break;
                    }
                    at += 1;
                }
                found.extend(number(&digits).into_iter().map(plain));
            } else if text[at].is_alphabetic() {
                while at < text.len() {
                    let joins = text[at] == '\''
                        && text.get(at + 1).is_some_and(|next| next.is_alphabetic());
                    if !text[at].is_alphabetic() && !joins {
                        break;
                    }
                    at += 1;
                }
                let end = at;
                if text.get(at) == Some(&'\'') {
                    at += 1;
                }
                let word: String = text[start..at].iter().collect();
                let dash = usize::from(text.get(end) == Some(&'-'));
                let is_beside_a_number = text.get(end + dash).is_some_and(char::is_ascii_digit)
                    || start
                        .checked_sub(1)
                        .is_some_and(|before| text[before].is_ascii_digit());
                let is_initials = end - start < 4
                    && text[start..end].iter().all(char::is_ascii_uppercase)
                    && !self.names.contains_key(&word.to_lowercase());
                if is_initials && is_beside_a_number {
                    found.extend(
                        text[start..end]
                            .iter()
                            .map(|letter| plain(&format!("{}.", letter.to_ascii_lowercase()))),
                    );
                } else {
                    let is_name = text[start].is_uppercase();
                    found.push(Word {
                        text: word,
                        is_name,
                    });
                }
            } else {
                at += 1;
            }
        }
        found
    }
}

/// The word of a line of a list, without its number, and its sounds.
fn entry(line: &str) -> Option<(&str, &str)> {
    let line = line.split('#').next()?.trim();
    let (word, sounds) = line.split_once([' ', '\t'])?;
    let word = match word.split_once('(') {
        Some((bare, _)) if !bare.is_empty() && word.ends_with(')') => bare,
        _ => word,
    };
    Some((word, sounds.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DICTIONARY: &str = "cat K AE1 T\nbox B AA1 K S\nread R EH1 D\nread(2) R IY1 D\nsun S AH1 N # a comment\n\
        light L AY1 T\npaper P EY1 P ER0\ntaris T AA1 R\nh. EY1 CH\nk. K EY1\nt. T IY1\nthree TH R IY1\nof AH1 V\n";
    // Not the pronunciation of any list; only what the tools do with it is tested.
    const OWN: &str = "# a comment\ntaris T EH R IH S\n";

    fn lexicon() -> Lexicon {
        Lexicon::new(OWN, DICTIONARY.to_owned())
    }

    fn say(word: &str, is_name: bool) -> Vec<String> {
        let ways = lexicon().ways(&Word {
            text: word.to_owned(),
            is_name,
        });
        ways.iter()
            .map(|way| {
                way.iter()
                    .map(|said| SOUNDS[usize::from(said.sound)])
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    #[test]
    fn a_word_keeps_all_its_pronunciations() {
        assert_eq!(say("Read", false), ["R EH D", "R IY D"]);
    }

    #[test]
    fn the_own_list_wins_over_the_dictionary() {
        assert_eq!(say("Taris", true), ["T EH R IH S"]);
    }

    #[test]
    fn endings_and_two_known_words_are_understood_but_a_name_is_never_two_words() {
        assert_eq!(say("cats", false), ["K AE T S"]);
        assert_eq!(say("boxes", false), ["B AA K S IH Z"]);
        assert_eq!(say("sunlight", false), ["S AH N L AY T"]);
        assert_eq!(say("Sunlight", true), [say_spelled("sunlight")]);
    }

    fn say_spelled(word: &str) -> String {
        spell(word)
            .iter()
            .map(|said| SOUNDS[usize::from(said.sound)])
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn any_spelling_has_sounds() {
        assert_eq!(say_spelled("korriban"), "K AO R R IH B AE N");
        for word in ["", "'", "zzz", "\u{e9}\u{e9}", "w", "x", "aaaa"] {
            assert!(!spell(word).is_empty(), "{word:?}");
        }
    }

    #[test]
    fn what_stands_in_brackets_is_not_said_and_a_droid_is_spelled() {
        let words = |text: &str| {
            lexicon()
                .words(text)
                .into_iter()
                .map(|word| word.text)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            words("[Sighs] The cat's <FullName> {here} box."),
            ["The", "cat's", "box"]
        );
        assert_eq!(
            words("HK-47 and T3"),
            ["h.", "k.", "forty", "seven", "and", "t.", "three"]
        );
        assert_eq!(
            words("1,205"),
            ["one", "thousand", "two", "hundred", "five"]
        );
        assert_eq!(words("a [cat"), ["a", "cat"]);
        assert!(words("... <x> 'n").len() == 1);
    }

    #[test]
    fn a_small_word_is_weak_and_the_stress_of_others_is_kept() {
        let weak = |word: &str| {
            let word = Word {
                text: word.to_owned(),
                is_name: false,
            };
            lexicon().ways(&word)[0]
                .iter()
                .map(|said| said.is_weak)
                .collect::<Vec<_>>()
        };
        assert_eq!(weak("of"), [true, true]);
        assert_eq!(weak("paper"), [false, false, false, true]);
    }

    #[test]
    fn the_lists_of_cotoroid_are_read() {
        let own = Lexicon::own().expect("the dictionary");
        assert!(own.words.len() > 120_000 && own.names.len() > 300);
        assert!(own.names.values().flatten().all(|way| !way.is_empty()));
    }
}
