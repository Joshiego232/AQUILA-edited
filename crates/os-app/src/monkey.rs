// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A monkey at the controls: clicks, drags, keys and wheel turns at random in the whole program with a song in it.
//! Whatever it does, nothing may panic, a step undone and done again must give the song back, and the song must save
//! and reopen the same. A failure names its seed and what was done last.
//!
//! It can press anything, a web page's button included, so it runs only when asked, on a profile of its own and best in
//! a sandbox without network:
//!
//! `AQUILA_MONKEY=<first seed>,<seeds>,<steps> cargo test -p os-app --lib monkey -- --ignored --nocapture`

use os_ui::Canvas;
use winit::keyboard::{Key, NamedKey, SmolStr};

use crate::app::App;

/// xorshift64*: the same walk for the same seed on every computer.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng { Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1) }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }

    fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T { &of[self.below(of.len())] }

    fn within(&mut self, from: f32, to: f32) -> f32 { from + (to - from) * (self.next() >> 40) as f32 / (1u64 << 24) as f32 }
}

const SIZES: [(u32, u32); 5] = [(1440, 900), (1710, 1011), (1100, 700), (900, 560), (2200, 1300)];

const NAMED: [NamedKey; 16] = [
    NamedKey::Space, NamedKey::Enter, NamedKey::Escape, NamedKey::Delete, NamedKey::Backspace, NamedKey::Tab, NamedKey::ArrowLeft,
    NamedKey::ArrowRight, NamedKey::ArrowUp, NamedKey::ArrowDown, NamedKey::Home, NamedKey::End, NamedKey::PageUp, NamedKey::PageDown,
    NamedKey::F5, NamedKey::F9,
];

struct Walk {
    app: App,
    canvas: Canvas,
    rng: Rng,
    /// What was done, the latest last.
    done: Vec<String>,
}

impl Walk {
    fn new(seed: u64, wav: &std::path::Path) -> Walk {
        let mut rng = Rng::new(seed);
        let mut app = App::new(None);
        app.plugins = crate::plugins::Plugins::builtins();
        // Mostly the look that AQUILA opens with, in one window; the other one now and then.
        let studio = rng.below(5) > 0;
        crate::prefs::set_check(&crate::dock::ONE_WINDOW, studio);
        app.set_design(if studio { os_theme::design::Design::Lemon } else { os_theme::design::Design::Citrus }, false);
        if rng.below(6) > 0 { crate::readme_shots::fill(&mut app, wav); } else { app.start_no_tracks(); }
        let (w, h) = SIZES[0];
        let mut walk = Walk { app, canvas: Canvas::new(w, h, 1.0).unwrap(), rng, done: Vec::new() };
        walk.settle();
        walk
    }

    fn settle(&mut self) {
        self.app.tick();
        self.app.plugin_tick();
        self.app.paint(&mut self.canvas, None);
        // A box that waits for an answer takes the clicks: it has to be seen.
        assert!(!self.app.modal_open() || self.app.hits.iter().any(|h| matches!(h.action, crate::app::Action::Dlg(_))), "a box waits unseen");
    }

    fn note(&mut self, what: String) {
        if std::env::var_os("AQUILA_MONKEY_ALOUD").is_some() { eprintln!("{what}"); }
        self.done.push(what);
    }

    /// A place to press: mostly on a control, what lies on top there told with it.
    fn place(&mut self) -> (f32, f32, String) {
        let (sw, sh) = self.app.state.screen;
        let (x, y) = if self.app.hits.is_empty() || self.rng.below(12) == 0 {
            (self.rng.within(0.0, sw), self.rng.within(0.0, sh))
        } else {
            let r = self.app.hits[self.rng.below(self.app.hits.len())].rect;
            (self.rng.within(r.x, r.right()), self.rng.within(r.y, r.bottom()))
        };
        let what = self.app.top_hit(x, y).map_or_else(|| "nothing".into(), |h| format!("{:?}", h.action));
        (x, y, what.chars().take(110).collect())
    }

    fn step(&mut self) {
        match self.rng.below(100) {
            0..=54 => {
                let (x, y, what) = self.place();
                self.note(format!("click {x:.0} {y:.0} on {what}"));
                self.app.mouse_move(x, y);
                self.app.mouse_down();
                self.app.mouse_up();
            }
            55..=64 => {
                let (x, y, what) = self.place();
                self.note(format!("right click {x:.0} {y:.0} on {what}"));
                self.app.mouse_move(x, y);
                self.app.mouse_down_right();
                self.app.mouse_up();
            }
            65..=78 => {
                let (x, y, what) = self.place();
                let (sw, sh) = self.app.state.screen;
                let (tx, ty) = if self.rng.below(3) > 0 {
                    (x + self.rng.within(-160.0, 160.0), y + self.rng.within(-90.0, 90.0))
                } else {
                    (self.rng.within(-20.0, sw + 20.0), self.rng.within(-20.0, sh + 20.0))
                };
                self.note(format!("drag {x:.0} {y:.0} to {tx:.0} {ty:.0} from {what}"));
                self.app.mouse_move(x, y);
                self.app.mouse_down();
                for k in 1..=4 {
                    let k = k as f32 / 4.0;
                    self.app.mouse_move(x + (tx - x) * k, y + (ty - y) * k);
                    if self.rng.below(3) == 0 { self.settle(); }
                }
                self.app.mouse_up();
            }
            79..=84 => {
                let (x, y, what) = self.place();
                let turn = *self.rng.one(&[-3.0, -1.0, 1.0, 3.0]);
                let (shift, ctrl) = (self.rng.below(4) == 0, self.rng.below(4) == 0);
                self.note(format!("wheel {turn} at {x:.0} {y:.0} shift {shift} ctrl {ctrl} on {what}"));
                self.app.mouse_move(x, y);
                self.app.wheel(0.0, turn, shift, ctrl);
            }
            85..=91 => {
                let key = *self.rng.one(&NAMED);
                let ctrl = self.rng.below(6) == 0;
                self.app.shift = self.rng.below(6) == 0;
                self.note(format!("key {key:?} shift {} ctrl {ctrl}", self.app.shift));
                self.app.key(&Key::Named(key), ctrl, false);
                self.app.shift = false;
            }
            92..=97 => {
                let c = *self.rng.one(&["z", "y", "c", "v", "x", "d", "b", "a", "g", "l", "u", "m", "e", "1", "7", "+", "-"]);
                let ctrl = self.rng.below(3) > 0;
                self.app.shift = self.rng.below(5) == 0;
                self.note(format!("letter {c} shift {} ctrl {ctrl}", self.app.shift));
                self.app.key(&Key::Character(SmolStr::new(c)), ctrl, false);
                self.app.shift = false;
            }
            _ => {
                let (w, h) = *self.rng.one(&SIZES);
                self.note(format!("window {w} x {h}"));
                self.canvas = Canvas::new(w, h, 1.0).unwrap();
                self.app.invalidate();
            }
        }
        self.settle();
    }

    /// One step back and forth again gives the song back.
    fn undo_holds(&mut self) {
        if self.app.modal_open() || self.app.state.session.history.done() == 0 || self.app.transport.playing() { return; }
        let song = self.app.state.session.project.clone();
        let steps = self.app.state.session.history.done();
        let Some(what) = crate::history::undo(&mut self.app.state) else { return };
        crate::history::redo(&mut self.app.state);
        if self.app.state.session.history.done() != steps { return; }
        if let Some(where_) = different(&song, &self.app.state.session.project) {
            panic!("undo and redo of {what:?} changed the song: {where_}");
        }
    }

    /// The song is written, and what is read back is what was written.
    fn saves(&mut self, dir: &std::path::Path) {
        if self.app.modal_open() { return; }
        let path = dir.join("monkey.lmn");
        let mut written = None;
        match self.app.save_copy_with(path.clone(), &mut |song| written = Some(song.clone())) {
            None => return,
            Some(result) => result.unwrap_or_else(|e| panic!("does not save: {e}")),
        }
        let file = os_flp::FlpFile::parse(&std::fs::read(&path).unwrap()).unwrap_or_else(|e| panic!("is not a project: {e:?}"));
        let mut again = App::new(None);
        *again.state.session.project = os_flp::project::load(&file).unwrap_or_else(|e| panic!("does not open again: {e:?}"));
        // Colours, names and icons of the slots, places in the room: they stand in a part of AQUILA's own.
        os_session::lemon_state::apply_session(&mut again.state.session, &file);
        let back = again.state.session.project.clone();
        if let Some(where_) = lost(written.unwrap(), &back) { panic!("saved and opened: {where_}"); }
    }
}

/// A song as its file has it: notes, clips and points by their place in time, curves by their channel, no pattern with
/// nothing in it, and what is left open as it is then taken.
fn in_the_files_order(mut song: os_model::Project) -> os_model::Project {
    song.main_volume.get_or_insert(12800);
    // Performance mode stands behind the arrangement shown, which is the first one until another is chosen.
    if song.performance.is_some() { song.current_arrangement = song.current_arrangement.or(song.arrangements.first().map(|a| a.number)); }
    let unsorted = song.unsorted_group();
    for ch in &mut song.channels { ch.rack.group = ch.rack.group.filter(|g| *g != unsorted); }
    song.patterns.retain(|p| os_model::Pattern { number: 0, id: p.id, ..p.clone() } != os_model::Pattern { number: 0, ..Default::default() });
    song.patterns.sort_by_key(|p| p.number);
    for pattern in &mut song.patterns {
        pattern.notes.sort_by_key(|n| n.position);
        pattern.controls.sort_by_key(|c| c.position);
    }
    for arrangement in &mut song.arrangements { arrangement.clips.sort_by_key(|c| c.position); }
    song.automations.sort_by_key(|a| a.channel);
    song
}

/// A song with an expression of its own for each note that has one, in the notes' order, and none that no note uses: a
/// file has them that way, so one left over by a deleted note is no loss.
fn an_expression_a_note(mut song: os_model::Project) -> os_model::Project {
    let had = std::mem::take(&mut song.mpe);
    song.mpe.channels = had.channels.clone();
    for note in song.patterns.iter_mut().flat_map(|p| &mut p.notes) {
        note.expression = had.get(note.expression).map_or(0, |e| song.mpe.add(e.clone()));
    }
    song
}

/// What of a written song is not in the one read back from its file.
fn lost(written: os_model::Project, back: &os_model::Project) -> Option<String> {
    different(&an_expression_a_note(in_the_files_order(written)), &an_expression_a_note(back.clone()))
}

/// Where two songs differ, in a few words: each kind of difference once.
fn different(a: &os_model::Project, b: &os_model::Project) -> Option<String> {
    use serde_json::Value::{self, Array, Null, Object};
    if a == b { return None; }
    fn at(a: &Value, b: &Value, path: &str, found: &mut Vec<(String, String)>) {
        match (a, b) {
            (Object(x), Object(y)) => for (k, v) in x {
                // Who a thing is, given anew each time a song opens; the record it was read from; the program that saved
                // it; a colour that is the usual one; what is armed, which no song keeps.
                if k == "id" && v.is_number() || ["raw", "saved_by", "stored_color", "armed"].contains(&k.as_str()) { continue; }
                at(v, y.get(k).unwrap_or(&Null), &format!("{path}.{k}"), found);
            },
            (Array(x), Array(y)) if x.len() == y.len() => x.iter().zip(y).for_each(|(x, y)| at(x, y, &format!("{path}[]"), found)),
            _ if a == b => {}
            // Levels are kept in whole steps.
            _ if a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| (a - b).abs() < 1e-4 + a.abs() * 1e-7) => {}
            _ if found.iter().any(|(p, _)| p == path) => {}
            (Array(x), Array(y)) => found.push((path.into(), format!("{} and {} long", x.len(), y.len()))),
            _ => found.push((path.into(), format!("{} became {}", short(a), short(b)))),
        }
    }
    fn short(v: &Value) -> String { v.to_string().chars().take(60).collect() }
    let mut found = Vec::new();
    at(&serde_json::to_value(a).unwrap(), &serde_json::to_value(b).unwrap(), "", &mut found);
    (!found.is_empty()).then(|| found.into_iter().map(|(path, what)| format!("{path}: {what}")).collect::<Vec<_>>().join("; "))
}

#[test]
#[ignore = "presses anything at random: AQUILA_MONKEY=<first seed>,<seeds>,<steps>, in a sandbox"]
fn monkey() {
    let ask = std::env::var("AQUILA_MONKEY").unwrap_or_default();
    let mut ask = ask.split(',').map(|n| n.trim().parse::<u64>().ok());
    let mut next = |or: u64| ask.next().flatten().unwrap_or(or);
    let (first, seeds, steps) = (next(1), next(4), next(400));
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("vocal.wav");
    crate::readme_shots::vocal_wav(&wav, 124.0);
    let mut fell = Vec::new();
    for seed in first..first + seeds {
        let walked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut walk = Walk::new(seed, &wav);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                for k in 0..steps {
                    // Its own round on the karaoke stage, and back there whenever it left.
                    if std::env::var_os("AQUILA_MONKEY_STAGE").is_some() && !crate::stage::shown(&walk.app.state) {
                        walk.app.act(crate::app::Action::Stage(crate::stage::Act::Open));
                        walk.settle();
                    }
                    walk.step();
                    if k % 7 == 6 { walk.undo_holds(); }
                    if k % 40 == 39 { walk.saves(dir.path()); }
                }
            }));
            let last = walk.done.len().saturating_sub(10);
            result.map_err(|e| (reason(&*e), walk.done.len(), walk.done.split_off(last)))
        }));
        match walked {
            Ok(Ok(())) => {}
            Ok(Err((why, at, last))) => {
                println!("SEED {seed}, step {at}: {why}\n   {}", last.join("\n   "));
                fell.push(seed);
            }
            Err(e) => {
                println!("SEED {seed} at the beginning or the end: {}", reason(&*e));
                fell.push(seed);
            }
        }
    }
    assert!(fell.is_empty(), "seeds that fell: {fell:?}");
}

/// The rack edited, undone, done again and saved at random, the song from nothing or with channels at first: whatever
/// the order, each save's file holds the song as it is then.
#[test]
fn saves_among_undos_hold_the_song() {
    use os_model::{target, Envelope, Note};
    let dir = tempfile::tempdir().unwrap();
    for seed in 1..=16u64 {
        let mut rng = Rng::new(seed);
        let mut app = App::new(None);
        app.start_no_tracks();
        if seed % 2 == 0 { app.state.session.project.channels = crate::app::test_project().channels; }
        let song = dir.path().join(format!("{seed}.lmn"));
        app.save_to(song.clone());
        let mut done = Vec::new();
        for _ in 0..60 {
            let rows = app.state.project.channels.len();
            let row = rng.below(rows);
            done.push((rng.below(12), row));
            match done.last().unwrap().0 {
                0 | 1 => {
                    // A sampler that sounds like no new one, with a note in a pattern that has a name.
                    let s = &mut app.state;
                    let (tail, number) = (crate::history::Snap::Tail(Box::new(crate::history::Tail::now(s, rows))), 1 + rng.below(3) as u16);
                    let pattern = crate::history::Snap::Patterns { patterns: s.project.patterns.clone(), current: s.pattern };
                    crate::history::record(s, "Add channel", crate::history::Snap::Several(vec![tail, pattern]));
                    let mut ch = crate::app::test_project().channels[0].clone();
                    ch.name = Some(format!("Sampler {}", done.len()));
                    (ch.sound.cutoff, ch.envelopes[Envelope::VOLUME].enabled, ch.sound.sampler_flags) = (rng.below(256) as i32, true, Some(8));
                    crate::rack::push_channel(s, ch);
                    let pattern = crate::patterns::pat_mut(s, number);
                    pattern.name.get_or_insert_with(|| format!("Pattern {number}"));
                    pattern.notes.push(Note::step(rows as u16, 24));
                    s.piano.dirty = true;
                }
                2 | 3 => {
                    let on = if rows > 0 && rng.below(2) == 0 { target::channel(row as u16, target::CHANNEL_VOLUME) } else { target::mixer(1, target::MIXER_VOLUME) };
                    let ch = crate::playlist::create_automation(&mut app.state, on, &format!("Clip {}", done.len()), 0.25);
                    app.state.project.automation_mut(ch).unwrap().points[1].value = rng.below(100) as f64 / 100.0;
                }
                4 if rows > 1 => crate::rack::delete_step(&mut app, &[row]),
                5 if rows > 1 => { app.state.rack.select_only(row); crate::rack::move_selected(&mut app, if row == 0 { 1 } else { -1 }); }
                6 if rows > 0 => crate::rack::clone_rows(&mut app, &[row]),
                7 | 8 => { crate::history::undo(&mut app.state); }
                9 => { crate::history::redo(&mut app.state); }
                _ => {
                    app.save_to(song.clone());
                    let file = os_flp::FlpFile::parse(&std::fs::read(&song).unwrap()).unwrap();
                    let back = os_flp::project::load(&file).unwrap();
                    let mut now = (*app.state.session.project).clone();
                    // What a save adds of its own.
                    (now.info, now.work_time, now.data_folder) = (back.info.clone(), back.work_time, back.data_folder.clone());
                    if let Some(where_) = lost(now, &back) { panic!("seed {seed}: {where_}, after {done:?}"); }
                }
            }
            app.tick();
            app.plugin_tick();
        }
    }
}

/// An expression whose note is gone is not in the file, and that is no loss; one that a note uses has to be there.
#[test]
fn only_an_expression_that_a_note_uses_can_be_lost() {
    use os_model::{mpe::{Curve, Expression}, Note};
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(None);
    app.start_no_tracks();
    app.state.session.project.channels = crate::app::test_project().channels;
    let bent = |pitch_curve| Expression { pitch_curve, ..Default::default() };
    let song = &mut app.state.session.project;
    song.mpe.add(bent(Curve::EaseIn));
    let (early, late) = (song.mpe.add(bent(Curve::Stepped)), song.mpe.add(bent(Curve::Smooth)));
    let notes = [(192, late), (0, 0), (96, early)].map(|(at, expression)| Note { expression, ..Note::step(0, at) });
    crate::patterns::pat_mut(&mut app.state, 1).notes = notes.into();
    let path = dir.path().join("bent.lmn");
    app.save_to(path.clone());
    let back = os_flp::project::load(&os_flp::FlpFile::parse(&std::fs::read(&path).unwrap()).unwrap()).unwrap();
    let mut now = (*app.state.session.project).clone();
    (now.info, now.work_time, now.data_folder) = (back.info.clone(), back.work_time, back.data_folder.clone());
    assert_eq!((now.mpe.expressions.len(), back.mpe.expressions.len()), (3, 2));
    assert_eq!(lost(now.clone(), &back), None);

    let mut without = back.clone();
    without.mpe.expressions.pop();
    assert!(lost(now.clone(), &without).unwrap().contains(".mpe.expressions"));
    let mut swapped = back;
    swapped.mpe.expressions.swap(0, 1);
    assert!(lost(now, &swapped).unwrap().contains("pitch_curve"));
}

fn reason(e: &(dyn std::any::Any + Send)) -> String {
    let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()));
    text.unwrap_or_else(|| "a panic without words".into()).chars().take(1500).collect()
}
