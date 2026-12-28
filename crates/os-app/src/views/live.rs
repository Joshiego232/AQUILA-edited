// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The AQUILA Live performance panel: high contrast, large touch targets, no unnecessary animation. Setlist, current and
//! next song, microphone channels, low-latency status, feedback guard, soundboard, lyrics, recording and emergency controls.

use os_theme::Palette;
use os_ui::{Color, Rect};

use super::FrameInfo;
use crate::app::{Action, State, Ui};
use crate::live::{LAct, LiveUi};

fn button(ui: &mut Ui, r: Rect, label: &str, action: Action, on: bool, hint: &str) {
    let t = ui.t;
    let hot = ui.hit(r, action, hint.to_string());
    ui.c.fill_rrect(r, 6.0, if on { t.accent } else if hot { t.button_hi } else { t.button });
    ui.c.text_center(super::fnt(14.0).bold(), r, if on { t.glyph } else { t.text }, label);
}

fn line(ui: &mut Ui, x: f32, y: &mut f32, w: f32, _t: &Palette, color: Color, text: &str) {
    ui.c.text_clip(super::fnt(13.0), x, *y, w, color, text);
    *y += 19.0;
}

pub fn paint(ui: &mut Ui, s: &State, _f: &FrameInfo) {
    let r = &s.live;
    if !r.open { return; }
    let l = r;
    let t = ui.t;
    let (w, h) = ui.c.size();
    let panel = if l.fullscreen { Rect::new(0.0, 0.0, w, h) } else {
        let shade = Rect::new(0.0, 0.0, w, h);
        ui.hit(shade, Action::Live(LAct::Close), "");
        ui.c.fill_rect(shade, Color::rgb(0).with_alpha(140));
        let pw = 960.0f32; let ph = 660.0f32;
        Rect::new(((w - pw) / 2.0).max(8.0).round(), ((h - ph) / 2.0).max(8.0).round(), pw.min(w - 16.0), ph.min(h - 16.0))
    };
    super::sheet(ui, panel);
    ui.hit(panel, Action::Swallow, "");
    let x = panel.x + 18.0; let iw = panel.w - 36.0; let mut y = panel.y + 14.0;
    ui.c.text(super::fnt(20.0).bold(), x, y, t.text, "Live");
    button(ui, Rect::new(panel.right() - 130.0, y - 4.0, 112.0, 28.0), if l.fullscreen { "Windowed" } else { "Full screen" }, Action::Live(LAct::Fullscreen), l.fullscreen, "Toggle full-screen performance interface");
    button(ui, Rect::new(panel.right() - 34.0, y - 2.0, 22.0, 24.0), "×", Action::Live(LAct::Close), false, "Close");
    y += 34.0;

    // Setlist / current song strip.
    let song = l.setlist.songs.get(l.current);
    line(ui, x, &mut y, iw, t, t.text, &format!("Now: {}   |   Next: {}   |   Position {} / {}   |   Setlist: {} ({} songs, total {})", song.map(|s| s.title.as_str()).unwrap_or("—"), l.setlist.next_title(l.current).unwrap_or("—"), os_live::show_time(l.song_pos), song.map(|s| os_live::show_time(s.duration_secs)).unwrap_or_else(|| "0:00".into()), l.setlist.name, l.setlist.songs.len(), os_live::show_time(l.setlist.total_secs())));
    line(ui, x, &mut y, iw, t, t.text_dim, &format!("BPM {:.0}   Key {}{}   Remaining show {}", song.map(|s| s.bpm).unwrap_or(0.0), song.map(|s| s.key.as_str()).unwrap_or("—"), song.map(|s| if s.transpose != 0 { format!(" (transpose {:+})", s.transpose) } else { String::new() }).unwrap_or_default(), os_live::show_time(l.setlist.remaining_secs(l.current, l.song_pos))));
    if let Some(s) = song { if !s.missing_assets.is_empty() { line(ui, x, &mut y, iw, t, t.accent, &format!("Missing assets (current performance continues): {}", s.missing_assets.join(", "))); } }
    y += 6.0;
    let bw = 118.0; let bh = 40.0;
    let mut bx = x;
    for (label, act, on) in [("◀ Prev", LAct::Prev, false), ("▶ Start", LAct::TransportStart, false), ("■ Stop", LAct::TransportStop, false), ("Next ▶", LAct::Next, false)] {
        button(ui, Rect::new(bx, y, bw, bh), label, Action::Live(act), on, "Transport");
        bx += bw + 6.0;
    }
    y += bh + 10.0;

    // Emergency row separated at top-level.
    ui.c.text(super::fnt(13.0).bold(), x, y, t.accent, "EMERGENCY");
    y += 20.0;
    let ew = (iw - 4.0 * 6.0) / 5.0;
    for (i, (label, on)) in [("Mute all mics", l.emergency.mics_muted), ("Stop backing", l.emergency.backing_stopped), ("Bypass FX", l.emergency.effects_bypassed), ("Mute master", l.emergency.master_muted), ("Restore", false)].iter().enumerate() {
        button(ui, Rect::new(x + i as f32 * (ew + 6.0), y, ew, 36.0), label, Action::Live(LAct::Emergency(i as u8)), *on, "Emergency control with smooth gain ramps");
    }
    y += 46.0;

    // Two columns: left performance content, right status + mixer/soundboard.
    let col = (iw - 16.0) / 2.0;
    let mut ly = y;
    let mut ry = y;
    line(ui, x, &mut ly, col, t, t.text_dim, &format!("Low-latency: {} Hz / {} frames ({:.1} ms buffer) · reported {:.1} ms · estimated {:.2} ms · load {:.0}% · underruns {} overruns {}", l.latency.sample_rate, l.latency.buffer_frames, l.latency.buffer_ms(), l.latency.reported_ms(), l.latency.estimated_ms(), l.latency.cpu_load * 100.0, l.latency.underruns, l.latency.overruns));
    if let Some(w) = l.latency.overload_warning() { line(ui, x, &mut ly, col, t, t.accent, w); }
    if !l.latency.bypassed().is_empty() { line(ui, x, &mut ly, col, t, t.text_dim, &format!("Bypassed high-latency: {}", l.latency.bypassed().join(", "))); }
    button(ui, Rect::new(x, ly, 190.0, 28.0), "Recover lightweight chain", Action::Live(LAct::Lightweight), l.latency.lightweight_chain, "Bypass optional high-latency effects and preserve routing");
    ly += 36.0;
    line(ui, x, &mut ly, col, t, t.text, &format!("Feedback guard: {} · active notches {} (max {}, max {:.0} dB) · warnings {}", if l.feedback.enabled { "on" } else { "bypass" }, l.feedback.active.len(), l.feedback.max_filters, l.feedback.max_attenuation_db, l.feedback.warnings));
    button(ui, Rect::new(x, ly, 110.0, 26.0), if l.feedback.enabled { "Bypass guard" } else { "Enable guard" }, Action::Live(LAct::FeedbackToggle), false, "Toggle conservative feedback guard");
    button(ui, Rect::new(x + 116.0, ly, 90.0, 26.0), "Reset", Action::Live(LAct::FeedbackReset), false, "Reset adaptive notches");
    ly += 34.0;
    line(ui, x, &mut ly, col, t, t.text_dim, l.feedback.note());
    line(ui, x, &mut ly, col, t, t.text_dim, "Narrowband resonance monitoring, adaptive/manual notches, bypass and reset. No calibration noise is generated, no guaranteed prevention is claimed.");
    ly += 4.0;
    let lines: Vec<String> = song.map(|s| s.lyrics.clone()).unwrap_or_default();
    let (prev, cur, next) = l.lyrics.window(&lines, l.lyric_line);
    ui.c.text(super::fnt(12.0).bold(), x, ly, t.text_dim, &format!("Live lyrics · font {:.0} · high contrast {} · auto scroll {} · mirror {} · audience {}", l.lyrics.font_size, l.lyrics.high_contrast, l.lyrics.auto_scroll, l.lyrics.mirrored, l.lyrics.audience_view));
    ly += 20.0;
    let lr = Rect::new(x, ly, col, 86.0);
    ui.c.fill_rrect(lr, 6.0, t.window_body.shade(-0.28));
    ui.c.text_center(super::fnt(11.0), Rect::new(lr.x, lr.y + 6.0, lr.w, 14.0), t.text_dim, prev.unwrap_or(""));
    ui.c.text_center(super::fnt(20.0).bold(), Rect::new(lr.x, lr.y + 26.0, lr.w, 30.0), Color::rgb((l.lyrics.singer_color[0] as u32) << 16 | (l.lyrics.singer_color[1] as u32) << 8 | l.lyrics.singer_color[2] as u32), cur.unwrap_or("(lyrics come from the song/project lyrics)"));
    ui.c.text_center(super::fnt(11.0), Rect::new(lr.x, lr.bottom() - 20.0, lr.w, 14.0), t.text_dim, next.unwrap_or(""));
    ly += 92.0;
    button(ui, Rect::new(x, ly, 80.0, 28.0), "▲ Line", Action::Live(LAct::LyricPrev), false, "Previous lyric line");
    button(ui, Rect::new(x + 86.0, ly, 80.0, 28.0), "Line ▼", Action::Live(LAct::LyricNext), false, "Next lyric line");
    button(ui, Rect::new(x + 172.0, ly, 120.0, 28.0), "Save setlist", Action::Live(LAct::SaveSetlist), false, "Save the setlist to the project's Setlists folder");
    button(ui, Rect::new(x + 298.0, ly, 120.0, 28.0), "Load setlist", Action::Live(LAct::LoadSetlist), false, "Load the setlist from the project's Setlists folder");

    // Right column: microphones + recording + soundboard + remote.
    line(ui, x + col + 16.0, &mut ry, col, t, t.text, &format!("Microphones ({}) · master {:.1} dB{}", l.mixer.channels.len(), l.mixer.master_db, if l.mixer.master_muted { " · MUTED" } else { "" }));
    for (i, c) in l.mixer.channels.iter().take(4).enumerate() {
        let any_solo = l.mixer.any_solo();
        let audible = !(c.muted || l.mixer.master_muted || (any_solo && !c.solo));
        button(ui, Rect::new(x + col + 16.0, ry, 62.0, 26.0), if c.muted { "Unmute" } else { "Mute" }, Action::Live(LAct::Emergency(if audible { 0 } else { 4 })), c.muted, "Mute/restore microphone channel");
        line(ui, x + col + 16.0 + 70.0, &mut ry, col - 70.0, t, t.text_dim, &format!("{} · {} · trim {:+.1} dB{} · level {:.1} / peak {:.1} dB · pan {:+.2} · HP {:.0} Hz · gate {:.0} dB · comp {:.0}/{:.1}:1 · de-ess {:.0} · pitch {}{} · rev {:.0}% del {:.0}% · out {} · monitor {} · {} · {}", c.name, c.input, c.trim_db, if c.has_physical_preamp { "" } else { " (digital trim; preamp not remotely controlled)" }, c.level_db, c.peak_hold_db, c.pan, c.hp_hz, c.gate_db, c.comp_threshold_db, c.comp_ratio, c.deess_db, if c.pitch_correct { "on" } else { "off" }, if c.pitch_correct { format!(" ({} {})", c.key, c.scale) } else { String::new() }, c.reverb_send * 100.0, c.delay_send * 100.0, c.output, if c.monitor { "on" } else { "off" }, if c.armed { "armed" } else { "not armed" }, c.preset));
        let _ = audible;
    }
    line(ui, x + col + 16.0, &mut ry, col, t, t.text_dim, "Each microphone needs a separate device input; channels summed by an external analog mixer cannot be separated in software.");
    ry += 4.0;
    line(ui, x + col + 16.0, &mut ry, col, t, t.text, &format!("Multitrack recording · {} · {:.0} s · remaining ~{}", l.recording.session_name, l.recording.elapsed_secs, os_live::show_time(l.recording.remaining_secs())));
    if let Some(w) = l.recording.storage_warning() { line(ui, x + col + 16.0, &mut ry, col, t, t.accent, w); }
    button(ui, Rect::new(x + col + 16.0, ry, 120.0, 26.0), "Record", Action::Live(LAct::RecordStart), false, "Record mic inputs, processed channels, backing, master and separate mixes");
    button(ui, Rect::new(x + col + 16.0 + 126.0, ry, 100.0, 26.0), "Stop rec", Action::Live(LAct::RecordStop), false, "Stop recording (partial files recoverable)");
    ry += 34.0;
    line(ui, x + col + 16.0, &mut ry, col, t, t.text_dim, "Soundboard: 16 pads per bank · preload without blocking the audio callback · file, name, color, volume, one-shot/hold/toggle/loop, fade, keyboard and MIDI mapping, output.");
    let mut px = x + col + 16.0;
    let pw = (col - 3.0 * 4.0) / 4.0;
    for bank in 0..2 {
        for p in 0..4 {
            let i = bank * 4 + p;
            button(ui, Rect::new(px, ry, pw - 2.0, 24.0), &format!("B{}P{}", bank + 1, p + 1), Action::Live(LAct::Pad(bank, p)), l.soundboard.banks.get(bank).and_then(|b| b.get(p)).is_some_and(|p| p.playing), "Trigger soundboard pad");
            px += pw;
            if px + pw > x + col + 16.0 + col + 2.0 && i % 4 == 3 { px = x + col + 16.0; ry += 28.0; }
        }
    }
    ry += 30.0;
    let g = &l.grants[0];
    line(ui, x + col + 16.0, &mut ry, col, t, t.text_dim, &format!("Remote ({}) permissions: {} · sensitive controls need explicit grants.", g.device, if g.granted.is_empty() { "none".into() } else { format!("{:?}", g.granted) }));
    let mut gx = x + col + 16.0;
    for (i, name) in ["Setlist", "Playback", "Mic levels", "Mute", "Effects", "Pads", "Record"].iter().enumerate() {
        let w = 76.0;
        if gx + w > panel.right() - 8.0 { gx = x + col + 16.0; ry += 30.0; }
        button(ui, Rect::new(gx, ry, w, 24.0), name, Action::Live(LAct::Grant(i)), false, "Grant an explicit remote permission");
        gx += w + 3.0;
    }
    let msg = if l.message.is_empty() { "Live mode: predictable audio performance; no zero-latency claim." } else { &l.message };
    ui.c.text_clip(super::fnt(12.0), x, panel.bottom() - 26.0, iw, t.glyph, msg);
}

#[allow(dead_code)]
fn default_ui() -> LiveUi { LiveUi::default() }
