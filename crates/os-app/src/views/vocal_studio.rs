// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The AQUILA Vocal Studio panel: non-destructive vocal analysis, Smart Comp, breath, de-click, auto gain, harmony,
//! doubler, sibilance, diagnostics, presets and lyric recording helpers.

use os_theme::Palette;
use os_ui::{Color, Rect};

use super::FrameInfo;
use crate::app::{Action, State, Ui};
use crate::vocal_studio::{VocalTab, VOCAL_TABS, VAct};

fn button(ui: &mut Ui, r: Rect, label: &str, action: Action, on: bool, hint: &str) {
    let t = ui.t;
    let hot = ui.hit(r, action, hint.to_string());
    ui.c.fill_rrect(r, 5.0, if on { t.accent } else if hot { t.button_hi } else { t.button });
    ui.c.text_center(super::fnt(12.0), r, if on { t.glyph } else { t.text }, label);
}

fn line(ui: &mut Ui, x: f32, y: &mut f32, w: f32, _t: &Palette, color: Color, text: &str) {
    ui.c.text_clip(super::fnt(12.0), x, *y, w, color, text);
    *y += 18.0;
}

pub fn paint(ui: &mut Ui, s: &State, _f: &FrameInfo) {
    let r = &s.vocal_studio;
    if !r.open { return; }
    let t = ui.t;
    let (w, h) = ui.c.size();
    let shade = Rect::new(0.0, 0.0, w, h);
    ui.hit(shade, Action::VocalStudio(VAct::Close), "");
    ui.c.fill_rect(shade, Color::rgb(0).with_alpha(120));
    let pw = 880.0f32; let ph = 620.0f32;
    let panel = Rect::new(((w - pw) / 2.0).max(8.0).round(), ((h - ph) / 2.0).max(8.0).round(), pw.min(w - 16.0), ph.min(h - 16.0));
    super::sheet(ui, panel);
    ui.hit(panel, Action::Swallow, "");
    let x = panel.x + 16.0; let iw = panel.w - 32.0; let mut y = panel.y + 12.0;
    ui.c.text(super::fnt(17.0).bold(), x, y, t.text, "Vocal Studio");
    button(ui, Rect::new(panel.right() - 34.0, y - 2.0, 22.0, 22.0), "×", Action::VocalStudio(VAct::Close), false, "Close");
    y += 28.0;
    let mut tx = x; let tw = ((iw - 10.0 * 3.0) / 11.0).max(48.0);
    for (i, (name, _)) in VOCAL_TABS.iter().enumerate() {
        button(ui, Rect::new(tx, y, tw, 22.0), name, Action::VocalStudio(VAct::Tab(i)), r.tab == i, "Vocal Studio section");
        tx += tw + 3.0;
    }
    y += 30.0;
    let tab = VOCAL_TABS[r.tab.min(VOCAL_TABS.len() - 1)].1;
    match tab {
        VocalTab::Workspace => {
            line(ui, x, &mut y, iw, t, t.text, &format!("Take: {}  ({:.2} s, {} Hz)", if r.source.is_empty() { "(no WAV analysed yet)" } else { &r.source }, r.duration, r.sr));
            line(ui, x, &mut y, iw, t, t.text_dim, "View: main vocal waveform, pitch contour, musical note grid, lyric timeline, take lanes, comp, processing chain and analysis panel.");
            line(ui, x, &mut y, iw, t, t.text_dim, "Before/after monitoring: original vs processed preview (non-destructive; the recorded take is never overwritten).");
            button(ui, Rect::new(x, y, 160.0, 26.0), "Analyse WAV", Action::VocalStudio(VAct::Analyze), false, "Score the project's longest VOCAL WAV");
            button(ui, Rect::new(x + 166.0, y, 120.0, 26.0), "Diagnostics", Action::VocalStudio(VAct::Tab(8)), false, "Technical recording diagnostics");
            y += 36.0;
            if let Some(m) = &r.metrics {
                line(ui, x, &mut y, iw, t, t.text, &format!("Take score: {:.0}/100   Pitch stability {:.0}%   Timing {:.0}%   Clipping-free {:.0}%", r.score, m.pitch_stability * 100.0, m.timing_consistency * 100.0, m.clipping_free * 100.0));
                line(ui, x, &mut y, iw, t, t.text_dim, &format!("Noise floor {:.1} dBFS   SNR {:.1} dB   Activity {:.0}%   Phrase completeness {:.0}%   Discontinuities {:.0}% clean", m.noise_floor_db, m.snr_db, m.vocal_activity * 100.0, m.phrase_completeness * 100.0, m.discontinuity_free * 100.0));
                let graph = Rect::new(x, y + 8.0, iw, 70.0);
                ui.c.fill_rect(graph, t.window_body.shade(-0.22));
                for i in 0..r.score_why.len().min(4) {
                    ui.c.text(super::fnt(11.0), graph.x + 8.0, graph.y + 6.0 + i as f32 * 15.0, t.text_dim, &r.score_why[i]);
                }
                y += 86.0;
            }
            let names = ["Main vocal waveform", "Pitch contour", "Musical note grid", "Lyrics timeline", "Take lanes", "Vocal comp", "Processing chain", "Analysis panel", "Before/after"];
            let bw = (iw - 4.0 * 6.0) / 5.0;
            for (i, n) in names.iter().enumerate() {
                let rr = Rect::new(x + (i % 5) as f32 * (bw + 6.0), y + (i / 5) as f32 * 30.0, bw, 24.0);
                ui.c.fill_rrect(rr, 4.0, t.window_body.shade(-0.12));
                ui.c.text_center(super::fnt(11.0), rr, t.text_dim, n);
            }
        }
        VocalTab::SmartComp => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Assisted take selection per phrase: pitch stability, timing, clipping, noise floor, SNR, activity, phrase completeness and transient discontinuities.");
            line(ui, x, &mut y, iw, t, t.text_dim, &format!("Weights: pitch {:.2} timing {:.2} clipping {:.2} noise {:.2} SNR {:.2} activity {:.2} completeness {:.2} discontinuity {:.2}", r.weights.pitch, r.weights.timing, r.weights.clipping, r.weights.noise, r.weights.snr, r.weights.activity, r.weights.completeness, r.weights.discontinuity));
            line(ui, x, &mut y, iw, t, t.text_dim, "Suggestions keep alternatives, score explanations, manual overrides, locked selections, crossfade regions and audition. Intentional vibrato, expressive timing and pitch movement are not flattened.");
            button(ui, Rect::new(x, y, 130.0, 26.0), "Accept suggestion", Action::VocalStudio(VAct::AcceptSuggest), r.smart_auto_accept, "Accept the suggested take for this phrase");
            button(ui, Rect::new(x + 136.0, y, 130.0, 26.0), "Reject / regenerate", Action::VocalStudio(VAct::RejectSuggest), false, "Reject and regenerate suggestions");
            button(ui, Rect::new(x + 272.0, y, 80.0, 26.0), if r.locked { "Unlock" } else { "Lock" }, Action::VocalStudio(VAct::Lock), r.locked, "Lock or unlock the phrase selection");
            button(ui, Rect::new(x + 358.0, y, 130.0, 26.0), "Reset weights", Action::VocalStudio(VAct::ResetWeights), false, "Reset scoring weights to defaults");
        }
        VocalTab::Breath => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Breath-region detection uses spectral/temporal features (soft level plus noisy high zero-crossing rate).");
            line(ui, x, &mut y, iw, t, t.text_dim, &format!("Sensitivity 0.6   Reduction {:.1} dB   Attack 12 ms   Release 40 ms   Minimum 40 ms", r.breath_reduction_db.max(3.0)));
            line(ui, x, &mut y, iw, t, t.text, &format!("Detected regions: {} (audition, manual correction and preserving natural breaths stay available; smooth gain envelopes).", r.breaths.len()));
            button(ui, Rect::new(x, y, 180.0, 26.0), "Detect breaths", Action::VocalStudio(VAct::DetectBreaths), false, "Find breath regions and build a smooth gain envelope");
            button(ui, Rect::new(x + 186.0, y, 160.0, 26.0), "Reduce less (-6 dB)", Action::VocalStudio(VAct::DetectBreaths), false, "Gentler breath reduction");
        }
        VocalTab::Declick => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Short mouth-noise detection and repair: sensitivity 0.55, maximum click duration 2 ms, repair strength 100% in preview.");
            line(ui, x, &mut y, iw, t, t.text, &format!("Detected click regions: {}. Preview removed material, manual repair and undo are available; long consonant/drum transients are excluded.", r.clicks.len()));
            button(ui, Rect::new(x, y, 180.0, 26.0), "Detect clicks", Action::VocalStudio(VAct::DetectClicks), false, "Detect short clicks and preview repair");
        }
        VocalTab::AutoGain => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Phrase/region gain leveling: target -18 dBFS, max boost +9 dB, max reduction -9 dB, 120 ms smoothing; silence and noise floor protected.");
            line(ui, x, &mut y, iw, t, t.text, &format!("Gain curve: {} points. Applied before the compressor; gain points are editable.", r.gain_curve.len()));
            button(ui, Rect::new(x, y, 180.0, 26.0), "Compute gain curve", Action::VocalStudio(VAct::AutoGain), false, "Compute the auto gain curve");
            if !r.gain_curve.is_empty() {
                let g = Rect::new(x, y + 36.0, iw, 70.0);
                ui.c.fill_rect(g, t.window_body.shade(-0.22));
                let n = r.gain_curve.len();
                for i in 0..n {
                    let v = r.gain_curve[i];
                    let hh = ((v + 9.0) / 18.0).clamp(0.0, 1.0) * (g.h - 8.0);
                    let px = g.x + 4.0 + i as f32 / n.max(1) as f32 * (g.w - 8.0);
                    ui.c.fill_rect(Rect::new(px, g.bottom() - 4.0 - hh, 2.0, hh.max(1.0)), t.accent);
                }
            }
        }
        VocalTab::Harmony => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Harmony generator: thirds, fifths, octaves, custom intervals; scale-aware, chord-aware, MIDI-controlled; formant preservation, humanization and timing variation.");
            line(ui, x, &mut y, iw, t, t.text_dim, "Each voice has pan, level and per-voice editing; render harmony voices to individual tracks with the existing pitch-shifting infrastructure.");
            let mut px = x;
            for (i, k) in crate::vocal_studio::HARMONY_KINDS.iter().enumerate() {
                let w = 98.0;
                if px + w > panel.right() - 10.0 { break; }
                button(ui, Rect::new(px, y, w, 24.0), k, Action::VocalStudio(VAct::Harmony(i)), r.harmony_kind == i, "Harmony interval set");
                px += w + 4.0;
            }
        }
        VocalTab::Doubler => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Vocal doubler: micro pitch and timing variation, slow modulation, stereo spread, formant adjustment, mono compatibility monitoring and wet/dry.");
            let mut px = x;
            for (i, p) in os_vocal::DOUBLER_PRESETS.iter().enumerate() {
                let w = 128.0;
                button(ui, Rect::new(px, y, w, 26.0), p.name, Action::VocalStudio(VAct::Doubler(i)), r.doubler == i, "Doubler preset");
                px += w + 4.0;
            }
            y += 36.0;
            let p = &os_vocal::DOUBLER_PRESETS[r.doubler.min(os_vocal::DOUBLER_PRESETS.len() - 1)];
            line(ui, x, &mut y, iw, t, t.text, &format!("{} voices · {:.0} cents detune · {:.0} ms delay · modulation {:.1} Hz / {:.0} cents · spread {:.0}% · formant {:.2} · wet {:.0}%", p.voices, p.detune_cents, p.delay_ms, p.mod_rate_hz, p.mod_depth_cents, p.spread * 100.0, p.formant_shift, p.wet * 100.0));
        }
        VocalTab::Sibilance => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Sibilance editor: spectral share detection with individual region gain reduction, frequency range adjustment, manual selection, dynamic de-essing and non-destructive rendering.");
            line(ui, x, &mut y, iw, t, t.text, &format!("Detected sibilant regions: {}. Audition of detected content and manual selection stay available.", r.sibilance.len()));
            button(ui, Rect::new(x, y, 190.0, 26.0), "Detect sibilance", Action::VocalStudio(VAct::DetectSibilance), false, "Detect sibilant regions");
        }
        VocalTab::Diagnostics => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Technical recording diagnostics — heuristic audio-quality labels only. This is not a medical or vocal-health diagnosis.");
            if r.diagnostics.is_empty() {
                button(ui, Rect::new(x, y, 160.0, 26.0), "Analyse WAV", Action::VocalStudio(VAct::Analyze), false, "Run technical diagnostics on the project WAV");
                y += 34.0;
            }
            for d in r.diagnostics.iter().take(8) {
                line(ui, x, &mut y, iw, t, t.text, &format!("• {} — {}", d.label, d.detail));
            }
            line(ui, x, &mut y, iw, t, t.text_dim, "Input clipping, excessive noise, low recording level, plosives, excessive sibilance, possible microphone handling noise and dropouts.");
        }
        VocalTab::Presets => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Tuned starting presets using the native processors (high-pass, compressor, de-esser, pitch correction, reverb/delay sends, trim):");
            for (i, p) in os_vocal::RECORDING_PRESETS.iter().enumerate() {
                let bw = (iw - 6.0 * 2.0) / 3.0;
                let rr = Rect::new(x + (i % 3) as f32 * (bw + 6.0), y + (i / 3) as f32 * 29.0, bw, 24.0);
                let hot = ui.hit(rr, Action::VocalStudio(VAct::Preset(i)), format!("{}: HP {} Hz, comp {} dB {:.1}:1, de-ess {} dB, reverb {:.0}%, delay {:.0}%", p.name, p.hp_hz, p.comp_threshold_db, p.comp_ratio, p.deess_db, p.reverb_send * 100.0, p.delay_send * 100.0));
                ui.c.fill_rrect(rr, 4.0, if r.preset == i { t.accent } else if hot { t.button_hi } else { t.button });
                ui.c.text_center(super::fnt(11.5), rr, if r.preset == i { t.glyph } else { t.text }, p.name);
            }
            y += 5.0 * 29.0 + 4.0;
            let p = &os_vocal::RECORDING_PRESETS[r.preset.min(os_vocal::RECORDING_PRESETS.len() - 1)];
            line(ui, x, &mut y, iw, t, t.text, &format!("{}: HP {:.0} Hz · comp {:.0} dB / {:.1}:1 · de-ess {:.0} dB · pitch correction {} · reverb {:.0}% · delay {:.0}% · trim {:.1} dB", p.name, p.hp_hz, p.comp_threshold_db, p.comp_ratio, p.deess_db, if p.pitch_correct { "on" } else { "off" }, p.reverb_send * 100.0, p.delay_send * 100.0, p.gain_db));
            line(ui, x, &mut y, iw, t, t.text_dim, p.notes);
        }
        VocalTab::Lyrics => {
            let lines: Vec<String> = s.project.arrangement().map(|a| a.timeline.lyrics.as_slice()).unwrap_or(&[]).iter().map(|l| l.text.clone()).collect();
            let (cur, next) = os_vocal::phrase_window(&lines, r.phrase);
            line(ui, x, &mut y, iw, t, t.text_dim, &format!("Phrase {} of {} · teleprompter, punch-in by lyric line, repeat selected phrase, multiple takes per phrase, automatic labels ({}).", r.phrase + 1, lines.len(), os_vocal::take_label(r.phrase, 1)));
            let big = Rect::new(x, y + 6.0, iw, 74.0);
            ui.c.fill_rrect(big, 6.0, t.window_body.shade(-0.25));
            ui.c.text_center(super::fnt(22.0).bold(), big, t.text, cur.as_deref().unwrap_or("(no lyric line at this phrase)"));
            y += 88.0;
            line(ui, x, &mut y, iw, t, t.text_dim, &format!("Next: {}", next.as_deref().unwrap_or("—")));
            line(ui, x, &mut y, iw, t, t.text_dim, "Lyrics are shared with AQUILA Remote, Release and Live; import/edit them in the karaoke lyrics editor.");
            button(ui, Rect::new(x, y, 100.0, 26.0), "◀ Phrase", Action::VocalStudio(VAct::PrevPhrase), false, "Previous phrase");
            button(ui, Rect::new(x + 106.0, y, 100.0, 26.0), "Phrase ▶", Action::VocalStudio(VAct::NextPhrase), false, "Next phrase");
        }
    }
    let msg = if r.message.is_empty() { "Vocal Studio: all analysis and previews are non-destructive." } else { &r.message };
    ui.c.text_clip(super::fnt(12.0), x, panel.bottom() - 28.0, iw, t.glyph, msg);
}
