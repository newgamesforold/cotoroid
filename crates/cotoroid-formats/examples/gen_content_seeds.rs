// SPDX-License-Identifier: GPL-3.0-or-later

//! Generate fuzz seed corpora for the `dlg`, `jrl`, `wav`, `lip` and `ssf`
//! fuzz targets.
//!
//! ```text
//! cargo run -p cotoroid-formats --example gen_content_seeds -- <fuzz-corpus-root>
//! ```
//!
//! Writes `<root>/dlg/`, `<root>/jrl/`, `<root>/wav/`, `<root>/lip/` and
//! `<root>/ssf/`: a few valid synthetic files, each also truncated at a few
//! lengths and with deterministic single-byte mutations.
//!
//! Everything is built from code. No game content is read.

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::gff::{LocString, ResRef};
use cotoroid_formats::jrl::{Jrl, JrlCategory, JrlEntry};
use cotoroid_formats::lip::{Lip, LipKeyframe};
use cotoroid_formats::ssf::Ssf;

fn text(strref: u32) -> Option<LocString> {
    Some(LocString {
        strref: Some(strref),
        substrings: Vec::new(),
    })
}

fn link(index: u32, active: &str) -> DlgLink {
    DlgLink {
        index: Some(index),
        active: Some(ResRef::new(active)),
        is_child: Some(0),
        ..DlgLink::default()
    }
}

fn dlg_seed() -> Vec<u8> {
    let mut d = Dlg::default();
    d.header.end_conversation = Some(ResRef::new("seed_end"));
    d.header.skippable = Some(1);
    d.starting.push(link(0, "seed_cond"));
    d.entries.push(DlgNode {
        text: text(10),
        vo_resref: Some(ResRef::new("seed_vo")),
        quest: Some("seed".into()),
        quest_entry: Some(1),
        reply_links: Some(vec![link(0, ""), link(9, "")]),
        ..DlgNode::default()
    });
    d.replies.push(DlgNode {
        text: text(11),
        entry_links: Some(vec![link(0, "")]),
        ..DlgNode::default()
    });
    d.to_bytes().unwrap_or_default()
}

fn jrl_seed() -> Vec<u8> {
    let j = Jrl {
        categories: vec![JrlCategory {
            tag: Some("seed".into()),
            entries: vec![
                JrlEntry {
                    id: Some(1),
                    end: Some(0),
                    ..JrlEntry::default()
                },
                JrlEntry {
                    id: Some(2),
                    end: Some(1),
                    ..JrlEntry::default()
                },
            ],
            ..JrlCategory::default()
        }],
        ..Jrl::default()
    };
    j.to_bytes().unwrap_or_default()
}

fn lip_seed() -> Vec<u8> {
    let l = Lip {
        length: 1.5,
        keyframes: (0..6)
            .map(|i| LipKeyframe {
                time: i as f32 * 0.25,
                shape: (i % 16) as u8,
            })
            .collect(),
        trailing: Vec::new(),
    };
    l.to_bytes().unwrap_or_default()
}

fn ssf_seed() -> Vec<u8> {
    let mut s = Ssf::new_empty();
    s.slots[0] = 1234;
    s.slots[5] = 99;
    s.to_bytes().unwrap_or_default()
}

/// A plain PCM header and a short payload.
fn pcm_wav_seed(ms: u32, with_fact: bool) -> Vec<u8> {
    let data_len = 16 * ms;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&8000u32.to_le_bytes());
    b.extend_from_slice(&16000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    if with_fact {
        b.extend_from_slice(b"fact");
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&(8 * ms).to_le_bytes());
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    b.resize(b.len() + data_len as usize, 0);
    b
}

/// An IMA ADPCM header (4 bits per sample, 512-byte blocks).
fn ima_wav_seed() -> Vec<u8> {
    let data_len = 2048u32;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(52 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&20u32.to_le_bytes());
    b.extend_from_slice(&0x11u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&22050u32.to_le_bytes());
    b.extend_from_slice(&11100u32.to_le_bytes());
    b.extend_from_slice(&512u16.to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&1017u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    b.resize(b.len() + data_len as usize, 0);
    b
}

/// A seed, its truncations and a few deterministic mutations.
fn variants(seed: &[u8]) -> Vec<Vec<u8>> {
    let mut out = vec![seed.to_vec()];
    for cut in [0, 1, 4, 8, 12, 16, 20, 32, 44, 56, 64] {
        if cut < seed.len() {
            out.push(seed[..cut].to_vec());
        }
    }
    // A deterministic spread of single-byte changes: no RNG, so the output is
    // the same every time.
    let step = (seed.len() / 24).max(1);
    for (n, at) in (0..seed.len()).step_by(step).enumerate() {
        let mut m = seed.to_vec();
        m[at] = match n % 3 {
            0 => 0xFF,
            1 => 0x00,
            _ => m[at].wrapping_add(1),
        };
        out.push(m);
    }
    out
}

fn write_all(root: &Path, name: &str, seeds: &[Vec<u8>]) -> std::io::Result<usize> {
    let dir = root.join(name);
    fs::create_dir_all(&dir)?;
    let mut n = 0;
    for seed in seeds {
        for (i, v) in variants(seed).iter().enumerate() {
            fs::write(dir.join(format!("seed-{n:03}-{i:03}")), v)?;
            n += 1;
        }
    }
    Ok(n)
}

fn main() -> std::io::Result<()> {
    let root: PathBuf = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("fuzz/corpus"));
    let sets: [(&str, Vec<Vec<u8>>); 5] = [
        ("dlg", vec![dlg_seed()]),
        ("jrl", vec![jrl_seed()]),
        ("lip", vec![lip_seed()]),
        ("ssf", vec![ssf_seed()]),
        (
            "wav",
            vec![
                pcm_wav_seed(100, false),
                pcm_wav_seed(40, true),
                ima_wav_seed(),
            ],
        ),
    ];
    for (name, seeds) in &sets {
        let n = write_all(&root, name, seeds)?;
        println!("{name}: {n} files");
    }
    Ok(())
}
