// SPDX-License-Identifier: GPL-3.0-or-later

//! A minimal glTF 2.0 binary writer: a growing binary buffer with buffer
//! views and accessors, and the GLB container.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};

use serde::Serialize;
use serde_json::Value;

use crate::AssetError;

pub(crate) const COMPONENT_UNSIGNED_SHORT: u32 = 5123;
pub(crate) const COMPONENT_FLOAT: u32 = 5126;
pub(crate) const TARGET_ARRAY_BUFFER: u32 = 34962;
pub(crate) const TARGET_ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// What makes two accessors the same, besides the bytes: component type,
/// element kind, bounds or not, buffer view target and how many bytes. The
/// first is a hash of the bytes.
type SharedKey = (u64, u32, &'static str, bool, Option<u32>, usize);

/// A buffer view. The fields of this and of the other records are in the order
/// of their names, as in a [`serde_json::Value`]. A creature has tens of
/// thousands of these, and as maps they took most of the time to convert it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    buffer: u32,
    byte_length: usize,
    pub(crate) byte_offset: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<u32>,
}

/// An accessor.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Accessor {
    buffer_view: usize,
    pub(crate) component_type: u32,
    pub(crate) count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) max: Option<Vec<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) min: Option<Vec<f64>>,
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Debug, Serialize)]
struct Sampler {
    input: usize,
    interpolation: &'static str,
    output: usize,
}

#[derive(Debug, Serialize)]
struct Target {
    node: usize,
    path: &'static str,
}

#[derive(Debug, Serialize)]
struct Channel {
    sampler: usize,
    target: Target,
}

/// The channels of an animation, each with a sampler of its own.
#[derive(Debug, Default)]
pub(crate) struct Tracks {
    channels: Vec<Channel>,
    samplers: Vec<Sampler>,
}

impl Tracks {
    /// Moves the `path` of `node` through the values of accessor `output` at
    /// the times of accessor `input`.
    pub(crate) fn add(&mut self, input: usize, output: usize, node: usize, path: &'static str) {
        self.channels.push(Channel {
            sampler: self.samplers.len(),
            target: Target { node, path },
        });
        self.samplers.push(Sampler {
            input,
            interpolation: "LINEAR",
            output,
        });
    }

    pub(crate) fn len(&self) -> usize {
        self.channels.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    /// The animation that they make. `extras` is left out if there are none.
    pub(crate) fn named(self, name: String, extras: Option<Value>) -> Clip {
        Clip {
            channels: self.channels,
            extras,
            name,
            samplers: self.samplers,
        }
    }
}

/// An animation.
#[derive(Debug, Serialize)]
pub(crate) struct Clip {
    channels: Vec<Channel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extras: Option<Value>,
    name: String,
    samplers: Vec<Sampler>,
}

/// One entry of a glTF document.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum Part {
    Value(Value),
    Views(Vec<View>),
    Accessors(Vec<Accessor>),
    Clips(Vec<Clip>),
}

/// The binary buffer of a glTF asset and the views and accessors into it.
///
/// An accessor whose data, type and target equal an earlier one is not written again: `add_f32`
/// and `add_u16` return the earlier index (converter version 17). A creature model has tens of
/// thousands of animation channels, most with the same few key times or the same constant
/// value, and the importer parses every accessor.
#[derive(Debug, Default)]
pub(crate) struct Buffers {
    bin: Vec<u8>,
    views: Vec<View>,
    accessors: Vec<Accessor>,
    shared: BTreeMap<SharedKey, usize>,
}

impl Buffers {
    /// The views, the accessors and the bytes.
    pub(crate) fn into_parts(self) -> (Vec<View>, Vec<Accessor>, Vec<u8>) {
        (self.views, self.accessors, self.bin)
    }

    #[cfg(test)]
    pub(crate) fn views(&self) -> &[View] {
        &self.views
    }

    #[cfg(test)]
    pub(crate) fn accessors(&self) -> &[Accessor] {
        &self.accessors
    }

    #[cfg(test)]
    pub(crate) fn bin(&self) -> &[u8] {
        &self.bin
    }

    /// An accessor that was written before with the same data, type and target.
    fn find(&self, key: &SharedKey, bytes: &[u8]) -> Option<usize> {
        let found = *self.shared.get(key)?;
        let view = self.views.get(self.accessors.get(found)?.buffer_view)?;
        let there = self.bin.get(view.byte_offset..)?.get(..bytes.len())?;
        (there == bytes).then_some(found)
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
        self.views.push(View {
            buffer: 0,
            byte_length: bytes.len(),
            byte_offset: offset,
            target,
        });
        Ok(self.views.len() - 1)
    }

    fn add_accessor(
        &mut self,
        view: usize,
        component_type: u32,
        count: usize,
        kind: &'static str,
        min_max: Option<(Vec<f64>, Vec<f64>)>,
    ) -> usize {
        let (min, max) = min_max.unzip();
        self.accessors.push(Accessor {
            buffer_view: view,
            component_type,
            count,
            max,
            min,
            kind,
        });
        self.accessors.len() - 1
    }

    /// Adds `data` (`width` floats per element) as a float accessor of type
    /// `kind` (`VEC3`, ...). With `bounds`, writes the min/max glTF requires
    /// for positions.
    pub(crate) fn add_f32(
        &mut self,
        data: &[f32],
        width: usize,
        kind: &'static str,
        bounds: bool,
        target: Option<u32>,
    ) -> Result<usize, AssetError> {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let key: SharedKey = (
            hash(&bytes),
            COMPONENT_FLOAT,
            kind,
            bounds,
            target,
            bytes.len(),
        );
        if let Some(found) = self.find(&key, &bytes) {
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
        kind: &'static str,
        target: Option<u32>,
    ) -> Result<usize, AssetError> {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let key: SharedKey = (
            hash(&bytes),
            COMPONENT_UNSIGNED_SHORT,
            kind,
            false,
            target,
            bytes.len(),
        );
        if let Some(found) = self.find(&key, &bytes) {
            return Ok(found);
        }
        let view = self.add_view(&bytes, target)?;
        let count = data.len().checked_div(width).unwrap_or(0);
        let accessor = self.add_accessor(view, COMPONENT_UNSIGNED_SHORT, count, kind, None);
        self.shared.insert(key, accessor);
        Ok(accessor)
    }
}

/// The same for the same bytes on every computer: the hasher has no random part.
fn hash(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// Writes a GLB: header, JSON chunk (space padded) and, when `bin` is not
/// empty, a BIN chunk (zero padded), all 4-byte aligned.
pub(crate) fn write_glb(json: &impl Serialize, bin: &[u8]) -> Result<Vec<u8>, AssetError> {
    // Header and length of the first chunk, which are known at the end.
    let mut out = vec![0; 20];
    serde_json::to_writer(&mut out, json).map_err(|e| AssetError::Index(e.to_string()))?;
    out.resize(out.len().next_multiple_of(4), b' ');
    let text = out.len() - 20;
    if !bin.is_empty() {
        let padded = bin.len().next_multiple_of(4);
        out.reserve_exact(8 + padded);
        out.extend_from_slice(&u32::try_from(padded).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(bin);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let total = u32::try_from(out.len()).map_err(|_| AssetError::TooLarge("GLB over 4 GiB"))?;
    out[..4].copy_from_slice(b"glTF");
    out[4..8].copy_from_slice(&2_u32.to_le_bytes());
    out[8..12].copy_from_slice(&total.to_le_bytes());
    out[12..16].copy_from_slice(&u32::try_from(text).unwrap_or(0).to_le_bytes());
    out[16..20].copy_from_slice(b"JSON");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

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
        assert_eq!(acc.count, 2);
        assert_eq!(acc.min, Some(vec![-1.0, 1.0, 0.5]));
        assert_eq!(acc.max, Some(vec![0.0, 5.0, 2.0]));
        let i = b
            .add_u16(&[0, 1, 2], 1, "SCALAR", Some(TARGET_ELEMENT_ARRAY_BUFFER))
            .unwrap();
        assert_eq!(b.accessors()[i].count, 3);
        // The second view starts on a 4-byte boundary.
        assert_eq!(b.views()[1].byte_offset % 4, 0);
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
        assert_eq!(b.accessors()[i1].component_type, COMPONENT_UNSIGNED_SHORT);
    }
}
