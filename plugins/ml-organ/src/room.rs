// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The room the speaker stands in: sixteen echoes of different lengths that feed each other and grow dense (after J.-M.
//! Jot and A. Chaigne, AES 1991), behind six short ones that smear what goes in (after M. R. Schroeder, JAES 1962) and
//! are heard first themselves. The knob opens it from a small stage to a church.

use aquila_synths::filter::Delay;
use aquila_synths::osc::sine;

use crate::along;

const LINES: usize = 16;
/// In seconds; none a multiple of another. The longer they are together, the closer the room's own tones lie, and the
/// nearer to its pitch a chord dies away: these lie 0.6 Hz apart.
const ECHOES: [f32; LINES] = [
    0.0371, 0.0417, 0.0463, 0.0523, 0.0587, 0.0661, 0.0743, 0.0829, 0.0937, 0.1051, 0.1181, 0.1327, 0.1493, 0.1669, 0.1873, 0.2111,
];
const SMEARS: [f32; 6] = [0.0017, 0.0031, 0.0043, 0.0079, 0.0113, 0.0167];
/// Before the first of them arrives.
const WAY: f32 = 0.011;
/// How far the echoes wander, so that a long chord does not ring.
const SWAY: f32 = 0.000_4;

/// What goes round and grows ever smaller is nothing in the end.
fn settled(v: f32) -> f32 { if v.abs() < 1e-15 { 0.0 } else { v } }

pub struct Room {
    rate: f32,
    way: Delay,
    smears: [Delay; 6],
    /// The echoes side by side, a frame of all of them after the other, and where the last one is.
    echoes: Vec<[f32; LINES]>,
    last: usize,
    /// What is left of each echo once round, how fast it loses its highs, and what it had of them.
    back: [f32; LINES],
    dull: [f32; LINES],
    soft: [f32; LINES],
    /// Bass that would boom.
    low: f32,
    turn: f32,
    sways: [f32; LINES],
    /// How loud the echoes and the first of the sound were at the end of the last frames, and whether it holds any.
    wet: [f32; 2],
    full: bool,
    /// How far its door is open: a chord that is held already comes in softly.
    door: f32,
}

impl Room {
    pub fn new(rate: f32) -> Room {
        let line = |seconds: f32| Delay::new((seconds * rate) as usize + 8);
        let longest = ((ECHOES[LINES - 1] + 2.0 * SWAY) * rate) as usize + 4;
        Room {
            rate, way: line(WAY), smears: SMEARS.map(line), echoes: vec![[0.0; LINES]; longest.next_power_of_two()], last: 0, back: [0.0; LINES],
            // The longer it is on its way, the more of its highs the air takes.
            dull: ECHOES.map(|long| 1.0 - (-std::f32::consts::TAU * 4200.0 * (0.05 / long).sqrt() / rate).exp()), soft: [0.0; LINES], low: 0.0, turn: 0.0,
            sways: [0.0; LINES], wet: [0.0; 2], full: false, door: 1.0,
        }
    }

    pub fn reset(&mut self) {
        self.way.clear();
        for line in &mut self.smears { line.clear(); }
        self.echoes.fill([0.0; LINES]);
        (self.soft, self.low, self.turn, self.sways) = ([0.0; LINES], 0.0, 0.0, [0.0; LINES]);
        (self.wet, self.full, self.door) = ([0.0; 2], false, 1.0);
    }

    /// Seconds until a sound is 60 dB down.
    pub fn seconds(size: f32) -> f32 { 0.5 * 9f32.powf(size) }

    /// `size`: the knob, 0 to 1, where it is on its way.
    pub fn run(&mut self, size: f32, left: &mut [f32], right: &mut [f32]) {
        if size <= 0.0 {
            if self.full { self.reset(); }
            self.door = 0.0;
            return;
        }
        let back = ECHOES.map(|long| 0.001f32.powf(long / Room::seconds(size)));
        // The longer a room rings, the more of a held chord gathers in it: that is taken off again.
        let wet = [0.32 * size.powf(1.2) * (1.0 - back[8] * back[8]).sqrt(), 0.18 * size.sqrt()];
        if !self.full { (self.back, self.full) = (back, true); }
        let frames = left.len();
        // Once round in ten seconds.
        self.turn = (self.turn + 0.1 * frames as f32 / self.rate).fract();
        let sways: [f32; LINES] = std::array::from_fn(|k| SWAY * self.rate * (1.0 + sine(self.turn * (k % 5 + 1) as f32 + 0.23 * k as f32)));
        let steps: [f32; LINES] = std::array::from_fn(|k| (sways[k] - self.sways[k]) / frames.max(1) as f32);
        let less: [f32; LINES] = std::array::from_fn(|k| (back[k] - self.back[k]) / frames.max(1) as f32);
        let at = |seconds: f32| (seconds * self.rate) as usize;
        let (long, round) = (ECHOES.map(|long| long * self.rate), self.echoes.len() - 1);
        let ways = along([self.wet[0], wet[0]], frames).zip(along([self.wet[1], wet[1]], frames));
        for ((l, r), (wet, near)) in left.iter_mut().zip(right.iter_mut()).zip(ways) {
            self.way.push(0.5 * self.door * (*l + *r));
            self.door = (self.door + 40.0 / self.rate).min(1.0);
            let mut x = self.way.tap(at(WAY));
            self.low += (x - self.low) * (900.0 / self.rate).min(1.0);
            x -= self.low;
            let mut first = [0.0; 2];
            for (line, long) in self.smears.iter_mut().zip(SMEARS) {
                let was = line.tap(at(long) - 1);
                let into = settled(x + 0.62 * was);
                line.push(into);
                // What went into the last one is in the middle, what it held is to the sides.
                first = [x + 0.78 * was, x - 0.78 * was];
                x = was - 0.62 * into;
            }
            let mut v: [f32; LINES] = std::array::from_fn(|k| {
                self.sways[k] += steps[k];
                self.back[k] += less[k];
                // Between two frames, which takes a little off the highs: the walls do that as well.
                let ago = long[k] + self.sways[k];
                let whole = ago as usize;
                let [a, b] = [whole, whole + 1].map(|ago| self.echoes[self.last.wrapping_sub(ago) & round][k]);
                let heard = a + (ago - whole as f32) * (b - a);
                self.soft[k] += self.dull[k] * (heard - self.soft[k]);
                self.soft[k] * self.back[k]
            });
            // Half of them on each side, every other one turned over.
            let sides = v.chunks_exact(4).fold([0.0; 2], |s, v| [s[0] + v[0] - v[2], s[1] + v[1] - v[3]]);
            // Each into all: four rounds of sums and differences.
            for far in [1, 2, 4, 8] {
                for k in (0..LINES).filter(|k| k & far == 0) { (v[k], v[k + far]) = (v[k] + v[k + far], v[k] - v[k + far]); }
            }
            self.last = (self.last + 1) & round;
            self.echoes[self.last] = std::array::from_fn(|k| settled(0.25 * v[k] + if k & 4 == 0 { x } else { -x }));
            (*l, *r) = (*l + wet * sides[0] + near * first[0], *r + wet * sides[1] + near * first[1]);
        }
        self.wet = wet;
        for v in self.soft.iter_mut().chain([&mut self.low]) { *v = settled(*v); }
    }
}
