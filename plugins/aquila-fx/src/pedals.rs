// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! ML Pedals: a guitar plugged in and played at once. A tuner, a gate, a compressor and a drive on the floor, one of
//! six amplifiers with one of four cabinets, then modulation, echo and room. Everything is computed: the amplifier is
//! two to four curves in a row with filters between them, four times as fast as the sound, and a supply that gives way
//! a little; the cabinet is the few resonances of a cone in its box. No capture of a real one is in it.

use std::f64::consts::{PI, TAU};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use lemon_small_fx::Spec;
use lemon_small_fx::editor::Extension;
use lemon_small_fx::view::{Hit, Model, ViewState};
use nih_plug::prelude::{ClapFeature, GuiContext, Vst3SubCategory};
use os_ui::{Canvas, Color, Font, Rect};

use crate::Effect;
use crate::control::{Param, Scale, decibels, names, percent, switch, time};
use crate::filter::{Delay, LATE, Oversampler, Smooth, Svf, Tuning};
use crate::hall::Hall;
use crate::panel::{EDGE, MUTED, Panel, TEXT, WELL};
use crate::shape::{Bend, Lean, Shape};

const PARAMS: [Param; 32] = [
    switch("tuner", "Tuner", false),
    switch("gate", "Gate", true),
    decibels("threshold", "Gate threshold", -80, -20, -58),
    switch("squeeze", "Squeeze", false),
    percent("hold", "Squeeze amount", 0, 100, 40),
    switch("drive", "Drive", false),
    names("pedal", "Drive type", &["Push", "Warm", "Hard", "Fuzz"], 1),
    percent("push", "Drive amount", 0, 100, 40),
    percent("tone", "Drive tone", 0, 100, 50),
    decibels("loud", "Drive level", -12, 12, 0),
    switch("amp", "Amp", true),
    names("head", "Amp type", &["Clean", "Edge", "Crunch", "Lead", "High gain", "Bass"], 2),
    percent("gain", "Amp gain", 0, 100, 50),
    decibels("bass", "Bass", -12, 12, 0),
    decibels("middle", "Middle", -12, 12, 0),
    decibels("treble", "Treble", -12, 12, 0),
    decibels("presence", "Presence", -12, 12, 0),
    decibels("level", "Amp level", -12, 12, 0),
    switch("cabinet", "Cabinet", true),
    names("box", "Cabinet type", &["Small", "Medium", "Large", "Bass"], 1),
    percent("mic", "Microphone", 0, 100, 30),
    switch("motion", "Motion", false),
    names("kind", "Motion type", &["Chorus", "Phaser", "Tremolo"], 0),
    Param { id: "rate", name: "Motion rate", scale: Scale::Even { min: 0.1, max: 10.0, steps: 99, digits: 1, unit: " Hz", low: "" }, start: 7 },
    percent("depth", "Motion depth", 0, 100, 50),
    switch("echo", "Echo", false),
    time("time", "Echo time", 40.0, 960.0, 409),
    percent("repeats", "Echo repeats", 0, 90, 30),
    percent("echoes", "Echo level", 0, 100, 30),
    switch("room", "Room", true),
    percent("size", "Room size", 0, 100, 28),
    percent("rooms", "Room level", 0, 100, 16),
];

crate::describe!("ML Pedals", "Pedals, amplifiers and cabinets for a guitar or a bass", (920, 478), PARAMS);

fn place(id: &str) -> usize { PARAMS.iter().position(|p| p.id == id).expect("a setting of it") }

fn gain(db: f64) -> f64 { 10f64.powf(db / 20.0) }

/// A bell of `by` (as a factor) around the filter's own frequency.
fn bell(filter: &mut Svf, tuning: &Tuning, q: f64, by: f64, x: f64) -> f64 { x + filter.run(tuning, x)[1] / q * (by - 1.0) }

/// How one of the amplifiers sounds.
struct Voicing {
    /// What lies under this (Hz) hardly reaches the first curve: the more gain, the tighter it has to be.
    tight: f64,
    /// Its gain with the knob at either end, in dB, over so many curves.
    gain: [f64; 2],
    curves: usize,
    /// How far the curves lie off their middle.
    lean: f64,
    /// Its own tone: two bells, in Hz and dB.
    tone: [(f64, f64); 2],
    /// How much of the sound goes round the curves.
    clean: f64,
    /// What makes it as loud as the others, in dB.
    trim: f64,
}

const HEADS: [Voicing; 6] = [
    Voicing { tight: 45.0, gain: [-4.0, 20.0], curves: 1, lean: 0.10, tone: [(480.0, -4.5), (3200.0, 3.5)], clean: 0.0, trim: -5.0 },
    Voicing { tight: 70.0, gain: [8.0, 34.0], curves: 2, lean: 0.28, tone: [(500.0, -1.5), (2800.0, 2.5)], clean: 0.0, trim: -11.7 },
    Voicing { tight: 130.0, gain: [18.0, 46.0], curves: 2, lean: 0.22, tone: [(750.0, 2.5), (2400.0, 1.5)], clean: 0.0, trim: -14.9 },
    Voicing { tight: 210.0, gain: [28.0, 60.0], curves: 3, lean: 0.18, tone: [(900.0, 4.0), (2600.0, 1.0)], clean: 0.0, trim: -15.6 },
    Voicing { tight: 260.0, gain: [38.0, 74.0], curves: 3, lean: 0.10, tone: [(480.0, -4.0), (3000.0, 2.5)], clean: 0.0, trim: -15.1 },
    Voicing { tight: 32.0, gain: [2.0, 36.0], curves: 2, lean: 0.20, tone: [(700.0, 2.0), (2400.0, 2.0)], clean: 0.45, trim: -7.2 },
];

/// How one of the cabinets sounds: where it begins, the bump and the dip of the box, what the cone adds and what it
/// swallows, and where it ends. Hz and dB.
struct Boxed { from: f64, bump: (f64, f64), dip: (f64, f64), cone: (f64, f64), notch: (f64, f64), to: f64, trim: f64 }

const BOXES: [Boxed; 4] = [
    Boxed { from: 98.0, bump: (150.0, 2.5), dip: (430.0, -2.5), cone: (2500.0, 5.0), notch: (4000.0, -5.0), to: 5400.0, trim: -0.3 },
    Boxed { from: 82.0, bump: (125.0, 3.0), dip: (470.0, -3.5), cone: (2900.0, 5.5), notch: (4400.0, -6.0), to: 5100.0, trim: 0.0 },
    Boxed { from: 72.0, bump: (108.0, 4.5), dip: (400.0, -4.5), cone: (2450.0, 5.0), notch: (3800.0, -7.0), to: 4700.0, trim: 0.3 },
    Boxed { from: 42.0, bump: (78.0, 3.5), dip: (520.0, -3.0), cone: (1600.0, 3.0), notch: (2900.0, -4.0), to: 3400.0, trim: 0.8 },
];

/// The drive and the amplifier: what bends, four times as fast as the sound.
struct Bends {
    rate: f64,
    // The drive.
    on: Smooth,
    kind: usize,
    push: Smooth,
    loud: Smooth,
    cut: [Svf; 2],
    cut_at: Tuning,
    round: Svf,
    round_at: Tuning,
    bend: Bend,
    lean: Lean,
    // The amplifier.
    amp: Smooth,
    head: usize,
    gain: Smooth,
    tight: Svf,
    tight_at: Tuning,
    between: [Svf; 3],
    between_at: Tuning,
    curves: [Bend; 4],
    curve: Lean,
    own: [Svf; 2],
    own_at: [Tuning; 2],
    stack: [Svf; 3],
    stack_at: [Tuning; 3],
    knobs: [Smooth; 4],
    air: Svf,
    air_at: Tuning,
    supply: f64,
}

impl Bends {
    fn new(rate: f64) -> Bends {
        let glide = |value: f64| Smooth::new(value, 12.0, rate);
        Bends {
            rate, on: glide(0.0), kind: 1, push: glide(1.0), loud: glide(1.0), cut: Default::default(), cut_at: Tuning::flat(720.0, rate), round: Svf::default(), round_at: Tuning::flat(3000.0, rate),
            bend: Bend::default(), lean: Lean::new(Shape::Soft, 0.0), amp: glide(1.0), head: 2, gain: glide(1.0), tight: Svf::default(), tight_at: Tuning::flat(100.0, rate), between: Default::default(),
            between_at: Tuning::flat(90.0, rate), curves: Default::default(), curve: Lean::new(Shape::Soft, 0.2), own: Default::default(), own_at: [Tuning::new(500.0, 0.7, rate); 2], stack: Default::default(),
            stack_at: [Tuning::flat(130.0, rate), Tuning::new(650.0, 0.7, rate), Tuning::flat(2300.0, rate)], knobs: [glide(1.0); 4], air: Svf::default(), air_at: Tuning::flat(3400.0, rate), supply: 0.0,
        }
    }

    fn run(&mut self, x: f64, goal: &Goal) -> f64 {
        let on = self.on.to(goal.drive);
        let mut x = x;
        if on > 1e-4 {
            let (push, loud) = (self.push.to(goal.push), self.loud.to(goal.loud));
            let bent = match self.kind {
                // The lows go round it, as they do in the green ones.
                1 => { let high = self.cut[0].high(&self.cut_at, x); 0.7 * x + 0.55 * self.bend.lean(&self.lean, high * push) }
                3 => { let y = self.cut[0].high(&self.cut_at, x); let y = self.bend.lean(&self.lean, y * push); self.cut[1].high(&self.cut_at, y) * 0.5 }
                _ => { let y = self.cut[0].high(&self.cut_at, x); self.bend.lean(&self.lean, y * push) * 0.6 }
            };
            let bent = self.round.low(&self.round_at, bent) * loud;
            x += (bent - x) * on;
        }
        let amp = self.amp.to(goal.amp);
        if amp < 1e-4 { return x; }
        let voicing = &HEADS[self.head];
        let gain = self.gain.to(goal.gain);
        let mut y = self.tight.high(&self.tight_at, x);
        // The gain is shared out: half of it before the first curve, which is the round one that leans.
        let (first, later) = if voicing.curves == 1 { (gain, 1.0) } else { (gain.sqrt(), gain.powf(0.5 / (voicing.curves - 1) as f64)) };
        y = self.curves[0].lean(&self.curve, y * first);
        for k in 1..voicing.curves {
            y = self.between[k - 1].high(&self.between_at, y);
            // Every other one leans the other way: it turns the wave over.
            y = -self.curves[k].run(Shape::Crisp, y * later);
        }
        if voicing.clean > 0.0 { y = y * (1.0 - voicing.clean) + x * voicing.clean * 1.6; }
        for k in 0..2 { y = bell(&mut self.own[k], &self.own_at[k], 0.7, goal.own[k], y); }
        let [bass, middle, treble, presence] = std::array::from_fn(|k| self.knobs[k].to(goal.knobs[k]));
        y += self.stack[0].low(&self.stack_at[0], y) * (bass - 1.0);
        y = bell(&mut self.stack[1], &self.stack_at[1], 0.7, middle, y);
        y += self.stack[2].high(&self.stack_at[2], y) * (treble - 1.0);
        // The last tubes: the louder it is, the more their supply gives way.
        let loud = y.abs();
        self.supply += (loud - self.supply) * if loud > self.supply { 1.0 / (0.006 * self.rate) } else { 1.0 / (0.12 * self.rate) };
        y = self.curves[3].run(Shape::Soft, y * 1.25 / (1.0 + 0.3 * self.supply));
        y += self.air.high(&self.air_at, y) * (presence - 1.0);
        x + (y * goal.level - x) * amp
    }
}

/// Where the settings want everything.
#[derive(Clone, Copy, Default)]
struct Goal {
    drive: f64, push: f64, loud: f64,
    amp: f64, gain: f64, own: [f64; 2], knobs: [f64; 4], level: f64,
    cabinet: f64, mic: f64, bells: [f64; 4], boxed: f64,
    motion: f64, rate: f64, depth: f64,
    echo: f64, time: f64, repeats: f64, echoes: f64,
    room: f64,
    gate: f64, open: f64, squeeze: f64, hold: f64,
    mute: f64,
}

struct Cabinet { from: Svf, from_at: Tuning, bells: [Svf; 4], bells_at: [Tuning; 4], to: [Svf; 2], to_at: [Tuning; 2], off: Delay }

const BELLS: [f64; 4] = [1.1, 0.9, 1.2, 3.0];

/// How long the tuner listens, in samples of some 6 kHz.
const HEARS: usize = 1024;

struct Tuner { every: usize, wait: usize, low: [Svf; 2], low_at: Tuning, past: Vec<f32>, at: usize, until: usize, rate: f64 }

impl Tuner {
    fn new(rate: f64) -> Tuner {
        let every = (rate / 6000.0).round().max(1.0) as usize;
        Tuner { every, wait: 0, low: Default::default(), low_at: Tuning::flat(900.0, rate), past: vec![0.0; 2 * HEARS], at: 0, until: 256, rate: rate / every as f64 }
    }

    /// The pitch every twentieth of a second, in Hz.
    fn push(&mut self, x: f64) -> Option<f32> {
        let mut x = x;
        for low in &mut self.low { x = low.low(&self.low_at, x); }
        self.wait += 1;
        if self.wait < self.every { return None; }
        self.wait = 0;
        (self.past[self.at], self.past[self.at + HEARS]) = (x as f32, x as f32);
        self.at = (self.at + 1) % HEARS;
        self.until -= 1;
        if self.until > 0 { return None; }
        self.until = 256;
        Some(self.pitch().unwrap_or(0.0))
    }

    /// McLeod's way: how like itself the sound is after each turn, the first turn that is nearly the best.
    fn pitch(&self) -> Option<f32> {
        let v = &self.past[self.at..self.at + HEARS];
        let half = HEARS / 2;
        if v.iter().map(|x| x * x).sum::<f32>() / (HEARS as f32) < 1e-8 { return None; }
        let alike = |turn: usize| {
            let (a, b) = (&v[..half], &v[turn..turn + half]);
            let (mut both, mut own) = (0.0f32, 0.0f32);
            for (x, y) in a.iter().zip(b) { both += x * y; own += x * x + y * y; }
            2.0 * both / own.max(1e-12)
        };
        let (from, to) = ((self.rate / 1100.0) as usize, ((self.rate / 27.0) as usize).min(half - 1));
        let all: Vec<f32> = (0..=to + 1).map(|turn| if turn + 1 < from { 0.0 } else { alike(turn) }).collect();
        // Before the first valley everything is alike.
        let valley = (from..to).find(|k| all[*k] < 0.3)?;
        let best = all[valley..=to].iter().copied().fold(0.0, f32::max);
        if best < 0.75 { return None; }
        let k = (valley.max(1)..to).find(|k| all[*k] > 0.93 * best && all[*k] >= all[k - 1] && all[*k] >= all[k + 1])?;
        let (a, b, c) = (all[k - 1], all[k], all[k + 1]);
        let bend = a - 2.0 * b + c;
        Some((self.rate / f64::from(k as f32 + if bend.abs() > 1e-9 { 0.5 * (a - c) / bend } else { 0.0 })) as f32)
    }
}

pub struct Pedals {
    rate: f64,
    steps: Vec<i32>,
    /// Another amplifier or pedal, which comes once the sound has gone down for it, and how far down it is.
    next: Option<Vec<i32>>,
    down: f64,
    goal: Goal,
    over: Oversampler,
    bends: Bends,
    tuner: Tuner,
    // The gate and the compressor.
    heard: f64,
    held: u32,
    open: f64,
    even: f64,
    squeeze: Smooth,
    cabinet: Cabinet,
    boxed: Smooth,
    // What comes after the microphone.
    line: Delay,
    turn: f64,
    motion: Smooth,
    depth: Smooth,
    passes: [[f64; 6]; 2],
    echo: [Delay; 2],
    time: Smooth,
    echo_on: Smooth,
    dull: [Svf; 2],
    dull_at: Tuning,
    thin: [Svf; 2],
    thin_at: Tuning,
    hall: Hall,
    room: Smooth,
    mute: Smooth,
}

impl Pedals {
    fn v(&self, id: &str) -> f64 { let k = place(id); f64::from(PARAMS[k].value(self.steps[k])) }

    fn tune(&mut self) {
        let v = |id: &str| self.v(id);
        let fast = 4.0 * self.rate;
        let (head, kind, boxed) = (v("head") as usize, v("pedal") as usize, v("box") as usize);
        let voicing = &HEADS[head];
        let part = |id: &str| v(id) / 100.0;
        let (push, tone, mic, size) = (part("push"), part("tone"), part("mic"), part("size"));
        // The drive: its gain, where it begins and ends, and how it leans.
        let (least, most, cut, ends, lean): (f64, f64, f64, [f64; 2], Lean) = match kind {
            0 => (0.0, 22.0, 60.0, [3500.0, 9000.0], Lean::new(Shape::Soft, 0.12)),
            1 => (8.0, 42.0, 720.0, [900.0, 4800.0], Lean::new(Shape::Soft, 0.1)),
            2 => (14.0, 52.0, 160.0, [1200.0, 6500.0], Lean::new(Shape::Crisp, 0.0)),
            _ => (26.0, 66.0, 50.0, [900.0, 5200.0], Lean::new(Shape::Diode, 0.35)),
        };
        let cab = &BOXES[boxed];
        let gain_of = voicing.gain[0] + (voicing.gain[1] - voicing.gain[0]) * part("gain");
        // The more gain, the less louder it gets: what a curve has flattened is loud already.
        let goal = Goal {
            drive: v("drive"), push: gain(least + (most - least) * push), loud: gain(v("loud") + [-2.0, -5.7, -12.4, -12.6][kind]),
            amp: v("amp"), gain: gain(gain_of), own: voicing.tone.map(|(_, db)| gain(db)),
            knobs: [gain(v("bass")), gain(v("middle")), gain(v("treble")), gain(v("presence"))], level: gain(v("level") + voicing.trim),
            cabinet: v("cabinet"), mic, bells: [gain(cab.bump.1), gain(cab.dip.1), gain(cab.cone.1 * (1.15 - 1.1 * mic)), gain(cab.notch.1 * (0.6 + 0.6 * mic))], boxed: gain(cab.trim + 1.5 * mic),
            motion: v("motion"), rate: v("rate"), depth: part("depth"),
            echo: v("echo"), time: v("time") / 1000.0 * self.rate, repeats: part("repeats"), echoes: part("echoes").powi(2) * 1.3,
            room: v("room") * part("rooms").powi(2) * 2.2,
            gate: v("gate"), open: gain(v("threshold")), squeeze: v("squeeze"), hold: part("hold"), mute: 1.0 - v("tuner"),
        };
        let bends = &mut self.bends;
        (bends.kind, bends.head, bends.lean, bends.curve) = (kind, head, lean, Lean::new(Shape::Soft, voicing.lean));
        bends.cut_at = Tuning::flat(cut, fast);
        bends.round_at = Tuning::flat(ends[0] * (ends[1] / ends[0]).powf(tone), fast);
        bends.tight_at = Tuning::flat(voicing.tight, fast);
        bends.own_at = voicing.tone.map(|(hz, _)| Tuning::new(hz, 0.7, fast));
        self.cabinet.from_at = Tuning::new(cab.from, 0.9, self.rate);
        let bells = [cab.bump.0, cab.dip.0, cab.cone.0 * (1.0 - 0.15 * mic), cab.notch.0];
        self.cabinet.bells_at = std::array::from_fn(|k| Tuning::new(bells[k], BELLS[k], self.rate));
        // Two filters one after the other, 24 dB an octave without a bump.
        let to = (cab.to * (1.0 - 0.38 * mic)).min(self.rate * 0.45);
        self.cabinet.to_at = [Tuning::new(to, 0.541, self.rate), Tuning::new(to, 1.307, self.rate)];
        self.hall.lasts((0.35 + 3.2 * size.powi(2)) as f32);
        self.goal = goal;
    }
}

impl Effect for Pedals {
    const SPEC: &'static Spec = &SPEC;
    const CLAP_ID: &'static str = "com.aquila.studio.ml-pedals";
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::Distortion, ClapFeature::Stereo];
    const VST3_ID: [u8; 16] = *b"AquilaMlPedals01";
    const VST3_KIND: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Distortion];
    type Window = Window;

    fn new(rate: f32) -> Pedals {
        let hz = f64::from(rate);
        let glide = |value: f64| Smooth::new(value, 12.0, hz);
        let line = |seconds: f64| Delay::new((seconds * hz) as usize);
        let mut made = Pedals {
            rate: hz, steps: PARAMS.iter().map(|p| p.start).collect(), next: None, down: 0.0, goal: Goal::default(), over: Oversampler::default(), bends: Bends::new(4.0 * hz), tuner: Tuner::new(hz),
            heard: 0.0, held: 0, open: 0.0, even: 0.0, squeeze: glide(0.0),
            cabinet: Cabinet {
                from: Svf::default(), from_at: Tuning::flat(80.0, hz), bells: Default::default(), bells_at: [Tuning::flat(500.0, hz); 4], to: Default::default(), to_at: [Tuning::flat(5000.0, hz); 2], off: line(0.002),
            },
            boxed: glide(1.0), line: line(0.02), turn: 0.0, motion: glide(0.0), depth: glide(0.5), passes: [[0.0; 6]; 2],
            echo: [line(1.25), line(1.25)], time: Smooth::new(0.3 * hz, 90.0, hz), echo_on: glide(0.0), dull: Default::default(), dull_at: Tuning::flat(3400.0, hz), thin: Default::default(), thin_at: Tuning::flat(130.0, hz),
            hall: Hall::new(rate, 0.6), room: glide(0.0), mute: glide(1.0),
        };
        made.tune();
        made.reset();
        made
    }

    fn reset(&mut self) {
        if let Some(next) = self.next.take() { self.steps = next; }
        self.down = 0.0;
        self.bends = Bends::new(4.0 * self.rate);
        self.over = Oversampler::default();
        self.cabinet.from = Svf::default();
        (self.cabinet.bells, self.cabinet.to, self.dull, self.thin, self.passes) = (Default::default(), Default::default(), Default::default(), Default::default(), [[0.0; 6]; 2]);
        for line in [&mut self.cabinet.off, &mut self.line].into_iter().chain(&mut self.echo) { line.clear(); }
        self.hall.clear();
        (self.heard, self.held, self.open, self.even, self.turn) = (0.0, 0, 0.0, 0.0, 0.0);
        // Nothing glides when a song starts.
        self.tune();
        let goal = self.goal;
        let bends = &mut self.bends;
        for (smooth, goal) in [(&mut bends.on, goal.drive), (&mut bends.push, goal.push), (&mut bends.loud, goal.loud), (&mut bends.amp, goal.amp), (&mut bends.gain, goal.gain)] { smooth.jump(goal); }
        for (smooth, goal) in bends.knobs.iter_mut().zip(goal.knobs) { smooth.jump(goal); }
        for (smooth, goal) in [
            (&mut self.squeeze, goal.squeeze), (&mut self.boxed, goal.cabinet), (&mut self.motion, goal.motion), (&mut self.depth, goal.depth), (&mut self.time, goal.time), (&mut self.echo_on, goal.echo),
            (&mut self.room, goal.room), (&mut self.mute, goal.mute),
        ] { smooth.jump(goal); }
        // The curves lie off their middle: they come to rest before the first note.
        for _ in 0..(0.04 * self.rate) as usize { let bends = &mut self.bends; self.over.run(0.0, |x| bends.run(x, &goal)); }
        self.bends.supply = 0.0;
    }

    fn set(&mut self, steps: &[i32], _: bool) {
        if self.next.as_deref().unwrap_or(&self.steps) == steps { return; }
        let kinds = ["head", "box", "pedal", "kind"].map(place);
        if kinds.iter().any(|k| self.steps[*k] != steps[*k]) {
            match &mut self.next { Some(next) => next.copy_from_slice(steps), none => *none = Some(steps.to_vec()) }
        } else {
            self.next = None;
            self.steps.copy_from_slice(steps);
            self.tune();
        }
    }

    fn latency(&self) -> u32 { LATE as u32 }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, window: Option<&Window>) {
        let rate = self.rate;
        let mut goal = self.goal;
        let fall = |seconds: f64| 1.0 - (-1.0 / (seconds * rate)).exp();
        let (quick, slow, opens, closes) = (fall(0.0004), fall(0.05), fall(0.0015), fall(0.045));
        let hold = (0.05 * rate) as u32;
        let mut loudest = 0.0f32;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.next.is_some() {
                self.down = (self.down + 1.0 / (0.004 * rate)).min(1.0);
                if self.down == 1.0 && let Some(next) = self.next.take() { self.steps.copy_from_slice(&next); self.tune(); goal = self.goal; }
            } else if self.down > 0.0 {
                self.down = (self.down - 1.0 / (0.012 * rate)).max(0.0);
            }
            // One guitar, however many cables it came by.
            let mut x = (f64::from(*l) + f64::from(*r)) * 0.5;
            if goal.mute < 0.5 && let (Some(hz), Some(window)) = (self.tuner.push(x), window) { window.pitch.store(hz.to_bits(), Relaxed); }
            let loud = x.abs();
            self.heard += (loud - self.heard) * if loud > self.heard { quick } else { slow };
            if self.heard > goal.open { self.held = hold; } else if self.heard < goal.open * 0.6 { self.held = self.held.saturating_sub(1); }
            let open = if goal.gate < 0.5 || self.held > 0 { 1.0 } else { 0.0 };
            self.open += (open - self.open) * if open > self.open { opens } else { closes };
            x *= self.open;
            let squeeze = self.squeeze.to(goal.squeeze);
            if squeeze > 1e-4 {
                let power = x * x;
                self.even += (power - self.even) * if power > self.even { fall_fast(rate) } else { fall_slow(rate) };
                let (threshold, ratio) = (-12.0 - 28.0 * goal.hold, 2.0 + 5.0 * goal.hold);
                let over = (10.0 * self.even.max(1e-10).log10() + 3.0 - threshold).max(0.0);
                let lift = -threshold * (1.0 - 1.0 / ratio) * 0.55;
                x *= 1.0 + (gain(lift - over * (1.0 - 1.0 / ratio)) - 1.0) * squeeze;
            }
            let bends = &mut self.bends;
            let mut x = self.over.run(x, |x| bends.run(x, &goal));
            let boxed = self.boxed.to(goal.cabinet);
            if boxed > 1e-4 {
                let cab = &mut self.cabinet;
                let mut y = cab.from.high(&cab.from_at, x);
                for k in 0..4 { y = bell(&mut cab.bells[k], &cab.bells_at[k], BELLS[k], goal.bells[k], y); }
                for k in 0..2 { y = cab.to[k].low(&cab.to_at[k], y); }
                // Off the middle the far side of the cone is heard a little later.
                cab.off.push(y as f32);
                y = (y + 0.35 * goal.mic * f64::from(cab.off.between((0.00034 * rate) as f32))) * goal.boxed;
                x += (y - x) * boxed;
            }
            x *= self.mute.to(goal.mute) * (1.0 - self.down);
            let mut out = [x, x];
            let (motion, depth) = (self.motion.to(goal.motion), self.depth.to(goal.depth));
            self.line.push(x as f32);
            self.turn = (self.turn + goal.rate / rate).fract();
            if motion > 1e-4 {
                for (side, out) in out.iter_mut().enumerate() {
                    let wave = ((self.turn + 0.25 * side as f64) * TAU).sin();
                    let moved = match self.steps[place_of::<22>()] {
                        0 => 0.72 * (x + f64::from(self.line.between(((0.0072 + 0.0026 * depth * wave) * rate) as f32))),
                        1 => {
                            // Six turns of the phase, whose place goes up and down by octaves.
                            let hz = 700.0 * 2f64.powf(1.7 * depth * wave);
                            let t = (PI * (hz / rate).min(0.45)).tan();
                            let a = (t - 1.0) / (t + 1.0);
                            let mut y = x;
                            for past in &mut self.passes[side] { let v = y - a * *past; let next = a * v + *past; *past = v; y = next; }
                            0.72 * (x + y)
                        }
                        _ => x * (1.0 - depth * (0.5 + 0.5 * (self.turn * TAU).sin())),
                    };
                    *out += (moved - *out) * motion;
                }
            }
            let echo = self.echo_on.to(goal.echo);
            let back = self.time.to(goal.time);
            if echo > 1e-4 {
                let heard = std::array::from_fn::<f64, 2, _>(|k| f64::from(self.echo[k].between((back * if k == 0 { 1.0 } else { 0.985 }) as f32)));
                for k in 0..2 {
                    let dull = self.dull[k].low(&self.dull_at, heard[k]);
                    let thin = self.thin[k].high(&self.thin_at, dull);
                    self.echo[k].push((out[k] * echo + thin * goal.repeats) as f32);
                    out[k] += thin * goal.echoes * echo;
                }
            } else { for line in &mut self.echo { line.push(0.0); } }
            let room = self.room.to(goal.room);
            let wet = self.hall.run(((out[0] + out[1]) * 0.5) as f32);
            for (out, wet) in out.iter_mut().zip(wet) { *out += f64::from(wet) * room; }
            (*l, *r) = (out[0] as f32, out[1] as f32);
            loudest = loudest.max(l.abs()).max(r.abs());
        }
        if let Some(window) = window { window.level.store(loudest.to_bits(), Relaxed); window.open.store((self.open as f32).to_bits(), Relaxed); }
    }
}

const fn place_of<const K: usize>() -> usize { K }
fn fall_fast(rate: f64) -> f64 { 1.0 / (0.006 * rate) }
fn fall_slow(rate: f64) -> f64 { 1.0 / (0.12 * rate) }

const AMBER: Color = Color::rgb(0xf0a545);

#[derive(Default)]
pub struct Window { pitch: AtomicU32, level: AtomicU32, open: AtomicU32 }

#[cfg(test)]
impl Window {
    pub(crate) fn told(&self) -> Option<(&'static str, f32)> { note(f32::from_bits(self.pitch.load(Relaxed))) }
}

/// The note nearest to a frequency, and how far off it is, in cents.
fn note(hz: f32) -> Option<(&'static str, f32)> {
    if !(20.0..5000.0).contains(&hz) { return None; }
    let at = 69.0 + 12.0 * (hz / 440.0).log2();
    let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    Some((names[(at.round() as i32).rem_euclid(12) as usize], (at - at.round()) * 100.0))
}

impl Extension for Window {
    fn render(&self, canvas: &mut Canvas, model: &dyn Model, state: &ViewState, _: &str) -> Option<Vec<Hit>> {
        let mut p = Panel::new(canvas, model, state, &SPEC, &PARAMS, AMBER);
        // The amplifier and its cabinet stand on top.
        let head = Rect::new(16.0, 50.0, 610.0, 186.0);
        p.c.fill_rect_gradient(head, Color::rgb(0x3a3029), Color::rgb(0x272019), 10.0);
        p.c.stroke_rrect(head.inset(0.5), 9.5, 1.0, EDGE);
        p.switch("amp", Rect::new(head.x + 14.0, head.y + 14.0, 60.0, 28.0));
        p.choice("head", Rect::new(head.x + 86.0, head.y + 14.0, head.w - 100.0, 28.0));
        for (k, (id, name)) in [("gain", "Gain"), ("bass", "Bass"), ("middle", "Middle"), ("treble", "Treble"), ("presence", "Presence"), ("level", "Level")].into_iter().enumerate() {
            p.knob_as(id, name, head.x + 58.0 + k as f32 * 99.0, head.y + 112.0, 27.0);
        }
        let boxed = Rect::new(638.0, 50.0, 266.0, 186.0);
        p.c.fill_rect_gradient(boxed, Color::rgb(0x33343a), Color::rgb(0x212226), 10.0);
        p.c.stroke_rrect(boxed.inset(0.5), 9.5, 1.0, EDGE);
        p.switch("cabinet", Rect::new(boxed.x + 14.0, boxed.y + 14.0, 76.0, 28.0));
        p.choice("box", Rect::new(boxed.x + 14.0, boxed.y + 148.0, boxed.w - 28.0, 26.0));
        // The cone, and the microphone before it.
        let (x, y) = (boxed.x + 190.0, boxed.y + 78.0);
        let loud = f32::from_bits(self.level.load(Relaxed)).min(1.0);
        for (r, color) in [(58.0, 0x16171a), (52.0, 0x2a2c31), (44.0, 0x1d1e22), (17.0 + 3.0 * loud, 0x34363d)] { p.c.fill_circle(x, y, r, Color::rgb(color)); }
        p.c.fill_circle(x + 40.0 * p.value("mic") / 100.0, y, 6.0, AMBER);
        p.knob_as("mic", "Microphone", boxed.x + 52.0, boxed.y + 92.0, 20.0);
        // The pedals on the floor, in the order the sound goes by them.
        let floor: [(&str, u32); 7] = [("tuner", 0x4b515c), ("gate", 0x3f5a52), ("squeeze", 0x3e5470), ("drive", 0x7a4a2c), ("motion", 0x54467a), ("echo", 0x2f5f6b), ("room", 0x5d4b63)];
        let (wide, gap) = (118.0, 10.3);
        for (k, (id, color)) in floor.into_iter().enumerate() {
            let r = Rect::new(16.0 + k as f32 * (wide + gap), 250.0, wide, 212.0);
            let on = p.value(id) > 0.5;
            let color = Color::rgb(color);
            p.c.fill_rect_gradient(r, color.shade(if on { 0.08 } else { -0.18 }), color.shade(if on { -0.12 } else { -0.34 }), 10.0);
            p.c.stroke_rrect(r.inset(0.5), 9.5, 1.0, EDGE);
            // Its light.
            p.c.fill_circle(r.cx(), r.y + 14.0, 3.5, if on { Color::rgb(0xff5a4a) } else { WELL });
            p.switch(PARAMS[place(id)].id, Rect::new(r.x + 12.0, r.bottom() - 40.0, r.w - 24.0, 28.0));
            let (left, right, y) = (r.x + 32.0, r.right() - 32.0, r.y + 58.0);
            match id {
                "tuner" => {
                    let told = note(f32::from_bits(self.pitch.load(Relaxed))).filter(|_| on);
                    let well = p.well(Rect::new(r.x + 12.0, r.y + 32.0, r.w - 24.0, 124.0));
                    let color = told.map_or(MUTED, |(_, off)| if off.abs() < 5.0 { Color::rgb(0x6fe3a0) } else { TEXT });
                    p.c.text_center(Font::new(38).bold(), Rect::new(well.x, well.y + 18.0, well.w, 46.0), color, told.map_or("–", |(name, _)| name));
                    let line = Rect::new(well.x + 8.0, well.y + 92.0, well.w - 16.0, 3.0);
                    p.c.fill_rrect(line, 1.5, EDGE);
                    p.c.fill_rect(Rect::new(line.cx() - 1.0, line.y - 7.0, 2.0, 17.0), MUTED);
                    if let Some((_, off)) = told { p.c.fill_circle(line.cx() + (off / 50.0).clamp(-1.0, 1.0) * line.w / 2.0, line.cy(), 5.5, color); }
                }
                "gate" => p.knob_as("threshold", "Threshold", r.cx(), r.y + 92.0, 27.0),
                "squeeze" => p.knob_as("hold", "Amount", r.cx(), r.y + 92.0, 27.0),
                "drive" => {
                    p.knob_as("push", "Drive", left, y, 11.0);
                    p.knob_as("tone", "Tone", right, y, 11.0);
                    p.knob_as("loud", "Level", left, y + 66.0, 11.0);
                    list(&mut p, "pedal", &["Push", "Warm", "Hard", "Fuzz"], Rect::new(r.x + 61.0, r.y + 100.0, 50.0, 56.0));
                }
                "motion" => {
                    p.knob_as("rate", "Rate", left, y, 11.0);
                    p.knob_as("depth", "Depth", right, y, 11.0);
                    list(&mut p, "kind", &["Chorus", "Phaser", "Tremolo"], Rect::new(r.x + 14.0, r.y + 106.0, r.w - 28.0, 48.0));
                }
                "echo" => {
                    p.knob_as("time", "Time", left, y, 11.0);
                    p.knob_as("repeats", "Repeats", right, y, 11.0);
                    p.knob_as("echoes", "Level", r.cx(), y + 66.0, 11.0);
                }
                _ => {
                    p.knob_as("size", "Size", left, r.y + 92.0, 15.0);
                    p.knob_as("rooms", "Level", right, r.y + 92.0, 15.0);
                }
            }
        }
        Some(p.hits)
    }

    fn paint(&self, _: &mut Canvas, _: &dyn Model) {}
    fn click(&self, _: f32, _: f32, _: Option<&Arc<dyn GuiContext>>) -> bool { false }
}

/// Names under each other, the chosen one lit.
fn list(p: &mut Panel, id: &'static str, names: &[&str], r: Rect) {
    let now = p.value(id) as usize;
    let each = r.h / names.len() as f32;
    for (k, name) in names.iter().enumerate() {
        let row = Rect::new(r.x, r.y + k as f32 * each, r.w, each);
        if k == now { p.c.fill_rrect(row, each / 2.0, AMBER); }
        p.c.text_center(if k == now { Font::new(10).bold() } else { Font::new(10) }, row, if k == now { Color::rgb(0x1d1509) } else { TEXT.with_alpha(170) }, name);
        p.hits.push(Hit { r: row, t: lemon_small_fx::view::Target::Choice(id.into(), k as i32) });
    }
}
