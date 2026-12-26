// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Drums with a skin, and the rim. The round ones are swings that a short push sets off, higher in pitch for the first
//! moments, as K. J. Werner, J. S. Abel and J. O. Smith found it in an analogue bass drum's circuit (DAFx-14). The hard
//! ones are waves that fall in pitch, with a burst of noise, through a bend that flattens their tops.

use aquila_fx::shape::{Bend, Lean, Shape};
use aquila_synths::env::Glide;
use aquila_synths::filter::{Svf, Tuning};
use aquila_synths::osc::{Osc, Wave};

use crate::hit::{Circuit, KICK, Knobs, LOW, Strike};
use crate::parts::{Fall, Gate, Hiss, Push, Swing};

/// A level at its loudest is this many times what it is when it has decayed: 40 dB.
pub const DOWN: f32 = 100.0;
/// A voice is over 80 dB down.
pub const OVER: f64 = 1e-4;

/// How much sooner one side of a wave is flattened than the other, which gives it the octave.
const LEAN: f64 = 0.24;

/// Tops flattened by `into`, and brought back to the height of 1.
#[derive(Clone, Copy, Debug)]
pub struct Press { bend: Bend, lean: Lean, into: Glide, out: Glide }

impl Default for Press { fn default() -> Self { Press::new(1.0) } }

impl Press {
    pub fn new(into: f32) -> Press {
        let (mut bend, lean) = (Bend::default(), Lean::new(Shape::Soft, LEAN));
        // At rest it already leans: without this the first sample would be a click.
        bend.lean(&lean, 0.0);
        Press { bend, lean, into: Glide::new(into), out: Glide::new(1.0 / Press::height(into)) }
    }
    /// From one top to the other, halved.
    fn height(into: f32) -> f32 { let into = f64::from(into); (0.5 * (Shape::Soft.leaning(into, LEAN) - Shape::Soft.leaning(-into, LEAN))) as f32 }
    pub fn to(&mut self, into: f32, frames: usize) {
        self.into.to(into, frames);
        self.out.to(1.0 / Press::height(into), frames);
    }
    /// How many times louder something quiet comes out.
    pub fn lifts(into: f32) -> f32 { into / Press::height(into) }
    pub fn next(&mut self, x: f64) -> f32 { self.swing(x, 0.0) }
    /// `next` for a swing as high as `loud`: flattened on one side, it would run off its middle and lose height.
    pub fn swing(&mut self, x: f64, loud: f32) -> f32 {
        let into = self.into.next();
        let high = into * loud;
        // The mean of a swing bent like this, as closely as a formula this short comes to it.
        let middle = -0.2493 * high * high / (high * (high + 0.363) + 1.713);
        (self.bend.lean(&self.lean, x * f64::from(into)) as f32 - middle) * self.out.next()
    }
}

/// One way of swinging, with a level of its own.
#[derive(Clone, Copy, Debug, Default)]
struct Mode { swing: Swing, level: Fall, step: f32 }

impl Mode {
    fn next(&mut self, bent: f32) -> f32 { self.level.next() * self.swing.next(self.step * bent) }
}

// ---- Kick and toms --------------------------------------------------------------------------------------------------

/// On notes of the scale, so that whole steps of Tune stay on it: G1, and F2, C3 and G3 for the toms.
const KICK_HZ: f32 = 48.999_43;
const TOMS_HZ: [f32; 3] = [87.307_06, 130.812_78, 195.997_72];

#[derive(Clone, Debug)]
pub struct Drum {
    rate: f32,
    which: usize,
    hard: bool,
    hz: f32,
    body: Mode,
    /// How long the top is held, in samples, and how much more there is at first.
    hold: f32,
    swell: Fall,
    rise: f32,
    quick: f32,
    /// How far over its pitch it starts: for a moment, and on the way down.
    sudden: (Gate, f32),
    slow: Fall,
    push: (Push, f32),
    /// Noise: dull and sharp at the strike, and that of the skin.
    tick: Fall,
    crack: Fall,
    skin: Fall,
    hiss: Hiss,
    filters: [Svf; 3],
    corners: [Tuning; 3],
    press: Press,
    fresh: bool,
}

impl Drum {
    pub fn new(rate: f32) -> Drum {
        Drum {
            rate, which: KICK, hard: false, hz: KICK_HZ, body: Mode::default(), hold: 0.0, swell: Fall::default(), rise: 0.0, quick: 1.0, sudden: (Gate::default(), 0.0), slow: Fall::default(),
            push: (Push::default(), 0.0), tick: Fall::default(), crack: Fall::default(), skin: Fall::default(), hiss: Hiss::new(rate), filters: Default::default(),
            corners: [Tuning::flat(1000.0, f64::from(rate)); 3], press: Press::default(), fresh: true,
        }
    }
}

impl Circuit for Drum {
    fn strike(&mut self, by: &Strike) {
        let (rate, kick) = (self.rate, by.which == KICK);
        let snap = by.snap;
        (self.which, self.hard, self.fresh) = (by.which, by.hard, true);
        self.hz = if kick { KICK_HZ } else { TOMS_HZ[(by.which - LOW).min(2)] };
        self.hiss.seed(by.note.seed);
        self.filters = Default::default();
        self.body = Mode { level: Fall::from(1.0), ..Mode::default() };
        self.rise = 0.0;
        let (rise, sudden, slow, push, noises) = match (kick, by.hard) {
            (true, false) => (1.5 - 1.2 * snap, (0.0062, 0.15 + 2.4 * snap.powf(1.5)), (0.022, 0.12 + 0.85 * snap), (0.10 + 1.3 * snap) * (0.4 + 1.2 * by.tone), [0.0, 1.4 * snap * by.tone, 0.0]),
            (true, true) => (0.12, (0.0021, 2.0 + 17.0 * snap), (0.034 - 0.016 * snap, 1.6 + 5.2 * snap), 0.2 * snap, [0.15 + 1.9 * snap, 1.5 * snap, 0.0]),
            (false, false) => (0.9 - 0.65 * snap, (0.0035, 1.3 * snap), (0.028, 0.05 + 0.85 * snap), 0.04 + 1.2 * snap, [0.0, 0.9 * snap * by.tone, 0.3 + 1.3 * by.tone]),
            (false, true) => (0.12, (0.0021, 5.0 * snap), (0.022, 0.6 + 1.8 * snap), 0.2 * snap, [0.12 + 1.5 * snap, 0.8 * snap, 0.15 + 0.7 * by.tone]),
        };
        self.swell = Fall::short(if by.hard { 0.9 * snap } else { 0.0 }, 0.022, rate);
        self.quick = 1.0 - (-1.0 / (rise * 0.001 * rate)).exp();
        self.sudden = (Gate::new(sudden.0, rate), sudden.1);
        self.slow = Fall::short(slow.1, slow.0, rate);
        self.push = (Push::new(0.0012 * (1.0 - 0.65 * by.tone) * (1.0 - 0.55 * snap), rate), push);
        self.tick = Fall::short(noises[0], 0.0028, rate);
        self.crack = Fall::short(noises[1], 0.0009, rate);
        self.skin = Fall::from(noises[2]);
    }

    fn turn(&mut self, now: &Knobs, frames: usize) {
        let (rate, hz) = (f64::from(self.rate), self.hz * now.pitch);
        self.body.step = hz / self.rate;
        let bright = now.tone;
        let into = match (self.which == KICK, self.hard) {
            (true, false) => 0.15 + 2.3 * bright.powf(1.2) + 0.9 * bright.powi(4),
            (true, true) => 0.9 + 4.8 * bright.powf(1.6),
            (false, false) => 0.2 + 1.8 * bright.powf(1.3),
            (false, true) => 0.7 + 2.6 * bright.powf(1.5),
        };
        if self.fresh {
            (self.press, self.fresh) = (Press::new(into), false);
            self.hold = self.rate * match (self.which == KICK, self.hard) { (true, true) => 0.015 + 0.06 * now.decay, (false, true) => 0.03 * now.decay, _ => 0.0 };
        }
        self.press.to(into, frames);
        // What the bend lifts takes longer to go.
        self.body.level.over(now.decay, DOWN * Press::lifts(into), self.rate);
        self.skin.over(now.decay * 0.55, DOWN, self.rate);
        let click = if self.hard { 2500.0 * (1.6 * bright).exp2() } else { 450.0 * (4.7 * bright).exp2() };
        self.corners = [Tuning::flat(f64::from(click), rate), Tuning::flat(if self.hard { 1500.0 } else { 3000.0 }, rate), Tuning::new(f64::from(hz * (1.5 + 3.0 * bright)), 0.6, rate)];
    }

    fn next(&mut self) -> [f32; 2] {
        let up = self.sudden.0.next() * self.sudden.1 + self.slow.next();
        self.rise += (1.0 - self.rise) * self.quick;
        // It ends at nothing, not with a step.
        let loud = (self.body.level.level - OVER).max(0.0) as f32 * self.rise * (1.0 + self.swell.next());
        let mut x = loud * self.body.swing.next(self.body.step * (1.0 + up));
        if self.hold > 0.0 { self.hold -= 1.0; } else { self.body.level.next(); }
        let hiss = self.hiss.next();
        let dull = f64::from(self.push.0.next() * self.push.1) + hiss * f64::from(self.tick.next());
        x += (self.filters[0].low(&self.corners[0], dull) + self.filters[1].high(&self.corners[1], hiss) * f64::from(self.crack.next())) as f32;
        let skin = self.skin.next();
        if skin > 0.0 { x += self.filters[2].run(&self.corners[2], hiss)[1] as f32 * skin * 0.6; }
        [self.press.swing(f64::from(x), loud), 0.0]
    }

    fn over(&self) -> bool { self.body.level.level < OVER }
}

// ---- Snare ----------------------------------------------------------------------------------------------------------

const SNARE_HZ: [f32; 2] = [185.0, 330.0];

#[derive(Clone, Debug)]
pub struct Snare {
    rate: f32,
    hard: bool,
    snap: f32,
    /// The two swings of the round one, whose levels the hard one's triangles have as well.
    body: [Mode; 2],
    osc: [Osc; 2],
    sudden: (Gate, f32),
    slow: Fall,
    /// How much louder the first moment is: the crack.
    swell: Fall,
    rise: f32,
    push: Push,
    /// The snares: all of the round one's, the long and the short of the hard one's, and the crack of the stick.
    wires: [Fall; 2],
    crack: Fall,
    hiss: [Hiss; 2],
    filters: [Svf; 5],
    corners: [Tuning; 4],
    share: [f32; 2],
    press: Press,
    /// Both together, a little flatter.
    whole: Bend,
    fresh: bool,
}

impl Snare {
    pub fn new(rate: f32) -> Snare {
        Snare {
            rate, hard: false, snap: 0.0, body: Default::default(), osc: Default::default(), sudden: (Gate::default(), 0.0), slow: Fall::default(), swell: Fall::default(), rise: 0.0, push: Push::default(), wires: Default::default(),
            crack: Fall::default(), hiss: [Hiss::new(rate); 2], filters: Default::default(), corners: [Tuning::flat(1000.0, f64::from(rate)); 4], share: [0.0; 2], press: Press::default(), whole: Bend::default(), fresh: true,
        }
    }
}

impl Circuit for Snare {
    fn strike(&mut self, by: &Strike) {
        let rate = self.rate;
        (self.hard, self.snap, self.fresh) = (by.hard, by.snap, true);
        self.body = [Mode { level: Fall::from(1.0), ..Mode::default() }; 2];
        self.osc.iter_mut().for_each(|osc| osc.reset(0.25));
        self.sudden = if by.hard { (Gate::new(0.0022, rate), 2.6 + 2.0 * by.force) } else { (Gate::new(0.004, rate), 0.6 + 0.5 * by.force) };
        self.slow = Fall::short(1.0 + 0.6 * by.force, 0.010, rate);
        self.swell = if by.hard { Fall::short(0.3 + 1.2 * by.snap, 0.0045, rate) } else { Fall::short(0.6 * by.snap, 0.004, rate) };
        self.rise = 0.0;
        self.push = Push::new(0.00045, rate);
        self.wires = [Fall::from(1.0); 2];
        self.crack = Fall::short(0.5 + 0.9 * by.snap, 0.0032, rate);
        for (k, hiss) in self.hiss.iter_mut().enumerate() { hiss.seed(by.note.seed.wrapping_add(77 * k as u32 + 1)); }
        (self.filters, self.whole) = (Default::default(), Bend::default());
    }

    fn turn(&mut self, now: &Knobs, frames: usize) {
        let rate = f64::from(self.rate);
        let bright = now.tone;
        for (mode, hz) in self.body.iter_mut().zip(SNARE_HZ) { mode.step = hz * now.pitch / self.rate; }
        let into = if self.hard { 1.2 + 1.0 * bright } else { 0.5 + 0.7 * bright };
        if self.fresh { (self.press, self.fresh) = (Press::new(into), false); }
        self.press.to(into, frames);
        // The skin rings shorter than the snares, a long one all the more.
        let skin = now.decay.min(0.06 + 0.40 * now.decay);
        let less = DOWN * Press::lifts(into);
        for (mode, share) in self.body.iter_mut().zip([1.0, 0.62]) { mode.level.over(skin * share, less, self.rate); }
        for (wires, share) in self.wires.iter_mut().zip([1.0, 0.5]) { wires.over(now.decay * share, DOWN, self.rate); }
        let up = |x: f32| f64::from(x.exp2());
        self.corners = if self.hard {
            [Tuning::flat(640.0 * up(1.7 * bright), rate), Tuning::flat(4200.0 * up(2.0 * (bright - 0.5)), rate), Tuning::flat(5200.0 * up(1.4 * (bright - 0.5)), rate), Tuning::new(1900.0, 1.0, rate)]
        } else {
            [Tuning::flat(620.0 * up(2.2 * bright), rate), Tuning::flat(9500.0 * up(0.6 * (bright - 0.5)), rate), Tuning::flat(8000.0, rate), Tuning::new(1900.0, 1.0, rate)]
        };
        self.share = if self.hard { [1.05 - 0.3 * bright, 0.2 + 0.44 * bright] } else { [0.95 - 0.45 * bright, 0.30 + 0.55 * bright] };
    }

    fn next(&mut self) -> [f32; 2] {
        let up = self.sudden.0.next() * self.sudden.1;
        let swell = 1.0 + self.swell.next();
        let hiss = self.hiss[0].next();
        let wires = [self.wires[0].next(), self.wires[1].next()];
        if self.hard {
            self.rise += (1.0 - self.rise) * (8000.0 / self.rate).min(1.0);
            let bent = 1.0 + up + self.slow.next();
            let mut x = 0.0;
            for (k, share) in self.share.into_iter().enumerate() {
                let mode = &mut self.body[k];
                x += share * mode.level.next() * self.osc[k].next(Wave::Triangle, mode.step * bent, 0.5, None).0;
            }
            let other = self.hiss[1].next();
            let long = self.filters[0].high(&self.corners[0], hiss);
            let long = self.filters[1].low(&self.corners[1], long) as f32 * wires[0];
            let short = self.filters[2].high(&self.corners[2], other) as f32 * wires[1];
            let crack = self.filters[3].run(&self.corners[3], hiss)[1] as f32 * self.crack.next();
            let x = 0.62 * self.press.next(f64::from(x * self.rise * swell + crack)) + (0.10 + 2.4 * self.snap) * (1.1 * long + 1.2 * short);
            return [self.whole.run(Shape::Soft, f64::from(1.1 * x)) as f32, 0.0];
        }
        let skin = self.share[0] * self.body[0].next(1.0 + up) + self.share[1] * self.body[1].next(1.0 + 0.64 * up);
        let snares = self.filters[0].high(&self.corners[0], hiss);
        let snares = self.filters[1].low(&self.corners[1], snares) as f32 * wires[0];
        let x = 0.68 * self.press.next(f64::from(skin * swell + 0.3 * self.push.next())) + (0.07 + 2.5 * self.snap) * snares;
        [self.whole.run(Shape::Soft, f64::from(0.9 * x)) as f32, 0.0]
    }

    fn over(&self) -> bool { self.wires[0].level < OVER && self.body[0].level.level < OVER }
}

// ---- Rim ------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Rim {
    rate: f32,
    hard: bool,
    modes: [Mode; 3],
    share: [f32; 3],
    rise: f32,
    quick: f32,
    /// How loud it rings on after the strike, and the strike over that.
    ring: f32,
    edge: Fall,
    tick: Fall,
    hiss: Hiss,
    filters: [Svf; 2],
    corners: [Tuning; 2],
    press: Press,
    fresh: bool,
}

impl Rim {
    pub fn new(rate: f32) -> Rim {
        Rim {
            rate, hard: false, modes: Default::default(), share: [0.0; 3], rise: 0.0, quick: 1.0, ring: 1.0, edge: Fall::default(), tick: Fall::default(), hiss: Hiss::new(rate), filters: Default::default(),
            corners: [Tuning::flat(1000.0, f64::from(rate)); 2], press: Press::default(), fresh: true,
        }
    }
}

impl Circuit for Rim {
    fn strike(&mut self, by: &Strike) {
        (self.hard, self.rise, self.fresh) = (by.hard, 0.0, true);
        self.modes = [Mode { level: Fall::from(1.0), swing: Swing::from(0.12), step: 0.0 }; 3];
        // From a block of wood to a crack.
        let snap = by.snap;
        self.quick = 1.0 - (-1.0 / (0.001 * (0.07 + 0.6 * (1.0 - snap).powi(3)) * self.rate)).exp();
        self.tick = if by.hard { Fall::short(0.2 + 3.4 * snap, 0.0016, self.rate) } else { Fall::short(0.05 + 2.4 * snap, 0.0004 + 0.0008 * snap, self.rate) };
        self.ring = 1.0 / (1.0 + 1.6 * snap * snap);
        self.edge = Fall::short(1.0 - self.ring, 0.003, self.rate);
        self.hiss.seed(by.note.seed);
        self.filters = Default::default();
    }

    fn turn(&mut self, now: &Knobs, frames: usize) {
        let rate = f64::from(self.rate);
        let bright = now.tone;
        let (hz, long, into) = if self.hard { ([398.0, 986.0, 1735.0], [1.0, 0.8, 0.6], 2.6) } else { ([455.0, 1667.0, 0.0], [1.0, 0.7, 0.0], 1.4) };
        self.share = if self.hard { [1.1 - 0.5 * bright, 0.75, 0.2 + 0.8 * bright] } else { [0.85 - 0.7 * bright, 0.25 + 0.95 * bright, 0.0] };
        if self.fresh { (self.press, self.fresh) = (Press::new(into), false); }
        self.press.to(into, frames);
        for ((mode, hz), long) in self.modes.iter_mut().zip(hz).zip(long) {
            mode.step = hz * now.pitch / self.rate;
            mode.level.over(now.decay * long, DOWN * Press::lifts(into) * self.ring, self.rate);
        }
        self.corners = [if self.hard { Tuning::new(2600.0, 0.8, rate) } else { Tuning::flat(3000.0, rate) }, Tuning::flat(280.0, rate)];
    }

    fn next(&mut self) -> [f32; 2] {
        self.rise += (1.0 - self.rise) * self.quick;
        let mut x = 0.0;
        for (mode, share) in self.modes.iter_mut().zip(self.share) { x += share * mode.next(1.0); }
        let [_, band, high] = self.filters[0].run(&self.corners[0], self.hiss.next());
        x = x * self.rise + (if self.hard { band } else { high }) as f32 * self.tick.next();
        let y = self.press.next(f64::from(x)) * (self.ring + self.edge.next());
        [self.filters[1].high(&self.corners[1], f64::from(y)) as f32, 0.0]
    }

    fn over(&self) -> bool { self.modes[0].level.level < OVER }
}
