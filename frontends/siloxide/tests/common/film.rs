// SPDX-License-Identifier: GPL-3.0-or-later
//! A film in the format of the games, made by hand: one picture, light above and dark below, for as long as one wants.

/// Writes bits with the lowest first, as films have them.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    count: usize,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for place in 0..count {
            if self.count.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if place < 32 && value >> place & 1 != 0 {
                self.bytes[self.count / 8] |= 1 << (self.count % 8);
            }
            self.count += 1;
        }
    }
}

/// A picture of 16 by 16 pixels, of which the upper half is light.
fn picture() -> Vec<u8> {
    let mut bits = Bits::default();
    bits.put(0, 32);
    // Which codes are used: always the first.
    bits.put(0, 8 + 16 * 4 + 16 + 4);
    // Two blocks, both filled with one colour.
    for (value, count) in [
        (2, 10),
        (1, 1),
        (6, 4),
        (0, 10),
        (2, 10),
        (1, 1),
        (0xD, 4),
        (0xC, 4),
    ] {
        bits.put(value, count);
    }
    bits.bytes.resize(256, 0);
    bits.bytes
}

/// So many pictures, ten a second. All after the first are like it.
pub fn film(pictures: u32) -> Vec<u8> {
    let mut packets = vec![picture()];
    packets.resize(pictures as usize, vec![0; 256]);
    let mut out = b"BIKi".to_vec();
    let all: u32 = packets.iter().map(|packet| packet.len() as u32).sum();
    let head = 44 + 4 * pictures;
    let numbers = [head + all - 8, pictures, 256, pictures, 16, 16, 10, 1, 0, 0];
    out.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
    for place in 0..pictures {
        let at = head + place * 256;
        out.extend((at | u32::from(place == 0)).to_le_bytes());
    }
    out.extend(packets.concat());
    out
}
