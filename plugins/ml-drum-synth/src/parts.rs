// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the circuits are made of: levels that fall, the push that strikes, a swing and a hiss. All of them are exact in
//! time at every rate.

use aquila_synths::filter::{Svf, Tuning};
use aquila_synths::osc::{Noise, sine};

/// Under this a level is nothing: numbers that small make processors slow.
const NOTHING: f64 = 1e-9;

/// A level that falls by the same share in every moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fall { pub level: f64, keep: f64 }

impl Fall {
    pub fn from(level: f32) -> Fall { Fall { level: f64::from(level), keep: 1.0 } }

    /// From now on `times` less in `seconds`.
    pub fn over(&mut self, seconds: f32, times: f32, rate: f32) { self.keep = (-f64::from(times.max(1.0)).ln() / f64::from(seconds.max(1e-5) * rate)).exp(); }

    /// One that is down to 37 % after `seconds`.
    pub fn short(level: f32, seconds: f32, rate: f32) -> Fall { let mut fall = Fall::from(level); fall.over(seconds, std::f32::consts::E, rate); fall }

    pub fn next(&mut self) -> f32 {
        let now = self.level;
        self.level = if now < NOTHING { 0.0 } else { now * self.keep };
        now as f32
    }
}

/// A level that stays up for a moment before it goes: the right half of a bell curve.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gate { level: f64, keep: f64, less: f64 }

impl Gate {
    /// Down to 37 % after `seconds`.
    pub fn new(seconds: f32, rate: f32) -> Gate {
        let each = f64::from(seconds.max(1e-5) * rate).powi(-2);
        Gate { level: 1.0, keep: (-each).exp(), less: (-2.0 * each).exp() }
    }

    pub fn next(&mut self) -> f32 {
        let now = self.level;
        if now < NOTHING { *self = Gate::default(); } else { (self.level, self.keep) = (now * self.keep, self.keep * self.less); }
        now as f32
    }
}

/// A rounded push, up and down again once.
#[derive(Clone, Copy, Debug)]
pub struct Push { at: f32, step: f32 }

impl Push {
    pub fn new(seconds: f32, rate: f32) -> Push { Push { at: 0.0, step: 1.0 / (seconds * rate).max(2.0) } }
    pub fn next(&mut self) -> f32 {
        if self.at >= 1.0 { return 0.0; }
        let v = sine(0.5 * self.at);
        self.at += self.step;
        v * v
    }
}

impl Default for Push { fn default() -> Self { Push { at: 1.0, step: 0.0 } } }

/// Something that swings: a sine that keeps its place however its pitch moves.
#[derive(Clone, Copy, Debug, Default)]
pub struct Swing(f64);

impl Swing {
    pub fn from(place: f32) -> Swing { Swing(f64::from(place)) }
    /// `step`: turns per sample.
    pub fn next(&mut self, step: f32) -> f32 {
        let v = sine(self.0 as f32);
        self.0 += f64::from(step.clamp(0.0, 0.49));
        if self.0 >= 1.0 { self.0 -= 1.0; }
        v
    }
}

/// Noise as strong at every rate, without what lies over all hearing.
#[derive(Clone, Copy, Debug)]
pub struct Hiss { noise: Noise, soft: Svf, tuning: Tuning, gain: f64 }

impl Hiss {
    pub fn new(rate: f32) -> Hiss {
        Hiss { noise: Noise::new(1), soft: Svf::default(), tuning: Tuning::flat(15_000.0, f64::from(rate)), gain: (f64::from(rate) / 96_000.0).sqrt() }
    }
    pub fn seed(&mut self, seed: u32) { (self.noise, self.soft) = (Noise::new(seed), Svf::default()); }
    pub fn next(&mut self) -> f64 { self.soft.low(&self.tuning, f64::from(self.noise.next()) * self.gain) }
}

/// A band-pass, as wide and as loud at every rate.
#[derive(Clone, Copy, Debug)]
pub struct Band { tuning: Tuning, gain: f64 }

impl Band {
    pub fn new(hz: f32, q: f32, rate: f32) -> Band {
        // The nearer a digital filter's band is to the top, the narrower it gets: here it is opened again.
        let turn = (std::f64::consts::TAU * f64::from(hz / rate)).clamp(1e-3, 2.4);
        let q = f64::from(q) * turn.sin() / turn;
        Band { tuning: Tuning::new(f64::from(hz), q, f64::from(rate)), gain: 1.0 / q }
    }
    pub fn run(&self, filter: &mut Svf, x: f64) -> f64 { filter.run(&self.tuning, x)[1] * self.gain }
}
