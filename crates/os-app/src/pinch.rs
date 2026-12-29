// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Trackpad pinch gestures (`WindowEvent::PinchGesture` on macOS).

use os_ui::Rect;
use winit::event::TouchPhase;

use crate::app::{Action, App, Scroll, Win, inline_audio_surface};
use crate::smooth::{Axis, TimeZoom};
use crate::{piano, playlist};

/// Log-scale step equivalent to one zoom notch (1.25x) for step-based editors (Arranger).
const STEP_LN: f64 = 0.22314355131420976; // ln(1.25)

/// Gesture accumulators kept across consecutive `PinchGesture` events of one pinch.
#[derive(Debug, Default)]
pub(crate) struct State {
    pub(crate) row: Option<(Win, f64, f32)>,
    pub(crate) step: f64,
}

impl State {
    fn reset(&mut self) {
        self.row = None;
        self.step = 0.0;
    }
}

/// Accumulates continuous pinch delta for discrete step-based views; returns the signed notch count.
pub(crate) fn take_step(acc: &mut f64, delta: f64) -> i8 {
    if *acc * delta < 0.0 {
        *acc = 0.0;
    }
    *acc += delta;
    let steps = (*acc / STEP_LN).trunc();
    *acc -= steps * STEP_LN;
    steps.clamp(-8.0, 8.0) as i8
}

fn pinch_playlist_time(app: &mut App, factor: f64, x: f32) {
    app.smooth.stop_time_zoom(TimeZoom::Playlist);
    app.smooth.stop_axis(Axis::Bar(Scroll::PlaylistX));
    let gx = f64::from(app.pl_grid().map_or(481.0, |g| g.x));
    let s = &mut app.state;
    let old_w = f64::from(s.playlist_bar_w.max(1e-3));
    let bar = (f64::from(s.playlist_scroll.0) + f64::from(x) - gx) / old_w;
    let limit = f64::from(playlist::zoom_limit(s));
    let new_w = (old_w * factor).clamp(4.0, limit) as f32;
    s.playlist_bar_w = new_w;
    s.playlist_scroll.0 = (bar * f64::from(new_w) - (f64::from(x) - gx)).max(0.0) as f32;
    app.damage_win(Win::Playlist);
}

fn pinch_playlist_rows(app: &mut App, factor: f64, grid: Rect, y: f32) {
    app.smooth.stop_axis(Axis::Bar(Scroll::PlaylistY));
    let current = app.state.playlist.row_h;
    let base = match app.pinch.row {
        Some((Win::Playlist, exact, last)) if (current - last).abs() < 1e-3 => exact,
        _ => f64::from(current),
    };
    let target = (base * factor).clamp(f64::from(playlist::ROW_MIN), f64::from(playlist::ROW_MAX));
    playlist::set_row_h(&mut app.state, grid, y, target as f32);
    app.pinch.row = Some((Win::Playlist, target, app.state.playlist.row_h));
    app.damage_win(Win::Playlist);
}

fn pinch_piano_time(app: &mut App, factor: f64, x: f32) {
    let Some(g) = app.piano_geom() else { return };
    app.smooth.stop_time_zoom(TimeZoom::Piano);
    app.smooth.stop_axis(Axis::Bar(Scroll::PianoX));
    let s = &mut app.state;
    let ppq = f64::from(s.session.project.ppq.max(4));
    let p = &mut s.piano;
    let ppt0 = f64::from(p.px_per_beat.max(1e-3)) / ppq;
    let dx = f64::from(x - g.grid.x);
    let tick = f64::from(p.scroll_x) + dx / ppt0;
    let new_ppb = (f64::from(p.px_per_beat) * factor).clamp(6.0, 1600.0) as f32;
    let ppt1 = f64::from(new_ppb) / ppq;
    p.px_per_beat = new_ppb;
    p.scroll_x = (tick - dx / ppt1).max(0.0) as f32;
    piano::clamp_scroll(s, g.grid.h);
    app.damage_win(Win::PianoRoll);
}

fn pinch_piano_rows(app: &mut App, factor: f64, grid: Rect, y: f32) {
    app.smooth.stop_axis(Axis::Bar(Scroll::PianoY));
    let current = app.state.piano.row_h;
    let base = match app.pinch.row {
        Some((Win::PianoRoll, exact, last)) if (current - last).abs() < 1e-3 => exact,
        _ => f64::from(current),
    };
    let target = (base * factor).clamp(f64::from(piano::MIN_ROW), f64::from(piano::MAX_ROW));
    piano::set_rows(&mut app.state, grid, y, target as f32);
    app.pinch.row = Some((Win::PianoRoll, target, app.state.piano.row_h));
    app.damage_win(Win::PianoRoll);
}

fn pinch_arranger(app: &mut App, delta: f64, x: f32, y: f32) {
    let over_timeline = app.top_hit(x, y).is_some_and(|h| {
        matches!(
            h.action,
            Action::Dlg(crate::dialog::DHit::Arranger(
                crate::arranger::Hit::PickSection(_)
                    | crate::arranger::Hit::Locate(..)
                    | crate::arranger::Hit::Resize(..)
                    | crate::arranger::Hit::ClipEdge(..)
                    | crate::arranger::Hit::PanSong(..)
                    | crate::arranger::Hit::SongZoomEdge { .. }
                    | crate::arranger::Hit::ScrollTo(_)
                    | crate::arranger::Hit::ZoomSong(_)
                    | crate::arranger::Hit::FitSong
                    | crate::arranger::Hit::TimelineArea
                    | crate::arranger::Hit::TimelineSpan(..)
                    | crate::arranger::Hit::ClipLane
                    | crate::arranger::Hit::OverviewPart(..)
                    | crate::arranger::Hit::Chart(
                        crate::arranger::chord_chart::Hit::Span(..)
                            | crate::arranger::chord_chart::Hit::Edge(..)
                            | crate::arranger::chord_chart::Hit::Source(
                                crate::arranger::chord_chart::Source::Block(_)
                            )
                    )
            ))
        )
    });
    if !over_timeline {
        return;
    }
    let dir = take_step(&mut app.pinch.step, delta);
    if dir == 0 {
        return;
    }
    if let Some(tick) = app.arranger_chord_tick(x, y) {
        use crate::arranger::{Hit as H, chord_chart::Hit as C};
        if let Some((a, b)) = app.hits.iter().rev().find_map(|h| match h.action {
            Action::Dlg(crate::dialog::DHit::Arranger(H::Chart(C::Span(a, b)))) if h.rect.contains(x, y) => Some((a, b)),
            _ => None,
        }) {
            crate::arranger::command(app, H::Chart(C::ZoomAt(a, b, tick, dir > 0)));
            return;
        }
    }
    crate::arranger::command(app, crate::arranger::Hit::ZoomSong(dir.signum()));
}

impl App {
    /// Applies a trackpad pinch delta (`ln` scale change, positive spreads / zooms in) at the current pointer.
    pub fn pinch(&mut self, delta: f64, alt: bool, phase: TouchPhase) {
        if phase == TouchPhase::Started {
            self.pinch.reset();
        }
        let finish = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        if !delta.is_finite() || delta == 0.0 {
            if finish {
                self.pinch.reset();
            }
            return;
        }
        if self.state.menu_open.is_some() || self.state.playlist.popup.is_some() {
            if finish {
                self.pinch.reset();
            }
            return;
        }
        let (x, y) = self.mouse;
        let factor = delta.exp();
        let raw = self.top_hit(x, y).map(|h| h.action.clone());
        let arranger_hit = self.arranger_open() && matches!(raw, Some(Action::Dlg(_)));
        if self.modal_open() || arranger_hit {
            if !crate::arranger::note_editor::pinch(self, delta, alt) {
                pinch_arranger(self, delta, x, y);
            }
            if finish {
                self.pinch.reset();
            }
            return;
        }
        // Inline vocal pitch zoom on Option+pinch.
        if alt
            && matches!(raw, Some(Action::Vocal(_)))
            && crate::vocal::navigation::rect(self).is_some_and(|r| r.contains(x, y))
        {
            if self.drag.is_none() {
                let s = if factor.is_finite() { factor as f32 } else { f32::INFINITY };
                crate::vocal::navigation::zoom_y(self, s, y);
                self.invalidate();
            }
            if finish {
                self.pinch.reset();
            }
            return;
        }
        // Inline audio timing waveform amplitude zoom on Option+pinch.
        if alt
            && crate::workspace_visibility::shown("visible_playlist-warp")
            && matches!(raw, Some(Action::Warp(_)))
            && self.state.playlist.warp.as_ref().is_some_and(|f| f.wave.get().contains(x, y))
        {
            if self.drag.is_none()
                && let Some(f) = self.state.playlist.warp.as_mut()
            {
                f.amplitude = (f64::from(f.amplitude) * factor).clamp(0.25, 16.0) as f32;
                self.invalidate();
            }
            if finish {
                self.pinch.reset();
            }
            return;
        }
        let area = raw.map(|a| match a {
            Action::Mix(crate::mixer::MHit::AttachedRecord(row)) => Action::PlHeader(row),
            Action::PitchDraw(crate::piano_pitch::Hit::Note(i) | crate::piano_pitch::Hit::Point(i, _)) => Action::PianoNote(i),
            ref other if inline_audio_surface(other) => Action::PlaylistArea,
            other => other,
        });
        match area {
            Some(Action::Events(crate::events::EvAct::Graph | crate::events::EvAct::Ruler)) => {
                crate::events::zoom_about_f64(&mut self.state, factor, x);
                self.damage_win(Win::Events);
            }
            Some(Action::PianoVerticalZoom) => {
                if let Some(g) = self.piano_geom() {
                    pinch_piano_rows(self, factor, g.grid, g.grid.cy());
                }
            }
            Some(Action::PianoRuler) => pinch_piano_time(self, factor, x),
            Some(Action::PianoGrid | Action::PianoNote(_) | Action::PianoKeys) if alt => {
                if let Some(g) = self.piano_geom() {
                    pinch_piano_rows(self, factor, g.grid, y);
                }
            }
            Some(Action::PianoVelocity) if alt => {}
            Some(Action::PianoGrid | Action::PianoNote(_) | Action::PianoKeys | Action::PianoVelocity) => {
                pinch_piano_time(self, factor, x);
            }
            Some(Action::PlTrackZoom) => {
                if let Some(grid) = self.pl_grid() {
                    pinch_playlist_rows(self, factor, grid, grid.y);
                }
            }
            Some(
                Action::PlaylistArea
                | Action::PlRuler
                | Action::PlMarkers
                | Action::PlRegions
                | Action::PlHeader(_)
                | Action::PlLed(_)
                | Action::PlSolo(_)
                | Action::PlLevel(_)
                | Action::PlPan(_)
                | Action::PlGroupArrow(_),
            ) => {
                if alt {
                    let grid = self.pl_grid().unwrap_or(Rect::new(481.0, 150.0, 1400.0, 800.0));
                    pinch_playlist_rows(self, factor, grid, y);
                } else {
                    pinch_playlist_time(self, factor, x);
                }
            }
            _ => {}
        }
        if finish {
            self.pinch.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Action, Win};
    use crate::knobs::KnobId;
    use crate::piano;
    use crate::playlist;
    use os_ui::Canvas;

    fn painted(view: Option<Win>) -> (App, Canvas) {
        let mut app = App::new(None);
        if let Some(w) = view {
            if !app.state.shown(w) {
                app.act(Action::ToggleWin(w));
            }
            app.state.raise(w);
        }
        let mut c = Canvas::new(1920, 1080, 1.0).expect("canvas");
        app.paint(&mut c, None);
        app.paint(&mut c, None);
        (app, c)
    }

    #[test]
    fn playlist_pinch_zooms_continuously_keeps_pointer_bar_reversible_and_clamps() {
        let (mut app, mut c) = painted(Some(Win::Playlist));
        let grid = app.pl_grid().expect("playlist grid");
        app.state.playlist_bar_w = 120.0;
        app.state.playlist_scroll = (600.0, 100.0);
        app.paint(&mut c, None);
        let x = grid.x + 320.0;
        let y = grid.y + 180.0;
        app.mouse_move(x, y);
        let bar_under = |a: &App| (f64::from(a.state.playlist_scroll.0) + f64::from(x - grid.x)) / f64::from(a.state.playlist_bar_w);
        let bar0 = bar_under(&app);
        let sy0 = app.state.playlist_scroll.1;

        app.pinch(0.03, false, TouchPhase::Started);
        assert!(!app.smooth.running(), "pinch applies immediately without wheel easing");
        let w1 = app.state.playlist_bar_w;
        let want = 120.0 * 0.03_f64.exp() as f32;
        assert!((w1 - want).abs() < 1e-3, "expected continuous zoom {want}, got {w1}");
        assert!((bar_under(&app) - bar0).abs() < 1e-3, "bar under pointer moved");
        assert_eq!(app.state.playlist_scroll.1, sy0, "pinch must not scroll vertically");

        app.pinch(-0.03, false, TouchPhase::Moved);
        assert!((app.state.playlist_bar_w - 120.0).abs() < 1e-3, "reverse pinch should return zoom: {}", app.state.playlist_bar_w);
        assert!((app.state.playlist_scroll.0 - 600.0).abs() < 0.05, "reverse pinch should return scroll: {}", app.state.playlist_scroll.0);

        // Multi-step spread then pinch back returns to start.
        for _ in 0..10 {
            app.pinch(0.05, false, TouchPhase::Moved);
        }
        assert!((bar_under(&app) - bar0).abs() < 1e-3, "bar under pointer drifted over multi-step pinch");
        for _ in 0..10 {
            app.pinch(-0.05, false, TouchPhase::Moved);
        }
        assert!((app.state.playlist_bar_w - 120.0).abs() < 1e-2, "multi-step round trip: {}", app.state.playlist_bar_w);
        assert!((app.state.playlist_scroll.0 - 600.0).abs() < 0.2, "multi-step scroll round trip: {}", app.state.playlist_scroll.0);

        // Limits.
        app.pinch(50.0, false, TouchPhase::Moved);
        assert_eq!(app.state.playlist_bar_w, playlist::zoom_limit(&app.state));
        app.pinch(-100.0, false, TouchPhase::Moved);
        assert_eq!(app.state.playlist_bar_w, 4.0);

        // Non-finite and zero deltas are ignored.
        let keep = (app.state.playlist_bar_w, app.state.playlist_scroll);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0] {
            app.pinch(bad, false, TouchPhase::Moved);
            assert_eq!((app.state.playlist_bar_w, app.state.playlist_scroll), keep, "delta {bad} must be ignored");
        }
        app.pinch(0.0, false, TouchPhase::Ended);
    }

    #[test]
    fn piano_roll_pinch_zooms_continuously_keeps_pointer_tick_reversible_and_clamps() {
        let (mut app, mut c) = painted(Some(Win::PianoRoll));
        let g = app.piano_geom().expect("piano geom");
        app.state.piano.px_per_beat = 80.0;
        app.state.piano.scroll_x = 960.0;
        app.state.piano.scroll_y = 200.0;
        app.paint(&mut c, None);
        let g = app.piano_geom().expect("piano geom");
        let x = g.grid.x + 280.0;
        let y = g.grid.y + 150.0;
        app.mouse_move(x, y);
        let tick_under = |a: &App| f64::from(a.piano_geom().expect("geom").tick_at(x));
        let tick0 = tick_under(&app);
        let sy0 = app.state.piano.scroll_y;

        app.pinch(0.04, false, TouchPhase::Started);
        assert!(!app.smooth.running(), "pinch applies immediately without wheel easing");
        let z1 = app.state.piano.px_per_beat;
        let want = 80.0 * 0.04_f64.exp() as f32;
        assert!((z1 - want).abs() < 1e-3, "expected continuous zoom {want}, got {z1}");
        assert!((tick_under(&app) - tick0).abs() < 0.05, "tick under pointer moved: {} vs {}", tick_under(&app), tick0);
        assert_eq!(app.state.piano.scroll_y, sy0, "pinch must not scroll vertically");

        app.pinch(-0.04, false, TouchPhase::Moved);
        assert!((app.state.piano.px_per_beat - 80.0).abs() < 1e-3);
        assert!((app.state.piano.scroll_x - 960.0).abs() < 0.1);

        // Limits.
        app.pinch(50.0, false, TouchPhase::Moved);
        assert_eq!(app.state.piano.px_per_beat, 1600.0);
        app.pinch(-100.0, false, TouchPhase::Moved);
        assert_eq!(app.state.piano.px_per_beat, 6.0);

        // Non-finite deltas ignored.
        let keep = (app.state.piano.px_per_beat, app.state.piano.scroll_x);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0] {
            app.pinch(bad, false, TouchPhase::Moved);
            assert_eq!((app.state.piano.px_per_beat, app.state.piano.scroll_x), keep);
        }

        // Ruler pinch also zooms time.
        let ruler = app.hits.iter().find(|h| h.action == Action::PianoRuler).expect("ruler").rect;
        app.state.piano.px_per_beat = 80.0;
        app.mouse_move(ruler.cx(), ruler.cy());
        app.pinch(0.1, false, TouchPhase::Started);
        assert!(app.state.piano.px_per_beat > 80.0, "pinch over PianoRuler must zoom time");
    }

    #[test]
    fn option_pinch_resizes_rows_smoothly_in_playlist_and_piano_roll() {
        // Playlist rows: tiny increments accumulate smoothly across 2 px steps.
        let (mut app, mut c) = painted(Some(Win::Playlist));
        let grid = app.pl_grid().expect("playlist grid");
        app.state.playlist.row_h = 40.0;
        app.state.playlist_bar_w = 120.0;
        app.state.playlist_scroll = (240.0, 80.0);
        app.paint(&mut c, None);
        app.mouse_move(grid.x + 200.0, grid.y + 120.0);
        let bw0 = app.state.playlist_bar_w;
        let sx0 = app.state.playlist_scroll.0;
        for i in 0..10 {
            app.pinch(0.015, true, if i == 0 { TouchPhase::Started } else { TouchPhase::Moved });
        }
        assert!(app.state.playlist.row_h > 44.0, "tiny Option+pinch steps must accumulate: {}", app.state.playlist.row_h);
        assert_eq!((app.state.playlist_bar_w, app.state.playlist_scroll.0), (bw0, sx0), "Option+pinch must not zoom/scroll time");
        for _ in 0..10 {
            app.pinch(-0.015, true, TouchPhase::Moved);
        }
        assert_eq!(app.state.playlist.row_h, 40.0, "reverse Option+pinch returns row_h");
        app.pinch(50.0, true, TouchPhase::Moved);
        assert_eq!(app.state.playlist.row_h, playlist::ROW_MAX);
        app.pinch(-100.0, true, TouchPhase::Moved);
        assert_eq!(app.state.playlist.row_h, playlist::ROW_MIN);
        app.pinch(0.0, true, TouchPhase::Ended);

        // Piano Roll rows: also over a note (must NOT edit note velocity!).
        let (mut app, mut c) = painted(Some(Win::PianoRoll));
        let ch_i = app.state.selected_channel;
        let ch_idx = app.state.session.project.channels[ch_i].index;
        let ppq = u32::from(app.state.session.project.ppq.max(4));
        piano::pattern_mut(&mut app.state).notes.push(os_model::Note {
            notation: Default::default(),
            drive: 0,
            expression: 0,
            position: 0,
            length: ppq,
            channel: ch_idx,
            key: 60,
            fine_pitch: 120,
            release: 64,
            pan: 64,
            velocity: 90,
            mod_x: 128,
            mod_y: 128,
            flags: 0x4000,
            group: 0,
            unk14: 0,
            repeat: 0,
            id: Default::default(),
        });
        app.state.piano.dirty = true;
        app.state.piano.row_h = 16.0;
        app.paint(&mut c, None);
        let note_rect = app.hits.iter().rev().find(|h| matches!(h.action, Action::PianoNote(_))).expect("note hit").rect;
        app.mouse_move(note_rect.cx(), note_rect.cy());
        let ppb0 = app.state.piano.px_per_beat;
        for i in 0..10 {
            app.pinch(0.02, true, if i == 0 { TouchPhase::Started } else { TouchPhase::Moved });
        }
        assert!(app.state.piano.row_h > 18.0, "Option+pinch over note must resize rows: {}", app.state.piano.row_h);
        assert_eq!(app.state.piano.px_per_beat, ppb0);
        let vel = piano::pattern_mut(&mut app.state).notes[0].velocity;
        assert_eq!(vel, 90, "Option+pinch over note must not change velocity");
        for _ in 0..10 {
            app.pinch(-0.02, true, TouchPhase::Moved);
        }
        assert_eq!(app.state.piano.row_h, 16.0);
        app.pinch(50.0, true, TouchPhase::Moved);
        assert_eq!(app.state.piano.row_h, piano::MAX_ROW);
        app.pinch(-100.0, true, TouchPhase::Moved);
        assert_eq!(app.state.piano.row_h, piano::MIN_ROW);
    }

    #[test]
    fn pinch_in_detached_playlist_and_piano_roll_works() {
        let mut app = App::new(None);
        if !app.state.shown(Win::Playlist) {
            app.act(Action::ToggleWin(Win::Playlist));
        }
        app.state.native_detached.push(Win::Playlist);
        app.state.native_view = Some(Win::Playlist);
        let mut c = Canvas::new(1280, 720, 1.0).expect("canvas");
        app.paint(&mut c, None);
        app.paint(&mut c, None);
        let grid = app.pl_grid().expect("detached playlist grid");
        app.state.playlist_bar_w = 100.0;
        app.mouse_move(grid.cx(), grid.cy());
        app.pinch(0.1, false, TouchPhase::Started);
        assert!((app.state.playlist_bar_w - 100.0 * 0.1_f64.exp() as f32).abs() < 1e-3);

        if !app.state.shown(Win::PianoRoll) {
            app.act(Action::ToggleWin(Win::PianoRoll));
        }
        app.state.native_detached.push(Win::PianoRoll);
        app.state.native_view = Some(Win::PianoRoll);
        app.paint(&mut c, None);
        app.paint(&mut c, None);
        let pg = app.piano_geom().expect("detached piano grid");
        app.state.piano.px_per_beat = 80.0;
        app.mouse_move(pg.grid.cx(), pg.grid.cy());
        app.pinch(0.1, false, TouchPhase::Started);
        assert!((app.state.piano.px_per_beat - 80.0 * 0.1_f64.exp() as f32).abs() < 1e-3);
    }

    #[test]
    fn pinch_in_events_editor_zooms_continuously_around_pointer() {
        let mut app = App::new(None);
        assert!(crate::events::open(&mut app.state, os_model::target::channel(0, 0), "Kick - Volume", 0.5, None));
        app.state.raise(Win::Events);
        let mut c = Canvas::new(1920, 1080, 1.0).expect("canvas");
        app.paint(&mut c, None);
        let g = crate::views::events::graph(&app.state);
        app.state.events.px_per_beat = 48.0;
        app.state.events.scroll = 192.0;
        let x = g.x + 220.0;
        app.mouse_move(x, g.cy());
        let tick0 = crate::views::events::tick_at(&app.state, x);

        app.pinch(0.05, false, TouchPhase::Started);
        let want = 48.0 * 0.05_f64.exp() as f32;
        assert!((app.state.events.px_per_beat - want).abs() < 1e-3, "got {}", app.state.events.px_per_beat);
        assert!((crate::views::events::tick_at(&app.state, x) - tick0).abs() < 1e-2);
        app.pinch(-0.05, false, TouchPhase::Moved);
        assert!((app.state.events.px_per_beat - 48.0).abs() < 1e-3);
        app.pinch(50.0, false, TouchPhase::Moved);
        assert_eq!(app.state.events.px_per_beat, crate::events::ZOOM.1);
        app.pinch(-100.0, false, TouchPhase::Moved);
        assert_eq!(app.state.events.px_per_beat, crate::events::ZOOM.0);
        let keep = app.state.events.px_per_beat;
        app.pinch(f64::NAN, false, TouchPhase::Moved);
        assert_eq!(app.state.events.px_per_beat, keep);
    }

    #[test]
    fn pinch_ignores_knobs_faders_mixer_browser_and_menus() {
        let (mut app, mut c) = painted(Some(Win::Mixer));
        app.state.mixer_scroll = 50.0;
        app.state.browser_scroll = 40.0;
        let pl0 = (app.state.playlist_bar_w, app.state.playlist_scroll);
        app.paint(&mut c, None);

        // Mixer fader.
        let fader = app.hits.iter().rev().find(|h| matches!(h.action, Action::Fader(_))).expect("fader").rect;
        let Action::Fader(track) = app.top_hit(fader.cx(), fader.cy()).expect("hit").action else { panic!("fader hit") };
        let level0 = app.state.session.project.mixer.iter().find(|m| m.index == track).and_then(|m| m.volume);
        app.mouse_move(fader.cx(), fader.cy());
        app.pinch(0.4, false, TouchPhase::Started);
        app.pinch(0.4, true, TouchPhase::Moved);
        assert_eq!(app.state.session.project.mixer.iter().find(|m| m.index == track).and_then(|m| m.volume), level0, "pinch must not move fader");
        assert_eq!(app.state.mixer_scroll, 50.0, "pinch must not scroll mixer");

        // Channel Rack knob.
        app.state.raise(Win::ChannelRack);
        app.paint(&mut c, None);
        let knob = app.hits.iter().rev().find(|h| matches!(h.action, Action::Knob(KnobId::ChanVol(0)))).expect("knob").rect;
        let kv0 = app.state.knob(KnobId::ChanVol(0));
        app.mouse_move(knob.cx(), knob.cy());
        app.pinch(0.4, false, TouchPhase::Started);
        app.pinch(0.4, true, TouchPhase::Moved);
        assert_eq!(app.state.knob(KnobId::ChanVol(0)), kv0, "pinch must not turn knob");

        // Browser list.
        if let Some(br) = app.hits.iter().rev().find(|h| h.action == Action::BrowserList).map(|h| h.rect) {
            app.mouse_move(br.cx(), br.cy());
            app.pinch(0.4, false, TouchPhase::Started);
            assert_eq!(app.state.browser_scroll, 40.0, "pinch must not scroll browser");
        }
        assert_eq!((app.state.playlist_bar_w, app.state.playlist_scroll), pl0);
    }

    #[test]
    fn windows_ctrl_wheel_pinch_zooms_playlist_piano_roll_and_events() {
        // Playlist fractional Ctrl+wheel.
        let (mut app, mut c) = painted(Some(Win::Playlist));
        let grid = app.pl_grid().expect("playlist grid");
        app.state.playlist_bar_w = 100.0;
        app.state.playlist_scroll = (400.0, 0.0);
        app.paint(&mut c, None);
        let x = grid.x + 250.0;
        app.mouse_move(x, grid.cy());
        let bar0 = (app.state.playlist_scroll.0 + x - grid.x) / app.state.playlist_bar_w;
        app.wheel(0.0, 0.25, false, true);
        app.ease_to_end();
        assert!(app.state.playlist_bar_w > 100.0, "Windows Ctrl+wheel zooms Playlist");
        assert!(((app.state.playlist_scroll.0 + x - grid.x) / app.state.playlist_bar_w - bar0).abs() < 1e-2);
        app.wheel(0.0, -0.25, false, true);
        app.ease_to_end();
        assert!((app.state.playlist_bar_w - 100.0).abs() < 0.5);

        // Piano Roll ruler fractional Ctrl+wheel (previously only checked Alt!).
        let (mut app, mut c) = painted(Some(Win::PianoRoll));
        let ruler = app.hits.iter().find(|h| h.action == Action::PianoRuler).expect("ruler").rect;
        app.state.piano.px_per_beat = 80.0;
        app.paint(&mut c, None);
        app.mouse_move(ruler.cx(), ruler.cy());
        app.wheel(0.0, 0.5, false, true);
        app.ease_to_end();
        assert!(app.state.piano.px_per_beat > 80.0, "Windows Ctrl+wheel over PianoRuler must zoom");

        // Events editor fractional Ctrl+wheel.
        let mut app = App::new(None);
        assert!(crate::events::open(&mut app.state, os_model::target::channel(0, 0), "Kick - Volume", 0.5, None));
        app.state.raise(Win::Events);
        app.paint(&mut c, None);
        let g = crate::views::events::graph(&app.state);
        app.state.events.px_per_beat = 48.0;
        app.mouse_move(g.cx(), g.cy());
        app.wheel(0.0, 0.25, false, true);
        assert!(app.state.events.px_per_beat > 48.0);
    }
}
