// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! One key: what the hammer strikes, and what the pickup makes of it.
//!
//! A rod or a reed moves almost as a pure sine; over it lie two overtones that are no harmonics and soon die. How strong
//! they are follows from the hammer: a short push reaches far up, a long one hardly over the key's own pitch. All else
//! comes from the pickup. The rod's end passes a magnet, whose flux it changes by 1 / (1 + u²)^1.5, and what is heard is
//! the change in time (T. Shear and M. Wright, NIME 2011; M. Muenster and F. Pfeifle, ISMA 2014; F. Pfeifle, DAFx 2017;
//! L. Gabrielli et al., JASA 2020). The reed swings through a slot in a charged plate, whose capacity is greatest while it
//! is in there; the current that loads the plate leaves out the lows. How that capacity falls off, how far the reeds swing
//! and how long they ring was measured on the recordings of a reed piano that lie in the repository for the arranger. The
//! third model, a string, has a file of its own (`wire`).

use std::cell::Cell;
use std::f64::consts::{LN_10, PI, TAU};

use aquila_synths::env::Glide;
use aquila_synths::filter::{Svf, Tuning};
use aquila_synths::osc::Noise;
use aquila_synths::player::hertz;
use aquila_synths::{Note, Start, Voice};

use crate::wire::Wire;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind { #[default] Tine, Reed, Clav }

impl Kind {
    pub const NAMES: &'static [&'static str] = &["Tine", "Reed", "Clav"];
    pub fn of(k: i32) -> Kind { [Kind::Tine, Kind::Reed, Kind::Clav][k.clamp(0, 2) as usize] }
}

/// The settings as the voices need them.
#[derive(Default)]
pub struct Patch {
    pub kind: Kind,
    /// 0 to 1, as most of the others.
    pub hardness: f64,
    pub bell: f64,
    /// The power that the velocity is taken to.
    pub touch: f32,
    pub noise: f64,
    pub place: f64,
    pub distance: f64,
    /// How much each pickup of the string gives.
    pub pickups: [f64; 2],
    pub mute: f64,
    /// Times what the instrument has.
    pub decay: f64,
    /// Seconds to 60 dB less, once the felt is down.
    pub release: f64,
    pub stretch: f32,
    pub wear: f32,
    pub stage: Stage,
}

/// Where the loudest voice leaves what the window shows, while that asks for it.
#[derive(Default)]
pub struct Stage { pub asks: bool, pub level: Cell<f32>, pub shown: Cell<Shown> }

/// How many places of a turn the window shows.
pub const TURN: usize = 128;

#[derive(Clone, Copy)]
pub struct Shown {
    pub kind: Kind,
    /// How far the rod or the reed swings, against the width of its pickup.
    pub swing: f32,
    /// Seconds since the key went down.
    pub age: f32,
    /// One turn of the sound, and what runs along the string.
    pub wave: [f32; TURN],
    pub string: [f32; TURN],
}

impl Default for Shown {
    fn default() -> Self { Shown { kind: Kind::Tine, swing: 0.0, age: 0.0, wave: [0.0; TURN], string: [0.0; TURN] } }
}

/// What sets the rod and the reed apart. Seconds are those to 60 dB less.
struct Make {
    /// How long the lowest keys last, the pitch at which it is half of that, and how steeply it goes down there.
    long: f64,
    half: f64,
    steep: f64,
    /// A part of the first swing is soon gone: so much of it, in this part of the time.
    share: f64,
    short: f64,
    /// The two overtones: times the pitch, how that moves in an octave, how strong, seconds at C4, and by how many octaves
    /// these change in one of the keys.
    over: [[f64; 5]; 2],
    /// Milliseconds the hammer stays, at a middle strength and hardness, at C3.
    push: f64,
    /// What the coil and the cable let through, in Hz.
    cable: f64,
}

const TINE: Make = Make { long: 16.0, half: 520.0, steep: 1.15, share: 0.22, short: 0.2, over: [[7.05, -0.15, 3.3, 0.42, -0.5], [19.6, -0.6, 4.6, 0.18, -0.5]], push: 1.3, cable: 6500.0 };
const REED: Make = Make { long: 13.8, half: 420.0, steep: 1.4, share: 0.33, short: 0.2, over: [[6.4, 0.0, 2.0, 0.11, -0.15], [17.7, 0.0, 2.8, 0.05, -0.15]], push: 1.3, cable: 5500.0 };

/// C3, from which the octaves count, in Hz.
const LOW: f64 = 130.81;
/// Under this the current through the plate falls with the pitch, in Hz.
const PLATE: f64 = 600.0;
/// Overtones over this are not heard, and are left out: what the pickup makes of them would be.
const HIGHEST: f64 = 16_000.0;

/// The flux through the magnet's coil when the rod's end is `u` of its width off the axis.
fn flux(u: f64) -> f64 { let far = 1.0 + u * u; 1.0 / (far * far.sqrt()) }

/// The capacity of the plate when the reed's end is `u` off its slot: it falls off sooner to the one side.
pub fn capacity(u: f64) -> f64 {
    if u > 0.0 { return 1.0 / (1.0 + u * u).sqrt(); }
    let far = 1.0 + 0.16 * u * u;
    1.0 / (far * far.sqrt()).sqrt()
}

/// How much a pickup gives for a little step at `u`.
fn slope(kind: Kind, u: f64) -> f64 {
    match kind {
        Kind::Reed if u > 0.0 => -u * flux(u),
        Kind::Reed => -0.24 * u * (1.0 + 0.16 * u * u).powf(-1.75),
        _ => -3.0 * u * flux(u) / (1.0 + u * u),
    }
}

/// How far the end swings against the width of its pickup, struck as hard as can be: the shorter, the less.
fn most(kind: Kind, octave: f64) -> f64 {
    match kind {
        Kind::Reed => 3.4 - 0.8 * octave.max(-0.2) - 0.8 * (octave - 1.9).max(0.0),
        _ => 0.55 - 0.42 * octave.max(-1.5) - 0.3 * (octave - 2.0).max(0.0),
    }.exp2()
}

/// How far off the magnet's axis, or the slot, the end rests.
pub fn aside(kind: Kind, place: f64) -> f64 { 0.05 + place * if kind == Kind::Reed { 3.3 } else { 0.8 } }

/// One turn of what the pickup gives, against the speed of the turn, at `N` places.
pub fn turn<const N: usize>(kind: Kind, swing: f64, place: f64, hz: f64) -> [f64; N] {
    let (aside, at) = (aside(kind, place), |k: usize| (TAU * k as f64 / N as f64).sin_cos());
    if kind != Kind::Reed { return std::array::from_fn(|k| { let (s, c) = at(k); slope(kind, swing * s - aside) * swing * c }); }
    // It takes the current a while to settle.
    let g = PI * PLATE / (hz * N as f64);
    let (mut out, mut held) = ([0.0; N], capacity(aside));
    for k in 0..3 * N {
        let now = capacity(swing * at(k).0 + aside);
        let half = (now - held) * g / (1.0 + g);
        out[k % N] = now - held - half;
        held += 2.0 * half;
    }
    out
}

/// How much the ear makes of a tone.
pub fn ear(hz: f64) -> f64 {
    let x = hz * hz;
    x / (x + 2000.0) * (1.0 + x / 6.25e6).sqrt() / (1.0 + x / 6.4e7)
}

/// The places of a turn that is measured: enough for the narrowest peaks of the lowest keys.
const FINE: usize = 256;

/// How loud a turn is heard at `hz`, with all its harmonics.
fn loudness(turn: &[f64; FINE], hz: f64) -> f64 {
    // The ear gains from 2.5 kHz on, as the slope does.
    let step = hz * FINE as f64 / (TAU * 2500.0);
    let mut sum = 0.0;
    for (k, v) in turn.iter().enumerate() { sum += v * v + ((turn[(k + 1) % FINE] - v) * step).powi(2); }
    sum /= FINE as f64;
    // Of the lowest tones it makes little.
    for own in (1..=5).map(|n| hz * f64::from(n)).take_while(|own| *own < 260.0) {
        let (s, c) = turn.iter().enumerate().fold((0.0, 0.0), |(a, b), (k, v)| { let (s, c) = (TAU * k as f64 * own / (hz * FINE as f64)).sin_cos(); (a + v * s, b + v * c) });
        sum -= 2.0 * (s * s + c * c) / (FINE * FINE) as f64 * (1.0 - ear(own).powi(2)).max(0.0);
    }
    sum.max(0.0).sqrt()
}

/// How much of its first strength a tone has over the first 0.4 seconds, if it loses 60 dB in `seconds`.
fn lasts(seconds: f64) -> f64 { let x = 5.5 / seconds.max(1e-3); (1.0 - (-x).exp()) / x }

/// The hammer's push: it rises at once and dies away, as half a sine of `ms` but without that one's gaps higher up.
#[derive(Clone, Copy, Debug, Default)]
pub struct Push { rising: f64, now: f64, keep: f64 }

impl Push {
    /// `strength`: the sum of all it gives.
    pub fn new(ms: f64, strength: f64, rate: f64) -> Push {
        let keep = (-1000.0 * PI / (ms.max(0.02) * rate)).exp();
        Push { rising: strength * (1.0 - keep).powi(2) / keep.max(1e-9), now: 0.0, keep }
    }

    pub fn next(&mut self) -> f64 {
        self.now = (self.now + self.rising) * self.keep;
        self.rising *= self.keep;
        if self.now.abs() < 1e-15 { (self.now, self.rising) = (0.0, 0.0); }
        self.now
    }

    pub fn pushes(&self) -> bool { self.rising != 0.0 }

    /// What it gives a part that turns by `angle` a sample.
    pub fn reach(&self, angle: f64) -> f64 { (1.0 - self.keep).powi(2) / (1.0 - 2.0 * self.keep * angle.cos() + self.keep * self.keep) }
}

/// A part of the swing: two numbers that turn, and fade.
#[derive(Clone, Copy, Debug, Default)]
struct Part { at: [f64; 2], by: [f64; 2], takes: f64 }

impl Part {
    fn tune(&mut self, hz: f64, seconds: f64, rate: f64) {
        let (s, c) = (TAU * hz / rate).sin_cos();
        let keep = (-3.0 * LN_10 / (seconds * rate)).exp();
        self.by = [c * keep, s * keep];
    }

    fn next(&mut self, push: f64) -> f64 {
        let (a, b) = (self.at[0] + push * self.takes, self.at[1]);
        self.at = [a * self.by[0] - b * self.by[1], a * self.by[1] + b * self.by[0]];
        self.at[1]
    }

    fn size(&self) -> f64 { self.at[0].hypot(self.at[1]) }
}

/// The wood and the felt around a key: a breath of noise through two dull resonances.
struct Knock { noise: Noise, breath: Push, parts: [(Svf, Tuning, f64); 2], left: usize }

impl Knock {
    fn new() -> Knock { Knock { noise: Noise::new(1), breath: Push::default(), parts: [(Svf::default(), Tuning::flat(200.0, 48_000.0), 0.0); 2], left: 0 } }

    fn still(&mut self, seed: u32) {
        (self.noise, self.left) = (Noise::new(seed), 0);
        for (filter, ..) in &mut self.parts { *filter = Svf::default(); }
    }

    /// `parts`: the pitch of each resonance and how much it gives.
    fn strike(&mut self, loud: f64, ms: f64, parts: [(f64, f64); 2], rate: f64) {
        // The noise is spread over the band, of which a resonance takes its part only.
        for ((_, tuning, share), (hz, gives)) in self.parts.iter_mut().zip(parts) { (*tuning, *share) = (Tuning::new(hz, 2.2, rate), 0.6 * gives * (rate / hz).sqrt()); }
        // So that it is `loud` at its loudest.
        self.breath = Push::new(ms, loud * std::f64::consts::E * ms * rate / (1000.0 * PI), rate);
        self.left = (0.16 * rate) as usize;
    }

    fn next(&mut self) -> f64 {
        if self.left == 0 { return 0.0; }
        self.left -= 1;
        let x = f64::from(self.noise.next()) * self.breath.next();
        self.parts.iter_mut().map(|(filter, tuning, share)| filter.low(tuning, x) * *share).sum()
    }
}

/// Where one middle key at a velocity of 0.8 comes to.
const LEVEL: f64 = 0.084;
/// Under this nothing is heard any more.
const NOTHING: f64 = 1.5e-5;

pub struct Tone {
    rate: f64,
    kind: Kind,
    /// Octaves over C3, and what is odd about this key: tuning, strength, place, decay, and the overtones' strength and
    /// pitch.
    octave: f64,
    odd: [f64; 6],
    /// Pitch in semitones, how near the pickup is in octaves, and its place: on their way to what is asked for.
    now: [f64; 3],
    push: Push,
    parts: [Part; 4],
    /// Seconds that the key lasts.
    long: f64,
    /// Of the key on its way down, and up again.
    knocks: [Knock; 2],
    wire: Wire,
    /// How strongly it was struck, as the swing goes by it, and what makes it as loud as it should be.
    struck: f64,
    gain: f64,
    swing: Glide,
    aside: Glide,
    before: f64,
    low: f64,
    cable: f64,
    /// How far the felt is down.
    felt: f64,
    age: f64,
    quiet: f64,
}

/// How far a value goes in `seconds` towards where a knob or a wheel has jumped.
fn along(seconds: f64) -> f64 { 1.0 - (-seconds / 0.01).exp() }

impl Tone {
    fn make(&self) -> &'static Make { if self.kind == Kind::Reed { &REED } else { &TINE } }

    /// What `now` is to be.
    fn goals(&self, note: &Note, patch: &Patch) -> [f64; 3] {
        // As it is tuned by ear: wider than the numbers at both ends.
        let far = (note.pitch - 60.0) / 36.0;
        let cents = patch.stretch * (5.0 * far + 13.0 * far * far * far) + self.odd[0] as f32;
        // A string goes up a little under a finger that presses on.
        let pressed = if self.kind == Kind::Clav { 0.4 * note.pressure } else { 0.0 };
        [f64::from(note.pitch + cents / 100.0 + pressed), 2.2 * (0.5 - patch.distance) + 2.0 * (f64::from(note.brightness) - 0.5), (patch.place + 0.14 * self.odd[2]).clamp(0.0, 1.0)]
    }

    fn hertz(&self) -> f64 { f64::from(hertz(self.now[0] as f32)).clamp(8.0, 0.45 * self.rate) }

    /// How far the rod or the reed swings against the width of its pickup, for a size of 1.
    fn swing(&self) -> f64 { self.struck * self.now[1].exp2() }

    /// How loud the overtones will be heard.
    fn strike_metal(&mut self, note: &Note, patch: &Patch, hard: f64, hz: f64) -> f64 {
        let (make, own) = (self.make(), TAU * hz / self.rate);
        let ms = make.push * (-0.5 * self.octave).exp2() * (1.0 - 1.4 * hard + 3.2 * (0.5 - patch.hardness)).exp2() * (1.0 + 0.06 * f64::from(note.chance(3)));
        // Over a turn it could not push any more: high keys have small, hard hammers.
        let short = ms / (1.0 + (hz * ms / 450.0).powi(2)).sqrt();
        self.push = Push::new(short, 1.0, self.rate);
        let whole = 1.0 / self.push.reach(own);
        self.parts[0].takes = whole * (1.0 - make.share);
        self.parts[1].takes = whole * make.share;
        // The pickup gives them as much as it does a little step, on the average of a turn.
        let (swing, aside) = (self.swing(), aside(self.kind, self.now[2]));
        let gives = ((0..64).map(|k| slope(self.kind, swing * (TAU * f64::from(k) / 64.0).sin() + if self.kind == Kind::Reed { aside } else { -aside }).powi(2)).sum::<f64>() / 64.0).sqrt() * swing;
        let mut heard = 0.0;
        for (k, [times, moves, strong, ..]) in make.over.into_iter().enumerate() {
            let times = (times + moves * self.octave) * self.odd[5].exp2();
            if times * hz >= HIGHEST.min(0.45 * self.rate) { continue; }
            let takes = whole * strong * (0.35 * self.octave).exp2() / times * patch.bell * self.odd[4].exp2() * (1.0 + 0.12 * f64::from(note.chance(4)));
            self.parts[k + 2].takes = takes;
            // The magnet hears the speed, the plate all that is over its corner.
            let gives = gives * if self.kind == Kind::Reed { times * hz / (times * hz).hypot(PLATE) } else { times };
            heard += (takes * self.push.reach(own * times) * gives * ear(times * hz)).powi(2) * lasts(self.rings(k, patch)) / lasts(self.long * patch.decay);
        }
        (heard / 2.0).sqrt()
    }

    /// Seconds that an overtone lasts.
    fn rings(&self, k: usize, patch: &Patch) -> f64 {
        let [.., seconds, falls] = self.make().over[k];
        seconds * (falls * (self.octave - 1.0)).exp2() * patch.decay.sqrt() * (0.7 + 0.3 * patch.bell)
    }

    /// Pitch and decay of each part, for the next frames.
    fn tune_metal(&mut self, patch: &Patch, hz: f64) {
        let (make, long) = (self.make(), self.long * patch.decay);
        // The felt takes the overtones first.
        let with = |seconds: f64, felt: f64| 1.0 / (1.0 / seconds + self.felt / (patch.release * felt));
        let beat = 0.05 + 0.0006 * hz;
        self.parts[0].tune(hz, with(long, 1.0), self.rate);
        self.parts[1].tune(hz + beat, with(long * make.short, 0.8), self.rate);
        for (k, [times, moves, ..]) in make.over.into_iter().enumerate() {
            if self.parts[k + 2].takes == 0.0 { continue; }
            let seconds = with(self.rings(k, patch), 0.3);
            self.parts[k + 2].tune((times + moves * self.octave) * self.odd[5].exp2() * hz, seconds, self.rate);
        }
    }

    /// The whole voice's size and a turn of it, for the window.
    fn show(&self, stage: &Stage, level: f32, hz: f64) {
        if !stage.asks || level <= stage.level.get() { return; }
        stage.level.set(level);
        let mut shown = Shown { kind: self.kind, age: self.age as f32, ..Shown::default() };
        if self.kind == Kind::Clav {
            self.wire.show(&mut shown, self.gain as f32);
        } else {
            let swing = (self.parts[0].size() + self.parts[1].size()) * f64::from(self.swing.now);
            shown.swing = swing as f32;
            shown.wave = turn(self.kind, swing, self.now[2], hz).map(|v| (v * self.gain) as f32);
        }
        stage.shown.set(shown);
    }
}

impl Voice for Tone {
    type Patch = Patch;

    fn new(rate: f32) -> Tone {
        let rate = f64::from(rate);
        Tone {
            rate, kind: Kind::Tine, octave: 0.0, odd: [0.0; 6], now: [0.0; 3], push: Push::default(), parts: Default::default(), long: 1.0, knocks: [Knock::new(), Knock::new()], wire: Wire::new(rate),
            struck: 0.0, gain: 0.0, swing: Glide::new(0.0), aside: Glide::new(0.0), before: 0.0, low: 0.0, cable: 0.0, felt: 0.0, age: 0.0, quiet: 0.0,
        }
    }

    /// Every key has a voice of its own, which begins from silence.
    fn start(&mut self, note: &Note, patch: &Patch, _: Start) {
        self.kind = patch.kind;
        self.octave = (f64::from(note.key) - 48.0) / 12.0;
        // What is odd about a key stays so for as long as the instrument lives.
        let key = Note { seed: u32::from(note.key).wrapping_mul(0x9e37_79b1), ..*note };
        let odd = |k: u32, most: f64| most * f64::from(patch.wear * key.chance(k));
        self.odd = [odd(1, 9.0), odd(2, 0.5), odd(3, 1.0), odd(4, 0.7), odd(5, 1.6), odd(6, 0.05)];
        let hard = f64::from(note.velocity.max(0.004).powf(patch.touch));
        self.now = self.goals(note, patch);
        let hz = self.hertz();
        (self.felt, self.age, self.quiet, self.before, self.low, self.cable) = Default::default();
        (self.push, self.parts) = Default::default();
        for (knock, seed) in self.knocks.iter_mut().zip([note.seed, !note.seed]) { knock.still(seed); }
        // Even over the keys: the lowest, all peaks, a little under the others, the higher ones, sooner gone, over them.
        let high = match self.kind { Kind::Tine => 0.25 * (self.octave - 1.5).max(0.0), Kind::Reed => 0.5 * (self.octave - 1.5).max(0.0), Kind::Clav => 0.2 * self.octave.max(0.0) };
        let mut loud = LEVEL * (self.odd[1] - 0.03 * (self.octave - 1.0) + 0.3 * (self.octave + 0.7).min(0.0) + high).exp2();
        let (sound, ms, parts) = match self.kind {
            Kind::Tine | Kind::Reed => {
                let make = self.make();
                self.long = make.long / (1.0 + (LOW * self.octave.exp2() / make.half).powf(make.steep)) * self.odd[3].exp2();
                let reed = self.kind == Kind::Reed;
                self.struck = most(self.kind, self.octave) * if reed { 0.1 + 0.9 * hard.powf(1.6) } else { 0.05 + 0.95 * hard.powf(1.35) };
                // A hard hammer gives the bar more of its speed.
                self.struck *= (self.odd[1] + 0.9 * (patch.hardness - 0.5)).exp2();
                let over = self.strike_metal(note, patch, hard, hz);
                loud *= if reed { 0.95 } else { 1.0 } * (0.06 + 1.31 * hard.powf(1.5));
                let (swing, aside) = (self.swing(), aside(self.kind, self.now[2]));
                (self.swing, self.aside) = (Glide::new(swing as f32), Glide::new(aside as f32));
                self.low = if reed { capacity(aside) } else { 0.0 };
                self.gain = loud / loudness(&turn(self.kind, swing, self.now[2], hz), hz).hypot(over).max(1e-3);
                if reed { (1.1, 7.0, [(170.0, 0.8), (1150.0, 0.45)]) } else { (0.8, 9.0, [(110.0, 1.0), (700.0, 0.45)]) }
            }
            Kind::Clav => {
                loud *= (0.12 + 0.96 * hard.powf(1.25)) * (1.0 + 0.25 * patch.mute);
                let ms = 0.25 * (1.3 - 1.9 * hard + 2.4 * (0.5 - patch.hardness)).exp2() * (-0.12 * self.octave).exp2() * (1.0 + 0.05 * f64::from(note.chance(3)));
                self.gain = loud / self.wire.strike(hz, self.octave, ms, patch).max(1e-6);
                (1.0, 4.0, [(260.0, 0.6), (2300.0, 0.6)])
            }
        };
        self.knocks[0].strike(1.2 * LEVEL * sound * patch.noise * (0.25 + 0.75 * hard), ms, parts, self.rate);
    }

    fn stop(&mut self, note: &Note, patch: &Patch) {
        // The key falls back, and the felt comes down.
        let parts = match self.kind {
            Kind::Tine => [(85.0, 0.9), (420.0, 0.3)],
            Kind::Reed => [(130.0, 0.8), (760.0, 0.4)],
            Kind::Clav => {
                self.wire.let_go();
                [(210.0, 0.6), (1500.0, 0.6)]
            }
        };
        self.knocks[1].strike(0.6 * LEVEL * patch.noise * (0.5 + 0.3 * f64::from(note.velocity)), 16.0, parts, self.rate);
    }

    fn render(&mut self, note: &Note, patch: &Patch, left: &mut [f32], right: &mut [f32]) -> bool {
        const PART: usize = 32;
        let mut level = 0.0;
        let make = self.make();
        for (left, right) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
            let frames = left.len();
            let seconds = frames as f64 / self.rate;
            self.age += seconds;
            if !note.down { self.felt += (1.0 - self.felt) * (1.0 - (-seconds / 0.007).exp()); }
            let (goals, part) = (self.goals(note, patch), along(seconds));
            for (v, goal) in self.now.iter_mut().zip(goals) { *v = if (goal - *v).abs() < 1e-6 { goal } else { *v + (goal - *v) * part }; }
            let hz = self.hertz();
            if self.kind == Kind::Clav {
                self.wire.tune(hz, patch, self.felt, part, frames);
                level = 0.0;
                for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                    let y = self.wire.next() * self.gain;
                    level = y.abs().max(level);
                    let y = (y + self.knocks[0].next() + self.knocks[1].next()) as f32;
                    (*l, *r) = (*l + y, *r + y);
                }
            } else {
                self.tune_metal(patch, hz);
                self.swing.to(self.swing() as f32, frames);
                self.aside.to(aside(self.kind, self.now[2]) as f32, frames);
                let cable = 1.0 - (-TAU * make.cable / self.rate).exp();
                let plate = 1.0 - (-TAU * PLATE / self.rate).exp();
                let (speed, tine) = (self.rate / (TAU * hz), self.kind == Kind::Tine);
                for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                    let push = self.push.next();
                    let now = self.parts.iter_mut().map(|part| part.next(push)).sum::<f64>();
                    let (swing, aside) = (f64::from(self.swing.next()), f64::from(self.aside.next()));
                    let y = if tine {
                        // Both with the knobs where they stand now, or their own way would be heard.
                        let was = std::mem::replace(&mut self.before, now);
                        (flux(now * swing - aside) - flux(was * swing - aside)) * speed
                    } else {
                        let now = capacity(now * swing + aside);
                        self.low += (now - self.low) * plate;
                        now - self.low
                    };
                    self.cable += (y * self.gain - self.cable) * cable;
                    let y = (self.cable + self.knocks[0].next() + self.knocks[1].next()) as f32;
                    (*l, *r) = (*l + y, *r + y);
                }
                level = self.parts.iter().map(Part::size).sum::<f64>() * f64::from(self.swing.now) * self.gain;
                for part in &mut self.parts { if part.size() < 1e-15 { part.at = [0.0; 2]; } }
            }
            self.quiet = if level < NOTHING && !self.push.pushes() { self.quiet + seconds } else { 0.0 };
        }
        self.show(&patch.stage, level as f32, self.hertz());
        // A string's turn can be long, and what it gives between its peaks is little.
        self.quiet < 0.1 || self.knocks.iter().any(|knock| knock.left > 0)
    }
}
