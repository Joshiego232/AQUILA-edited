// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Measuring songs, the correction curve between them, and the matching filter.

use ebur128::{EbuR128, Mode};
use realfft::RealFftPlanner;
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

    /// Reference minus mix, smoothed to about an octave, clamped, and rested at the ends.
    pub fn between(mix: &Measurement, reference: &Measurement) -> Self {
        let mut raw = [0.0f64; BAND_COUNT];
        for b in 0..BAND_COUNT {
            let m = mix.bands[b].level_db;
            let r = reference.bands[b].level_db;
            raw[b] = if m <= 10.0 * POWER_FLOOR.log10() || r <= 10.0 * POWER_FLOOR.log10() {
                0.0
            } else {
                r - m
            };
        }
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
        let reference = flat_measurement(-10.0);
        let curve = MatchCurve::between(&mix, &reference);
        let mid = curve.gain_db[band_index(1_000.0)];
        assert!((mid - 6.0).abs() < 0.01);
        assert!(curve.gain_db[0].abs() < 0.5, "low end {}", curve.gain_db[0]);
        assert!(curve.gain_db[BAND_COUNT - 1].abs() < mid - 0.5, "high end");
        for step in 0..=2_000 {
            let hz = 1.0 * 25_000f64.powf(step as f64 / 2_000.0);
            assert!(curve.gain_at(hz).abs() <= 6.0 + 1e-9, "{hz} Hz");
            if hz <= 30.0 || hz >= 20_000.0 {
                assert_eq!(curve.gain_at(hz), 0.0, "{hz} Hz");
            }
        }
        assert_eq!(curve.gain_at(30.0), 0.0);
        assert_eq!(curve.gain_at(20_000.0), 0.0);
        assert!((curve.gain_at(1_000.0) - mid).abs() < 1e-9);
        assert!(curve.gain_at(500.0) > 0.0);
    }
}
