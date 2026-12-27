// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A small room to a large hall: eight lines that feed each other, each a little duller at every turn (Jot and Chaigne,
//! "Digital delay networks for designing artificial reverberators", AES 90, 1991).

pub struct Hall {
    rate: f32,
    lines: [Vec<f32>; 8],
    at: [usize; 8],
    damp: [f32; 8],
    keep: [f32; 8],
    dull: f32,
}

impl Hall {
    /// `size` stretches the lines: 1 is a hall, 0.3 a room.
    pub fn new(rate: f32, size: f32) -> Hall {
        let lines = [29.7, 37.1, 41.1, 43.7, 53.3, 61.7, 71.3, 79.9].map(|ms: f32| vec![0.0; (ms * size * rate / 1000.0) as usize | 1]);
        let mut hall = Hall { rate, lines, at: [0; 8], damp: [0.0; 8], keep: [0.0; 8], dull: (26_000.0 / rate).min(0.9) };
        hall.lasts(1.7);
        hall
    }

    /// The seconds until a sound has gone down by 60 dB.
    pub fn lasts(&mut self, seconds: f32) {
        for (keep, line) in self.keep.iter_mut().zip(&self.lines) { *keep = 10f32.powf(-3.0 * line.len() as f32 / (seconds.max(0.05) * self.rate)); }
    }

    pub fn clear(&mut self) {
        for line in &mut self.lines { line.fill(0.0); }
        self.damp = [0.0; 8];
    }

    pub fn run(&mut self, x: f32) -> [f32; 2] {
        for k in 0..8 { self.damp[k] += (self.lines[k][self.at[k]] - self.damp[k]) * self.dull; }
        let heard = self.damp;
        let all = heard.iter().sum::<f32>() * 0.25;
        for k in 0..8 {
            self.lines[k][self.at[k]] = x * if k % 2 == 0 { 0.35 } else { -0.35 } + (heard[k] - all) * self.keep[k];
            self.at[k] += 1;
            if self.at[k] == self.lines[k].len() { self.at[k] = 0; }
        }
        [heard[0] + heard[2] - heard[4] + heard[6], heard[1] + heard[3] - heard[5] + heard[7]]
    }
}
