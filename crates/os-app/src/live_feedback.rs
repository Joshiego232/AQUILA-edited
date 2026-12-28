// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Manual resonance cuts on an input insert. The EQ, label and bypass travel with the song.
use crate::{app::{App, State}, mixer, plugin_picker::chains};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedbackAct {
    Step(i16),
    Cut(u16),
    Bypass,
    Reset,
}

pub(crate) const PREFIX: &str = "Live cut ";
const LIMIT: usize = 3;

pub fn frequency(s: &State) -> u16 {
    s.live.notch_hz.clamp(80, 10000)
}

/// The slot label and effect must both match. A regular EQ on this track is left alone.
pub fn filters(s: &State, track: u16) -> Vec<(u8, u16, bool)> {
    let Some(row) = mixer::track(s, track) else { return Vec::new() };
    row.slots.iter().enumerate().filter_map(|(i, slot)| {
        let effect = crate::project_plugins::wrapped_slot(slot.as_ref()?)?;
        if effect.name != "ML EQ" { return None }
        let name = row.slot_names.get(i)?.as_deref()?;
        let hz = name.strip_prefix(PREFIX)?.strip_suffix(" Hz")?.parse::<u16>().ok()?;
        Some((i as u8, hz, row.slot_on[i]))
    }).collect()
}

fn apply(app: &mut App, a: FeedbackAct) -> Result<(), String> {
    let s = &mut app.state;
    let track = s.selected_mixer;
    if let FeedbackAct::Step(delta) = a {
        s.live.notch_hz = frequency(s).saturating_add_signed(delta).clamp(80, 10000);
        return Ok(());
    }
    if track == 0 || !crate::live_mics::tracks(s).contains(&track) {
        return Err("Select a microphone insert".into());
    }
    if mixer::locked(s, track) { return Err(mixer::LOCK_MESSAGE.into()) }
    let slots = filters(s, track);
    if let FeedbackAct::Cut(hz) = a {
        if app.audio_rec.is_some() { return Err("Stop recording before inserting effects".into()); }
        if !(80..=10000).contains(&hz) { return Err("Choose 80–10000 Hz".into()) }
        if slots.len() >= LIMIT { return Err("Three cuts per microphone".into()) }
        if slots.iter().any(|&(_, f, _)| hz.abs_diff(f) < f / 12) {
            return Err("Choose a frequency farther from an existing cut".into());
        }
        let mut knobs = chains::vocals::eq(&[chains::vocals::Band::Bell(-6., hz.into())]);
        // The narrowest ML EQ bell spans 0.1 octave.
        for (name, value) in &mut knobs {
            if *name == "Band 1 width" { *value = 0.; }
        }
        return chains::place_effect(app, track, "ML EQ", &format!("{PREFIX}{hz} Hz"), &knobs);
    }
    if slots.is_empty() { return Err("No Live cuts on this insert".into()) }
    let bypass = slots.iter().any(|&(_, _, on)| on);
    let before = s.history.begin_sequence();
    let mut result = Ok(());
    for (slot, _, on) in slots {
        let message = if a == FeedbackAct::Reset {
            mixer::run(app, mixer::MCmd::SlotDelete(slot))
        } else if on == bypass {
            mixer::toggle_slot(&mut app.state, track, slot)
        } else { None };
        if let Some(reason) = message {
            result = Err(reason);
            break;
        }
    }
    crate::history::end_sequence(&mut app.state, before, "Live feedback cuts");
    app.mixer_tick();
    app.sync_live();
    result
}

pub fn act(app: &mut App, a: FeedbackAct) {
    app.state.live.message = apply(app, a).err().unwrap_or_default();
    app.invalidate();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cuts_are_limited_per_insert_and_reset_preserves_other_effects() {
        let mut app = App::new(None);
        app.state.session.project = crate::locked::Locked::new(crate::app::test_project());
        app.plugins = crate::plugins::Plugins::builtins();
        app.state.plugdb.rebuild(&app.state.session.plugins);
        app.state.selected_mixer = 1;
        let prior = crate::plugins::new_slot("Unrelated effect");
        app.state.project.mixer[1].slots[0] = Some(prior.clone());
        for hz in [500, 1000, 2000] {
            apply(&mut app, FeedbackAct::Cut(hz)).unwrap();
        }
        assert!(apply(&mut app, FeedbackAct::Cut(4000)).is_err());
        assert_eq!(filters(&app.state, 1).len(), 3);
        assert!(filters(&app.state, 2).is_empty());
        apply(&mut app, FeedbackAct::Bypass).unwrap();
        assert!(filters(&app.state, 1).iter().all(|f| !f.2));
        apply(&mut app, FeedbackAct::Reset).unwrap();
        assert_eq!(app.state.project.mixer[1].slots.iter().flatten().count(), 1);
        assert_eq!(app.state.project.mixer[1].slots[0], Some(prior));
        crate::history::undo(&mut app.state).unwrap();
        assert_eq!(filters(&app.state, 1).len(), 3);
    }
}
