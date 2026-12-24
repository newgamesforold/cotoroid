// SPDX-License-Identifier: GPL-3.0-or-later

//! Hard limits of the original-save reader (`specs/saves.md` section 8.2,
//! ADR-0008).
//!
//! Every number is the largest value seen in the owner's 225 real saves times
//! a safety factor of roughly 10 to 100, rounded. The limits are the only
//! thing between a hostile download and an allocation, so they are named
//! constants in one place and are tested at the boundary (limit and limit+1).

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

/// Directory entries examined in one save folder (observed 6).
pub const MAX_FOLDER_ENTRIES: usize = 64;
/// Directory levels below a discovery root that are searched for save folders
/// (the community pack needed 2; a pack taken in through `saves intake`
/// sits at `community/<source>/<pack-id>/` plus its own nesting, 5 levels).
pub const MAX_DISCOVERY_DEPTH: usize = 8;
/// Save folders accepted per discovery root (observed 221).
pub const MAX_SAVES_PER_ROOT: usize = 10_000;
/// Directory entries read from one directory while discovering saves.
pub const MAX_DISCOVERY_ENTRIES_PER_DIR: usize = 100_000;
/// Directories visited per discovery root.
pub const MAX_DISCOVERY_DIRS: usize = 100_000;

/// `savenfo.res` (observed max 1,697).
pub const MAX_SAVENFO_BYTES: u64 = MIB;
/// `GLOBALVARS.res` (observed max 57,666).
pub const MAX_GLOBALVARS_BYTES: u64 = 4 * MIB;
/// `PARTYTABLE.res` (observed max 30,726).
pub const MAX_PARTYTABLE_BYTES: u64 = 4 * MIB;
/// `pifo.ifo` (observed max 57,880).
pub const MAX_PIFO_BYTES: u64 = 8 * MIB;
/// `Screen.tga` (observed 196,626; never read, only its size is recorded).
pub const MAX_SCREEN_BYTES: u64 = 16 * MIB;
/// `SAVEGAME.sav` (observed max 18,706,944).
pub const MAX_SAVEGAME_BYTES: u64 = 256 * MIB;
/// Sum of the sizes of the files of one save folder (observed max 18,990,907).
pub const MAX_SAVE_TOTAL_BYTES: u64 = 320 * MIB;

/// ERF entries in the outer `SAVEGAME.sav` (observed max 53).
pub const MAX_OUTER_ENTRIES: usize = 1024;
/// ERF entries in a nested module archive (observed 3).
pub const MAX_NESTED_ENTRIES: usize = 256;
/// Levels of archive: `SAVEGAME.sav` is level 1, a module `.sav` inside it is
/// level 2. A `sav` entry is opened only while the new level is at most this.
pub const MAX_ERF_DEPTH: usize = 3;
/// Size of one ERF resource (observed max 3,000,836, a nested archive).
pub const MAX_RESOURCE_BYTES: u64 = 64 * MIB;

/// Names per global-variable category (observed 809).
pub const MAX_GLOBAL_NAMES: usize = 65_536;
/// Bytes of `ValBoolean` (observed 102).
pub const MAX_VAL_BOOLEAN_BYTES: usize = MAX_GLOBAL_NAMES / 8;
/// Bytes of `ValNumber` (observed 369).
pub const MAX_VAL_NUMBER_BYTES: usize = MAX_GLOBAL_NAMES;
/// Bytes of one location record: six little-endian `f32`.
pub const LOCATION_SLOT_BYTES: usize = 24;
/// Bytes of `ValLocation` (observed 2,400 = 100 slots).
pub const MAX_VAL_LOCATION_BYTES: usize = 4096 * LOCATION_SLOT_BYTES;
/// Strings in `CatString` / `ValString` (observed 2).
pub const MAX_GLOBAL_STRINGS: usize = 4096;
/// Length of a variable name (the CExoString limit; observed 21).
pub const MAX_VARIABLE_NAME_LEN: usize = 255;
/// Entries in one `PARTYTABLE` list (observed max 92).
pub const MAX_PT_LIST_ENTRIES: usize = 4096;
