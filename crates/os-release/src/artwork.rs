// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Artwork inspection (PNG and JPEG headers), aspect/resolution checks and square target dimensions.

#[derive(Debug, Clone, PartialEq)]
pub struct ArtworkInfo {
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub color_space: String,
    pub bits_per_channel: Option<u8>,
    pub bytes: usize,
}

impl ArtworkInfo {
    pub fn aspect_ratio(&self) -> f64 {
        if self.height == 0 { 0.0 } else { f64::from(self.width) / f64::from(self.height) }
    }
    pub fn square(&self) -> u32 {
        self.width.min(self.height)
    }
    pub fn is_square(&self) -> bool {
        self.width == self.height
    }
    /// Recommended cover size: the nearest common streaming cover size not larger than the source's smaller side
    /// (or the source size itself when smaller than 1400).
    pub fn recommended_export(&self) -> u32 {
        let side = self.square();
        [3000u32, 2048, 1400, 1024, 600].into_iter().filter(|s| *s <= side).max().unwrap_or(side)
    }
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.is_square() {
            out.push(format!("Artwork is {}×{}, not square ({:.2}:1); crop to a square for release", self.width, self.height, self.aspect_ratio()));
        }
        if self.square() < 1400 {
            out.push(format!("Artwork is {}×{}; at least 1400×1400 is recommended for distribution", self.width, self.height));
        }
        if !self.color_space.to_ascii_lowercase().contains("rgb") {
            out.push(format!("Color space is {}; RGB/sRGB is recommended for covers", self.color_space));
        }
        out
    }
}

/// Read dimensions and color information from PNG or JPEG bytes.
pub fn inspect(bytes: &[u8]) -> Result<ArtworkInfo, String> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        let bits = bytes.get(24).copied();
        let color_type = bytes.get(25).copied().unwrap_or(2);
        let color = match color_type {
            0 => "Grayscale",
            2 => "RGB",
            3 => "Palette RGB",
            4 => "Grayscale + alpha",
            6 => "RGBA",
            _ => "Unknown",
        };
        return Ok(ArtworkInfo { format: "PNG".into(), width, height, color_space: color.to_string(), bits_per_channel: bits, bytes: bytes.len() });
    }
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xFF { i += 1; continue; }
            let marker = bytes[i + 1];
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) { i += 2; continue; }
            if i + 4 > bytes.len() { break; }
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if len < 2 || i + 2 + len > bytes.len() { break; }
            // SOF markers 0xC0..=0xCF except DHT/JPG/DAC (C4, C8, CC).
            if (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC {
                if i + 10 > bytes.len() { break; }
                let precision = bytes[i + 4];
                let height = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let width = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                let comps = bytes[i + 9];
                let color = match comps { 1 => "Grayscale", 3 => "YCbCr (RGB source)", 4 => "CMYK / YCCK", _ => "Unknown" };
                return Ok(ArtworkInfo { format: "JPEG".into(), width, height, color_space: color.to_string(), bits_per_channel: Some(precision), bytes: bytes.len() });
            }
            i += 2 + len;
        }
        return Err("JPEG has no frame header".into());
    }
    Err("Unsupported artwork format: import PNG or JPEG".into())
}

/// Centre-crops `rgb` (`w` x `h`, 3 bytes per pixel) to a square and resamples it (bilinear) to `size` x `size`.
pub fn square_crop_resize(w: u32, h: u32, rgb: &[u8], size: u32) -> Result<Vec<u8>, String> {
    if w == 0 || h == 0 || size == 0 {
        return Err("Artwork or export size is empty".into());
    }
    if rgb.len() != (w as usize) * (h as usize) * 3 {
        return Err("Artwork pixel data does not match its size".into());
    }
    let side = w.min(h);
    let x0 = (w - side) / 2;
    let y0 = (h - side) / 2;
    let s = size as f64;
    let scale = f64::from(side) / s;
    let mut out = vec![0u8; (size as usize) * (size as usize) * 3];
    for dy in 0..size {
        let sy = ((f64::from(dy) + 0.5) * scale - 0.5).clamp(0.0, f64::from(side - 1));
        let iy = sy.floor() as u32;
        let iy1 = (iy + 1).min(side - 1);
        let fy = (sy - f64::from(iy)) as f32;
        for dx in 0..size {
            let sx = ((f64::from(dx) + 0.5) * scale - 0.5).clamp(0.0, f64::from(side - 1));
            let ix = sx.floor() as u32;
            let ix1 = (ix + 1).min(side - 1);
            let fx = (sx - f64::from(ix)) as f32;
            let p = |x: u32, y: u32| -> usize { (((y0 + y) * w + (x0 + x)) * 3) as usize };
            for c in 0..3usize {
                let a = f32::from(rgb[p(ix, iy) + c]);
                let b = f32::from(rgb[p(ix1, iy) + c]);
                let d = f32::from(rgb[p(ix, iy1) + c]);
                let e = f32::from(rgb[p(ix1, iy1) + c]);
                let v = (a * (1.0 - fx) + b * fx) * (1.0 - fy) + (d * (1.0 - fx) + e * fx) * fy;
                out[((dy * size + dx) * 3) as usize + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok(out)
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const QUANT_LUMA: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61,
    12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68, 109, 103, 77,
    24, 35, 55, 64, 81, 104, 113, 92,
    49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103, 99,
];

fn jpeg_symbols() -> Vec<u8> {
    let mut syms: Vec<u8> = (0..=11u8).collect();
    syms.push(0x00);
    syms.push(0xF0);
    for run in 0..=15u8 {
        for size in 1..=11u8 {
            let s = (run << 4) | size;
            if !syms.contains(&s) {
                syms.push(s);
            }
        }
    }
    syms
}

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    n: u8,
}

impl BitWriter {
    fn bits(&mut self, val: u32, count: u8) {
        if count == 0 {
            return;
        }
        self.acc = (self.acc << count) | (val & ((1u32 << count) - 1));
        self.n += count;
        while self.n >= 8 {
            self.n -= 8;
            let b = (self.acc >> self.n) as u8;
            self.out.push(b);
            if b == 0xFF {
                self.out.push(0x00);
            }
        }
        self.acc &= (1u32 << self.n) - 1;
    }

    fn flush(&mut self) {
        if self.n > 0 {
            let pad = 8 - self.n;
            self.bits((1u32 << pad) - 1, pad);
        }
    }
}

fn magnitude(v: i32) -> u8 {
    let a = v.unsigned_abs();
    if a == 0 { 0 } else { 32 - a.leading_zeros() as u8 }
}

fn value_bits(v: i32, cat: u8) -> u32 {
    if v >= 0 { v as u32 } else { ((1i32 << cat) - 1 + v) as u32 }
}

/// Encodes `rgb` (`w` x `h`, 3 bytes per pixel) as a baseline JPEG at `quality` 1..=100. Uses one standard quality
/// scaled luminance quantisation table and a fixed full-length Huffman table, so every decoder reads it.
pub fn encode_jpeg(w: u32, h: u32, rgb: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    if w == 0 || h == 0 {
        return Err("Artwork is empty".into());
    }
    if rgb.len() != (w as usize) * (h as usize) * 3 {
        return Err("Artwork pixel data does not match its size".into());
    }
    let q = quality.clamp(1, 100);
    let scale = if q < 50 { 5000 / u32::from(q) } else { 200 - 2 * u32::from(q) };
    let qt: [u8; 64] = std::array::from_fn(|i| ((u32::from(QUANT_LUMA[i]) * scale + 50) / 100).clamp(1, 255) as u8);
    let syms = jpeg_symbols();
    let mut codes = [0u8; 256];
    for (i, &s) in syms.iter().enumerate() {
        codes[usize::from(s)] = i as u8;
    }
    let mut cos_t = [[0.0f64; 8]; 8];
    for u in 0..8 {
        let alpha = if u == 0 { (1.0f64 / 8.0).sqrt() } else { (2.0f64 / 8.0).sqrt() };
        for x in 0..8 {
            cos_t[u][x] = alpha * (((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI) / 16.0).cos();
        }
    }
    let mut out: Vec<u8> = Vec::new();
    let mut seg = |out: &mut Vec<u8>, marker: u8, body: &[u8]| {
        out.push(0xFF);
        out.push(marker);
        out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(body);
    };
    out.extend_from_slice(&[0xFF, 0xD8]);
    let mut app0 = Vec::from(*b"JFIF\0");
    app0.extend_from_slice(&[1, 1, 0, 0, 1, 0, 1, 0, 0]);
    seg(&mut out, 0xE0, &app0);
    let mut dqt = vec![0u8];
    for &z in &ZIGZAG {
        dqt.push(qt[z]);
    }
    seg(&mut out, 0xDB, &dqt);
    let mut sof = vec![8];
    sof.extend_from_slice(&(h as u16).to_be_bytes());
    sof.extend_from_slice(&(w as u16).to_be_bytes());
    sof.push(3);
    for id in 1..=3u8 {
        sof.extend_from_slice(&[id, 0x11, 0]);
    }
    seg(&mut out, 0xC0, &sof);
    let mut bits = [0u8; 16];
    bits[7] = syms.len() as u8;
    let mut dht_dc = vec![0u8];
    dht_dc.extend_from_slice(&bits);
    dht_dc.extend_from_slice(&syms);
    seg(&mut out, 0xC4, &dht_dc);
    let mut dht_ac = vec![0x10u8];
    dht_ac.extend_from_slice(&bits);
    dht_ac.extend_from_slice(&syms);
    seg(&mut out, 0xC4, &dht_ac);
    let mut sos = vec![3u8];
    for id in 1..=3u8 {
        sos.extend_from_slice(&[id, 0x00]);
    }
    sos.extend_from_slice(&[0, 63, 0]);
    seg(&mut out, 0xDA, &sos);
    let mut bw = BitWriter { out: Vec::new(), acc: 0, n: 0 };
    let mut prev_dc = [0i32; 3];
    let emit = |bw: &mut BitWriter, sym: u8| bw.bits(u32::from(codes[usize::from(sym)]), 8);
    let mut by = 0u32;
    while by < h {
        let mut bx = 0u32;
        while bx < w {
            for comp in 0..3usize {
                let mut f = [0.0f64; 64];
                for y in 0..8u32 {
                    for x in 0..8u32 {
                        let px = (bx + x).min(w - 1) as usize;
                        let py = (by + y).min(h - 1) as usize;
                        let i = (py * w as usize + px) * 3;
                        let (r, g, b) = (f64::from(rgb[i]), f64::from(rgb[i + 1]), f64::from(rgb[i + 2]));
                        let v = match comp {
                            0 => 0.299 * r + 0.587 * g + 0.114 * b,
                            1 => -0.168736 * r - 0.331264 * g + 0.5 * b + 128.0,
                            _ => 0.5 * r - 0.418688 * g - 0.081312 * b + 128.0,
                        };
                        f[(y * 8 + x) as usize] = v - 128.0;
                    }
                }
                let mut tmp = [0.0f64; 64];
                for y in 0..8 {
                    for u in 0..8 {
                        let mut s = 0.0;
                        for x in 0..8 {
                            s += cos_t[u][x] * f[y * 8 + x];
                        }
                        tmp[y * 8 + u] = s;
                    }
                }
                let mut qc = [0i32; 64];
                for u in 0..8 {
                    for v in 0..8 {
                        let mut s = 0.0;
                        for y in 0..8 {
                            s += cos_t[v][y] * tmp[y * 8 + u];
                        }
                        qc[v * 8 + u] = (s / f64::from(qt[v * 8 + u])).round() as i32;
                    }
                }
                let diff = qc[0] - prev_dc[comp];
                prev_dc[comp] = qc[0];
                let cat = magnitude(diff);
                emit(&mut bw, cat);
                bw.bits(value_bits(diff, cat), cat);
                let mut zeros = 0u8;
                for i in 1..64 {
                    let val = qc[ZIGZAG[i]];
                    if val == 0 {
                        zeros += 1;
                        continue;
                    }
                    while zeros > 15 {
                        emit(&mut bw, 0xF0);
                        zeros -= 16;
                    }
                    let c = magnitude(val);
                    emit(&mut bw, (zeros << 4) | c);
                    bw.bits(value_bits(val, c), c);
                    zeros = 0;
                }
                if zeros > 0 {
                    emit(&mut bw, 0x00);
                }
            }
            bx += 8;
        }
        by += 8;
    }
    bw.flush();
    out.extend_from_slice(&bw.out);
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_crop_and_jpeg_encoding_produce_real_files() {
        // 16x8 image: left half red, right half blue; the square crop is the middle 8x8.
        let mut rgb = Vec::new();
        for _y in 0..8 {
            for x in 0..16 {
                if x < 8 { rgb.extend_from_slice(&[255, 0, 0]); } else { rgb.extend_from_slice(&[0, 0, 255]); }
            }
        }
        let sq = square_crop_resize(16, 8, &rgb, 32).unwrap();
        assert_eq!(sq.len(), 32 * 32 * 3);
        assert_eq!(&sq[..3], &[255, 0, 0], "left of the crop is red");
        let last = (32 * 32 - 1) * 3;
        assert_eq!(&sq[last..last + 3], &[0, 0, 255], "right of the crop is blue");
        let jpeg = encode_jpeg(32, 32, &sq, 90).unwrap();
        let info = inspect(&jpeg).unwrap();
        assert_eq!((info.format.as_str(), info.width, info.height), ("JPEG", 32, 32));
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        assert_eq!(&jpeg[jpeg.len() - 2..], &[0xFF, 0xD9]);
        let low = encode_jpeg(32, 32, &sq, 20).unwrap();
        assert!(low.len() < jpeg.len(), "lower quality is smaller");
        assert!(square_crop_resize(0, 8, &[], 16).is_err());
    }

    #[test]
    fn png_and_jpeg_headers_are_inspected() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&3000u32.to_be_bytes());
        png.extend_from_slice(&3000u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0]);
        let info = inspect(&png).unwrap();
        assert_eq!((info.format.as_str(), info.width, info.height, info.color_space.as_str()), ("PNG", 3000, 3000, "RGB"));
        assert!(info.warnings().is_empty());
        // Non-square small artwork gets both warnings.
        let mut small = png.clone();
        small[16..20].copy_from_slice(&800u32.to_be_bytes());
        small[20..24].copy_from_slice(&600u32.to_be_bytes());
        let small = inspect(&small).unwrap();
        assert_eq!(small.square(), 600);
        assert_eq!(small.recommended_export(), 600);
        assert!(!small.is_square());
        assert_eq!(small.warnings().len(), 2);
        // Minimal JPEG SOF0.
        let jpeg = [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x05, 0xDC, 0x05, 0xDC, 0x03, 0x01, 0x11, 0x00];
        let j = inspect(&jpeg).unwrap();
        assert_eq!((j.format.as_str(), j.width, j.height, j.bits_per_channel), ("JPEG", 1500, 1500, Some(8)));
        assert!(inspect(b"not an image").is_err());
    }
}
