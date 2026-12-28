// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Live emergency gain, separate from project faders, sends and automation.
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

const MASTER: u8 = 1;
const MICS: u8 = 2;
const BACKING: u8 = 4;

#[derive(Default)]
pub struct Switch(AtomicU8);

impl Switch {
    pub fn mute_master(&self) {
        self.0.fetch_or(MASTER, Ordering::Relaxed);
    }
    pub fn mute_mics(&self) {
        self.0.fetch_or(MICS, Ordering::Relaxed);
    }
    pub fn mute_backing(&self) {
        self.0.fetch_or(BACKING, Ordering::Relaxed);
    }
    pub fn restore(&self) {
        self.0.store(0, Ordering::Relaxed);
    }
    fn muted(&self, mask: u8) -> bool {
        self.0.load(Ordering::Relaxed) & mask != 0
    }
    pub fn master_muted(&self) -> bool {
        self.muted(MASTER)
    }
    pub fn mics_muted(&self) -> bool {
        self.muted(MICS)
    }
    pub fn backing_muted(&self) -> bool {
        self.muted(BACKING)
    }
}

// Each bus uses the same start-of-block gain; advance once, regardless of track count.
#[derive(Clone, Copy)]
pub(crate) struct Ramp {
    gain: f32,
    step: f32,
}
impl Ramp {
    fn new(gain: f32, muted: bool, rate: u32) -> Self {
        let step = 200. / rate.max(1) as f32;
        Self { gain, step: if muted { -step } else { step } }
    }
    fn at(self, frame: usize) -> f32 {
        (self.gain + self.step * frame as f32).clamp(0., 1.)
    }
    pub(crate) fn apply(self, audio: &mut [f32], width: usize) {
        if width == 0 || (self.gain == 1. && self.step > 0.) {
            return;
        }
        if self.gain == 0. && self.step < 0. {
            audio.fill(0.);
            return;
        }
        for (i, frame) in audio.chunks_exact_mut(width).enumerate() {
            let gain = self.at(i + 1);
            if gain == 0. {
                frame.fill(0.)
            } else {
                for sample in frame {
                    *sample *= gain;
                }
            }
        }
    }
}

pub(crate) struct Safety {
    switch: Arc<Switch>,
    master: f32,
    mics: f32,
    backing: f32,
}
impl Safety {
    pub(crate) fn new(switch: Arc<Switch>) -> Self {
        let initial = |mute: bool| if mute { 0. } else { 1. };
        Self {
            master: initial(switch.master_muted()),
            mics: initial(switch.mics_muted()),
            backing: initial(switch.backing_muted()),
            switch,
        }
    }

    pub(crate) fn sources(&mut self, rate: u32, frames: usize, buses: &mut [Vec<f32>]) -> Ramp {
        let backing = Ramp::new(self.backing, self.switch.backing_muted(), rate);
        if backing.gain < 1. || backing.step < 0. {
            for bus in buses {
                backing.apply(&mut bus[..frames * 2], 2);
            }
        }
        self.backing = backing.at(frames);
        let mics = Ramp::new(self.mics, self.switch.mics_muted(), rate);
        self.mics = mics.at(frames);
        mics
    }

    pub(crate) fn output(&mut self, rate: u32, width: usize, main: &mut [f32], extra_width: usize, extra: &mut [f32]) {
        let master = Ramp::new(self.master, self.switch.master_muted(), rate);
        let frames = main.len().checked_div(width).unwrap_or(0);
        master.apply(main, width);
        master.apply(extra, extra_width);
        self.master = master.at(frames.max(extra.len().checked_div(extra_width).unwrap_or(0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_output_width_does_not_panic() {
        let mut safety = Safety::new(Arc::new(Switch::default()));
        safety.output(48_000, 0, &mut [], 0, &mut []);
    }
}
