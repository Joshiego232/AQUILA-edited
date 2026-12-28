// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use crate::app::App;
use crate::plugin_picker::chains::{self, vocals::{self, Band, Echoes, Room, Step, Time}};

/// Keep the timing and spectral envelope of the source. These are fixed intervals,
/// so the pitch of a slide or vibrato follows the original exactly.
pub fn harmony(mono: &[f32], sr: u32, i: usize) -> Result<Vec<Vec<f32>>, String> {
    let kind = crate::vocal_studio::HARMONY_KINDS.get(i).ok_or("Unknown harmony")?;
    if !(8000..=384000).contains(&sr) || mono.is_empty() || mono.iter().any(|v| !v.is_finite()) {
        return Err("Invalid vocal audio".into());
    }
    let intervals = os_vocal::harmony_intervals(kind, 0, &[0, 2, 4, 5, 7, 9, 11]);
    intervals.into_iter().map(|semitones| {
        let factor = 2f64.powf(f64::from(semitones) / 12.);
        let (voice, _) = os_dsp::stretch::whole_formant(mono, mono, sr, mono.len(), factor, Some(1.));
        if voice.iter().any(|v| !v.is_finite()) {
            return Err("Invalid harmony render".into());
        }
        Ok(voice)
    }).collect()
}

/// Append through the picker so a missing effect or a full strip leaves existing slots intact.
pub fn preset(app: &mut App, i: usize) -> Result<(), String> {
    if app.audio_rec.is_some() {
        return Err("Stop recording before inserting effects".into());
    }
    let p = os_vocal::RECORDING_PRESETS.get(i).ok_or("Unknown recording preset")?;
    let track = app.state.selected_mixer;
    if track == 0 || track > crate::mixer::inserts(&app.state) {
        return Err("Select a vocal mixer insert".into());
    }
    let mut sets = Vec::new();
    if p.pitch_correct {
        sets.push(vocals::set(&Step::Tune(65.)));
    }
    let mut eq = vocals::set(&Step::Eq(&[]));
    eq.knobs = vocals::eq(&[Band::LowCut(p.hp_hz.into())]);
    sets.push(eq);
    sets.push(vocals::set(&Step::Level {
        threshold: p.comp_threshold_db.into(),
        ratio: p.comp_ratio.into(),
        attack: 4.,
        release: 120.,
        gain: p.gain_db.into(),
    }));
    // This de-esser has an amount control, so use the requested reduction as
    // a guide to intensity (4 dB maps to the picker's 80% starting point).
    sets.push(vocals::set(&Step::DeEss(f64::from(p.deess_db) * 20.)));
    if p.delay_send > 0. {
        sets.push(vocals::set(&Step::Echo {
            time: Time::Beats(0.5),
            feedback: 20.,
            mix: 100. * f64::from(p.delay_send),
            style: Echoes::Centre,
        }));
    }
    sets.push(vocals::set(&Step::Space {
        kind: Room::Plate,
        seconds: 1.8,
        gap: 15.,
        mix: 100. * f64::from(p.reverb_send),
    }));
    chains::append_sets(app, track, p.name, sets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifth_and_octave_are_separate_transposed_signals() {
        let rate = 24000;
        let tone: Vec<_> = (0..rate)
            .map(|n| 0.3 * (std::f32::consts::TAU * 220.0 * n as f32 / rate as f32).sin())
            .collect();
        let voices = harmony(&tone, rate, 4).unwrap();
        assert_eq!(voices.len(), 2);
        for (voice, expected) in voices.iter().zip([330., 440.]) {
            assert_eq!(voice.len(), tone.len());
            let hz = os_dsp::pitch::yin(&voice[12000..14048], rate).unwrap();
            assert!((hz - expected).abs() < 5., "{hz}");
        }
    }

    #[test]
    fn presets_preserve_existing_slots_and_undo_together() {
        let mut app = App::new(None);
        app.state.session.project = crate::locked::Locked::new(crate::app::test_project());
        app.plugins = crate::plugins::Plugins::builtins();
        app.state.plugdb.rebuild(&app.state.session.plugins);
        assert!(preset(&mut app, usize::MAX).is_err());
        app.state.selected_mixer = 0;
        assert!(preset(&mut app, 0).is_err());
        app.state.selected_mixer = 2;
        let prior = crate::plugins::new_slot("Keep this effect");
        app.state.project.mixer[2].slots[0] = Some(prior.clone());
        for (i, p) in os_vocal::RECORDING_PRESETS.iter().enumerate() {
            preset(&mut app, i).unwrap();
            let slots = &app.state.project.mixer[2].slots;
            assert_eq!(slots[0].as_ref(), Some(&prior));
            let names: Vec<_> = slots[1..].iter().flatten()
                .map(|slot| crate::project_plugins::wrapped_slot(slot).unwrap().name).collect();
            assert_eq!(names.contains(&"ML Vocal Tune".to_owned()), p.pitch_correct);
            assert!(names.contains(&"ML EQ".to_owned()));
            assert!(names.contains(&"ML Limiter".to_owned()));
            assert!(names.contains(&"ML De-Esser".to_owned()));
            assert!(names.contains(&"ML Reverb".to_owned()));
            assert_eq!(names.contains(&"ML Delay".to_owned()), p.delay_send > 0.0);
            crate::history::undo(&mut app.state).unwrap();
            app.mixer_tick();
            assert_eq!(app.state.project.mixer[2].slots.iter().flatten().count(), 1);
        }
    }
}
