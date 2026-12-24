// SPDX-License-Identifier: GPL-3.0-or-later

//! Real Godot audio-path smoke test using a temporary synthetic module and WAV.
//! The default headless Dummy driver still checks event delivery and player
//! state; when a mixing driver is available, an AudioEffectCapture verifies
//! non-zero samples from the SFX bus.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn repo_dir() -> PathBuf {
    crate_dir()
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn project_dir() -> PathBuf {
    repo_dir().join("frontends").join("godot")
}

fn run(cmd: &mut Command, timeout: Duration) -> (Option<i32>, String) {
    let out = common::run(cmd, timeout);
    (out.status, out.text)
}

fn wav_bytes(frequency_hz: f64) -> Vec<u8> {
    let sample_rate = 48_000_u32;
    // Keep clips comfortably alive beyond startup and the capture window.
    let frames = sample_rate * 2;
    let data_len = frames * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    let half_period = (f64::from(sample_rate) / (frequency_hz * 2.0)).round() as u32;
    for frame in 0..frames {
        let sample = if frame % (half_period * 2) < half_period {
            12_000_i16
        } else {
            -12_000_i16
        };
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

fn write_fixture(root: &Path) -> (PathBuf, PathBuf) {
    use cotoroid_assets::model::{ModelOptions, convert_model};
    use cotoroid_core::synthetic::{OBJECT_MODELS, ROOM_MODELS, module_files};
    use cotoroid_formats::mdl::Mdl;

    let content = root.join("content");
    let cache = root.join("cache");
    std::fs::create_dir_all(&content).expect("content");
    std::fs::create_dir_all(cache.join("models")).expect("models cache");
    let files: std::collections::BTreeMap<String, Vec<u8>> = module_files().into_iter().collect();
    for (name, bytes) in &files {
        std::fs::write(content.join(name), bytes).expect("module file");
    }
    // Small, hand-written tables let the smoke exercise area track changes
    // without depending on installed game content.
    std::fs::write(
        content.join("ambientmusic.2da"),
        b"2DA V2.0\n\nresource\n0 ****\n1 ****\n2 ****\n3 ****\n4 tone\n5 ****\n6 tone\n",
    )
    .expect("synthetic music table");
    std::fs::write(
        content.join("ambientsound.2da"),
        b"2DA V2.0\n\nresource\n0 ****\n1 ****\n2 ****\n3 ****\n4 ****\n5 ****\n6 ****\n7 tone\n8 tone\n",
    )
    .expect("synthetic ambient table");
    // Door and placeable sounds: genericdoors/placeables name a placeableobjsnds row.
    std::fs::write(
        content.join("genericdoors.2da"),
        b"2DA V2.0

label modelname soundapptype
0 syn syn_md 1
",
    )
    .expect("synthetic door table");
    std::fs::write(
        content.join("placeables.2da"),
        b"2DA V2.0

label modelname soundapptype
0 syn syn_mp 0
1 missing syn_nomodel ****
",
    )
    .expect("synthetic placeable table");
    std::fs::write(
        content.join("placeableobjsnds.2da"),
        b"2DA V2.0

label armortype opened closed destroyed used locked
0 box x tone voice_a **** voice_b tone
1 door x voice_a voice_b **** **** tone
",
    )
    .expect("synthetic object sound table");
    // Effect sounds: the impact of a burst, a timed beam's loop and end, a silent row.
    std::fs::write(
        content.join("visualeffects.2da"),
        b"2DA V2.0

label type_fd imp_root_m_node soundimpact soundduration soundcessastion
3003 boom F **** tone **** ****
2026 beam F **** **** voice_a voice_b
1001 quiet F **** **** **** ****
",
    )
    .expect("synthetic effects table");
    write_voice_fixture(&content);
    std::fs::write(
        content.join("guisounds.2da"),
        b"2DA V2.0

label soundresref
0 Clicked_Default tone
1 Entered_Default voice_a
2 Fullscreen_Panel_Added voice_b
3 Fullscreen_Panel_Removed ****
4 Checkbox_Check voice_b
",
    )
    .expect("gui sounds table");
    std::fs::write(content.join("tone.wav"), wav_bytes(440.0)).expect("tone wav");
    std::fs::write(content.join("voice_a.wav"), wav_bytes(523.25)).expect("voice a wav");
    std::fs::write(content.join("voice_b.wav"), wav_bytes(659.25)).expect("voice b wav");
    let mut models = serde_json::Map::new();
    for name in ROOM_MODELS.iter().chain(OBJECT_MODELS.iter()) {
        let parsed = Mdl::parse(
            &files[&format!("{name}.mdl")],
            &files[&format!("{name}.mdx")],
        )
        .expect("model parses");
        let out = convert_model(&parsed, &ModelOptions::default()).expect("model conversion");
        let rel = format!("models/{name}.glb");
        std::fs::write(cache.join(&rel), out.glb).expect("converted model");
        models.insert((*name).to_owned(), serde_json::json!({"file": rel}));
    }
    let index = serde_json::json!({"format": "cotoroid-asset-cache-index/1", "models": models});
    std::fs::write(
        cache.join("index.json"),
        serde_json::to_vec(&index).expect("index json"),
    )
    .expect("index");
    (content, cache)
}

#[test]
fn godot_audio_events_play_and_mix() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let project = project_dir();

    let root = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_fixture(root.path());
    let mut command = common::godot_command(godot);
    command.args(["--headless"]);
    if let Some(driver) = std::env::var_os("COTOROID_AUDIO_DRIVER") {
        command.args(["--audio-driver"]).arg(driver);
    } else if cfg!(target_os = "windows") {
        command.args(["--audio-driver", "WASAPI"]);
    }
    command
        .arg("--path")
        .arg(&project)
        .arg("res://smoke/audio_smoke.tscn")
        .arg("--")
        .arg(format!("--content={}", content.display()))
        .arg(format!("--cache={}", cache.display()))
        .arg("--module=synthetic");
    let (status, output) = run(&mut command, Duration::from_secs(180));
    println!("{output}");
    assert_eq!(status, Some(0), "Godot audio smoke failed:\n{output}");
    assert!(
        output.contains("AUDIO_SMOKE_OK"),
        "smoke assertions did not complete:\n{output}"
    );
    if output.contains("AUDIO_MIX_SKIPPED: Dummy") {
        eprintln!("SKIPPED: audio capture assertions (Godot selected the Dummy driver)");
    } else {
        assert!(
            output.contains("AUDIO_MIX_OK"),
            "non-Dummy audio driver did not verify bus capture:\n{output}"
        );
    }
}

/// A creature voice: the synthetic creature `syn_c` names row 1 of a
/// hand-written `soundset.2da`, whose SSF points at hand-written talk-table
/// entries that carry the three tone WAVs. `prioritygroups.2da` caps the
/// non-player chat group at two voices at once and the player group at one.
fn write_voice_fixture(content: &Path) {
    use cotoroid_formats::gff::{FileType, Gff, LocString, ResRef as GffResRef, Value};
    use cotoroid_formats::resref::ResRef16;
    use cotoroid_formats::ssf::Ssf;
    use cotoroid_formats::tlk::{Tlk, TlkRecord};

    let mut utc = Gff::new(FileType(*b"UTC "));
    utc.root.id = u32::MAX;
    utc.root
        .push("TemplateResRef", Value::ResRef(GffResRef::new("syn_c")));
    utc.root
        .push("Tag", Value::ExoString("SYN_CREATURE".to_owned()));
    utc.root.push(
        "FirstName",
        Value::LocString(LocString {
            strref: Some(3),
            substrings: Vec::new(),
        }),
    );
    utc.root.push("Appearance_Type", Value::Word(0));
    utc.root.push("SoundSetFile", Value::Word(1));
    // 40 hit points, so a quarter is 10.
    utc.root.push("HitPoints", Value::Short(40));
    utc.root.push("CurrentHitPoints", Value::Short(40));
    utc.root.push("MaxHitPoints", Value::Short(40));
    std::fs::write(content.join("syn_c.utc"), utc.to_bytes().expect("utc")).expect("utc file");

    std::fs::write(
        content.join("soundset.2da"),
        b"2DA V2.0\n\nlabel resref gender type\n0 None **** **** ****\n1 Syn syn_voice 0 ****\n2 Player_F p_playerfw 1 ****\n3 Player_M p_playermw 0 ****\n",
    )
    .expect("soundset table");

    // Slots (SLOT_NAMES order): 0 battle_cry_1, 9 attack_grunt_1, 12 pain_grunt_1, 15 dead,
    // 6 select_1, 24 unlock_success, 16 critical_hit, 14 low_health. StrRefs 1..=8 carry the sounds.
    let mut ssf = Ssf::new_empty();
    for (slot, strref) in [
        (0, 1),
        (9, 2),
        (12, 3),
        (15, 4),
        (6, 5),
        (24, 6),
        (16, 7),
        (14, 8),
    ] {
        ssf.slots[slot] = strref;
    }
    std::fs::write(content.join("syn_voice.ssf"), ssf.to_bytes().expect("ssf")).expect("ssf file");

    // The created player's sets: one line each, different per gender.
    for (name, strref) in [("p_playerfw.ssf", 3), ("p_playermw.ssf", 2)] {
        let mut ssf = Ssf::new_empty();
        ssf.slots[12] = strref; // pain_grunt_1
        std::fs::write(content.join(name), ssf.to_bytes().expect("ssf")).expect("ssf file");
    }

    let mut tlk = Tlk::new(0);
    for sound in [
        "", "tone", "voice_a", "voice_b", "tone", "voice_a", "voice_b", "tone", "voice_a",
    ] {
        let mut record = TlkRecord::with_text("x").expect("text");
        if !sound.is_empty() {
            record = record.with_sound(ResRef16::new(sound).expect("resref"));
        }
        tlk.entries.push(record);
    }
    std::fs::write(content.join("dialog.tlk"), tlk.to_bytes().expect("tlk")).expect("tlk file");

    // Rows 0..=17: label priority volume maxplaying interrupt playbackvariance.
    let mut groups =
        String::from("2DA V2.0\n\nlabel priority volume maxplaying interrupt playbackvariance\n");
    for row in 0..=17 {
        let (max, interrupt) = match row {
            8 => (1, 1),
            // Rows 16 and 17 carry the non-party creature voices; the smoke speaker is one.
            9 | 16 | 17 => (2, 0),
            _ => (5, 0),
        };
        groups.push_str(&format!("{row} G{row} {row} 90 {max} {interrupt} 0\n"));
    }
    std::fs::write(content.join("prioritygroups.2da"), groups).expect("priority groups");
}

/// The sound gaps: the synthetic area gets three rooms with an
/// `EnvAudio` each (hallway, forest, and 88, which is not an EAX environment), and two DLGs, one
/// with an `AmbientTrack` of the tone WAV and one without. Hand-written; no game content.
fn write_gaps_fixture(content: &Path) {
    use cotoroid_formats::gff::{FileType, Gff, ResRef as GffResRef, Struct, Value};

    let are_path = content.join("syn_area.are");
    let mut are = Gff::parse(&std::fs::read(&are_path).expect("area file")).expect("area gff");
    let rooms = [("syn_r0", 12), ("syn_r1", 15), ("syn_r2", 88)]
        .into_iter()
        .map(|(name, env)| {
            let mut room = Struct::default();
            room.push("RoomName", Value::ExoString(name.to_owned()));
            room.push("EnvAudio", Value::Int(env));
            room
        })
        .collect();
    are.root.push("Rooms", Value::List(rooms));
    std::fs::write(&are_path, are.to_bytes().expect("area bytes")).expect("area file");

    for (name, track) in [
        ("syn_talk", Some("tone")),
        ("syn_lost", Some("no_such_music")),
        ("syn_quiet", None),
    ] {
        let mut dlg = Gff::new(FileType(*b"DLG "));
        dlg.root.push("Skippable", Value::Byte(1));
        if let Some(track) = track {
            dlg.root
                .push("AmbientTrack", Value::ResRef(GffResRef::new(track)));
        }
        std::fs::write(
            content.join(format!("{name}.dlg")),
            dlg.to_bytes().expect("dlg bytes"),
        )
        .expect("dlg file");
    }
}

#[test]
fn godot_audio_gaps_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let project = project_dir();

    let root = tempfile::tempdir().expect("tempdir");
    let (content, cache) = write_fixture(root.path());
    write_gaps_fixture(&content);
    let mut command = common::godot_command(godot);
    command.args(["--headless"]);
    if let Some(driver) = std::env::var_os("COTOROID_AUDIO_DRIVER") {
        command.args(["--audio-driver"]).arg(driver);
    }
    command
        .arg("--path")
        .arg(&project)
        .arg("res://smoke/audio_gaps_smoke.tscn")
        .arg("--")
        .arg(format!("--content={}", content.display()))
        .arg(format!("--cache={}", cache.display()))
        .arg("--module=synthetic");
    let (status, output) = run(&mut command, Duration::from_secs(180));
    println!("{output}");
    assert_eq!(status, Some(0), "Godot audio gaps smoke failed:\n{output}");
    assert!(
        output.contains("AUDIO_GAPS_SMOKE_OK"),
        "smoke assertions did not complete:\n{output}"
    );
}
