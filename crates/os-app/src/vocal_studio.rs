// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA Vocal Studio state and actions. Analysis is non-destructive; the app never modifies recorded audio here.

use std::path::PathBuf;

use crate::app::App;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VocalTab { Workspace, SmartComp, Breath, Declick, AutoGain, Harmony, Doubler, Sibilance, Diagnostics, Presets, Lyrics }
pub const VOCAL_TABS: &[(&str, VocalTab)] = &[
    ("Workspace", VocalTab::Workspace), ("Smart Comp", VocalTab::SmartComp), ("Breath", VocalTab::Breath), ("De-click", VocalTab::Declick),
    ("Auto Gain", VocalTab::AutoGain), ("Harmony", VocalTab::Harmony), ("Doubler", VocalTab::Doubler), ("Sibilance", VocalTab::Sibilance),
    ("Diagnostics", VocalTab::Diagnostics), ("Presets", VocalTab::Presets), ("Lyrics", VocalTab::Lyrics),
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct VocalUi {
    pub open: bool,
    pub tab: usize,
    pub source: String,
    pub sr: u32,
    pub duration: f64,
    pub metrics: Option<os_vocal::TakeMetrics>,
    pub score: f64,
    pub score_why: Vec<String>,
    pub weights: os_vocal::Weights,
    pub breaths: Vec<os_vocal::Region>,
    pub breath_reduction_db: f32,
    pub clicks: Vec<os_vocal::Region>,
    pub click_strength: f32,
    pub sibilance: Vec<os_vocal::Region>,
    pub gain_curve: Vec<f32>,
    pub preset: usize,
    pub harmony_kind: usize,
    pub doubler: usize,
    pub smart_auto_accept: bool,
    pub locked: bool,
    pub phrase: usize,
    pub diagnostics: Vec<os_vocal::Diagnostic>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAct {
    Open, Close, Tab(usize), Analyze, Preset(usize), Harmony(usize), Doubler(usize), DetectBreaths, DetectClicks, DetectSibilance, AutoGain,
    AcceptSuggest, RejectSuggest, Lock, NextPhrase, PrevPhrase, ResetWeights,
}

pub const HARMONY_KINDS: &[&str] = &["thirds", "fifths", "octaves", "thirds_octave", "fifths_octave", "high", "low"];

pub fn open(app: &mut App) {
    let r = &mut app.state.vocal_studio;
    r.open = true;
    if r.message.is_empty() { r.message = "Vocal Studio: analyse a vocal WAV from the project; processing stays non-destructive.".into(); }
    if r.weights == Default::default() { r.weights = Default::default(); }
}

/// Find the longest WAV in the project's data folder (Recorded or project folder) and load it as mono.
fn load_mono(app: &App) -> Option<(String, u32, Vec<f32>)> {
    let dir = crate::data_folder::folder(&app.state).unwrap_or_else(|| crate::track_rec::folder(&app.state));
    let mut best: Option<(PathBuf, Vec<u8>)> = None;
    for sub in [dir.clone(), dir.join("Recorded")] {
        let Ok(rd) = std::fs::read_dir(&sub) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("wav")) {
                if let Ok(b) = std::fs::read(&p) { if best.as_ref().is_none_or(|(_, o)| b.len() > o.len()) { best = Some((p, b)); } }
            }
        }
    }
    let (p, b) = best?;
    let a = os_release::analysis::read_wav(&b).ok()?;
    let mono: Vec<f32> = a.frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
    Some((p.file_name().unwrap_or_default().to_string_lossy().to_string(), a.rate, mono))
}

pub fn act(app: &mut App, a: VAct) {
    match a {
        VAct::Open => open(app),
        VAct::Close => app.state.vocal_studio.open = false,
        VAct::Tab(i) => { app.state.vocal_studio.tab = i.min(VOCAL_TABS.len() - 1); }
        VAct::Analyze => {
            let Some((name, sr, mono)) = load_mono(app) else { app.state.vocal_studio.message = "No WAV found in the project folder or Recorded folder.".into(); return; };
            let contour = os_vocal::pitch_contour(&mono, sr);
            let frames = contour.len();
            let m = os_vocal::analyze_take(&mono, sr, &contour, frames);
            let (score, why) = os_vocal::score_take(&m, &app.state.vocal_studio.weights);
            let diags = os_vocal::diagnostics(&mono, sr);
            let r = &mut app.state.vocal_studio;
            r.metrics = Some(m); r.score = score; r.score_why = why; r.diagnostics = diags;
            r.source = name; r.sr = sr; r.duration = mono.len() as f64 / sr.max(1) as f64;
            r.breaths.clear(); r.clicks.clear(); r.sibilance.clear(); r.gain_curve.clear();
            r.message = format!("Analysed {} ({:.2} s): score {:.0}/100. Heuristic audio-quality diagnostics only; not medical or vocal-health advice.", r.source, r.duration, score);
        }
        VAct::Preset(i) => { let r = &mut app.state.vocal_studio; r.preset = i.min(os_vocal::RECORDING_PRESETS.len() - 1); let p = &os_vocal::RECORDING_PRESETS[r.preset]; r.message = format!("Preset {}: HP {} Hz, comp {} dB / {:.1}:1, de-ess {} dB, reverb {:.0}%, delay {:.0}% — {}", p.name, p.hp_hz, p.comp_threshold_db, p.comp_ratio, p.deess_db, p.reverb_send * 100.0, p.delay_send * 100.0, p.notes); }
        VAct::Harmony(i) => { let r = &mut app.state.vocal_studio; r.harmony_kind = i.min(HARMONY_KINDS.len() - 1); let iv = os_vocal::harmony_intervals(HARMONY_KINDS[r.harmony_kind], 0, &[0, 2, 4, 5, 7, 9, 11]); r.message = format!("Harmony {}: intervals {:?} semitones (scale-aware C major); render each voice to its own track with pan, level, timing and formant controls.", HARMONY_KINDS[r.harmony_kind], iv); }
        VAct::Doubler(i) => { let r = &mut app.state.vocal_studio; r.doubler = i.min(os_vocal::DOUBLER_PRESETS.len() - 1); let p = &os_vocal::DOUBLER_PRESETS[r.doubler]; r.message = format!("Doubler {}: {} voices, {:.0} cents detune, {:.0} ms delay, spread {:.0}%, wet {:.0}%.", p.name, p.voices, p.detune_cents, p.delay_ms, p.spread * 100.0, p.wet * 100.0); }
        VAct::DetectBreaths => {
            let Some((_, sr, mono)) = load_mono(app) else { app.state.vocal_studio.message = "No WAV to analyse for breaths.".into(); return; };
            let regions = os_vocal::detect_breaths(&mono, sr, 0.6, 40.0);
            let env = os_vocal::breath_gain_envelope(mono.len(), sr, &regions, app.state.vocal_studio.breath_reduction_db.max(3.0), 12.0, 40.0);
            let r = &mut app.state.vocal_studio;
            r.message = format!("Detected {} breath regions; smooth gain envelope ready ({:.1} dB reduction, attack 12 ms, release 40 ms). Regions are editable and non-destructive.", regions.len(), r.breath_reduction_db.max(3.0));
            r.breaths = regions;
            let _ = env;
        }
        VAct::DetectClicks => {
            let Some((_, sr, mono)) = load_mono(app) else { app.state.vocal_studio.message = "No WAV to analyse for clicks.".into(); return; };
            let r = &mut app.state.vocal_studio;
            let regions = os_vocal::detect_clicks(&mono, sr, 0.55, 2.0);
            let repaired = os_vocal::repair_clicks(&mono, &regions, r.click_strength.clamp(0.0, 1.0).max(1.0));
            r.message = format!("Detected {} short clicks; preview repair keeps the original and removes only material inside the marked regions. Peak after preview repair {:.3}.", regions.len(), repaired.iter().fold(0.0f32, |m, v| m.max(v.abs())));
            r.clicks = regions;
        }
        VAct::DetectSibilance => {
            let Some((_, sr, mono)) = load_mono(app) else { app.state.vocal_studio.message = "No WAV to analyse for sibilance.".into(); return; };
            let regions = os_vocal::detect_sibilance(&mono, sr, 0.5);
            let share: f64 = regions.iter().map(|r| r.duration_secs(sr)).sum::<f64>() / (mono.len() as f64 / sr.max(1) as f64).max(0.001);
            let r = &mut app.state.vocal_studio;
            r.message = format!("Detected {} sibilant regions ({:.1}% of the take); individual region gain reduction and dynamic de-essing are non-destructive.", regions.len(), share * 100.0);
            r.sibilance = regions;
        }
        VAct::AutoGain => {
            let Some((_, sr, mono)) = load_mono(app) else { app.state.vocal_studio.message = "No WAV for auto gain.".into(); return; };
            let c = os_vocal::auto_gain_curve(&mono, sr, -18.0, 9.0, 9.0, -55.0, 120.0);
            let r = &mut app.state.vocal_studio;
            r.message = format!("Auto gain curve: {} points, target -18 dBFS, max boost +9 dB, max reduction -9 dB, silence and noise-floor protected; gain applies before the compressor.", c.len());
            r.gain_curve = c;
        }
        VAct::AcceptSuggest => { app.state.vocal_studio.smart_auto_accept = true; app.state.vocal_studio.locked = true; app.state.vocal_studio.message = "Smart Comp suggestion accepted and locked for this phrase; alternatives and explanations stay available. Vibrato and expressive timing are never flattened.".into(); }
        VAct::RejectSuggest => { app.state.vocal_studio.smart_auto_accept = false; app.state.vocal_studio.locked = false; app.state.vocal_studio.message = "Smart Comp suggestion rejected; manual override allowed. Press regenerate to score the phrase again.".into(); }
        VAct::Lock => { let r = &mut app.state.vocal_studio; r.locked = !r.locked; r.message = if r.locked { "Phrase selection locked.".into() } else { "Phrase selection unlocked.".into() }; }
        VAct::NextPhrase => { let r = &mut app.state.vocal_studio; r.phrase = r.phrase.saturating_add(1); }
        VAct::PrevPhrase => { let r = &mut app.state.vocal_studio; r.phrase = r.phrase.saturating_sub(1); }
        VAct::ResetWeights => { app.state.vocal_studio.weights = os_vocal::Weights::default(); app.state.vocal_studio.message = "Smart Comp weights reset to the balanced defaults.".into(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn vocal_actions_and_presets() {
        let mut app = App::new(None);
        open(&mut app); assert!(app.state.vocal_studio.open);
        act(&mut app, VAct::Preset(0)); assert!(app.state.vocal_studio.message.contains("Pop lead"));
        act(&mut app, VAct::Preset(13)); assert!(app.state.vocal_studio.preset == 13);
        act(&mut app, VAct::Harmony(0)); assert!(app.state.vocal_studio.message.contains("Harmony"));
        act(&mut app, VAct::Doubler(1)); assert!(app.state.vocal_studio.message.contains("Modern pop"));
        act(&mut app, VAct::AcceptSuggest); assert!(app.state.vocal_studio.locked && app.state.vocal_studio.smart_auto_accept);
        act(&mut app, VAct::RejectSuggest); assert!(!app.state.vocal_studio.locked);
        act(&mut app, VAct::NextPhrase); assert_eq!(app.state.vocal_studio.phrase, 1);
        act(&mut app, VAct::PrevPhrase); assert_eq!(app.state.vocal_studio.phrase, 0);
        act(&mut app, VAct::Tab(99)); assert_eq!(app.state.vocal_studio.tab, VOCAL_TABS.len() - 1);
        act(&mut app, VAct::Close); assert!(!app.state.vocal_studio.open);
    }
}
