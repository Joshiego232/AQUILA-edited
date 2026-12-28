// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! ML Drum Synth: a drum machine whose twelve sounds are all made on the spot. Each has two circuits: a round one, as
//! the machines of 1980 had them, and a hard one, as those that came after. All twelve go through one amplifier, which
//! can be driven.

mod drums;
mod hit;
#[cfg(test)]
mod kits;
mod metal;
mod noises;
mod parts;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use aquila_fx::shape::{Bend, Shape};
use aquila_synths::control::{Scale, decibels, names, percent, time};
use aquila_synths::env::Glide;
use aquila_synths::filter::Centre;
use aquila_synths::half::Half;
use aquila_synths::keyboard::Keys;
use aquila_synths::panel::{EDGE, MUTED, Panel, TEXT, WELL};
use aquila_synths::{Instrument, Param, Player, STRETCH, Song, Spec, Synth};
use hit::{BELL, CLAP, CYMBAL, FOLLOWS, HAT, HOME, Hit, KICK, LOW, NAMES, OPEN, Patch, SNARE, SOUNDS, Set, Trace, sound};
use lemon_small_fx::view::{Hit as Place, Target};
use nih_plug::prelude::*;
use os_ui::{Color, Font, Rect};

/// The circuits run at twice the host's rate.
const OVER: usize = 2;
/// The settings each sound has, in this order.
const EACH: usize = 7;

const CHARACTERS: &[&str] = &["Round", "Hard"];

/// A number that needs no unit.
const fn plain(id: &'static str, name: &'static str, min: i32, max: i32, start: i32) -> Param {
    Param { id, name, scale: Scale::Even { min: min as f32, max: max as f32, steps: max - min, digits: 0, unit: "", low: "" }, start: start - min }
}

/// The settings of the twelve sounds, each with the shortest and longest decay and the one it starts on, and those of
/// the whole machine.
macro_rules! machine {
    ($($id:literal $name:literal $min:literal to $max:literal at $start:literal;)*) => { [
        $(
            names(concat!($id, "_character"), concat!($name, " character"), CHARACTERS, 0),
            plain(concat!($id, "_level"), concat!($name, " level"), 0, 100, 80),
            plain(concat!($id, "_tune"), concat!($name, " tune"), -12, 12, 0),
            time(concat!($id, "_decay"), concat!($name, " decay"), $min, $max, $start),
            plain(concat!($id, "_tone"), concat!($name, " tone"), 0, 100, 50),
            plain(concat!($id, "_snap"), concat!($name, " snap"), 0, 100, 50),
            plain(concat!($id, "_pan"), concat!($name, " pan"), -100, 100, 0),
        )*
        percent("drive", "Drive", 0, 100, 10),
        percent("accent", "Accent", 0, 100, 60),
        decibels("output", "Output", -24, 12, 0),
    ] };
}

const PARAMS: [Param; EACH * SOUNDS + 3] = machine! {
    "kick" "Kick" 60.0 to 3000.0 at 353;
    "snare" "Snare" 40.0 to 1500.0 at 282;
    "clap" "Clap" 80.0 to 2000.0 at 258;
    "rim" "Rim" 10.0 to 400.0 at 245;
    "hat" "Hat" 15.0 to 500.0 at 251;
    "open_hat" "Open hat" 60.0 to 3000.0 at 309;
    "low_tom" "Low tom" 60.0 to 3000.0 at 353;
    "mid_tom" "Mid tom" 60.0 to 3000.0 at 325;
    "high_tom" "High tom" 60.0 to 3000.0 at 298;
    "cymbal" "Cymbal" 150.0 to 8000.0 at 375;
    "cowbell" "Cowbell" 40.0 to 2000.0 at 361;
    "shaker" "Shaker" 30.0 to 800.0 at 237;
};

aquila_fx::describe!("ML Drum Synth", "A drum machine whose twelve sounds are all made on the spot", (980, 600), PARAMS);

/// The way out of the machine, for one side.
#[derive(Clone, Copy, Default)]
struct Way { drive: Bend, centre: Centre, top: Bend, down: Half, last: Bend }

pub struct DrumSynth {
    rate: f32,
    steps: Vec<i32>,
    patch: Patch,
    player: Player<Hit>,
    ways: [Way; 2],
    /// How far the amplifier is driven, and what brings it back to where it was.
    drive: [f32; 2],
    into: Glide,
    back: Glide,
    level: f32,
    output: Glide,
    /// Frames since the last voice.
    still: usize,
    /// The stroke the window shows.
    seen: u32,
    room: [Vec<f32>; 2],
}

/// What the sound tells the window: how loud each sound is, and the wave of the last stroke.
pub struct Picture { shown: [AtomicU32; SOUNDS], wave: [AtomicU32; Trace::LEN] }

impl Default for Picture {
    fn default() -> Self { Picture { shown: Default::default(), wave: std::array::from_fn(|_| AtomicU32::new(0)) } }
}

/// How far under the top the ceiling is.
const ROOM: f64 = 1.16;
/// The height of a sound that comes out of the driven amplifier as high as it went in.
const USUAL: f32 = 0.3;

impl DrumSynth {
    fn take(&mut self, steps: &[i32]) {
        self.steps.copy_from_slice(steps);
        let v = |k: usize| PARAMS[k].value(steps[k]);
        for (k, set) in self.patch.sounds.iter_mut().enumerate() {
            let v = |n: usize| v(EACH * k + n);
            *set = Set { hard: v(0) > 0.5, level: (v(1) / 80.0).powi(2), tune: v(2), decay: v(3) / 1000.0, tone: v(4) / 100.0, snap: v(5) / 100.0, pan: v(6) / 100.0 };
        }
        let all = EACH * SOUNDS;
        // Flatter waves are louder at the same height: that is taken back.
        let into = 0.1 + 30.0 * (v(all) / 100.0).powf(1.7);
        self.drive = [into, USUAL / (into * USUAL).tanh() * (1.0 + (into / 3.8).powf(1.4)).powf(-0.26)];
        self.patch.accent = v(all + 1) / 100.0;
        self.level = 10f32.powf(v(all + 2) / 20.0);
    }

    /// The knobs of the amplifier are where they were turned to.
    fn settle(&mut self) {
        [self.into, self.back] = self.drive.map(Glide::new);
        self.output = Glide::new(self.level);
    }
}

impl Synth for DrumSynth {
    const SPEC: &'static Spec = &SPEC;
    const PARAMS: &'static [Param] = &PARAMS;
    const ACCENT: Color = Color::rgb(0xe2564f);
    const CLAP_ID: &'static str = "com.aquila.studio.ml-drum-synth";
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::DrumMachine, ClapFeature::Drum, ClapFeature::Synthesizer, ClapFeature::Stereo];
    const VST3_ID: [u8; 16] = *b"AquilaMlDrumSyn1";
    const VST3_KIND: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Drum, Vst3SubCategory::Synth, Vst3SubCategory::Stereo];
    const KEYS: [u8; 7] = [HOME[SNARE], HOME[OPEN], HOME[LOW], HOME[CYMBAL], HOME[KICK], HOME[CLAP], HOME[BELL]];
    type Voice = Hit;
    type Picture = Picture;

    fn new(rate: f32) -> DrumSynth {
        let steps: Vec<i32> = PARAMS.iter().map(|p| p.start).collect();
        let mut synth = DrumSynth {
            rate, steps: steps.clone(), patch: Patch::default(), player: Player::new(rate * OVER as f32, SOUNDS), ways: Default::default(), drive: [1.0; 2], into: Glide::new(1.0), back: Glide::new(1.0),
            level: 1.0, output: Glide::new(1.0), still: 0, seen: 0, room: [vec![0.0; OVER * STRETCH], vec![0.0; OVER * STRETCH]],
        };
        synth.take(&steps);
        synth.reset();
        synth
    }

    fn reset(&mut self) {
        self.player.reset();
        self.ways = Default::default();
        self.settle();
    }

    fn set(&mut self, steps: &[i32], _: &Song) { if self.steps != steps { self.take(steps); } }
    fn player(&mut self) -> (&mut Player<Hit>, &Patch) { (&mut self.player, &self.patch) }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], picture: Option<&Picture>) {
        let frames = left.len();
        self.patch.watched = picture.is_some();
        for shown in &self.patch.shown { shown.set(0.0); }
        self.still = if self.player.playing() { 0 } else { self.still.saturating_add(frames) };
        if self.still as f32 > 0.25 * self.rate {
            [left, right].into_iter().for_each(|side| side.fill(0.0));
            self.settle();
        } else {
            let part = 1.0 - (-(frames as f32) / self.rate / FOLLOWS).exp();
            for (glide, to) in [(&mut self.into, self.drive[0]), (&mut self.back, self.drive[1]), (&mut self.output, self.level)] { glide.to(glide.now + (to - glide.now) * part, OVER * frames); }
            let [a, b] = &mut self.room;
            let (a, b) = (&mut a[..OVER * frames], &mut b[..OVER * frames]);
            a.fill(0.0);
            b.fill(0.0);
            self.player.render(&self.patch, a, b);
            for (k, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                let mut two = [[0.0; 2]; OVER];
                for (n, two) in two.iter_mut().enumerate() {
                    let (into, back, out) = (self.into.next(), self.back.next(), self.output.next());
                    *two = [a[OVER * k + n], b[OVER * k + n]];
                    for (x, way) in two.iter_mut().zip(&mut self.ways) {
                        let y = way.drive.clear(Shape::Soft, f64::from(*x * into)) * f64::from(back * out);
                        // The circuits lean to one side, and a loudspeaker should not.
                        let y = way.centre.run(y, f64::from(OVER as f32 * self.rate));
                        // Whatever is struck at once, it never goes over the top.
                        *x = (way.top.clear(Shape::Ceiling, y * ROOM) / ROOM) as f32;
                    }
                }
                for ((side, out), way) in [l, r].into_iter().enumerate().zip(&mut self.ways) {
                    // The way down swings a little over what is flat.
                    *out = way.last.clear(Shape::Ceiling, f64::from(way.down.down(two[0][side], two[1][side]))) as f32;
                }
            }
        }
        let Some(picture) = picture else { return };
        for (to, shown) in picture.shown.iter().zip(&self.patch.shown) { to.store(shown.get().to_bits(), Relaxed); }
        // An older stroke that still sounds does not come back.
        if let Some(hit) = self.player.newest().filter(|hit| hit.number.wrapping_sub(self.seen) < u32::MAX / 2) {
            self.seen = hit.number;
            let part = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16 as u16;
            for (to, [low, high]) in picture.wave.iter().zip(hit.trace.columns) { to.store(u32::from(part(low)) << 16 | u32::from(part(high)), Relaxed); }
        }
    }

    fn draw(p: &mut Panel, picture: &Picture) {
        let accent = Self::ACCENT;
        // The last stroke.
        let well = p.well(Rect::new(196.0, 12.0, 530.0, 62.0));
        let height = |v: f32| well.cy() - v.signum() * (v.abs() / 0.36).min(1.0).powf(0.7) * (well.h * 0.5 - 3.0);
        let place = |k: usize| well.x + 4.0 + (well.w - 8.0) * k as f32 / (Trace::LEN - 1) as f32;
        let columns = picture.wave.each_ref().map(|v| { let v = v.load(Relaxed); [(v >> 16) as u16, v as u16].map(|v| f32::from(v as i16) / 32767.0) });
        p.c.line(well.x + 4.0, well.cy(), well.right() - 4.0, well.cy(), 1.0, EDGE);
        let mut face: Vec<(f32, f32)> = columns.iter().enumerate().map(|(k, c)| (place(k), height(c[1]) - 0.5)).collect();
        face.extend(columns.iter().enumerate().rev().map(|(k, c)| (place(k), height(c[0]) + 0.5)));
        p.c.fill_polygon(&face, accent);
        for (id, x) in [("drive", 778.0), ("accent", 850.0), ("output", 922.0)] { p.knob(id, x, 43.0, 15.0); }
        // What a row is stands once, at its left.
        let name = |p: &mut Panel, y: f32, name: &str| p.c.text_right(Font::new(12), LEFT - 14.0, y - 8.0, MUTED, name);
        for (n, character) in CHARACTERS.iter().enumerate() { name(p, light(0, n).cy(), character); }
        for (row, knobs) in ["Level", "Tune", "Decay", "Tone", "Snap", "Pan"].into_iter().enumerate() { name(p, line(row), knobs); }
        for k in 0..SOUNDS {
            let strip = strip(k);
            p.c.fill_rrect(strip, 8.0, Color::rgb(0x2d2f36));
            let id = |n: usize| PARAMS[EACH * k + n].id;
            for n in 0..CHARACTERS.len() {
                let (r, on) = (light(k, n), p.value(id(0)).round() as usize == n);
                p.c.fill_rrect(r, 4.0, if on { accent } else { WELL });
                p.hits.push(Place { r, t: Target::Choice(id(0).into(), n as i32) });
            }
            for row in 0..EACH - 1 { p.knob_as(id(row + 1), "", strip.cx(), line(row), 13.0); }
            // Its pad, as bright as it is loud.
            let loud = (f32::from_bits(picture.shown[k].load(Relaxed)) / 0.25).clamp(0.0, 1.0).sqrt();
            let pad = pad(k);
            p.c.fill_rect_gradient(pad, Color::rgb(0x4a4e5a).mix(accent, loud), Color::rgb(0x3b3e48).mix(accent.shade(-0.12), loud), 6.0);
            p.c.text_center(Font::new(13).bold(), pad, TEXT, NAMES[k]);
        }
    }

    fn draw_keys(p: &mut Panel, keys: &Keys) {
        for k in 0..SOUNDS {
            if (0..128).any(|key| sound(key) == k && keys.lit(key)) { p.c.stroke_rrect(pad(k).inset(0.75), 5.5, 1.5, TEXT.with_alpha(150)); }
        }
    }

    fn key_at(x: f32, y: f32) -> Option<(u8, f32)> {
        (0..SOUNDS).find(|k| pad(*k).contains(x, y)).map(|k| { let pad = pad(k); (HOME[k], (0.35 + 0.65 * (y - pad.y) / pad.h).clamp(0.0, 1.0)) })
    }
}

/// Where the strips begin, and how wide each is with the gap after it.
const LEFT: f32 = 62.0;
const STEP: f32 = 74.2;

/// The strip of a sound; the hats, the toms and what follows them stand a little apart.
fn strip(k: usize) -> Rect {
    let apart = [HAT, LOW, CYMBAL].into_iter().filter(|first| k >= *first).count();
    Rect::new(LEFT + k as f32 * STEP + 6.0 * apart as f32, 86.0, STEP - 5.0, 506.0)
}
/// The light of one of a sound's two characters.
fn light(k: usize, n: usize) -> Rect { let strip = strip(k); Rect::new(strip.x + 6.0, strip.y + 6.0 + 17.0 * n as f32, strip.w - 12.0, 15.0) }
/// The middle of a row of knobs.
fn line(row: usize) -> f32 { 157.0 + 68.0 * row as f32 }
fn pad(k: usize) -> Rect { let strip = strip(k); Rect::new(strip.x + 4.0, strip.bottom() - 53.0, strip.w - 8.0, 49.0) }

pub type MlDrumSynth = Instrument<DrumSynth>;

#[cfg(not(feature = "linked"))]
nih_export_clap!(MlDrumSynth);
#[cfg(not(feature = "linked"))]
nih_export_vst3!(MlDrumSynth);
os_plugkit::linked_clap_entry!(MlDrumSynth);
