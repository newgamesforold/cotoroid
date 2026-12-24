// SPDX-License-Identifier: GPL-3.0-or-later

//! WAV, LIP and SSF support for `inspect` and `formats scan`.
//!
//! Everything printed here is a count, a size, a flag or a header field. No
//! resource name and no audio content is ever written to the output.
//!
//! A WAV has no writer (audio is never decoded or re-encoded), so its scan
//! result reports `roundtrip_ok = true` (there is nothing to disagree) and
//! `byte_exact = false` (nothing is written back). LIP and SSF have writers
//! and report the real values.

use std::fmt::Write as _;

use cotoroid_formats::lip::{Lip, LipIssue};
use cotoroid_formats::ssf::{NAMED_SLOTS, STANDARD_TABLE_OFFSET, Ssf};
use cotoroid_formats::wav::WavInfo;

use crate::formats_scan::{Kind, Parsed};

fn new_parsed(
    json: String,
    byte_exact: bool,
    roundtrip_ok: bool,
    mut notes: Vec<String>,
) -> Parsed {
    notes.sort();
    notes.dedup();
    Parsed {
        json,
        byte_exact,
        roundtrip_ok,
        notes,
    }
}

/// Parse a WAV header, LIP or SSF and report. The notes are one per oddity
/// kind per file; every WAV also gets `wrapper-<variant>` and
/// `encoding-<encoding>` so the scan's note table is the wrapper and encoding
/// histogram.
///
/// # Errors
///
/// The parser's error text; a kind that is not WAV, LIP or SSF is an error.
pub fn parse_audio(kind: Kind, bytes: &[u8], with_json: bool) -> Result<Parsed, String> {
    match kind {
        Kind::Wav => parse_wav(bytes, with_json),
        Kind::Lip => parse_lip(bytes, with_json),
        Kind::Ssf => parse_ssf(bytes, with_json),
        _ => Err("not a WAV, LIP or SSF kind".to_owned()),
    }
}

fn parse_wav(bytes: &[u8], with_json: bool) -> Result<Parsed, String> {
    let info = WavInfo::parse(bytes).map_err(|e| e.to_string())?;
    let mut notes = vec![
        format!("wrapper-{}", info.wrapper.code()),
        format!("encoding-{}", info.encoding.code()),
    ];
    notes.extend(info.anomalies.iter().map(|a| a.code().to_owned()));
    let json = if with_json {
        let duration = info
            .duration_ms()
            .map_or_else(|| "null".to_owned(), |d| d.to_string());
        format!(
            "{{\"format\":\"wav\",\"wrapper\":\"{}\",\"encoding\":\"{}\",\"channels\":{},\"sample_rate\":{},\"data_offset\":{},\"data_bytes\":{},\"duration_ms\":{}}}",
            info.wrapper.code(),
            info.encoding.code(),
            info.channels,
            info.sample_rate,
            info.data_offset,
            info.data_len,
            duration
        )
    } else {
        String::new()
    };
    Ok(new_parsed(json, false, true, notes))
}

fn parse_lip(bytes: &[u8], with_json: bool) -> Result<Parsed, String> {
    let Some(lip) = Lip::parse_optional(bytes).map_err(|e| e.to_string())? else {
        // A zero-byte file is "no lip track" (shipped by KotOR II), not a failure.
        let json = if with_json {
            "{\"format\":\"lip\",\"empty\":true}".to_owned()
        } else {
            String::new()
        };
        return Ok(new_parsed(json, true, true, vec!["empty-file".to_owned()]));
    };
    let mut notes: Vec<String> = lip.validate().iter().map(|i| i.code().to_owned()).collect();
    notes.push(match lip.admit() {
        Ok(_) => "admitted".to_owned(),
        Err(r) => format!("rejected:{}", r.code()),
    });
    let (byte_exact, roundtrip_ok) = match lip.to_bytes() {
        Ok(w) => (w == bytes, Lip::parse(&w).is_ok_and(|m| m == lip)),
        Err(_) => (false, false),
    };
    let json = if with_json {
        format!(
            "{{\"format\":\"lip\",\"length_ms\":{},\"keyframes\":{}}}",
            lip.length_ms()
                .map_or_else(|| "null".to_owned(), |d| d.to_string()),
            lip.keyframes.len()
        )
    } else {
        String::new()
    };
    Ok(new_parsed(json, byte_exact, roundtrip_ok, notes))
}

fn parse_ssf(bytes: &[u8], with_json: bool) -> Result<Parsed, String> {
    let ssf = Ssf::parse(bytes).map_err(|e| e.to_string())?;
    let r = ssf.report();
    let mut notes = Vec::new();
    if r.slots != NAMED_SLOTS {
        notes.push(format!("slots-{}", r.slots));
    }
    if r.table_offset != STANDARD_TABLE_OFFSET {
        notes.push("table-offset-not-12".to_owned());
    }
    if r.trailing_len > 0 {
        notes.push("trailing-bytes".to_owned());
    }
    if r.extra_set > 0 {
        notes.push("extra-slots-set".to_owned());
    }
    let (byte_exact, roundtrip_ok) = match ssf.to_bytes() {
        Ok(w) => (w == bytes, Ssf::parse(&w).is_ok_and(|m| m == ssf)),
        Err(_) => (false, false),
    };
    let json = if with_json {
        format!(
            "{{\"format\":\"ssf\",\"slots\":{},\"set\":{}}}",
            r.slots, r.set
        )
    } else {
        String::new()
    };
    Ok(new_parsed(json, byte_exact, roundtrip_ok, notes))
}

/// Duration in milliseconds from a WAV header, if one can be computed.
#[must_use]
pub fn wav_duration_ms(bytes: &[u8]) -> Option<u64> {
    WavInfo::parse(bytes).ok()?.duration_ms()
}

/// Shape of a WAV: header facts only.
///
/// # Errors
///
/// The parser's error text.
pub fn wav_shape(bytes: &[u8]) -> Result<String, String> {
    let info = WavInfo::parse(bytes).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = writeln!(out, "format: wav");
    let _ = writeln!(out, "wrapper: {}", info.wrapper.code());
    let _ = writeln!(out, "encoding: {}", info.encoding.code());
    if let Some(f) = &info.declared {
        let _ = writeln!(out, "declared_format_tag: 0x{:04x}", f.tag);
        if f.effective_tag != f.tag {
            let _ = writeln!(out, "declared_subformat_tag: 0x{:04x}", f.effective_tag);
        }
        let _ = writeln!(out, "declared_channels: {}", f.channels);
        let _ = writeln!(out, "declared_sample_rate: {}", f.sample_rate);
        let _ = writeln!(out, "declared_bits_per_sample: {}", f.bits_per_sample);
    }
    let _ = writeln!(out, "channels: {}", info.channels);
    let _ = writeln!(out, "sample_rate: {}", info.sample_rate);
    let _ = writeln!(out, "bits_per_sample: {}", info.bits_per_sample);
    let _ = writeln!(out, "block_align: {}", info.block_align);
    let _ = writeln!(out, "avg_bytes_per_sec: {}", info.avg_bytes_per_sec);
    let _ = writeln!(out, "file_bytes: {}", info.total_len);
    let _ = writeln!(out, "real_offset: {}", info.real_offset);
    let _ = writeln!(out, "header_bytes: {}", info.data_offset);
    match info.declared_data_len {
        Some(d) => {
            let _ = writeln!(out, "declared_data_bytes: {d}");
        }
        None => {
            let _ = writeln!(out, "declared_data_bytes: none");
        }
    }
    let _ = writeln!(out, "data_bytes: {}", info.data_len);
    if let Some(f) = info.fact_samples {
        let _ = writeln!(out, "fact_samples: {f}");
    }
    if let Some(m) = &info.mp3 {
        let _ = writeln!(out, "mp3_version: {:?}", m.version);
        let _ = writeln!(
            out,
            "mp3_bitrate_bps: {}",
            m.bitrate_bps
                .map_or_else(|| "free".to_owned(), |b| b.to_string())
        );
        let _ = writeln!(out, "mp3_tag_frame: {}", m.tag_frame);
        if let Some(n) = m.tag_frames {
            let _ = writeln!(out, "mp3_tag_frames: {n}");
        }
    }
    let _ = writeln!(out, "chunks_before_data: {}", info.pre_data_chunks.len());
    match info.duration_ms() {
        Some(d) => {
            let _ = writeln!(out, "duration_ms: {d}");
        }
        None => {
            let _ = writeln!(out, "duration_ms: unknown");
        }
    }
    let codes: Vec<&str> = info.anomalies.iter().map(|a| a.code()).collect();
    let _ = writeln!(
        out,
        "anomalies: {}",
        if codes.is_empty() {
            "none".to_owned()
        } else {
            codes.join(", ")
        }
    );
    Ok(out)
}

/// Shape of a LIP: counts only.
///
/// # Errors
///
/// The parser's error text.
pub fn lip_shape(bytes: &[u8]) -> Result<String, String> {
    let lip = Lip::parse_optional(bytes).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = writeln!(out, "format: lip");
    let _ = writeln!(out, "file_bytes: {}", bytes.len());
    let Some(lip) = lip else {
        let _ = writeln!(out, "empty: no lip track");
        return Ok(out);
    };
    let _ = writeln!(out, "keyframes: {}", lip.keyframes.len());
    let _ = writeln!(
        out,
        "length_ms: {}",
        lip.length_ms()
            .map_or_else(|| "invalid".to_owned(), |d| d.to_string())
    );
    let h = lip.shape_histogram();
    let _ = writeln!(out, "shape_histogram:");
    for (shape, n) in h.iter().enumerate() {
        if *n > 0 {
            let label = if shape < h.len() - 1 {
                shape.to_string()
            } else {
                "16+".to_owned()
            };
            let _ = writeln!(out, "  {label}: {n}");
        }
    }
    let issues = lip.validate();
    let count = |f: fn(&LipIssue) -> bool| issues.iter().filter(|i| f(i)).count();
    let _ = writeln!(
        out,
        "unknown_shapes: {}",
        count(|i| matches!(i, LipIssue::UnknownShape { .. }))
    );
    let _ = writeln!(
        out,
        "out_of_order_keyframes: {}",
        count(|i| matches!(i, LipIssue::OutOfOrder { .. }))
    );
    let _ = writeln!(
        out,
        "bad_times: {}",
        count(|i| matches!(i, LipIssue::BadTime { .. }))
    );
    let _ = writeln!(
        out,
        "keyframes_past_length: {}",
        count(|i| matches!(i, LipIssue::PastLength { .. }))
    );
    let _ = writeln!(
        out,
        "admission: {}",
        lip.admit().map_or_else(
            |r| format!("rejected ({})", r.code()),
            |_| "admitted".to_owned()
        )
    );
    let _ = writeln!(out, "trailing_bytes: {}", lip.trailing.len());
    Ok(out)
}

/// Shape of an SSF: counts only.
///
/// # Errors
///
/// The parser's error text.
pub fn ssf_shape(bytes: &[u8]) -> Result<String, String> {
    let ssf = Ssf::parse(bytes).map_err(|e| e.to_string())?;
    let r = ssf.report();
    let mut out = String::new();
    let _ = writeln!(out, "format: ssf");
    let _ = writeln!(out, "file_bytes: {}", bytes.len());
    let _ = writeln!(out, "table_offset: {}", r.table_offset);
    let _ = writeln!(out, "slots: {}", r.slots);
    let _ = writeln!(out, "slots_set: {}", r.set);
    let _ = writeln!(out, "slots_unset: {}", r.slots - r.set);
    let _ = writeln!(out, "slots_zero: {}", r.zero);
    let _ = writeln!(out, "extra_slots: {}", r.extra_slots);
    let _ = writeln!(out, "extra_slots_set: {}", r.extra_set);
    let _ = writeln!(out, "missing_named_slots: {}", r.missing_slots);
    let _ = writeln!(out, "gap_bytes: {}", r.gap_len);
    let _ = writeln!(out, "trailing_bytes: {}", r.trailing_len);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm_wav(rate: u32, data: usize) -> Vec<u8> {
        let mut v = b"RIFF".to_vec();
        v.extend_from_slice(&u32::try_from(36 + data).unwrap().to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * 2).to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&u32::try_from(data).unwrap().to_le_bytes());
        v.extend(std::iter::repeat_n(0u8, data));
        v
    }

    fn lip_bytes(extra: &[u8]) -> Vec<u8> {
        let mut v = b"LIP V1.0".to_vec();
        v.extend_from_slice(&1.0f32.to_le_bytes());
        v.extend_from_slice(&2u32.to_le_bytes());
        v.extend_from_slice(&0.0f32.to_le_bytes());
        v.push(3);
        v.extend_from_slice(&0.5f32.to_le_bytes());
        v.push(40);
        v.extend_from_slice(extra);
        v
    }

    fn ssf_bytes(slots: usize) -> Vec<u8> {
        let mut v = b"SSF V1.1".to_vec();
        v.extend_from_slice(&12u32.to_le_bytes());
        for i in 0..slots {
            let s = if i % 2 == 0 { u32::MAX } else { 987_654 };
            v.extend_from_slice(&s.to_le_bytes());
        }
        v
    }

    #[test]
    fn wav_scan_notes_and_shape() {
        let bytes = pcm_wav(22_050, 44_100);
        let p = parse_audio(Kind::Wav, &bytes, true).unwrap();
        assert!(p.roundtrip_ok && !p.byte_exact);
        assert_eq!(p.notes, ["encoding-pcm", "wrapper-none"]);
        assert!(p.json.contains("\"duration_ms\":1000"), "{}", p.json);
        assert_eq!(wav_duration_ms(&bytes), Some(1000));
        let shape = wav_shape(&bytes).unwrap();
        assert!(shape.contains("wrapper: none\n"), "{shape}");
        assert!(shape.contains("duration_ms: 1000\n"));
        assert!(shape.contains("anomalies: none\n"));
        // A lying header is a note, not a failure.
        let mut lying = bytes.clone();
        lying[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        let p = parse_audio(Kind::Wav, &lying, false).unwrap();
        assert!(p.notes.contains(&"data-length-exceeds-file".to_owned()));
        assert!(parse_audio(Kind::Wav, b"nope", false).is_err());
        assert_eq!(wav_duration_ms(b"nope"), None);
        assert!(wav_shape(b"nope").is_err());
        assert!(parse_audio(Kind::Tlk, &bytes, false).is_err());
    }

    #[test]
    fn lip_scan_round_trips_and_notes_oddities() {
        let p = parse_audio(Kind::Lip, &lip_bytes(&[]), true).unwrap();
        assert!(p.byte_exact && p.roundtrip_ok);
        // Its last key is not at the length, so the original game would play no mouth.
        assert_eq!(p.notes, ["rejected:last-not-at-end", "unknown-shape"]);
        assert_eq!(
            p.json,
            "{\"format\":\"lip\",\"length_ms\":1000,\"keyframes\":2}"
        );
        let p = parse_audio(Kind::Lip, &lip_bytes(&[1]), false).unwrap();
        assert!(p.byte_exact);
        assert!(p.notes.contains(&"trailing-bytes".to_owned()));
        let shape = lip_shape(&lip_bytes(&[])).unwrap();
        assert!(shape.contains("keyframes: 2\n") && shape.contains("  3: 1\n"));
        assert!(shape.contains("  16+: 1\n") && shape.contains("unknown_shapes: 1\n"));
        assert!(parse_audio(Kind::Lip, b"junk", false).is_err());
        assert!(lip_shape(b"junk").is_err());
    }

    #[test]
    fn ssf_scan_round_trips_and_counts() {
        let p = parse_audio(Kind::Ssf, &ssf_bytes(28), true).unwrap();
        assert!(p.byte_exact && p.roundtrip_ok && p.notes.is_empty());
        assert_eq!(p.json, "{\"format\":\"ssf\",\"slots\":28,\"set\":14}");
        let p = parse_audio(Kind::Ssf, &ssf_bytes(40), false).unwrap();
        assert_eq!(p.notes, ["extra-slots-set", "slots-40"]);
        let shape = ssf_shape(&ssf_bytes(28)).unwrap();
        assert!(shape.contains("slots: 28\n") && shape.contains("slots_set: 14\n"));
        assert!(
            !shape.contains("987654"),
            "no strref values are printed: {shape}"
        );
        assert!(parse_audio(Kind::Ssf, b"junk", false).is_err());
        assert!(ssf_shape(b"junk").is_err());
    }
}
