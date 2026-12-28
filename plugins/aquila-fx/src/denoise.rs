// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! ML Denoise: takes the noise of the room from a voice, with one fader and without any delay, so that it can stand
//! first in the chain of somebody who sings and hears himself. It listens in some thirty bands and learns the noise only
//! while nobody sings, which the voice's own harmonics tell. A band that holds nothing but that noise goes down; one
//! with voice in it stays as it is. The sound itself passes one short filter of minimum phase, made anew some two
//! hundred times a second, and no spectrum: there is nothing to chirp. What begins suddenly, as a t or a k, is let
//! through at once, before the bands have been weighed.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use lemon_small_fx::Spec;
use lemon_small_fx::editor::Extension;
use lemon_small_fx::view::{Hit, Model, Target, ViewState};
use nih_plug::prelude::{ClapFeature, GuiContext, Vst3SubCategory};
use os_ui::kit::State;
use os_ui::{Canvas, Color, Font, Rect};
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex, num_complex::Complex};

use crate::Effect;
use crate::control::{Param, percent, switch};
use crate::filter::{Svf, Tuning};
use crate::panel::{EDGE, MUTED, Panel, TEXT, WELL};

const PARAMS: [Param; 2] = [percent("amount", "Amount", 0, 100, 50), switch("removed", "Hear what goes", false)];

crate::describe!("ML Denoise", "Takes the noise of the room from a voice, with one fader", (440, 336), PARAMS);

/// The most a band goes down, in dB, with the fader at its end.
const DEEPEST: f32 = 40.0;
/// A band is judged by its loudest moment of this long, so that it does not close between two waves.
const FALL: f32 = 0.03;
/// The noise is the lowest that was heard over this long while nobody sang.
const MEMORY: f32 = 1.4;
const PARTS: usize = 7;
/// It has to be heard for so long before it counts, and grows by so many dB a second at most: an s is no noise. Where
/// nobody has sung over all of the memory it is one, and grows faster.
const ENOUGH: f32 = 0.2;
const GROWTH: [f32; 2] = [6.0, 40.0];
const MOST_BANDS: usize = 40;
/// From here on `Pitch` hears a voice.
const SUNG: f32 = 0.45;
/// A sudden sound opens everything within a millisecond and for so long, in seconds, and lets it go in as much again.
const BURST: f32 = 0.018;
/// So much over the noise it has to be, as a power, and so long it has to have been calm before.
const SUDDEN: f32 = 5.0;
const CALM: f32 = 0.012;

struct Band { from: usize, to: usize }

/// The lowest of some frames, over the last while.
#[derive(Clone, Copy)]
struct Lowest { parts: [f32; PARTS] }

pub struct Denoise {
    rate: f32,
    size: usize,
    hop: usize,
    taps: usize,
    amount: f32,
    removed: bool,
    /// The last `size` samples of each side, twice over, so that they are always in one piece.
    heard: [Vec<f32>; 2],
    at: usize,
    until: usize,
    window: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    time: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    power: Vec<f32>,
    bands: Vec<Band>,
    /// Each bin between the middles of two bands: the lower one, and how far it is to the next.
    between: Vec<(usize, f32)>,
    now: Vec<f32>,
    even: Vec<f32>,
    lowest: Vec<Lowest>,
    /// Frames without a voice in each part of the memory; the part that is being filled, and the frames in it.
    quiet: [u32; PARTS],
    part: usize,
    in_part: u32,
    /// Hops with a sound in them since the last without.
    sound: usize,
    floor: Vec<f32>,
    /// How far a band jumps over its noise by chance, in dB: the more, the fewer bins it has.
    loose: Vec<f32>,
    gain: Vec<f32>,
    /// The filter that goes and the one that comes, each from its end to its start; whether they let everything pass.
    filter: [Vec<f32>; 2],
    open: [bool; 2],
    /// The edges of the sound: the last samples, how strong they are now and over this hop, and what they are in the
    /// noise alone, which is kept like the level of one more band.
    edge: Edge,
    pitch: Pitch,
    pub(crate) sung: f32,
}

/// Whether the sound has a pitch, as a voice does and a room, a fan or an s does not: how much the last 45 ms are like
/// themselves a turn earlier. It hears the sound between 200 Hz and 3 kHz, some 8000 times a second.
struct Pitch { low: [Svf; 2], high: [Svf; 2], cut: [Tuning; 2], every: usize, wait: usize, past: Vec<f32>, at: usize, from: usize, to: usize, long: usize }

impl Pitch {
    fn new(rate: f32) -> Pitch {
        let every = ((rate / 8000.0) as usize).max(1);
        let slow = rate / every as f32;
        let (long, to) = ((0.045 * slow) as usize, (slow / 70.0) as usize);
        Pitch {
            low: Default::default(), high: Default::default(),
            cut: [Tuning::flat(200.0, f64::from(rate)), Tuning::flat(f64::from((rate * 0.4).min(3000.0)), f64::from(rate))],
            every, wait: 0, past: vec![0.0; 2 * (long + to)], at: 0, from: (slow / 900.0) as usize, to, long,
        }
    }

    fn clear(&mut self) {
        (self.low, self.high, self.wait, self.at) = (Default::default(), Default::default(), 0, 0);
        self.past.fill(0.0);
    }

    fn push(&mut self, x: f32) {
        let mut x = f64::from(x);
        for low in &mut self.low { x = low.high(&self.cut[0], x); }
        for high in &mut self.high { x = high.low(&self.cut[1], x); }
        self.wait += 1;
        if self.wait == self.every {
            self.wait = 0;
            let size = self.long + self.to;
            self.past[self.at] = x as f32;
            self.past[self.at + size] = x as f32;
            self.at = (self.at + 1) % size;
        }
    }

    /// 1 for a tone, some 0.2 for noise.
    fn told(&self) -> f32 {
        let all = &self.past[self.at..self.at + self.long + self.to];
        let last = &all[self.to..];
        let energy = dot(last, last);
        if energy < 1e-12 { return 0.0; }
        (self.from..=self.to).map(|turn| {
            let earlier = &all[self.to - turn..self.to - turn + self.long];
            2.0 * dot(last, earlier) / (energy + dot(earlier, earlier)).max(1e-12)
        }).fold(0.0, f32::max)
    }
}

#[derive(Clone, Copy, Default)]
struct Edge { last: [f32; 2], now: f32, sum: f32, calm: u32, left: u32, pass: f32 }

fn decibels(power: f32) -> f32 { 10.0 * power.max(1e-14).log10() }

/// Straight sums do not run side by side by themselves: eight of them do.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0.0f32; 8];
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = a8.remainder().iter().zip(b8.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in a8.zip(b8) {
        for i in 0..8 { sums[i] += x[i] * y[i]; }
    }
    sums.iter().sum::<f32>() + rest
}

impl Denoise {
    fn hops(&self, seconds: f32) -> f32 { (seconds * self.rate / self.hop as f32).max(1.0) }

    fn listen(&mut self) {
        self.power.fill(0.0);
        for side in 0..2 {
            let from = self.at;
            for (v, (x, w)) in self.time.iter_mut().zip(self.heard[side][from..from + self.size].iter().zip(&self.window)) { *v = x * w; }
            let _ = self.forward.process_with_scratch(&mut self.time, &mut self.spectrum, &mut self.scratch);
            for (p, v) in self.power.iter_mut().zip(&self.spectrum) { *p += v.norm_sqr(); }
        }
        self.sung = self.pitch.told();
        let sings = self.sung > SUNG;
        let (fall, follow) = ((-1.0 / self.hops(FALL)).exp(), 1.0 - (-1.0 / self.hops(0.06)).exp());
        // The memory moves on by a part.
        if self.in_part as f32 >= self.hops(MEMORY / PARTS as f32) {
            self.part = (self.part + 1) % PARTS;
            (self.in_part, self.quiet[self.part]) = (0, 0);
            for lowest in &mut self.lowest { lowest.parts[self.part] = f32::INFINITY; }
        }
        let edges = std::mem::take(&mut self.edge.sum) / self.hop as f32;
        // Between two clips there is nothing at all, which tells nothing of the room; nor does what holds a part of it.
        self.sound = if edges > 1e-13 { self.sound.saturating_add(1) } else { 0 };
        let full = self.size / self.hop;
        let learns = !sings && self.sound > full + self.hops(0.06) as usize;
        if self.sound > full {
            self.in_part += 1;
            self.quiet[self.part] += u32::from(learns);
        }
        let quiet = self.quiet.iter().sum::<u32>() as f32;
        let known = quiet >= self.hops(ENOUGH);
        let (step, soon) = (GROWTH[usize::from(quiet > 0.75 * self.hops(MEMORY))] / 10.0 / self.hops(1.0), 1.0 - (-1.0 / self.hops(0.1)).exp());
        for b in 0..=self.bands.len() {
            let (level, count) = self.bands.get(b).map_or((edges, 40.0), |band| {
                let bins = &self.power[band.from..band.to];
                (bins.iter().sum::<f32>() / bins.len() as f32, bins.len() as f32)
            });
            self.now[b] = if level > self.now[b] { self.now[b] + (level - self.now[b]) * 0.7 } else { level.max(self.now[b] * fall) };
            if self.sound == full { self.even[b] = level; }
            self.even[b] += (level - self.even[b]) * follow;
            if learns {
                let part = &mut self.lowest[b].parts[self.part];
                *part = part.min(self.even[b]);
            }
            if known && learns {
                // The lowest of a noise lies under its mean: the further, the fewer bins there are to even it out.
                let [lowest, next] = self.lowest[b].parts.iter().fold([f32::INFINITY; 2], |[a, b], v| if *v < a { [*v, a] } else { [a, b.min(*v)] });
                // One moment far below all the others is a clip that fades out.
                let lowest = if next.is_finite() { lowest.max(next * 0.1) } else { lowest } * (1.0 + 1.5 / count.sqrt());
                let floor = &mut self.floor[b];
                if *floor < 0.0 { *floor = lowest } else if lowest < *floor { *floor += (lowest - *floor) * soon } else { *floor = lowest.min(*floor * 10f32.powf(step)) }
            }
        }
        self.weigh(sings);
        self.design();
    }

    /// The gain of each band, in dB: from none for the noise alone up to all of it for a voice.
    fn weigh(&mut self, sings: bool) {
        let depth = DEEPEST * self.amount;
        // While somebody sings the soft harmonics between the loud ones are let through sooner.
        let over = if sings { 1.5 + 4.0 * self.amount } else { 2.0 + 6.0 * self.amount };
        let count = self.bands.len();
        let mut wanted = [0.0f32; MOST_BANDS];
        for b in 0..count {
            if self.floor[b] >= 0.0 { wanted[b] = ((decibels(self.now[b]) - decibels(self.floor[b]) - over - self.loose[b]) * 2.5).clamp(-depth, 0.0); }
        }
        let close = 1.0 - (-1.0 / self.hops(0.055)).exp();
        for b in 0..count {
            // The noise beside a voice goes down less, and the less the narrower the bands are: the filter could not
            // part them, and the voice would lose with it. A voice itself is never drawn down by its neighbours.
            let beside = wanted[b.saturating_sub(1)].max(wanted[(b + 1).min(count - 1)]);
            let aim = wanted[b].max(beside - (1.5 * (self.bands[b].to - self.bands[b].from) as f32).min(18.0));
            let gain = &mut self.gain[b];
            *gain += (aim - *gain) * if aim > *gain { 0.7 } else { close };
            if gain.abs() < 0.01 && aim == 0.0 { *gain = 0.0; }
        }
    }

    fn design(&mut self) {
        self.filter.swap(0, 1);
        self.open[0] = self.open[1];
        self.open[1] = self.gain.iter().all(|gain| *gain == 0.0);
        if self.open[1] { return; }
        // The phase that belongs to these gains and delays least: the half of their logarithm's transform after zero,
        // taken twice.
        let half = self.size / 2;
        for (v, (low, far)) in self.spectrum.iter_mut().zip(&self.between) {
            let next = self.gain[(low + 1).min(self.gain.len() - 1)];
            *v = Complex::new((self.gain[*low] + (next - self.gain[*low]) * far) * (std::f32::consts::LN_10 / 20.0) / self.size as f32, 0.0);
        }
        let _ = self.inverse.process_with_scratch(&mut self.spectrum, &mut self.time, &mut self.scratch);
        for v in &mut self.time[1..half] { *v *= 2.0; }
        self.time[half + 1..].fill(0.0);
        let _ = self.forward.process_with_scratch(&mut self.time, &mut self.spectrum, &mut self.scratch);
        for v in &mut self.spectrum { *v = v.exp() / self.size as f32; }
        self.spectrum[0].im = 0.0;
        self.spectrum[half].im = 0.0;
        let _ = self.inverse.process_with_scratch(&mut self.spectrum, &mut self.time, &mut self.scratch);
        let (taps, whole) = (self.taps, self.taps as f32 * 0.6);
        for (k, v) in self.time[..taps].iter().enumerate() {
            let end = ((k as f32 - whole) / (taps as f32 - whole)).max(0.0);
            self.filter[1][taps - 1 - k] = v * (0.5 + 0.5 * (std::f32::consts::PI * end).cos());
        }
    }

    /// How much of the sound passes as it is, once these are its samples: all of it where something begins suddenly.
    fn passes(&mut self, sides: [f32; 2]) -> f32 {
        let edge = &mut self.edge;
        // The highs count most: a consonant is all edge, a rumble has none.
        let strength = (0..2).map(|k| (sides[k] - 0.95 * edge.last[k]).powi(2)).sum::<f32>();
        edge.last = sides;
        edge.sum += strength;
        edge.now += (strength - edge.now) * (1.0 / (0.0007 * self.rate));
        let floor = self.floor[self.bands.len()];
        let sudden = floor >= 0.0 && edge.now > floor * SUDDEN + 1e-12;
        if sudden && edge.calm as f32 > CALM * self.rate { edge.left = (BURST * self.rate) as u32; }
        edge.calm = if sudden { 0 } else { edge.calm.saturating_add(1) };
        edge.left = edge.left.saturating_sub(1);
        edge.pass = if edge.left > 0 { edge.pass + 1.0 / (0.0006 * self.rate) } else { edge.pass - 1.0 / (BURST * self.rate) }.clamp(0.0, 1.0);
        edge.pass
    }
}

#[cfg(test)]
impl Denoise {
    pub(crate) fn filter_told(&self) -> (Vec<f32>, f32) { (self.filter[1].iter().rev().copied().collect(), self.edge.pass) }
    /// How far each band's noise is from what the band has had of late, and the gains, in dB.
    pub(crate) fn told(&self) -> (Vec<f32>, Vec<f32>) {
        ((0..self.bands.len()).map(|b| decibels(self.floor[b].max(0.0)) - decibels(self.even[b])).collect(), self.gain.clone())
    }
}

impl Effect for Denoise {
    const SPEC: &'static Spec = &SPEC;
    const CLAP_ID: &'static str = "com.aquila.studio.ml-denoise";
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::Restoration, ClapFeature::Stereo];
    const VST3_ID: [u8; 16] = *b"AquilaMlDenoise1";
    const VST3_KIND: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Restoration];
    type Window = Window;

    fn new(rate: f32) -> Denoise {
        let size = ((rate * 0.0186) as usize).next_power_of_two();
        let mut planner = RealFftPlanner::<f32>::new();
        let (forward, inverse) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
        // Bands as wide as the ear's, a bin and a half at least.
        let (bin, half) = (rate / size as f32, size / 2);
        let edge = |k: f32| (10f32.powf(k / 21.4) - 1.0) / 0.00437;
        let mut bands = vec![Band { from: 0, to: 2 }];
        for k in 1.. {
            let (from, to) = (bands[bands.len() - 1].to, ((edge(1.3 * k as f32) / bin).round() as usize).min(half + 1));
            if to >= from + 2 { bands.push(Band { from, to }); }
            if to > half || bands.len() == MOST_BANDS - 1 { break; }
        }
        if let Some(last) = bands.last_mut() { last.to = half + 1; }
        let middle = |b: usize| (bands[b].from + bands[b].to - 1) as f32 / 2.0;
        let between = (0..=half).map(|k| {
            let low = (0..bands.len()).rev().find(|b| middle(*b) <= k as f32).unwrap_or(0);
            let far = if low + 1 < bands.len() { ((k as f32 - middle(low)) / (middle(low + 1) - middle(low))).clamp(0.0, 1.0) } else { 0.0 };
            (low, far)
        }).collect();
        let (taps, count) = ((size * 3 / 8).min(640), bands.len());
        let turn = std::f32::consts::TAU / size as f32;
        let longest = forward.get_scratch_len().max(inverse.get_scratch_len());
        let loose = bands.iter().map(|band| 10.0 * (1.0 + 3.4 / ((band.to - band.from) as f32).sqrt()).log10()).collect();
        let mut denoise = Denoise {
            rate, size, hop: size / 4, taps, amount: 0.5, removed: false,
            heard: [vec![0.0; 2 * size], vec![0.0; 2 * size]], at: 0, until: size / 4,
            window: (0..size).map(|k| 0.5 - 0.5 * (turn * k as f32).cos()).collect(),
            time: vec![0.0; size], spectrum: vec![Complex::default(); half + 1], scratch: vec![Complex::default(); longest], power: vec![0.0; half + 1],
            forward, inverse, bands, between,
            now: vec![0.0; count + 1], even: vec![0.0; count + 1], lowest: vec![Lowest { parts: [0.0; PARTS] }; count + 1],
            quiet: [0; PARTS], part: 0, in_part: 0, sound: 0, floor: vec![0.0; count + 1], loose, gain: vec![0.0; count],
            filter: [vec![0.0; taps], vec![0.0; taps]], open: [true; 2], edge: Edge::default(), pitch: Pitch::new(rate), sung: 0.0,
        };
        denoise.reset();
        denoise
    }

    fn reset(&mut self) {
        for heard in &mut self.heard { heard.fill(0.0); }
        (self.at, self.until, self.quiet, self.part, self.in_part, self.sound, self.open) = (0, self.hop, [0; PARTS], 0, 0, 0, [true; 2]);
        self.edge = Edge::default();
        self.pitch.clear();
        self.now.fill(0.0);
        self.even.fill(0.0);
        self.gain.fill(0.0);
        self.lowest.fill(Lowest { parts: [f32::INFINITY; PARTS] });
        // Not known yet: until it is, everything passes.
        self.floor.fill(-1.0);
    }

    fn set(&mut self, steps: &[i32], listen: bool) {
        self.amount = PARAMS[0].value(steps[0]) / 100.0;
        self.removed = listen && steps[1] == 1;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _: Option<(&[f32], &[f32])>, window: Option<&Window>) {
        let (size, taps) = (self.size, self.taps);
        for i in 0..left.len() {
            for (heard, x) in self.heard.iter_mut().zip([left[i], right[i]]) {
                heard[self.at] = x;
                heard[self.at + size] = x;
            }
            self.at = (self.at + 1) % size;
            let come = 1.0 - (self.until - 1) as f32 / self.hop as f32;
            self.pitch.push(left[i] + right[i]);
            let pass = self.passes([left[i], right[i]]);
            for (heard, out) in self.heard.iter().zip([&mut left[i], &mut right[i]]) {
                let (dry, past) = (*out, &heard[self.at + size - taps..self.at + size]);
                let through = |k: usize| if self.open[k] { dry } else { dot(&self.filter[k], past) };
                let kept = if self.open == [true; 2] || pass == 1.0 { dry } else { let old = through(0); old + (through(1) - old) * come };
                let kept = kept + (dry - kept) * pass;
                *out = if self.removed { dry - kept } else { kept };
            }
            self.until -= 1;
            if self.until == 0 {
                self.until = self.hop;
                self.listen();
                if let Some(window) = window { window.show(self); }
            }
        }
    }
}

const MINT: Color = Color::rgb(0x6fd6b0);

/// What each band has, how much of it is noise, and what stays.
pub struct Window { bands: AtomicU32, levels: [[AtomicU32; 3]; MOST_BANDS] }

impl Default for Window {
    fn default() -> Self { Window { bands: AtomicU32::new(0), levels: std::array::from_fn(|_| [const { AtomicU32::new(0) }; 3]) } }
}

impl Window {
    fn show(&self, denoise: &Denoise) {
        // A sine at full scale is 0 dB.
        let full = decibels((denoise.size as f32 / 4.0).powi(2) * 2.0);
        for (b, shown) in self.levels.iter().enumerate().take(denoise.bands.len()) {
            let floor = denoise.floor[b];
            let levels = [decibels(denoise.now[b]) - full, if floor < 0.0 { -200.0 } else { decibels(floor) - full }, denoise.gain[b]];
            for (shown, level) in shown.iter().zip(levels) { shown.store(level.to_bits(), Relaxed); }
        }
        self.bands.store(denoise.bands.len() as u32, Relaxed);
    }
}

impl Extension for Window {
    fn render(&self, canvas: &mut Canvas, model: &dyn Model, state: &ViewState, _: &str) -> Option<Vec<Hit>> {
        let mut p = Panel::new(canvas, model, state, &SPEC, &PARAMS, MINT);
        let well = p.well(Rect::new(16.0, 52.0, 300.0, 226.0));
        let y = |level: f32| well.y + well.h * ((level.clamp(-100.0, -10.0) + 10.0) / -90.0);
        let count = self.bands.load(Relaxed) as usize;
        let each = (well.w - 12.0) / count.max(1) as f32;
        for (b, band) in self.levels.iter().enumerate().take(count) {
            let [now, floor, gain] = [0, 1, 2].map(|k| f32::from_bits(band[k].load(Relaxed)));
            let x = well.x + 6.0 + b as f32 * each;
            let bar = |level: f32| Rect::new(x, y(level), each - 2.0, well.bottom() - y(level));
            p.c.fill_rect(bar(now), Color::rgb(0xffffff).with_alpha(34));
            p.c.fill_rect(bar(now + gain), MINT.with_alpha(190));
            if floor > -199.0 { p.c.fill_rect(Rect::new(x, y(floor), each - 2.0, 1.5), Color::rgb(0xf0a35e)); }
        }
        p.switch("removed", Rect::new(16.0, 292.0, 300.0, 28.0));
        // The one fader.
        let track = Rect::new(372.0, 66.0, 12.0, 210.0);
        let area = Rect::new(336.0, 52.0, 88.0, 240.0);
        let target = Target::Knob("amount".into());
        let look = State { hover: state.pressed.is_none() && state.mouse.is_some_and(|(x, y)| area.contains(x, y)), pressed: state.pressed.as_ref() == Some(&target), ..State::NORMAL };
        let top = track.bottom() - track.h * model.norm("amount");
        p.c.fill_rrect(track, 6.0, WELL);
        p.c.stroke_rrect(track.inset(0.5), 5.5, 1.0, EDGE);
        p.c.fill_rrect(Rect::new(track.x + 2.0, top, track.w - 4.0, track.bottom() - top - 2.0), 4.0, MINT.with_alpha(200));
        let cap = Rect::new(track.cx() - 26.0, top - 11.0, 52.0, 22.0);
        p.c.fill_rrect(Rect::new(cap.x, cap.y + 2.0, cap.w, cap.h), 6.0, Color::rgb(0).with_alpha(110));
        let face = Color::rgb(if look.pressed || look.hover { 0xf4f6fa } else { 0xdde1ea });
        p.c.fill_rect_gradient(cap, face, face.shade(-0.16), 6.0);
        p.c.fill_rect(Rect::new(cap.x + 8.0, cap.cy() - 0.75, cap.w - 16.0, 1.5), Color::rgb(0x2a2d35));
        let value = model.text("amount");
        p.c.text_center(Font::new(17).bold(), Rect::new(336.0, 294.0, 84.0, 24.0), TEXT, &value);
        p.c.text_center(Font::new(12), Rect::new(336.0, 20.0, 84.0, 16.0), MUTED, PARAMS[0].name);
        p.hits.push(Hit { r: area, t: target });
        Some(p.hits)
    }

    fn paint(&self, _: &mut Canvas, _: &dyn Model) {}
    fn click(&self, _: f32, _: f32, _: Option<&Arc<dyn GuiContext>>) -> bool { false }
}
