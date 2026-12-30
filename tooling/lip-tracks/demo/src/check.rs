// SPDX-License-Identifier: GPL-3.0-or-later
// Measures `cotoroid_frontend::speech` on an installed game. Counts and times only; no text is printed.
// lipdemo check <k1|k2> <work folder> [config]
// <k1|k2>/texts.tsv (`../texts.py`) has the voices and their subtitles, <k1|k2>/movement.tsv the bones as Python makes them.
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use cotoroid_frontend::session::ProfileSession;
use cotoroid_frontend::speech::mouths::{self, Mouths};
use cotoroid_frontend::speech::{Speech, head};
use siloxide::prelude::*;

const RATE: u32 = 24_000;

fn say(what: &str, mut all: Vec<f32>) {
    all.sort_by(f32::total_cmp);
    let at = |share: f32| {
        all.get(((all.len() as f32 - 1.0) * share).round() as usize)
            .copied()
            .unwrap_or(f32::NAN)
    };
    println!(
        "  {what}: {} of them; at 0, 5, 50, 95, 100 %: {:.3} {:.3} {:.3} {:.3} {:.3}",
        all.len(),
        at(0.0),
        at(0.05),
        at(0.5),
        at(0.95),
        at(1.0)
    );
}

/// The sound of a voice, and its key in `mouths.bin`.
fn samples(session: &mut ProfileSession, name: &str) -> Option<(Vec<f32>, u64)> {
    let (provider, bytes) = session.audio.resolve(name).ok()??;
    let asset = session.audio_cache.prepare(name, &provider, &bytes).ok()?;
    let sound = Sound::from_bytes(std::fs::read(asset.path).ok()?).ok()?;
    let (audio, mut out) = Audio::offline(RATE);
    let _voice = audio.play(&sound);
    let samples = out
        .render((sound.duration() * f64::from(RATE)) as usize)
        .iter()
        .map(|frame| f32::midpoint(frame[0], frame[1]))
        .collect();
    Some((samples, mouths::key(&asset.source_sha256)?))
}

pub fn run(mut session: ProfileSession, own_head: &str, work: &Path) -> Result<(), BoxError> {
    // Heads.
    let clock = Instant::now();
    let (mut fits, mut nones) = (0, Vec::new());
    for (name, file) in &session.models {
        if head(file).is_some() {
            fits += 1;
        } else {
            nones.push((
                name.clone(),
                std::fs::read(file)?.windows(7).any(|own| own == b"f_llm_g"),
            ));
        }
    }
    println!(
        "heads: {fits} have a mouth, {} not; {:.1} ms each",
        nones.len(),
        clock.elapsed().as_secs_f32() * 1000.0 / (fits + nones.len()) as f32
    );
    println!(
        "  with the bones but no mouth: {:?}",
        nones
            .iter()
            .filter(|(_, has)| *has)
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    );
    let own = head(session.models.get(own_head).ok_or("no head")?).ok_or("no mouth")?;

    // Voices.
    let texts = std::fs::read_to_string(work.join("texts.tsv"))?;
    let (mut normal, mut many, mut took) = (Vec::new(), Vec::new(), Vec::new());
    let mut lines = BTreeMap::new();
    let shipped = Mouths::open(&work.join("..").join(mouths::FILE)).ok();
    let (mut finds, mut apart, mut unknown, mut others) = (Vec::new(), Vec::new(), 0, 0);
    for row in texts.lines() {
        let mut parts = row.splitn(3, '\t');
        let (Some(name), Some(count), Some(text)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let Some((samples, key)) = samples(&mut session, name) else {
            continue;
        };
        if let Some(shipped) = shipped.as_ref().filter(|_| count != "many") {
            let clock = Instant::now();
            let row = shipped.row(key);
            finds.push(1000.0 * clock.elapsed().as_secs_f32());
            let live = Speech::new(text, &samples, RATE).map_or_else(Vec::new, |own| own.rows());
            match row {
                None => unknown += 1,
                Some((rows, _)) if rows.len() != live.len() => others += 1,
                Some((rows, _)) => apart.extend(
                    rows.iter()
                        .flatten()
                        .zip(live.iter().flatten())
                        .map(|(a, b)| (a - b).abs()),
                ),
            }
        }
        if count == "own" {
            lines.insert(name.to_owned(), (text.to_owned(), samples));
            continue;
        }
        let clock = Instant::now();
        let margin = Speech::margin(text, &samples, RATE);
        took.push(1000.0 * clock.elapsed().as_secs_f32());
        let Some(margin) = margin else { continue };
        if count == "1" {
            normal.push(margin);
        } else {
            many.push(margin);
        }
    }
    for limit in [0.25, 0.5, 0.75, 1.0, 1.25, 1.5] {
        println!(
            "  under {limit}: {} of {} usual voices, {} of {} with many texts",
            normal.iter().filter(|own| **own < limit).count(),
            normal.len(),
            many.iter().filter(|own| **own < limit).count(),
            many.len()
        );
    }
    say("margin of usual voices", normal);
    say("margin of voices with many texts", many);
    say("ms for a voice", took);
    if shipped.is_some() {
        println!("  mouths.bin: {unknown} voices are not in it, {others} are otherwise than here");
        say("ms to look a voice up", finds);
        say("its curves against those made here", apart);
    }

    // The same bones as in Python?
    let (mut off, mut missing) = (BTreeMap::<String, Vec<f32>>::new(), 0);
    let made = std::fs::read_to_string(work.join("movement.tsv"))?;
    let mut speeches = BTreeMap::new();
    for (name, (text, samples)) in &lines {
        speeches.insert(name.clone(), Speech::new(text, samples, RATE));
    }
    for row in made.lines() {
        let parts: Vec<&str> = row.split('\t').collect();
        let [name, "0", bone, path, values] = parts[..] else {
            continue;
        };
        let Some(speech) = speeches.get(name) else {
            continue;
        };
        let Some(speech) = speech else {
            missing += 1;
            continue;
        };
        for (at, value) in values.split('|').enumerate().step_by(3) {
            let value: Vec<f32> = value
                .split(',')
                .filter_map(|own| own.parse().ok())
                .collect();
            // The curves without the lead.
            let pose = speech.pose(&own, at as f32 / 60.0 - 0.05);
            let Some(pose) = pose.iter().find(|own| &*own.bone == bone) else {
                continue;
            };
            let apart = if path == "rotation" {
                2.0 * (pose.turn.unwrap_or_default()[0] - value[0])
                    .abs()
                    .to_degrees()
            } else {
                pose.place
                    .unwrap_or_default()
                    .iter()
                    .zip(&value)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum::<f32>()
                    .sqrt()
                    * 1000.0
            };
            off.entry(bone.to_owned()).or_default().push(apart);
        }
    }
    println!(
        "against Python (mm, degrees for the jaw), {} lines, {missing} missing rows",
        lines.len()
    );
    for (bone, own) in off {
        say(&bone, own);
    }
    Ok(())
}
