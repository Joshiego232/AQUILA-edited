// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Non-destructive streaming preview: loudness-normalized monitoring profiles, gain/ceiling estimates, mono fold-down
//! and small-speaker band-limit simulation. Platform profiles are ESTIMATES from published target ranges and are
//! labelled as such; they are not exact platform behavior and never modify the master.

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub id: &'static str,
    pub name: &'static str,
    pub target_lufs: f64,
    pub ceiling_dbtp: f64,
    pub note: &'static str,
}

/// Common streaming loudness targets (estimates; verify against current official documentation before relying on a
/// platform's exact current values). Names describe the target, not a guarantee of platform behavior.
pub const PROFILES: &[Profile] = &[
    Profile { id: "streaming", name: "Streaming standard (-14 LUFS)", target_lufs: -14.0, ceiling_dbtp: -1.0, note: "Typical -14 LUFS / -1 dBTP streaming playback target (estimate)" },
    Profile { id: "apple", name: "Apple Music estimate (-16 LUFS)", target_lufs: -16.0, ceiling_dbtp: -1.0, note: "Apple Sound Check reports around -16 LUFS (estimate; verify current documentation)" },
    Profile { id: "spotify", name: "Spotify estimate (-14 LUFS)", target_lufs: -14.0, ceiling_dbtp: -1.0, note: "Spotify normalizes around -14 LUFS with true-peak limiting (estimate; verify current documentation)" },
    Profile { id: "youtube", name: "YouTube estimate (-14 LUFS)", target_lufs: -14.0, ceiling_dbtp: -1.0, note: "YouTube normalizes around -14 LUFS (estimate; verify current documentation)" },
    Profile { id: "club", name: "Loud club / DJ (-9 LUFS)", target_lufs: -9.0, ceiling_dbtp: -0.3, note: "Louder master target for club playback (estimate)" },
    Profile { id: "broadcast", name: "Broadcast EBU R128 (-23 LUFS)", target_lufs: -23.0, ceiling_dbtp: -1.0, note: "EBU R128 programme loudness target (estimate)" },
    Profile { id: "custom", name: "Custom", target_lufs: -14.0, ceiling_dbtp: -1.0, note: "Adjustable target and ceiling (estimate)" },
];

#[derive(Debug, Clone, PartialEq)]
pub struct PreviewSettings {
    pub target_lufs: f64,
    pub ceiling_dbtp: f64,
    pub normalized: bool,
    pub mono: bool,
    pub small_speaker: bool,
    pub codec_preview: Option<String>,
    pub ab_matched: bool,
}

impl Default for PreviewSettings {
    fn default() -> Self {
        PreviewSettings { target_lufs: -14.0, ceiling_dbtp: -1.0, normalized: false, mono: false, small_speaker: false, codec_preview: None, ab_matched: false }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PreviewEstimate {
    pub integrated_lufs: f64,
    pub true_peak_db: f64,
    pub gain_db: f64,
    pub peak_after_db: f64,
    pub ceiling_limited: bool,
    pub effective_gain_db: f64,
    pub note: String,
}

/// Estimate the non-destructive monitoring gain for `analysis` under `settings`. Positive gain raises quiet mixes,
/// negative gain lowers loud ones. If the gain would push the true peak over the ceiling, the gain is reduced so the
/// preview never clips; the result is an estimate, not a new master.
pub fn estimate(analysis_lufs: f64, true_peak_db: f64, target_lufs: f64, ceiling_dbtp: f64) -> PreviewEstimate {
    if !analysis_lufs.is_finite() {
        return PreviewEstimate { integrated_lufs: analysis_lufs, true_peak_db, note: "No measurable loudness: preview gain is 0 dB".into(), ..Default::default() };
    }
    let want = target_lufs - analysis_lufs;
    let headroom = ceiling_dbtp - true_peak_db;
    let effective = if headroom.is_finite() { want.min(headroom) } else { want };
    let limited = effective < want - 0.01;
    PreviewEstimate {
        integrated_lufs: analysis_lufs,
        true_peak_db,
        gain_db: want,
        peak_after_db: true_peak_db + effective,
        ceiling_limited: limited,
        effective_gain_db: effective,
        note: if limited {
            format!("Gain limited to {effective:+.2} dB to stay under the {ceiling_dbtp:.1} dBTP ceiling (estimated loudness {:.1} LUFS after gain)", analysis_lufs + effective)
        } else {
            format!("Estimated monitoring gain {effective:+.2} dB, loudness after gain {:.1} LUFS", analysis_lufs + effective)
        },
    }
}

/// Apply preview processing to stereo frames without touching the source: optional gain, ceiling clamp, mono fold-down
/// and a simple band-limited small-speaker simulation (high-pass ~180 Hz, low-pass ~7 kHz, one-pole each).
pub fn process(frames: &[[f32; 2]], gain_db: f64, mono: bool, small_speaker: bool, ceiling_db: f64) -> Vec<[f32; 2]> {
    let gain = 10.0f64.powf(gain_db / 20.0) as f32;
    let ceiling = 10.0f64.powf(ceiling_db / 20.0) as f32;
    let mut out = Vec::with_capacity(frames.len());
    let (mut hp_l, mut hp_r, mut x1_l, mut x1_r, mut lp_l, mut lp_r) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for f in frames {
        let mut l = f[0] * gain;
        let mut r = f[1] * gain;
        if mono {
            let m = 0.5 * (l + r);
            l = m;
            r = m;
        }
        if small_speaker {
            // One-pole high-pass at ~180 Hz and low-pass at ~7 kHz at 48 kHz; coefficients approximate at other rates.
            let a = 0.976f32;
            let yl = a * (hp_l + l - x1_l);
            let yr = a * (hp_r + r - x1_r);
            hp_l = yl;
            hp_r = yr;
            x1_l = l;
            x1_r = r;
            l = yl;
            r = yr;
            lp_l += 0.25 * (l - lp_l);
            lp_r += 0.25 * (r - lp_r);
            l = lp_l;
            r = lp_r;
        }
        out.push([l.clamp(-ceiling, ceiling), r.clamp(-ceiling, ceiling)]);
    }
    out
}

/// Codec preview availability: actual encoders are used only when present on the system; otherwise the preview says
/// which codec was requested and that no encoder is available. No fake encoding is performed.
pub fn codec_note(codec: &str, encoder_found: bool) -> String {
    match (codec, encoder_found) {
        ("none", _) | ("", _) => "No codec preview".into(),
        (c, true) => format!("Codec preview: {c} encoder available; rendering a temporary low-bitrate copy (estimate)"),
        (c, false) => format!("Codec preview {c} requested, but no {c} encoder is installed; preview stays uncompressed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_and_ceiling_estimates_are_conservative() {
        let e = estimate(-20.0, -10.0, -14.0, -1.0);
        assert_eq!(e.gain_db, 6.0);
        assert!(!e.ceiling_limited);
        assert!((e.effective_gain_db - 6.0).abs() < 1e-9, "headroom 9 dB is enough for +6 dB");
        let hot = estimate(-9.0, -0.2, -14.0, -1.0);
        assert!(hot.gain_db < 0.0);
        assert!(hot.effective_gain_db <= hot.gain_db + 1e-9);
        let limited = estimate(-14.0, -0.5, -9.0, -1.0);
        assert!(limited.ceiling_limited);
        assert!((limited.effective_gain_db - (-0.5)).abs() < 1e-9);
        let quiet = estimate(-24.0, -12.0, -14.0, -1.0);
        assert_eq!(quiet.gain_db, 10.0);
        assert!(!quiet.ceiling_limited);
        let silent = estimate(f64::NEG_INFINITY, f64::NEG_INFINITY, -14.0, -1.0);
        assert_eq!(silent.effective_gain_db, 0.0);
        assert!(PROFILES.iter().any(|p| p.id == "broadcast" && p.target_lufs == -23.0));
        assert!(PROFILES.iter().all(|p| p.note.contains("estimate") || p.id == "broadcast"));
    }

    #[test]
    fn preview_processing_is_non_destructive_and_bounded() {
        let src = vec![[0.8f32, -0.8], [0.2, 0.1], [-0.5, 0.5]];
        let out = process(&src, 6.0, false, false, -1.0);
        assert_eq!(src[0], [0.8, -0.8], "source is untouched");
        let ceiling = 10f32.powf(-1.0 / 20.0);
        assert!(out.iter().all(|f| f[0].abs() <= ceiling + 1e-6 && f[1].abs() <= ceiling + 1e-6));
        let mono = process(&src, 0.0, true, false, 0.0);
        assert_eq!(mono[0][0], mono[0][1]);
        let small = process(&src, 0.0, false, true, 0.0);
        assert_eq!(small.len(), src.len());
        let dc = vec![[0.5f32, 0.5]; 500];
        let dc_out = process(&dc, 0.0, false, true, 0.0);
        assert!(dc_out.last().unwrap()[0].abs() < 0.05, "small-speaker HP attenuates DC: {}", dc_out.last().unwrap()[0]);
        let tone: Vec<[f32; 2]> = (0..500).map(|i| { let v = 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin(); [v, v] }).collect();
        let tone_out = process(&tone, 0.0, false, true, 0.0);
        let peak = tone_out[200..].iter().map(|f| f[0].abs()).fold(0.0f32, f32::max);
        assert!(peak > 0.25, "small-speaker passes 1 kHz tone: {peak}");
        assert!(codec_note("mp3", false).contains("no mp3 encoder"));
        assert!(codec_note("mp3", true).contains("encoder available"));
    }
}
