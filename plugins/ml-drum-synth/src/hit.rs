// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A stroke on one of the twelve sounds: which key strikes which, what the velocity does, and the small differences
//! from one stroke to the next.

use std::cell::Cell;

use aquila_synths::env::Glide;
use aquila_synths::{Note, Start, Voice};

use crate::drums::{Drum, Rim, Snare};
use crate::metal::{Bell, Metal};
use crate::noises::{Clap, Shaker};

pub const SOUNDS: usize = 12;
pub const NAMES: [&str; SOUNDS] = ["Kick", "Snare", "Clap", "Rim", "Hat", "Open hat", "Low tom", "Mid tom", "High tom", "Cymbal", "Cowbell", "Shaker"];
pub const KICK: usize = 0;
pub const SNARE: usize = 1;
pub const CLAP: usize = 2;
pub const RIM: usize = 3;
pub const HAT: usize = 4;
pub const OPEN: usize = 5;
pub const LOW: usize = 6;
pub const MID: usize = 7;
pub const HIGH: usize = 8;
pub const CYMBAL: usize = 9;
pub const BELL: usize = 10;
pub const SHAKER: usize = 11;
/// A key of each sound, for the pads of the window.
pub const HOME: [u8; SOUNDS] = [36, 38, 39, 37, 42, 46, 41, 45, 48, 49, 56, 70];

/// The sound of a key: where drums usually are, a shaker for a tambourine too. On all others the twelve in order from
/// each C on.
pub const fn sound(key: u8) -> usize {
    match key {
        35 | 36 => KICK,
        37 => RIM,
        38 | 40 => SNARE,
        39 => CLAP,
        41 | 43 => LOW,
        42 | 44 => HAT,
        45 | 47 => MID,
        46 => OPEN,
        48 | 50 => HIGH,
        49 | 51 | 52 | 53 | 55 | 57 | 59 => CYMBAL,
        56 => BELL,
        54 | 69 | 70 | 82 => SHAKER,
        _ => key as usize % SOUNDS,
    }
}

/// Where the knobs of a sound stand.
#[derive(Clone, Copy, Debug, Default)]
pub struct Set { pub hard: bool, pub level: f32, pub tune: f32, pub decay: f32, pub tone: f32, pub snap: f32, pub pan: f32 }

/// What all strokes share, and what they tell the window.
#[derive(Clone, Debug, Default)]
pub struct Patch {
    pub sounds: [Set; SOUNDS],
    pub accent: f32,
    /// The window is open: the wave of each stroke is kept.
    pub watched: bool,
    pub strokes: Cell<u32>,
    /// How loud each sound is just now.
    pub shown: [Cell<f32>; SOUNDS],
}

/// How a circuit is struck. `force`: how much harder than usual, from -0.8 to 0.2.
pub struct Strike<'a> { pub which: usize, pub hard: bool, pub tone: f32, pub snap: f32, pub force: f32, pub note: &'a Note }

/// Where its knobs are for the next moment. `pitch`: how many times its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Knobs { pub pitch: f32, pub decay: f32, pub tone: f32 }

pub trait Circuit {
    /// From silence, whatever it sounded before.
    fn strike(&mut self, by: &Strike);
    fn turn(&mut self, now: &Knobs, frames: usize);
    /// The next sample, and what is more of it at the left than at the right.
    fn next(&mut self) -> [f32; 2];
    fn over(&self) -> bool;
}

/// The velocity that changes nothing.
const USUAL: f32 = 0.8;
/// The seconds in which a knob that has moved is heard to have moved (63 %).
pub const FOLLOWS: f32 = 0.006;
/// What brings the circuits, round and hard, to the levels of a kit.
const GAINS: [[f32; 2]; SOUNDS] = [
    [0.259, 0.215], [0.281, 0.271], [0.621, 0.290], [0.306, 0.250], [0.340, 0.122], [0.236, 0.084],
    [0.187, 0.163], [0.183, 0.161], [0.187, 0.163], [0.169, 0.059], [0.253, 0.128], [0.058, 0.055],
];

/// The wave of a stroke, as low and high as it goes in each of its columns.
#[derive(Clone, Debug)]
pub struct Trace { pub columns: [[f32; 2]; Trace::LEN], at: f32, step: f32 }

impl Trace {
    pub const LEN: usize = 260;
    pub const SECONDS: f32 = 0.52;

    fn new(rate: f32) -> Trace { Trace { columns: [[0.0; 2]; Trace::LEN], at: 0.0, step: Trace::LEN as f32 / (Trace::SECONDS * rate) } }
    fn push(&mut self, x: f32) {
        if let Some(column) = self.columns.get_mut(self.at as usize) {
            *column = [column[0].min(x), column[1].max(x)];
            self.at += self.step;
        }
    }
}

pub struct Hit {
    rate: f32,
    which: usize,
    drum: Drum,
    snare: Snare,
    clap: Clap,
    rim: Rim,
    metal: Metal,
    bell: Bell,
    shaker: Shaker,
    now: Knobs,
    /// Of this stroke alone: its level, and what its pitch, decay and tone are off by.
    own: [f32; 4],
    sides: [Glide; 2],
    fresh: bool,
    shown: f32,
    /// How many strokes came before it.
    pub number: u32,
    pub trace: Trace,
}

impl Voice for Hit {
    type Patch = Patch;

    /// A sound struck again takes its own place, and a closed hat that of the open one.
    fn silences(new: u8, old: u8) -> bool { sound(new) == sound(old) || (sound(new) == HAT && sound(old) == OPEN) }

    fn new(rate: f32) -> Hit {
        Hit {
            rate, which: KICK, drum: Drum::new(rate), snare: Snare::new(rate), clap: Clap::new(rate), rim: Rim::new(rate), metal: Metal::new(rate), bell: Bell::new(rate), shaker: Shaker::new(rate),
            now: Knobs::default(), own: [0.0; 4], sides: [Glide::new(0.0); 2], fresh: true, shown: 0.0, number: 0, trace: Trace::new(rate),
        }
    }

    fn start(&mut self, note: &Note, patch: &Patch, _: Start) {
        let which = sound(note.key);
        let set = &patch.sounds[which];
        let force = patch.accent * (note.velocity - USUAL);
        // A harder stroke is brighter and snaps more.
        let brighter = 0.45 * force + 0.02 * note.chance(5);
        let snap = (set.snap * (1.0 + 1.1 * force + 0.05 * note.chance(1))).clamp(0.0, 1.0);
        let by = Strike { which, hard: set.hard, tone: (set.tone + brighter).clamp(0.0, 1.0), snap, force, note };
        match which {
            KICK | LOW | MID | HIGH => self.drum.strike(&by),
            SNARE => self.snare.strike(&by),
            CLAP => self.clap.strike(&by),
            RIM => self.rim.strike(&by),
            HAT | OPEN | CYMBAL => self.metal.strike(&by),
            BELL => self.bell.strike(&by),
            _ => self.shaker.strike(&by),
        }
        let loud = (note.velocity / USUAL).max(0.01).powf(2.0 * patch.accent) * (1.0 + 0.03 * note.chance(2));
        self.own = [loud * GAINS[which][usize::from(set.hard)], 0.006 * note.chance(3), 1.0 + 0.025 * note.chance(4), brighter];
        (self.which, self.fresh, self.shown) = (which, true, 0.0);
        patch.strokes.set(patch.strokes.get().wrapping_add(1));
        (self.number, self.trace) = (patch.strokes.get(), Trace::new(self.rate));
    }

    /// Drums sound to their end whatever the key does.
    fn stop(&mut self, _: &Note, _: &Patch) {}

    fn render(&mut self, note: &Note, patch: &Patch, left: &mut [f32], right: &mut [f32]) -> bool {
        const PART: usize = 32;
        let set = &patch.sounds[self.which];
        let [loud, off, longer, brighter] = self.own;
        let want = Knobs {
            pitch: ((set.tune + note.pitch - f32::from(note.key) + off).clamp(-48.0, 48.0) / 12.0).exp2(),
            decay: set.decay * longer,
            tone: (set.tone + brighter + note.brightness - 0.5).clamp(0.0, 1.0),
        };
        let sides = [(1.0 - set.pan).min(1.0), (1.0 + set.pan).min(1.0)].map(|side| side * loud * set.level);
        let mut goes_on = true;
        for (left, right) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
            let frames = left.len();
            let seconds = frames as f32 / self.rate;
            if self.fresh { (self.now, self.sides, self.fresh) = (want, sides.map(Glide::new), false); }
            let part = 1.0 - (-seconds / FOLLOWS).exp();
            let now = &mut self.now;
            now.pitch += (want.pitch - now.pitch) * part;
            now.decay += (want.decay - now.decay) * part;
            now.tone += (want.tone - now.tone) * part;
            for (glide, side) in self.sides.iter_mut().zip(sides) { glide.to(glide.now + (side - glide.now) * part, frames); }
            let now = self.now;
            let trace = patch.watched.then_some(&mut self.trace);
            let run = (left, right, &mut self.sides, trace);
            let (more, top) = match self.which {
                KICK | LOW | MID | HIGH => play(&mut self.drum, &now, run),
                SNARE => play(&mut self.snare, &now, run),
                CLAP => play(&mut self.clap, &now, run),
                RIM => play(&mut self.rim, &now, run),
                HAT | OPEN | CYMBAL => play(&mut self.metal, &now, run),
                BELL => play(&mut self.bell, &now, run),
                _ => play(&mut self.shaker, &now, run),
            };
            self.shown = top.max(self.shown * (1.0 - seconds / 0.05).max(0.0));
            goes_on = more;
            if !more { break; }
        }
        let shown = &patch.shown[self.which];
        shown.set(shown.get().max(self.shown));
        goes_on
    }
}

type Run<'a> = (&'a mut [f32], &'a mut [f32], &'a mut [Glide; 2], Option<&'a mut Trace>);

/// Adds a circuit's next frames. Whether it goes on, and how loud it was.
fn play(circuit: &mut impl Circuit, now: &Knobs, (left, right, sides, mut trace): Run) -> (bool, f32) {
    circuit.turn(now, left.len());
    let mut top = 0.0f32;
    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
        let [mid, side] = circuit.next();
        let [a, b] = [(mid + side) * sides[0].next(), (mid - side) * sides[1].next()];
        *l += a;
        *r += b;
        let both = if a.abs() > b.abs() { a } else { b };
        top = top.max(both.abs());
        if let Some(trace) = &mut trace { trace.push(both); }
    }
    (!circuit.over(), top)
}
