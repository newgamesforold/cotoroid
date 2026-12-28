// SPDX-License-Identifier: GPL-3.0-or-later

//! `saves load <save-dir|save-id>`, `saves load --all` and
//! `module run --from-save`: a world started from an original save
//! (ADR-0021, `specs/saves.md` section 12).
//!
//! * `saves load <save>` starts the world and prints the load report: the
//!   run-header start line, where the objects and the player came from,
//!   what each overlay applied, and every category the save carries that is
//!   not applied yet, as counts.
//! * `saves load --all` does the same for every save of the index and
//!   prints only how many start, how many are refused, and why.
//! * `module run --from-save <save>` runs the started world like
//!   `module run` runs a content start.
//!
//! A save is named by its folder or by its index id (`saves.json` `id`, or
//! a prefix of at least 8 hex digits of its content hash). Output is counts,
//! ids, codes and hashes; never a value, name or text from the save.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::Args;
use cotoroid_core::saveload::{ModuleStateSource, SaveLoadReport, VitalityCheck, VitalityRole};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, LoadedModule, PlayerSpec, SaveLoaded, load_from_save};
use cotoroid_resources::{ContentProfile, ResRef, ResolvedConfig, ResourceManager};
use cotoroid_save::{OriginalSave, SaveImage};

use crate::context::{ConfigArgs, load_from_cwd};
use crate::resources_cmd::stack_options;
use crate::saves_index::read_index;

/// Arguments of `saves load`.
#[derive(Debug, Args)]
pub struct LoadArgs {
    /// The save folder, or its index id (or a content-hash prefix of at
    /// least 8 hex digits).
    #[arg(required_unless_present = "all", conflicts_with = "all")]
    save: Option<String>,
    /// Start every save of the index and print counts only.
    #[arg(long)]
    all: bool,
    /// Seed of the world RNG.
    #[arg(long, default_value_t = 0)]
    seed: u64,
    /// Load without running any script (the script overlays are counted).
    #[arg(long)]
    no_scripts: bool,
    /// Read this index instead of `<saves root>/index/saves.json`.
    #[arg(long, value_name = "FILE")]
    index: Option<PathBuf>,
}

/// Why one save did not start: a stable code (`open:...`, `missing:...`,
/// `module-not-in-profile`, `area-not-in-module`, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The code.
    pub code: String,
    /// A message without save content.
    pub message: String,
}

fn options(no_scripts: bool) -> LoadOptions {
    LoadOptions {
        scripts: ScriptConfig {
            mode: if no_scripts {
                ScriptMode::Off
            } else {
                ScriptMode::Fallback
            },
            ..ScriptConfig::default()
        },
    }
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The folder a save argument names: an existing directory, else an index
/// entry whose `id` equals it or whose content hash starts with it (at least
/// 8 hex digits). Paths in the index are relative to the lab root.
///
/// # Errors
///
/// Not a directory and not exactly one index entry.
pub fn resolve_save(
    arg: &str,
    cfg: &ResolvedConfig,
    index: Option<&Path>,
) -> anyhow::Result<PathBuf> {
    let path = index.map_or_else(
        || cfg.saves_root.join("index").join("saves.json"),
        Path::to_path_buf,
    );
    resolve_save_at(arg, &cfg.lab_root, &path)
}

/// [`resolve_save`] with the lab root and the index file given.
///
/// # Errors
///
/// As [`resolve_save`].
pub fn resolve_save_at(arg: &str, lab_root: &Path, path: &Path) -> anyhow::Result<PathBuf> {
    let direct = PathBuf::from(arg);
    if direct.is_dir() {
        return Ok(direct);
    }
    let lower = arg.trim().to_ascii_lowercase();
    if !is_hex(&lower) || lower.len() < 8 {
        bail!("`{arg}` is not a save folder, and not a save id (8 or more hex digits)");
    }
    let idx = read_index(path)?;
    let hits: Vec<_> = idx
        .saves
        .iter()
        .filter(|e| e.id == lower || e.content_hash.starts_with(&lower))
        .collect();
    match hits.as_slice() {
        [one] => Ok(lab_root.join(&one.path)),
        [] => bail!("no save in {} has the id `{arg}`", path.display()),
        many => bail!("`{arg}` matches {} saves; give more digits", many.len()),
    }
}

/// Opens the active profile's resource stack (no module yet).
fn open_profile(cfg: &ResolvedConfig) -> anyhow::Result<(ResourceManager, String, ContentProfile)> {
    let profile = cfg.active_profile();
    let (manager, _report) = ResourceManager::open_profile(&profile, stack_options(None, false)?)
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    Ok((manager, profile.id.to_string(), profile))
}

/// Starts a world from the save folder `dir` on `manager` (whose current
/// module is replaced by the save's `LASTMODULE`).
///
/// # Errors
///
/// A [`Refusal`] with the reason's code.
pub fn try_start(
    manager: &mut ResourceManager,
    dir: &Path,
    seed: u64,
    options: &LoadOptions,
) -> Result<SaveLoaded, Refusal> {
    let refuse = |code: String, message: String| Refusal { code, message };
    let save =
        OriginalSave::open(dir).map_err(|e| refuse(format!("open:{}", e.code()), e.to_string()))?;
    let image = SaveImage::read(&save).map_err(|e| refuse(e.code(), e.to_string()))?;
    cotoroid_core::check_save_game(&image, manager.game())
        .map_err(|e| refuse(e.code(), e.to_string()))?;
    let module = image.info.last_module.clone();
    let name = ResRef::new(&module).map_err(|_| {
        refuse(
            "bad-module-name".into(),
            "LASTMODULE is not a module name".into(),
        )
    })?;
    manager.set_module_by_name(Some(&name)).map_err(|e| {
        refuse(
            "module-not-in-profile".into(),
            format!("module `{module}` cannot be opened in the profile: {e}"),
        )
    })?;
    load_from_save(manager, &image, seed, options).map_err(|e| refuse(e.code(), e.to_string()))
}

/// `module run --from-save`: the started world, the profile id and the
/// install root, after printing the run header and the report summary.
///
/// # Errors
///
/// `--pc-*` flags (the save supplies the player), an unknown save, a
/// refusal.
pub fn start_for_run(
    config_args: &ConfigArgs,
    save: &str,
    player: &PlayerSpec,
    seed: u64,
    options: &LoadOptions,
) -> anyhow::Result<(LoadedModule, String, ContentProfile)> {
    if *player != PlayerSpec::default() {
        bail!(
            "--pc-* cannot be combined with --from-save: the save supplies the player \
             (its class list, sheet, position and appearance; ADR-0021)"
        );
    }
    let loaded = load_from_cwd(config_args)?;
    let dir = resolve_save(save, &loaded.config, None)?;
    let (mut manager, profile, content) = open_profile(&loaded.config)?;
    let mut started = try_start(&mut manager, &dir, seed, options).map_err(|r| {
        anyhow::anyhow!("the save cannot start a world ({}): {}", r.code, r.message)
    })?;
    print!("{}", render_summary(&started));
    // Modules the world goes on to enter come from the same profile; the
    // save's other module archives are not read (ADR-0023 decision 3).
    started
        .loaded
        .world
        .attach_module_source(std::sync::Arc::new(
            cotoroid_core::ManagerModuleSource::new(manager, *options),
        ));
    Ok((started.loaded, profile, content))
}

fn map(m: &BTreeMap<&'static str, usize>) -> String {
    if m.is_empty() {
        return "-".into();
    }
    m.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// The run-header line and a one-line summary of the report.
#[must_use]
pub fn render_summary(started: &SaveLoaded) -> String {
    let r = &started.report;
    format!(
        "{}\nsave start: module {} area {} objects {} player {} globals {} journal {} not applied {} in {} categories\n",
        started.start.header_line(),
        r.module,
        r.area,
        match r.module_state {
            ModuleStateSource::Saved => "saved",
            ModuleStateSource::Absent => "content",
        },
        r.player.source,
        r.globals.status.name(),
        r.journal.status.name(),
        r.not_applied_total(),
        r.not_applied.len(),
    )
}

/// The full load report (counts, ids and codes only).
#[must_use]
pub fn render_report(started: &SaveLoaded) -> String {
    let r: &SaveLoadReport = &started.report;
    let load = &started.loaded.report;
    let mut out = String::new();
    let _ = writeln!(out, "{}", started.start.header_line());
    let _ = writeln!(
        out,
        "save: module {} area {} objects from {}",
        r.module,
        r.area,
        match r.module_state {
            ModuleStateSource::Saved => "the save",
            ModuleStateSource::Absent => "the content (no saved module state)",
        }
    );
    let o = &r.objects;
    let _ = writeln!(out, "objects saved: {}", map(&o.saved));
    let _ = writeln!(
        out,
        "objects content: {}{}",
        map(&o.content),
        if o.content_unreadable {
            " (content GIT unreadable)"
        } else {
            ""
        }
    );
    let _ = writeln!(out, "objects matched: {}", map(&o.matched));
    let _ = writeln!(out, "objects save-only (spawned): {}", map(&o.save_only));
    let _ = writeln!(
        out,
        "objects content-only (not spawned): {}",
        map(&o.content_only)
    );
    let _ = writeln!(out, "objects unreadable (dropped): {}", map(&o.unreadable));
    let _ = writeln!(
        out,
        "objects: inline {}, root fields dropped {}, open changed {}, lock changed {}",
        o.inline, o.fields_dropped, o.open_changed, o.lock_changed
    );
    let _ = writeln!(out, "objects moved: {}", map(&o.moved));
    let _ = writeln!(
        out,
        "entities: {} (templates missing {}, unreadable {})",
        load.entities, load.templates_missing, load.templates_unreadable
    );
    let p = &r.player;
    let classes = p
        .classes
        .iter()
        .map(|(c, l)| format!("{c}:{l}"))
        .collect::<Vec<_>>()
        .join(",");
    let _ = writeln!(
        out,
        "player: from {}, list {}, position from save {}, facing from save {}, appearance from save {}, name from {}, classes [{}], class list differs {}, pifo differs {}",
        p.source,
        p.players_in_list,
        yes(p.position_from_save),
        yes(p.facing_from_save),
        yes(p.appearance_from_save),
        p.name.name(),
        classes,
        yes(p.class_list_differs),
        p.pifo_differs.map_or("-", yes),
    );
    let g = &r.globals;
    let _ = writeln!(
        out,
        "globals: {}, booleans {}, numbers {}, strings {}, undeclared {}, unnamed {}, defaults kept {}",
        g.status.name(),
        g.booleans,
        g.numbers,
        g.strings,
        map(&g.undeclared),
        g.unnamed,
        g.defaults_kept
    );
    let j = &r.journal;
    let _ = writeln!(
        out,
        "journal: {}, applied {}, empty ids {}, repeated {}",
        j.status.name(),
        j.applied,
        j.empty_ids,
        j.repeated
    );
    let _ = writeln!(
        out,
        "party: {}, members {} (built {}, unbuilt {}), available npcs {} (slots applied {}), leader {}, solo {}, gold and xp {}",
        r.party.status.name(),
        r.party.members,
        r.party.spawned,
        r.party.unbuilt,
        r.party.available_npcs,
        r.party.slots_applied,
        yes(r.party.leader_applied),
        yes(r.party.solo),
        if started.loaded.world.party_record().is_some() {
            "stored"
        } else {
            "none"
        }
    );
    let g = started.loaded.world.galaxy();
    let _ = writeln!(
        out,
        "galaxy map: points {}, available mask {:#07x} ({} planets), selected {}, unowned mask bits {}",
        r.party
            .galaxy_points
            .map_or_else(|| "none".to_owned(), |p| p.to_string()),
        g.available_mask(),
        r.party.galaxy_available,
        g.selected(),
        r.not_applied
            .get("party.galaxy_mask_unowned_bits")
            .copied()
            .unwrap_or(0)
    );
    let k = &r.k2;
    if k.applied {
        let _ = writeln!(
            out,
            "kotor2: influence set {} (clamped {}), pools set {} (clamped {}), swoop rows set {} (refused {}), health regeneration disabled {}",
            k.influence_set,
            k.influence_clamped,
            k.pools_set,
            k.pools_clamped,
            k.swoop_set,
            k.swoop_refused,
            yes(k.regen_disabled)
        );
        let _ = writeln!(
            out,
            "kotor2 puppets: available {}, active {}, owned {}, unbuilt {}, owner conflicts {}",
            k.puppets_available,
            k.puppets_active,
            k.puppets_owned,
            k.puppets_unbuilt,
            k.puppet_owner_conflicts
        );
        let _ = writeln!(
            out,
            "kotor2 creatures: forms set {} (invalid {}), bonus force points {}, base alignments {} (clamped {})",
            k.forms_set,
            k.forms_invalid,
            k.bonus_force_set,
            k.base_alignment_set,
            k.base_alignment_clamped
        );
    }
    let it = &r.items;
    let _ = writeln!(
        out,
        "items: INVENTORY.res {} ({} entries), player list entries pack {} equipment {}; player pack now {} items, equipped {}, slot inferred {}, equipment unplaceable {}, unusable {}, truncated {}, unknown base item {}; world holds {} items",
        if it.inventory_res {
            "present"
        } else {
            "absent"
        },
        it.inventory_res_entries,
        it.player_pack_entries,
        it.player_equip_entries,
        it.pack_items,
        it.equipped,
        it.slot_inferred,
        it.equip_unplaceable,
        it.unusable,
        it.truncated,
        it.unknown_base_item,
        started.loaded.world.items().len()
    );
    let _ = writeln!(
        out,
        "locals: module {}, area {}, player {}",
        yes(r.locals.module),
        yes(r.locals.area),
        yes(r.locals.player)
    );
    let _ = writeln!(
        out,
        "hit points: adjusted {} (saved-struct rule), pregame disagrees {}",
        r.hit_points.adjusted, r.hit_points.pregame_disagrees
    );
    let _ = writeln!(
        out,
        "spawn hooks: skipped {} (creation script already run), kept {}",
        r.spawn_hooks_skipped, r.spawn_hooks_kept
    );
    let fx = &r.rules;
    let _ = writeln!(
        out,
        "effects, feats, skills (ADR-0026): creature structs {}, effects applied [{}], not applied [{}], creators dropped {}, feats {}, creatures with skill ranks {}, player experience {}",
        fx.creatures,
        fx.effects_applied
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", "),
        fx.effects_not_applied
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", "),
        fx.creators_dropped,
        fx.feats,
        fx.with_skill_ranks,
        fx.player_experience
    );
    render_vitality(&mut out, &r.vitality);
    let _ = writeln!(
        out,
        "queues: {} objects go on, actions {} (commands {}), delayed commands {}",
        r.queues.objects, r.queues.actions, r.queues.commands, r.queues.delayed
    );
    let _ = writeln!(
        out,
        "not applied: {} in {} categories",
        r.not_applied_total(),
        r.not_applied.len()
    );
    for (k, v) in &r.not_applied {
        let _ = writeln!(out, "  {k}: {v}");
    }
    for n in &r.notes {
        let _ = writeln!(out, "note: {n}");
    }
    let s = &load.scripts;
    let _ = writeln!(
        out,
        "scripts: {}, queued at load {}",
        if s.enabled { "on" } else { "off" },
        s.queued_at_load
    );
    out
}

/// The party's saved and derived maximums, one line each, and how many of the
/// other creatures agree.
fn render_vitality(out: &mut String, checks: &[VitalityCheck]) {
    for c in checks.iter().filter(|c| c.role != VitalityRole::Other) {
        let _ = writeln!(
            out,
            "maximums, {} (level {}): hit points saved {} derived {}, Force points saved {} derived {}",
            c.role.name(),
            c.level,
            c.saved_hit_points,
            c.hit_points,
            c.saved_force,
            c.force
        );
    }
}

/// The counts of a `--all` run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CorpusCounts {
    /// Saves in the index.
    pub total: usize,
    /// Saves that started.
    pub started: usize,
    /// Of those, with the saved module state.
    pub with_saved_state: usize,
    /// Of those, from the content GIT (no saved module state).
    pub with_content_state: usize,
    /// Refusals by code.
    pub refused: BTreeMap<String, usize>,
    /// Saved objects dropped as unreadable, summed.
    pub objects_unreadable: usize,
    /// Not-applied counts summed per category.
    pub not_applied: BTreeMap<String, u64>,
    /// Saves per globals status.
    pub globals: BTreeMap<String, usize>,
    /// Saved effects applied, by constructor of the kind (ADR-0026).
    pub effects_applied: BTreeMap<String, u64>,
    /// Feats on the sheets of the started saves (ADR-0026).
    pub feats: usize,
    /// Saves with an `INVENTORY.res`.
    pub with_inventory_res: usize,
    /// Items put in the player's pack, summed.
    pub pack_items: u64,
    /// Items equipped on the player, summed.
    pub equipped: u64,
    /// Saves whose player ends with at least one item.
    pub players_with_items: usize,
    /// Saved item entries that were unusable, summed.
    pub items_unusable: u64,
    /// Items in the world after the start, summed over the started saves.
    pub world_items: u64,
    /// Started saves whose player has a pending level (ADR-0026 amendment
    /// 1): the index id, the hit dice and the level the experience reaches.
    pub pending_levels: Vec<(String, i32, u32)>,
    /// How far the derived maximums are from the saved ones: per role and
    /// figure, the difference (derived less saved) to how many creatures.
    pub vitality: BTreeMap<(&'static str, &'static str), BTreeMap<i32, usize>>,
}

/// Renders the corpus counts.
#[must_use]
pub fn render_corpus(c: &CorpusCounts) -> String {
    let mut out = String::new();
    let refused: usize = c.refused.values().sum();
    let _ = writeln!(
        out,
        "saves: {} in the index, {} started ({} from saved module state, {} from content), {} refused",
        c.total, c.started, c.with_saved_state, c.with_content_state, refused
    );
    for (code, n) in &c.refused {
        let _ = writeln!(out, "refused: {code}: {n}");
    }
    for (status, n) in &c.globals {
        let _ = writeln!(out, "globals {status}: {n}");
    }
    let _ = writeln!(
        out,
        "saved items: {} saves with INVENTORY.res, {} with a player holding items; {} items in player packs, {} equipped, {} unusable entries; {} items in the worlds",
        c.with_inventory_res,
        c.players_with_items,
        c.pack_items,
        c.equipped,
        c.items_unusable,
        c.world_items
    );
    let _ = writeln!(
        out,
        "saved objects dropped as unreadable: {}",
        c.objects_unreadable
    );
    let total: u64 = c.not_applied.values().sum();
    let _ = writeln!(
        out,
        "not applied over the started saves: {total} in {} categories",
        c.not_applied.len()
    );
    for (k, v) in &c.not_applied {
        let _ = writeln!(out, "  {k}: {v}");
    }
    let _ = writeln!(
        out,
        "effects applied over the started saves (ADR-0026): {} [{}]; feats on the sheets {}",
        c.effects_applied.values().sum::<u64>(),
        c.effects_applied
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", "),
        c.feats
    );
    let _ = writeln!(
        out,
        "level-up: {} started saves have a player with a pending level [{}]",
        c.pending_levels.len(),
        c.pending_levels
            .iter()
            .take(40)
            .map(|(id, level, pending)| format!("{id} {level}->{pending}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for ((role, figure), diffs) in &c.vitality {
        let all: usize = diffs.values().sum();
        let mut off: Vec<_> = diffs.iter().filter(|(d, _)| **d != 0).collect();
        off.sort_by_key(|(d, n)| (std::cmp::Reverse(**n), **d));
        let _ = writeln!(
            out,
            "maximum {figure}, {role}: {} of {all} as saved; off by [{}]",
            diffs.get(&0).copied().unwrap_or(0),
            off.iter()
                .take(16)
                .map(|(d, n)| format!("{d:+} x{n}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    out
}

/// Runs `saves load`.
///
/// # Errors
///
/// Configuration, profile or index errors; an unknown save. A refusal of a
/// single save is printed and gives a failure exit code.
pub fn run(args: &LoadArgs, cfg: &ResolvedConfig) -> anyhow::Result<ExitCode> {
    let (mut manager, profile, _) = open_profile(cfg)?;
    let options = options(args.no_scripts);
    println!("profile: {profile}");
    if args.all {
        let path = args
            .index
            .clone()
            .unwrap_or_else(|| cfg.saves_root.join("index").join("saves.json"));
        let idx = read_index(&path)?;
        let mut c = CorpusCounts {
            total: idx.saves.len(),
            ..CorpusCounts::default()
        };
        for entry in &idx.saves {
            match try_start(
                &mut manager,
                &cfg.lab_root.join(&entry.path),
                args.seed,
                &options,
            ) {
                Ok(s) => {
                    c.started += 1;
                    match s.report.module_state {
                        ModuleStateSource::Saved => c.with_saved_state += 1,
                        ModuleStateSource::Absent => c.with_content_state += 1,
                    }
                    c.objects_unreadable += s.report.objects.unreadable.values().sum::<usize>();
                    for (k, v) in &s.report.not_applied {
                        *c.not_applied.entry(k.clone()).or_insert(0) += v;
                    }
                    *c.globals.entry(s.report.globals.status.name()).or_insert(0) += 1;
                    for (k, v) in &s.report.rules.effects_applied {
                        *c.effects_applied.entry(k.clone()).or_insert(0) += v;
                    }
                    c.feats += s.report.rules.feats;
                    for v in &s.report.vitality {
                        for (figure, ours, saved) in [
                            ("hit points", v.hit_points, v.saved_hit_points),
                            ("Force points", v.force, v.saved_force),
                        ] {
                            *c.vitality
                                .entry((v.role.name(), figure))
                                .or_default()
                                .entry(ours.saturating_sub(saved))
                                .or_insert(0) += 1;
                        }
                    }
                    let it = &s.report.items;
                    c.with_inventory_res += usize::from(it.inventory_res);
                    c.pack_items += it.pack_items as u64;
                    c.equipped += it.equipped as u64;
                    c.players_with_items += usize::from(it.pack_items + it.equipped > 0);
                    c.items_unusable += it.unusable as u64;
                    c.world_items += s.loaded.world.items().len() as u64;
                    if let Some(p) = s.loaded.world.player()
                        && let Some(pending) = s.loaded.world.pending_level(p)
                    {
                        let level = s.loaded.world.sheet(p).map_or(0, |x| x.hit_dice());
                        c.pending_levels.push((entry.id.clone(), level, pending));
                    }
                }
                Err(r) => *c.refused.entry(r.code).or_insert(0) += 1,
            }
        }
        print!("{}", render_corpus(&c));
        return Ok(ExitCode::SUCCESS);
    }
    let Some(save) = &args.save else {
        bail!("give a save or --all");
    };
    let dir = resolve_save(save, cfg, args.index.as_deref())?;
    match try_start(&mut manager, &dir, args.seed, &options) {
        Ok(started) => {
            print!("{}", render_report(&started));
            Ok(ExitCode::SUCCESS)
        }
        Err(r) => {
            println!("refused: {}: {}", r.code, r.message);
            Ok(ExitCode::FAILURE)
        }
    }
}
