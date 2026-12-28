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
    let mut tx = x; let tw = ((iw - (VOCAL_TABS.len()-1) as f32 * 3.0) / VOCAL_TABS.len() as f32).max(48.0);
    for (i, (name, _)) in VOCAL_TABS.iter().enumerate() {
        button(ui, Rect::new(tx, y, tw, 22.0), name, Action::VocalStudio(VAct::Tab(i)), r.tab == i, "Vocal Studio section");
        tx += tw + 3.0;
    }
    y += 30.0;
    let tab = VOCAL_TABS[r.tab.min(VOCAL_TABS.len() - 1)].1;
    match tab {
        VocalTab::Workspace => {
            line(ui, x, &mut y, iw, t, t.text, &format!("Take: {}  ({:.2} s, {} Hz)", if r.source.is_empty() { "(no WAV analysed yet)" } else { &r.source }, r.duration, r.sr));
            button(ui, Rect::new(x, y, 160.0, 26.0), "Analyse clip", Action::VocalStudio(VAct::Analyze), false, "Score selected clip");
            button(ui, Rect::new(x + 166.0, y, 120.0, 26.0), "Diagnostics", Action::VocalStudio(VAct::Tab(7)), false, "Technical recording diagnostics");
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
        }
        VocalTab::SmartComp => {
            line(ui,x,&mut y,iw,t,t.text,&crate::vocal_comp::summary(s));
            for (i,(name,a)) in [("Score takes",VAct::Analyze),("Previous",VAct::PrevPhrase),("Next",VAct::NextPhrase),("Alternative",VAct::RejectSuggest),("Accept",VAct::AcceptSuggest)].into_iter().enumerate(){
                button(ui,Rect::new(x+i as f32*140.,y,134.,28.),name,Action::VocalStudio(a),false,name);
            }
        }
        VocalTab::Breath | VocalTab::Declick | VocalTab::AutoGain | VocalTab::Sibilance => {
            let (name,a)=match tab {
                VocalTab::Breath=>("Reduce breaths 6 dB",VAct::DetectBreaths),
                VocalTab::Declick=>("Repair clicks to new WAV",VAct::DetectClicks),
                VocalTab::AutoGain=>("Level to −18 dBFS",VAct::AutoGain),
                _=>("Reduce sibilance 6 dB",VAct::DetectSibilance),
            };
            button(ui,Rect::new(x,y,220.,30.),name,Action::VocalStudio(a),false,name);
        }
        VocalTab::Harmony => {
            let mut px = x;
            for (i, k) in crate::vocal_studio::HARMONY_KINDS.iter().enumerate() {
                let w = 98.0;
                if px + w > panel.right() - 10.0 { break; }
                button(ui, Rect::new(px, y, w, 24.0), k, Action::VocalStudio(VAct::Harmony(i)), false, "Render to new tracks");
                px += w + 4.0;
            }
        }
        VocalTab::Diagnostics => {
            line(ui, x, &mut y, iw, t, t.text_dim, "Technical recording diagnostics — heuristic audio-quality labels only. This is not a medical or vocal-health diagnosis.");
            if r.diagnostics.is_empty() {
                button(ui, Rect::new(x, y, 160.0, 26.0), "Analyse clip", Action::VocalStudio(VAct::Analyze), false, "Run diagnostics on the selected clip");
                y += 34.0;
            }
            for d in r.diagnostics.iter().take(8) {
                line(ui, x, &mut y, iw, t, t.text, &format!("• {} — {}", d.label, d.detail));
            }
            line(ui, x, &mut y, iw, t, t.text_dim, "Input clipping, excessive noise, low recording level, plosives, excessive sibilance, possible microphone handling noise and dropouts.");
        }
        VocalTab::Presets => {
            line(ui,x,&mut y,iw,t,t.text,"Append effects to the selected mixer insert");
            for (i, p) in os_vocal::RECORDING_PRESETS.iter().enumerate() {
                let bw = (iw - 6.0 * 2.0) / 3.0;
                let rr = Rect::new(x + (i % 3) as f32 * (bw + 6.0), y + (i / 3) as f32 * 29.0, bw, 24.0);
                let hot = ui.hit(rr, Action::VocalStudio(VAct::Preset(i)), format!("{}: HP {} Hz, comp {} dB {:.1}:1, de-ess {} dB, reverb {:.0}%, delay {:.0}%", p.name, p.hp_hz, p.comp_threshold_db, p.comp_ratio, p.deess_db, p.reverb_send * 100.0, p.delay_send * 100.0));
                ui.c.fill_rrect(rr, 4.0, if hot { t.button_hi } else { t.button });
                ui.c.text_center(super::fnt(11.5), rr, t.text, p.name);
            }
            y += 5.0 * 29.0 + 4.0;
        }
    }
    let msg = if r.message.is_empty() { "Select one audio clip in the Playlist." } else { &r.message };
    ui.c.text_clip(super::fnt(12.0), x, panel.bottom() - 28.0, iw, t.glyph, msg);
}
