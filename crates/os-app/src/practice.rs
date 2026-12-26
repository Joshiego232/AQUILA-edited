// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Live practice speed (0.50x–1.00x, pitch kept) and key change (-6..+6 semitones) shared with playback engines.

use std::sync::{Arc, OnceLock};

use os_engine::practice::Switch;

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
    use os_ui::Canvas;

    #[test]
    fn practice_speed_and_key_step_clamp_reset_and_show_in_studio_bar() {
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

        let mut c = Canvas::new(1710, 1011, 1.0).unwrap();
        app.paint(&mut c, None);
        assert!(app.hits.iter().any(|h| h.action == Action::PracticeSpeed(-1)));
        assert!(app.hits.iter().any(|h| h.action == Action::PracticeKey(1)));
    }
}
