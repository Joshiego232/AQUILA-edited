// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A string that a rubber tip strikes at its end and holds there for as long as the key is down; yarn takes its sound
//! when it is let go. What the tip gives runs to the bridge and back, turn after turn, in a line as long as one turn, and
//! loses a little of its highs each time (J. O. Smith, "Physical Modeling Using Digital Waveguides", 1992; D. A. Jaffe
//! and J. O. Smith, "Extensions of the Karplus-Strong Plucked-String Algorithm", 1983). Two all-pass filters let the
//! highs run faster, as in stiff steel. Each pickup hears it pass, and once more upside down when it comes back from the
//! bridge (L. Gabrielli, V. Välimäki, H. Penttinen, S. Squartini and S. Bilbao, EURASIP J. Adv. Signal Process. 2013).

use std::f64::consts::{PI, TAU};

use aquila_synths::env::Glide;
use aquila_synths::filter::{Delay, Svf, Tuning};

use crate::sound::{Patch, Push, Shown, TURN, ear};

/// The lowest pitch the line has room for, in Hz.
const LOWEST: f64 = 13.0;
/// The strings' stiffness: harmonic n is off by the root of 1 + STIFF n².
const STIFF: f64 = 4e-5;
/// How far from the bridge the pickups stand at C4, as shares of the string.
const PLACES: [f64; 2] = [0.165, 0.085];
/// What the coils let through, in Hz, and how much they lift there.
const COIL: (f64, f64) = (6200.0, 1.1);

pub struct Wire {
    rate: f64,
    line: Delay,
    /// The stroke, and what the string does when the tip leaves it.
    pushes: [Push; 2],
    /// Foam, ring and what each pickup gives: on their way to their knobs.
    now: [f64; 4],
    /// The turn's length in samples, and what of it the line holds.
    turn: Glide,
    held: Glide,
    weights: [f32; 6],
    whole: usize,
    /// How much a turn leaves, and how dull it gets.
    keep: Glide,
    dull: Glide,
    low: f32,
    /// The all-pass filters: what they turn by, and what they hold.
    stiff: Glide,
    passes: [f32; 2],
    /// The pickups' places, and how much each gives.
    places: [f32; 2],
    pickups: [Glide; 2],
    coil: (Svf, Tuning),
    octave: f64,
    ms: f64,
    fresh: bool,
}

/// The weights of the six samples around a place between two of them (a polynomial through all six).
fn between(part: f32) -> [f32; 6] {
    let x = part + 2.0;
    let d: [f32; 6] = std::array::from_fn(|k| x - k as f32);
    [
        d[1] * d[2] * d[3] * d[4] * d[5] / -120.0, d[0] * d[2] * d[3] * d[4] * d[5] / 24.0, d[0] * d[1] * d[3] * d[4] * d[5] / -12.0,
        d[0] * d[1] * d[2] * d[4] * d[5] / 12.0, d[0] * d[1] * d[2] * d[3] * d[5] / -24.0, d[0] * d[1] * d[2] * d[3] * d[4] / 120.0,
    ]
}

/// One turn as the pickups would hear it from a key of middle strength, for the window.
pub fn sketch(pickups: [f32; 2]) -> [f32; TURN] {
    let pulse = |at: f32| { let late = at.rem_euclid(1.0) * 40.0; late * late * (-late).exp() };
    std::array::from_fn(|k| PLACES.into_iter().zip(pickups).map(|(place, gives)| { let (at, place) = (k as f32 / TURN as f32, place as f32); gives * (pulse(at - 0.5 * (1.0 - place)) - pulse(at - 0.5 * (1.0 + place))) }).sum())
}

impl Wire {
    pub fn new(rate: f64) -> Wire {
        let still = Glide::new(0.0);
        Wire {
            rate, line: Delay::new((rate / LOWEST) as usize), pushes: Default::default(), now: [0.0; 4], turn: still, held: still, weights: [0.0; 6], whole: 3, keep: still, dull: still, low: 0.0,
            stiff: still, passes: [0.0; 2], places: [0.0; 2], pickups: [still; 2], coil: (Svf::default(), Tuning::new(COIL.0, COIL.1, rate)), octave: 0.0, ms: 1.0, fresh: true,
        }
    }

    /// Struck by a tip that stays `ms` on its way up. How loud the string will be heard.
    pub fn strike(&mut self, hz: f64, octave: f64, ms: f64, patch: &Patch) -> f64 {
        self.line.clear();
        (self.low, self.passes, self.coil.0, self.fresh) = (0.0, [0.0; 2], Svf::default(), true);
        (self.octave, self.ms) = (octave, ms);
        // The pickups lie under all strings, of which the high ones are shorter.
        self.places = PLACES.map(|place| (place * (0.35 * (octave - 1.0)).exp2()).min(0.46) as f32);
        self.pushes = [Push::new(ms, 1.0, self.rate), Push::default()];
        let step = TAU * hz / self.rate;
        // Far up a harmonic stands for several: the lowest strings have hundreds.
        let (mut sum, mut n) = (0.0, 1.0);
        while n < 2.0 || n * hz < 12_000.0 {
            let more = 1.0 + (n / 16.0).floor();
            let heard: f64 = self.places.iter().zip(patch.pickups).map(|(at, gives)| gives * (PI * n * f64::from(*at)).sin()).sum();
            let far = (n * hz / COIL.0).powi(2);
            sum += more * (4.0 * hz / self.rate * self.pushes[0].reach(n * step) * heard * ear(n * hz)).powi(2) / ((1.0 - far).powi(2) + far / (COIL.1 * COIL.1));
            n += more;
        }
        (sum / 2.0).sqrt()
    }

    /// The tip leaves the string, which falls back and knocks against the yarn.
    pub fn let_go(&mut self) { self.pushes[1] = Push::new(3.0 * self.ms + 0.6, -0.45, self.rate); }

    /// For the next frames. `felt`: how far the yarn has the string; `part`: how much of its way a moved knob goes.
    pub fn tune(&mut self, hz: f64, patch: &Patch, felt: f64, part: f64, frames: usize) {
        for (v, goal) in self.now.iter_mut().zip([patch.mute, patch.bell, patch.pickups[0], patch.pickups[1]]) { *v = if self.fresh || (goal - *v).abs() < 1e-6 { goal } else { *v + (goal - *v) * part }; }
        let [mute, bell, neck, bridge] = self.now;
        let hz = hz.max(1.02 * LOWEST);
        let step = TAU * hz / self.rate;
        // Seconds to 60 dB less: of the pitch itself, and high up. Foam at the bridge cuts both short.
        let foam = |long: f64, short: f64| long * (short / long).min(1.0).powf(mute);
        let long = foam(7.5 * (-0.55 * (self.octave + 0.5)).exp2() * patch.decay, 0.13);
        let bright = foam((1.5 * (-0.32 * self.octave).exp2() * patch.decay.sqrt() * (1.1 * (bell - 1.0)).exp2()).min(long), 0.035);
        let with = |seconds: f64, yarn: f64| 1.0 / (1.0 / seconds + felt / (patch.release * yarn));
        let (long, bright) = (with(long, 1.0), with(bright, 0.35));
        let top = (3500f64).max(2.5 * hz).min(0.2 * self.rate);
        let left = |seconds: f64| 10f64.powf(-3.0 / (hz * seconds));
        // A one-pole filter that takes just so much more at the top than at the pitch.
        let (more, angle) = ((left(bright) / left(long)).powi(2).min(0.999_999), TAU * top / self.rate);
        let half = 1.0 - more * angle.cos();
        let dull = ((half - (half * half - (1.0 - more).powi(2)).max(0.0).sqrt()) / (1.0 - more)).clamp(0.0, 0.98);
        let through = |angle: f64| (1.0 - dull) / (1.0 - 2.0 * dull * angle.cos() + dull * dull).sqrt();
        let keep = (left(long) / through(step)).min(0.999_995);
        // How late each filter is at the pitch: the line is shorter by that.
        let turn = self.rate / hz;
        let slow = (turn * (0.076 * STIFF * bell.max(0.02).powi(2)).cbrt()).max(1.0);
        let stiff = (1.0 - slow) / (1.0 + slow);
        let late = (dull * step.sin()).atan2(1.0 - dull * step.cos()) / step + 2.0 * (1.0 - 2.0 * (stiff * step.sin()).atan2(1.0 + stiff * step.cos()) / step);
        let held = (turn - late).max(3.0);
        let goals = [turn, held, keep, dull, stiff, neck, bridge];
        let [a, b] = &mut self.pickups;
        for (glide, to) in [&mut self.turn, &mut self.held, &mut self.keep, &mut self.dull, &mut self.stiff, a, b].into_iter().zip(goals) {
            if self.fresh { *glide = Glide::new(to as f32); }
            glide.to(to as f32, frames);
        }
        if self.fresh { self.weigh(); }
        self.fresh = false;
    }

    fn weigh(&mut self) {
        let whole = self.held.now.floor().max(3.0);
        (self.whole, self.weights) = (whole as usize, between((self.held.now - whole).clamp(0.0, 1.0)));
    }

    pub fn next(&mut self) -> f64 {
        let was = self.held.now;
        if self.held.next() != was { self.weigh(); }
        // What came to the end of the line, `held` samples ago.
        let mut x: f32 = self.weights.iter().enumerate().map(|(k, w)| w * self.line.tap(self.whole + k - 3)).sum();
        let (dull, stiff) = (self.dull.next(), self.stiff.next());
        self.low = x + (self.low - x) * dull;
        x = self.low;
        for held in &mut self.passes {
            let y = stiff * x + *held;
            *held = x - stiff * y;
            x = y;
        }
        let x = (self.pushes[0].next() + self.pushes[1].next()) as f32 + self.keep.next() * x;
        self.line.push(if x.abs() < 1e-15 { 0.0 } else { x });
        let turn = self.turn.next();
        let mut heard = 0.0;
        for (k, place) in self.places.into_iter().enumerate() {
            let gives = self.pickups[k].next();
            if gives != 0.0 { heard += gives * (self.passes_by(turn, place, 0.0) - self.passes_by(turn, -place, 0.0)); }
        }
        self.coil.0.low(&self.coil.1, f64::from(heard))
    }

    /// What passed `place` of the way before the bridge (after it, if negative) `ago` samples back. A string's wave needs
    /// up to ten milliseconds to its first pickup, which no player should wait for: they count from there.
    fn passes_by(&self, turn: f32, place: f32, ago: f32) -> f32 { self.line.between(1.0 + 0.5 * turn * (self.places[0] - place) + ago) }

    /// One turn of the sound, and what ran along the string in it.
    pub fn show(&self, shown: &mut Shown, gain: f32) {
        let turn = self.turn.now;
        for (k, (wave, string)) in shown.wave.iter_mut().zip(&mut shown.string).enumerate() {
            let part = k as f32 / TURN as f32;
            // Later by the way to the first pickup, which the sound leaves out: the window shows the whole string.
            let ago = (1.5 - part - 0.5 * self.places[0]).fract() * turn;
            *wave = gain * self.places.iter().zip(&self.pickups).map(|(place, gives)| gives.now * (self.passes_by(turn, *place, ago) - self.passes_by(turn, -place, ago))).sum::<f32>();
            // What runs one way, from which the window draws the string wherever it likes.
            *string = gain * self.line.between((part * turn).max(1.0));
        }
    }
}
