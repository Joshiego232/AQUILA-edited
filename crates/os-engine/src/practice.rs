// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Pitch-preserving practice speed (0.50x to 1.50x) and whole-semitone key shift (-6 to +6) applied after the mix.
//! All buffers and the stretcher are allocated in [`Practice::new`] so playback neither allocates nor drops memory.
//! Neutral `(1.0, 0)` costs nothing and passes every sample through bit-for-bit once faded out.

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

/// The most frames one [`Practice::process`] call produces at any speed.
pub(crate) fn max_frames(rate: u32) -> usize {
    (rate as usize).max(16384)
}

/// Streaming time/pitch processor wrapping Signalsmith Stretch with pre-allocated buffers and 10 ms neutral crossfades.
pub(crate) struct Practice {
    rate: u32,
    stream: os_dsp::stretch::Stream,
    lead: Vec<f32>,
    dry: Vec<f32>,
    left: Vec<f32>,
    right: Vec<f32>,
    fade_len: usize,
    active: bool,
    mix: f32,
    mix_target: f32,
    phase: f64,
    last_semi: i8,
    /// Output frames still to play from the plain sound while the stretcher comes alive.
    warm: usize,
}

impl Practice {
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        let mut stream = os_dsp::stretch::Stream::new(rate);
        // Reserve one full second of stereo output (covers 0.5 s blocks even at 0.5x speed).
        let max_out = max_frames(rate);
        stream.reserve(max_out);
        let lead = vec![0.0f32; stream.lead() * 2];
        let fade_len = ((f64::from(rate) * 0.010).round() as usize).max(1);
        Self {
            rate,
            stream,
            lead,
            dry: vec![0.0f32; max_out * 2],
            left: vec![0.0f32; max_out],
            right: vec![0.0f32; max_out],
            fade_len,
            active: false,
            mix: 0.0,
            mix_target: 0.0,
            phase: 0.0,
            last_semi: 0,
            warm: 0,
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Clears all buffered audio and stretcher state without releasing any allocation.
    pub fn reset(&mut self) {
        self.stream.reset();
        self.dry.fill(0.0);
        self.left.fill(0.0);
        self.right.fill(0.0);
        self.active = false;
        self.mix = 0.0;
        self.mix_target = 0.0;
        self.phase = 0.0;
        self.last_semi = 0;
        self.warm = 0;
    }

    pub fn process(&mut self, audio: &mut Vec<f32>, speed: f64, semitones: i8) {
        if audio.is_empty() {
            return;
        }
        let speed = speed.clamp(0.5, 1.5);
        let semitones = semitones.clamp(-6, 6);
        let neutral = (speed - 1.0).abs() < 1e-6 && semitones == 0;

        // Idle neutral playback costs nothing and leaves samples untouched.
        if neutral && !self.active {
            return;
        }

        if !self.active {
            // Entering practice mode from neutral: prime from pre-zeroed lead, play the plain sound until the
            // stretcher's latency has passed, then fade in over 10 ms.
            self.active = true;
            self.mix = 0.0;
            self.mix_target = 1.0;
            self.phase = 0.0;
            self.last_semi = semitones;
            self.stream.start(&self.lead, speed);
            self.stream.set_transpose(2.0f64.powf(f64::from(semitones) / 12.0));
            let lead_frames = self.stream.lead() as f64;
            self.warm = self.stream.delay() + (lead_frames / speed).ceil() as usize;
        } else if neutral {
            self.mix_target = 0.0;
        } else {
            self.mix_target = 1.0;
            if semitones != self.last_semi {
                self.stream.set_transpose(2.0f64.powf(f64::from(semitones) / 12.0));
                self.last_semi = semitones;
            }
        }

        let in_frames = audio.len() / 2;
        self.phase += in_frames as f64 / speed;
        let out_frames = (self.phase.floor() as usize).min(self.left.len());
        self.phase -= out_frames as f64;
        if out_frames == 0 {
            audio.clear();
            return;
        }

        let need_dry = self.mix < 1.0 || self.mix_target < 1.0;
        if need_dry {
            if in_frames == out_frames {
                self.dry[..out_frames * 2].copy_from_slice(&audio[..out_frames * 2]);
            } else {
                let last = in_frames.saturating_sub(1);
                let denom = out_frames.saturating_sub(1).max(1) as f64;
                for i in 0..out_frames {
                    let pos = i as f64 * last as f64 / denom;
                    let idx = (pos.floor() as usize).min(last);
                    let next = (idx + 1).min(last);
                    let frac = (pos - idx as f64) as f32;
                    self.dry[2 * i] = audio[2 * idx] + (audio[2 * next] - audio[2 * idx]) * frac;
                    self.dry[2 * i + 1] = audio[2 * idx + 1] + (audio[2 * next + 1] - audio[2 * idx + 1]) * frac;
                }
            }
        }

        self.stream.process(audio, &mut self.left[..out_frames], &mut self.right[..out_frames]);
        audio.resize(out_frames * 2, 0.0);
        if need_dry {
            let step = 1.0 / self.fade_len as f32;
            for i in 0..out_frames {
                if self.warm > 0 {
                    self.warm -= 1;
                    audio[2 * i] = self.dry[2 * i];
                    audio[2 * i + 1] = self.dry[2 * i + 1];
                    continue;
                }
                let m = self.mix;
                audio[2 * i] = self.dry[2 * i] * (1.0 - m) + self.left[i] * m;
                audio[2 * i + 1] = self.dry[2 * i + 1] * (1.0 - m) + self.right[i] * m;
                if self.mix < self.mix_target {
                    self.mix = (self.mix + step).min(self.mix_target);
                } else if self.mix > self.mix_target {
                    self.mix = (self.mix - step).max(self.mix_target);
                }
            }
        } else {
            for i in 0..out_frames {
                audio[2 * i] = self.left[i];
                audio[2 * i + 1] = self.right[i];
            }
        }

        if neutral && self.mix <= 0.0 {
            self.reset();
        }
    }

    #[cfg(test)]
    fn capacities(&self) -> (usize, usize, usize, usize) {
        (self.lead.capacity(), self.dry.capacity(), self.left.capacity(), self.right.capacity())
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

    fn max_step(samples: &[f32]) -> f32 {
        samples.chunks_exact(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max)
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

    #[test]
    fn no_buffer_growth_over_200_blocks_with_speed_and_key_changes() {
        let rate = 48000u32;
        let mut p = Practice::new(rate);
        let caps_before = p.capacities();
        let mut buf = Vec::with_capacity(4096);
        let buf_cap = buf.capacity();
        let modes = [(1.0, 0), (0.5, 0), (0.75, 3), (1.0, -6), (0.85, 6), (1.0, 0)];
        for i in 0..200 {
            let (speed, semi) = modes[(i / 10) % modes.len()];
            buf.clear();
            for j in 0..512 {
                let v = ((i * 512 + j) as f32 * std::f32::consts::TAU * 220.0 / rate as f32).sin() * 0.4;
                buf.push(v);
                buf.push(v);
            }
            p.process(&mut buf, speed, semi);
            assert_eq!(p.capacities(), caps_before, "block {i} grew internal capacity");
            assert_eq!(buf.capacity(), buf_cap, "block {i} grew audio buffer capacity");
        }
    }

    #[test]
    fn switching_between_neutral_and_active_fades_smoothly_without_clicks() {
        let rate = 48000u32;
        let mut p = Practice::new(rate);
        let total = 4800usize;
        let source: Vec<f32> = (0..total)
            .flat_map(|i| {
                let v = (i as f32 * std::f32::consts::TAU * 440.0 / rate as f32).sin() * 0.5;
                [v, v]
            })
            .collect();
        let plain_step = max_step(&source);
        let mut out = Vec::new();
        for (i, chunk) in source.chunks(512).enumerate() {
            let mut b = Vec::with_capacity(2048);
            b.extend_from_slice(chunk);
            let (speed, semi) = if (2..6).contains(&i) { (0.5, 5) } else { (1.0, 0) };
            p.process(&mut b, speed, semi);
            out.extend(b);
        }
        let step = max_step(&out);
        assert!(step <= plain_step * 2.5, "click detected: step={step} plain_step={plain_step}");
        assert!(!p.active, "returned cleanly to neutral after fade-out");
    }

    /// RMS of every full 10 ms window of a 440 Hz tone after the switch: the deepest one, in dB under the plain tone.
    fn deepest_drop_db(before: (f64, i8), after: (f64, i8)) -> f64 {
        let rate = 48000u32;
        let amp = 0.5f32;
        let plain_rms = f64::from(amp) / std::f64::consts::SQRT_2;
        let source: Vec<f32> = (0..rate as usize)
            .flat_map(|i| {
                let v = (i as f32 * std::f32::consts::TAU * 440.0 / rate as f32).sin() * amp;
                [v, v]
            })
            .collect();
        let mut at = 0usize;
        let mut block = |p: &mut Practice, mode: (f64, i8)| {
            let start = at % source.len();
            let mut b = Vec::with_capacity(2048);
            for i in 0..512 {
                let j = (start + i) % (source.len() / 2);
                b.push(source[2 * j]);
                b.push(source[2 * j + 1]);
            }
            at += 512;
            p.process(&mut b, mode.0, mode.1);
            b
        };
        let mut p = Practice::new(rate);
        for _ in 0..50 {
            block(&mut p, before);
        }
        let mut out = Vec::new();
        let need = rate as usize;
        while out.len() / 2 < need {
            out.extend(block(&mut p, after));
        }
        let frames = out.len() / 2;
        let win = rate as usize / 100;
        let mut deepest = 0.0f64;
        for w in 0..frames / win {
            let mut sum = 0.0f64;
            for i in w * win..(w + 1) * win {
                let v = f64::from(out[2 * i]);
                sum += v * v;
            }
            let rms = (sum / win as f64).sqrt();
            let db = 20.0 * (rms / plain_rms).max(1e-12).log10();
            deepest = deepest.min(db);
        }
        deepest
    }

    #[test]
    fn no_loudness_hole_when_speed_or_key_switches_on_or_off() {
        for (before, after, name) in [
            ((1.0, 0), (0.95, 0), "speed on"),
            ((0.95, 0), (1.0, 0), "speed off"),
            ((1.0, 0), (1.0, 2), "key on"),
        ] {
            let drop = deepest_drop_db(before, after);
            assert!(drop >= -6.0, "{name}: deepest 10 ms window is {drop:.2} dB under the plain tone");
        }
    }

    #[test]
    fn reset_clears_stream_so_silence_follows_stop() {
        let rate = 48000u32;
        let mut p = Practice::new(rate);
        for _ in 0..8 {
            let mut loud: Vec<f32> = (0..512).flat_map(|i| {
                let v = (i as f32 * std::f32::consts::TAU * 440.0 / rate as f32).sin() * 0.7;
                [v, v]
            }).collect();
            p.process(&mut loud, 0.5, 5);
        }
        p.reset();
        let mut quiet = vec![0.0f32; 2048];
        p.process(&mut quiet, 0.5, 5);
        let peak = quiet.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 1e-6, "stale audio leaked after reset: peak={peak}");
    }
}
