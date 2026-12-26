// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The speaker: a horn throws out what lies over 800 Hz and a drum the rest, and they turn against each other in front
//! of two microphones (after J. O. Smith, S. Serafin, J. Abel and D. Berners, DAFx-02). What points at a microphone is
//! heard sooner, louder and brighter. The horn also comes back off the walls, off each at another moment, so that its
//! tones do not all come and go together. The lower a tone, the less the drum can aim it: the bass stands still.

use aquila_fx::shape::{Bend, Shape};
use aquila_synths::filter::{Crossover, Tuning};
use aquila_synths::osc::sine;

use crate::near;

/// The horn takes what is over this, the drum the rest, in Hz.
const SPLIT: f64 = 800.0;
/// Turns in a second of the horn and the drum: stopped, slow, fast; the seconds a change takes (63 %); and where they
/// come to rest, in turns from the front. The horn looks a little to one side, or a stopped speaker would not be wide.
const SPEEDS: [([f32; 3], f32, f32); 2] = [([0.0, 0.8, 6.7], 0.55, 0.01), ([0.0, 0.68, 5.8], 1.7, 0.0)];
/// How far their mouths are from the axis, in metres, and the metres that sound goes in a second.
const REACH: [f32; 2] = [0.18, 0.07];
const SOUND: f32 = 343.0;
/// What they lose when they point away: the horn's lower tones, its highs, and what the drum can aim.
const LOST: [f32; 3] = [0.6, 0.9, 0.8];
/// Where the horn's highs begin, and what the drum can aim.
const HIGHS: f32 = 2000.0;
const AIMED: f32 = 140.0;
/// Off the walls to each microphone: where the horn has to point for it, in turns from there, how many seconds later it
/// is heard and how loud. No room is the same on both sides.
const WALLS: [[(f32, f32, f32); 4]; 2] = [
    [(0.28, 0.0009, 0.24), (-0.32, 0.0017, 0.2), (0.5, 0.0029, 0.2), (0.18, 0.0043, 0.14)],
    [(-0.28, 0.0011, 0.24), (0.32, 0.0019, 0.2), (0.5, 0.0026, 0.2), (-0.18, 0.0047, 0.14)],
];
/// What goes into its own valve, which rounds the loudest chords.
const SPARED: f64 = 0.8;
/// Frames that everything is late, so that nothing is ever asked for before it is there.
const LATE: f32 = 2.0;

/// One of the two: where it is, in turns, and how many it makes in a second.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turning { pub at: f32, pub speed: f32 }

impl Turning {
    /// Through the next frames, towards `goal` turns a second. After `n` of them it is at `[0] + n * ([1] + n * [2])`.
    /// `slow`: the speed it looks for its place of rest with.
    fn go(&mut self, mut goal: f32, slow: f32, mut takes: f32, rest: f32, frames: usize, rate: f32) -> [f32; 3] {
        let (frames, Turning { at, speed }) = (frames as f32, *self);
        if goal == 0.0 {
            // It rolls on until it is there: nobody stops with the horn at the wall. A hair past it is near enough.
            let left = (at - rest + speed * takes - 0.02).ceil() - (at - rest);
            if left < 2e-5 || speed < 2e-5 { self.speed = 0.0; return [at, 0.0, 0.0]; }
            // Where it would have to creep there, the motor brings it nearer first.
            if left < 2.0 * speed * takes { takes = left / speed; } else { goal = slow; }
        }
        self.speed = goal + (speed - goal) * (-frames / (takes * rate)).exp();
        let way = [at, speed / rate, 0.5 * (self.speed - speed) / (frames * rate)];
        self.at = (at + frames * (way[1] + frames * way[2])).fract();
        way
    }
}

/// Four sounds side by side on their way: what the horn throws out, the same without its highs, what the walls give back
/// of it, and what the drum throws out.
struct Line { v: Vec<[f32; 4]>, at: usize }

impl Line {
    fn push(&mut self, x: [f32; 4]) {
        self.at = (self.at + 1) & (self.v.len() - 1);
        self.v[self.at] = x;
    }

    /// What was pushed `back` frames ago, at least 1: a cubic through the four around.
    fn heard(&self, back: f32) -> [f32; 4] {
        let k = back.max(1.0) as usize;
        let t = back - k as f32;
        let tap = |k: usize| &self.v[self.at.wrapping_sub(k) & (self.v.len() - 1)];
        let (a, b, c, d) = (tap(k - 1), tap(k), tap(k + 1), tap(k + 2));
        let (p, q) = (0.5 * t * t, 0.5 * t * t * t);
        let (first, second, third, last) = (2.0 * p - q - 0.5 * t, 3.0 * q - 5.0 * p + 1.0, 4.0 * p - 3.0 * q + 0.5 * t, q - p);
        std::array::from_fn(|n| first * a[n] + second * b[n] + third * c[n] + last * d[n])
    }
}

/// What a loudness that falls by `lost` and rises again is multiplied with to be as loud as before on the whole.
fn even(lost: f32) -> f32 { 1.0 / (1.0 - lost + 0.375 * lost * lost).sqrt() }

pub struct Speaker {
    rate: f32,
    bend: Bend,
    split: Crossover,
    tuning: Tuning,
    line: Line,
    dull: f32,
    /// What goes everywhere, as each microphone hears it.
    lows: [f32; 2],
    /// The walls, as a cosine and a sine, frames and a loudness.
    walls: [[[f32; 4]; 4]; 2],
    pub horn: Turning,
    pub drum: Turning,
    weight: f32,
    /// Whether it is there, how strongly the turning is heard, how loud the horn's lower tones, its highs, the walls, the
    /// drum and what it aims are, and the microphones' angles, each as a cosine and a sine.
    goal: [f32; 11],
    now: [f32; 11],
    /// Whether it holds any sound, and how far its door is open: a chord that is held already comes in softly.
    full: bool,
    door: f32,
}

impl Speaker {
    pub fn new(rate: f32) -> Speaker {
        Speaker {
            rate, bend: Bend::default(), split: Crossover::default(), tuning: Tuning::flat(SPLIT, f64::from(rate)),
            line: Line { v: vec![[0.0; 4]; ((0.006 * rate) as usize + 8).next_power_of_two()], at: 0 }, dull: 0.0, lows: [0.0; 2], walls: WALLS.map(|side| side.map(|(at, late, loud)| [sine(at + 0.25), sine(at), late * rate, loud])),
            horn: Turning::default(), drum: Turning::default(), weight: 1.0, goal: [0.0; 11], now: [0.0; 11], full: false, door: 1.0,
        }
    }

    /// `balance`: from the drum (-1) to the horn (1). `spread`: how far apart the microphones stand, 0 to 1.
    pub fn set(&mut self, there: bool, weight: f32, balance: f32, depth: f32, spread: f32) {
        let level = |more: f32| 10f32.powf(more * if more < 0.0 { 12.0 } else { 3.0 } / 20.0);
        let ([horn, drum], [low, high, aimed]) = ([balance, -balance].map(level), LOST.map(|lost| even(depth * lost)));
        // The drum's stand closer together, or it would fall from one side to the other.
        let (wide, close) = (0.25 * spread, 0.125 * spread);
        self.goal = [f32::from(u8::from(there)), depth, horn * low, horn * high, horn, drum, drum * aimed, sine(wide + 0.25), sine(wide), sine(close + 0.25), sine(close)];
        self.weight = weight.max(0.02);
    }

    /// Silent, at its speed and where it rests, as when a song starts.
    pub fn reset(&mut self, asked: usize) {
        self.clear();
        (self.now, self.door) = (self.goal, 1.0);
        [self.horn, self.drum] = SPEEDS.map(|(speeds, _, rest)| Turning { at: rest, speed: speeds[asked.min(2)] });
    }

    fn clear(&mut self) {
        (self.bend, self.split, self.dull, self.lows, self.full) = (Bend::default(), Crossover::default(), 0.0, [0.0; 2], false);
        self.line.v.fill([0.0; 4]);
    }

    /// What comes in on the left goes out on both sides. `asked`: which of its speeds. `share`: how far the settings get
    /// towards new ones.
    pub fn run(&mut self, asked: usize, share: f32, left: &mut [f32], right: &mut [f32]) {
        let (frames, rate) = (left.len(), self.rate);
        let go = |turning: &mut Turning, (speeds, takes, rest): ([f32; 3], f32, f32)| turning.go(speeds[asked.min(2)], speeds[1], takes * self.weight, rest, frames, rate);
        let (horn, drum) = (go(&mut self.horn, SPEEDS[0]), go(&mut self.drum, SPEEDS[1]));
        let ways: [[f32; 2]; 11] = std::array::from_fn(|k| near(&mut self.now[k], self.goal[k], share));
        if ways[0] == [0.0; 2] {
            if self.full { self.clear(); }
            self.door = 0.0;
            right.copy_from_slice(left);
            return;
        }
        self.full = true;
        let steps = ways.map(|[from, till]| (till - from) / frames.max(1) as f32);
        let part = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate).exp();
        let (highs, aimed) = (part(HIGHS), part(AIMED));
        // Frames that they are later when they point away, and what brings both back to the same time on the whole.
        let [far, near] = REACH.map(|reach| 2.0 * reach / SOUND * rate);
        let apart = 0.5 * (far - near);
        for (n, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let n = (n + 1) as f32;
            let [there, depth, low, high, wall, rest, aim, wide, side, close, beside] = std::array::from_fn(|k| ways[k][0] + n * steps[k]);
            let dry = *l;
            let open = self.door * self.door * (3.0 - 2.0 * self.door);
            self.door = (self.door + 80.0 / rate).min(1.0);
            let bent = self.bend.clear(Shape::Soft, SPARED * f64::from(open * dry)) / SPARED;
            let [under, over] = self.split.split(&self.tuning, bent).map(|v| v as f32);
            self.dull += highs * (over - self.dull);
            self.line.push([over, self.dull, 0.5 * (over + self.dull), under]);
            let [horn, drum] = [horn, drum].map(|way| way[0] + n * (way[1] + n * way[2]));
            // The drum turns the other way.
            let (horn, drum) = ([sine(horn + 0.25), sine(horn)], [sine(drum + 0.25), -sine(drum)]);
            for (mic, (out, sense)) in [l, r].into_iter().zip([-1.0, 1.0]).enumerate() {
                let (cos, sin) = (horn[0] * wide + sense * horn[1] * side, horn[1] * wide - sense * horn[0] * side);
                // From pointing at the microphone (0) to pointing away (1), and so for each wall.
                let away = depth * 0.5 * (1.0 - cos);
                let [all, dull, ..] = self.line.heard(LATE + far * away);
                let mut v = low * (1.0 - LOST[0] * away) * dull + high * (1.0 - LOST[1] * away) * (all - dull);
                for [c, s, late, loud] in &self.walls[mic] {
                    let away = depth * 0.5 * (1.0 - cos * c - sin * s);
                    v += wall * loud * (1.0 - LOST[1] * away) * self.line.heard(LATE + late + far * away)[2];
                }
                let away = depth * 0.5 * (1.0 - drum[0] * close - sense * drum[1] * beside);
                let heard = self.line.heard(LATE + depth * apart + near * away)[3];
                let lows = &mut self.lows[mic];
                *lows += aimed * (heard - *lows);
                v += rest * *lows + aim * (1.0 - LOST[2] * away) * (heard - *lows);
                *out = dry + there * (v - dry);
            }
        }
        for v in self.lows.iter_mut().chain([&mut self.dull]) { if v.abs() < 1e-15 { *v = 0.0; } }
    }
}
