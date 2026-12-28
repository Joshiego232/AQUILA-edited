// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use crate::{app::{Action, State, Ui}, live::LAct, live_remote::RemoteAct};
use os_ui::Rect;

fn button(ui: &mut Ui, rect: Rect, label: &str, action: RemoteAct, on: bool) {
    let t = ui.t;
    let hot = ui.hit(rect, Action::Live(LAct::Remote(action)), label.to_string());
    ui.c.fill_rrect(rect, 5., if on { t.accent } else if hot { t.button_hi } else { t.button });
    ui.c.text_center(super::fnt(14.).bold(), rect, if on { t.glyph } else { t.text }, label);
}

pub fn paint(ui: &mut Ui, s: &State, x: f32, y: f32, w: f32) {
    let t = ui.t;
    let remote = &s.remote;
    if remote.devices.is_empty() || remote.server.is_none() {
        ui.c.text_clip(super::fnt(15.), x, y, w, t.text, "Pair a device in Remote before opening Live.");
        return;
    }
    let i = remote.live_index.min(remote.devices.len() - 1);
    let device = &remote.devices[i];
    let name = format!("{} / {}    {}", i + 1, remote.devices.len(), device.name);
    ui.c.text_clip(super::fnt(18.).bold(), x, y + 6., w - 158., t.text, &name);
    if remote.devices.len() > 1 {
        button(ui, Rect::new(x+w-150., y, 150., 34.), "Next device", RemoteAct::Cycle, false);
    }
    let width = (w-18.) / 4.;
    for (j, label) in ["Lyrics","Setlist","Playback","Mic levels","Mute","Effects","Pads","Recording"].iter().enumerate() {
        let rect = Rect::new(x + (j%4) as f32 * (width + 6.), y + 46. + (j/4) as f32 * 46., width, 40.);
        let allowed = device.permissions.iter().any(|p| p == os_remote::LIVE_PERMISSIONS[j]);
        button(ui, rect, label, RemoteAct::Toggle(device.connected_at, j), allowed);
    }
    ui.c.text_clip(super::fnt(13.), x, y+150., w, t.text_dim, "Live access ends when Live closes.");
}
