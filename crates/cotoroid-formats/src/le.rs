// SPDX-License-Identifier: GPL-3.0-or-later

//! A tiny bounds-checked little-endian reader shared by the binary readers
//! of this crate. Every method returns `None` instead of panicking when the
//! input is too short.

/// A forward-only cursor over a byte slice.
#[derive(Debug, Clone)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// A reader positioned at `pos` (clamped to the end of the input).
    pub(crate) fn at(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos: pos.min(data.len()),
        }
    }

    pub(crate) fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let out = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(out)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        self.array::<4>().map(u32::from_le_bytes)
    }

    pub(crate) fn i32(&mut self) -> Option<i32> {
        self.array::<4>().map(i32::from_le_bytes)
    }

    pub(crate) fn f32(&mut self) -> Option<f32> {
        self.array::<4>().map(f32::from_le_bytes)
    }

    pub(crate) fn f32x3(&mut self) -> Option<[f32; 3]> {
        Some([self.f32()?, self.f32()?, self.f32()?])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_stops_at_the_end() {
        let data = [1, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 9];
        let mut r = Reader::at(&data, 0);
        assert_eq!(r.u32(), Some(1));
        assert_eq!(r.i32(), Some(-1));
        assert_eq!(r.u32(), None);
        assert_eq!(r.take(1), Some(&[9][..]), "a failed read does not advance");
        assert_eq!(Reader::at(&data, 99).u32(), None);
    }
}
