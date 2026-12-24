// SPDX-License-Identifier: GPL-3.0-or-later

//! A minimal glTF 2.0 binary writer: a growing binary buffer with buffer
//! views and accessors, and the GLB container.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::AssetError;

pub(crate) const COMPONENT_UNSIGNED_SHORT: u32 = 5123;
pub(crate) const COMPONENT_FLOAT: u32 = 5126;
pub(crate) const TARGET_ARRAY_BUFFER: u32 = 34962;
pub(crate) const TARGET_ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// What makes two accessors the same: component type, element kind, bounds or not, buffer view
/// target and the bytes.
type SharedKey = (u32, String, bool, Option<u32>, Vec<u8>);

/// The binary buffer of a glTF asset and the views and accessors into it.
///
/// An accessor whose data, type and target equal an earlier one is not written again: `add_f32`
/// and `add_u16` return the earlier index (converter version 17). A creature model has tens of
/// thousands of animation channels, most with the same few key times or the same constant
/// value, and the importer parses every accessor.
#[derive(Debug, Default)]
pub(crate) struct Buffers {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    shared: BTreeMap<SharedKey, usize>,
}

impl Buffers {
    pub(crate) fn is_empty(&self) -> bool {
        self.bin.is_empty()
    }

    pub(crate) fn views(&self) -> &[Value] {
        &self.views
    }

    pub(crate) fn accessors(&self) -> &[Value] {
        &self.accessors
    }

    pub(crate) fn bin(&self) -> &[u8] {
        &self.bin
    }

    fn add_view(&mut self, bytes: &[u8], target: Option<u32>) -> Result<usize, AssetError> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        if u32::try_from(self.bin.len()).is_err() {
            return Err(AssetError::TooLarge("binary buffer over 4 GiB"));
        }
        let mut view = json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": bytes.len(),
        });
        if let (Some(t), Some(obj)) = (target, view.as_object_mut()) {
            obj.insert("target".into(), json!(t));
        }
        self.views.push(view);
        Ok(self.views.len() - 1)
    }

    fn add_accessor(
        &mut self,
        view: usize,
        component_type: u32,
        count: usize,
        kind: &str,
        min_max: Option<(Vec<f64>, Vec<f64>)>,
    ) -> usize {
        let mut acc = json!({
            "bufferView": view,
            "componentType": component_type,
            "count": count,
            "type": kind,
        });
        if let (Some((min, max)), Some(obj)) = (min_max, acc.as_object_mut()) {
            obj.insert("min".into(), json!(min));
            obj.insert("max".into(), json!(max));
        }
        self.accessors.push(acc);
        self.accessors.len() - 1
    }

    /// Adds `data` (`width` floats per element) as a float accessor of type
    /// `kind` (`VEC3`, ...). With `bounds`, writes the min/max glTF requires
    /// for positions.
    pub(crate) fn add_f32(
        &mut self,
        data: &[f32],
        width: usize,
        kind: &str,
        bounds: bool,
        target: Option<u32>,
    ) -> Result<usize, AssetError> {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let key: SharedKey = (
            COMPONENT_FLOAT,
            kind.to_owned(),
            bounds,
            target,
            bytes.clone(),
        );
        if let Some(&found) = self.shared.get(&key) {
            return Ok(found);
        }
        let view = self.add_view(&bytes, target)?;
        let count = data.len().checked_div(width).unwrap_or(0);
        let min_max = if bounds && count > 0 {
            let mut min = vec![f64::INFINITY; width];
            let mut max = vec![f64::NEG_INFINITY; width];
            for chunk in data.chunks_exact(width) {
                for (k, v) in chunk.iter().enumerate() {
                    let v = f64::from(*v);
                    if let (Some(lo), Some(hi)) = (min.get_mut(k), max.get_mut(k)) {
                        *lo = lo.min(v);
                        *hi = hi.max(v);
                    }
                }
            }
            Some((min, max))
        } else {
            None
        };
        let accessor = self.add_accessor(view, COMPONENT_FLOAT, count, kind, min_max);
        self.shared.insert(key, accessor);
        Ok(accessor)
    }

    /// Adds unsigned 16-bit values (`width` per element) as an accessor.
    pub(crate) fn add_u16(
        &mut self,
        data: &[u16],
        width: usize,
        kind: &str,
        target: Option<u32>,
    ) -> Result<usize, AssetError> {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let key: SharedKey = (
            COMPONENT_UNSIGNED_SHORT,
            kind.to_owned(),
            false,
            target,
            bytes.clone(),
        );
        if let Some(&found) = self.shared.get(&key) {
            return Ok(found);
        }
        let view = self.add_view(&bytes, target)?;
        let count = data.len().checked_div(width).unwrap_or(0);
        let accessor = self.add_accessor(view, COMPONENT_UNSIGNED_SHORT, count, kind, None);
        self.shared.insert(key, accessor);
        Ok(accessor)
    }
}

/// Writes a GLB: header, JSON chunk (space padded) and, when `bin` is not
/// empty, a BIN chunk (zero padded), all 4-byte aligned.
pub(crate) fn write_glb(json: &Value, bin: &[u8]) -> Result<Vec<u8>, AssetError> {
    let mut text = serde_json::to_vec(json).map_err(|e| AssetError::Index(e.to_string()))?;
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut bin = bin.to_vec();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut total = 12 + 8 + text.len();
    if !bin.is_empty() {
        total += 8 + bin.len();
    }
    let total32 = u32::try_from(total).map_err(|_| AssetError::TooLarge("GLB over 4 GiB"))?;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2_u32.to_le_bytes());
    out.extend_from_slice(&total32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(text.len()).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&text);
    if !bin.is_empty() {
        out.extend_from_slice(&u32::try_from(bin.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glb_container_is_aligned_and_sized() {
        let glb = write_glb(&json!({"asset": {"version": "2.0"}}), &[1, 2, 3]).unwrap();
        assert_eq!(&glb[..4], b"glTF");
        assert_eq!(glb.len() % 4, 0);
        let total = u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize;
        assert_eq!(total, glb.len());
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        assert_eq!(&glb[16..20], b"JSON");
        assert_eq!(json_len % 4, 0);
        let bin_at = 20 + json_len;
        assert_eq!(&glb[bin_at + 4..bin_at + 8], b"BIN\0");
        assert_eq!(&glb[bin_at + 8..bin_at + 11], &[1, 2, 3]);
        assert_eq!(glb[bin_at + 11], 0);
    }

    #[test]
    fn no_bin_chunk_when_empty() {
        let glb = write_glb(&json!({}), &[]).unwrap();
        assert_eq!(glb.len(), 12 + 8 + 4);
    }

    #[test]
    fn accessors_carry_bounds_and_counts() {
        let mut b = Buffers::default();
        let a = b
            .add_f32(&[0.0, 1.0, 2.0, -1.0, 5.0, 0.5], 3, "VEC3", true, None)
            .unwrap();
        let acc = &b.accessors()[a];
        assert_eq!(acc["count"], 2);
        assert_eq!(acc["min"], json!([-1.0, 1.0, 0.5]));
        assert_eq!(acc["max"], json!([0.0, 5.0, 2.0]));
        let i = b
            .add_u16(&[0, 1, 2], 1, "SCALAR", Some(TARGET_ELEMENT_ARRAY_BUFFER))
            .unwrap();
        assert_eq!(b.accessors()[i]["count"], 3);
        // The second view starts on a 4-byte boundary.
        assert_eq!(b.views()[1]["byteOffset"].as_u64().unwrap() % 4, 0);
    }

    #[test]
    fn equal_accessors_are_written_once() {
        let mut b = Buffers::default();
        let times = [0.0_f32, 0.5, 1.0];
        let a = b.add_f32(&times, 1, "SCALAR", true, None).unwrap();
        let bytes_after_first = b.bin().len();
        // The same data, type and target: the first accessor again, nothing written.
        assert_eq!(b.add_f32(&times, 1, "SCALAR", true, None).unwrap(), a);
        assert_eq!(b.bin().len(), bytes_after_first);
        assert_eq!(b.accessors().len(), 1);
        assert_eq!(b.views().len(), 1);
        // Another target, another bounds setting, other data or another type: a new accessor.
        let by_target = b
            .add_f32(&times, 1, "SCALAR", true, Some(TARGET_ARRAY_BUFFER))
            .unwrap();
        let by_bounds = b.add_f32(&times, 1, "SCALAR", false, None).unwrap();
        let by_data = b
            .add_f32(&[0.0, 0.5, 2.0], 1, "SCALAR", true, None)
            .unwrap();
        let by_kind = b.add_f32(&[0.0, 0.5, 1.0], 3, "VEC3", true, None).unwrap();
        let all = [a, by_target, by_bounds, by_data, by_kind];
        for (i, x) in all.iter().enumerate() {
            for y in &all[i + 1..] {
                assert_ne!(x, y);
            }
        }
        // The 16-bit indices share the same way, apart from the float data of equal bytes.
        let i1 = b
            .add_u16(&[0, 1, 2], 1, "SCALAR", Some(TARGET_ELEMENT_ARRAY_BUFFER))
            .unwrap();
        let i2 = b
            .add_u16(&[0, 1, 2], 1, "SCALAR", Some(TARGET_ELEMENT_ARRAY_BUFFER))
            .unwrap();
        assert_eq!(i1, i2);
        assert_eq!(b.accessors()[i1]["componentType"], COMPONENT_UNSIGNED_SHORT);
    }
}
