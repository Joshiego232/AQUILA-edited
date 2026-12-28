// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A sound as the network hears it: how loud it is in 128 bands, a hundred times a second.

use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};

pub const BANDS: usize = 128;
/// Samples from one frame to the next.
pub const HOP: usize = 160;
const LONG: usize = 400;
const BINS: usize = LONG / 2 + 1;

pub struct Mel {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    /// For each band its first bin and the weights from there.
    bands: Vec<(usize, Vec<f32>)>,
}

/// The scale of the bands: even up to 1 kHz, by ratio from there.
fn to_mel(hz: f64) -> f64 {
    if hz < 1000.0 { hz * 3.0 / 200.0 } else { 15.0 + (hz / 1000.0).ln() * 27.0 / 6.4f64.ln() }
}

fn to_hz(mel: f64) -> f64 {
    if mel < 15.0 { mel * 200.0 / 3.0 } else { 1000.0 * ((mel - 15.0) * 6.4f64.ln() / 27.0).exp() }
}

impl Mel {
    pub fn new() -> Self {
        let rate = f64::from(crate::RATE);
        let top = to_mel(rate / 2.0);
        let edge: Vec<f64> = (0..BANDS + 2).map(|i| to_hz(top * i as f64 / (BANDS + 1) as f64)).collect();
        let bands = edge.windows(3).map(|e| {
            let weight = |bin: usize| {
                let hz = bin as f64 * rate / LONG as f64;
                let side = ((hz - e[0]) / (e[1] - e[0])).min((e[2] - hz) / (e[2] - e[1]));
                side.max(0.0) * 2.0 / (e[2] - e[0])
            };
            let first = (0..BINS).find(|&b| weight(b) > 0.0).unwrap_or(0);
            let count = (first..BINS).take_while(|&b| weight(b) > 0.0).count();
            (first, (first..first + count).map(|b| weight(b) as f32).collect())
        }).collect();
        let window = (0..LONG)
            .map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / LONG as f64).cos()) as f32)
            .collect();
        Mel { fft: RealFftPlanner::new().plan_fft_forward(LONG), window, bands }
    }

    /// `BANDS` rows of `sound`'s frames, one per `HOP`, no more than 80 dB under the loudest.
    pub fn of(&self, sound: &[f32]) -> Vec<f32> {
        let frames = sound.len() / HOP;
        let mut out = vec![0.0f32; BANDS * frames];
        let (mut input, mut bins) = (self.fft.make_input_vec(), self.fft.make_output_vec());
        let mut scratch = self.fft.make_scratch_vec();
        let mut power = [0.0f32; BINS];
        let last = sound.len() as isize - 1;
        for frame in 0..frames {
            let start = (frame * HOP) as isize - (LONG / 2) as isize;
            for (i, w) in self.window.iter().enumerate() {
                // Beyond its ends the sound goes on as in a mirror.
                let at = (start + i as isize).abs();
                let at = if at > last { 2 * last - at } else { at };
                input[i] = sound[at.clamp(0, last) as usize] * w;
            }
            self.fft.process_with_scratch(&mut input, &mut bins, &mut scratch).expect("the lengths are the plan's");
            for (p, b) in power.iter_mut().zip(&bins) { *p = b.norm_sqr(); }
            for (band, (first, weights)) in self.bands.iter().enumerate() {
                let sum: f32 = weights.iter().zip(&power[*first..]).map(|(w, p)| w * p).sum();
                out[band * frames + frame] = sum.max(1e-10).log10();
            }
        }
        let top = out.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        for v in &mut out { *v = (v.max(top - 8.0) + 4.0) / 4.0; }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_loudest_in_its_own_band() {
        let mel = Mel::new();
        for (hz, band) in [(440.0, 18), (1000.0, 42), (4000.0, 99)] {
            let sound: Vec<f32> = (0..16_000).map(|n| (n as f32 * hz * std::f32::consts::TAU / 16_000.0).sin() * 0.5).collect();
            let bands = mel.of(&sound);
            assert_eq!(bands.len(), BANDS * 100);
            let loudest = (0..BANDS).max_by(|a, b| bands[a * 100 + 50].total_cmp(&bands[b * 100 + 50])).unwrap();
            assert!(loudest.abs_diff(band) <= 1, "{hz} Hz in band {loudest}");
            // Nothing is further down than 80 dB, a quarter of which is one.
            let (low, high) = bands.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            assert!((high - low - 2.0).abs() < 1e-4, "{low} to {high}");
        }
        assert!(mel.of(&[0.0; 1600]).iter().all(|v| (*v + 1.5).abs() < 1e-6), "silence is even");
    }
}
