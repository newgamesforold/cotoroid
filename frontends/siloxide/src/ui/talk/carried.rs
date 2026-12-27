// SPDX-License-Identifier: GPL-3.0-or-later
//! The words of a voice that goes on under later lines. Some lines hold what a whole recording says, in pages. The lines after it
//! then show a page each, and those without words of their own show what is left, by how far the voice is.

use cotoroid_frontend::stepper::{subtitle_page_index, subtitle_pages};

/// A voice of a conversation: the line that it belongs to, how far it is, and how long it is, in seconds.
pub type Voice = (u64, f64, f64);

/// The line whose voice was heard last.
#[derive(Debug, Default)]
pub struct Carried {
    node: Option<u64>,
    speaker: String,
    /// What no line has shown yet.
    pages: Vec<String>,
    /// How far the voice was when the first of them was shown.
    from: Option<f64>,
    /// Who speaks, and the page that is shown.
    shown: Option<(String, String)>,
}

impl Carried {
    /// Look at the line `node`, whose whole text and first page are given. Returns what has to be remembered as said, once for
    /// each voice.
    pub fn update(
        &mut self,
        voice: Option<Voice>,
        node: u64,
        (speaker, whole, own): (&str, &str, &str),
    ) -> Option<(String, String)> {
        self.shown = None;
        let (voiced, position, length) = voice?;
        if voiced == node && self.node != Some(node) {
            *self = Self {
                node: Some(node),
                speaker: speaker.to_owned(),
                pages: subtitle_pages(whole).into_iter().skip(1).collect(),
                ..Self::default()
            };
        }
        if self.node != Some(voiced) || voiced == node {
            return None;
        }
        if !own.is_empty() {
            self.pages.retain(|page| page != own.trim());
            return None;
        }
        if self.pages.is_empty() {
            return None;
        }
        let is_first = self.from.is_none();
        let from = *self.from.get_or_insert(position);
        let milliseconds = |seconds: f64| (seconds.max(0.0) * 1000.0) as u64;
        let at = subtitle_page_index(
            &self.pages,
            milliseconds(position - from),
            milliseconds(length - from),
        );
        self.shown = Some((self.speaker.clone(), self.pages[at].clone()));
        is_first.then(|| (self.speaker.clone(), self.pages.join(" ")))
    }

    /// Who speaks and what they say, if the line itself has no words.
    pub fn shown(&self) -> Option<&(String, String)> {
        self.shown.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: &str = "One. ## Two two. ## Three three. ## Four four.";

    fn page(carried: &Carried) -> Option<&str> {
        carried.shown().map(|(_, text)| text.as_str())
    }

    #[test]
    fn what_is_left_is_shown_while_the_voice_goes_on() {
        let mut carried = Carried::default();
        let first = ("Zhar", WHOLE, "One.");
        assert_eq!(carried.update(Some((1, 0.0, 10.0)), 1, first), None);
        assert_eq!(page(&carried), None);
        // A line that shows one of the pages itself.
        let second = ("", "Two two.", "Two two.");
        assert_eq!(carried.update(Some((1, 2.0, 10.0)), 2, second), None);
        let said = carried.update(Some((1, 4.0, 10.0)), 3, ("", "", ""));
        assert_eq!(
            said,
            Some(("Zhar".to_owned(), "Three three. Four four.".to_owned()))
        );
        assert_eq!(page(&carried), Some("Three three."));
        assert_eq!(
            carried.update(Some((1, 9.0, 10.0)), 3, ("", "", "")),
            None,
            "only once"
        );
        assert_eq!(page(&carried), Some("Four four."));
        carried.update(None, 3, ("", "", ""));
        assert_eq!(page(&carried), None);
    }

    #[test]
    fn a_line_without_pages_leaves_nothing_behind() {
        let mut carried = Carried::default();
        carried.update(Some((1, 0.0, 5.0)), 1, ("Zhar", "Just this.", "Just this."));
        assert_eq!(carried.update(Some((1, 2.0, 5.0)), 2, ("", "", "")), None);
        assert_eq!(page(&carried), None);
    }
}
