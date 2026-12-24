// SPDX-License-Identifier: GPL-3.0-or-later

//! "Report a problem" (ADR-0069): what a report holds and where it goes, without the engine.
//!
//! A report is the player's words (a title, a kind, what happened), a block of details the
//! game fills in (build, game, area, system), and, only when the player ticks them, a save and
//! a marked screenshot. The issue is opened in the browser on the project's issue form, with
//! the words and the details already in the link; files cannot travel in a link, so they are
//! written to a report folder for the player to drag into the issue. The same files can be
//! exported without opening an issue, to add them to one already open.
//!
//! Nothing written here holds a path, an account or a user name (ADR-0059 decision 4): the
//! log tail is scrubbed with [`scrub`] before it is written.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The project's new-issue page.
pub const ISSUES_NEW: &str = "https://github.com/newgamesforold/cotoroid/issues/new";
/// The issue form a report fills (`.github/ISSUE_TEMPLATE/`).
pub const TEMPLATE: &str = "in-game-report.yml";
/// The longest link a report opens. GitHub refuses much longer ones; past this the player's
/// words are cut in the link and the whole text goes to the clipboard.
pub const URL_MAX: usize = 7000;
/// The most lines of the game's log a report carries.
pub const LOG_LINES: usize = 200;
/// The longest title kept.
pub const TITLE_MAX: usize = 120;
/// The longest description kept.
pub const WHAT_MAX: usize = 4000;

/// The kinds a player chooses from, as the form's dropdown lists them.
pub const KINDS: [&str; 5] = [
    "Something is wrong",
    "Looks wrong",
    "Stuck in the story",
    "Crash or freeze",
    "Other",
];

/// What the player wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Words {
    /// One line.
    pub title: String,
    /// One of [`KINDS`]; anything else reads as "Other".
    pub kind: String,
    /// What happened.
    pub what: String,
}

impl Words {
    /// The words as a report keeps them: trimmed, the title on one line, both capped.
    #[must_use]
    pub fn tidy(&self) -> Self {
        let title: String = self
            .title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(TITLE_MAX)
            .collect();
        let kind = KINDS
            .iter()
            .find(|k| **k == self.kind.trim())
            .copied()
            .unwrap_or("Other")
            .to_owned();
        let what: String = self.what.trim().chars().take(WHAT_MAX).collect();
        Self { title, kind, what }
    }

    /// The issue's title: the kind, then the player's title (or a stand-in).
    #[must_use]
    pub fn issue_title(&self) -> String {
        let t = self.tidy();
        let title = if t.title.is_empty() {
            "(no title)"
        } else {
            t.title.as_str()
        };
        format!("[{}] {title}", t.kind)
    }
}

/// The report's id: its UTC time, `YYYY-MM-DD_HHMMSS`. It names the report folder and its
/// files, and is in the details, so exported files can be matched to an issue.
#[must_use]
pub fn stamp(unix_seconds: u64) -> String {
    let text = cotoroid_save::native::rfc3339_utc(unix_seconds);
    // "2026-12-17T14:22:33Z"
    let (date, time) = text.split_once('T').unwrap_or((text.as_str(), ""));
    let time: String = time.chars().filter(char::is_ascii_digit).take(6).collect();
    format!("{date}_{time}")
}

/// The details block: one `Name: value` line each, in the order given, values on one line.
#[must_use]
pub fn details(id: &str, lines: &[(String, String)]) -> String {
    let mut out = format!("Report: {id}\n");
    for (name, value) in lines {
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        if !value.is_empty() {
            out.push_str(&format!("{name}: {value}\n"));
        }
    }
    out
}

/// What the link to the issue form says, and whether the player's words had to be cut to fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueLink {
    /// The link.
    pub url: String,
    /// The description was cut in the link; the whole text is [`issue_body`]'s.
    pub cut: bool,
}

/// The link that opens the issue form filled in: the title, the kind, what happened and the
/// details. `files` says whether files were written for the player to attach.
#[must_use]
pub fn issue_link(words: &Words, details: &str, files: bool) -> IssueLink {
    let t = words.tidy();
    let attach = if files {
        "Files were written for this report: drag them into the box below."
    } else {
        "No files"
    };
    let build = |what: &str| {
        let mut url = format!("{ISSUES_NEW}?template={}", encode(TEMPLATE));
        for (k, v) in [
            ("title", words.issue_title().as_str()),
            ("kind", t.kind.as_str()),
            ("what", what),
            ("details", details),
            ("files", attach),
        ] {
            url.push('&');
            url.push_str(k);
            url.push('=');
            url.push_str(&encode(v));
        }
        url
    };
    let url = build(&t.what);
    if url.len() <= URL_MAX {
        return IssueLink { url, cut: false };
    }
    // Cut the description, a character at a time from a guess, until the link fits.
    let note = "\n\n(cut: the whole text was copied; paste it here)";
    let chars: Vec<char> = t.what.chars().collect();
    let mut keep = chars.len();
    loop {
        keep = keep.saturating_sub((keep / 8).max(1));
        let what: String = chars[..keep].iter().collect::<String>() + note;
        let url = build(&what);
        if url.len() <= URL_MAX || keep == 0 {
            return IssueLink { url, cut: true };
        }
    }
}

/// The whole issue text, for the clipboard when the link was cut, and for `report.txt`.
#[must_use]
pub fn issue_body(words: &Words, details: &str) -> String {
    let t = words.tidy();
    format!(
        "{}\n\nKind: {}\n\n{}\n\n{}",
        words.issue_title(),
        t.kind,
        if t.what.is_empty() {
            "(nothing written)"
        } else {
            &t.what
        },
        details.trim_end()
    )
}

/// `text` with the player's own names taken out: every `private` text (a home folder, the
/// game's data folder, a user name) becomes `~`, matched case-insensitively and with either
/// slash. Names shorter than three characters are left, as they would match ordinary words.
#[must_use]
pub fn scrub(text: &str, private: &[String]) -> String {
    let mut needles: Vec<String> = Vec::new();
    for p in private {
        let p = p.trim().trim_end_matches(['/', '\\']);
        if p.chars().count() < 3 {
            continue;
        }
        needles.push(p.replace('\\', "/").to_lowercase());
    }
    // Longest first: a home folder goes before the user name inside it.
    needles.sort_by_key(|n| std::cmp::Reverse(n.len()));
    needles.dedup();
    let mut out = text.to_owned();
    for needle in &needles {
        out = replace_folded(&out, needle);
    }
    out
}

/// Replaces every match of `needle` (lowercase, `/` slashes) in `text`, ignoring case and
/// slash direction, with `~`.
fn replace_folded(text: &str, needle: &str) -> String {
    let fold = |c: char| {
        if c == '\\' {
            '/'
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    let hay: Vec<(usize, char)> = text.char_indices().collect();
    let pat: Vec<char> = needle.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < hay.len() {
        let matched = i + pat.len() <= hay.len()
            && pat
                .iter()
                .enumerate()
                .all(|(k, p)| fold(hay[i + k].1) == *p);
        if matched {
            out.push('~');
            i += pat.len();
        } else {
            out.push(hay[i].1);
            i += 1;
        }
    }
    out
}

/// The last [`LOG_LINES`] lines of `log`.
#[must_use]
pub fn log_tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
}

/// The files of a written report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written {
    /// The report's folder.
    pub folder: PathBuf,
    /// `cotoroid-report-<id>.zip`: `report.txt`, and the save when there is one.
    pub zip: PathBuf,
    /// `screenshot-<id>.png`, when there is one. Kept out of the zip so the issue shows it.
    pub screenshot: Option<PathBuf>,
}

/// Why a report could not be written.
#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    /// The folder or a file could not be written.
    #[error("the report could not be written: {0}")]
    Io(#[from] std::io::Error),
    /// The zip could not be made.
    #[error("the report could not be packed: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// The screenshot was not a PNG.
    #[error("the screenshot is not a PNG")]
    NotPng,
}

/// Writes a report into `reports/<id>/`: the zip (`report.txt`, plus `<id>.cotsav` when there
/// is a save) and the screenshot beside it. An existing folder of that id is written over.
///
/// # Errors
/// A folder or file that cannot be written, or a screenshot that is not a PNG.
pub fn write(
    reports: &Path,
    id: &str,
    report_txt: &str,
    save: Option<&[u8]>,
    screenshot: Option<&[u8]>,
) -> Result<Written, ReportError> {
    if let Some(png) = screenshot
        && !png.starts_with(b"\x89PNG\r\n\x1a\n")
    {
        return Err(ReportError::NotPng);
    }
    let folder = reports.join(id);
    std::fs::create_dir_all(&folder)?;
    let zip_path = folder.join(format!("cotoroid-report-{id}.zip"));
    let file = std::fs::File::create(&zip_path)?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let deflate = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("report.txt", deflate)?;
    zip.write_all(report_txt.as_bytes())?;
    if let Some(bytes) = save {
        // A save's payload is compressed already (ADR-0060).
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(bytes.len() > u32::MAX as usize);
        zip.start_file(format!("{id}.cotsav"), stored)?;
        zip.write_all(bytes)?;
    }
    zip.finish()?.flush()?;
    let screenshot = match screenshot {
        Some(png) => {
            let path = folder.join(format!("screenshot-{id}.png"));
            std::fs::write(&path, png)?;
            Some(path)
        }
        None => None,
    };
    Ok(Written {
        folder,
        zip: zip_path,
        screenshot,
    })
}

/// Percent-encodes `text` for a link's query (RFC 3986 unreserved characters kept).
#[must_use]
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names_in(zip: &mut zip::ZipArchive<std::fs::File>) -> Vec<String> {
        (0..zip.len())
            .map(|i| {
                zip.by_index(i)
                    .expect("entry")
                    .name()
                    .expect("name")
                    .into_owned()
            })
            .collect()
    }

    fn words(title: &str, what: &str) -> Words {
        Words {
            title: title.into(),
            kind: "Looks wrong".into(),
            what: what.into(),
        }
    }

    #[test]
    fn the_id_is_the_utc_time() {
        assert_eq!(stamp(0), "1970-01-01_000000");
        assert_eq!(stamp(1_797_517_353), "2026-12-17_142233");
    }

    #[test]
    fn the_link_carries_the_words_and_details_encoded() {
        let link = issue_link(&words("Door  won't\nopen", "a & b"), "Report: x\n", false);
        assert!(!link.cut);
        assert!(link.url.starts_with(
            "https://github.com/newgamesforold/cotoroid/issues/new?template=in-game-report.yml&title="
        ));
        assert!(
            link.url
                .contains("title=%5BLooks%20wrong%5D%20Door%20won%27t%20open")
        );
        assert!(link.url.contains("&kind=Looks%20wrong"));
        assert!(link.url.contains("&what=a%20%26%20b"));
        assert!(link.url.contains("&details=Report%3A%20x%0A"));
        assert!(link.url.contains("&files=No%20files"));
    }

    #[test]
    fn an_unknown_kind_reads_as_other_and_an_empty_title_gets_a_stand_in() {
        let w = Words {
            title: "  ".into(),
            kind: "nonsense".into(),
            what: String::new(),
        };
        assert_eq!(w.issue_title(), "[Other] (no title)");
    }

    #[test]
    fn a_long_description_is_cut_to_fit_the_link_and_the_body_keeps_it_all() {
        let long = "é".repeat(WHAT_MAX);
        let w = words("t", &long);
        let link = issue_link(&w, "Report: x\n", true);
        assert!(link.cut);
        assert!(link.url.len() <= URL_MAX, "{}", link.url.len());
        assert!(issue_body(&w, "Report: x\n").contains(&long));
    }

    #[test]
    fn details_skip_empty_values_and_keep_each_on_one_line() {
        let d = details(
            "id",
            &[
                ("Game".into(), "KotOR I".into()),
                ("GPU".into(), String::new()),
                ("OS".into(), "Windows\n11".into()),
            ],
        );
        assert_eq!(d, "Report: id\nGame: KotOR I\nOS: Windows 11\n");
    }

    #[test]
    fn scrub_takes_out_home_folders_and_user_names_whatever_the_case_or_slash() {
        let log = "loading C:\\Users\\Pat\\AppData\\Roaming\\Godot\\x.tscn for PAT, pattern ok"; // pointer-scan: allow
        let out = scrub(
            log,
            &[
                "C:/Users/Pat".into(),
                "pat".into(),
                "ab".into(),
                String::new(),
            ],
        );
        assert_eq!(
            out,
            "loading ~\\AppData\\Roaming\\Godot\\x.tscn for ~, ~tern ok"
        );
        assert!(!out.to_lowercase().contains("users"));
    }

    #[test]
    fn the_log_tail_keeps_the_last_lines() {
        let log: String = (0..500).map(|i| format!("{i}\n")).collect();
        let tail = log_tail(&log);
        assert_eq!(tail.lines().count(), LOG_LINES);
        assert!(tail.starts_with("300"));
        assert!(tail.ends_with("499"));
    }

    #[test]
    fn a_report_writes_a_zip_and_the_screenshot_beside_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        let w = write(dir.path(), "id1", "hello", Some(b"SAVE"), Some(&png)).expect("written");
        assert_eq!(w.folder, dir.path().join("id1"));
        assert_eq!(
            std::fs::read(w.screenshot.expect("png")).expect("read"),
            png
        );
        let mut zip =
            zip::ZipArchive::new(std::fs::File::open(&w.zip).expect("zip")).expect("archive");
        let mut names = names_in(&mut zip);
        names.sort();
        assert_eq!(names, ["id1.cotsav", "report.txt"]);
        let mut text = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("report.txt").expect("txt"), &mut text)
            .expect("read");
        assert_eq!(text, "hello");
    }

    #[test]
    fn a_report_without_a_save_or_screenshot_has_only_its_text() {
        let dir = tempfile::tempdir().expect("tempdir");
        let w = write(dir.path(), "id2", "t", None, None).expect("written");
        assert!(w.screenshot.is_none());
        let mut zip =
            zip::ZipArchive::new(std::fs::File::open(&w.zip).expect("zip")).expect("archive");
        assert_eq!(names_in(&mut zip), ["report.txt"]);
    }

    #[test]
    fn a_screenshot_that_is_not_a_png_is_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(matches!(
            write(dir.path(), "id3", "t", None, Some(b"GIF89a")),
            Err(ReportError::NotPng)
        ));
        assert!(!dir.path().join("id3").exists());
    }
}
