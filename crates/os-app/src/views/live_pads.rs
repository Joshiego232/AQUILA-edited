// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use crate::{
    app::{Action, State, Ui},
    live::LAct,
    live_pads::PadAct,
};
use os_ui::Rect;
use os_live::TriggerMode;

pub fn paint(ui: &mut Ui, s: &State, x: f32, y: f32, w: f32) {
    let r = &s.live;
    let group = (w - 5. * 6.) / 6.;
    for (i, (label, a)) in [
        ("Add song…", LAct::Pad(PadAct::Add)),
        ("Previous", LAct::Prev),
        ("Start", LAct::Pad(PadAct::Start)),
        ("Next", LAct::Next),
        ("Stop", LAct::Pad(PadAct::Stop)),
        ("Stop all", LAct::Pad(PadAct::StopAll)),
    ]
    .into_iter()
    .enumerate()
    {
        super::live::button(
            ui,
            Rect::new(x + i as f32 * (group + 6.), y, group, 34.),
            label,
            Action::Live(a),
            false,
            label,
        );
    }
    let playing = r.backing.as_deref().unwrap_or("—");
    let title = r.setlist.songs.get(r.current).map_or("—", |song| song.title.as_str());
    ui.c.text_clip(super::fnt(13.), x, y + 40., w * 0.49, ui.t.text, &format!("Selected: {title}"));
    ui.c.text_clip(super::fnt(13.), x + w * 0.5, y + 40., w * 0.49, ui.t.text, &format!("Playing: {playing}"));
    let Some(bank) = r.soundboard.banks.first() else { return };
    let width = (w - 7. * 5.) / 8.;
    for (i, pad) in bank.iter().take(16).enumerate() {
        let rect = Rect::new(x + (i % 8) as f32 * (width + 5.), y + 65. + (i / 8) as f32 * 54., width, 49.);
        let hot = ui.hit(rect, Action::Live(LAct::Pad(PadAct::Play(i))), pad.name.clone());
        let t = ui.t;
        ui.c.fill_rrect(
            rect,
            6.,
            if r.pad == i {
                t.accent
            } else if hot {
                t.button_hi
            } else {
                t.button
            },
        );
        let color = if r.pad == i { t.glyph } else { t.text };
        ui.c.text_clip(super::fnt(13.).bold(), rect.x + 7., rect.y + 6., rect.w - 14., color, &format!("{:02}", i + 1));
        ui.c.text_clip(
            super::fnt(12.),
            rect.x + 7.,
            rect.y + 25.,
            rect.w - 14.,
            color,
            if pad.file.is_some() { &pad.name } else { "—" },
        );
    }
    let Some(pad) = bank.get(r.pad) else { return };
    let mode = match pad.mode {
        TriggerMode::OneShot => "One shot",
        TriggerMode::Hold => "Hold",
        TriggerMode::Toggle => "Toggle",
        TriggerMode::Loop => "Loop",
    };
    let slot = format!("Pad {} · File…", r.pad + 1);
    let output = format!("Mixer · {}", pad.output);
    let bw = (w - 12.) / 3.;
    for (i, (label, a)) in [(slot.as_str(), PadAct::Assign), (mode, PadAct::Mode), (output.as_str(), PadAct::Output)]
        .into_iter()
        .enumerate()
    {
        super::live::button(
            ui,
            Rect::new(x + i as f32 * (bw + 6.), y + 178., bw, 35.),
            label,
            Action::Live(LAct::Pad(a)),
            false,
            label,
        );
    }
}
