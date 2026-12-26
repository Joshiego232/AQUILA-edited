// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What is only noise: the clap, a few hands that are not quite together and the room behind them, and the shaker,
//! whose beads fall against its wall one by one (P. R. Cook, "Physically Informed Sonic Modeling (PhISM): Synthesis of
//! Percussive Sounds", Computer Music Journal 21, 1997).

use aquila_fx::shape::{Bend, Shape};
use aquila_synths::filter::{Svf, Tuning};
use aquila_synths::osc::Noise;

use crate::drums::{DOWN, OVER};
use crate::hit::{Circuit, Knobs, Strike};
use crate::parts::{Band, Fall, Hiss};

// ---- Clap -----------------------------------------------------------------------------------------------------------

/// When the hands meet, in seconds.
const HANDS: [[f32; 5]; 2] = [[0.0, 0.0101, 0.0205, 0.0310, f32::MAX], [0.0, 0.0077, 0.0170, 0.0242, 0.0334]];

#[derive(Clone, Debug)]
pub struct Clap {
    rate: f32,
    hard: bool,
    /// Samples since the first hand, and when each one comes.
    at: f32,
    hands: [f32; 5],
    met: usize,
    stroke: Fall,
    short: f32,
    /// The room behind them, and how loud it is against the last hand.
    room: Fall,
    size: f32,
    hiss: [Hiss; 2],
    filters: [Svf; 6],
    own: Band,
    air: [Tuning; 2],
    share: f32,
    even: f64,
    bend: Bend,
}

impl Clap {
    pub fn new(rate: f32) -> Clap {
        Clap {
            rate, hard: false, at: 0.0, hands: [f32::MAX; 5], met: 0, stroke: Fall::default(), short: 0.003, room: Fall::default(), size: 0.0, hiss: [Hiss::new(rate); 2], filters: Default::default(),
            own: Band::new(1000.0, 1.0, rate), air: [Tuning::flat(1000.0, f64::from(rate)); 2], share: 0.0, even: 1.0, bend: Bend::default(),
        }
    }

    fn last(&self) -> usize { if self.hard { 4 } else { 3 } }
}

impl Circuit for Clap {
    fn strike(&mut self, by: &Strike) {
        (self.hard, self.at, self.met) = (by.hard, 0.0, 0);
        self.hands = std::array::from_fn(|k| HANDS[usize::from(by.hard)][k] * (1.0 + 0.05 * by.note.chance(20 + k as u32)) * self.rate);
        // Hands that fall together, or one after the other.
        self.short = 0.0085 * (-1.8 * by.snap).exp();
        self.size = 0.38 - 0.28 * by.snap;
        (self.stroke, self.room) = (Fall::default(), Fall::default());
        for (k, hiss) in self.hiss.iter_mut().enumerate() { hiss.seed(by.note.seed.wrapping_add(77 * k as u32 + 1)); }
        (self.filters, self.bend) = (Default::default(), Bend::default());
    }

    fn turn(&mut self, now: &Knobs, _: usize) {
        let rate = f64::from(self.rate);
        let bright = now.tone;
        // The round ones clap hollow hands, the hard ones flat ones.
        let (hz, narrow, air) = if self.hard { (1500.0, 1.5, 0.30) } else { (1100.0, 1.9, 0.05) };
        self.own = Band::new(hz * now.pitch * (0.5 * (bright - 0.5)).exp2(), narrow - 0.7 * bright, self.rate);
        self.air = [2300.0 * now.pitch.sqrt() * (bright - 0.5).exp2(), 8500.0 * (0.8 * (bright - 0.5)).exp2()].map(|hz: f32| Tuning::flat(f64::from(hz), rate));
        self.share = air + 0.75 * bright.powf(1.6);
        // A higher band is a wider one, and lets more noise through.
        self.even = f64::from(now.pitch).powf(-0.5);
        let last = self.hands[self.last()] / self.rate;
        // The bend takes the tops off the hands, not off the room.
        self.room.over((now.decay - last).max(0.02), 1.5 * DOWN * self.size, self.rate);
    }

    fn next(&mut self) -> [f32; 2] {
        while self.met < 5 && self.at >= self.hands[self.met] {
            let last = self.met == self.last();
            self.stroke = Fall::short(1.0, if !last { self.short } else if self.hard { 0.007 } else { 0.011 }, self.rate);
            if last { self.room.level = f64::from(self.size); }
            self.met += 1;
        }
        self.at += 1.0;
        let room = f64::from(self.room.next());
        let near = f64::from(self.stroke.next()) + room;
        let (hiss, other) = (self.hiss[0].next(), self.hiss[1].next());
        let share = 0.6 * f64::from(self.share);
        let [a, b, c, d, e, f] = &mut self.filters;
        // The same path for the hands and for what the room has at its sides.
        let mut path = |own: &mut Svf, high: &mut Svf, low: &mut Svf, x: f64| (self.own.run(own, x) + low.low(&self.air[1], high.high(&self.air[0], x)) * share) * self.even;
        let mid = 2.6 * path(a, b, c, hiss) * near;
        let mid = if self.hard { self.bend.run(Shape::Crisp, 1.9 * mid) * 0.85 } else { self.bend.run(Shape::Soft, 0.8 * mid) };
        [mid as f32, (2.2 * path(d, e, f, other) * room) as f32]
    }

    fn over(&self) -> bool { self.met > self.last() && self.room.level < OVER }
}

// ---- Shaker ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Shaker {
    rate: f32,
    hard: bool,
    /// How hard the beads are pushed: on the way up, then the fall.
    rise: f32,
    quick: f32,
    push: Fall,
    /// What the beads that have just met the wall still sound.
    beads: f32,
    keep: f32,
    often: f32,
    hiss: Hiss,
    dice: Noise,
    filters: [Svf; 3],
    peaks: [Band; 2],
    cut: Tuning,
}

impl Shaker {
    pub fn new(rate: f32) -> Shaker {
        Shaker {
            rate, hard: false, rise: 0.0, quick: 1.0, push: Fall::default(), beads: 0.0, keep: 0.0, often: 0.0, hiss: Hiss::new(rate), dice: Noise::new(1), filters: Default::default(),
            peaks: [Band::new(1000.0, 1.0, rate); 2], cut: Tuning::flat(1000.0, f64::from(rate)),
        }
    }
}

impl Circuit for Shaker {
    fn strike(&mut self, by: &Strike) {
        (self.hard, self.rise, self.beads) = (by.hard, 0.0, 0.0);
        self.quick = 1.0 / ((0.034 - 0.030 * by.snap.sqrt()) * self.rate).max(1.0);
        self.push = Fall::from(1.0);
        // Many light beads, or fewer heavy ones.
        let (often, long) = if by.hard { (5500.0, 0.0011) } else { (11_000.0, 0.0008) };
        (self.often, self.keep) = (often / self.rate, (-1.0 / (long * self.rate)).exp());
        self.hiss.seed(by.note.seed);
        self.dice = Noise::new(by.note.seed.wrapping_add(99));
        self.filters = Default::default();
    }

    fn turn(&mut self, now: &Knobs, _: usize) {
        // A gourd has one broad peak, a tin two narrow ones.
        let peaks = if self.hard { [(5900.0, 3.4), (10_300.0, 4.5)] } else { [(5700.0, 1.0); 2] };
        self.peaks = peaks.map(|(hz, q)| Band::new(hz * now.pitch * (1.3 * (now.tone - 0.5)).exp2(), q, self.rate));
        self.cut = Tuning::flat(f64::from(2400.0 * (1.2 * now.tone).exp2() * now.pitch.sqrt()), f64::from(self.rate));
        // Fewer beads and slower ones: together they fall faster than either.
        self.push.over(1.45 * (now.decay - 0.8 / (self.quick * self.rate)).max(0.01), DOWN, self.rate);
    }

    fn next(&mut self) -> [f32; 2] {
        self.rise = (self.rise + self.quick).min(1.0);
        let push = self.rise * self.rise * if self.rise < 1.0 { 1.0 } else { self.push.next() };
        let dice = 0.5 + 0.5 * self.dice.next();
        if dice < self.often * (0.12 + push).min(1.0) { self.beads += 0.45 + 0.55 * (dice / self.often).fract(); }
        self.beads *= self.keep;
        if self.beads < 1e-9 { self.beads = 0.0; }
        let x = self.hiss.next() * f64::from(self.beads * push);
        let mut y = self.peaks[0].run(&mut self.filters[0], x);
        if self.hard { y = 1.5 * y + 1.8 * self.peaks[1].run(&mut self.filters[1], x); }
        [self.filters[2].high(&self.cut, y) as f32, 0.0]
    }

    fn over(&self) -> bool { self.push.level < OVER }
}
