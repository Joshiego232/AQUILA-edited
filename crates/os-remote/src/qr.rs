// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Small QR Code encoder (byte mode, ECC level M, versions 1 to 10) for showing the Remote address on screen.
//! It follows ISO/IEC 18004: data encoding, Reed-Solomon over GF(256), block interleaving, function patterns,
//! format/version information and mask 0. No external dependency.

/// A generated QR symbol: side length in modules and row-major dark/light modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Qr {
    pub size: usize,
    pub modules: Vec<bool>,
}

impl Qr {
    pub fn dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.modules[y * self.size + x]
    }
}

/// Data codewords, ECC codewords per block, and block sizes for level M, versions 1 to 10.
struct Spec {
    data_total: usize,
    ec_per_block: usize,
    blocks: &'static [(usize, usize)],
}

/// (count, data codewords each) for each group.
const SPECS: [Spec; 10] = [
    Spec { data_total: 16, ec_per_block: 10, blocks: &[(1, 16)] },
    Spec { data_total: 28, ec_per_block: 16, blocks: &[(1, 28)] },
    Spec { data_total: 44, ec_per_block: 26, blocks: &[(1, 44)] },
    Spec { data_total: 64, ec_per_block: 18, blocks: &[(2, 32)] },
    Spec { data_total: 86, ec_per_block: 24, blocks: &[(2, 43)] },
    Spec { data_total: 108, ec_per_block: 16, blocks: &[(4, 27)] },
    Spec { data_total: 124, ec_per_block: 18, blocks: &[(4, 31)] },
    Spec { data_total: 154, ec_per_block: 22, blocks: &[(2, 38), (2, 39)] },
    Spec { data_total: 182, ec_per_block: 22, blocks: &[(3, 36), (2, 37)] },
    Spec { data_total: 216, ec_per_block: 26, blocks: &[(4, 43), (1, 44)] },
];

const ALIGN: [&[usize]; 11] = [
    &[],
    &[],
    &[6, 18],
    &[6, 22],
    &[6, 26],
    &[6, 30],
    &[6, 34],
    &[6, 22, 38],
    &[6, 24, 42],
    &[6, 26, 46],
    &[6, 28, 50],
];

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    p
}

fn gf_pow2(exp: usize) -> u8 {
    let mut a = 1u8;
    for _ in 0..exp {
        a = gf_mul(a, 2);
    }
    a
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut g = vec![1u8];
    for i in 0..degree {
        let root = gf_pow2(i);
        let mut next = vec![0u8; g.len() + 1];
        for (j, &c) in g.iter().enumerate() {
            next[j] ^= c;
            next[j + 1] ^= gf_mul(c, root);
        }
        g = next;
    }
    g
}

fn rs_remainder(data: &[u8], ec: usize) -> Vec<u8> {
    let gen = rs_generator(ec);
    let mut rem = vec![0u8; ec];
    for &byte in data {
        let factor = byte ^ rem[0];
        for j in 0..ec - 1 {
            rem[j] = rem[j + 1] ^ gf_mul(factor, gen[j + 1]);
        }
        rem[ec - 1] = gf_mul(factor, gen[ec]);
    }
    rem
}

fn format_bits(mask: u8) -> u32 {
    // Level M = 00.
    let data = u32::from(mask);
    let mut rem = data << 10;
    for i in (10..15).rev() {
        if (rem >> i) & 1 != 0 {
            rem ^= 0x537 << (i - 10);
        }
    }
    ((data << 10) | (rem & 0x3FF)) ^ 0x5412
}

fn version_bits(version: usize) -> u32 {
    let v = version as u32;
    let mut rem = v << 12;
    for i in (12..18).rev() {
        if (rem >> i) & 1 != 0 {
            rem ^= 0x1F25 << (i - 12);
        }
    }
    (v << 12) | (rem & 0xFFF)
}

/// Encode a short text (byte mode) as a QR symbol. Returns `None` when the text is too long for version 10-M.
pub fn encode(text: &str) -> Option<Qr> {
    let bytes = text.as_bytes();
    let version = (1..=10).find(|&v| {
        let spec = &SPECS[v - 1];
        let count_bits = if v < 10 { 8 } else { 16 };
        let capacity_bits = spec.data_total * 8;
        4 + count_bits + bytes.len() * 8 <= capacity_bits
    })?;
    let spec = &SPECS[version - 1];
    let size = 17 + 4 * version;

    // Bit stream: mode 0100, character count, data bytes.
    let mut bits: Vec<bool> = Vec::new();
    let push_bits = |bits: &mut Vec<bool>, value: u32, n: usize| {
        for i in (0..n).rev() {
            bits.push((value >> i) & 1 != 0);
        }
    };
    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, bytes.len() as u32, if version < 10 { 8 } else { 16 });
    for &b in bytes {
        push_bits(&mut bits, u32::from(b), 8);
    }
    // Terminator, byte alignment, pad codewords.
    let cap = spec.data_total * 8;
    for _ in 0..4.min(cap - bits.len()) {
        bits.push(false);
    }
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let mut data = Vec::with_capacity(spec.data_total);
    for chunk in bits.chunks(8) {
        let mut b = 0u8;
        for &bit in chunk {
            b = (b << 1) | u8::from(bit);
        }
        data.push(b);
    }
    let mut pad = true;
    while data.len() < spec.data_total {
        data.push(if pad { 0xEC } else { 0x11 });
        pad = !pad;
    }

    // Split into blocks, compute ECC, interleave.
    let mut blocks: Vec<Vec<u8>> = Vec::new();
    let mut eccs: Vec<Vec<u8>> = Vec::new();
    let mut at = 0;
    for &(count, len) in spec.blocks {
        for _ in 0..count {
            let block = data[at..at + len].to_vec();
            at += len;
            eccs.push(rs_remainder(&block, spec.ec_per_block));
            blocks.push(block);
        }
    }
    let mut stream: Vec<u8> = Vec::new();
    let max_len = blocks.iter().map(Vec::len).max().unwrap_or(0);
    for i in 0..max_len {
        for b in &blocks {
            if let Some(&c) = b.get(i) {
                stream.push(c);
            }
        }
    }
    for i in 0..spec.ec_per_block {
        for e in &eccs {
            stream.push(e[i]);
        }
    }

    let mut modules = vec![false; size * size];
    let mut reserved = vec![false; size * size];
    let set_fn = |x: usize, y: usize, dark: bool, modules: &mut Vec<bool>, reserved: &mut Vec<bool>| {
        modules[y * size + x] = dark;
        reserved[y * size + x] = true;
    };

    // Finder patterns with separators.
    for &(ox, oy) in &[(0usize, 0usize), (size - 7, 0), (0, size - 7)] {
        for dy in -1i32..=7 {
            for dx in -1i32..=7 {
                let x = ox as i32 + dx;
                let y = oy as i32 + dy;
                if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
                    continue;
                }
                let inside = (0..=6).contains(&dx) && (0..=6).contains(&dy);
                let dark = inside && (dx == 0 || dx == 6 || dy == 0 || dy == 6 || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
                set_fn(x as usize, y as usize, dark, &mut modules, &mut reserved);
            }
        }
    }
    // Timing patterns.
    for i in 8..size - 8 {
        set_fn(i, 6, i % 2 == 0, &mut modules, &mut reserved);
        set_fn(6, i, i % 2 == 0, &mut modules, &mut reserved);
    }
    // Alignment patterns.
    let centers = ALIGN[version];
    for &cy in centers {
        for &cx in centers {
            if (cx == 6 && (cy == 6 || cy == size - 7)) || (cy == 6 && cx == size - 7) {
                continue;
            }
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    let dark = dx.abs().max(dy.abs()) == 2 || (dx == 0 && dy == 0);
                    set_fn((cx as i32 + dx) as usize, (cy as i32 + dy) as usize, dark, &mut modules, &mut reserved);
                }
            }
        }
    }
    // Reserve format areas, dark module and version areas.
    set_fn(8, size - 8, true, &mut modules, &mut reserved);
    for i in 0..9 {
        reserved[i * size + 8] = true;
        reserved[8 * size + i] = true;
    }
    for i in 0..8 {
        reserved[8 * size + (size - 1 - i)] = true;
        reserved[(size - 1 - i) * size + 8] = true;
    }
    if version >= 7 {
        for i in 0..18 {
            let a = size - 11 + i % 3;
            let b = i / 3;
            reserved[b * size + a] = true;
            reserved[a * size + b] = true;
        }
    }

    // Place data bits in the two-column zigzag, skipping the vertical timing column.
    let mask = 0u8;
    let mut bit_index = 0usize;
    let mut upward = true;
    let mut col = size as i32 - 1;
    while col > 0 {
        if col == 6 {
            col -= 1;
        }
        for step in 0..size {
            let y = if upward { size - 1 - step } else { step };
            for dx in 0..2 {
                let x = (col - dx) as usize;
                if reserved[y * size + x] {
                    continue;
                }
                let bit = if bit_index < stream.len() * 8 {
                    let b = (stream[bit_index / 8] >> (7 - bit_index % 8)) & 1 != 0;
                    bit_index += 1;
                    b
                } else {
                    false
                };
                let masked = bit ^ ((x + y) % 2 == 0);
                modules[y * size + x] = masked;
            }
        }
        upward = !upward;
        col -= 2;
    }

    // Write format information (both copies).
    let fmt = format_bits(mask);
    let mut set_fmt = |x: usize, y: usize, bit: usize| {
        modules[y * size + x] = (fmt >> bit) & 1 != 0;
    };
    for i in 0..6 {
        set_fmt(8, i, i);
    }
    set_fmt(8, 7, 6);
    set_fmt(8, 8, 7);
    set_fmt(7, 8, 8);
    for i in 9..15 {
        set_fmt(14 - i, 8, i);
    }
    for i in 0..8 {
        set_fmt(size - 1 - i, 8, i);
    }
    for i in 8..15 {
        set_fmt(8, size - 15 + i, i);
    }
    // Write version information.
    if version >= 7 {
        let v = version_bits(version);
        for i in 0..18 {
            let dark = (v >> i) & 1 != 0;
            let a = size - 11 + i % 3;
            let b = i / 3;
            modules[b * size + a] = dark;
            modules[a * size + b] = dark;
        }
    }

    Some(Qr { size, modules })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_encodes_with_finder_timing_dark_and_format_modules() {
        let qr = encode("http://192.168.1.23:8740").expect("address fits");
        assert!(qr.size >= 21 && (qr.size - 17) % 4 == 0);
        // Finder patterns: 7x7 corners with the centre 3x3 dark.
        for &(ox, oy) in &[(0, 0), (qr.size - 7, 0), (0, qr.size - 7)] {
            for dy in 0..7 {
                for dx in 0..7 {
                    let dark = dx == 0 || dx == 6 || dy == 0 || dy == 6 || ((2..=4).contains(&dx) && (2..=4).contains(&dy));
                    assert_eq!(qr.dark(ox + dx, oy + dy), dark, "finder at {ox},{oy} +{dx},{dy}");
                }
            }
            // White separator around the finder.
            assert!(!qr.dark(ox + 7, oy), "separator right/below at {ox},{oy}: size {}", qr.size);
            assert!(!qr.dark(ox, oy + 7), "separator left/above at {ox},{oy}: size {}", qr.size);
        }
        // Timing patterns alternate, dark on even positions.
        for i in 8..qr.size - 8 {
            assert_eq!(qr.dark(i, 6), i % 2 == 0);
            assert_eq!(qr.dark(6, i), i % 2 == 0);
        }
        // Dark module.
        assert!(qr.dark(8, qr.size - 8));
        // Format information copy near the top-left finder decodes to level M and mask 0.
        let mut fmt = 0u32;
        for i in 0..6 {
            fmt |= u32::from(qr.dark(8, i)) << i;
        }
        fmt |= u32::from(qr.dark(8, 7)) << 6;
        fmt |= u32::from(qr.dark(8, 8)) << 7;
        fmt |= u32::from(qr.dark(7, 8)) << 8;
        for i in 9..15 {
            fmt |= u32::from(qr.dark(14 - i, 8)) << i;
        }
        assert_eq!(fmt, format_bits(0));
        // Second copy matches.
        let mut fmt2 = 0u32;
        for i in 0..8 {
            fmt2 |= u32::from(qr.dark(qr.size - 1 - i, 8)) << i;
        }
        for i in 8..15 {
            fmt2 |= u32::from(qr.dark(8, qr.size - 15 + i)) << i;
        }
        assert_eq!(fmt2, fmt);
        // Addresses up to the version 10 limit fit; longer text is refused.
        assert!(encode(&"x".repeat(213)).is_some());
        assert!(encode(&"x".repeat(214)).is_none());
        // Changing text changes the symbol.
        assert_ne!(qr, encode("http://192.168.1.24:8740").unwrap());
    }

    fn decode_payload(qr: &Qr, version: usize) -> (String, bool) {
        let spec = &SPECS[version - 1];
        let size = qr.size;
        let mut reserved = vec![false; size * size];
        for &(ox, oy) in &[(0usize, 0usize), (size - 7, 0), (0, size - 7)] {
            for dy in -1i32..=7 {
                for dx in -1i32..=7 {
                    let x = ox as i32 + dx;
                    let y = oy as i32 + dy;
                    if x >= 0 && y >= 0 && x < size as i32 && y < size as i32 {
                        reserved[y as usize * size + x as usize] = true;
                    }
                }
            }
        }
        for i in 8..size - 8 {
            reserved[6 * size + i] = true;
            reserved[i * size + 6] = true;
        }
        for &cy in ALIGN[version] {
            for &cx in ALIGN[version] {
                if (cx == 6 && (cy == 6 || cy == size - 7)) || (cy == 6 && cx == size - 7) {
                    continue;
                }
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        reserved[(cy as i32 + dy) as usize * size + (cx as i32 + dx) as usize] = true;
                    }
                }
            }
        }
        reserved[(size - 8) * size + 8] = true;
        for i in 0..9 { reserved[i * size + 8] = true; reserved[8 * size + i] = true; }
        for i in 0..8 { reserved[8 * size + (size - 1 - i)] = true; reserved[(size - 1 - i) * size + 8] = true; }
        if version >= 7 {
            for i in 0..18 {
                let a = size - 11 + i % 3;
                let b = i / 3;
                reserved[b * size + a] = true;
                reserved[a * size + b] = true;
            }
        }
        let mut bits = Vec::new();
        let mut upward = true;
        let mut col = size as i32 - 1;
        while col > 0 {
            if col == 6 { col -= 1; }
            for step in 0..size {
                let y = if upward { size - 1 - step } else { step };
                for dx in 0..2 {
                    let x = (col - dx) as usize;
                    if reserved[y * size + x] { continue; }
                    let unmasked = qr.dark(x, y) ^ ((x + y) % 2 == 0);
                    bits.push(unmasked);
                }
            }
            upward = !upward;
            col -= 2;
        }
        let total_cw = spec.data_total + spec.blocks.iter().map(|(c, _)| c * spec.ec_per_block).sum::<usize>();
        let stream: Vec<u8> = bits.chunks_exact(8).take(total_cw)
            .map(|c| c.iter().fold(0u8, |acc, &b| (acc << 1) | u8::from(b))).collect();
        let mut block_lens = Vec::new();
        for &(count, len) in spec.blocks {
            for _ in 0..count { block_lens.push(len); }
        }
        let mut blocks: Vec<Vec<u8>> = block_lens.iter().map(|_| Vec::new()).collect();
        let max_len = block_lens.iter().copied().max().unwrap_or(0);
        let mut at = 0;
        for i in 0..max_len {
            for (bi, &len) in block_lens.iter().enumerate() {
                if i < len { blocks[bi].push(stream[at]); at += 1; }
            }
        }
        let mut eccs: Vec<Vec<u8>> = block_lens.iter().map(|_| Vec::new()).collect();
        for _ in 0..spec.ec_per_block {
            for ecc in &mut eccs { ecc.push(stream[at]); at += 1; }
        }
        let rs_ok = blocks.iter().zip(&eccs).all(|(b, e)| rs_remainder(b, spec.ec_per_block) == *e);
        let data: Vec<u8> = blocks.into_iter().flatten().collect();
        let mut dbits = Vec::with_capacity(data.len() * 8);
        for byte in data {
            for i in (0..8).rev() { dbits.push((byte >> i) & 1 != 0); }
        }
        let read = |pos: &mut usize, n: usize| -> usize {
            let mut v = 0;
            for _ in 0..n { v = (v << 1) | usize::from(dbits[*pos]); *pos += 1; }
            v
        };
        let mut pos = 0;
        assert_eq!(read(&mut pos, 4), 0b0100, "byte mode");
        let len = read(&mut pos, if version < 10 { 8 } else { 16 });
        let bytes: Vec<u8> = (0..len).map(|_| read(&mut pos, 8) as u8).collect();
        (String::from_utf8(bytes).unwrap(), rs_ok)
    }

    #[test]
    fn encoded_qr_decodes_back_with_valid_ecc_and_version_info() {
        let url = "http://192.168.1.23:8740";
        let qr = encode(url).unwrap();
        assert_eq!(qr.size, 25);
        let (decoded, rs_ok) = decode_payload(&qr, 2);
        assert_eq!(decoded, url);
        assert!(rs_ok, "V2-M Reed-Solomon parity must match");

        let long_url = format!("http://192.168.100.200:8740/{}", "a".repeat(85));
        assert_eq!(long_url.len(), 113);
        let qr7 = encode(&long_url).unwrap();
        assert_eq!(qr7.size, 45);
        let (decoded7, rs7_ok) = decode_payload(&qr7, 7);
        assert_eq!(decoded7, long_url);
        assert!(rs7_ok, "V7-M interleaved Reed-Solomon parity must match");
        let mut vbits = 0u32;
        for i in 0..18 {
            vbits |= u32::from(qr7.dark(qr7.size - 11 + i % 3, i / 3)) << i;
        }
        assert_eq!(vbits, version_bits(7));
    }
}
