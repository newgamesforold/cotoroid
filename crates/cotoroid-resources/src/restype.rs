// SPDX-License-Identifier: GPL-3.0-or-later

//! The resource type registry (`specs/resources.md` section 2, rules T1 to T3).
//!
//! This module is dependency-free (apart from `serde`). `cotoroid-formats` does
//! not depend on this crate; archive providers here map its raw `u16` ids with
//! [`ResourceType::from_id`].
//!
//! * Ids and extensions follow the table in the spec (xoreos `FileType`,
//!   KotOR.js `ResourceTypes`, PyKotor `ResourceType`).
//! * Unknown ids are kept as [`ResourceType::Unknown`], never dropped or
//!   renumbered (T1). Ids are exact: no alias normalisation on read.
//! * `2011` is `mod` and `2057` is `sav` (T2).
//! * Extension matching is ASCII case-insensitive (T1, T3).
//! * Equality, ordering and hashing go by **numeric id**, so
//!   `Unknown(3)` equals [`ResourceType::Tga`] and sorted listings are in
//!   `(type id, resref)` order as required by spec section 6.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

use serde::{Serialize, Serializer};

macro_rules! resource_types {
    ($( $variant:ident = $id:literal, $ext:literal; )+) => {
        /// A resource type: a numeric id with a canonical file extension, or an
        /// id the registry does not know.
        #[derive(Debug, Clone, Copy)]
        #[non_exhaustive]
        pub enum ResourceType {
            $( #[doc = concat!("Type id ", stringify!($id), ", extension `", $ext, "`.")] $variant, )+
            /// An id that is not in the registry. Kept exactly (T1).
            Unknown(u16),
        }

        impl ResourceType {
            /// Every registered type, in ascending id order.
            pub const KNOWN: &'static [ResourceType] = &[ $( ResourceType::$variant, )+ ];

            /// Maps a numeric id to a type; ids outside the registry become
            /// [`ResourceType::Unknown`].
            #[must_use]
            pub const fn from_id(id: u16) -> Self {
                match id {
                    $( $id => ResourceType::$variant, )+
                    other => ResourceType::Unknown(other),
                }
            }

            /// The numeric id.
            #[must_use]
            pub const fn id(self) -> u16 {
                match self {
                    $( ResourceType::$variant => $id, )+
                    ResourceType::Unknown(id) => id,
                }
            }

            /// The canonical lowercase extension, `None` for unknown ids.
            #[must_use]
            pub const fn extension(self) -> Option<&'static str> {
                match self {
                    $( ResourceType::$variant => Some($ext), )+
                    ResourceType::Unknown(id) => match Self::from_id(id) {
                        ResourceType::Unknown(_) => None,
                        known => known.extension(),
                    },
                }
            }
        }
    };
}

// Order: ascending id. Source: specs/resources.md section 2 (table plus the
// note on 3005). Rows other than those marked "Seen" in the spec are listed by
// X, J and P with the same id but are not verified against an install; the
// real histogram comes from probing real installs.
resource_types! {
    Res = 0, "res";
    Bmp = 1, "bmp";
    Tga = 3, "tga";
    Wav = 4, "wav";
    Plt = 6, "plt";
    Ini = 7, "ini";
    Bmu = 8, "bmu";
    Txt = 10, "txt";
    Mdl = 2002, "mdl";
    Nss = 2009, "nss";
    Ncs = 2010, "ncs";
    Mod = 2011, "mod";
    Are = 2012, "are";
    Set = 2013, "set";
    Ifo = 2014, "ifo";
    Bic = 2015, "bic";
    Wok = 2016, "wok";
    TwoDa = 2017, "2da";
    Tlk = 2018, "tlk";
    Txi = 2022, "txi";
    Git = 2023, "git";
    Bti = 2024, "bti";
    Uti = 2025, "uti";
    Btc = 2026, "btc";
    Utc = 2027, "utc";
    Dlg = 2029, "dlg";
    Itp = 2030, "itp";
    Utt = 2032, "utt";
    Dds = 2033, "dds";
    Uts = 2035, "uts";
    Ltr = 2036, "ltr";
    Gff = 2037, "gff";
    Fac = 2038, "fac";
    Ute = 2040, "ute";
    Utd = 2042, "utd";
    Utp = 2044, "utp";
    Dft = 2045, "dft";
    Gic = 2046, "gic";
    Gui = 2047, "gui";
    Utm = 2051, "utm";
    Dwk = 2052, "dwk";
    Pwk = 2053, "pwk";
    Jrl = 2056, "jrl";
    Sav = 2057, "sav";
    Utw = 2058, "utw";
    Ssf = 2060, "ssf";
    Bik = 2063, "bik";
    Ndb = 2064, "ndb";
    Ptm = 2065, "ptm";
    Ptt = 2066, "ptt";
    Lyt = 3000, "lyt";
    Vis = 3001, "vis";
    Rim = 3002, "rim";
    Pth = 3003, "pth";
    Lip = 3004, "lip";
    // Section 2 note: registered, but KotOR I walkmeshes are wok/dwk/pwk, so
    // do not assume it occurs.
    Bwm = 3005, "bwm";
    Txb = 3006, "txb";
    Tpc = 3007, "tpc";
    Mdx = 3008, "mdx";
    Erf = 9997, "erf";
    Bif = 9998, "bif";
    Key = 9999, "key";
    // No archive holds this type: KotOR II's music and voices have some loose
    // files of it (ADR-0007 amendment 7). The id is the one xoreos gives it.
    Mp3 = 25014, "mp3";
}

// TODO(specs/resources.md section 2): the spec table lists no ids beyond the
// rows above. Ids that X, J or P define for other games stay `Unknown(id)`
// until probe P-TYPES shows them in a KotOR I install.

impl ResourceType {
    /// The types a sound, a voice or a piece of music may have, in the order
    /// they are looked up: a name that exists as more than one type is the
    /// first of them, in whatever layer it is (ADR-0007 amendment 7).
    pub const AUDIO: [Self; 3] = [Self::Wav, Self::Bmu, Self::Mp3];

    /// Parses a file extension (without the dot), ASCII case-insensitively.
    /// Accepts the alias `dtf` for [`ResourceType::Dft`] (section 2 notes).
    /// Returns `None` for an extension that is not registered (T3: such a
    /// loose file is ignored).
    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        let lower = ext.to_ascii_lowercase();
        if lower == "dtf" {
            return Some(Self::Dft);
        }
        Self::KNOWN
            .iter()
            .copied()
            .find(|t| t.extension() == Some(lower.as_str()))
    }

    /// Whether the id is in the registry.
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.extension().is_some()
    }
}

impl PartialEq for ResourceType {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl Eq for ResourceType {}

impl PartialOrd for ResourceType {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ResourceType {
    fn cmp(&self, other: &Self) -> Ordering {
        self.id().cmp(&other.id())
    }
}

impl Hash for ResourceType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id().hash(state);
    }
}

impl From<u16> for ResourceType {
    fn from(id: u16) -> Self {
        Self::from_id(id)
    }
}

impl fmt::Display for ResourceType {
    /// The extension, or `#<id>` for an unknown id.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.extension() {
            Some(ext) => f.write_str(ext),
            None => write!(f, "#{}", self.id()),
        }
    }
}

impl Serialize for ResourceType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_2011_is_mod_and_2057_is_sav() {
        assert_eq!(ResourceType::from_id(2011), ResourceType::Mod);
        assert_eq!(ResourceType::from_id(2011).extension(), Some("mod"));
        assert_eq!(ResourceType::from_id(2057), ResourceType::Sav);
        assert_eq!(ResourceType::from_id(2057).extension(), Some("sav"));
        assert_eq!(ResourceType::from_extension("MOD"), Some(ResourceType::Mod));
        assert_eq!(ResourceType::from_extension("sav"), Some(ResourceType::Sav));
    }

    #[test]
    fn unknown_type_ids_are_kept() {
        for id in [1_u16, 5, 2000, 2061, 4999, 60000, u16::MAX] {
            let t = ResourceType::from_id(id);
            assert_eq!(t.id(), id);
            if !t.is_known() {
                assert!(matches!(t, ResourceType::Unknown(x) if x == id));
                assert_eq!(t.extension(), None);
                assert_eq!(t.to_string(), format!("#{id}"));
            }
        }
        assert!(!ResourceType::from_id(5).is_known());
        assert!(ResourceType::from_id(60000).extension().is_none());
    }

    #[test]
    fn registry_round_trips_and_is_ascending() {
        let mut prev: Option<u16> = None;
        for t in ResourceType::KNOWN {
            assert_eq!(ResourceType::from_id(t.id()), *t);
            let ext = t.extension().expect("known type has an extension");
            assert_eq!(ResourceType::from_extension(ext), Some(*t));
            assert_eq!(ResourceType::from_extension(&ext.to_uppercase()), Some(*t));
            if let Some(p) = prev {
                assert!(p < t.id(), "ids must be strictly ascending");
            }
            prev = Some(t.id());
        }
        assert_eq!(ResourceType::KNOWN.len(), 63);
    }

    #[test]
    fn spec_spot_checks() {
        assert_eq!(
            ResourceType::from_extension("2da"),
            Some(ResourceType::TwoDa)
        );
        assert_eq!(ResourceType::TwoDa.id(), 2017);
        assert_eq!(ResourceType::Tpc.id(), 3007);
        assert_eq!(ResourceType::Tga.id(), 3);
        assert_eq!(ResourceType::Bik.id(), 2063);
        assert_eq!(ResourceType::from_extension("MP3"), Some(ResourceType::Mp3));
        assert_eq!(ResourceType::from_extension("dtf"), Some(ResourceType::Dft));
        assert_eq!(ResourceType::from_extension("docx"), None);
        assert_eq!(ResourceType::from_extension(""), None);
    }

    #[test]
    fn equality_and_order_go_by_id() {
        assert_eq!(ResourceType::Unknown(3), ResourceType::Tga);
        assert!(ResourceType::Tga < ResourceType::Mdl);
        assert!(ResourceType::Mdx < ResourceType::Unknown(9000));
    }
}
