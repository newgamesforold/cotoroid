// SPDX-License-Identifier: GPL-3.0-or-later
// Works out the mouth for every voiced line of the installed games. Counts only; no text is printed.
// lipdemo bake <folder> [config ...] [--sounds <folder>]
// Writes <folder>/mouths.bin (`cotoroid_frontend::speech::mouths`). All profiles of all configs go into one file, and a
// voice that several have is there once. A modded profile counts with the mods that its config has applied. The sounds
// of `--sounds` are the other versions of a mod's lines, those of options not chosen: each has the text of its name.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use cotoroid_core::dialogue::library::load_dialogue;
use cotoroid_core::dialogue::library::voice_name;
use cotoroid_core::dialogue::text::{TalkTable, resolve};
use cotoroid_frontend::session::resolve_config;
use cotoroid_frontend::speech::{Speech, mouths};
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType, StackOptions};
use cotoroid_siloxide::people::lips::pauses_of;
use siloxide::prelude::*;

const PROFILES: [&str; 6] = [
    "k1-vanilla",
    "k1-patched",
    "k1-modded",
    "k2-vanilla",
    "k2-patched",
    "k2-modded",
];
const RATE: u32 = 24_000;
/// A voice with more texts than this is alien speech, and only so many are tried.
const TEXTS: usize = 6;

type Texts = BTreeMap<String, BTreeSet<String>>;

fn read(manager: &ResourceManager, name: &str, kind: ResourceType) -> Option<Vec<u8>> {
    let key = ResourceKey::new(ResRef::new(name).ok()?, kind);
    Some(manager.resolve(&key).ok()??.bytes)
}

fn talks(
    manager: &ResourceManager,
    table: &TalkTable,
    texts: &mut Texts,
) -> Result<usize, BoxError> {
    let names = manager.names_of(ResourceType::Dlg)?;
    for name in &names {
        let name = name.to_string();
        let Some(bytes) = read(manager, &name, ResourceType::Dlg) else {
            continue;
        };
        let mut tables = |own: &str| read(manager, own, ResourceType::TwoDa);
        let Some(own) = load_dialogue(&name, &bytes, &mut |_| None, &mut tables) else {
            continue;
        };
        for node in &own.dlg.entries {
            // A conversation of a patch or a mod often holds its text itself.
            let text = resolve(Some(table), node.text.as_ref(), &[], None);
            if let (Some(voice), Some(text)) = (voice_name(node), text) {
                texts
                    .entry(voice)
                    .or_default()
                    .insert(text.trim().to_owned());
            }
        }
    }
    Ok(names.len())
}

/// The sounds in `folder` and below, by name.
fn loose(folder: &Path, sounds: &mut Vec<(String, Vec<u8>)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            loose(&path, sounds)?;
        } else if let Some(name) = path.file_stem().and_then(|name| name.to_str()) {
            sounds.push((name.to_ascii_lowercase(), std::fs::read(&path)?));
        }
    }
    Ok(())
}

/// The mouth of a voice, or its pauses.
fn work(bytes: &[u8], texts: &BTreeSet<String>) -> Option<mouths::Row> {
    let (sound, _) = cotoroid_assets::audio::convert_audio(bytes).ok()?;
    let sound = Sound::from_bytes(sound).ok()?;
    let (audio, mut out) = Audio::offline(RATE);
    let _voice = audio.play(&sound);
    let samples: Vec<f32> = out
        .render((sound.duration() * f64::from(RATE)) as usize)
        .iter()
        .map(|frame| f32::midpoint(frame[0], frame[1]))
        .collect();
    let mut best = texts
        .iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>();
    if best.len() > 1 {
        best.truncate(TEXTS);
        let margin = |text: &&String| Speech::margin(text, &samples, RATE).unwrap_or(-9.0);
        best.sort_by_cached_key(|text| (-1000.0 * margin(text)) as i64);
    }
    let speech = best
        .first()
        .and_then(|text| Speech::new(text, &samples, RATE));
    Some(match speech {
        Some(speech) => (speech.rows(), Vec::new()),
        None => (Vec::new(), pauses_of(&sound)),
    })
}

type Voices = BTreeMap<u64, (Vec<u8>, BTreeSet<String>)>;

fn add(all: &mut Voices, bytes: Vec<u8>, texts: BTreeSet<String>) -> Result<(), BoxError> {
    let key = mouths::key(&cotoroid_assets::sha256_hex(&bytes)).ok_or("no key")?;
    all.entry(key)
        .or_insert_with(|| (bytes, BTreeSet::new()))
        .1
        .extend(texts);
    Ok(())
}

/// Adds the voices of all profiles of `config`, and what they say to `said`.
fn voices(config: Option<&Path>, all: &mut Voices, said: &mut Texts) -> Result<(), BoxError> {
    for profile in PROFILES {
        let clock = Instant::now();
        let content = resolve_config(config, Path::new("."), profile)?.active_profile();
        let table = match content.talk_table_bytes() {
            Ok(table) => table.ok_or("no dialog.tlk")?,
            Err(e) if profile.ends_with("modded") => {
                println!("{profile}: left out, {e}");
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let table = TalkTable::parse(table)?;
        let (mut manager, _) = ResourceManager::open_profile(&content, StackOptions::default())?;
        let mut texts = Texts::new();
        for at in 0..u32::try_from(table.len())? {
            if let (Some(voice), Some(text)) = (table.sound_resref(at), table.text(at)) {
                texts
                    .entry(voice)
                    .or_default()
                    .insert(text.trim().to_owned());
            }
        }
        let mut count = talks(&manager, &table, &mut texts)?;
        for module in manager.module_names()? {
            if manager.set_module_by_name(Some(&module)).is_ok() {
                count += talks(&manager, &table, &mut texts)?;
            }
        }
        manager.set_module_by_name(None)?;
        let before = all.len();
        let mut found = 0;
        for (voice, texts) in texts {
            let kinds = ResourceType::AUDIO.into_iter();
            let Some(bytes) = kinds.filter_map(|kind| read(&manager, &voice, kind)).next() else {
                continue;
            };
            found += 1;
            said.entry(voice).or_default().extend(texts.iter().cloned());
            add(all, bytes, texts)?;
        }
        println!(
            "{profile}: {count} conversations, {found} voices with a text, {} new; {:.0} s",
            all.len() - before,
            clock.elapsed().as_secs_f32()
        );
    }
    Ok(())
}

pub fn run(folder: &Path, options: &[String]) -> Result<(), BoxError> {
    let (mut all, mut said) = (Voices::new(), Texts::new());
    let (mut configs, mut sounds) = (Vec::new(), Vec::new());
    let mut options = options.iter();
    while let Some(option) = options.next() {
        if option == "--sounds" {
            loose(Path::new(options.next().ok_or("no folder")?), &mut sounds)?;
        } else {
            configs.push(Path::new(option));
        }
    }
    if configs.is_empty() {
        voices(None, &mut all, &mut said)?;
    }
    for config in configs {
        voices(Some(config), &mut all, &mut said)?;
    }
    let (before, count) = (all.len(), sounds.len());
    for (name, bytes) in sounds {
        if let Some(texts) = said.get(&name) {
            add(&mut all, bytes, texts.clone())?;
        }
    }
    println!("{count} loose sounds, {} new voices", all.len() - before);

    let clock = Instant::now();
    let all: Vec<_> = all.into_iter().collect();
    let next = AtomicUsize::new(0);
    let made = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                while let Some((key, (bytes, texts))) =
                    all.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let own = work(bytes, texts);
                    made.lock().expect("no panic").insert(*key, own);
                }
            });
        }
    });
    let made: BTreeMap<u64, Option<mouths::Row>> = made.into_inner()?;
    let count = made.len();
    let made: BTreeMap<u64, mouths::Row> = made
        .into_iter()
        .filter_map(|(key, own)| Some((key, own?)))
        .collect();
    let said = made.values().filter(|(rows, _)| !rows.is_empty()).count();
    let frames: usize = made.values().map(|(rows, _)| rows.len()).sum();
    let bytes = mouths::write(&made)?;
    println!(
        "{said} voices say their text, {:.1} h; {} do not; {} are no sound; {:.1} MB; {:.0} s",
        frames as f32 / 60.0 / 3600.0,
        made.len() - said,
        count - made.len(),
        bytes.len() as f32 / 1e6,
        clock.elapsed().as_secs_f32()
    );
    std::fs::write(folder.join("mouths.bin"), bytes)?;
    Ok(())
}
