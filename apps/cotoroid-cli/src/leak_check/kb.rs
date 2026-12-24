// SPDX-License-Identifier: GPL-3.0-or-later

//! Lint for the public knowledge base (`docs/kb/**/*.md`).
//!
//! The knowledge base is public, so no private reference may reach it. Rules:
//!
//! * `private-path`: a `private/` path.
//! * `research-id`: a research request ID such as `ABC-123` (`ADR-`, `FIX-`,
//!   `SHA-`, `AES-`, `IEEE-` and `ISO-` prefixes are allowed: ADRs and Cotoroid Fixes ship
//!   publicly, and the others are technical names).
//! * `playtest-ref`: a playtest reference such as `pt123`.
//! * `compat-row`: `COMPAT`/`COMPATIBILITY` followed by a row number.
//! * `private-term`: `IN_GAME_TESTS`, `docs/reviews`, `research-requests`,
//!   `SESSION-`.
//! * `long-quote`: a double-quoted (straight or curly) run of more than 12
//!   words. Inline code spans and fenced code blocks are exempt from this rule
//!   only. A quote is paired within one paragraph.
//! * `structure`: a subsystem page (not one of the whole-KB pages `README.md`,
//!   `index.md`, `glossary.md` and `open-questions.md`) needs the SPDX
//!   line, `Area:` and `Games:` lines and the `## KotOR I`, `## KotOR II` and
//!   `## Evidence` headings.
//!
//! `README.md` states these rules and so names the terms; it is exempt from
//! the forbidden-term rules (not from the quote rule).

use super::Violation;

/// Longest allowed quoted run, in words.
const MAX_QUOTE_WORDS: usize = 12;

/// Prefixes of `XXX-123` tokens that are not research request IDs.
const ID_PREFIX_ALLOWED: &[&str] = &["ADR", "FIX", "SHA", "AES", "IEEE", "ISO"];

const SPDX: &str = "<!-- SPDX-License-Identifier: GPL-3.0-or-later -->";

const REQUIRED_HEADINGS: &[&str] = &["## KotOR I", "## KotOR II", "## Evidence"];

/// Pages about the whole knowledge base, not one subsystem: no `structure` rule.
const WHOLE_KB_PAGES: &[&str] = &["README.md", "index.md", "glossary.md", "open-questions.md"];

/// Whether `path` (repo-relative, forward slashes) is a knowledge-base page.
#[must_use]
pub fn is_kb_page(path: &str) -> bool {
    path.starts_with("docs/kb/") && path.to_ascii_lowercase().ends_with(".md")
}

fn v(path: &str, line: usize, rule: &'static str, detail: impl Into<String>) -> Violation {
    Violation::KbPage {
        path: path.to_owned(),
        line,
        rule,
        detail: detail.into(),
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Lints one page. `path` is repo-relative with forward slashes.
#[must_use]
pub fn lint_page(path: &str, text: &str) -> Vec<Violation> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut out = Vec::new();
    if name != "README.md" {
        for (i, line) in text.lines().enumerate() {
            forbidden_terms(path, i + 1, line, &mut out);
        }
    }
    long_quotes(path, text, &mut out);
    let whole_kb = path.strip_prefix("docs/kb/") == Some(name) && WHOLE_KB_PAGES.contains(&name);
    if !whole_kb && name != "README.md" && name != "index.md" {
        structure(path, text, &mut out);
    }
    out.sort_by(|a, b| key(a).cmp(&key(b)));
    out
}

fn key(x: &Violation) -> (usize, &'static str) {
    match x {
        Violation::KbPage { line, rule, .. } => (*line, rule),
        _ => (0, ""),
    }
}

fn forbidden_terms(path: &str, n: usize, line: &str, out: &mut Vec<Violation>) {
    let chars: Vec<char> = line.chars().collect();
    let lower = line.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].find("private/") {
        let at = from + p;
        let before = lower[..at].chars().next_back();
        if !before.is_some_and(|c| c.is_ascii_alphanumeric()) {
            out.push(v(path, n, "private-path", "a `private/` path"));
            break;
        }
        from = at + 1;
    }
    for term in [
        "IN_GAME_TESTS",
        "docs/reviews",
        "research-requests",
        "SESSION-",
    ] {
        if line.contains(term) {
            out.push(v(path, n, "private-term", format!("`{term}`")));
        }
    }
    let mut i = 0;
    while i < chars.len() {
        let boundary = i == 0 || !is_word(chars[i - 1]);
        if boundary {
            if let Some(tok) = research_id_at(&chars, i) {
                out.push(v(path, n, "research-id", format!("research ID `{tok}`")));
            }
            if let Some(tok) = playtest_at(&chars, i) {
                out.push(v(path, n, "playtest-ref", format!("playtest `{tok}`")));
            }
            if let Some(tok) = compat_at(&chars, i) {
                out.push(v(path, n, "compat-row", format!("register row `{tok}`")));
            }
        }
        i += 1;
    }
}

/// `[A-Z][A-Z0-9]*-\d{3}\b` at `i`, excluding allowed prefixes.
fn research_id_at(c: &[char], i: usize) -> Option<String> {
    if !c[i].is_ascii_uppercase() {
        return None;
    }
    let mut j = i;
    while j < c.len() && (c[j].is_ascii_uppercase() || c[j].is_ascii_digit()) {
        j += 1;
    }
    if c.get(j) != Some(&'-') {
        return None;
    }
    let prefix: String = c[i..j].iter().collect();
    let d = j + 1;
    if d + 3 > c.len() || !c[d..d + 3].iter().all(char::is_ascii_digit) {
        return None;
    }
    if c.get(d + 3).is_some_and(|x| is_word(*x)) {
        return None;
    }
    if ID_PREFIX_ALLOWED.contains(&prefix.as_str()) {
        return None;
    }
    Some(format!(
        "{prefix}-{}",
        c[d..d + 3].iter().collect::<String>()
    ))
}

/// `pt\d+\b` at `i`.
fn playtest_at(c: &[char], i: usize) -> Option<String> {
    if c.get(i) != Some(&'p') || c.get(i + 1) != Some(&'t') {
        return None;
    }
    let mut j = i + 2;
    while j < c.len() && c[j].is_ascii_digit() {
        j += 1;
    }
    if j == i + 2 || c.get(j).is_some_and(|x| is_word(*x)) {
        return None;
    }
    Some(c[i..j].iter().collect())
}

/// `COMPAT(IBILITY)?` then spaces/`#`/`-` then digits, at `i`.
fn compat_at(c: &[char], i: usize) -> Option<String> {
    let s: String = c[i..].iter().take(13).collect();
    let rest = s.strip_prefix("COMPAT")?;
    let mut j = i + 6;
    if rest.starts_with("IBILITY") {
        j += 7;
    }
    let sep_start = j;
    while j < c.len() && matches!(c[j], ' ' | '\t' | '#' | '-') {
        j += 1;
    }
    if j == sep_start || !c.get(j).is_some_and(char::is_ascii_digit) {
        return None;
    }
    let mut k = j;
    while k < c.len() && c[k].is_ascii_digit() {
        k += 1;
    }
    Some(c[i..k].iter().collect())
}

/// Replaces fenced blocks and inline code spans with spaces (keeps newlines).
fn mask_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fenced = false;
    for line in text.split('\n') {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
            out.extend(line.chars().map(|_| ' '));
        } else if fenced {
            out.extend(line.chars().map(|_| ' '));
        } else {
            let mut in_span = false;
            for ch in line.chars() {
                if ch == '`' {
                    in_span = !in_span;
                    out.push(' ');
                } else if in_span {
                    out.push(' ');
                } else {
                    out.push(ch);
                }
            }
        }
        out.push('\n');
    }
    out.pop();
    out
}

fn long_quotes(path: &str, text: &str, out: &mut Vec<Violation>) {
    let masked = mask_code(text);
    let mut open: Option<(usize, String)> = None;
    for (idx, line) in masked.split('\n').enumerate() {
        let n = idx + 1;
        if line.trim().is_empty() {
            open = None;
            continue;
        }
        for ch in line.chars() {
            match (&mut open, ch) {
                (None, '"' | '\u{201c}') => open = Some((n, String::new())),
                (Some((start, buf)), '"' | '\u{201d}') => {
                    let words = buf
                        .split_whitespace()
                        .filter(|w| w.chars().any(char::is_alphanumeric))
                        .count();
                    if words > MAX_QUOTE_WORDS {
                        out.push(v(
                            path,
                            *start,
                            "long-quote",
                            format!("quoted run of {words} words (limit {MAX_QUOTE_WORDS})"),
                        ));
                    }
                    open = None;
                }
                (Some((_, buf)), c) => buf.push(c),
                (None, _) => {}
            }
        }
        if let Some((_, buf)) = &mut open {
            buf.push(' ');
        }
    }
}

fn structure(path: &str, text: &str, out: &mut Vec<Violation>) {
    let mut fenced = false;
    let (mut spdx, mut area, mut games) = (false, false, false);
    let mut headings = [false; REQUIRED_HEADINGS.len()];
    for line in text.lines() {
        let t = line.trim_end();
        if t.trim_start().starts_with("```") || t.trim_start().starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        spdx |= t == SPDX;
        area |= t.starts_with("Area:");
        games |= t.starts_with("Games:");
        for (k, h) in REQUIRED_HEADINGS.iter().enumerate() {
            headings[k] |= t == *h;
        }
    }
    if !spdx {
        out.push(v(path, 1, "structure", format!("missing line `{SPDX}`")));
    }
    if !area {
        out.push(v(path, 1, "structure", "missing a line starting `Area:`"));
    }
    if !games {
        out.push(v(path, 1, "structure", "missing a line starting `Games:`"));
    }
    for (k, h) in REQUIRED_HEADINGS.iter().enumerate() {
        if !headings[k] {
            out.push(v(path, 1, "structure", format!("missing heading `{h}`")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "<!-- SPDX-License-Identifier: GPL-3.0-or-later -->\n\n# T\n\nArea: rules and combat\nGames: KotOR I Provisional, KotOR II Unknown\n\n## KotOR I\n\nText.\n\n## KotOR II\n\nNot checked.\n\n## Evidence\n\nNone.\n";

    fn rules(path: &str, text: &str) -> Vec<&'static str> {
        lint_page(path, text)
            .iter()
            .map(|x| match x {
                Violation::KbPage { rule, .. } => *rule,
                _ => "other",
            })
            .collect()
    }

    fn with(extra: &str) -> String {
        format!("{GOOD}\n{extra}\n")
    }

    #[test]
    fn kb_good_page_passes() {
        assert!(lint_page("docs/kb/rules-combat/x.md", GOOD).is_empty());
    }

    #[test]
    fn kb_page_detection() {
        assert!(is_kb_page("docs/kb/a/b.md"));
        assert!(!is_kb_page("docs/other/b.md"));
        assert!(!is_kb_page("docs/kb/a/b.txt"));
    }

    #[test]
    fn kb_private_path_fails() {
        let p = "docs/kb/a/x.md";
        assert_eq!(rules(p, &with("see private/notes")), ["private-path"]);
        assert!(rules(p, &with("a deprivate/x")).is_empty());
        assert!(rules(p, &with("a private note")).is_empty());
    }

    #[test]
    fn kb_research_ids() {
        let p = "docs/kb/a/x.md";
        assert_eq!(rules(p, &with("per COMBAT-001")), ["research-id"]);
        assert_eq!(rules(p, &with("K2MISC-004.")), ["research-id"]);
        for ok in [
            "ADR-0063",
            "FIX-005",
            "SHA-256",
            "IEEE-754",
            "COMBAT-0012",
            "xCOMBAT-001",
        ] {
            assert!(rules(p, &with(ok)).is_empty(), "{ok}");
        }
    }

    #[test]
    fn kb_playtest_refs() {
        let p = "docs/kb/a/x.md";
        assert_eq!(rules(p, &with("seen in pt185")), ["playtest-ref"]);
        for ok in ["pt", "ptx5", "pt5x", "opt5"] {
            assert!(rules(p, &with(ok)).is_empty(), "{ok}");
        }
    }

    #[test]
    fn kb_compat_rows() {
        let p = "docs/kb/a/x.md";
        assert_eq!(rules(p, &with("COMPATIBILITY 658")), ["compat-row"]);
        assert_eq!(rules(p, &with("COMPAT 549")), ["compat-row"]);
        assert!(rules(p, &with("compatibility register")).is_empty());
        assert!(rules(p, &with("COMPATIBLE 5")).is_empty());
    }

    #[test]
    fn kb_private_terms() {
        let p = "docs/kb/a/x.md";
        for t in [
            "IN_GAME_TESTS",
            "docs/reviews",
            "research-requests",
            "SESSION-3",
        ] {
            assert_eq!(rules(p, &with(t)), ["private-term"], "{t}");
        }
    }

    #[test]
    fn kb_long_quotes() {
        let p = "docs/kb/a/x.md";
        let long = "one two three four five six seven eight nine ten eleven twelve thirteen";
        assert_eq!(rules(p, &with(&format!("\"{long}\""))), ["long-quote"]);
        assert_eq!(
            rules(p, &with(&format!("\u{201c}{long}\u{201d}"))),
            ["long-quote"]
        );
        let twelve = "one two three four five six seven eight nine ten eleven twelve";
        assert!(rules(p, &with(&format!("\"{twelve}\""))).is_empty());
        // across lines in one paragraph
        assert_eq!(
            rules(p, &with(&format!("\"{long}\n{long}\""))),
            ["long-quote"]
        );
    }

    #[test]
    fn kb_quotes_in_code_are_exempt() {
        let p = "docs/kb/a/x.md";
        let long = "one two three four five six seven eight nine ten eleven twelve thirteen";
        assert!(rules(p, &with(&format!("`\"{long}\"`"))).is_empty());
        assert!(rules(p, &with(&format!("```\n\"{long}\"\n```"))).is_empty());
    }

    #[test]
    fn kb_structure_requirements() {
        let p = "docs/kb/a/x.md";
        assert_eq!(rules(p, "# T\n").len(), 6);
        let no_ev = GOOD.replace("## Evidence", "## Proof");
        assert_eq!(rules(p, &no_ev), ["structure"]);
        let no_spdx = GOOD.replace("<!-- SPDX-License-Identifier: GPL-3.0-or-later -->", "");
        assert_eq!(rules(p, &no_spdx), ["structure"]);
    }

    #[test]
    fn kb_readme_and_index_exempt_from_structure() {
        assert!(rules("docs/kb/README.md", "# R\n").is_empty());
        assert!(rules("docs/kb/index.md", "# I\n").is_empty());
        assert!(rules("docs/kb/glossary.md", "# G\n").is_empty());
        assert!(rules("docs/kb/open-questions.md", "# Q\n").is_empty());
        // only at the top of the knowledge base, not as a subsystem page's name
        assert_eq!(rules("docs/kb/a/glossary.md", "# G\n").len(), 6);
        // index is still checked for forbidden terms, README is not
        assert_eq!(rules("docs/kb/index.md", "COMBAT-001\n"), ["research-id"]);
        assert!(rules("docs/kb/README.md", "COMBAT-001 research-requests\n").is_empty());
    }

    #[test]
    fn kb_messages_name_file_line_and_rule() {
        let r = lint_page("docs/kb/a/x.md", &format!("{GOOD}COMPAT 5\n"));
        let msg = r[0].to_string();
        assert!(msg.contains("docs/kb/a/x.md:19"), "{msg}");
        assert!(msg.contains("compat-row"), "{msg}");
    }
}
