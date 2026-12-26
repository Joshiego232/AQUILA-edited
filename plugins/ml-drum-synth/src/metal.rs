// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Metal: the hats, the cymbal and the cowbell. Square waves that do not fit together go through band-passes, a gate
//! that lets one side through more than the other, and a high-pass (K. J. Werner, J. S. Abel and J. O. Smith on the
//! circuits of an analogue cymbal, ICMC 2014, and cowbell, AES 137). In the hard ones the squares are higher and
//! multiplied two and two: the sums and differences of all their tones lie as close together as those of beaten metal.

use aquila_fx::shape::{Bend, Shape};
use aquila_synths::filter::{Svf, Tuning};
use aquila_synths::osc::{Osc, Wave};

use crate::drums::{DOWN, OVER, Press};
use crate::hit::{CYMBAL, Circuit, Knobs, OPEN, Strike};
use crate::parts::{Band, Fall, Hiss};

/// The six squares, in hertz, and the share of a turn each is up: no two alike.
const SQUARES: [(f32, f32); 6] = [(205.3, 0.47), (304.4, 0.53), (369.6, 0.48), (522.7, 0.52), (540.0, 0.46), (800.0, 0.54)];
/// The band-passes: where they are, and how narrow.
const BANDS: [(f32, f32); 3] = [(3440.0, 1.6), (7100.0, 1.5), (10_200.0, 1.3)];
/// How much higher the squares and the bands of the hard ones are.
const HIGHER: [f32; 2] = [1.9, 1.15];

/// What one ear hears of it.
#[derive(Clone, Debug, Default)]
struct Ear { bands: [Svf; 3], bend: Bend, cut: [Svf; 2] }

#[derive(Clone, Debug)]
pub struct Metal {
    rate: f32,
    which: usize,
    hard: bool,
    osc: [Osc; 6],
    steps: [f32; 6],
    apart: [f32; 6],
    levels: [Fall; 3],
    share: [f32; 3],
    rise: f32,
    quick: f32,
    /// The stroke over what rings: how much louder, for how long, and how loud the ring is then.
    edge: Fall,
    first: (f32, f32),
    ring: f32,
    hiss: Hiss,
    wash: f32,
    ears: [Ear; 2],
    bands: [Band; 3],
    cut: [Tuning; 2],
    into: f32,
    wide: f32,
}

impl Metal {
    pub fn new(rate: f32) -> Metal {
        Metal {
            rate, which: OPEN, hard: false, osc: Default::default(), steps: [0.0; 6], apart: [1.0; 6], levels: Default::default(), share: [0.0; 3], rise: 0.0, quick: 1.0,
            edge: Fall::default(), first: (0.0, 0.0), ring: 1.0, hiss: Hiss::new(rate), wash: 0.0, ears: Default::default(), bands: [Band::new(1000.0, 1.0, rate); 3], cut: [Tuning::flat(1000.0, f64::from(rate)); 2], into: 1.0, wide: 0.0,
        }
    }
}

impl Circuit for Metal {
    fn strike(&mut self, by: &Strike) {
        let snap = by.snap;
        (self.which, self.hard) = (by.which, by.hard);
        // The squares of an analogue machine never stop: where a stroke meets them is chance.
        for (k, osc) in self.osc.iter_mut().enumerate() { osc.reset(0.5 + 0.5 * by.note.chance(20 + k as u32)); }
        self.apart = std::array::from_fn(|k| 1.0 + 0.003 * by.note.chance(30 + k as u32));
        self.levels = [Fall::from(1.0); 3];
        // From a brush to a stick.
        self.rise = 0.0;
        self.quick = 1.0 - (-1.0 / (0.001 * (0.12 + 3.0 * (1.0 - 2.0 * snap).max(0.0).powi(2)) * self.rate)).exp();
        // The stroke itself, over what rings: a moment on a closed hat, longer on what may ring.
        let (most, long) = match by.which { CYMBAL => (4.0, 0.045), OPEN => (3.6, 0.014), _ => (4.2, 0.004) };
        let edge = most * snap.powf(1.6);
        self.edge = Fall::short(edge, long, self.rate);
        self.ring = 1.0 / (1.0 + 0.35 * edge);
        self.first = (0.6 * edge, 30.0 * long);
        self.hiss.seed(by.note.seed);
        self.ears = Default::default();
        (self.wide, self.wash) = if by.which == CYMBAL { (0.5, 0.4) } else { (0.0, 0.3) };
    }

    fn turn(&mut self, now: &Knobs, _: usize) {
        let rate = f64::from(self.rate);
        let bright = now.tone;
        let [higher, up] = if self.hard { HIGHER } else { [1.0; 2] };
        for ((step, (hz, _)), apart) in self.steps.iter_mut().zip(SQUARES).zip(self.apart) { *step = hz * higher * now.pitch * apart / self.rate; }
        let moved = now.pitch.sqrt() * up;
        self.bands = BANDS.map(|(hz, q)| Band::new(hz * moved, q, self.rate));
        let cymbal = self.which == CYMBAL;
        self.share = if cymbal { [1.0 - 0.75 * bright, 0.75, 0.25 + 0.95 * bright] } else { [0.55 * (1.0 - bright).powf(1.5), 1.05 - 0.4 * bright, 0.30 + 0.95 * bright] };
        let long = if cymbal { [1.0, 0.6, 0.8] } else { [1.0, 1.0, 0.85] };
        // What is left of a stroke that began louder is as quiet sooner.
        let less = DOWN / (1.0 + self.first.0 * (self.first.1 / now.decay).min(1.0));
        for (level, long) in self.levels.iter_mut().zip(long) { level.over(now.decay * long, less, self.rate); }
        let cut = if cymbal { 2100.0 * (1.2 * bright).exp2() } else { 4300.0 * (1.0 * bright).exp2() };
        // The hard ones keep some of their middle.
        self.cut = [1.0, if self.hard { 0.4 } else { 1.0 }].map(|share| Tuning::new(f64::from(cut * moved * share), 0.8, rate));
        self.into = if self.hard { 2.4 } else { 1.7 };
    }

    fn next(&mut self) -> [f32; 2] {
        let v: [f32; 6] = std::array::from_fn(|k| self.osc[k].next(Wave::Pulse, self.steps[k], SQUARES[k].1, None).0);
        // Half of them lean to the left, half to the right.
        let (a, b) = if self.hard { (1.4 * (v[0] * v[3] + v[2] * v[5]), 1.4 * v[1] * v[4]) } else { (v[0] + v[2] + v[4], v[1] + v[3] + v[5]) };
        let hiss = if self.hard { self.hiss.next() } else { 0.0 };
        self.rise += (1.0 - self.rise) * self.quick;
        let edge = self.edge.next();
        // Part of it goes into the bend, which makes it brighter, the rest over it.
        let (loud, over) = (f64::from(self.rise * (1.0 + 0.5 * edge) * self.into), self.ring * (1.0 + 0.5 * edge));
        let levels: [f64; 3] = std::array::from_fn(|k| f64::from(self.levels[k].next() * self.share[k]) * loud);
        let ears = if self.wide > 0.0 { 2 } else { 1 };
        let mut out = [0.0; 2];
        for (ear, (out, sign)) in self.ears.iter_mut().zip(out.iter_mut().zip([1.0, -1.0])).take(ears) {
            let x = f64::from((a + b + sign * self.wide * (a - b)) * 0.55) + hiss * f64::from(self.wash + 0.8 * edge);
            let mut y = 0.0;
            for ((filter, band), level) in ear.bands.iter_mut().zip(&self.bands).zip(levels) { y += band.run(filter, x) * level; }
            let y = ear.bend.run(if self.hard { Shape::Crisp } else { Shape::Diode }, y);
            let y = ear.cut[0].high(&self.cut[0], y);
            *out = ear.cut[1].high(&self.cut[1], y) as f32 * over;
        }
        if ears == 1 { [out[0], 0.0] } else { [0.5 * (out[0] + out[1]), 0.5 * (out[0] - out[1])] }
    }

    fn over(&self) -> bool { self.levels[0].level < OVER }
}

// ---- Cowbell --------------------------------------------------------------------------------------------------------

const BELL: [f32; 2] = [540.0, 800.0];
/// A steady peak over the moving one: the sheet's own.
const SHEET: [(f32, f32); 2] = [(2640.0, 3.0), (2900.0, 2.4)];

#[derive(Clone, Debug)]
pub struct Bell {
    rate: f32,
    hard: bool,
    osc: [Osc; 2],
    steps: [f32; 2],
    fast: Fall,
    slow: Fall,
    /// The share of the slow one at the stroke.
    rest: f32,
    rise: f32,
    filters: [Svf; 3],
    peaks: [Band; 2],
    cut: Tuning,
    press: Press,
    fresh: bool,
}

impl Bell {
    pub fn new(rate: f32) -> Bell {
        Bell {
            rate, hard: false, osc: Default::default(), steps: [0.0; 2], fast: Fall::default(), slow: Fall::default(), rest: 1.0, rise: 0.0, filters: Default::default(),
            peaks: [Band::new(1000.0, 1.0, rate); 2], cut: Tuning::flat(430.0, f64::from(rate)), press: Press::default(), fresh: true,
        }
    }
}

impl Circuit for Bell {
    fn strike(&mut self, by: &Strike) {
        (self.hard, self.rise, self.fresh) = (by.hard, 0.0, true);
        for (k, osc) in self.osc.iter_mut().enumerate() { osc.reset(0.5 + 0.5 * by.note.chance(20 + k as u32)); }
        let fast = 0.20 + 0.62 * by.snap;
        self.fast = Fall::short(fast, 0.012, self.rate);
        self.rest = 1.0 - fast;
        self.slow = Fall::from(self.rest);
        self.filters = Default::default();
    }

    fn turn(&mut self, now: &Knobs, frames: usize) {
        for (step, hz) in self.steps.iter_mut().zip(BELL) { *step = hz * now.pitch / self.rate; }
        let into = if self.hard { 2.4 } else { 0.4 };
        if self.fresh { (self.press, self.fresh) = (Press::new(into), false); }
        self.press.to(into, frames);
        self.slow.over(now.decay, DOWN * Press::lifts(into) * self.rest, self.rate);
        let moved = 620.0 * (2.4 * now.tone).exp2() * if self.hard { 1.5 } else { 1.0 };
        let sheet = SHEET[usize::from(self.hard)];
        self.peaks = [(moved, 0.8), sheet].map(|(hz, q)| Band::new(hz * now.pitch, q, self.rate));
    }

    fn next(&mut self) -> [f32; 2] {
        let mut x = 0.0;
        for (osc, step) in self.osc.iter_mut().zip(self.steps) { x += osc.next(Wave::Pulse, step, 0.5, None).0; }
        self.rise += (1.0 - self.rise) * (15_000.0 / self.rate).min(1.0);
        let x = f64::from(0.5 * x * self.rise * (self.fast.next() + self.slow.next()));
        let (own, sheet) = (self.peaks[0].run(&mut self.filters[0], x), self.peaks[1].run(&mut self.filters[1], x));
        if self.hard {
            let y = self.press.next(own + 0.9 * sheet);
            return [self.filters[2].high(&self.cut, f64::from(y)) as f32, 0.0];
        }
        [self.press.next(0.85 * own + 0.18 * sheet), 0.0]
    }

    fn over(&self) -> bool { self.slow.level < OVER }
}
