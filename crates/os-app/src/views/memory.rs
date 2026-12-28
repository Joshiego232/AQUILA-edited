// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The Memory panel: capture switch, duration and input choice, waveform with selection handles, MIDI note preview
//! and the recovery buttons. The logic is in `crate::memory`; this file only paints and registers hits.
// spec: ui/memory.md

use os_ui::{Color, Rect};

use super::FrameInfo;
use crate::app::{Action, State, Ui};
use crate::memory::{self as mem, MemAct};
use crate::views::fnt;

const PANEL_W: f32 = 760.0;
const PANEL_H: f32 = 600.0;

fn button(ui: &mut Ui, r: Rect, label: &str, action: Action, on: bool, hint: &str) -> bool {
    let t = ui.t;
    let hot = ui.hit(r, action, hint.to_string());
    let face = if on { t.accent } else if hot { t.button_hi } else { t.button };
    ui.c.fill_rrect(r, 5.0, face);
    let ink = if on { t.glyph } else if hot { t.glyph } else { t.text };
    ui.c.text_center(fnt(13.0), r, ink, label);
    hot
}

pub fn paint(ui: &mut Ui, s: &State, _f: &FrameInfo) {
    let m = &s.memory;
    if !m.open {
        return;
    }
    let t = ui.t;
    let (w, h) = ui.c.size();
    let shade = Rect::new(0.0, 0.0, w, h);
    ui.hit(shade, Action::Memory(MemAct::Close), "");
    ui.c.fill_rect(shade, Color::rgb(0).with_alpha(120));
    let panel = Rect::new(((w - PANEL_W) / 2.0).max(8.0).round(), ((h - PANEL_H) / 2.0).max(8.0).round(), PANEL_W.min(w - 16.0), PANEL_H.min(h - 16.0));
    super::sheet(ui, panel);
    ui.hit(panel, Action::Swallow, "");
    let x = panel.x + 20.0;
    let inner_w = panel.w - 40.0;
    let mut y = panel.y + 14.0;

    // Title and close.
    ui.c.text(fnt(17.0).bold(), x, y, t.text, "Memory");
    let close = Rect::new(panel.right() - 34.0, y - 2.0, 22.0, 22.0);
    if button(ui, close, "×", Action::Memory(MemAct::Close), false, "Close") {}
    y += 28.0;

    // Capture switch and the memory estimate before enabling.
    let on = mem::enabled();
    let label = if on { "Capturing: on" } else { "Capturing: off" };
    button(ui, Rect::new(x, y, 138.0, 26.0), label, Action::Memory(MemAct::Toggle), on, "Keep recent audio input and MIDI in memory (off by default)");
    if on {
        ui.c.fill_circle(x + 152.0, y + 13.0, 4.0, t.record);
    }
    let estimate = os_memory::memory_text(mem::estimate_bytes());
    let rate = mem::sample_rate();
    let status = if on {
        format!("Holds the last {} s, {} at {rate} Hz. {}", mem::seconds(), estimate, if m.mic_status.is_empty() { "Nothing is written to disk.".to_string() } else { m.mic_status.clone() })
    } else {
        format!("When enabled it will use about {estimate} for {} s at {rate} Hz.", mem::seconds())
    };
    let status_x = if on { 164.0 } else { 148.0 };
    ui.c.text_clip(fnt(12.0), x + status_x, y + 5.0, inner_w - status_x, if m.microphone_open() { t.glyph } else { t.text_dim }, &status);
    y += 36.0;
    if m.microphone_open() || m.mic_error.is_some() || m.mic_shared {
        ui.c.fill_circle(x + 10.0, y + 7.0, 4.0, if m.microphone_open() { t.record } else { t.text_dim });
        ui.c.text_clip(fnt(12.0), x + 20.0, y, inner_w - 20.0, if m.microphone_open() { t.glyph } else { t.text_dim }, &m.mic_status);
        y += 22.0;
    }

    // Duration choices.
    ui.c.text(fnt(12.0), x, y + 6.0, t.text_dim, "Keep");
    let mut bx = x + 70.0;
    for secs in os_memory::DURATIONS {
        let label = match secs {
            60 => "1 min".to_string(),
            120 => "2 min".to_string(),
            300 => "5 min".to_string(),
            _ => format!("{secs} s"),
        };
        let width = 58.0;
        button(ui, Rect::new(bx, y, width, 24.0), &label, Action::Memory(MemAct::Duration(secs)), mem::seconds() == secs, "How much history Memory keeps");
        bx += width + 6.0;
    }
    button(ui, Rect::new(panel.right() - 96.0, y, 76.0, 24.0), "Clear", Action::Memory(MemAct::Clear), false, "Clear everything remembered now");
    y += 34.0;

    // Input devices and per-input channel selection.
    ui.c.text(fnt(12.0), x, y + 6.0, t.text_dim, "Input");
    let devices = mem::devices();
    let chosen = mem::selected_device();
    let mut dx = x + 70.0;
    if devices.is_empty() {
        ui.c.text_clip(fnt(12.0), dx, y + 6.0, inner_w - 70.0, t.text_dim, "No audio input device is available");
    } else {
        for (i, (name, _, _)) in devices.iter().take(3).enumerate() {
            let active = chosen.as_ref().is_some_and(|c| c.0 == *name);
            let width = (ui.c.text_width(fnt(12.0), name) + 22.0).max(60.0).min(190.0);
            button(ui, Rect::new(dx, y, width, 24.0), name, Action::Memory(MemAct::Device(i)), active, "The device Memory listens to");
            dx += width + 6.0;
        }
        if let Some((_, _, count)) = chosen {
            let selected = mem::selected_channels(count);
            for c in 0..usize::from(count).min(8) {
                let label = format!("In {}", c + 1);
                button(ui, Rect::new(dx, y, 42.0, 24.0), &label, Action::Memory(MemAct::Channel(c)), selected.contains(&c), "Capture this input");
                dx += 46.0;
            }
        }
    }
    y += 34.0;

    // Waveform with the selection handles.
    let wave = Rect::new(x, y, inner_w, 118.0);
    m.wave.set(wave);
    ui.c.fill_rect(wave, t.window_body.shade(-0.25));
    ui.c.stroke_rrect(wave, 0.0, 1.0, t.window_border);
    let cy = wave.cy();
    let max_h = wave.h / 2.0 - 6.0;
    if m.peaks.is_empty() {
        ui.c.text_center(fnt(12.0), wave, t.text_dim, if on { "Waiting for input" } else { "Memory is off: turn it on to keep the last minutes" });
    } else {
        let buckets = m.peaks.len();
        for (i, &(lo, hi)) in m.peaks.iter().enumerate() {
            let px = wave.x + (i as f32 + 0.5) / buckets as f32 * wave.w;
            let top = cy - hi.clamp(-1.0, 1.0) * max_h;
            let bottom = cy - lo.clamp(-1.0, 1.0) * max_h;
            ui.c.fill_rect(Rect::new(px, top.min(bottom), 1.0, (bottom - top).abs().max(1.0)), t.accent.with_alpha(150));
        }
    }
    // Dim what is outside the selection, draw the handles.
    let x_start = wave.x + m.sel.0.clamp(0.0, 1.0) * wave.w;
    let x_end = wave.x + m.sel.1.clamp(0.0, 1.0) * wave.w;
    let outside = Color::rgb(0).with_alpha(110);
    if x_start > wave.x {
        ui.c.fill_rect(Rect::new(wave.x, wave.y, x_start - wave.x, wave.h), outside);
    }
    if x_end < wave.right() {
        ui.c.fill_rect(Rect::new(x_end, wave.y, wave.right() - x_end, wave.h), outside);
    }
    for (which, hx) in [(0u8, x_start), (1u8, x_end)] {
        ui.c.fill_rect(Rect::new(hx - 1.0, wave.y, 2.0, wave.h), t.glyph);
        let knob = Rect::new(hx - 6.0, wave.y - 6.0, 12.0, 16.0);
        let hot = ui.hit(knob, Action::Memory(MemAct::Handle(which)), "Drag to select the part to recover");
        ui.c.fill_rrect(knob, 3.0, if hot { t.button_hi } else { t.accent });
    }
    let available = os_memory::available_secs();
    ui.c.text(fnt(11.0), wave.x + 4.0, wave.bottom() - 16.0, t.text_dim, "oldest");
    ui.c.text_right(fnt(11.0), wave.right() - 4.0, wave.bottom() - 16.0, t.text_dim, &format!("{available:.1} s  now"));
    let (a, b, _) = mem::selection_span(m);
    ui.c.text(fnt(11.0), wave.x + 4.0, wave.y + 4.0, t.text_dim, &format!("Selection {a:.1} s – {b:.1} s"));
    y += 126.0;

    // MIDI note preview over the same window.
    let lane = Rect::new(x, y, inner_w, 78.0);
    ui.c.fill_rect(lane, t.window_body.shade(-0.22));
    ui.c.stroke_rrect(lane, 0.0, 1.0, t.window_border);
    let (notes, controls) = if available > 0.0 && m.midi.len() > 0 {
        let now = m.now();
        let wall_start = now - f64::from(available);
        let wall_end = now;
        let rec = m.midi.recover(wall_start, wall_end);
        (rec.notes, rec.controls)
    } else {
        (Vec::new(), Vec::new())
    };
    if notes.is_empty() {
        ui.c.text_center(fnt(12.0), lane, t.text_dim, "No MIDI in memory");
    } else {
        let (lo, hi) = notes.iter().fold((u16::MAX, 0u16), |(lo, hi), n| (lo.min(n.key), hi.max(n.key)));
        let span = u16::from(hi - lo).max(12) as f32;
        let t_all = available.max(0.001);
        // Map audio seconds from oldest to the lane; MIDI note starts are relative to the full window start.
        for n in &notes {
            let at = (n.start as f32 / t_all).clamp(0.0, 1.0);
            let len = (n.length as f32 / t_all).clamp(0.002, 1.0);
            let rx = lane.x + 4.0 + at * (lane.w - 8.0);
            let rw = (len * (lane.w - 8.0)).max(3.0);
            let ry = lane.bottom() - 8.0 - (f32::from(n.key - lo) / span) * (lane.h - 18.0);
            let selected = at + len >= m.sel.0 && at <= m.sel.1;
            let color = if selected { t.accent } else { t.text_dim };
            ui.c.fill_rrect(Rect::new(rx, ry - 3.0, rw.min(lane.right() - rx - 2.0), 5.0), 2.0, color);
        }
        for (at, _) in &controls {
            let ax = lane.x + 4.0 + ((*at as f32 / t_all).clamp(0.0, 1.0)) * (lane.w - 8.0);
            ui.c.fill_rect(Rect::new(ax, lane.y + 4.0, 1.0, 8.0), t.text_dim);
        }
    }
    y += 86.0;

    // Targets and options.
    ui.c.text(fnt(12.0), x, y + 6.0, t.text_dim, "Place on");
    button(ui, Rect::new(x + 70.0, y, 92.0, 24.0), "New track", Action::Memory(MemAct::NewTrack(true)), m.new_track, "A new audio track");
    button(ui, Rect::new(x + 168.0, y, 104.0, 24.0), "Selected track", Action::Memory(MemAct::NewTrack(false)), !m.new_track, "The selected track");
    button(ui, Rect::new(x + 286.0, y, 122.0, 24.0), "Original position", Action::Memory(MemAct::Original(!m.original)), m.original, "Where it was played in the song");
    button(ui, Rect::new(x + 414.0, y, 108.0, 24.0), "Trim silence", Action::Memory(MemAct::Trim(!m.trim)), m.trim, "Remove silence at either end");
    y += 36.0;

    // Recovery buttons.
    let mut rx = x;
    let mut recover = |ui: &mut Ui, label: &str, act: MemAct, hint: &str| {
        let w = (ui.c.text_width(fnt(13.0), label) + 22.0).max(64.0);
        button(ui, Rect::new(rx, y, w, 28.0), label, Action::Memory(act), false, hint);
        rx += w + 6.0;
    };
    recover(ui, "15 s", MemAct::Recover(15), "Recover the last 15 seconds");
    recover(ui, "30 s", MemAct::Recover(30), "Recover the last 30 seconds");
    recover(ui, "1 min", MemAct::Recover(60), "Recover the last minute");
    recover(ui, "All", MemAct::Recover(0), "Recover everything in memory");
    recover(ui, "Selection", MemAct::RecoverSelection, "Recover the selected range");
    recover(ui, "MIDI to pattern", MemAct::RecoverMidi, "Write the selected MIDI as pattern notes");
    recover(ui, "Audition", MemAct::Audition, "Play the selected range");
    y += 38.0;

    let footer = if let Some(msg) = &s.message {
        msg.clone()
    } else {
        "Shift+R opens Memory. Recovered audio becomes an ordinary clip; one undo takes it back.".to_string()
    };
    ui.c.text_clip(fnt(12.0), x, y, inner_w, if s.message.is_some() { t.glyph } else { t.text_dim }, &footer);
}
