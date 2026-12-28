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

#[cfg(test)]
mod tests {
    use super::*;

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
