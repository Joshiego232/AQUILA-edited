// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Measuring songs, the correction curve between them, and the matching filter.

use ebur128::{EbuR128, Mode};
use ml_space_core::convolver::Native;
use realfft::{RealFftPlanner, num_complex::Complex};
use std::fmt;

/// Standard third-octave centres, from 31.5 Hz to 16 kHz.
pub const BAND_CENTERS_HZ: [f64; 28] = [
    31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0,
    800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0,
    10000.0, 12500.0, 16000.0,
];
pub const BAND_COUNT: usize = BAND_CENTERS_HZ.len();

const POWER_FLOOR: f64 = 1e-20;
const SILENCE_PEAK: f32 = 1e-6;
const MIN_SECONDS: f64 = 0.5;
const ABSOLUTE_GATE_LUFS: f64 = -70.0;
const RELATIVE_GATE_LU: f64 = -10.0;

/// One third-octave band of a song: average level, and how wide the stereo image is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub center_hz: f64,
    pub level_db: f64,
    /// Side energy over total energy: 0 is mono, 1 is fully out of phase.
    pub width: f64,
}

/// What a song measures in its loud parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    pub bands: [Band; BAND_COUNT],
    pub loudness_lufs: f64,
    pub crest_db: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureError {
    Silence,
    TooShort,
    InvalidRate,
    Mismatch,
    NonFinite,
}

impl fmt::Display for MeasureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Silence => "The song is silent.",
            Self::TooShort => "The song is too short to measure.",
            Self::InvalidRate => "Use a sample rate from 8 kHz to 192 kHz.",
            Self::Mismatch => "The left and right channels have different lengths.",
            Self::NonFinite => "The song contains invalid samples.",
        })
    }
}

impl std::error::Error for MeasureError {}

fn smooth_power(values: &[f64; BAND_COUNT]) -> [f64; BAND_COUNT] {
    let mut out = [0.0; BAND_COUNT];
    for (i, slot) in out.iter_mut().enumerate() {
        let mut sum = 0.0;
        let mut weight = 0.0;
        for (offset, w) in [(-1isize, 1.0), (0, 2.0), (1, 1.0)] {
            let j = i as isize + offset;
            if (0..BAND_COUNT as isize).contains(&j) {
                sum += values[j as usize] * w;
                weight += w;
            }
        }
        *slot = sum / weight;
    }
    out
}

/// Measures a stereo song: average third-octave spectrum and width in its loud parts,
/// integrated BS.1770 loudness, and crest factor.
pub fn measure(left: &[f32], right: &[f32], sample_rate: u32) -> Result<Measurement, MeasureError> {
    if !(8_000..=192_000).contains(&sample_rate) {
        return Err(MeasureError::InvalidRate);
    }
    if left.len() != right.len() {
        return Err(MeasureError::Mismatch);
    }
    let frames = left.len();
    if (frames as f64) < MIN_SECONDS * sample_rate as f64 {
        return Err(MeasureError::TooShort);
    }
    let hop = (sample_rate as usize + 5) / 10;
    let window_len = hop * 4;
    if frames < window_len + hop {
        return Err(MeasureError::TooShort);
    }
    let mut peak = 0.0f32;
    for &x in left.iter().chain(right) {
        if !x.is_finite() {
            return Err(MeasureError::NonFinite);
        }
        peak = peak.max(x.abs());
    }
    if peak < SILENCE_PEAK {
        return Err(MeasureError::Silence);
    }

    let chunks = frames / hop;
    let mut meter =
        EbuR128::new(2, sample_rate, Mode::I).map_err(|_| MeasureError::InvalidRate)?;
    let mut frame_loudness = Vec::with_capacity(chunks.saturating_sub(3));
    for chunk in 0..chunks {
        let start = chunk * hop;
        let end = start + hop;
        let channels = [&left[start..end], &right[start..end]];
        meter
            .add_frames_planar_f32(&channels)
            .map_err(|_| MeasureError::InvalidRate)?;
        if chunk >= 3 {
            frame_loudness.push(
                meter
                    .loudness_momentary()
                    .unwrap_or(f64::NEG_INFINITY),
            );
        }
    }
    let loudness_lufs = meter.loudness_global().unwrap_or(f64::NEG_INFINITY);

    let eligible: Vec<f64> = frame_loudness
        .iter()
        .copied()
        .filter(|l| l.is_finite() && *l >= ABSOLUTE_GATE_LUFS)
        .collect();
    if eligible.is_empty() || !loudness_lufs.is_finite() {
        return Err(MeasureError::Silence);
    }
    let mean_energy =
        eligible.iter().map(|l| 10f64.powf((l + 0.691) / 10.0)).sum::<f64>() / eligible.len() as f64;
    let relative_gate = -0.691 + 10.0 * mean_energy.log10() + RELATIVE_GATE_LU;
    let mut selected: Vec<usize> = frame_loudness
        .iter()
        .enumerate()
        .filter(|(_, l)| l.is_finite() && **l >= ABSOLUTE_GATE_LUFS && **l >= relative_gate)
        .map(|(i, _)| i)
        .collect();
    if selected.is_empty() {
        let loudest = frame_loudness
            .iter()
            .enumerate()
            .filter(|(_, l)| l.is_finite())
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .ok_or(MeasureError::Silence)?;
        selected.push(loudest);
    }

    let mut selected_peak = 0.0f64;
    let mut mean_square = 0.0f64;
    for &f in &selected {
        let start = f * hop;
        let end = start + window_len;
        let mut sum = 0.0f64;
        for i in start..end {
            let l = f64::from(left[i]);
            let r = f64::from(right[i]);
            selected_peak = selected_peak.max(l.abs()).max(r.abs());
            sum += l * l + r * r;
        }
        mean_square += sum / (2.0 * window_len as f64);
    }
    mean_square /= selected.len() as f64;
    let rms = mean_square.sqrt();
    let crest_db = if rms > 0.0 {
        20.0 * (selected_peak / rms).log10()
    } else {
        0.0
    };

    // Periodic Hann window, zero-padded to a power of two for the FFT.
    let mut window = vec![0.0f64; window_len];
    for (n, w) in window.iter_mut().enumerate() {
        *w = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / window_len as f64).cos();
    }
    let window_square_sum: f64 = window.iter().map(|w| w * w).sum();
    let nfft = window_len.next_power_of_two();
    let mut planner = RealFftPlanner::<f64>::new();
    let forward = planner.plan_fft_forward(nfft);
    let mut time = forward.make_input_vec();
    let mut spectrum_l = forward.make_output_vec();
    let mut spectrum_r = forward.make_output_vec();
    let mut mid_bins = vec![0.0f64; nfft / 2 + 1];
    let mut side_bins = vec![0.0f64; nfft / 2 + 1];
    for &f in &selected {
        let start = f * hop;
        for n in 0..window_len {
            time[n] = f64::from(left[start + n]) * window[n];
        }
        time[window_len..].fill(0.0);
        forward
            .process(&mut time, &mut spectrum_l)
            .map_err(|_| MeasureError::InvalidRate)?;
        for n in 0..window_len {
            time[n] = f64::from(right[start + n]) * window[n];
        }
        time[window_len..].fill(0.0);
        forward
            .process(&mut time, &mut spectrum_r)
            .map_err(|_| MeasureError::InvalidRate)?;
        for k in 0..=nfft / 2 {
            let mid = (spectrum_l[k] + spectrum_r[k]) * 0.5;
            let side = (spectrum_l[k] - spectrum_r[k]) * 0.5;
            mid_bins[k] += mid.norm_sqr();
            side_bins[k] += side.norm_sqr();
        }
    }
    let frame_count = selected.len() as f64;
    let scale = 2.0 / (nfft as f64 * window_square_sum);
    let bin_hz = sample_rate as f64 / nfft as f64;
    let mut mid_bands = [0.0f64; BAND_COUNT];
    let mut side_bands = [0.0f64; BAND_COUNT];
    for (b, center) in BAND_CENTERS_HZ.iter().enumerate() {
        let low = center * 2f64.powf(-1.0 / 6.0);
        let high = center * 2f64.powf(1.0 / 6.0);
        let first = (low / bin_hz).ceil() as usize;
        let last = ((high / bin_hz).ceil() as usize).min(nfft / 2 + 1);
        if first < last {
            let mid: f64 = mid_bins[first..last].iter().sum();
            let side: f64 = side_bins[first..last].iter().sum();
            mid_bands[b] = mid / frame_count * scale;
            side_bands[b] = side / frame_count * scale;
        }
    }
    let mid_bands = smooth_power(&mid_bands);
    let side_bands = smooth_power(&side_bands);
    let bands = std::array::from_fn(|b| {
        let total = mid_bands[b] + side_bands[b];
        Band {
            center_hz: BAND_CENTERS_HZ[b],
            level_db: 10.0 * total.max(POWER_FLOOR).log10(),
            width: if total > 0.0 {
                (side_bands[b] / total).clamp(0.0, 1.0)
            } else {
                0.0
            },
        }
    });
    Ok(Measurement {
        bands,
        loudness_lufs,
        crest_db,
    })
}

pub const MAX_GAIN_DB: f64 = 6.0;
/// How far below its loudest band a song still counts as having sound in a band.
const HEARD_DB: f64 = 70.0;
const LOWEST_HZ: f64 = 30.0;
const LOW_FULL_HZ: f64 = 50.0;
const HIGH_FULL_HZ: f64 = 14_000.0;
const HIGH_END_HZ: f64 = 20_000.0;
const CURVE_SIGMA_BANDS: f64 = 1.0;
const CURVE_RADIUS_BANDS: isize = 3;

/// The correction from one song toward another, one gain per third-octave band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchCurve {
    pub gain_db: [f64; BAND_COUNT],
}

impl Default for MatchCurve {
    fn default() -> Self {
        Self::flat()
    }
}

fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn end_weight(hz: f64) -> f64 {
    if hz <= LOWEST_HZ || hz >= HIGH_END_HZ {
        return 0.0;
    }
    let low = smoothstep(
        (hz.ln() - LOWEST_HZ.ln()) / (LOW_FULL_HZ.ln() - LOWEST_HZ.ln()),
    );
    let high = if hz <= HIGH_FULL_HZ {
        1.0
    } else {
        smoothstep(
            (HIGH_END_HZ.ln() - hz.ln()) / (HIGH_END_HZ.ln() - HIGH_FULL_HZ.ln()),
        )
    };
    low * high
}

impl MatchCurve {
    pub fn flat() -> Self {
        Self {
            gain_db: [0.0; BAND_COUNT],
        }
    }

    /// Reference minus mix without the difference in loudness, smoothed to about an octave, clamped, and rested at the
    /// ends. A band that one of the two does not have is left as it is.
    pub fn between(mix: &Measurement, reference: &Measurement) -> Self {
        let floor = |m: &Measurement| {
            m.bands.iter().map(|b| b.level_db).fold(f64::NEG_INFINITY, f64::max) - HEARD_DB
        };
        let (mix_floor, reference_floor) = (floor(mix), floor(reference));
        let differences: [Option<f64>; BAND_COUNT] = std::array::from_fn(|b| {
            let (m, r) = (mix.bands[b].level_db, reference.bands[b].level_db);
            (m > mix_floor && r > reference_floor).then_some(r - m)
        });
        // The middle one, not the mean: a few bands far apart must not move all the others.
        let mut sorted: Vec<f64> = (0..BAND_COUNT)
            .filter(|&b| (60.0..=HIGH_FULL_HZ).contains(&BAND_CENTERS_HZ[b]))
            .filter_map(|b| differences[b])
            .collect();
        sorted.sort_by(f64::total_cmp);
        let louder = match sorted.len() {
            0 => 0.0,
            n => (sorted[(n - 1) / 2] + sorted[n / 2]) / 2.0,
        };
        let raw = differences
            .map(|d| d.map_or(0.0, |d| (d - louder).clamp(-2.0 * MAX_GAIN_DB, 2.0 * MAX_GAIN_DB)));
        let mut gain_db = [0.0f64; BAND_COUNT];
        for (b, slot) in gain_db.iter_mut().enumerate() {
            let mut sum = 0.0;
            let mut weight = 0.0;
            for offset in -CURVE_RADIUS_BANDS..=CURVE_RADIUS_BANDS {
                let k = b as isize + offset;
                if (0..BAND_COUNT as isize).contains(&k) {
                    let w = (-0.5 * (offset as f64 / CURVE_SIGMA_BANDS).powi(2)).exp();
                    sum += raw[k as usize] * w;
                    weight += w;
                }
            }
            let smoothed = sum / weight;
            *slot = smoothed.clamp(-MAX_GAIN_DB, MAX_GAIN_DB) * end_weight(BAND_CENTERS_HZ[b]);
        }
        Self { gain_db }
    }

    /// The curve between band centres, in dB, with nothing below 30 Hz or above 20 kHz.
    pub fn gain_at(&self, hz: f64) -> f64 {
        if !hz.is_finite() || hz <= LOWEST_HZ || hz >= HIGH_END_HZ {
            return 0.0;
        }
        let first = BAND_CENTERS_HZ[0];
        let last = BAND_CENTERS_HZ[BAND_COUNT - 1];
        if hz <= first {
            let t = (hz.ln() - LOWEST_HZ.ln()) / (first.ln() - LOWEST_HZ.ln());
            return self.gain_db[0] * t;
        }
        if hz >= last {
            let t = (HIGH_END_HZ.ln() - hz.ln()) / (HIGH_END_HZ.ln() - last.ln());
            return self.gain_db[BAND_COUNT - 1] * t;
        }
        let upper = BAND_CENTERS_HZ
            .iter()
            .position(|c| *c >= hz)
            .unwrap_or(BAND_COUNT - 1);
        let lower = upper.saturating_sub(1);
        let t = (hz.ln() - BAND_CENTERS_HZ[lower].ln())
            / (BAND_CENTERS_HZ[upper].ln() - BAND_CENTERS_HZ[lower].ln());
        self.gain_db[lower] + t * (self.gain_db[upper] - self.gain_db[lower])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Minimum,
    Linear,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Minimum => "minimum",
            Self::Linear => "linear",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "minimum" => Some(Self::Minimum),
            "linear" => Some(Self::Linear),
            _ => None,
        }
    }
}

fn design_minimum_phase(curve: &MatchCurve, rate: f64, taps: usize) -> Vec<f64> {
    let nfft = (taps * 4).next_power_of_two().max(2_048);
    let mut planner = RealFftPlanner::<f64>::new();
    let forward = planner.plan_fft_forward(nfft);
    let inverse = planner.plan_fft_inverse(nfft);
    let ln_scale = 10f64.ln() / 20.0;
    let mut log_spectrum = inverse.make_input_vec();
    for (k, slot) in log_spectrum.iter_mut().enumerate() {
        let hz = k as f64 * rate / nfft as f64;
        *slot = Complex::new(curve.gain_at(hz) * ln_scale, 0.0);
    }
    let mut cepstrum = inverse.make_output_vec();
    inverse
        .process(&mut log_spectrum, &mut cepstrum)
        .expect("inverse FFT");
    for value in &mut cepstrum {
        *value /= nfft as f64;
    }
    for value in &mut cepstrum[1..nfft / 2] {
        *value *= 2.0;
    }
    for value in &mut cepstrum[nfft / 2 + 1..] {
        *value = 0.0;
    }
    let mut log_h = forward.make_output_vec();
    forward
        .process(&mut cepstrum, &mut log_h)
        .expect("forward FFT");
    let mut h_spectrum = inverse.make_input_vec();
    for (slot, value) in h_spectrum.iter_mut().zip(&log_h) {
        *slot = value.exp();
    }
    let mut impulse = inverse.make_output_vec();
    inverse
        .process(&mut h_spectrum, &mut impulse)
        .expect("inverse FFT");
    for value in &mut impulse[..taps] {
        *value /= nfft as f64;
    }
    impulse.truncate(taps);
    impulse
}

fn design_linear_phase(curve: &MatchCurve, rate: f64, taps: usize) -> Vec<f64> {
    let nfft = (taps * 4).next_power_of_two().max(2_048);
    let mut planner = RealFftPlanner::<f64>::new();
    let inverse = planner.plan_fft_inverse(nfft);
    let mut spectrum = inverse.make_input_vec();
    for (k, slot) in spectrum.iter_mut().enumerate() {
        let hz = k as f64 * rate / nfft as f64;
        *slot = Complex::new(10f64.powf(curve.gain_at(hz) / 20.0), 0.0);
    }
    let mut zero_phase = inverse.make_output_vec();
    inverse
        .process(&mut spectrum, &mut zero_phase)
        .expect("inverse FFT");
    for value in &mut zero_phase {
        *value /= nfft as f64;
    }
    let delay = (taps - 1) / 2;
    (0..taps)
        .map(|i| {
            let index = (i as isize - delay as isize).rem_euclid(nfft as isize) as usize;
            zero_phase[index]
        })
        .collect()
}

/// The impulse response for a curve, and the delay it brings.
fn design(curve: &MatchCurve, sample_rate: u32, phase: Phase) -> (Vec<f64>, u32) {
    let rate = sample_rate.clamp(8_000, 192_000) as f64;
    let taps = ((rate / 48_000.0) * 1_024.0).round().max(64.0) as usize;
    match phase {
        Phase::Minimum => (design_minimum_phase(curve, rate, taps), 0),
        Phase::Linear => {
            let half = taps / 2;
            (design_linear_phase(curve, rate, 2 * half + 1), half as u32)
        }
    }
}

const CHUNK: usize = 512;

/// A causal FIR filter for one curve, either minimum phase or linear phase.
pub struct MatchFilter {
    phase: Phase,
    latency: u32,
    length: usize,
    /// One a side; they add no delay of their own.
    sides: [Native; 2],
    dry: [f32; CHUNK],
}

impl MatchFilter {
    pub fn new(curve: &MatchCurve, sample_rate: u32, phase: Phase) -> Self {
        let (taps, latency) = design(curve, sample_rate, phase);
        let taps: Vec<f32> = taps.iter().map(|&t| t as f32).collect();
        let sides = [(); 2].map(|()| Native::new(&taps).expect("memory for the filter"));
        Self {
            phase,
            latency,
            length: taps.len(),
            sides,
            dry: [0.0; CHUNK],
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn latency_samples(&self) -> u32 {
        self.latency
    }

    pub fn reset(&mut self) {
        self.sides.iter_mut().for_each(Native::clear);
    }

    /// Processes stereo audio in place with no allocation.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        for (side, samples) in self.sides.iter_mut().zip([left, right]) {
            for chunk in samples[..frames].chunks_mut(CHUNK) {
                let dry = &mut self.dry[..chunk.len()];
                dry.copy_from_slice(chunk);
                side.process(dry, chunk);
            }
        }
    }
}

/// What bringing a measured mix near its reference takes, at 100 %. A project keeps this, and of the reference only
/// where its file is.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchResult {
    pub mix: Measurement,
    pub curve: MatchCurve,
    pub side_gain: f64,
    pub loudness_db: f64,
}

impl MatchResult {
    pub fn between(mix: &Measurement, reference: &Measurement) -> Self {
        let apart = reference.loudness_lufs - mix.loudness_lufs;
        Self {
            mix: mix.clone(),
            curve: MatchCurve::between(mix, reference),
            side_gain: width_side_gain(mix, reference),
            loudness_db: if apart.is_finite() { apart.clamp(-18.0, 18.0) } else { 0.0 },
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::json!({
            "curve_db": &self.curve.gain_db,
            "side_gain": self.side_gain,
            "loudness_db": self.loudness_db,
            "mix_db": self.mix.bands.map(|b| b.level_db),
            "mix_width": self.mix.bands.map(|b| b.width),
            "mix_lufs": self.mix.loudness_lufs,
            "mix_crest_db": self.mix.crest_db,
        })
        .to_string()
    }

    pub fn from_json(text: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        let number = |name: &str, most: f64| value.get(name)?.as_f64().filter(|x| x.abs() <= most + 1e-9);
        let bands = |name: &str, most: f64| -> Option<[f64; BAND_COUNT]> {
            let found = value.get(name)?.as_array()?;
            let found: Option<Vec<f64>> = found.iter().map(|x| x.as_f64().filter(|x| x.abs() <= most + 1e-9)).collect();
            found?.try_into().ok()
        };
        let (level, width) = (bands("mix_db", 300.0)?, bands("mix_width", 1.0)?);
        Some(Self {
            mix: Measurement {
                bands: std::array::from_fn(|b| Band { center_hz: BAND_CENTERS_HZ[b], level_db: level[b], width: width[b] }),
                loudness_lufs: number("mix_lufs", 200.0)?,
                crest_db: number("mix_crest_db", 300.0)?,
            },
            curve: MatchCurve { gain_db: bands("curve_db", MAX_GAIN_DB)? },
            side_gain: number("side_gain", MAX_SIDE_GAIN)?.max(0.0),
            loudness_db: number("loudness_db", 18.0)?,
        })
    }

    /// How much louder the mix gets by `curve` and wider sides alone, by the weights that loudness is measured with
    /// (BS.1770).
    fn louder_by(&self, curve: &MatchCurve, side_gain: f64) -> f64 {
        let (mut before, mut after) = (0.0, 0.0);
        for (band, gain) in self.mix.bands.iter().zip(curve.gain_db) {
            let hz = band.center_hz;
            let shelf = 4.0 / (1.0 + (1_500.0 / hz).powi(4));
            let low = 20.0 * (hz * hz / (hz * hz + 38.0 * 38.0)).log10();
            let power = 10f64.powf((band.level_db + shelf + low) / 10.0);
            before += power;
            after += power * 10f64.powf(gain / 10.0) * (1.0 + band.width * (side_gain * side_gain - 1.0));
        }
        if before > 0.0 && after > 0.0 { 10.0 * (after / before).log10() } else { 0.0 }
    }
}

/// The settings of one match: Amount in percent, the three switches, and the phase choice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchSettings {
    pub amount_percent: i32,
    pub balance: bool,
    pub width: bool,
    pub loudness: bool,
    pub phase: Phase,
}

impl Default for MatchSettings {
    fn default() -> Self {
        Self {
            amount_percent: 50,
            balance: true,
            width: true,
            loudness: true,
            phase: Phase::Minimum,
        }
    }
}

impl MatchCurve {
    /// The curve at Amount: 0 % does nothing, 100 % is the whole curve.
    pub fn scaled(&self, amount_percent: i32) -> Self {
        let amount = f64::from(amount_percent.clamp(0, 100)) / 100.0;
        Self {
            gain_db: self.gain_db.map(|g| g * amount),
        }
    }
}

const MAX_SIDE_GAIN: f64 = 2.0;

/// The gain of the sides that makes the mix as wide as the reference, within 6 dB either way.
pub fn width_side_gain(mix: &Measurement, reference: &Measurement) -> f64 {
    // Side energy over mid energy, over all bands.
    let wide = |m: &Measurement| {
        let (mut side, mut mid) = (0.0, 0.0);
        for band in &m.bands {
            let power = 10f64.powf(band.level_db / 10.0);
            side += power * band.width.clamp(0.0, 1.0);
            mid += power * (1.0 - band.width.clamp(0.0, 1.0));
        }
        side / mid.max(1e-30)
    };
    let (mix, reference) = (wide(mix), wide(reference));
    // A mono mix has no sides to raise.
    if mix < 1e-6 { 1.0 } else { (reference / mix).sqrt().clamp(1.0 / MAX_SIDE_GAIN, MAX_SIDE_GAIN) }
}

/// A true-peak ceiling at -1 dBFS.
pub const TRUE_PEAK_CEILING: f64 = 0.891_250_938_043_352_8;

const TAPS: usize = 24;

/// Holds the true peak under a ceiling. It looks 3 ms ahead and spreads each turn of its gain over that time, so that
/// a loud hit is rounded and not cut. The peak between two samples is read as in the engine's peak guard.
pub struct TruePeakLimiter {
    fir: [[f32; TAPS]; 3],
    /// The last samples twice over, so that a window of them is always in one piece.
    history: [[f32; 2]; 2 * TAPS],
    look: usize,
    release: f32,
    clock: usize,
    late: Vec<[f32; 2]>,
    /// The gains needed so far that a later one has not made needless, with their time: the first is the lowest.
    needs: Vec<(usize, f32)>,
    first: usize,
    count: usize,
    held: f32,
    turn: Vec<f32>,
    sum: f64,
}

impl TruePeakLimiter {
    pub fn new(sample_rate: u32) -> Self {
        let fir = std::array::from_fn(|phase| {
            let center = (TAPS / 2 - 1) as f64 + (phase + 1) as f64 / 4.0;
            let taps: [f64; TAPS] = std::array::from_fn(|k| {
                let x = k as f64 - center;
                let (w, y) = (std::f64::consts::PI * x / (TAPS as f64 * 0.5), std::f64::consts::PI * x);
                (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos()) * y.sin() / y
            });
            let sum: f64 = taps.iter().sum();
            taps.map(|tap| (tap / sum) as f32)
        });
        let look = (sample_rate as usize * 3 / 1000).max(8);
        Self {
            fir,
            history: [[0.0; 2]; 2 * TAPS],
            look,
            release: 1.0 - (-1.0 / (sample_rate.max(1) as f32 * 0.08)).exp(),
            clock: 0,
            late: vec![[0.0; 2]; look + TAPS - 1],
            needs: vec![(0, 1.0); look + TAPS + 1],
            first: 0,
            count: 0,
            held: 1.0,
            turn: vec![1.0; look],
            sum: look as f64,
        }
    }

    pub fn latency(&self) -> u32 {
        self.late.len() as u32
    }

    pub fn reset(&mut self) {
        self.history.fill([0.0; 2]);
        self.late.fill([0.0; 2]);
        self.turn.fill(1.0);
        self.sum = self.look as f64;
        (self.clock, self.first, self.count, self.held) = (0, 0, 0, 1.0);
    }

    fn peak(&mut self, input: [f32; 2]) -> f32 {
        let at = self.clock % TAPS;
        self.history[at] = input;
        self.history[at + TAPS] = input;
        let window = &self.history[at + 1..at + 1 + TAPS];
        self.fir.iter().fold(input[0].abs().max(input[1].abs()), |peak, taps| {
            let [l, r] = window.iter().zip(taps).fold([0.0f32; 2], |[l, r], ([x, y], h)| [x.mul_add(*h, l), y.mul_add(*h, r)]);
            peak.max(l.abs()).max(r.abs())
        })
    }

    fn frame(&mut self, input: [f32; 2], ceiling: f32) -> [f32; 2] {
        let input = input.map(|x| if x.is_finite() { x } else { 0.0 });
        let peak = self.peak(input);
        let need = if peak > ceiling { ceiling / peak } else { 1.0 };
        let size = self.needs.len();
        while self.count > 0 && self.needs[(self.first + self.count - 1) % size].1 >= need {
            self.count -= 1;
        }
        self.needs[(self.first + self.count) % size] = (self.clock, need);
        self.count += 1;
        if self.needs[self.first].0 + self.look + TAPS <= self.clock {
            self.first = (self.first + 1) % size;
            self.count -= 1;
        }
        let lowest = self.needs[self.first].1;
        self.held = if lowest < self.held { lowest } else { self.held + (lowest - self.held) * self.release };
        let at = self.clock % self.look;
        self.sum += f64::from(self.held) - f64::from(self.turn[at]);
        self.turn[at] = self.held;
        let gain = (self.sum / self.look as f64) as f32;
        let at = self.clock % self.late.len();
        self.clock += 1;
        std::mem::replace(&mut self.late[at], input).map(|x| x * gain)
    }

    /// Processes stereo audio in place with no allocation; under an infinite ceiling it only delays it.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], ceiling: f32) {
        for (l, r) in left.iter_mut().zip(right) {
            [*l, *r] = self.frame([*l, *r], ceiling);
        }
    }
}

/// A match as it is played: the curve, the width, the loudness and the ceiling. Its delay is the same whatever is
/// switched on, so that only the choice of the phase moves the song in time.
pub struct MatchProcessor {
    filter: Option<MatchFilter>,
    side_gain: f32,
    gain: f32,
    ceiling: f32,
    limiter: TruePeakLimiter,
}

impl MatchProcessor {
    pub fn new(result: &MatchResult, settings: &MatchSettings, sample_rate: u32) -> Self {
        let amount = f64::from(settings.amount_percent.clamp(0, 100)) / 100.0;
        let curve = if settings.balance { result.curve.scaled(settings.amount_percent) } else { MatchCurve::flat() };
        let side_gain = if settings.width { 1.0 + (result.side_gain - 1.0) * amount } else { 1.0 };
        let loud = settings.loudness && amount > 0.0;
        Self {
            filter: (curve != MatchCurve::flat() || settings.phase == Phase::Linear)
                .then(|| MatchFilter::new(&curve, sample_rate, settings.phase)),
            side_gain: side_gain as f32,
            gain: if loud { 10f64.powf((result.loudness_db * amount - result.louder_by(&curve, side_gain)) / 20.0) as f32 } else { 1.0 },
            // A little room for what lies between the four places where the peak is read.
            ceiling: if loud { TRUE_PEAK_CEILING as f32 * 0.98 } else { f32::INFINITY },
            limiter: TruePeakLimiter::new(sample_rate),
        }
    }

    pub fn latency_samples(&self) -> u32 {
        self.filter.as_ref().map_or(0, MatchFilter::latency_samples) + self.limiter.latency()
    }

    /// How long it has to hear a song before it plays it whole.
    pub fn warm_up(&self) -> usize {
        self.filter.as_ref().map_or(0, |filter| filter.length) + self.limiter.latency() as usize
    }

    pub fn reset(&mut self) {
        if let Some(filter) = &mut self.filter {
            filter.reset();
        }
        self.limiter.reset();
    }

    /// Processes stereo audio in place with no allocation.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if let Some(filter) = &mut self.filter {
            filter.process(left, right);
        }
        if self.side_gain != 1.0 || self.gain != 1.0 {
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                let (mid, side) = ((*l + *r) * 0.5 * self.gain, (*l - *r) * 0.5 * self.side_gain * self.gain);
                (*l, *r) = (mid + side, mid - side);
            }
        }
        self.limiter.process(left, right, self.ceiling);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn tone(freq: f64, amplitude: f64, seconds: f64, rate: u32) -> (Vec<f32>, Vec<f32>) {
        let frames = (seconds * rate as f64).round() as usize;
        let samples: Vec<f32> = (0..frames)
            .map(|i| {
                (std::f64::consts::TAU * freq * i as f64 / rate as f64).sin() as f32 * amplitude as f32
            })
            .collect();
        (samples.clone(), samples)
    }

    fn join(a: &(Vec<f32>, Vec<f32>), b: &(Vec<f32>, Vec<f32>)) -> (Vec<f32>, Vec<f32>) {
        let mut left = a.0.clone();
        left.extend_from_slice(&b.0);
        let mut right = a.1.clone();
        right.extend_from_slice(&b.1);
        (left, right)
    }

    fn band(m: &Measurement, hz: f64) -> &Band {
        m.bands
            .iter()
            .find(|b| (b.center_hz - hz).abs() < 0.01)
            .expect("band center")
    }

    #[test]
    fn silent_and_too_short_songs_are_refused_with_a_plain_message() {
        let silence = vec![0.0; RATE as usize];
        let err = measure(&silence, &silence, RATE).unwrap_err();
        assert_eq!(err, MeasureError::Silence);
        assert!(err.to_string().to_lowercase().contains("silent"));

        let (l, r) = tone(1_000.0, 0.5, 0.2, RATE);
        let err = measure(&l, &r, RATE).unwrap_err();
        assert_eq!(err, MeasureError::TooShort);
        assert!(err.to_string().to_lowercase().contains("short"));
    }

    #[test]
    fn a_tone_lands_in_its_third_octave_band() {
        let (l, r) = tone(1_000.0, 0.5, 1.0, RATE);
        let m = measure(&l, &r, RATE).unwrap();
        let centre = band(&m, 1_000.0).level_db;
        assert!(centre > band(&m, 100.0).level_db + 40.0);
        assert!(centre > band(&m, 8_000.0).level_db + 40.0);
        assert!(band(&m, 1_000.0).width < 1e-6);
    }

    #[test]
    fn width_is_zero_for_mono_and_one_for_opposite_channels() {
        let (l, r) = tone(1_000.0, 0.2, 1.0, RATE);
        let mono = measure(&l, &r, RATE).unwrap();
        assert!(band(&mono, 1_000.0).width.abs() < 1e-6);
        let inverted: Vec<f32> = r.iter().map(|x| -x).collect();
        let opposite = measure(&l, &inverted, RATE).unwrap();
        assert!(band(&opposite, 1_000.0).width > 0.999);
    }

    #[test]
    fn quiet_parts_do_not_pull_the_measurement() {
        let loud = tone(1_000.0, 0.5, 2.0, RATE);
        let quiet = tone(100.0, 0.005, 2.0, RATE);
        let loud_only = measure(&loud.0, &loud.1, RATE).unwrap();
        let both = join(&loud, &quiet);
        let mixed = measure(&both.0, &both.1, RATE).unwrap();
        assert!((band(&loud_only, 1_000.0).level_db - band(&mixed, 1_000.0).level_db).abs() < 1.0);
        assert!(band(&mixed, 100.0).level_db < band(&mixed, 1_000.0).level_db - 30.0);
        assert!((loud_only.loudness_lufs - mixed.loudness_lufs).abs() < 0.6);
        assert!((loud_only.crest_db - mixed.crest_db).abs() < 0.6);
    }

    #[test]
    fn loudness_is_weighted_and_crest_is_peak_over_rms() {
        let (loud_l, loud_r) = tone(1_000.0, 0.2, 2.0, RATE);
        let (quiet_l, quiet_r) = tone(1_000.0, 0.02, 2.0, RATE);
        let loud = measure(&loud_l, &loud_r, RATE).unwrap();
        let quiet = measure(&quiet_l, &quiet_r, RATE).unwrap();
        assert!((loud.loudness_lufs - quiet.loudness_lufs - 20.0).abs() < 0.1);
        assert!((loud.crest_db - 3.010_299_9).abs() < 0.05);

        let (low_l, low_r) = tone(40.0, 0.2, 2.0, RATE);
        let low = measure(&low_l, &low_r, RATE).unwrap();
        assert!(
            loud.loudness_lufs - low.loudness_lufs > 2.0,
            "1 kHz {:.2} LUFS, 40 Hz {:.2} LUFS",
            loud.loudness_lufs,
            low.loudness_lufs
        );
    }

    fn flat_measurement(level_db: f64) -> Measurement {
        Measurement {
            bands: BAND_CENTERS_HZ.map(|center_hz| Band {
                center_hz,
                level_db,
                width: 0.0,
            }),
            loudness_lufs: -20.0,
            crest_db: 12.0,
        }
    }

    fn band_index(hz: f64) -> usize {
        BAND_CENTERS_HZ
            .iter()
            .position(|c| (c - hz).abs() < 0.01)
            .expect("band center")
    }

    #[test]
    fn matching_a_song_to_itself_gives_a_flat_curve() {
        let (l, r) = tone(1_000.0, 0.4, 2.0, RATE);
        let m = measure(&l, &r, RATE).unwrap();
        let curve = MatchCurve::between(&m, &m);
        assert!(curve.gain_db.iter().all(|g| g.abs() < 0.1));
        for step in 0..=200 {
            let hz = 10.0 * 1000f64.powf(step as f64 / 200.0);
            assert!(curve.gain_at(hz).abs() < 0.1, "{hz} Hz");
        }
    }

    #[test]
    fn a_louder_or_quieter_copy_of_the_song_gives_a_flat_curve() {
        let (l, r) = noise(2.0, RATE, 17);
        let mix = measure(&l, &r, RATE).unwrap();
        for db in [3.0f32, 8.0, 12.0, -10.0] {
            let scale = 10f32.powf(db / 20.0);
            let louder = |x: &[f32]| x.iter().map(|v| v * scale).collect::<Vec<f32>>();
            let copy = measure(&louder(&l), &louder(&r), RATE).unwrap();
            let curve = MatchCurve::between(&mix, &copy);
            assert!(curve.gain_db.iter().all(|g| g.abs() < 0.1), "{db} dB: {:?}", curve.gain_db);
        }
    }

    #[test]
    fn a_band_one_song_does_not_have_leaves_its_neighbours_alone() {
        let mut mix = flat_measurement(-30.0);
        mix.bands[band_index(1_000.0)].level_db = -140.0;
        let curve = MatchCurve::between(&mix, &flat_measurement(-22.0));
        assert!(curve.gain_db.iter().all(|g| g.abs() < 0.1), "{:?}", curve.gain_db);
    }

    #[test]
    fn the_curve_is_the_reference_minus_the_mix_clamped_to_six_db() {
        let mix = flat_measurement(-30.0);
        let mut reference = flat_measurement(-30.0);
        for hz in [500.0, 630.0, 800.0, 1_000.0, 1_250.0, 1_600.0, 2_000.0] {
            reference.bands[band_index(hz)].level_db = -10.0;
        }
        let curve = MatchCurve::between(&mix, &reference);
        let at_one_k = curve.gain_db[band_index(1_000.0)];
        assert!((at_one_k - 6.0).abs() < 0.01, "{at_one_k}");
        assert!(curve.gain_db.iter().all(|g| *g <= 6.0 + 1e-9 && *g >= -6.0 - 1e-9));
        let reversed = MatchCurve::between(&reference, &mix);
        assert!((reversed.gain_db[band_index(1_000.0)] + 6.0).abs() < 0.01);
    }

    #[test]
    fn the_difference_is_smoothed_to_about_an_octave() {
        let mix = flat_measurement(-30.0);
        let mut reference = flat_measurement(-30.0);
        reference.bands[band_index(1_000.0)].level_db = -24.0;
        let curve = MatchCurve::between(&mix, &reference);
        let centre = curve.gain_db[band_index(1_000.0)];
        assert!(centre > 0.5 && centre < 5.0, "centre {centre}");
        assert!(curve.gain_db[band_index(800.0)] > 0.2);
        assert!(curve.gain_db[band_index(1_250.0)] > 0.2);
        assert!(curve.gain_db[band_index(400.0)].abs() < 0.5);
        assert!(curve.gain_db[band_index(2_500.0)].abs() < 0.5);
    }

    #[test]
    fn the_curve_never_exceeds_six_db_and_rests_at_the_ends() {
        let mix = flat_measurement(-30.0);
        let mut reference = flat_measurement(-30.0);
        for band in &mut reference.bands {
            if band.center_hz <= 100.0 || band.center_hz >= 8_000.0 {
                band.level_db = -10.0;
            }
        }
        let curve = MatchCurve::between(&mix, &reference);
        for hz in [80.0, 10_000.0] {
            assert!((curve.gain_at(hz) - 6.0).abs() < 0.01, "{hz} Hz");
        }
        assert!(curve.gain_db[0].abs() < 0.5, "low end {}", curve.gain_db[0]);
        assert!(curve.gain_db[BAND_COUNT - 1].abs() < 5.5, "high end");
        for step in 0..=2_000 {
            let hz = 25_000f64.powf(step as f64 / 2_000.0);
            assert!(curve.gain_at(hz).abs() <= 6.0 + 1e-9, "{hz} Hz");
            if hz <= 30.0 || hz >= 20_000.0 {
                assert_eq!(curve.gain_at(hz), 0.0, "{hz} Hz");
            }
        }
        assert_eq!(curve.gain_at(30.0), 0.0);
        assert_eq!(curve.gain_at(20_000.0), 0.0);
    }

    fn test_curve() -> MatchCurve {
        let gain_db = BAND_CENTERS_HZ.map(|hz| {
            let octaves = (hz / 1_000.0).log2();
            (4.5 * (-0.5 * (octaves / 1.1).powi(2)).exp()
                - 4.0 * (-0.5 * ((octaves - 2.0) / 0.8).powi(2)).exp())
            .clamp(-MAX_GAIN_DB, MAX_GAIN_DB)
        });
        MatchCurve { gain_db }
    }

    fn noise(seconds: f64, rate: u32, seed: u64) -> (Vec<f32>, Vec<f32>) {
        let frames = (seconds * rate as f64).round() as usize;
        let mut state = seed;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let unit = ((state >> 33) as u32) as f64 / (1u64 << 31) as f64;
            ((unit * 2.0 - 1.0) * 0.12) as f32
        };
        let left: Vec<f32> = (0..frames).map(|_| next()).collect();
        let right: Vec<f32> = (0..frames).map(|_| next()).collect();
        (left, right)
    }

    fn peaking(samples: &mut [f32], rate: f64, f0: f64, q: f64, gain_db: f64) {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = std::f64::consts::TAU * f0 / rate;
        let alpha = w0.sin() / (2.0 * q);
        let b0 = (1.0 + alpha * a) / (1.0 + alpha / a);
        let b1 = (-2.0 * w0.cos()) / (1.0 + alpha / a);
        let b2 = (1.0 - alpha * a) / (1.0 + alpha / a);
        let a1 = (-2.0 * w0.cos()) / (1.0 + alpha / a);
        let a2 = (1.0 - alpha / a) / (1.0 + alpha / a);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0, 0.0, 0.0);
        for sample in samples.iter_mut() {
            let x = f64::from(*sample);
            let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = x;
            y2 = y1;
            y1 = y;
            *sample = y as f32;
        }
    }

    #[test]
    fn phase_and_latency_are_honest() {
        let curve = test_curve();
        let mut minimum = MatchFilter::new(&curve, RATE, Phase::Minimum);
        let mut linear = MatchFilter::new(&curve, RATE, Phase::Linear);
        assert_eq!(minimum.phase(), Phase::Minimum);
        assert_eq!(minimum.latency_samples(), 0);
        assert_eq!(linear.phase(), Phase::Linear);
        let delay = linear.latency_samples() as usize;
        assert!(delay > 0);

        let n = 8_192;
        let mut impulse = vec![0.0f32; n];
        impulse[0] = 1.0;
        let mut min_l = impulse.clone();
        let mut min_r = impulse.clone();
        minimum.process(&mut min_l, &mut min_r);
        assert!(min_l[0].abs() > 0.01, "minimum phase starts at once");

        let mut lin_l = impulse.clone();
        let mut lin_r = impulse;
        linear.process(&mut lin_l, &mut lin_r);
        assert!(lin_l[delay].abs() > 1e-3);
        for i in 0..=2 * delay {
            assert!(
                (lin_l[i] - lin_l[2 * delay - i]).abs() < 1e-5,
                "symmetry at {i}"
            );
        }
        assert!(lin_l[2 * delay + 1..].iter().all(|x| x.abs() < 1e-6));
    }

    fn impulse_response_db(filter: &mut MatchFilter, freqs: &[f64]) -> Vec<f64> {
        let mut l = vec![0.0f32; 16_384];
        l[0] = 1.0;
        let mut r = l.clone();
        filter.process(&mut l, &mut r);
        freqs
            .iter()
            .map(|&f| {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (i, &sample) in l.iter().enumerate() {
                    let angle = -std::f64::consts::TAU * f * i as f64 / RATE as f64;
                    let (sin, cos) = angle.sin_cos();
                    re += f64::from(sample) * cos;
                    im += f64::from(sample) * sin;
                }
                20.0 * re.hypot(im).log10()
            })
            .collect()
    }

    #[test]
    fn both_phases_follow_the_curve() {
        let curve = test_curve();
        let freqs: Vec<f64> = (0..50)
            .map(|i| 60.0 * (14_000.0f64 / 60.0).powf(i as f64 / 49.0))
            .collect();
        for phase in [Phase::Minimum, Phase::Linear] {
            let mut filter = MatchFilter::new(&curve, RATE, phase);
            let got = impulse_response_db(&mut filter, &freqs);
            for (&f, &level) in freqs.iter().zip(&got) {
                let want = curve.gain_at(f);
                assert!(
                    (level - want).abs() < 0.7,
                    "{phase:?} at {f:.1} Hz: got {level:+.2} dB, want {want:+.2} dB"
                );
            }
        }
    }

    #[test]
    fn a_known_eq_comes_back_within_one_db() {
        let (ref_l, ref_r) = noise(2.0, RATE, 17);
        let (mut mix_l, mut mix_r) = (ref_l.clone(), ref_r.clone());
        for (f0, q, gain_db) in [(120.0, 0.7, 4.0), (4_000.0, 0.9, -3.0), (10_000.0, 1.2, 2.5)] {
            peaking(&mut mix_l, RATE as f64, f0, q, gain_db);
            peaking(&mut mix_r, RATE as f64, f0, q, gain_db);
        }
        let mix = measure(&mix_l, &mix_r, RATE).unwrap();
        for louder in [1.0f32, 10f32.powf(0.5)] {
            let scaled = |x: &[f32]| x.iter().map(|v| v * louder).collect::<Vec<f32>>();
            let reference = measure(&scaled(&ref_l), &scaled(&ref_r), RATE).unwrap();
            let curve = MatchCurve::between(&mix, &reference);
            for phase in [Phase::Minimum, Phase::Linear] {
                let mut filter = MatchFilter::new(&curve, RATE, phase);
                let mut out_l = mix_l.clone();
                let mut out_r = mix_r.clone();
                filter.process(&mut out_l, &mut out_r);
                let matched = measure(&out_l, &out_r, RATE).unwrap();
                let left: Vec<(f64, f64)> = (0..BAND_COUNT)
                    .filter(|&b| (60.0..=14_000.0).contains(&BAND_CENTERS_HZ[b]))
                    .map(|b| (BAND_CENTERS_HZ[b], matched.bands[b].level_db - reference.bands[b].level_db))
                    .collect();
                // The songs keep their own loudness: only the shape has to agree.
                let mean = left.iter().map(|x| x.1).sum::<f64>() / left.len() as f64;
                for (hz, diff) in left {
                    assert!((diff - mean).abs() < 1.0, "{phase:?}, x{louder:.1}, {hz} Hz: {:+.2} dB", diff - mean);
                }
            }
        }
    }

    #[test]
    fn the_filter_gives_the_plain_sum_whatever_the_block() {
        let (input, _) = noise(0.2, RATE, 5);
        for phase in [Phase::Minimum, Phase::Linear] {
            let (taps, _) = design(&test_curve(), RATE, phase);
            let plain: Vec<f64> = (0..input.len())
                .map(|i| taps.iter().take(i + 1).enumerate().map(|(k, t)| t * f64::from(input[i - k])).sum())
                .collect();
            let mut filter = MatchFilter::new(&test_curve(), RATE, phase);
            for block in [1, 64, 511, 4_096] {
                filter.reset();
                let (mut l, mut r) = (input.clone(), input.iter().map(|x| -x).collect::<Vec<f32>>());
                for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
                    filter.process(l, r);
                }
                for (i, want) in plain.iter().enumerate() {
                    assert!((f64::from(l[i]) - want).abs() < 1e-5, "{phase:?}, blocks of {block}, left {i}");
                    assert!((f64::from(r[i]) + want).abs() < 1e-5, "{phase:?}, blocks of {block}, right {i}");
                }
            }
        }
    }

    #[test]
    fn a_flat_curve_leaves_the_song_alone() {
        let (input_l, input_r) = noise(0.1, RATE, 5);
        let curve = MatchCurve::flat();
        let mut minimum = MatchFilter::new(&curve, RATE, Phase::Minimum);
        let (mut min_l, mut min_r) = (input_l.clone(), input_r.clone());
        minimum.process(&mut min_l, &mut min_r);
        assert!(min_l.iter().zip(&input_l).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(min_r.iter().zip(&input_r).all(|(a, b)| (a - b).abs() < 1e-6));
        let mut linear = MatchFilter::new(&curve, RATE, Phase::Linear);
        let delay = linear.latency_samples() as usize;
        let (mut lin_l, mut lin_r) = (input_l.clone(), input_r.clone());
        linear.process(&mut lin_l, &mut lin_r);
        for i in 0..input_l.len() - delay {
            assert!((lin_l[i + delay] - input_l[i]).abs() < 1e-6);
            assert!((lin_r[i + delay] - input_r[i]).abs() < 1e-6);
        }
    }

    #[test]
    fn the_project_keeps_the_match_and_no_sound() {
        let mut mix = shaped_measurement(-31.5, 0.25);
        mix.bands[3].level_db = -200.0;
        let mut reference = shaped_measurement(-20.0, 0.4);
        reference.loudness_lufs = -9.0;
        reference.bands[band_index(4_000.0)].level_db = -14.0;
        let result = MatchResult::between(&mix, &reference);
        let saved = result.to_json();
        assert!(saved.len() < 2_048, "{}", saved.len());
        assert_eq!(MatchResult::from_json(&saved).unwrap(), result);
        for broken in ["{}", "null", &saved.replace("\"side_gain\":", "\"side_gain\":9"), &saved.replace("\"curve_db\":[", "\"curve_db\":[1.0,")] {
            assert!(MatchResult::from_json(broken).is_none(), "{broken}");
        }
    }

    use crate::test_support::no_alloc;

    fn settings(amount_percent: i32) -> MatchSettings {
        MatchSettings {
            amount_percent,
            balance: true,
            width: true,
            loudness: true,
            phase: Phase::Minimum,
        }
    }

    fn shaped_measurement(level_db: f64, width: f64) -> Measurement {
        Measurement {
            bands: BAND_CENTERS_HZ.map(|center_hz| Band {
                center_hz,
                level_db,
                width,
            }),
            loudness_lufs: -20.0,
            crest_db: 12.0,
        }
    }

    #[test]
    fn amount_scales_the_curve_and_zero_leaves_audio_alone() {
        let mix = flat_measurement(-30.0);
        let mut reference = flat_measurement(-30.0);
        for hz in [500.0, 630.0, 800.0, 1_000.0, 1_250.0, 1_600.0, 2_000.0] {
            reference.bands[band_index(hz)].level_db = -10.0;
        }
        let curve = MatchCurve::between(&mix, &reference);
        let scaled = curve.scaled(50);
        for i in 0..BAND_COUNT {
            assert!((scaled.gain_db[i] - curve.gain_db[i] * 0.5).abs() < 1e-12);
        }
        let response = |amount| {
            let mut s = settings(amount);
            s.width = false;
            s.loudness = false;
            let mut processor = MatchProcessor::new(&MatchResult::between(&mix, &reference), &s, RATE);
            let mut l = vec![0.0f32; 16_384];
            l[0] = 1.0;
            let mut r = l.clone();
            processor.process(&mut l, &mut r);
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &x) in l.iter().enumerate() {
                let a = -std::f64::consts::TAU * 1_000.0 * i as f64 / RATE as f64;
                let (sn, cs) = a.sin_cos();
                re += f64::from(x) * cs;
                im += f64::from(x) * sn;
            }
            20.0 * re.hypot(im).log10()
        };
        let full = response(100);
        let half = response(50);
        let zero = response(0);
        assert!((full - 6.0).abs() < 0.7, "full {full}");
        assert!((half - 3.0).abs() < 0.7, "half {half}");
        assert!(zero.abs() < 1e-3, "zero {zero}");
        let input: Vec<f32> = (0..2_048)
            .map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / RATE as f64).sin() as f32 * 0.3)
            .collect();
        let mut s = settings(0);
        s.phase = Phase::Linear;
        let mut p = MatchProcessor::new(&MatchResult::between(&mix, &reference), &s, RATE);
        let (mut l, mut r) = (input.clone(), input.clone());
        p.process(&mut l, &mut r);
        let late = p.latency_samples() as usize;
        assert!(late > 500);
        assert!(input.iter().zip(&l[late..]).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(input.iter().zip(&r[late..]).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn width_gain_and_switch_follow_the_reference_width() {
        let mix = shaped_measurement(-20.0, 0.333_333_333);
        let reference = shaped_measurement(-20.0, 0.5);
        // Half as much side energy as mid energy, to be as much as that.
        let gain = width_side_gain(&mix, &reference);
        assert!((gain - 2f64.sqrt()).abs() < 1e-5, "{gain}");
        let mono = shaped_measurement(-20.0, 0.0);
        assert_eq!(width_side_gain(&mono, &reference), 1.0);
        assert_eq!(width_side_gain(&reference, &mono), 0.5);
        assert_eq!(width_side_gain(&shaped_measurement(-20.0, 0.01), &reference), 2.0);
        // One mid and one side, late by the limiter: only the side gets the gain, and with all switches off neither.
        let play = |balance, width, loudness, amount_percent| {
            let s = MatchSettings { amount_percent, balance, width, loudness, phase: Phase::Minimum };
            let mut p = MatchProcessor::new(&MatchResult::between(&mix, &reference), &s, RATE);
            let (mut l, mut r) = (vec![0.0f32; 1_024], vec![0.0f32; 1_024]);
            (l[0], r[0]) = (0.3, 0.1);
            p.process(&mut l, &mut r);
            let late = p.latency_samples() as usize;
            ((l[late] + r[late]) / 2.0, (l[late] - r[late]) / 2.0)
        };
        for (played, side) in [(play(false, true, false, 100), 0.1 * 2f32.sqrt()), (play(false, true, false, 50), 0.05 + 0.05 * 2f32.sqrt()), (play(false, false, false, 100), 0.1)] {
            assert!((played.0 - 0.2).abs() < 1e-6 && (played.1 - side).abs() < 1e-6, "{played:?} for {side}");
        }
    }

    #[test]
    fn loudness_gain_scales_with_amount_and_respects_the_limiter() {
        let mut mix = shaped_measurement(-20.0, 0.0);
        let mut reference = shaped_measurement(-20.0, 0.0);
        mix.loudness_lufs = -20.0;
        reference.loudness_lufs = -14.0;
        let mut s = settings(100);
        s.balance = false;
        s.width = false;
        let mut full = MatchProcessor::new(&MatchResult::between(&mix, &reference), &s, RATE);
        let input: Vec<f32> = (0..4_800)
            .map(|i| (std::f64::consts::TAU * 1_000.0 * i as f64 / RATE as f64).sin() as f32 * 0.2)
            .collect();
        let (mut l, mut r) = (input.clone(), input.clone());
        full.process(&mut l, &mut r);
        let tail = &l[1_000..];
        let rms = (tail.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
        let expected = 0.2 / 2f64.sqrt() * 10f64.powf(6.0 / 20.0);
        assert!((20.0 * (rms / expected).log10()).abs() < 0.05, "{rms} {expected}");
        let mut half = MatchProcessor::new(&MatchResult::between(&mix, &reference), &settings(50), RATE);
        let (mut l, mut r) = (input.clone(), input.clone());
        half.process(&mut l, &mut r);
        let tail = &l[1_000..];
        let rms_half = (tail.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
        let expected_half = 0.2 / 2f64.sqrt() * 10f64.powf(3.0 / 20.0);
        assert!((20.0 * (rms_half / expected_half).log10()).abs() < 0.05);

        let mut loud = MatchProcessor::new(&MatchResult::between(&mix, &reference), &s, RATE);
        let hot: Vec<f32> = (0..RATE as usize / 2)
            .map(|i| (std::f64::consts::TAU * 1_000.0 * i as f64 / RATE as f64).sin() as f32 * 0.8)
            .collect();
        let (mut l, mut r) = (hot.clone(), hot);
        loud.process(&mut l, &mut r);
        let mut meter = EbuR128::new(2, RATE, Mode::TRUE_PEAK).unwrap();
        let interleaved: Vec<f32> = l.iter().zip(&r).flat_map(|(&a, &b)| [a, b]).collect();
        meter.add_frames_f32(&interleaved).unwrap();
        for channel in 0..2 {
            let peak = meter.true_peak(channel).unwrap();
            let db = 20.0 * peak.log10();
            assert!(db <= -1.0, "true peak {db:+.2} dB");
        }
    }

    fn true_peak_db(l: &[f32], r: &[f32]) -> f64 {
        let mut meter = EbuR128::new(2, RATE, Mode::TRUE_PEAK).unwrap();
        meter.add_frames_planar_f32(&[l, r]).unwrap();
        20.0 * meter.true_peak(0).unwrap().max(meter.true_peak(1).unwrap()).log10()
    }

    #[test]
    fn the_limiter_keeps_the_true_peak_under_its_ceiling_and_tells_its_delay() {
        let ceiling = TRUE_PEAK_CEILING as f32 * 0.98;
        let (noise_l, noise_r) = noise(1.0, RATE, 77);
        let square: Vec<f32> = (0..24_000).map(|i| if i % 4 < 2 { 1.1 } else { -1.1 }).collect();
        let hits: Vec<f32> = noise_l.iter().enumerate().map(|(i, x)| if i % 5_000 < 40 { x * 30.0 } else { *x }).collect();
        for (l, r) in [(square.clone(), square.iter().map(|x| -x).collect()), (hits, noise_r)] {
            let (mut l, mut r): (Vec<f32>, Vec<f32>) = (l, r);
            let mut limiter = TruePeakLimiter::new(RATE);
            no_alloc(|| limiter.process(&mut l, &mut r, ceiling));
            let db = true_peak_db(&l, &r);
            assert!(db <= -1.0, "true peak {db:+.2} dB");
        }
        // What stays below passes as it is, only late.
        let mut limiter = TruePeakLimiter::new(RATE);
        let (mut l, mut r) = (noise_l.clone(), noise_l.clone());
        limiter.process(&mut l, &mut r, ceiling);
        assert_eq!(l[limiter.latency() as usize..], noise_l[..noise_l.len() - limiter.latency() as usize]);
    }

    /// A low note 6 dB over the ceiling stays a note: what the limiter adds to it lies 40 dB below.
    #[test]
    fn the_limiter_holds_a_loud_low_note_without_roughness() {
        let (mut l, mut r) = tone(100.0, 1.75, 1.0, RATE);
        TruePeakLimiter::new(RATE).process(&mut l, &mut r, 0.873);
        let part = |hz: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, x) in l[24_000..].iter().enumerate() {
                let (sin, cos) = (std::f64::consts::TAU * hz * i as f64 / RATE as f64).sin_cos();
                re += f64::from(*x) * cos;
                im += f64::from(*x) * sin;
            }
            re.hypot(im)
        };
        let note = part(100.0);
        for over in 2..12 {
            let db = 20.0 * (part(100.0 * f64::from(over)) / note).log10();
            assert!(db < -40.0, "harmonic {over}: {db:.1} dB");
        }
    }

    #[test]
    fn the_delay_changes_with_the_phase_alone_and_playing_does_not_allocate() {
        let result = MatchResult::between(&shaped_measurement(-30.0, 0.2), &shaped_measurement(-20.0, 0.4));
        let limiter = TruePeakLimiter::new(RATE).latency();
        for phase in [Phase::Minimum, Phase::Linear] {
            let late: Vec<u32> = (0..16)
                .map(|k| {
                    let s = MatchSettings { amount_percent: if k & 8 > 0 { 0 } else { 100 }, balance: k & 1 > 0, width: k & 2 > 0, loudness: k & 4 > 0, phase };
                    MatchProcessor::new(&result, &s, RATE).latency_samples()
                })
                .collect();
            assert!(late.iter().all(|x| *x == late[0]), "{phase:?}: {late:?}");
            assert_eq!(late[0] > limiter, phase == Phase::Linear);
        }
        let mut processor = MatchProcessor::new(&result, &settings(100), RATE);
        let (mut l, mut r) = (vec![0.1f32; 1024], vec![-0.1f32; 1024]);
        no_alloc(|| processor.process(&mut l, &mut r));
    }
}
