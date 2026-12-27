// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The Studio skin's inspector: beside the arrangement and the editors, the channel of the selected track next to the
//! channel it plays into.

use crate::app::State;
use crate::prefs::Check;

pub(crate) const OPEN: Check = Check { key: "studio_inspector", label: "Inspector", default: true };

/// The two channels' room, with what stands around them.
const WIDTH: f32 = 196.0;

pub(crate) fn shown(s: &State) -> bool {
    crate::dock::active(s) && crate::prefs::check(&OPEN)
}

/// How much of the workspace's left it takes.
pub(crate) fn width(s: &State) -> f32 {
    if shown(s) { WIDTH } else { 0.0 }
}

/// A track was selected: the inspector turns to its channel.
pub(crate) fn follow(s: &mut State, row: u16) {
    use crate::playlist_tracks::Level;
    let Some(level) = crate::playlist_tracks::levels(s, &[row]).pop().flatten() else { return };
    let target = match level.members(s).first() {
        Some(&Level::Insert(n)) => n,
        Some(&Level::Channel(ch)) => s.project.channels.get(ch).map_or(0, |c| c.mixer_track),
        _ => return,
    };
    if s.selected_mixer != target { crate::mixer::select(s, target, false); }
}

pub(crate) fn toggle() {
    crate::prefs::set_check(&OPEN, !crate::prefs::check(&OPEN));
}
