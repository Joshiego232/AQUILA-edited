// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Independent, predecoded stereo voices feeding mixer buses before insert effects.
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use crate::Sample;

pub const BACKING: usize = 16;
pub const STATE_PENDING: u8 = 0;
pub const STATE_PLAYING: u8 = 1;
pub const STATE_DONE: u8 = 2;

pub enum Command {
    Play { slot: usize, sample: Arc<Sample>, output: usize, looping: bool, toggle: bool, active: Arc<AtomicU8> },
    Stop(usize),
    StopAll,
    /// Release finished voices off the audio rendering path.
    Reap,
}

struct Voice {
    sample: Arc<Sample>,
    output: usize,
    looping: bool,
    active: Arc<AtomicU8>,
    position: f64,
    releasing: bool,
    gain: f32,
    done: bool,
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.active.store(STATE_DONE, Ordering::Release);
    }
}

impl Voice {
    fn render(&mut self, out: &mut [f32], rate: u32) -> bool {
        let n = self.sample.frames() as f64;
        let step = self.sample.rate as f64 / rate.max(1) as f64;
        let ramp = 1.0 / (rate as f32 * 0.003).max(1.);
        for frame in out.chunks_exact_mut(2) {
            if self.position >= n {
                if !self.looping {
                    return false;
                }
                self.position %= n;
            }
            if self.releasing {
                self.gain = (self.gain - ramp).max(0.);
                if self.gain == 0. {
                    return false;
                }
            } else {
                self.gain = (self.gain + ramp).min(1.);
            }
            let (l, r) = os_dsp::resample::read(
                &self.sample.left,
                &self.sample.right,
                self.position,
                step,
                os_dsp::resample::Quality::Linear,
            );
            let scale =
                if self.looping { self.gain } else { self.gain.min(((n - self.position) / step) as f32 * ramp) };
            frame[0] += l * scale;
            frame[1] += r * scale;
            self.position += step;
        }
        self.looping || self.position < n
    }
}

#[derive(Default)]
pub(crate) struct Deck([Option<Voice>; BACKING + 1]);
impl Deck {
    pub fn busy(&self) -> bool {
        self.0.iter().any(|e| e.as_ref().is_some_and(|v| !v.done))
    }
    pub fn apply(&mut self, cmd: Command, tracks: usize) {
        for entry in &mut self.0 {
            if entry.as_ref().is_some_and(|v| v.done) {
                *entry = None;
            }
        }
        match cmd {
            Command::Reap => {}
            Command::StopAll => {
                for v in self.0.iter_mut().flatten() {
                    v.releasing = true;
                }
            }
            Command::Stop(i) => {
                if let Some(Some(v)) = self.0.get_mut(i) {
                    v.releasing = true;
                }
            }
            Command::Play { slot, sample, output, looping, toggle, active } => {
                let Some(entry) = self.0.get_mut(slot) else { return };
                if output >= tracks || sample.rate == 0 || sample.frames() == 0 || sample.frames() != sample.right.len()
                {
                    return;
                }
                if toggle
                    && let Some(v) = entry.as_mut()
                    && !v.releasing
                {
                    v.releasing = true;
                    return;
                }
                *entry = None;
                active.store(STATE_PLAYING, Ordering::Release);
                *entry = Some(Voice { sample, output, looping, active, position: 0., releasing: false, gain: 0., done: false });
            }
        }
    }

    pub fn mix(&mut self, bus: &mut [Vec<f32>], frames: usize, rate: u32) {
        for v in self.0.iter_mut().flatten() {
            if v.done { continue; }
            if !bus.get_mut(v.output).is_some_and(|b| v.render(&mut b[..frames * 2], rate)) {
                // Keep the voice alive until the non-rendering thread reaps it.
                v.active.store(STATE_DONE, Ordering::Release);
                v.done = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loop_reaches_only_chosen_insert_until_released() {
        let mut deck = Deck::default();
        let mut bus = vec![vec![0.; 256]; 2];
        let play = |looping| Command::Play {
            slot: 2,
            sample: Arc::new(Sample { rate: 8000, left: vec![0.4; 64], right: vec![-0.3; 64] }),
            output: 1,
            looping,
            toggle: true,
            active: Arc::default(),
        };
        deck.apply(play(true), 2);
        deck.mix(&mut bus, 128, 8000);
        assert!(bus[0].iter().all(|v| *v == 0.));
        assert!(bus[1][200] > 0.39 && bus[1][201] < -0.29);
        deck.apply(play(true), 2);
        bus[1].fill(0.);
        deck.mix(&mut bus, 128, 8000);
        assert!(bus[1][60..].iter().all(|v| *v == 0.));
        deck.apply(play(false), 2);
        bus[1].fill(0.);
        deck.mix(&mut bus, 128, 8000);
        assert!(bus[1][80] > 0.39 && bus[1][128..].iter().all(|v| *v == 0.));
    }

    #[test]
    fn finished_voice_is_marked_done_in_mix_and_freed_on_reap() {
        let mut deck = Deck::default();
        let mut bus = vec![vec![0.; 256]; 2];
        let sample = Arc::new(Sample { rate: 8000, left: vec![0.25; 16], right: vec![0.25; 16] });
        let active = Arc::new(AtomicU8::new(STATE_PENDING));
        let weak = Arc::downgrade(&sample);
        deck.apply(Command::Play { slot: 0, sample, output: 1, looping: false, toggle: false, active: active.clone() }, 2);
        assert_eq!(active.load(Ordering::Acquire), STATE_PLAYING);
        deck.mix(&mut bus, 64, 8000);
        assert_eq!(active.load(Ordering::Acquire), STATE_DONE);
        assert!(!deck.busy());
        assert!(weak.upgrade().is_some(), "mix must not drop the sample buffer");
        deck.apply(Command::Reap, 2);
        assert!(weak.upgrade().is_none(), "reap must release the finished sample buffer");
    }
}
