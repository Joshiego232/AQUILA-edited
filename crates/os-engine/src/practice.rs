// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Pitch-preserving practice speed (0.50x to 1.50x) and whole-semitone key shift (-6 to +6) applied after the mix.
//! Neutral `(1.0, 0)` costs nothing and passes every sample through bit-for-bit.

use std::sync::atomic::{AtomicI8, AtomicU16, Ordering};

/// Shared lock-free practice settings read by playback engines from their next block.
pub struct Switch {
    speed_pct: AtomicU16,
    semitones: AtomicI8,
}

impl Default for Switch {
    fn default() -> Self {
        Self { speed_pct: AtomicU16::new(100), semitones: AtomicI8::new(0) }
    }
}

impl Switch {
    pub fn speed(&self) -> f64 {
        f64::from(self.speed_pct.load(Ordering::Relaxed).clamp(50, 150)) / 100.0
    }

    pub fn set_speed(&self, speed: f64) {
        let pct = (speed.clamp(0.5, 1.5) * 100.0).round() as u16;
        self.speed_pct.store(pct.clamp(50, 150), Ordering::Relaxed);
    }

    pub fn semitones(&self) -> i8 {
        self.semitones.load(Ordering::Relaxed).clamp(-6, 6)
    }

    pub fn set_semitones(&self, semitones: i8) {
        self.semitones.store(semitones.clamp(-6, 6), Ordering::Relaxed);
    }

    pub fn is_neutral(&self) -> bool {
        self.speed_pct.load(Ordering::Relaxed) == 100 && self.semitones.load(Ordering::Relaxed) == 0
    }

    pub fn reset(&self) {
        self.speed_pct.store(100, Ordering::Relaxed);
        self.semitones.store(0, Ordering::Relaxed);
    }
}

/// Streaming time/pitch processor wrapping Signalsmith Stretch.
pub(crate) struct Practice {
    rate: u32,
    stream: Option<os_dsp::stretch::Stream>,
    active: bool,
    phase: f64,
    last_semi: i8,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Practice {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate.max(1),
            stream: None,
            active: false,
            phase: 0.0,
            last_semi: 0,
            left: Vec::new(),
            right: Vec::new(),
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn process(&mut self, audio: &mut Vec<f32>, speed: f64, semitones: i8) {
        if audio.is_empty() {
            return;
        }
        let speed = speed.clamp(0.5, 1.5);
        let semitones = semitones.clamp(-6, 6);
        // Processing that does nothing must cost nothing and leave samples untouched.
        if (speed - 1.0).abs() < 1e-6 && semitones == 0 {
            if self.active {
                self.stream = None;
                self.active = false;
                self.phase = 0.0;
                self.last_semi = 0;
            }
            return;
        }
        let stream = self.stream.get_or_insert_with(|| {
            let mut st = os_dsp::stretch::Stream::new(self.rate);
            let lead = vec![0.0f32; st.lead() * 2];
            st.start(&lead, speed);
            st
        });
        if !self.active || semitones != self.last_semi {
            stream.set_transpose(2.0f64.powf(f64::from(semitones) / 12.0));
            self.last_semi = semitones;
        }
        self.active = true;
        let in_frames = audio.len() / 2;
        self.phase += in_frames as f64 / speed;
        let out_frames = self.phase.floor() as usize;
        self.phase -= out_frames as f64;
        if self.left.len() < out_frames {
            self.left.resize(out_frames, 0.0);
            self.right.resize(out_frames, 0.0);
        }
        stream.process(audio, &mut self.left[..out_frames], &mut self.right[..out_frames]);
        audio.clear();
        audio.reserve(out_frames * 2);
        for i in 0..out_frames {
            audio.push(self.left[i]);
            audio.push(self.right[i]);
        }
    }
}

/// Applies pitch-preserving speed and semitone transposition to a complete interleaved stereo buffer (for exports).
pub fn apply_buffer(audio: &mut Vec<f32>, rate: u32, speed: f64, semitones: i8) {
    let speed = speed.clamp(0.5, 1.5);
    let semitones = semitones.clamp(-6, 6);
    if audio.is_empty() || ((speed - 1.0).abs() < 1e-6 && semitones == 0) {
        return;
    }
    let frames = audio.len() / 2;
    let out_frames = ((frames as f64 / speed).round() as usize).max(1);
    let left: Vec<f32> = audio.iter().step_by(2).copied().collect();
    let right: Vec<f32> = audio.iter().skip(1).step_by(2).copied().collect();
    let factor = 2.0f64.powf(f64::from(semitones) / 12.0);
    let (ol, or) = os_dsp::stretch::whole(&left, &right, rate, out_frames, factor);
    audio.clear();
    audio.reserve(out_frames * 2);
    for (l, r) in ol.into_iter().zip(or) {
        audio.push(l);
        audio.push(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn freq(samples: &[f32], rate: u32) -> f64 {
        let mono: Vec<f32> = samples.chunks_exact(2).map(|f| f[0]).collect();
        let crossings: Vec<usize> = mono.windows(2).enumerate().filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0).map(|(i, _)| i).collect();
        (crossings.len() - 1) as f64 * f64::from(rate) / (crossings[crossings.len() - 1] - crossings[0]) as f64
    }

    #[test]
    fn neutral_is_exact_and_speed_key_preserve_pitch_and_length() {
        let rate = 48000u32;
        let source: Vec<f32> = (0..rate as usize)
            .flat_map(|i| {
                let v = (i as f32 * std::f32::consts::TAU * 440.0 / rate as f32).sin() * 0.5;
                [v, v]
            })
            .collect();
        let mut idle = source.clone();
        let mut p = Practice::new(rate);
        p.process(&mut idle, 1.0, 0);
        assert_eq!(idle, source);

        let mut slow = Vec::new();
        let mut sp = Practice::new(rate);
        for chunk in source.chunks(1024) {
            let mut b = chunk.to_vec();
            sp.process(&mut b, 0.5, 0);
            slow.extend(b);
        }
        assert!((slow.len() as i64 - (source.len() * 2) as i64).abs() <= 4);
        let slow_hz = freq(&slow[slow.len() / 2..slow.len() * 3 / 4], rate);
        assert!((slow_hz - 440.0).abs() < 6.0, "slow_hz={slow_hz}");

        let mut shifted = Vec::new();
        let mut kp = Practice::new(rate);
        for chunk in source.chunks(1024) {
            let mut b = chunk.to_vec();
            kp.process(&mut b, 1.0, 5);
            shifted.extend(b);
        }
        assert_eq!(shifted.len(), source.len());
        let target = 440.0 * 2.0f64.powf(5.0 / 12.0);
        let key_hz = freq(&shifted[shifted.len() / 2..shifted.len() * 3 / 4], rate);
        assert!((key_hz - target).abs() < 6.0, "key_hz={key_hz} target={target}");
    }
}
