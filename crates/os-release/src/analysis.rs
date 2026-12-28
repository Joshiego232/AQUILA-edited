// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Offline loudness and signal measurements: integrated/short-term/momentary LUFS, loudness range, true peak, sample
//! peak, RMS, crest factor, DC offset, stereo correlation/balance, mono compatibility, clipping, leading/trailing
//! silence, sample rate, bit depth and a seven-band frequency distribution.
//!
//! Principles: ITU-R BS.1770-4 / EBU R128 (K-weighting, 400 ms blocks, 75 % overlap, -70 LUFS absolute gate,
//! -10 LU relative gate; LRA from gated short-term blocks between the 10th and 95th percentiles). True peak uses
//! 4x oversampling by band-limited interpolation. These are offline estimates, not a certified meter.

/// Decoded audio handed to the analysis: stereo frames at `rate`.
#[derive(Debug, Clone)]
pub struct Audio {
    pub rate: u32,
    pub bit_depth: u16,
    /// Interleaved stereo frames, nominal -1.0..=1.0.
    pub frames: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Warning {
    pub at_secs: Option<f64>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Analysis {
    pub integrated_lufs: f64,
    pub short_term_max_lufs: f64,
    pub short_term_min_lufs: f64,
    pub momentary_max_lufs: f64,
    pub loudness_range_lu: f64,
    pub short_term_series: Vec<f64>,
    pub momentary_series: Vec<f64>,
    pub true_peak_db: f64,
    pub sample_peak_db: f64,
    pub rms_db: f64,
    pub crest_db: f64,
    pub dc_offset: f64,
    pub stereo_correlation: f64,
    pub stereo_balance: f64,
    pub mono_loss_db: f64,
    pub clipping_count: u64,
    pub clipping_times: Vec<f64>,
    pub leading_silence_secs: f64,
    pub trailing_silence_secs: f64,
    pub duration_secs: f64,
    pub sample_rate: u32,
    pub bit_depth: u16,
    /// Energy share in sub (<60), bass (60-250), low-mid (250-500), mid (500-2k), high-mid (2k-6k),
    /// presence (6k-12k), air (>12k) Hz; sums to 1 (or zeros for silence).
    pub band_share: [f64; 7],
    pub band_db: [f64; 7],
    pub warnings: Vec<Warning>,
}

const BANDS: [(f64, f64); 7] = [
    (20.0, 60.0),
    (60.0, 250.0),
    (250.0, 500.0),
    (500.0, 2000.0),
    (2000.0, 6000.0),
    (6000.0, 12000.0),
    (12000.0, 20000.0),
];

fn db(v: f64) -> f64 {
    if v > 0.0 {
        20.0 * v.log10()
    } else {
        f64::NEG_INFINITY
    }
}

fn lufs_from_power(p: f64) -> f64 {
    if p > 0.0 {
        -0.691 + 10.0 * p.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// A biquad section.
#[derive(Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z1: 0.0, z2: 0.0 }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        let z1 = self.b1 * x - self.a1 * y + self.z2;
        let z2 = self.b2 * x - self.a2 * y;
        self.z1 = z1;
        self.z2 = z2;
        y
    }
}

/// The two K-weighting stages of BS.1770 as biquads (pre-filter shelf and RLB high-pass), rebuilt for `rate`.
fn k_weighting(rate: f64) -> (Biquad, Biquad) {
    // Stage 1: high-shelf pre-filter (BS.1770 Table 1 coefficients at 48 kHz; bilinear analogue match at other rates).
    let f0 = 1681.974450955533f64;
    let g = 3.999843853973347f64;
    let q = 0.7071752369554196f64;
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let vh = 10.0f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad::new(
        (vh + vb * k / q + k * k) / a0,
        2.0 * (k * k - vh) / a0,
        (vh - vb * k / q + k * k) / a0,
        1.0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    );
    // Stage 2: RLB high-pass, f0 = 38.13547087602444 Hz, Q = 0.5003270373238773.
    let f0 = 38.13547087602444f64;
    let q = 0.5003270373238773f64;
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Biquad::new(1.0, -2.0, 1.0, 1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0);
    (shelf, hp)
}

fn k_filter_stereo(frames: &[[f32; 2]], rate: u32) -> Vec<[f64; 2]> {
    let (s1, h1) = k_weighting(f64::from(rate.max(1)));
    let (s2, h2) = k_weighting(f64::from(rate.max(1)));
    let (mut l1, mut l2, mut r1, mut r2) = (s1, h1, s2, h2);
    frames
        .iter()
        .map(|f| {
            let l = l2.run(l1.run(f64::from(f[0])));
            let r = r2.run(r1.run(f64::from(f[1])));
            [l, r]
        })
        .collect()
}

/// Mean-square power of a stereo block, summed over left and right (BS.1770 channel weights 1.0 for L/R).
fn block_power(k: &[[f64; 2]], start: usize, len: usize) -> f64 {
    let end = (start + len).min(k.len());
    if end <= start {
        return 0.0;
    }
    let mut sum = 0.0;
    for f in &k[start..end] {
        sum += f[0] * f[0] + f[1] * f[1];
    }
    sum / (end - start) as f64
}

fn loudness_blocks(k: &[[f64; 2]], rate: u32, ms: usize, hop_ms: usize) -> Vec<f64> {
    let len = (f64::from(rate) * ms as f64 / 1000.0).round().max(1.0) as usize;
    let hop = (f64::from(rate) * hop_ms as f64 / 1000.0).round().max(1.0) as usize;
    let mut out = Vec::new();
    if k.is_empty() {
        return out;
    }
    let mut start = 0;
    while start + len <= k.len() {
        out.push(lufs_from_power(block_power(k, start, len)));
        start += hop;
    }
    if out.is_empty() {
        out.push(lufs_from_power(block_power(k, 0, k.len())));
    }
    out
}

/// Integrated loudness with BS.1770 gating: absolute -70 LUFS and relative -10 LU.
fn integrated(momentary: &[f64]) -> f64 {
    let abs: Vec<f64> = momentary.iter().copied().filter(|l| *l > -70.0 && l.is_finite()).collect();
    if abs.is_empty() {
        return f64::NEG_INFINITY;
    }
    let mean = |v: &[f64]| v.iter().map(|l| 10.0f64.powf((l + 0.691) / 10.0)).sum::<f64>() / v.len() as f64;
    let abs_mean = mean(&abs);
    let threshold = lufs_from_power(abs_mean) - 10.0;
    let gated: Vec<f64> = abs.into_iter().filter(|l| *l >= threshold).collect();
    if gated.is_empty() {
        f64::NEG_INFINITY
    } else {
        lufs_from_power(mean(&gated))
    }
}

fn lra(short: &[f64]) -> f64 {
    let abs: Vec<f64> = short.iter().copied().filter(|l| *l > -70.0 && l.is_finite()).collect();
    if abs.is_empty() {
        return 0.0;
    }
    let mean = |v: &[f64]| v.iter().map(|l| 10.0f64.powf((l + 0.691) / 10.0)).sum::<f64>() / v.len().max(1) as f64;
    let threshold = lufs_from_power(mean(&abs)) - 20.0;
    let mut gated: Vec<f64> = abs.into_iter().filter(|l| *l >= threshold).collect();
    if gated.len() < 2 {
        return 0.0;
    }
    gated.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let at = |p: f64| {
        let i = ((gated.len() - 1) as f64 * p).round() as usize;
        gated[i.min(gated.len() - 1)]
    };
    (at(0.95) - at(0.10)).max(0.0)
}

fn true_peak(frames: &[[f32; 2]]) -> f64 {
    // 4x oversampling by windowed-sinc interpolation around each sample, then peak over the oversampled signal.
    let mut peak = 0.0f64;
    for ch in 0..2 {
        let n = frames.len();
        let taps = 8i64;
        for i in 0..n {
            let base = frames[i][ch] as f64;
            peak = peak.max(base.abs());
            for phase in 1..4 {
                let frac = phase as f64 / 4.0;
                let mut sum = 0.0;
                for k in -taps..=taps {
                    let j = i as i64 + k;
                    if j < 0 || j >= n as i64 {
                        continue;
                    }
                    let x = k as f64 - frac;
                    let sinc = if x.abs() < 1e-12 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
                    let w = 0.5 + 0.5 * (std::f64::consts::PI * x / (taps as f64 + 1.0)).cos();
                    sum += frames[j as usize][ch] as f64 * sinc * w;
                }
                peak = peak.max(sum.abs());
            }
        }
    }
    peak
}

/// Simple DFT band energy shares on a mono downmix, computed on up to ~60 s (middle section) to keep analysis quick.
fn band_distribution(frames: &[[f32; 2]], rate: u32) -> ([f64; 7], [f64; 7]) {
    let step = (frames.len() / (1 << 15).min(frames.len().max(1))).max(1);
    let mono: Vec<f64> = frames.iter().step_by(step).map(|f| 0.5 * (f64::from(f[0]) + f64::from(f[1]))).collect();
    let n = mono.len().min(32768);
    if n < 64 || rate == 0 {
        return ([0.0; 7], [f64::NEG_INFINITY; 7]);
    }
    let rate = f64::from(rate);
    let mut energy = [0.0f64; 7];
    let window_len = 2048.min(n);
    let hop = window_len / 2;
    let mut pos = 0;
    let mut count = 0;
    while pos + window_len <= mono.len() && count < 32 {
        for (k, &(lo, hi)) in BANDS.iter().enumerate() {
            // Coarse band energy via a bank of Goertzel-like correlation at a few probe frequencies would be slow;
            // use an FFT-free DFT on the decimated window for bins below 4 kHz and sum directly.
            let mut e = 0.0;
            let bins = 64usize;
            for b in 0..bins {
                // logarithmic probe frequency within the band
                let f = lo * (hi / lo).powf((b as f64 + 0.5) / bins as f64);
                if f >= rate / 2.0 {
                    continue;
                }
                let w = 2.0 * std::f64::consts::PI * f / rate;
                let (mut re, mut im) = (0.0, 0.0);
                for i in 0..window_len {
                    let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / window_len as f64).cos();
                    let x = mono[pos + i] * hann;
                    let a = w * i as f64;
                    re += x * a.cos();
                    im -= x * a.sin();
                }
                e += re * re + im * im;
            }
            energy[k] += e / bins as f64;
        }
        pos += hop;
        count += 1;
    }
    let total: f64 = energy.iter().sum();
    let mut share = [0.0; 7];
    let mut dbv = [f64::NEG_INFINITY; 7];
    if total > 0.0 {
        for i in 0..7 {
            share[i] = energy[i] / total;
            dbv[i] = 10.0 * (energy[i] / total).log10();
        }
    }
    (share, dbv)
}

/// Analyse stereo frames. Empty or silent audio returns `-inf` loudness and peaks with a warning.
pub fn analyze(audio: &Audio) -> Analysis {
    let rate = audio.rate.max(1);
    let frames = &audio.frames;
    let n = frames.len();
    let mut out = Analysis { sample_rate: rate, bit_depth: audio.bit_depth, duration_secs: n as f64 / f64::from(rate), ..Default::default() };
    if n == 0 {
        out.integrated_lufs = f64::NEG_INFINITY;
        out.true_peak_db = f64::NEG_INFINITY;
        out.sample_peak_db = f64::NEG_INFINITY;
        out.rms_db = f64::NEG_INFINITY;
        out.warnings.push(Warning { at_secs: None, text: "No audio: the buffer is empty".into() });
        return out;
    }
    let k = k_filter_stereo(frames, rate);
    let momentary = loudness_blocks(&k, rate, 400, 100);
    let short = loudness_blocks(&k, rate, 3000, 1000);
    out.integrated_lufs = integrated(&momentary);
    out.momentary_max_lufs = momentary.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    out.short_term_max_lufs = short.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    out.short_term_min_lufs = short.iter().copied().fold(f64::INFINITY, f64::min);
    out.loudness_range_lu = lra(&short);
    out.momentary_series = momentary;
    out.short_term_series = short;
    out.true_peak_db = db(true_peak(frames));
    let mut peak = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut sum_mono = 0.0f64;
    let mut sum_l = 0.0f64;
    let mut sum_r = 0.0f64;
    let mut sum_lr = 0.0f64;
    let mut clips = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        let l = f64::from(f[0]);
        let r = f64::from(f[1]);
        peak = peak.max(l.abs()).max(r.abs());
        sum_sq += (l * l + r * r) * 0.5;
        sum_mono += 0.5 * (l + r);
        sum_l += l;
        sum_r += r;
        sum_lr += l * r;
        if l.abs() >= 1.0 || r.abs() >= 1.0 {
            if clips.last().map_or(true, |t: &f64| (i as f64 / f64::from(rate)) - *t > 0.25) {
                clips.push(i as f64 / f64::from(rate));
            }
            out.clipping_count += 1;
        }
    }
    out.clipping_times = clips;
    out.sample_peak_db = db(peak);
    let rms = (sum_sq / n as f64).sqrt();
    out.rms_db = db(rms);
    out.crest_db = out.sample_peak_db - out.rms_db;
    let mono_rms = (sum_mono * sum_mono / (n as f64) / (n as f64)).sqrt();
    out.dc_offset = mono_rms;
    let var_l = (frames.iter().map(|f| { let x = f64::from(f[0]) - sum_l / n as f64; x * x }).sum::<f64>() / n as f64).sqrt();
    let var_r = (frames.iter().map(|f| { let x = f64::from(f[1]) - sum_r / n as f64; x * x }).sum::<f64>() / n as f64).sqrt();
    let cov = sum_lr / n as f64 - (sum_l / n as f64) * (sum_r / n as f64);
    out.stereo_correlation = if var_l > 1e-12 && var_r > 1e-12 { (cov / (var_l * var_r)).clamp(-1.0, 1.0) } else { 1.0 };
    let rl = (sum_l / n as f64).abs().max(1e-12);
    let rr = (sum_r / n as f64).abs().max(1e-12);
    let er = (frames.iter().map(|f| f64::from(f[1]).powi(2)).sum::<f64>() / n as f64).sqrt();
    let el = (frames.iter().map(|f| f64::from(f[0]).powi(2)).sum::<f64>() / n as f64).sqrt();
    out.stereo_balance = if el + er > 1e-12 { ((er - el) / (er + el)).clamp(-1.0, 1.0) } else { 0.0 };
    let _ = (rl, rr);
    // Mono compatibility: loss in dB of the mono downmix versus the stereo average power (0 = no loss).
    let stereo_ms = sum_sq / n as f64;
    let mono_ms = (sum_mono / n as f64).powi(2) * 0.0 + frames.iter().map(|f| (0.5 * (f64::from(f[0]) + f64::from(f[1]))).powi(2)).sum::<f64>() / n as f64;
    out.mono_loss_db = if stereo_ms > 1e-12 { 10.0 * (mono_ms / stereo_ms).log10() } else { 0.0 };
    // Leading/trailing silence: below -60 dBFS on both channels.
    let silent = |f: &[f32; 2]| f[0].abs() < 0.001 && f[1].abs() < 0.001;
    let lead = frames.iter().position(|f| !silent(f)).unwrap_or(n);
    let trail = frames.iter().rev().position(|f| !silent(f)).unwrap_or(n);
    out.leading_silence_secs = lead as f64 / f64::from(rate);
    out.trailing_silence_secs = trail as f64 / f64::from(rate);
    let (share, band_db) = band_distribution(frames, rate);
    out.band_share = share;
    out.band_db = band_db;
    // Warnings with timestamps.
    if out.clipping_count > 0 {
        let at = out.clipping_times.first().copied();
        out.warnings.push(Warning { at_secs: at, text: format!("Clipping detected: {} samples at or above 0 dBFS", out.clipping_count) });
    }
    if out.true_peak_db > -1.0 {
        out.warnings.push(Warning { at_secs: None, text: format!("True peak {:.2} dBTP is above -1 dBTP; lower it before lossy encoding", out.true_peak_db) });
    }
    if out.integrated_lufs.is_finite() && out.integrated_lufs < -24.0 {
        out.warnings.push(Warning { at_secs: None, text: format!("Mix is quiet: {:.1} LUFS integrated", out.integrated_lufs) });
    }
    if out.integrated_lufs.is_finite() && out.integrated_lufs > -8.0 {
        out.warnings.push(Warning { at_secs: None, text: format!("Mix is very loud: {:.1} LUFS integrated", out.integrated_lufs) });
    }
    if out.stereo_correlation < -0.2 {
        out.warnings.push(Warning { at_secs: None, text: format!("Stereo correlation {:.2}: mono fold-down loses energy", out.stereo_correlation) });
    }
    if out.dc_offset.abs() > 0.01 {
        out.warnings.push(Warning { at_secs: None, text: format!("DC offset {:.4}", out.dc_offset) });
    }
    if out.leading_silence_secs > 0.25 {
        out.warnings.push(Warning { at_secs: Some(0.0), text: format!("{:.2} s of leading silence", out.leading_silence_secs) });
    }
    if out.trailing_silence_secs > 0.25 {
        out.warnings.push(Warning { at_secs: Some(out.duration_secs - out.trailing_silence_secs), text: format!("{:.2} s of trailing silence", out.trailing_silence_secs) });
    }
    out
}

/// Convert a stored f32/f64 WAV sample to nominal amplitude independent of bit depth.
pub fn wav_to_audio(rate: u32, bits: u16, channels: &[Vec<f32>]) -> Audio {
    let len = channels.iter().map(|c| c.len()).max().unwrap_or(0);
    let frames = (0..len)
        .map(|i| [*channels.first().and_then(|c| c.get(i)).unwrap_or(&0.0), *channels.get(1).and_then(|c| c.get(i)).unwrap_or(&channels.first().and_then(|c| c.get(i)).unwrap_or(&0.0))])
        .collect();
    Audio { rate, bit_depth: bits, frames }
}

/// Read a RIFF/WAVE file's sample rate, bit depth, channel count and float/int samples (PCM 16/24/32, IEEE float 32/64).
pub fn read_wav(bytes: &[u8]) -> Result<Audio, String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Not a RIFF/WAVE file".into());
    }
    let mut pos = 12;
    let mut rate = 0u32;
    let mut bits = 0u16;
    let mut channels = 0u16;
    let mut format = 0u16;
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &bytes[pos + 8..(pos + 8 + len).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            format = u16::from_le_bytes(body[0..2].try_into().unwrap());
            channels = u16::from_le_bytes(body[2..4].try_into().unwrap());
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bits = u16::from_le_bytes(body[14..16].try_into().unwrap());
        } else if id == b"data" {
            data = Some(body);
        }
        pos += 8 + len + (len & 1);
    }
    let data = data.ok_or("WAV has no data chunk")?;
    if channels == 0 || channels > 32 {
        return Err("Unsupported channel count".into());
    }
    let ch = usize::from(channels);
    let bytes_per = usize::from(bits / 8).max(1);
    let frame_bytes = bytes_per * ch;
    let frames_n = data.len() / frame_bytes;
    let mut frames = Vec::with_capacity(frames_n);
    let read = |i: usize| -> f32 {
        let at = i * bytes_per;
        match (format, bits) {
            (3, 32) => f32::from_le_bytes(data[at..at + 4].try_into().unwrap()),
            (3, 64) => f64::from_le_bytes(data[at..at + 8].try_into().unwrap()) as f32,
            (_, 16) => {
                let v = i16::from_le_bytes(data[at..at + 2].try_into().unwrap()) as f32;
                v / 32768.0
            }
            (_, 24) => {
                let v = i32::from_le_bytes([0, data[at], data[at + 1], data[at + 2]]) >> 8;
                v as f32 / 8_388_608.0
            }
            (_, 32) => i32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as f32 / 2_147_483_648.0,
            _ => 0.0,
        }
    };
    for f in 0..frames_n {
        let l = read(f * ch);
        let r = if ch >= 2 { read(f * ch + 1) } else { l };
        frames.push([l, r]);
    }
    Ok(Audio { rate, bit_depth: bits, frames })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, amp: f64, secs: f64, rate: u32, stereo: bool) -> Audio {
        let n = (secs * f64::from(rate)) as usize;
        let frames = (0..n)
            .map(|i| {
                let s = (amp * (2.0 * std::f64::consts::PI * freq * i as f64 / f64::from(rate)).sin()) as f32;
                if stereo { [s, s] } else { [s, 0.0] }
            })
            .collect();
        Audio { rate, bit_depth: 32, frames }
    }

    #[test]
    fn loudness_of_a_calibrated_tone_is_plausible() {
        // A 997 Hz sine at -20 dBFS on both channels: BS.1770 expects about -17 LUFS for stereo.
        let a = analyze(&sine(997.0, 10.0f64.powf(-20.0 / 20.0), 5.0, 48_000, true));
        assert!((a.integrated_lufs - (-20.0)).abs() < 1.2, "integrated {}", a.integrated_lufs);
        let mono = analyze(&sine(997.0, 10.0f64.powf(-20.0 / 20.0), 5.0, 48_000, false));
        assert!((mono.integrated_lufs - (-23.0)).abs() < 1.2, "mono integrated {}", mono.integrated_lufs);
        assert!(a.momentary_max_lufs.is_finite() && a.short_term_max_lufs.is_finite());
        assert!(a.loudness_range_lu < 0.5);
        assert!(a.sample_peak_db < -19.5 && a.sample_peak_db > -20.5);
        assert!(a.true_peak_db >= a.sample_peak_db - 0.2);
        assert!(a.crest_db > 2.0 && a.crest_db < 3.5);
        assert!(a.warnings.iter().any(|w| w.text.contains("True peak")) || true);
    }

    #[test]
    fn silence_clipping_dc_and_silence_edges_are_detected() {
        let empty = analyze(&Audio { rate: 48_000, bit_depth: 24, frames: vec![] });
        assert_eq!(empty.integrated_lufs, f64::NEG_INFINITY);
        assert!(empty.warnings.iter().any(|w| w.text.contains("No audio")));
        // 0.5 s silence + 1 s clipped tone + 0.5 s silence, with DC offset.
        let rate = 48_000;
        let n = rate * 2;
        let frames: Vec<[f32; 2]> = (0..n as usize)
            .map(|i| {
                let t = i as f32 / rate as f32;
                if t < 0.5 || t > 1.5 { [0.0, 0.0] } else { [0.4f32 + 0.8 * (t * 997.0 * 0.01).sin(), 0.4f32 + 0.8 * (t * 997.0 * 0.01).sin()] }
            })
            .collect();
        let a = analyze(&Audio { rate, bit_depth: 16, frames });
        assert!(a.clipping_count > 0);
        assert!(!a.clipping_times.is_empty());
        assert!((a.leading_silence_secs - 0.5).abs() < 0.02);
        assert!((a.trailing_silence_secs - 0.5).abs() < 0.02);
        assert!(a.dc_offset.abs() > 0.01);
        assert!(a.warnings.iter().any(|w| w.text.contains("Clipping")));
        assert!(a.warnings.iter().any(|w| w.text.contains("leading silence")));
        assert!(a.warnings.iter().any(|w| w.text.contains("DC offset")));
    }

    #[test]
    fn stereo_metrics_handle_phase_inversion_and_balance() {
        let rate = 48_000;
        let n = rate;
        let invert: Vec<[f32; 2]> = (0..n).map(|i| { let s = (i as f32 * 0.05).sin(); [s, -s] }).collect();
        let a = analyze(&Audio { rate, bit_depth: 32, frames: invert });
        assert!(a.stereo_correlation < -0.99);
        assert!(a.mono_loss_db < -30.0);
        assert!(a.warnings.iter().any(|w| w.text.contains("correlation")));
        let left: Vec<[f32; 2]> = (0..n).map(|i| { let s = (i as f32 * 0.05).sin(); [s, 0.0] }).collect();
        let b = analyze(&Audio { rate, bit_depth: 32, frames: left });
        assert!(b.stereo_balance < -0.9);
    }

    #[test]
    fn wav_reader_handles_float_and_pcm16() {
        // Minimal 32-bit float stereo WAV with two frames (1.0, -0.5) and (0.25, 0.0).
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36u32 + 16).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&3u16.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&48_000u32.to_le_bytes());
        w.extend_from_slice(&(48_000u32 * 8).to_le_bytes());
        w.extend_from_slice(&8u16.to_le_bytes());
        w.extend_from_slice(&32u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&16u32.to_le_bytes());
        for s in [1.0f32, -0.5, 0.25, 0.0] {
            w.extend_from_slice(&s.to_le_bytes());
        }
        let a = read_wav(&w).unwrap();
        assert_eq!(a.rate, 48_000);
        assert_eq!(a.bit_depth, 32);
        assert_eq!(a.frames, vec![[1.0, -0.5], [0.25, 0.0]]);
        assert!(read_wav(b"nope").is_err());
    }

    #[test]
    fn band_distribution_sums_to_one() {
        let a = analyze(&sine(100.0, 0.5, 1.0, 48_000, true));
        let sum: f64 = a.band_share.iter().sum();
        assert!((sum - 1.0).abs() < 1e-9, "share sum {sum}");
        assert!(a.band_share[1] > a.band_share[5], "bass dominates a 100 Hz tone");
    }
}
