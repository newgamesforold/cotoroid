// SPDX-License-Identifier: GPL-3.0-or-later

//! `inspect 2da|gff <file> [--json]`.
//!
//! The default output is shape only (counts and the file-type tag), so it is
//! safe to run on game content: no cell, string or field values are printed.
//! `--json` prints the canonical JSON model (see [`crate::canonical_json`]),
//! which does contain values; redirect it to `private/logs/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, Subcommand};
use cotoroid_formats::are::Are;
use cotoroid_formats::gff::{Gff, Struct, Value};
use cotoroid_formats::gffview::{ViewNote, ViewNoteKind};
use cotoroid_formats::git::{Git, GitKind, GitOrientation};
use cotoroid_formats::ifo::Ifo;
use cotoroid_formats::twoda::TwoDa;

use crate::canonical_json;
use crate::inspect_archives;

/// Arguments of `inspect`.
#[derive(Debug, Args)]
pub struct InspectArgs {
    #[command(subcommand)]
    kind: InspectKind,
}

#[derive(Debug, Subcommand)]
enum InspectKind {
    /// Inspect a 2DA file (binary V2.b or text V2.0).
    #[command(name = "2da")]
    TwoDa(InspectFile),
    /// Inspect a GFF V3.2 file (UTC, DLG, GIT, ...).
    Gff(InspectFile),
    /// Inspect a KEY V1 file (`chitin.key`): counts only.
    Key(InspectArchive),
    /// Inspect a BIF file: counts only.
    Bif(InspectArchive),
    /// Inspect an ERF/MOD/SAV/HAK file: counts only.
    Erf(InspectArchive),
    /// Inspect a RIM file: counts only.
    Rim(InspectArchive),
    /// Inspect a binary model (MDL with its MDX): counts only.
    Mdl(crate::inspect_assets::InspectModel),
    /// Inspect a TPC texture: header facts only.
    Tpc(crate::inspect_assets::InspectTexture),
    /// Inspect a TGA texture: header facts only.
    Tga(crate::inspect_assets::InspectTexture),
    /// Inspect a TLK talk table: counts only, never strings.
    Tlk(InspectTlk),
    /// Inspect a LYT area layout: counts only.
    Lyt(InspectShapeFile),
    /// Inspect a VIS visibility list: counts only.
    Vis(InspectShapeFile),
    /// Inspect an area walkmesh (WOK): counts and validation only.
    Wok(InspectWalkmesh),
    /// Inspect a placeable walkmesh (PWK): counts and validation only.
    Pwk(InspectWalkmesh),
    /// Inspect a door walkmesh (DWK): counts and validation only.
    Dwk(InspectWalkmesh),
    /// Inspect an NCS script: counts only (`--disasm` prints the disassembly).
    Ncs(crate::ncs_cmd::InspectNcs),
    /// Inspect a DLG dialogue through its typed view: counts only, never text.
    Dlg(InspectShapeFile),
    /// Inspect a JRL journal through its typed view: counts only, never text.
    Jrl(InspectShapeFile),
    /// Inspect a WAV: header facts and duration only (no audio is decoded).
    Wav(InspectShapeFile),
    /// Inspect a LIP lip-sync file: counts only.
    Lip(InspectShapeFile),
    /// Inspect an SSF sound set: counts only.
    Ssf(InspectShapeFile),
    /// Inspect an area object list (GIT): counts only, no tags, resrefs or positions.
    Git(InspectShapeFile),
    /// Inspect an area properties file (ARE): counts and field names only.
    Are(InspectShapeFile),
    /// Inspect a module info file (IFO): counts and presence only.
    Ifo(InspectShapeFile),
}

#[derive(Debug, Args)]
struct InspectArchive {
    /// The archive to read.
    file: PathBuf,
    /// Also print one line per entry with resource names, sizes and SHA-256
    /// hashes. This is game-derived content: redirect it to private/logs/.
    #[arg(long)]
    listing: bool,
}

/// A file whose shape (counts only) is printed.
/// A talk table.
#[derive(Debug, Args)]
struct InspectTlk {
    /// The file to read.
    file: PathBuf,
    /// Print one line per entry (strref, flags, text length, SHA-256 of the
    /// text bytes, voice-over resref, sound length bits) instead of the
    /// shape. Game-derived: redirect it to private/logs/.
    #[arg(long)]
    listing: bool,
}

#[derive(Debug, Args)]
struct InspectShapeFile {
    /// The file to read.
    file: PathBuf,
}

/// A walkmesh file.
#[derive(Debug, Args)]
struct InspectWalkmesh {
    /// The file to read.
    file: PathBuf,
    /// A `surfacemat.2da` (binary or text): enables the checks that need to
    /// know which surface materials are walkable.
    #[arg(long, value_name = "FILE")]
    surfacemat: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct InspectFile {
    /// The file to read.
    file: PathBuf,
    /// Dump the canonical JSON model instead of the shape summary.
    #[arg(long)]
    json: bool,
}

/// Run `inspect`, printing to stdout.
///
/// # Errors
///
/// Fails if the file cannot be read or parsed.
pub fn run(
    args: &InspectArgs,
    config_args: &crate::context::ConfigArgs,
) -> anyhow::Result<ExitCode> {
    match &args.kind {
        InspectKind::TwoDa(f) => {
            let bytes = read(&f.file)?;
            let table = TwoDa::parse(&bytes)
                .with_context(|| format!("cannot parse {} as 2DA", f.file.display()))?;
            if f.json {
                println!("{}", canonical_json::twoda_to_json(&table));
            } else {
                print!("{}", twoda_shape(&table));
            }
        }
        InspectKind::Gff(f) => {
            let bytes = read(&f.file)?;
            let gff = Gff::parse(&bytes)
                .with_context(|| format!("cannot parse {} as GFF", f.file.display()))?;
            if f.json {
                println!("{}", canonical_json::gff_to_json(&gff));
            } else {
                print!("{}", gff_shape(&gff));
            }
        }
        InspectKind::Key(a) => run_archive(inspect_archives::ArchiveKind::Key, a)?,
        InspectKind::Bif(a) => run_archive(inspect_archives::ArchiveKind::Bif, a)?,
        InspectKind::Erf(a) => run_archive(inspect_archives::ArchiveKind::Erf, a)?,
        InspectKind::Rim(a) => run_archive(inspect_archives::ArchiveKind::Rim, a)?,
        InspectKind::Mdl(a) => print!("{}", crate::inspect_assets::run_mdl(a)?),
        InspectKind::Tpc(a) => print!("{}", crate::inspect_assets::run_tpc(a)?),
        InspectKind::Tga(a) => print!("{}", crate::inspect_assets::run_tga(a)?),
        InspectKind::Tlk(f) if f.listing => {
            print_shape(crate::formats_extra::tlk_listing, &f.file)?;
        }
        InspectKind::Tlk(f) => print_shape(crate::formats_extra::tlk_shape, &f.file)?,
        InspectKind::Lyt(f) => print_shape(crate::formats_extra::lyt_shape, &f.file)?,
        InspectKind::Vis(f) => print_shape(crate::formats_extra::vis_shape, &f.file)?,
        InspectKind::Wok(w) | InspectKind::Pwk(w) | InspectKind::Dwk(w) => run_walkmesh(w)?,
        InspectKind::Ncs(a) => return crate::ncs_cmd::inspect(a, config_args),
        InspectKind::Dlg(f) => print_shape(crate::formats_dlg::dlg_shape, &f.file)?,
        InspectKind::Jrl(f) => print_shape(crate::formats_dlg::jrl_shape, &f.file)?,
        InspectKind::Wav(f) => print_shape(crate::formats_audio::wav_shape, &f.file)?,
        InspectKind::Lip(f) => print_shape(crate::formats_audio::lip_shape, &f.file)?,
        InspectKind::Ssf(f) => print_shape(crate::formats_audio::ssf_shape, &f.file)?,
        InspectKind::Git(f) => print_shape(git_shape, &f.file)?,
        InspectKind::Are(f) => print_shape(are_shape, &f.file)?,
        InspectKind::Ifo(f) => print_shape(ifo_shape, &f.file)?,
    }
    Ok(ExitCode::SUCCESS)
}

/// Print the shape of a text or talk-table file.
fn print_shape(
    shape: fn(&[u8]) -> Result<String, String>,
    file: &std::path::Path,
) -> anyhow::Result<()> {
    let bytes = read(file)?;
    let text =
        shape(&bytes).map_err(|e| anyhow::anyhow!("cannot parse {}: {e}", file.display()))?;
    print!("{text}");
    Ok(())
}

fn run_walkmesh(args: &InspectWalkmesh) -> anyhow::Result<()> {
    let bytes = read(&args.file)?;
    let surface = match &args.surfacemat {
        Some(path) => {
            let table = TwoDa::parse(&read(path)?)
                .with_context(|| format!("cannot parse {} as 2DA", path.display()))?;
            Some(crate::formats_extra::SurfaceTable::from_twoda(&table))
        }
        None => None,
    };
    let text = crate::formats_extra::bwm_shape(&bytes, surface.as_ref())
        .map_err(|e| anyhow::anyhow!("cannot parse {}: {e}", args.file.display()))?;
    print!("{text}");
    Ok(())
}

fn run_archive(kind: inspect_archives::ArchiveKind, args: &InspectArchive) -> anyhow::Result<()> {
    let (shape, listing) = inspect_archives::inspect(kind, &args.file, args.listing)?;
    print!("{}", shape.render());
    print!("{listing}");
    Ok(())
}

fn read(path: &std::path::Path) -> anyhow::Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

/// Shape summary of a 2DA: counts only.
#[must_use]
pub fn twoda_shape(t: &TwoDa) -> String {
    let cells = t.row_count() * t.column_count();
    let empty = t
        .rows
        .iter()
        .flat_map(|r| r.cells.iter())
        .filter(|c| c.is_none())
        .count();
    let mut out = String::new();
    let _ = writeln!(out, "format: 2da");
    let _ = writeln!(out, "columns: {}", t.column_count());
    let _ = writeln!(out, "rows: {}", t.row_count());
    let _ = writeln!(out, "cells: {cells}");
    let _ = writeln!(out, "empty_cells: {empty}");
    out
}

/// Totals over a GFF tree.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct GffShape {
    /// Structs reachable from the root, including the root.
    pub structs: usize,
    /// Fields in those structs.
    pub fields: usize,
    /// Fields of list type.
    pub lists: usize,
    /// Deepest struct nesting (root is 0).
    pub max_depth: usize,
    /// Distinct labels used.
    pub distinct_labels: usize,
    /// Field count per type name.
    pub by_type: BTreeMap<&'static str, usize>,
}

/// Count the structure of a parsed GFF.
#[must_use]
pub fn gff_shape_of(g: &Gff) -> GffShape {
    fn walk(s: &Struct, depth: usize, shape: &mut GffShape, labels: &mut BTreeSet<String>) {
        shape.structs += 1;
        shape.max_depth = shape.max_depth.max(depth);
        for f in &s.fields {
            shape.fields += 1;
            labels.insert(f.label.clone());
            *shape
                .by_type
                .entry(f.value.field_type().name())
                .or_default() += 1;
            match &f.value {
                Value::Struct(c) => walk(c, depth + 1, shape, labels),
                Value::List(items) => {
                    shape.lists += 1;
                    for c in items {
                        walk(c, depth + 1, shape, labels);
                    }
                }
                _ => {}
            }
        }
    }
    let mut shape = GffShape::default();
    let mut labels = BTreeSet::new();
    walk(&g.root, 0, &mut shape, &mut labels);
    shape.distinct_labels = labels.len();
    shape
}

/// Shape summary of a GFF: counts and the file type only.
#[must_use]
pub fn gff_shape(g: &Gff) -> String {
    let s = gff_shape_of(g);
    let mut out = String::new();
    let _ = writeln!(out, "format: gff");
    let _ = writeln!(out, "file_type: {:?}", g.file_type.to_text());
    let _ = writeln!(out, "structs: {}", s.structs);
    let _ = writeln!(out, "fields: {}", s.fields);
    let _ = writeln!(out, "lists: {}", s.lists);
    let _ = writeln!(out, "max_depth: {}", s.max_depth);
    let _ = writeln!(out, "distinct_labels: {}", s.distinct_labels);
    for (name, n) in &s.by_type {
        let _ = writeln!(out, "type.{name}: {n}");
    }
    out
}

// ---- typed GFF views (GIT, ARE, IFO): shape only ---------------------------

/// Parse `bytes` as a GFF for one of the views below.
fn parse_gff_for_view(bytes: &[u8]) -> Result<Gff, String> {
    Gff::parse(bytes).map_err(|e| format!("not a GFF: {e}"))
}

/// Append `note.<kind>: <count>` lines for a view's notes (counts only).
fn write_note_counts(out: &mut String, notes: &[ViewNote]) {
    let mut by_kind: BTreeMap<ViewNoteKind, usize> = BTreeMap::new();
    for n in notes {
        *by_kind.entry(n.kind).or_default() += 1;
    }
    let _ = writeln!(out, "notes: {}", notes.len());
    for (kind, n) in by_kind {
        let _ = writeln!(out, "note.{kind:?}: {n}");
    }
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// Shape of a GIT: counts per kind, how many objects have a template, a tag
/// and an orientation of each kind, geometry vertex totals. No tags, resrefs
/// or coordinates.
///
/// # Errors
///
/// A message if the bytes are not a GFF or not a usable GIT.
pub fn git_shape(bytes: &[u8]) -> Result<String, String> {
    let gff = parse_gff_for_view(bytes)?;
    let git = Git::from_gff(&gff).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = writeln!(out, "format: git");
    let _ = writeln!(out, "objects: {}", git.objects.len());
    for kind in GitKind::ALL {
        let _ = writeln!(out, "kind.{}: {}", kind.name(), git.count(kind));
    }
    let with_template = git.objects.iter().filter(|o| o.template.is_some()).count();
    let with_tag = git.objects.iter().filter(|o| o.tag.is_some()).count();
    let _ = writeln!(out, "with_template: {with_template}");
    let _ = writeln!(out, "with_tag: {with_tag}");
    let (mut none, mut bearing, mut vector, mut quaternion) = (0, 0, 0, 0);
    for o in &git.objects {
        match o.orientation {
            GitOrientation::None => none += 1,
            GitOrientation::Bearing(_) => bearing += 1,
            GitOrientation::Vector(_) => vector += 1,
            GitOrientation::Quaternion(_) => quaternion += 1,
        }
    }
    let _ = writeln!(out, "orientation.none: {none}");
    let _ = writeln!(out, "orientation.bearing: {bearing}");
    let _ = writeln!(out, "orientation.vector: {vector}");
    let _ = writeln!(out, "orientation.quaternion: {quaternion}");
    let geometry: usize = git.objects.iter().map(|o| o.geometry.len()).sum();
    let spawns: usize = git.objects.iter().map(|o| o.spawn_points.len()).sum();
    let _ = writeln!(out, "geometry_vertices: {geometry}");
    let _ = writeln!(out, "spawn_points: {spawns}");
    let _ = writeln!(
        out,
        "area_properties: {}",
        yes_no(git.area_properties.is_some())
    );
    let _ = writeln!(out, "other_fields: {}", git.other_fields.len());
    write_note_counts(&mut out, &git.notes);
    Ok(out)
}

/// Shape of an ARE: room count and which optional fields are present (field
/// names, never values).
///
/// # Errors
///
/// A message if the bytes are not a GFF or not a usable ARE.
pub fn are_shape(bytes: &[u8]) -> Result<String, String> {
    let gff = parse_gff_for_view(bytes)?;
    let are = Are::from_gff(&gff).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = writeln!(out, "format: are");
    let _ = writeln!(out, "rooms: {}", are.rooms.len());
    let _ = writeln!(
        out,
        "rooms_with_env_audio: {}",
        are.rooms.iter().filter(|r| r.env_audio.is_some()).count()
    );
    let _ = writeln!(
        out,
        "rooms_with_ambient_scale: {}",
        are.rooms
            .iter()
            .filter(|r| r.ambient_scale.is_some())
            .count()
    );
    let optional = [
        ("SunAmbientColor", are.sun_ambient.is_some()),
        ("SunDiffuseColor", are.sun_diffuse.is_some()),
        ("DynAmbientColor", are.dynamic_ambient.is_some()),
        ("SunFogColor", are.sun_fog_color.is_some()),
        ("SunFogOn", are.sun_fog_on.is_some()),
        ("SunFogNear", are.sun_fog_near.is_some()),
        ("SunFogFar", are.sun_fog_far.is_some()),
        ("CameraStyle", are.camera_style.is_some()),
        ("DefaultEnvMap", are.default_envmap.is_some()),
    ];
    let present: Vec<&str> = optional
        .iter()
        .filter(|(_, p)| *p)
        .map(|(n, _)| *n)
        .collect();
    let _ = writeln!(out, "optional_fields_present: {}", present.len());
    for (name, p) in optional {
        let _ = writeln!(out, "field.{name}: {}", yes_no(p));
    }
    let _ = writeln!(out, "root_fields: {}", are.fields.fields.len());
    write_note_counts(&mut out, &are.notes);
    Ok(out)
}

/// Shape of an IFO: area count and presence of the entry fields.
///
/// # Errors
///
/// A message if the bytes are not a GFF or not a usable IFO.
pub fn ifo_shape(bytes: &[u8]) -> Result<String, String> {
    let gff = parse_gff_for_view(bytes)?;
    let ifo = Ifo::from_gff(&gff).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = writeln!(out, "format: ifo");
    let _ = writeln!(out, "areas: {}", ifo.areas.len());
    // The entry fields are required, so a successful read means all are there.
    let _ = writeln!(out, "entry_area: {}", yes_no(!ifo.entry_area.is_empty()));
    let _ = writeln!(out, "entry_position: yes");
    let _ = writeln!(out, "entry_direction: yes");
    let _ = writeln!(out, "tag: {}", yes_no(ifo.tag.is_some()));
    let _ = writeln!(out, "name: {}", yes_no(ifo.name.is_some()));
    let _ = writeln!(out, "root_fields: {}", ifo.fields.fields.len());
    write_note_counts(&mut out, &ifo.notes);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::FileType;

    #[test]
    fn twoda_shape_counts() {
        let mut t = TwoDa::new(vec!["A".into(), "B".into()]);
        t.push_row(vec![None, Some("x".into())]);
        t.push_row(vec![None, None]);
        assert_eq!(
            twoda_shape(&t),
            "format: 2da\ncolumns: 2\nrows: 2\ncells: 4\nempty_cells: 3\n"
        );
    }

    #[test]
    fn gff_shape_counts_and_prints_no_values() {
        let mut child = Struct::new(1);
        child.push("Secret", Value::ExoString("do-not-print".into()));
        let mut g = Gff::new(FileType::from_tag("UTC ").unwrap());
        g.root.push("A", Value::Byte(1));
        g.root.push("C", Value::Struct(Box::new(child.clone())));
        g.root.push("L", Value::List(vec![child.clone(), child]));
        let s = gff_shape_of(&g);
        assert_eq!(s.structs, 4);
        assert_eq!(s.fields, 6);
        assert_eq!(s.lists, 1);
        assert_eq!(s.max_depth, 1);
        assert_eq!(s.distinct_labels, 4);
        assert_eq!(s.by_type["cexostring"], 3);
        let text = gff_shape(&g);
        assert!(text.contains("file_type: \"UTC \""));
        assert!(!text.contains("do-not-print"));
        assert!(!text.contains("Secret"));
    }
}
