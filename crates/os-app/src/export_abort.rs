// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Aborting a running export: the progress panel's Abort button and Escape stop it at its next block; what was rendered
//! stays in the file under the name it was given, as FL keeps an aborted render's file (spec: audio/export.md §1d).

use os_ui::{kit, Canvas, Font, Rect};

use crate::app::App;

/// The Abort button, at the top right of the progress panel (`loading::panel_rect`).
pub fn button_rect(screen: (f32, f32)) -> Rect {
    let r = crate::loading::panel_rect(screen);
    Rect::new(r.right() - 16.0 - 72.0, r.y + 8.0, 72.0, 24.0)
}

/// The button, over the export's progress panel.
pub fn paint(c: &mut Canvas, t: &os_theme::Palette, hover: bool) {
    let r = button_rect(c.size());
    kit::button(c, t, r, kit::State { hover, ..kit::State::NORMAL });
    c.text_center(Font::new(14), r, t.text, "Abort");
}

impl App {
    /// A press while the window takes no input (`App::loading`): Escape, or a click on the Abort button, aborts a
    /// running export. True when it did.
    pub fn loading_press(&mut self, escape: bool) -> bool {
        if self.state.session.export.is_none() {
            return false;
        }
        let (x, y) = self.mouse;
        if !escape && !button_rect(self.state.screen).contains(x, y) {
            return false;
        }
        self.export_cancel.store(true, std::sync::atomic::Ordering::Release);
        self.state.message = Some("Aborting the render...".into());
        self.invalidate();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Escape and the Abort button abort only while an export runs; a click elsewhere does nothing.
    #[test]
    fn escape_and_the_button_abort_an_export() {
        let mut app = App::new(None);
        app.state.screen = (1280.0, 800.0);
        assert!(!app.loading_press(true), "nothing runs");
        app.state.session.export = Some(("x.wav".into(), 0.5));
        app.mouse = (5.0, 5.0);
        assert!(!app.loading_press(false), "not on the button");
        let b = button_rect(app.state.screen);
        app.mouse = (b.cx(), b.cy());
        assert!(app.loading_press(false));
        assert!(app.loading_press(true));
        app.state.session.export = None;
    }

    #[test]
    fn escape_cancels_a_running_export_without_writing_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None);
        app.state.session.project = crate::locked::Locked::new(crate::app::test_project());
        app.state.tempo = 20.;
        let bar = app.state.project.bar_ticks();
        crate::playlist::arr_mut(&mut app.state).clips.push(os_model::Clip::new(bar * 400, bar, 0, os_model::ClipSource::Pattern(1)));
        let mut job = crate::pattern_render::job(&app.state, dir.path(), "Long");
        job.options.tail = crate::export::Tail::Cut;
        app.start_project_export((*app.state.project).clone(), job, true);
        assert!(app.export.is_some());
        assert!(app.loading_press(true));
        let started = std::time::Instant::now();
        while app.export.is_some() {
            assert!(started.elapsed().as_secs() < 30, "export did not abort");
            app.export_tick();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.state.message.as_deref().is_some_and(|m| m.starts_with(crate::export::ABORTED)), "{:?}", app.state.message);
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none(), "aborted export wrote a file");
    }
}
