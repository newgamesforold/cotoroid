// SPDX-License-Identifier: GPL-3.0-or-later
//! Hand assembly of GFF files for tests.
//!
//! This builder lays sections out exactly as the format describes, from raw
//! tables, and shares no code with the crate's writer. Tests state every
//! struct, field, label and byte of field data explicitly.

#![allow(unreachable_pub, dead_code, clippy::unwrap_used)]

/// Raw tables of a GFF file.
#[derive(Clone)]
pub struct Raw {
    pub file_type: [u8; 4],
    pub version: [u8; 4],
    /// `(id, data_or_offset, field_count)`
    pub structs: Vec<(u32, u32, u32)>,
    /// `(type, label_index, data_or_offset)`
    pub fields: Vec<(u32, u32, u32)>,
    pub labels: Vec<Vec<u8>>,
    pub field_data: Vec<u8>,
    pub field_indices: Vec<u32>,
    pub list_indices: Vec<u32>,
}

impl Raw {
    pub fn new(file_type: &[u8; 4]) -> Self {
        Self {
            file_type: *file_type,
            version: *b"V3.2",
            structs: Vec::new(),
            fields: Vec::new(),
            labels: Vec::new(),
            field_data: Vec::new(),
            field_indices: Vec::new(),
            list_indices: Vec::new(),
        }
    }

    /// Single root struct (id `0xFFFFFFFF`) whose fields are `fields`, each
    /// given as `(type, label, data)`; extra data goes to `field_data`.
    pub fn with_root_fields(file_type: &[u8; 4], fields: &[(u32, &str, u32)]) -> Self {
        let mut r = Self::new(file_type);
        for (i, (ty, label, data)) in fields.iter().enumerate() {
            let li = u32::try_from(r.labels.len()).unwrap();
            r.labels.push(label.as_bytes().to_vec());
            r.fields.push((*ty, li, *data));
            if fields.len() > 1 {
                r.field_indices.push(u32::try_from(i).unwrap());
            }
        }
        let count = u32::try_from(fields.len()).unwrap();
        // One field: index 0. Several: byte offset 0 into the index run.
        r.structs.push((u32::MAX, 0, count));
        r
    }

    pub fn build(&self) -> Vec<u8> {
        let structs_len = self.structs.len() * 12;
        let fields_len = self.fields.len() * 12;
        let labels_len = self.labels.len() * 16;
        let so = 56usize;
        let fo = so + structs_len;
        let lo = fo + fields_len;
        let fdo = lo + labels_len;
        let fio = fdo + self.field_data.len();
        let lio = fio + self.field_indices.len() * 4;
        let mut out = Vec::new();
        out.extend_from_slice(&self.file_type);
        out.extend_from_slice(&self.version);
        for v in [
            so,
            self.structs.len(),
            fo,
            self.fields.len(),
            lo,
            self.labels.len(),
            fdo,
            self.field_data.len(),
            fio,
            self.field_indices.len() * 4,
            lio,
            self.list_indices.len() * 4,
        ] {
            out.extend_from_slice(&u32::try_from(v).unwrap().to_le_bytes());
        }
        for (a, b, c) in &self.structs {
            for v in [a, b, c] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        for (a, b, c) in &self.fields {
            for v in [a, b, c] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        for l in &self.labels {
            let mut slot = [0u8; 16];
            slot[..l.len()].copy_from_slice(l);
            out.extend_from_slice(&slot);
        }
        out.extend_from_slice(&self.field_data);
        for v in &self.field_indices {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in &self.list_indices {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }
}

pub fn le32(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}
