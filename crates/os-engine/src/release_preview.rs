// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Release streaming preview on live playback: optional loudness gain, true-peak ceiling clamp, mono fold-down and a
//! band-limited small-speaker simulation (high-pass ~180 Hz, low-pass ~7 kHz at 48 kHz). The switch is read by playback
//! engines from the next block; exports (`Engine::exporting`) ignore it and the master is never modified.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Shared lock-free preview settings.
pub struct Switch {
    gain_db: AtomicU32,
    ceiling_db: AtomicU32,
    mono: AtomicBool,
    small: AtomicBool,
}

impl Default for Switch {
    fn default() -> Self {
        Switch {
            gain_db: AtomicU32::new(0.0f32.to_bits()),
            ceiling_db: AtomicU32::new(0.0f32.to_bits()),
            mono: AtomicBool::new(false),
            small: AtomicBool::new(false),
        }
    }
}

impl Switch {
    pub fn set(&self, gain_db: f32, ceiling_db: f32, mono: bool, small: bool) {
        self.gain_db.store(gain_db.to_bits(), Ordering::Relaxed);
        self.ceiling_db.store(ceiling_db.to_bits(), Ordering::Relaxed);
        self.mono.store(mono, Ordering::Relaxed);
        self.small.store(small, Ordering::Relaxed);
    }

    pub fn gain_db(&self) -> f32 {
        f32::from_bits(self.gain_db.load(Ordering::Relaxed))
    }

    pub fn ceiling_db(&self) -> f32 {
        f32::from_bits(self.ceiling_db.load(Ordering::Relaxed))
    }

    pub fn mono(&self) -> bool {
        self.mono.load(Ordering::Relaxed)
    }

    pub fn small_speaker(&self) -> bool {
        self.small.load(Ordering::Relaxed)
    }

    /// No preview processing at all: playback passes through bit-for-bit.
    pub fn is_neutral(&self) -> bool {
        self.gain_db().abs() < 1e-7 && !self.mono() && !self.small_speaker()
    }
}

/// Filter state kept between ticks for the small-speaker simulation.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    hp_l: f32,
    hp_r: f32,
    x1_l: f32,
    x1_r: f32,
    lp_l: f32,
    lp_r: f32,
}

/// Applies the preview switch to interleaved stereo `audio` in place.
pub fn process(audio: &mut [f32], f: &mut Filter, sw: &Switch) {
    if sw.is_neutral() {
        return;
    }
    let gain = 10.0f32.powf(sw.gain_db() / 20.0);
    let ceiling = 10.0f32.powf(sw.ceiling_db() / 20.0);
    let mono = sw.mono();
    let small = sw.small_speaker();
    for frame in audio.chunks_exact_mut(2) {
        let mut l = frame[0] * gain;
        let mut r = frame[1] * gain;
        if mono {
            let m = 0.5 * (l + r);
            l = m;
            r = m;
        }
        if small {
            // One-pole high-pass at ~180 Hz (a = 0.976 at 48 kHz): y[n] = a * (y[n-1] + x[n] - x[n-1]).
            let a = 0.976f32;
            let yl = a * (f.hp_l + l - f.x1_l);
            let yr = a * (f.hp_r + r - f.x1_r);
            f.hp_l = yl;
            f.hp_r = yr;
            f.x1_l = l;
            f.x1_r = r;
            l = yl;
            r = yr;
            // One-pole low-pass at ~7 kHz: y += k * (x - y).
            let k = 0.6f32;
            f.lp_l += k * (l - f.lp_l);
            f.lp_r += k * (r - f.lp_r);
            l = f.lp_l;
            r = f.lp_r;
        }
        frame[0] = l.clamp(-ceiling, ceiling);
        frame[1] = r.clamp(-ceiling, ceiling);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_switch_leaves_samples_untouched() {
        let sw = Switch::default();
        let src: Vec<f32> = (0..64).map(|i| (i as f32 * 0.3).sin() * 0.8).collect();
        let mut out = src.clone();
        let mut f = Filter::default();
        process(&mut out, &mut f, &sw);
        assert_eq!(out, src);
        assert!(sw.is_neutral());
    }

    #[test]
    fn gain_mono_and_small_speaker_change_the_preview_signal() {
        let src: Vec<f32> = (0..4800).flat_map(|i| {
            let v = (i as f32 * 0.08).sin() * 0.2;
            [v, v * 0.3]
        }).collect();
        let sw = Switch::default();
        sw.set(6.0206, 0.0, false, false);
        let mut out = src.clone();
        let mut f = Filter::default();
        process(&mut out, &mut f, &sw);
        assert!((out[2] - src[2] * 2.0).abs() < 1e-4, "gain doubles the signal");
        sw.set(0.0, 0.0, true, false);
        let mut mono = src.clone();
        process(&mut mono, &mut f, &sw);
        assert!(mono.chunks_exact(2).all(|p| (p[0] - p[1]).abs() < 1e-6), "mono folds L and R together");
        sw.set(0.0, 0.0, false, true);
        let mut small = src.clone();
        let mut f2 = Filter::default();
        process(&mut small, &mut f2, &sw);
        assert_eq!(small.len(), src.len());
        let diff: f32 = small.iter().zip(&src).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1.0, "small speaker filters the signal");
    }
}
