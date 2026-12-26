// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Live practice speed (0.50x–1.00x, pitch kept) and key change (-6..+6 semitones) shared with playback engines.

use std::sync::{Arc, OnceLock};

use os_engine::practice::Switch;

/// Setting that remembers the user asked for the Studio bar's practice controls.
pub const SHOWN: &str = "practice_controls";

#[cfg_attr(test, allow(dead_code))]
static SWITCH: OnceLock<Arc<Switch>> = OnceLock::new();

pub fn switch() -> Arc<Switch> {
    #[cfg(test)]
    {
        thread_local!(static TEST: Arc<Switch> = Arc::new(Switch::default()));
        TEST.with(Arc::clone)
    }
    #[cfg(not(test))]
    SWITCH.get_or_init(|| Arc::new(Switch::default())).clone()
}

pub fn speed() -> f64 {
    switch().speed()
}

pub fn semitones() -> i8 {
    switch().semitones()
}

/// Whether the user turned the practice controls on (from the function search, or Split song).
pub fn controls_enabled() -> bool {
    crate::settings_file::flag(SHOWN, false)
}

pub fn show_controls(on: bool) {
    crate::settings_file::set_flag(SHOWN, on);
}

/// Whether the Studio bar shows the practice controls: the user asked for them, Split song turned them on, or speed
/// or key is away from neutral.
pub fn controls_shown() -> bool {
    controls_enabled() || !switch().is_neutral()
}

/// The key control's text: `0 st`, `+2 st`, `-3 st`.
pub fn key_label(semitones: i8) -> String {
    if semitones > 0 { format!("+{semitones} st") } else { format!("{semitones} st") }
}

pub fn step_speed(delta: i8) -> f64 {
    let sw = switch();
    let next = if delta == 0 { 1.0 } else { (sw.speed() + f64::from(delta) * 0.05).clamp(0.50, 1.00) };
    sw.set_speed(next);
    sw.speed()
}

pub fn step_key(delta: i8) -> i8 {
    let sw = switch();
    let next = if delta == 0 { 0 } else { sw.semitones().saturating_add(delta).clamp(-6, 6) };
    sw.set_semitones(next);
    sw.semitones()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Action, App};
    use crate::prefs::language::Language;
    use os_ui::Canvas;

    fn practice_hits(app: &App) -> bool {
        app.hits.iter().any(|h| matches!(h.action, Action::PracticeSpeed(_) | Action::PracticeKey(_)))
    }

    #[test]
    fn practice_speed_and_key_step_clamp_reset_and_show_in_studio_bar() {
        show_controls(false);
        switch().reset();
        let mut app = App::new(None);
        app.set_design(os_theme::design::Design::Lemon, false);
        assert_eq!((speed(), semitones()), (1.0, 0));
        for _ in 0..20 { app.act(Action::PracticeSpeed(-1)); }
        assert!((speed() - 0.50).abs() < 1e-6);
        app.act(Action::PracticeSpeed(1));
        assert!((speed() - 0.55).abs() < 1e-6);
        app.act(Action::PracticeSpeed(0));
        assert!((speed() - 1.0).abs() < 1e-6);

        for _ in 0..10 { app.act(Action::PracticeKey(-1)); }
        assert_eq!(semitones(), -6);
        for _ in 0..20 { app.act(Action::PracticeKey(1)); }
        assert_eq!(semitones(), 6);
        app.act(Action::PracticeKey(0));
        assert_eq!(semitones(), 0);
        assert_eq!(key_label(0), "0 st");
        assert_eq!(key_label(2), "+2 st");
        assert_eq!(key_label(-3), "-3 st");

        let mut c = Canvas::new(1710, 1011, 1.0).unwrap();
        // Neutral with no choice from the function search: no controls. Moving speed shows them.
        app.paint(&mut c, None);
        assert!(!practice_hits(&app));
        app.act(Action::PracticeSpeed(-1));
        app.paint(&mut c, None);
        assert!(practice_hits(&app));
        app.act(Action::PracticeSpeed(0));
        app.paint(&mut c, None);
        assert!(!practice_hits(&app));
        // The function search's switch remembers the controls when speed and key return to neutral.
        app.act(Action::PracticeShow);
        assert!(controls_enabled());
        app.paint(&mut c, None);
        assert!(practice_hits(&app));
        app.act(Action::PracticeShow);
        assert!(!controls_enabled());
        app.paint(&mut c, None);
        assert!(!practice_hits(&app));
        show_controls(false);
        switch().reset();
    }

    #[test]
    fn new_users_bar_hides_practice_controls_until_split_song() {
        show_controls(false);
        switch().reset();
        let mut app = App::new(None);
        app.set_design(os_theme::design::Design::Lemon, false);
        app.start_no_tracks();
        let mut c = Canvas::new(1710, 1011, 1.0).unwrap();
        app.paint(&mut c, None);
        assert!(!practice_hits(&app), "a new user sees no practice controls");
        let play = app.hits.iter().find(|h| h.action == Action::Play && h.rect.y < 82.0).expect("the transport's play key").rect;
        assert_eq!(play.x, 516.0, "the transport stands where it stood before 98372c7c");

        let list = crate::command_search::index(&mut app);
        let entry = list.iter().find(|f| f.label == Language::current().text("Practice speed and key")).expect("the function search lists it");
        assert!(matches!(&entry.cmd, crate::playlist::Cmd::Press(a) if **a == Action::PracticeShow));

        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("Song.wav");
        let rate = 44100u32;
        let samples: Vec<f32> = (0..rate as usize / 4).map(|i| (i as f32 * std::f32::consts::TAU * 440.0 / rate as f32).sin() * 0.2).collect();
        let sample = tesla::sample::Sample::from_channels(rate, vec![samples], tesla::sample::Format::Float32);
        std::fs::write(&wav, tesla::wav::write(&sample, tesla::wav::Depth::Own)).unwrap();
        crate::new_tracks::split_song(&mut app, wav);
        assert!(controls_shown());
        app.paint(&mut c, None);
        assert!(practice_hits(&app), "Split song shows the practice controls");
        show_controls(false);
        switch().reset();
    }
}
