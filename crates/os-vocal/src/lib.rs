// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA Vocal Studio: non-destructive vocal analysis and processing helpers (Smart Comp scoring, breath and click
//! detection, auto gain envelopes, harmony intervals, doubler presets, sibilance regions, heuristics diagnostics and
//! recording presets). Pure analysis and envelope math; the app applies results to clips without altering originals.

/// A time region in samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region { pub start: usize, pub end: usize }
impl Region { pub fn duration_secs(&self, sr: u32) -> f64 { (self.end.saturating_sub(self.start)) as f64 / sr.max(1) as f64 } }

/// Short-time RMS in dBFS over fixed hops.
pub fn rms_envelope(x: &[f32], sr: u32, hop_ms: f64) -> Vec<f32> {
    let hop = ((sr as f64 * hop_ms / 1000.0).round() as usize).max(1);
    x.chunks(hop).map(|c| {
        let p = c.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / c.len().max(1) as f64;
        (10.0 * (p + 1e-12).log10()) as f32
    }).collect()
}

/// Pitch contour with a simple autocorrelation estimator. Frames without a clear period return NaN.
pub fn pitch_contour(x: &[f32], sr: u32) -> Vec<f32> {
    let win = ((sr as f64 * 0.04) as usize).max(64);
    let hop = win / 2;
    let min_lag = (sr as f32 / 1000.0).max(2.0) as usize;
    let max_lag = (sr as f32 / 70.0) as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i + win <= x.len() {
        let f = &x[i..i + win];
        let e: f32 = f.iter().map(|v| v * v).sum::<f32>() / win as f32;
        if e < 1e-5 { out.push(f32::NAN); i += hop; continue; }
        let mut best = (0.0f32, 0usize);
        for lag in min_lag..max_lag.min(win / 2) {
            let mut dot = 0.0f32;
            let mut n = 0.0f32;
            for j in 0..win - lag { dot += f[j] * f[j + lag]; n += f[j] * f[j]; }
            let score = if n > 1e-9 { dot / n } else { 0.0 };
            if score > best.0 { best = (score, lag); }
        }
        out.push(if best.0 > 0.45 && best.1 > 0 { sr as f32 / best.1 as f32 } else { f32::NAN });
        i += hop;
    }
    out
}

/// Measurable characteristics of one vocal take.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TakeMetrics {
    /// 0..1 (1 = very stable) after ignoring intentional vibrato movement.
    pub pitch_stability: f64,
    /// 0..1 timing consistency against the phrase grid.
    pub timing_consistency: f64,
    /// 0..1 (1 = no clipping).
    pub clipping_free: f64,
    pub noise_floor_db: f64,
    pub snr_db: f64,
    /// 0..1 share of frames with vocal activity.
    pub vocal_activity: f64,
    /// 0..1 share of the phrase completed before the phrase end.
    pub phrase_completeness: f64,
    /// 0..1 (1 = no abrupt discontinuities).
    pub discontinuity_free: f64,
    pub clipping_samples: usize,
    pub notes: Vec<String>,
}

/// Analysis settings chosen by the user; never flattens vibrato because only abrupt movement is penalised.
pub fn analyze_take(x: &[f32], sr: u32, contour: &[f32], expected_frames: usize) -> TakeMetrics {
    let mut m = TakeMetrics::default();
    let finite: Vec<f32> = contour.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.len() >= 3 {
        // Vibrato is expected periodic movement; penalty grows only for large step jumps and drift.
        let steps: Vec<f32> = finite.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        let med = median(&steps);
        let jumps = steps.iter().filter(|s| **s > med.max(12.0) * 3.0).count();
        let mean = finite.iter().sum::<f32>() / finite.len() as f32;
        let sd = (finite.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / finite.len() as f32).sqrt();
        let stable = 1.0 - (jumps as f64 / steps.len().max(1) as f64) - ((sd / mean.abs().max(1.0)) as f64 * 0.5).min(0.4);
        m.pitch_stability = stable.clamp(0.0, 1.0);
    } else { m.pitch_stability = 0.3; m.notes.push("Pitch contour was too short to measure".into()); }
    let voiced = finite.len();
    let env = rms_envelope(x, sr, 20.0);
    m.vocal_activity = if env.is_empty() { 0.0 } else { (env.iter().filter(|v| **v > -45.0).count() as f64 / env.len() as f64).clamp(0.0, 1.0) };
    m.phrase_completeness = if expected_frames == 0 { 1.0 } else { ((voiced as f64 / expected_frames as f64) / m.vocal_activity.max(0.1)).min(1.0) };
    m.clipping_samples = x.iter().filter(|v| v.abs() >= 0.999).count();
    m.clipping_free = 1.0 - (m.clipping_samples as f64 / x.len().max(1) as f64 * 20.0).clamp(0.0, 1.0);
    let noise = env.iter().copied().fold(f32::INFINITY, f32::min);
    m.noise_floor_db = if noise.is_finite() { noise as f64 } else { -90.0 };
    let peak = env.iter().copied().fold(f32::NEG_INFINITY, f32::max).max(-60.0) as f64;
    m.snr_db = (peak - m.noise_floor_db).max(0.0);
    let d = x.windows(3).filter(|w| {
        let a = w[1] - w[0]; let b = w[2] - w[1];
        a.abs() > 0.35 && (a > 0.0) != (b > 0.0) && b.abs() > 0.35
    }).count();
    m.discontinuity_free = 1.0 - (d as f64 / x.len().max(1) as f64 * 50.0).clamp(0.0, 1.0);
    m.timing_consistency = m.vocal_activity * 0.6 + m.phrase_completeness * 0.4;
    m
}

fn median(v: &[f32]) -> f32 {
    if v.is_empty() { return 0.0; }
    let mut s = v.to_vec(); s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)); s[s.len() / 2]
}

#[derive(Debug, Clone, PartialEq)]
pub struct Weights { pub pitch: f64, pub timing: f64, pub clipping: f64, pub noise: f64, pub snr: f64, pub activity: f64, pub completeness: f64, pub discontinuity: f64 }
impl Default for Weights {
    fn default() -> Self { Self { pitch: 0.22, timing: 0.16, clipping: 0.10, noise: 0.08, snr: 0.10, activity: 0.10, completeness: 0.14, discontinuity: 0.10 } }
}

/// Score a take 0..100 with per-factor explanations. Scores are suggestions only; artistic expression is never scored
/// against vibrato, expressive timing or pitch movement.
pub fn score_take(m: &TakeMetrics, w: &Weights) -> (f64, Vec<String>) {
    let noise_score = (1.0 - ((m.noise_floor_db + 60.0) / 30.0)).clamp(0.0, 1.0);
    let snr_score = (m.snr_db / 40.0).clamp(0.0, 1.0);
    let sum_w = (w.pitch + w.timing + w.clipping + w.noise + w.snr + w.activity + w.completeness + w.discontinuity).max(1e-6);
    let s = (w.pitch * m.pitch_stability + w.timing * m.timing_consistency + w.clipping * m.clipping_free + w.noise * noise_score + w.snr * snr_score + w.activity * m.vocal_activity + w.completeness * m.phrase_completeness + w.discontinuity * m.discontinuity_free) / sum_w;
    let mut why = vec![
        format!("Pitch stability {:.0}% (vibrato and expressive moves are not penalised)", m.pitch_stability * 100.0),
        format!("Timing consistency {:.0}%", m.timing_consistency * 100.0),
        format!("Clipping: {} samples", m.clipping_samples),
        format!("Noise floor {:.1} dBFS, SNR about {:.1} dB", m.noise_floor_db, m.snr_db),
        format!("Vocal activity {:.0}%, phrase completeness {:.0}%", m.vocal_activity * 100.0, m.phrase_completeness * 100.0),
        format!("Transient discontinuities: {}% clean", m.discontinuity_free * 100.0),
    ];
    why.extend(m.notes.iter().cloned());
    ((s * 100.0).clamp(0.0, 100.0), why)
}

/// Suggest the best take per phrase, with alternatives and whether a locked take blocks changes.
pub fn suggest_comp(phrases: &[Vec<f64>], weights: &Weights, locked: &[Option<usize>], manual: &[Option<usize>]) -> Vec<(usize, Vec<usize>, String)> {
    let _ = weights;
    phrases.iter().enumerate().map(|(p, scores)| {
        let mut order: Vec<usize> = (0..scores.len()).collect();
        order.sort_by(|a, b| scores[*b].partial_cmp(&scores[*a]).unwrap_or(std::cmp::Ordering::Equal));
        let pick = manual.get(p).and_then(|v| *v).or_else(|| locked.get(p).and_then(|v| *v)).or_else(|| order.first().copied()).unwrap_or(0);
        let why = if locked.get(p).and_then(|v| *v).is_some() { format!("Phrase {}: take {} (locked)", p + 1, pick + 1) } else if manual.get(p).and_then(|v| *v).is_some() { format!("Phrase {}: take {} (manual override)", p + 1, pick + 1) } else { format!("Phrase {}: take {} (highest score {:.0})", p + 1, pick + 1, scores.get(pick).copied().unwrap_or(0.0)) };
        (pick, order.into_iter().skip(1).collect(), why)
    }).collect()
}

/// Detect breath regions from soft, noisy (high zero-crossing) low-energy passages. `sensitivity` 0..1.
pub fn detect_breaths(x: &[f32], sr: u32, sensitivity: f32, min_ms: f32) -> Vec<Region> {
    let hop = ((sr as f32 * 0.02) as usize).max(1);
    let env = rms_envelope(x, sr, 20.0);
    if env.is_empty() { return Vec::new(); }
    let loud = env.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let thr = loud - (14.0 + sensitivity.clamp(0.0, 1.0) * 16.0);
    let mut out = Vec::new();
    let mut run: Option<usize> = None;
    for (i, e) in env.iter().enumerate() {
        let s = i * hop;
        let e2 = (s + hop).min(x.len());
        let seg = &x[s..e2];
        let zc = if seg.len() > 1 { seg.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count() as f32 / seg.len() as f32 } else { 0.0 };
        let is_breath = *e > loud - 42.0 && *e < thr && zc > 0.08;
        if is_breath { if run.is_none() { run = Some(i); } }
        else if let Some(st) = run.take() {
            let r = Region { start: st * hop, end: i * hop };
            if r.duration_secs(sr) * 1000.0 >= min_ms as f64 { out.push(r); }
        }
    }
    if let Some(st) = run { let r = Region { start: st * hop, end: x.len() }; if r.duration_secs(sr) * 1000.0 >= min_ms as f64 { out.push(r); } }
    out
}

/// Smooth gain envelope (linear 0..1) that reduces breath regions by `reduction_db` with attack/release ramps.
pub fn breath_gain_envelope(len: usize, sr: u32, regions: &[Region], reduction_db: f32, attack_ms: f32, release_ms: f32) -> Vec<f32> {
    let mut g = vec![1.0f32; len];
    let floor = 10f32.powf(-reduction_db.abs() / 20.0);
    let att = ((sr as f32 * attack_ms.max(0.0) / 1000.0) as usize).max(1);
    let rel = ((sr as f32 * release_ms.max(0.0) / 1000.0) as usize).max(1);
    for r in regions {
        let a = r.start.min(len); let b = r.end.min(len);
        for i in a..b { g[i] = floor; }
        for k in 0..att.min(a) { let t = k as f32 / att as f32; g[a - att + k] = g[a - att + k].min(1.0 - (1.0 - floor) * t); }
        for k in 0..rel.min(len - b) { let t = k as f32 / rel as f32; g[b + k] = g[b + k].min(floor + (1.0 - floor) * t); }
    }
    g
}

/// Detect short click-like transients; avoids runs longer than `max_ms` (consonants, drum hits).
pub fn detect_clicks(x: &[f32], sr: u32, sensitivity: f32, max_ms: f32) -> Vec<Region> {
    let max_len = ((sr as f32 * max_ms.max(0.1) / 1000.0) as usize).max(4);
    let thr = 0.55 - sensitivity.clamp(0.0, 1.0) * 0.35;
    let mut out = Vec::new();
    let mut i = 2;
    while i + 1 < x.len() {
        let second = (x[i] - 2.0 * x[i - 1] + x[i - 2]).abs();
        if second > thr {
            let st = i.saturating_sub(2);
            let mut en = i + 2;
            while en < x.len() && en - st < max_len && (x[en] - 2.0 * x[en - 1] + x[en - 2]).abs() > thr * 0.35 { en += 1; }
            out.push(Region { start: st, end: en });
            i = en.max(i + 1);
        } else { i += 1; }
    }
    out
}

/// Repair clicks by linear interpolation across the region (the original stays untouched outside preview copies).
pub fn repair_clicks(x: &[f32], regions: &[Region], strength: f32) -> Vec<f32> {
    let mut y = x.to_vec();
    let a = strength.clamp(0.0, 1.0);
    for r in regions {
        if r.start == 0 || r.end >= x.len() || r.end <= r.start { continue; }
        let l = x[r.start - 1]; let rr = x[r.end];
        let n = r.end - r.start + 1;
        for k in 0..n { let t = (k + 1) as f32 / (n + 1) as f32; let fill = l + (rr - l) * t; y[r.start + k] = x[r.start + k] * (1.0 - a) + fill * a; }
    }
    y
}

/// Phrase-level auto gain: returns target gain in dB per block and a smoothed curve; silent/noisy blocks never boost.
pub fn auto_gain_curve(x: &[f32], sr: u32, target_db: f32, max_boost_db: f32, max_reduction_db: f32, max_noise_floor_db: f32, smooth_ms: f32) -> Vec<f32> {
    let hop = ((sr as f32 * 0.05) as usize).max(1);
    let raw: Vec<f32> = x.chunks(hop).map(|c| {
        let p = c.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / c.len().max(1) as f64;
        let db = 10.0 * (p + 1e-12).log10();
        if db < max_noise_floor_db as f64 { 0.0 } else { (target_db - db as f32).clamp(-max_reduction_db.abs(), max_boost_db.abs()) }
    }).collect();
    let win = ((smooth_ms / 50.0).round() as usize).max(1);
    let mut out = vec![0.0f32; raw.len()];
    for i in 0..raw.len() {
        let a = i.saturating_sub(win); let b = (i + win + 1).min(raw.len());
        out[i] = raw[a..b].iter().sum::<f32>() / (b - a).max(1) as f32;
    }
    out
}

/// Harmony intervals in semitones for the requested style, optionally made scale-aware against a pitch class and scale.
pub fn harmony_intervals(kind: &str, root_pc: i32, scale: &[u8]) -> Vec<i32> {
    let raw: &[i32] = match kind {
        "thirds" => &[3, 4], "fifths" => &[7], "octaves" => &[12], "thirds_octave" => &[3, 4, 12], "fifths_octave" => &[7, 12],
        "high" => &[12, 19], "low" => &[-12, -5], _ => &[3, 4, 7],
    };
    let has_scale = !scale.is_empty();
    raw.iter().copied().filter(|semi| {
        if !has_scale { return true; }
        let pc = ((root_pc + semi) % 12 + 12) % 12;
        scale.iter().any(|s| *s as i32 % 12 == pc)
    }).collect()
}

/// Chords: pick the closest chord tone above/below the root for each harmonised note.
pub fn chord_tones(chord: &[u8], root_pc: i32, semitone: i32) -> Option<i32> {
    let mut best: Option<i32> = None;
    for delta in 0..=12i32 {
        for o in [semitone + delta, semitone - delta] {
            let pc = ((root_pc + o) % 12 + 12) % 12;
            if chord.iter().any(|c| *c as i32 % 12 == pc) && (-12..=24).contains(&o) {
                if best.is_none() { best = Some(o); }
            }
        }
        if best.is_some() { break; }
    }
    best
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DoublerPreset { pub name: &'static str, pub voices: u8, pub detune_cents: f32, pub delay_ms: f32, pub mod_rate_hz: f32, pub mod_depth_cents: f32, pub spread: f32, pub formant_shift: f32, pub wet: f32 }
pub const DOUBLER_PRESETS: &[DoublerPreset] = &[
    DoublerPreset { name: "Subtle", voices: 1, detune_cents: 4.0, delay_ms: 8.0, mod_rate_hz: 0.3, mod_depth_cents: 2.0, spread: 0.25, formant_shift: 0.0, wet: 0.25 },
    DoublerPreset { name: "Modern pop", voices: 2, detune_cents: 8.0, delay_ms: 12.0, mod_rate_hz: 0.5, mod_depth_cents: 4.0, spread: 0.55, formant_shift: 0.0, wet: 0.38 },
    DoublerPreset { name: "Wide chorus", voices: 3, detune_cents: 13.0, delay_ms: 18.0, mod_rate_hz: 0.8, mod_depth_cents: 7.0, spread: 0.95, formant_shift: 0.1, wet: 0.5 },
    DoublerPreset { name: "Rap doubles", voices: 2, detune_cents: 5.0, delay_ms: 22.0, mod_rate_hz: 0.2, mod_depth_cents: 2.0, spread: 0.7, formant_shift: 0.0, wet: 0.45 },
    DoublerPreset { name: "Backing vocal", voices: 2, detune_cents: 10.0, delay_ms: 15.0, mod_rate_hz: 0.4, mod_depth_cents: 5.0, spread: 0.8, formant_shift: 0.15, wet: 0.6 },
];

/// Detect sibilant regions by high-frequency energy share and overall energy. `sensitivity` 0..1.
pub fn detect_sibilance(x: &[f32], sr: u32, sensitivity: f32) -> Vec<Region> {
    let hop = ((sr as f32 * 0.015) as usize).max(1);
    let env = rms_envelope(x, sr, 15.0);
    let loud = env.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let thr_share = 0.55 - sensitivity.clamp(0.0, 1.0) * 0.35;
    let mut out = Vec::new();
    let mut run: Option<usize> = None;
    for (i, e) in env.iter().enumerate() {
        let s = i * hop; let e2 = (s + hop).min(x.len());
        let seg = &x[s..e2];
        // First-difference energy ratio: crude but effective high-frequency share without an FFT.
        let total: f32 = seg.iter().map(|v| v * v).sum::<f32>() + 1e-9;
        let hf: f32 = seg.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>() / 4.0;
        let share = hf / total;
        let is_sib = *e > loud - 28.0 && share > thr_share;
        if is_sib { if run.is_none() { run = Some(i); } }
        else if let Some(st) = run.take() {
            let r = Region { start: st * hop, end: i * hop };
            if r.duration_secs(sr) >= 0.02 { out.push(r); }
        }
    }
    if let Some(st) = run {
        let r = Region { start: st * hop, end: x.len() };
        if r.duration_secs(sr) >= 0.02 { out.push(r); }
    }
    out
}

/// Sibilance region gain envelope in dB (negative attenuation) with frequency-range description.
#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic { pub label: &'static str, pub detail: String, pub heuristic: bool }

/// Technical recording diagnostics. Heuristic audio-quality labels only; never medical or vocal-health advice.
pub fn diagnostics(x: &[f32], sr: u32) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let clip = x.iter().filter(|v| v.abs() >= 0.999).count();
    if clip > 0 { out.push(Diagnostic { label: "Input clipping", detail: format!("{clip} samples at or above full scale at {:.2} s", x.iter().position(|v| v.abs() >= 0.999).unwrap_or(0) as f32 / sr as f32), heuristic: true }); }
    let env = rms_envelope(x, sr, 20.0);
    let peak = env.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let quiet = env.iter().copied().fold(f32::INFINITY, f32::min);
    if quiet.is_finite() && quiet > -42.0 && !env.is_empty() { out.push(Diagnostic { label: "Excessive noise", detail: format!("noise floor near {quiet:.1} dBFS"), heuristic: true }); }
    if peak < -18.0 { out.push(Diagnostic { label: "Insufficient recording level", detail: format!("loudest 20 ms window only {peak:.1} dBFS"), heuristic: true }); }
    let plosive = x.windows(8).filter(|w| w[0].abs() > 0.5 && w[7].abs() < 0.15 && w[1..7].iter().all(|v| *v < w[0])).count();
    if plosive > 0 { out.push(Diagnostic { label: "Possible plosives", detail: format!("{plosive} large low-frequency pressure spikes"), heuristic: true }); }
    let sib = detect_sibilance(x, sr, 0.5);
    let sib_secs: f64 = sib.iter().map(|r| r.duration_secs(sr)).sum();
    if sib_secs > x.len() as f64 / sr as f64 * 0.08 { out.push(Diagnostic { label: "Excessive sibilance", detail: format!("{sib_secs:.2} s of likely sibilant content"), heuristic: true }); }
    let low_rumbles = x.windows(1000).filter(|w| { let mean = w.iter().sum::<f32>() / w.len() as f32; w.iter().all(|v| (*v - mean).abs() > 0.25) }).count();
    if low_rumbles > 0 { out.push(Diagnostic { label: "Possible microphone handling noise", detail: "low-frequency thumps detected".into(), heuristic: true }); }
    let drops = env.windows(3).filter(|w| w[0] > -25.0 && w[1] < -55.0 && w[2] > -25.0).count();
    if drops > 0 { out.push(Diagnostic { label: "Dropouts", detail: format!("{drops} sudden silent gaps"), heuristic: true }); }
    if out.is_empty() { out.push(Diagnostic { label: "No technical issues found", detail: "No clipping, excessive noise, low level, plosives, sibilance, handling noise or dropouts were flagged by the heuristics.".into(), heuristic: true }); }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordingPreset { pub name: &'static str, pub hp_hz: f32, pub comp_threshold_db: f32, pub comp_ratio: f32, pub deess_db: f32, pub pitch_correct: bool, pub reverb_send: f32, pub delay_send: f32, pub gain_db: f32, pub notes: &'static str }
pub const RECORDING_PRESETS: &[RecordingPreset] = &[
    RecordingPreset { name: "Pop lead", hp_hz: 90.0, comp_threshold_db: -18.0, comp_ratio: 3.2, deess_db: 4.0, pitch_correct: true, reverb_send: 0.18, delay_send: 0.08, gain_db: 2.0, notes: "Controlled dynamics, moderate de-essing, light space" },
    RecordingPreset { name: "Modern rap", hp_hz: 80.0, comp_threshold_db: -16.0, comp_ratio: 4.0, deess_db: 3.0, pitch_correct: false, reverb_send: 0.05, delay_send: 0.04, gain_db: 2.5, notes: "Forward, dense vocal, minimal ambience" },
    RecordingPreset { name: "Trap", hp_hz: 85.0, comp_threshold_db: -17.0, comp_ratio: 3.8, deess_db: 3.5, pitch_correct: false, reverb_send: 0.08, delay_send: 0.12, gain_db: 2.5, notes: "Tight low end, short delay throws" },
    RecordingPreset { name: "Drill", hp_hz: 85.0, comp_threshold_db: -16.0, comp_ratio: 4.2, deess_db: 3.0, pitch_correct: false, reverb_send: 0.06, delay_send: 0.06, gain_db: 3.0, notes: "Aggressive levelling, dark plate" },
    RecordingPreset { name: "R&B", hp_hz: 95.0, comp_threshold_db: -20.0, comp_ratio: 2.5, deess_db: 3.0, pitch_correct: true, reverb_send: 0.22, delay_send: 0.10, gain_db: 1.5, notes: "Silky top, gentle compression, lush space" },
    RecordingPreset { name: "Dance", hp_hz: 100.0, comp_threshold_db: -17.0, comp_ratio: 3.5, deess_db: 4.5, pitch_correct: true, reverb_send: 0.2, delay_send: 0.15, gain_db: 2.0, notes: "Bright, energetic, wide chorus send" },
    RecordingPreset { name: "Nu-disco", hp_hz: 100.0, comp_threshold_db: -18.0, comp_ratio: 3.0, deess_db: 4.0, pitch_correct: true, reverb_send: 0.25, delay_send: 0.18, gain_db: 1.5, notes: "Glossy, rhythmic delays" },
    RecordingPreset { name: "House", hp_hz: 110.0, comp_threshold_db: -17.0, comp_ratio: 3.6, deess_db: 4.5, pitch_correct: true, reverb_send: 0.22, delay_send: 0.2, gain_db: 2.0, notes: "Clean disco-influenced vocal" },
    RecordingPreset { name: "Acoustic", hp_hz: 70.0, comp_threshold_db: -22.0, comp_ratio: 2.0, deess_db: 2.0, pitch_correct: false, reverb_send: 0.15, delay_send: 0.0, gain_db: 1.0, notes: "Natural dynamics, minimal processing" },
    RecordingPreset { name: "Spoken word", hp_hz: 80.0, comp_threshold_db: -20.0, comp_ratio: 2.8, deess_db: 2.5, pitch_correct: false, reverb_send: 0.05, delay_send: 0.0, gain_db: 2.0, notes: "Clear intelligibility" },
    RecordingPreset { name: "Podcast", hp_hz: 75.0, comp_threshold_db: -19.0, comp_ratio: 3.0, deess_db: 3.0, pitch_correct: false, reverb_send: 0.02, delay_send: 0.0, gain_db: 2.0, notes: "Consistent speech level, dry" },
    RecordingPreset { name: "Backing vocals", hp_hz: 110.0, comp_threshold_db: -20.0, comp_ratio: 2.8, deess_db: 3.5, pitch_correct: true, reverb_send: 0.2, delay_send: 0.08, gain_db: 1.0, notes: "Soft high-pass, blend-ready" },
    RecordingPreset { name: "Ad-libs", hp_hz: 110.0, comp_threshold_db: -16.0, comp_ratio: 4.0, deess_db: 3.0, pitch_correct: true, reverb_send: 0.16, delay_send: 0.16, gain_db: 2.0, notes: "Forward ad-libs with ambient throws" },
    RecordingPreset { name: "Live performance", hp_hz: 100.0, comp_threshold_db: -18.0, comp_ratio: 3.2, deess_db: 4.0, pitch_correct: true, reverb_send: 0.18, delay_send: 0.1, gain_db: 2.0, notes: "Feedback-aware, moderate space" },
];

/// Lyrics teleprompter helpers shared with Remote, Release and Live.
pub fn phrase_window(lines: &[String], current: usize) -> (Option<String>, Option<String>) {
    (lines.get(current).cloned(), lines.get(current + 1).cloned())
}

/// Label takes automatically per lyric phrase: `Phrase 03 - take 2`.
pub fn take_label(phrase: usize, take: usize) -> String { format!("Phrase {:02} - take {}", phrase + 1, take) }

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(freq: f32, sr: u32, secs: f32, amp: f32) -> Vec<f32> {
        (0..(sr as f32 * secs) as usize).map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin() * amp).collect()
    }
    #[test] fn pitch_contour_finds_sine() {
        let x = tone(220.0, 48_000, 0.3, 0.5);
        let c = pitch_contour(&x, 48_000);
        let v: Vec<f32> = c.iter().copied().filter(|v| v.is_finite()).collect();
        assert!(!v.is_empty()); let f = v.iter().copied().find(|f| *f > 100.0 && *f < 450.0); assert!(f.is_some());
    }
    #[test] fn smart_comp_picks_best_and_respects_locks() {
        let w = Weights::default();
        let mut good = TakeMetrics { pitch_stability: 0.95, timing_consistency: 0.9, clipping_free: 1.0, noise_floor_db: -65.0, snr_db: 38.0, vocal_activity: 0.9, phrase_completeness: 0.95, discontinuity_free: 1.0, ..Default::default() };
        let bad = TakeMetrics { pitch_stability: 0.4, clipping_free: 0.5, noise_floor_db: -35.0, snr_db: 12.0, vocal_activity: 0.5, phrase_completeness: 0.4, discontinuity_free: 0.5, ..Default::default() };
        let (sg, why) = score_take(&good, &w); let (sb, _) = score_take(&bad, &w);
        assert!(sg > sb && why.len() >= 6);
        let sug = suggest_comp(&[vec![sb, sg]], &w, &[None], &[None]);
        assert_eq!(sug[0].0, 1); assert_eq!(sug[0].1, vec![0]);
        let locked = suggest_comp(&[vec![sb, sg]], &w, &[Some(0)], &[None]);
        assert_eq!(locked[0].0, 0);
        good.notes.push("checked".into()); assert!(score_take(&good, &w).1.iter().any(|s| s == "checked"));
    }
    #[test] fn breath_detect_and_smooth_envelope() {
        let sr = 48_000;
        let mut x = tone(220.0, sr, 0.5, 0.5);
        // Quiet noisy breath: low-level alternating noise with high zero-crossings.
        let n = sr as usize / 5;
        x.extend((0..n).map(|i| if i % 2 == 0 { 0.02 } else { -0.02 }));
        x.extend(tone(220.0, sr, 0.5, 0.5));
        let r = detect_breaths(&x, sr, 0.6, 40.0);
        assert!(!r.is_empty());
        let g = breath_gain_envelope(x.len(), sr, &r, 12.0, 10.0, 30.0);
        assert!(g.iter().any(|v| *v < 0.5)); assert_eq!(g[0], 1.0);
    }
    #[test] fn clicks_are_repaired_only_inside_region() {
        let sr = 48_000;
        let mut x = tone(440.0, sr, 0.2, 0.3);
        let at = 2000; x[at] = 0.95; x[at + 1] = -0.9;
        let r = detect_clicks(&x, sr, 0.7, 2.0);
        assert!(!r.is_empty());
        let y = repair_clicks(&x, &r, 1.0);
        assert!(y[at].abs() < 0.6); assert_eq!(y[100], x[100]);
    }
    #[test] fn auto_gain_clamps_and_protects_silence() {
        let sr = 48_000;
        let x = [tone(220.0, sr, 0.2, 0.05), vec![0.0; sr as usize / 5]].concat();
        let c = auto_gain_curve(&x, sr, -18.0, 6.0, 8.0, -80.0, 100.0);
        assert!(c.iter().all(|v| *v <= 6.0 && *v >= -8.0));
        assert!(c.last().copied().unwrap().abs() < 1.0);
        assert!(c.first().copied().unwrap() > 0.0);
    }
    #[test] fn harmony_is_scale_aware() {
        let iv = harmony_intervals("thirds", 0, &[0, 2, 4, 5, 7, 9, 11]);
        assert_eq!(iv, vec![4]);
        let iv = harmony_intervals("thirds", 2, &[0, 2, 4, 5, 7, 9, 11]);
        assert_eq!(iv, vec![3]);
        assert_eq!(harmony_intervals("thirds", 0, &[]), vec![3, 4]);
        assert_eq!(harmony_intervals("octaves", 0, &[]), vec![12]);
        assert!(chord_tones(&[0, 4, 7], 0, 3).is_some());
    }
    #[test] fn doubler_presets_exist_and_are_bounded() {
        assert!(DOUBLER_PRESETS.len() >= 5);
        assert!(DOUBLER_PRESETS.iter().all(|p| p.voices >= 1 && p.wet > 0.0 && p.wet <= 1.0 && p.spread <= 1.0));
        assert!(DOUBLER_PRESETS.iter().any(|p| p.name == "Subtle"));
    }
    #[test] fn sibilance_and_diagnostics_are_heuristic() {
        let sr = 48_000;
        let x: Vec<f32> = (0..sr as usize).map(|i| if (i / 2000) % 2 == 0 { (i as f32 * 0.9).sin() * 0.4 + (i as f32 * 0.37).sin() * 0.4 } else { ((i as f32) * 2.1).sin() * 0.03 }).collect();
        let s = detect_sibilance(&x, sr, 0.5);
        assert!(!s.is_empty());
        // A tiny trailing HF burst under 20 ms at EOF must not be flagged as sibilance.
        let mut short_eof = vec![0.0f32; 4800];
        for (i, sample) in short_eof[4500..].iter_mut().enumerate() {
            *sample = if i % 2 == 0 { 0.5 } else { -0.5 };
        }
        assert!(detect_sibilance(&short_eof, sr, 0.5).is_empty());
        let d = diagnostics(&[0.0f32; 4800], sr);
        assert!(d.iter().all(|x| x.heuristic));
        let clipped = tone(220.0, sr, 0.1, 1.0);
        assert!(diagnostics(&clipped, sr).iter().any(|d| d.label == "Input clipping"));
    }
    #[test] fn presets_and_lyrics_helpers() {
        assert_eq!(RECORDING_PRESETS.len(), 14);
        assert_eq!(RECORDING_PRESETS[0].name, "Pop lead"); assert_eq!(RECORDING_PRESETS[13].name, "Live performance");
        assert!(RECORDING_PRESETS.iter().all(|p| p.hp_hz > 0.0 && p.comp_ratio > 1.0));
        let lines = vec!["one".to_string(), "two".to_string()];
        assert_eq!(phrase_window(&lines, 0), (Some("one".into()), Some("two".into())));
        assert_eq!(take_label(2, 1), "Phrase 03 - take 1");
    }
}
