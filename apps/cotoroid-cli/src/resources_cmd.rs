// SPDX-License-Identifier: GPL-3.0-or-later

//! `resources trace|list|read|provenance|probe`: look at the resource stack of a
//! content profile.
//!
//! * `resources trace <resref.ext> [--module <name>]` prints every provider
//!   that holds the resource, in precedence order, with layer, provider id,
//!   size, SHA-256 of the entry and container-relative location. It never
//!   prints content.
//! * `resources list [--module <name>]` prints entry counts per provider and
//!   type.
//! * `resources read <resref.ext> [--module <name>] [--json]` reads one
//!   resource through the stack (the winner of `trace`) and prints it: a 2DA
//!   as a tab-separated table (row label, then one column per header) or its
//!   canonical JSON; a GFF as its shape or its canonical JSON. Other types
//!   are refused. This is a developer tool: the output is game content and
//!   stays out of the repository.
//! * `resources provenance` summarises which layer wins for the profile's
//!   resources (see [`crate::provenance`]).
//! * `resources probe` runs the content probes of `specs/resources.md`
//!   section 7.2 over both reference installs (see [`crate::probes`]).
//!
//! The profile comes from the global `--profile` flag or the configuration.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, Subcommand};
use cotoroid_resources::{
    Candidate, GameId, ProfileId, ProviderCounts, ResRef, ResourceKey, ResourceManager,
    ResourceType, StackOptions, TextureQuality,
};
use sha2::{Digest, Sha256};

use crate::context::{ConfigArgs, load_from_cwd};
use crate::{probes, provenance, resources_diff};

/// Arguments of `resources`.
#[derive(Debug, Args)]
pub struct ResourcesArgs {
    #[command(subcommand)]
    kind: ResourcesKind,
}

#[derive(Debug, Subcommand)]
enum ResourcesKind {
    /// Print the provenance chain of one resource: every provider that holds it.
    Trace(TraceArgs),
    /// Print entry counts per provider and type.
    List(ListArgs),
    /// Read one 2DA or GFF through the resource stack and print it (a model: its volumes).
    Read(ReadArgs),
    /// Print the name of every module of the profile, one per line.
    Modules(ModulesArgs),
    /// Summarise which layer wins, per profile.
    Provenance(ProvenanceArgs),
    /// Compare the K1CP profile with the vanilla profile: what K1CP overrides, adds and removes (counts and resrefs).
    Diff(DiffArgs),
    /// Run the content probes of specs/resources.md over both reference installs.
    Probe(ProbeArgs),
}

/// Flags shared by the stack-opening commands.
#[derive(Debug, Args, Clone)]
struct StackFlags {
    /// Quality texture pack (high, medium, low or 2, 1, 0).
    #[arg(long, value_name = "QUALITY")]
    texture_quality: Option<String>,
    /// Also include rims/miniglobal.rim and rims/subglobal.rim (default: the
    /// ten files xoreos loads).
    #[arg(long)]
    all_global_rims: bool,
}

impl StackFlags {
    fn options(&self) -> anyhow::Result<StackOptions> {
        stack_options(self.texture_quality.as_deref(), self.all_global_rims)
    }
}

#[derive(Debug, Args)]
struct TraceArgs {
    /// The resource, as `resref.ext` (for example `appearance.2da`).
    resource: String,
    /// Make this module current first (loads its capsules and lips).
    #[arg(long, value_name = "NAME")]
    module: Option<String>,
    #[command(flatten)]
    stack: StackFlags,
}

#[derive(Debug, Args)]
struct ReadArgs {
    /// The resource, as `resref.ext` (a 2DA or a GFF type such as `dlg`).
    resource: String,
    /// Make this module current first (loads its capsules and lips).
    #[arg(long, value_name = "NAME")]
    module: Option<String>,
    /// Print the canonical JSON model instead of the table or shape summary.
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    stack: StackFlags,
}

#[derive(Debug, Args)]
struct ModulesArgs {
    #[command(flatten)]
    stack: StackFlags,
}

#[derive(Debug, Args)]
struct ListArgs {
    /// Make this module current first (loads its capsules and lips).
    #[arg(long, value_name = "NAME")]
    module: Option<String>,
    #[command(flatten)]
    stack: StackFlags,
}

#[derive(Debug, Args)]
struct ProvenanceArgs {
    /// Aggregate over every module (default: global layers only).
    #[arg(long)]
    all_modules: bool,
    /// Aggregate over this one module.
    #[arg(long, value_name = "NAME", conflicts_with = "all_modules")]
    module: Option<String>,
    #[command(flatten)]
    stack: StackFlags,
}

#[derive(Debug, Args)]
struct DiffArgs {
    /// Compare this one module only (default: the global universe and every module).
    #[arg(long, value_name = "NAME")]
    module: Option<String>,
    /// List the added, changed and removed resrefs of these resource types (comma-separated extensions, for example `ncs,2da`).
    #[arg(long, value_name = "TYPES", value_delimiter = ',')]
    list_types: Vec<String>,
    #[command(flatten)]
    stack: StackFlags,
}

#[derive(Debug, Args)]
struct ProbeArgs {}

/// Builds [`StackOptions`] from the command-line spellings. The environment
/// variable `COTOROID_NO_FIXES` (any value) turns the built-in Cotoroid Fixes
/// off, for comparison runs against the unfixed content (ADR-0063).
///
/// # Errors
///
/// An unknown texture quality.
pub fn stack_options(
    texture_quality: Option<&str>,
    all_global_rims: bool,
) -> anyhow::Result<StackOptions> {
    let mut options = StackOptions::default();
    if let Some(text) = texture_quality {
        options.texture_quality = TextureQuality::parse(text).with_context(|| {
            format!("unknown texture quality `{text}` (expected high, medium, low, 2, 1 or 0)")
        })?;
    }
    options.include_all_global_rims = all_global_rims;
    options.content_fixes = std::env::var_os("COTOROID_NO_FIXES").is_none();
    Ok(options)
}

/// Lowercase hex SHA-256.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// One row of a trace: a candidate and the hash of its entry.
#[derive(Debug, Clone)]
pub struct TraceRow {
    /// The candidate.
    pub candidate: Candidate,
    /// SHA-256 of the entry bytes, or `unreadable`.
    pub sha256: String,
}

/// Renders a trace as a fixed-width table. Pure; never prints content.
#[must_use]
pub fn render_trace(header: &str, rows: &[TraceRow]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{header}");
    if rows.is_empty() {
        let _ = writeln!(out, "not found in any provider");
        return out;
    }
    let _ = writeln!(
        out,
        "{:>2} {:<16} {:<34} {:>10}  {:<64}  location",
        "#", "layer", "provider", "size", "sha256"
    );
    for (i, row) in rows.iter().enumerate() {
        let c = &row.candidate;
        let _ = writeln!(
            out,
            "{:>2} {:<16} {:<34} {:>10}  {:<64}  {}",
            i + 1,
            c.kind.to_string(),
            c.provider.to_string(),
            c.size,
            row.sha256,
            c.locations.join("; ")
        );
    }
    let _ = writeln!(
        out,
        "winner: {} ({} shadowed)",
        rows[0].candidate.provider,
        rows.len() - 1
    );
    out
}

/// Renders a 2DA as a tab-separated table: a header line (`row` and the
/// column names), then one line per row (the row label and the cells; an empty
/// cell is `****`). Pure.
#[must_use]
pub fn render_twoda_table(table: &cotoroid_formats::twoda::TwoDa) -> String {
    let mut out = String::new();
    out.push_str("row");
    for c in &table.columns {
        out.push('\t');
        out.push_str(c);
    }
    out.push('\n');
    for row in &table.rows {
        out.push_str(&row.label);
        for i in 0..table.columns.len() {
            out.push('\t');
            out.push_str(
                row.cells
                    .get(i)
                    .and_then(|c| c.as_deref())
                    .unwrap_or("****"),
            );
        }
        out.push('\n');
    }
    out
}

/// Renders the bytes of a resource for `resources read`: a 2DA as a table or
/// canonical JSON, a GFF as a shape summary or canonical JSON.
///
/// # Errors
///
/// A type other than 2DA or a GFF type, or bytes that do not parse.
pub fn render_read(key: &ResourceKey, bytes: &[u8], json: bool) -> anyhow::Result<String> {
    use cotoroid_formats::gff::Gff;
    use cotoroid_formats::twoda::TwoDa;
    if key.restype == cotoroid_resources::ResourceType::TwoDa {
        let table = TwoDa::parse(bytes).with_context(|| format!("cannot parse {key} as 2DA"))?;
        return Ok(if json {
            format!("{}\n", crate::canonical_json::twoda_to_json(&table))
        } else {
            render_twoda_table(&table)
        });
    }
    let gff = Gff::parse(bytes).with_context(|| {
        format!("{key} is neither a 2DA nor a GFF (use `resources trace` for other types)")
    })?;
    Ok(if json {
        format!("{}\n", crate::canonical_json::gff_to_json(&gff))
    } else {
        crate::inspect::gff_shape(&gff)
    })
}

/// Renders `list_counts` output.
#[must_use]
pub fn render_list(counts: &[ProviderCounts]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{:<16} {:<34} {:>8}  types",
        "layer", "provider", "entries"
    );
    let mut per_layer: BTreeMap<String, usize> = BTreeMap::new();
    for c in counts {
        let types: Vec<String> = c.by_type.iter().map(|(t, n)| format!("{t}:{n}")).collect();
        let _ = writeln!(
            out,
            "{:<16} {:<34} {:>8}  {}",
            c.kind.to_string(),
            c.provider.to_string(),
            c.total,
            types.join(" ")
        );
        *per_layer.entry(c.kind.to_string()).or_insert(0) += c.total;
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "entries per layer (a key in two providers counts twice):"
    );
    for (layer, n) in per_layer {
        let _ = writeln!(out, "  {layer:<16} {n:>8}");
    }
    out
}

/// Every candidate of `key` in precedence order, each with the SHA-256 of its
/// entry.
///
/// # Errors
///
/// Errors from providers.
pub fn collect_trace(
    manager: &ResourceManager,
    key: &ResourceKey,
) -> anyhow::Result<Vec<TraceRow>> {
    let mut rows = Vec::new();
    for candidate in manager.trace(key)? {
        let sha256 = match manager.read_from(&candidate.provider, &candidate.key)? {
            Some(bytes) => sha256_hex(&bytes),
            None => "unreadable".to_owned(),
        };
        rows.push(TraceRow { candidate, sha256 });
    }
    Ok(rows)
}

fn open_manager(
    config_args: &ConfigArgs,
    flags: &StackFlags,
    module: Option<&str>,
) -> anyhow::Result<(ResourceManager, String, Option<ResRef>)> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _report) = ResourceManager::open_profile(&profile, flags.options()?)
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let module_name = match module {
        Some(m) => {
            let name = ResRef::new(m).with_context(|| format!("`{m}` is not a module name"))?;
            manager
                .set_module_by_name(Some(&name))
                .with_context(|| format!("cannot load module `{m}`"))?;
            Some(name)
        }
        None => None,
    };
    Ok((manager, profile.id.to_string(), module_name))
}

/// Runs `resources`.
///
/// # Errors
///
/// Configuration, opening and I/O errors.
pub fn run(args: &ResourcesArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    match &args.kind {
        ResourcesKind::Trace(a) => {
            let key = ResourceKey::parse(&a.resource)
                .with_context(|| format!("`{}` is not `resref.ext`", a.resource))?;
            let (manager, profile, module) =
                open_manager(config_args, &a.stack, a.module.as_deref())?;
            let rows = collect_trace(&manager, &key)?;
            let header = format!(
                "resource: {key}   profile: {profile}   module: {}",
                module.map_or_else(|| "none".to_owned(), |m| m.to_string_lossy().into_owned())
            );
            print!("{}", render_trace(&header, &rows));
            Ok(if rows.is_empty() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        ResourcesKind::List(a) => {
            let (manager, profile, module) =
                open_manager(config_args, &a.stack, a.module.as_deref())?;
            println!(
                "profile: {profile}   module: {}",
                module.map_or_else(|| "none".to_owned(), |m| m.to_string_lossy().into_owned())
            );
            print!("{}", render_list(&manager.list_counts()?));
            Ok(ExitCode::SUCCESS)
        }
        ResourcesKind::Read(a) => {
            let key = ResourceKey::parse(&a.resource)
                .with_context(|| format!("`{}` is not `resref.ext`", a.resource))?;
            let (manager, profile, module) =
                open_manager(config_args, &a.stack, a.module.as_deref())?;
            let Some(resolved) = manager.resolve(&key)? else {
                eprintln!("{key} is not in any provider of the {profile} profile");
                return Ok(ExitCode::FAILURE);
            };
            eprintln!(
                "resource: {key}   profile: {profile}   module: {}   winner: {} ({} shadowed)",
                module.map_or_else(|| "none".to_owned(), |m| m.to_string_lossy().into_owned()),
                resolved.provider,
                resolved.shadowed.len()
            );
            if key.restype == ResourceType::Mdl {
                let mdx_key = ResourceKey::new(key.resref, ResourceType::Mdx);
                let mdx = manager
                    .resolve(&mdx_key)?
                    .map(|r| r.bytes)
                    .unwrap_or_default();
                let mdl = cotoroid_formats::mdl::Mdl::parse(&resolved.bytes, &mdx)
                    .with_context(|| format!("cannot parse {key} as a model"))?;
                print!("{}", model_volumes(&mdl));
                return Ok(ExitCode::SUCCESS);
            }
            print!("{}", render_read(&key, &resolved.bytes, a.json)?);
            Ok(ExitCode::SUCCESS)
        }
        ResourcesKind::Modules(a) => {
            let (manager, _profile, _module) = open_manager(config_args, &a.stack, None)?;
            for name in manager.module_names()? {
                println!("{}", name.to_string_lossy());
            }
            Ok(ExitCode::SUCCESS)
        }
        ResourcesKind::Provenance(a) => {
            let loaded = load_from_cwd(config_args)?;
            let profile = loaded.config.active_profile();
            let modules = if a.all_modules {
                provenance::Modules::All
            } else if let Some(m) = &a.module {
                provenance::Modules::One(m.clone())
            } else {
                provenance::Modules::None
            };
            let summary = provenance::summarize(&profile, a.stack.options()?, &modules)?;
            print!("{}", summary.render());
            Ok(ExitCode::SUCCESS)
        }
        ResourcesKind::Diff(a) => {
            let loaded = load_from_cwd(config_args)?;
            // Per game: the patched profile against the game's vanilla one
            // (KotOR I: k1-patched vs k1-vanilla; KotOR II: k2-patched vs k2-vanilla).
            let (base_id, patched_id) = if loaded.config.game == GameId::K2 {
                (ProfileId::K2Vanilla, ProfileId::K2Patched)
            } else {
                (ProfileId::K1Vanilla, ProfileId::K1Patched)
            };
            let vanilla = loaded.config.profile(base_id);
            let k1cp = loaded.config.profile(patched_id);
            let mut types = Vec::new();
            for t in &a.list_types {
                types.push(
                    ResourceType::from_extension(t)
                        .with_context(|| format!("`{t}` is not a resource type extension"))?,
                );
            }
            let diff =
                resources_diff::compare(&vanilla, &k1cp, a.stack.options()?, a.module.as_deref())?;
            print!(
                "{}",
                diff.render(base_id.as_str(), patched_id.as_str(), &types)
            );
            Ok(ExitCode::SUCCESS)
        }
        ResourcesKind::Probe(_) => {
            let loaded = load_from_cwd(config_args)?;
            crate::context::require_k1(&loaded.config, "resources probe")?;
            print!("{}", probes::run_all(&loaded.config)?);
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// The volumes of a model (`resources read <model>.mdl`): its header bounding box, and one line per
/// mesh node with its render flag, face count, size and position (metres, the node's own space and
/// its offset from its parent). Shape only: no names of textures, no geometry.
fn model_volumes(m: &cotoroid_formats::mdl::Mdl) -> String {
    let size = |b: &[f32; 6]| [b[3] - b[0], b[4] - b[1], b[5] - b[2]];
    let mut out = String::new();
    let h = &m.header;
    let _ = writeln!(
        out,
        "model box min {:.2?} size {:.2?} radius {:.2}",
        &h.bounding_box[..3],
        size(&h.bounding_box),
        h.radius
    );
    for n in &m.nodes {
        let Some(mesh) = &n.mesh else { continue };
        let _ = writeln!(
            out,
            "  {} {} render={} faces={} min {:.2?} size {:.2?} at {:.2?}",
            n.name,
            n.node_type().label(),
            mesh.render,
            mesh.faces.len(),
            &mesh.bounding_box[..3],
            size(&mesh.bounding_box),
            n.position
        );
    }
    for a in &m.animations {
        let _ = writeln!(out, "  animation {} length {:.2}", a.name, a.length);
        for n in &a.nodes {
            let Some(keys) = n
                .controller(cotoroid_formats::mdl::CONTROLLER_POSITION)
                .and_then(cotoroid_formats::mdl::Controller::vector_keys)
            else {
                continue;
            };
            let low = keys.iter().map(|(_, v)| v[2]).fold(f32::INFINITY, f32::min);
            let _ = writeln!(
                out,
                "    {} position keys {} first {:.2?} last {:.2?} lowest z {low:.2}",
                n.name,
                keys.len(),
                keys.first().map(|k| k.1).unwrap_or_default(),
                keys.last().map(|k| k.1).unwrap_or_default(),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_resources::{ProviderId, ProviderKind};

    #[test]
    fn model_volumes_list_each_mesh_with_its_render_flag_and_size() {
        use cotoroid_formats::mdl::synthetic::{SynKind, SynMesh, SynNode, SyntheticModel};
        let mut m = SyntheticModel::new("plc_syn");
        let mut hidden = SynNode::dummy("box1", Some(0));
        hidden.position = [0.0, 0.0, 0.5];
        hidden.kind = SynKind::TriMesh(SynMesh {
            positions: vec![[-0.5, -0.25, 0.0], [0.5, -0.25, 0.0], [0.5, 0.25, 0.6]],
            faces: vec![[0, 1, 2]],
            render: false,
            ..SynMesh::default()
        });
        m.add(hidden);
        m.add(SynNode::dummy("lookathook", Some(0)));
        let (mdl, mdx) = m.build();
        let model = cotoroid_formats::mdl::Mdl::parse(&mdl, &mdx).expect("model");
        let text = model_volumes(&model);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].starts_with("model box"), "{text}");
        assert!(
            lines[1].contains("box1 trimesh render=false faces=1"),
            "{text}"
        );
        // The box the file stores (the synthetic builder writes -1..1 on every axis).
        assert!(lines[1].contains("size [2.00, 2.00, 2.00]"), "{text}");
        assert!(lines[1].contains("at [0.00, 0.00, 0.50]"), "{text}");
    }

    #[test]
    fn sha256_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn stack_options_parse() {
        assert_eq!(
            stack_options(Some("medium"), true).unwrap().texture_quality,
            TextureQuality::Medium
        );
        assert!(stack_options(Some("ultra"), false).is_err());
        assert!(stack_options(None, false).unwrap().patch_erf);
    }

    #[test]
    fn trace_over_a_real_synthetic_install() {
        use cotoroid_formats::erf::{Erf, ErfKind};
        use cotoroid_formats::key::KeyFile;
        use cotoroid_formats::resref::ResRef16;
        use cotoroid_resources::{ContentProfile, ProfileId};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Override")).unwrap();
        std::fs::write(root.join("Override/X.2DA"), b"OVERRIDE").unwrap();
        std::fs::write(
            root.join("chitin.key"),
            KeyFile::default().to_bytes().unwrap(),
        )
        .unwrap();
        let mut patch = Erf::new(ErfKind::Erf);
        patch.push(ResRef16::new("x").unwrap(), 2017, b"PATCH".to_vec());
        std::fs::write(root.join("patch.erf"), patch.to_bytes().unwrap()).unwrap();
        let profile = ContentProfile {
            id: ProfileId::K1Patched,
            install_root: root.to_path_buf(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        };
        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let key = ResourceKey::parse("x.2da").unwrap();
        let rows = collect_trace(&manager, &key).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].candidate.provider.as_str(), "override");
        assert_eq!(rows[0].sha256, sha256_hex(b"OVERRIDE"));
        assert_eq!(rows[1].candidate.provider.as_str(), "patch.erf");
        assert_eq!(rows[1].candidate.size, 5);
        let text = render_trace("h", &rows);
        assert!(!text.contains("OVERRIDE") && !text.contains("PATCH"));
    }

    #[test]
    fn read_prints_a_synthetic_2da_as_a_table_and_as_json() {
        use cotoroid_formats::twoda::TwoDa;
        let mut t = TwoDa::new(vec!["label".into(), "module".into()]);
        t.push_row(vec![Some("a".into()), Some("m1".into())]);
        t.push_row(vec![Some("b".into()), None]);
        let bytes = t.to_binary().unwrap();
        let key = ResourceKey::parse("synth.2da").unwrap();
        let table = render_read(&key, &bytes, false).unwrap();
        assert_eq!(table, "row\tlabel\tmodule\n0\ta\tm1\n1\tb\t****\n");
        let json = render_read(&key, &bytes, true).unwrap();
        assert!(json.starts_with("{\"format\":\"2da\""));
        assert!(json.contains("\"module\""));
    }

    #[test]
    fn read_refuses_bytes_that_are_neither_2da_nor_gff() {
        let key = ResourceKey::parse("synth.ncs").unwrap();
        let err = render_read(&key, b"not a gff", false).unwrap_err();
        assert!(err.to_string().contains("neither a 2DA nor a GFF"));
        let key2 = ResourceKey::parse("synth.2da").unwrap();
        assert!(render_read(&key2, b"junk", false).is_err());
    }

    #[test]
    fn read_prints_a_synthetic_gff_shape_without_values() {
        use cotoroid_formats::gff::{FileType, Gff};
        let gff = Gff::new(FileType::from_tag("UTC ").unwrap());
        let bytes = gff.to_bytes().unwrap();
        let key = ResourceKey::parse("synth.utc").unwrap();
        let shape = render_read(&key, &bytes, false).unwrap();
        assert!(!shape.is_empty());
        let json = render_read(&key, &bytes, true).unwrap();
        assert!(json.starts_with("{\"format\":\"gff\""));
    }

    #[test]
    fn trace_table_has_hashes_and_no_content() {
        let key = ResourceKey::parse("x.2da").unwrap();
        let row = |id: &str, kind, size| TraceRow {
            candidate: Candidate {
                key,
                provider: ProviderId::new(id),
                kind,
                size,
                locations: vec!["entry #0 @8+3".into()],
            },
            sha256: sha256_hex(b"CONTENT"),
        };
        let text = render_trace(
            "resource: x.2da",
            &[
                row("override", ProviderKind::Override, 7),
                row("chitin:data/a.bif", ProviderKind::Chitin, 3),
            ],
        );
        assert!(text.contains("winner: override (1 shadowed)"));
        assert!(text.contains(&sha256_hex(b"CONTENT")));
        assert!(!text.contains("CONTENT"));
        assert!(render_trace("h", &[]).contains("not found"));
    }
}
