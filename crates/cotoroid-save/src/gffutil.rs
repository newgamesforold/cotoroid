// SPDX-License-Identifier: GPL-3.0-or-later

//! Small helpers shared by the typed views of the GFF files of a save.

use cotoroid_formats::gff::{FileType, Gff, Struct, Value};

use crate::error::{FileKind, SaveError};

/// Parse `bytes` as a GFF and check its type tag (`NFO `, `GVT `, ...).
pub(crate) fn parse_gff(bytes: &[u8], file: FileKind, tag: &[u8; 4]) -> Result<Gff, SaveError> {
    let gff = Gff::parse(bytes).map_err(|source| SaveError::Gff { file, source })?;
    if &gff.file_type.0 != tag {
        return Err(SaveError::WrongFileType {
            file,
            found: gff.file_type.0,
        });
    }
    Ok(gff)
}

/// A new GFF with the given 4-byte tag.
pub(crate) fn new_gff(tag: &[u8; 4]) -> Gff {
    Gff::new(FileType(*tag))
}

/// Any integer-typed field, widened.
pub(crate) fn int(s: &Struct, label: &str) -> Option<i128> {
    s.get(label).and_then(Value::as_integer)
}

/// A required integer field that fits `T`.
pub(crate) fn req_int<T: TryFrom<i128>>(
    s: &Struct,
    file: FileKind,
    label: &'static str,
) -> Result<T, SaveError> {
    match s.get(label) {
        None => Err(SaveError::MissingField { file, label }),
        Some(v) => v
            .as_integer()
            .and_then(|i| T::try_from(i).ok())
            .ok_or(SaveError::WrongFieldType { file, label }),
    }
}

/// An optional integer field that fits `T`; a wrong type is an error.
pub(crate) fn opt_int<T: TryFrom<i128>>(
    s: &Struct,
    file: FileKind,
    label: &'static str,
) -> Result<Option<T>, SaveError> {
    match s.get(label) {
        None => Ok(None),
        Some(v) => v
            .as_integer()
            .and_then(|i| T::try_from(i).ok())
            .map(Some)
            .ok_or(SaveError::WrongFieldType { file, label }),
    }
}

/// A required string field (`CExoString`).
pub(crate) fn req_string(
    s: &Struct,
    file: FileKind,
    label: &'static str,
) -> Result<String, SaveError> {
    match s.get(label) {
        None => Err(SaveError::MissingField { file, label }),
        Some(Value::ExoString(v)) => Ok(v.clone()),
        Some(_) => Err(SaveError::WrongFieldType { file, label }),
    }
}

/// An optional string field.
pub(crate) fn opt_string(
    s: &Struct,
    file: FileKind,
    label: &'static str,
) -> Result<Option<String>, SaveError> {
    match s.get(label) {
        None => Ok(None),
        Some(Value::ExoString(v)) => Ok(Some(v.clone())),
        Some(_) => Err(SaveError::WrongFieldType { file, label }),
    }
}

/// A required list field, checked against `max` entries.
pub(crate) fn req_list<'a>(
    s: &'a Struct,
    file: FileKind,
    label: &'static str,
    max: usize,
) -> Result<&'a [Struct], SaveError> {
    match s.get(label) {
        None => Err(SaveError::MissingField { file, label }),
        Some(Value::List(l)) => {
            if l.len() > max {
                Err(SaveError::TooMany {
                    file,
                    what: label,
                    count: l.len(),
                    max,
                })
            } else {
                Ok(l)
            }
        }
        Some(_) => Err(SaveError::WrongFieldType { file, label }),
    }
}

/// An optional list field, checked against `max` entries.
pub(crate) fn opt_list<'a>(
    s: &'a Struct,
    file: FileKind,
    label: &'static str,
    max: usize,
) -> Result<Option<&'a [Struct]>, SaveError> {
    match s.get(label) {
        None => Ok(None),
        Some(Value::List(l)) => {
            if l.len() > max {
                Err(SaveError::TooMany {
                    file,
                    what: label,
                    count: l.len(),
                    max,
                })
            } else {
                Ok(Some(l))
            }
        }
        Some(_) => Err(SaveError::WrongFieldType { file, label }),
    }
}

/// ASCII-lowercase text (the load-boundary normalisation for resrefs, module
/// names and variable names).
pub(crate) fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}
