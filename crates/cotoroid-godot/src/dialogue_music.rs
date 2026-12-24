// SPDX-License-Identifier: GPL-3.0-or-later

//! The music a conversation brings (audit B4): the `AmbientTrack` field of a
//! DLG is a music resref (a stream-music clip), not a row of
//! `ambientmusic.2da`, so the core's music cues (`MusicCue`, which carry row
//! numbers) cannot name it. The frontend reads the field from the file named
//! by `DialogueStarted.dialogue`. Presentation only.

use cotoroid_formats::gff::Gff;

/// The `AmbientTrack` of a DLG (lowercase), `None` when the field is absent,
/// empty or not a resref, or when the bytes are not a GFF.
#[must_use]
pub fn ambient_track(dlg: &[u8]) -> Option<String> {
    let gff = Gff::parse(dlg).ok()?;
    let track = gff.root.get_resref("AmbientTrack")?;
    let text = track.as_str().trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::{FileType, ResRef, Value};

    fn dlg(track: Option<&str>) -> Vec<u8> {
        let mut gff = Gff::new(FileType(*b"DLG "));
        gff.root.push("Skippable", Value::Byte(1));
        if let Some(track) = track {
            gff.root
                .push("AmbientTrack", Value::ResRef(ResRef::new(track)));
        }
        gff.to_bytes().expect("dlg bytes")
    }

    #[test]
    fn the_track_is_read_and_lowercased() {
        assert_eq!(
            ambient_track(&dlg(Some("MUS_Theme"))),
            Some("mus_theme".into())
        );
    }

    #[test]
    fn no_field_or_an_empty_one_is_no_track() {
        assert_eq!(ambient_track(&dlg(None)), None);
        assert_eq!(ambient_track(&dlg(Some(""))), None);
    }

    #[test]
    fn bytes_that_are_not_a_gff_are_no_track() {
        assert_eq!(ambient_track(b"junk"), None);
        assert_eq!(ambient_track(&[]), None);
    }
}
