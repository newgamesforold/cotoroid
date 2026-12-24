// SPDX-License-Identifier: GPL-3.0-or-later

//! Readers and writers for the original KotOR file formats.
//!
//! This crate is part of the deterministic simulation layer: it has no global
//! state and no clocks, and never panics on malformed input. Readers take
//! `&[u8]` and return a `Result`; the archive readers additionally accept any
//! `Read + Seek` so a single resource can be fetched from a large file
//! without loading it (the only I/O in the crate is through those traits;
//! it never opens a file itself).
//!
//! Implemented so far:
//!
//! * [`twoda`]: 2DA tables (binary `V2.b` read/write, text `V2.0` read).
//! * [`gff`]: GFF V3.2 generic file format (read/write).
//! * [`key`]: KEY V1 index (`chitin.key`), read/write.
//! * [`bif`]: BIFF V1 bulk archives, indexed read, whole-file write.
//! * [`erf`]: ERF/MOD/SAV/HAK V1.0 archives, indexed read, read/write.
//! * [`rim`]: RIM V1.0 archives, indexed read, read/write.
//! * [`mdl`]: binary MDL models with their MDX (node tree, meshes, skins,
//!   controllers, animations); [`mdl::ModelTiming`] reads animation timing
//!   without any geometry.
//! * [`tpc`]: TPC textures (DXT1/DXT5/RGB/RGBA/greyscale, mips, cube maps, TXI).
//! * [`tga`]: TGA images (uncompressed and RLE, true-colour and greyscale).
//! * [`tlk`]: TLK V3.0 talk tables, lazy indexed read and full read/write.
//! * [`lyt`], [`vis`]: area layouts and room visibility (text), read/write.
//! * [`walkmesh`]: BWM V1.0 walkmeshes (WOK, PWK, DWK), read/write and validation.
//! * [`ncs`]: NCS V1.0 compiled scripts: lossless decoder/encoder, control-flow
//!   checks, disassembler.
//! * [`dlg`], [`jrl`]: typed views over GFF for conversations and the quest
//!   journal (link validation, reachability, references), with [`gffview`]
//!   holding what the views share.
//! * [`wav`]: WAV headers (PCM, IMA ADPCM, MP3-in-WAV, the KotOR wrappers) and
//!   a header-only duration in milliseconds; no audio is decoded.
//! * [`lip`], [`ssf`]: lip-sync keyframes and sound-set tables, read/write.
//! * [`git`], [`are`], [`ifo`], [`blueprint`]: typed views over parsed GFFs
//!   (area objects, area properties, module info, object templates); the
//!   shared error and note types are in [`gffview`].
//!
//! [`resref`] holds the 16-byte resource reference shared by the archive
//! formats and [`archive`] the shared error type and limits. Resource type ids
//! are kept as raw `u16`; the registry that names them lives in
//! `cotoroid-resources`.
//!
//! The byte-level specifications live in `specs/formats/`.
//!
//! Strings in these formats are single-byte Windows-1252 text; see [`text`].

pub mod archive;
pub mod bif;
pub mod bik;
pub mod erf;
pub mod gff;
pub mod key;
pub mod mdl;
pub mod ncs;
pub mod resref;
pub mod rim;
pub mod text;
pub mod tga;
pub mod tpc;
pub mod twoda;

// Talk table, layouts, visibility, walkmeshes.
pub mod lyt;
pub mod tlk;
pub mod vis;
pub mod walkmesh;

// Dialogue, journal, audio headers, lip-sync, sound sets.
pub mod dlg;
pub mod gffview;
pub mod jrl;
pub mod lip;
pub mod lip_sampler;
pub mod ltr;
pub mod ssf;
pub mod wav;

// Typed GFF views (module, area, objects, templates).
pub mod are;
pub mod blueprint;
pub mod git;
pub mod ifo;

// Item templates.
pub mod uti;

// Store templates.
pub mod utm;

// Surface-material walkability (moved from cotoroid-cli).
pub mod surfacemat;

// Script hooks, script flags and local-variable tables.
pub mod scripthooks;

pub(crate) mod le;
pub(crate) mod textfmt;
