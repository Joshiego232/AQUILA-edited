// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A voice heard while it sings. What the microphone hands over goes straight into the next block of the output, past
//! the song's mixer and its queue: nothing can be shorter but a cable. On the way the room's noise is taken out, a
//! howl is cut, the pitch is corrected, the level evened, and an echo and a hall are added. What is recorded is the
//! microphone itself.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use aquila_fx::Effect;
use aquila_fx::denoise::Denoise;
use aquila_fx::filter::{Svf, Tuning};
use aquila_fx::hall::Hall;
use os_dsp::snaptune::SnapTune;
use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex};

use crate::capture::{Input, Ring};

/// What the person at the microphone chose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    /// How firmly the voice is drawn to the notes, 0 to 1.
    pub tune: f32,
    pub key: u8,
    pub scale: u8,
    /// Whether the voice comes back out of the loudspeaker, how loud, and how much echo and hall it has.
    pub heard: bool,
    pub level: f32,
    pub echo: f32,
    /// The loudspeaker stands in the room, where the microphone hears it too.
    pub open: bool,
    /// On an output of its own with two microphones, put voice 1 on left and voice 2 on right.
    pub split: bool,
    /// A quarter note, in seconds.
    pub beat: f32,
}

impl Default for Sound {
    fn default() -> Self { Sound { tune: 1.0, key: 0, scale: 0, heard: true, level: 0.8, echo: 0.3, open: false, split: false, beat: 0.5 } }
}

/// What the voice is doing now, for the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    /// The pitch that is sung and the one it was moved to, in semitones as MIDI counts them; 0 without one.
    pub sung: f32,
    pub tuned: f32,
    /// The loudest of the last moment, 0 to 1.
    pub level: f32,
    /// From the microphone to the ear, in seconds, as the two devices tell it; 0 while it is not known.
    pub delay: f32,
}

#[derive(Default)]
struct Shown { sung: AtomicU32, tuned: AtomicU32, level: AtomicU32, delay: AtomicU32, howls: AtomicU32, holes: std::sync::atomic::AtomicU64, margin: AtomicU32 }

#[derive(Default)]
struct Shown2 { sung: AtomicU32, tuned: AtomicU32, level: AtomicU32 }

const NO_SECOND: u32 = u32::MAX;

struct Chains {
    first: Chain,
    second: Option<Chain>,
    /// What the song beside the voice is turned down to.
    song: f32,
}

pub struct LiveVoice {
    on: AtomicBool,
    /// It has an output of its own (`add_aside`) and is not in the song's.
    aside: AtomicBool,
    /// While a delay measurement runs, the voice does not come back and the probe drives the sweep.
    probe_active: AtomicBool,
    asio: AtomicBool,
    first: AtomicU32,
    second: AtomicU32,
    rate: AtomicU32,
    out_rate: AtomicU32,
    software_frames: AtomicU32,
    measured: AtomicU32,
    ring: Ring,
    ring2: Ring,
    /// How many frames had come in when this block did, and when its first was in the air.
    clock: Mutex<Option<(u64, Instant)>>,
    come: std::sync::atomic::AtomicU64,
    sound: Mutex<Sound>,
    shown: Shown,
    shown2: Shown2,
    chain: Mutex<Option<Box<Chains>>>,
    probe: Arc<Mutex<Option<crate::delay_probe::ProbeIo>>>,
}

/// The one voice.
pub fn voice() -> &'static LiveVoice {
    static VOICE: OnceLock<LiveVoice> = OnceLock::new();
    VOICE.get_or_init(LiveVoice::new)
}

impl LiveVoice {
    fn new() -> LiveVoice {
        LiveVoice {
            on: AtomicBool::new(false), aside: AtomicBool::new(false), probe_active: AtomicBool::new(false),
            asio: AtomicBool::new(false), first: AtomicU32::new(0), second: AtomicU32::new(NO_SECOND), rate: AtomicU32::new(0), out_rate: AtomicU32::new(48_000),
            software_frames: AtomicU32::new(0), measured: AtomicU32::new(0), ring: Ring::new(1 << 16), ring2: Ring::new(1 << 16),
            clock: Mutex::new(None), come: Default::default(), sound: Mutex::new(Sound::default()), shown: Shown::default(), shown2: Shown2::default(),
            chain: Mutex::new(None), probe: Arc::new(Mutex::new(None)),
        }
    }

    pub fn on(&self) -> bool { self.on.load(Acquire) }

    pub fn has_second(&self) -> bool { self.second.load(Acquire) != NO_SECOND }

    /// From here on `input` is heard, on an output that runs at `rate`.
    pub fn start(&self, input: &Input, rate: u32, sound: Sound) {
        self.start_duet(input, None, rate, sound);
    }

    /// From here on `input` (and optionally a second channel on the same device) is heard, on an output at `rate`.
    pub fn start_duet(&self, input: &Input, second: Option<u16>, rate: u32, sound: Sound) {
        self.on.store(false, Release);
        self.probe_active.store(false, Release);
        *self.probe.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.set(sound);
        let second = second.filter(|&ch| ch != input.first);
        // The interface may wait for the callbacks; they never wait for it.
        let mut chain = self.chain.lock().unwrap_or_else(|e| e.into_inner());
        self.ring.clear();
        self.ring2.clear();
        *self.clock.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.asio.store(input.asio, Relaxed);
        self.first.store(input.first.into(), Relaxed);
        self.second.store(second.map_or(NO_SECOND, u32::from), Relaxed);
        self.rate.store(0, Relaxed);
        self.out_rate.store(rate.max(8_000), Relaxed);
        self.measured.store(0, Relaxed);
        self.come.store(0, Relaxed);
        for shown in [&self.shown.sung, &self.shown.tuned, &self.shown.level, &self.shown.delay, &self.shown.howls] { shown.store(0, Relaxed); }
        for shown in [&self.shown2.sung, &self.shown2.tuned, &self.shown2.level] { shown.store(0, Relaxed); }
        self.shown.holes.store(0, Relaxed);
        let rate = rate.max(8_000);
        let first = Chain::new(rate, sound);
        let second = second.map(|_| Chain::new(rate, sound));
        self.shown.margin.store(first.read.margin as u32, Relaxed);
        self.software_frames.store(first.tune.latency() + first.read.margin as u32, Relaxed);
        *chain = Some(Box::new(Chains { first, second, song: 1.0 }));
        self.on.store(true, Release);
    }

    /// Whether an output of its own plays it from here on; `start` then has that one's rate.
    pub fn aside(&self, on: bool) { self.aside.store(on, Release); }

    pub fn stop(&self) {
        self.on.store(false, Release);
        self.probe_active.store(false, Release);
        self.second.store(NO_SECOND, Release);
        *self.probe.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.measured.store(0, Relaxed);
        for shown in [&self.shown2.sung, &self.shown2.tuned, &self.shown2.level] { shown.store(0, Relaxed); }
        self.aside(false);
        *self.chain.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn set(&self, sound: Sound) { *self.sound.lock().unwrap_or_else(|e| e.into_inner()) = sound; }

    pub fn measured_delay(&self) -> Option<f32> {
        let s = f32::from_bits(self.measured.load(Relaxed));
        (s > 0.0).then_some(s)
    }

    pub fn set_measured_delay(&self, seconds: Option<f32>) {
        self.measured.store(seconds.filter(|&s| s > 0.0 && s.is_finite()).unwrap_or(0.0).to_bits(), Relaxed);
    }

    pub fn start_delay_probe(&'static self) -> Result<crate::delay_probe::Job, String> {
        if !self.on() { return Err("Connect a microphone to sing".to_owned()); }
        if self.probe_active.load(Acquire) { return Err("Measuring the delay...".to_owned()); }
        let out_rate = self.out_rate.load(Relaxed).max(8_000);
        let software_frames = self.software_frames.load(Relaxed);
        let calculated_s = {
            let d = f32::from_bits(self.shown.delay.load(Relaxed));
            (d > 0.0).then_some(f64::from(d))
        };
        let io = crate::delay_probe::ProbeIo::new(out_rate, software_frames, calculated_s);
        *self.probe.lock().unwrap_or_else(|e| e.into_inner()) = Some(io);
        self.probe_active.store(true, Release);
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        std::thread::Builder::new().name("delay probe".into()).spawn(move || {
            let outcome = crate::delay_probe::run_protocol(
                |f| {
                    if let Ok(mut guard) = self.probe.lock()
                        && let Some(io) = guard.as_mut()
                    {
                        f(io);
                    }
                },
                || self.rate.load(Relaxed).max(self.out_rate.load(Relaxed)),
                &cancel_bg,
                || {
                    self.probe_active.store(false, Release);
                    if let Ok(mut guard) = self.probe.lock() { *guard = None; }
                },
            );
            let _ = tx.send(outcome);
        }).map_err(|e| {
            self.probe_active.store(false, Release);
            *self.probe.lock().unwrap_or_else(|e| e.into_inner()) = None;
            e.to_string()
        })?;
        Ok(crate::delay_probe::Job::new(rx, cancel))
    }

    pub fn told(&self) -> Told {
        let of = |shown: &AtomicU32| f32::from_bits(shown.load(Relaxed));
        Told { sung: of(&self.shown.sung), tuned: of(&self.shown.tuned), level: of(&self.shown.level), delay: of(&self.shown.delay) }
    }

    pub fn told_second(&self) -> Told {
        let of = |shown: &AtomicU32| f32::from_bits(shown.load(Relaxed));
        Told { sung: of(&self.shown2.sung), tuned: of(&self.shown2.tuned), level: of(&self.shown2.level), delay: of(&self.shown.delay) }
    }

    /// How many howls were cut since it began.
    pub fn howls(&self) -> u32 { self.shown.howls.load(Relaxed) }

    /// How many holes (`Reader::take` starvation or device `Xrun`) happened since it began.
    pub fn holes(&self) -> u64 { self.shown.holes.load(Relaxed) }

    /// Current `Reader` reserve margin in frames (grows automatically after a hole).
    pub fn margin(&self) -> u32 { self.shown.margin.load(Relaxed) }

    /// Counts a device `Xrun` reported by an input or output callback while the live voice is running.
    pub fn record_xrun(&self) {
        if self.on() { self.shown.holes.fetch_add(1, Relaxed); }
    }

    /// A block of the input device: `at(channel, frame)`, its first frame heard at `heard_at`. The device's callback
    /// calls it; it neither waits nor allocates.
    pub fn push(&self, asio: bool, rate: u32, frames: usize, heard_at: Option<Instant>, at: impl Fn(usize, usize) -> f32) {
        if !self.on() || self.asio.load(Relaxed) != asio { return; }
        self.rate.store(rate.max(1), Relaxed);
        let first = self.first.load(Relaxed) as usize;
        if self.probe_active.load(Acquire) {
            if let Ok(mut guard) = self.probe.try_lock()
                && let Some(io) = guard.as_mut()
            {
                io.push_input(rate, frames, Instant::now(), |k| {
                    let v = at(first, k);
                    if v.is_finite() { v } else { 0.0 }
                });
            }
            return;
        }
        let put = self.ring.push_with(2 * frames, |k| { let v = at(first, k / 2); if v.is_finite() { v } else { 0.0 } }) / 2;
        let second = self.second.load(Relaxed);
        if second != NO_SECOND {
            let sec = second as usize;
            let _ = self.ring2.push_with(2 * frames, |k| { let v = at(sec, k / 2); if v.is_finite() { v } else { 0.0 } });
        }
        let before = self.come.fetch_add(put as u64, Relaxed);
        if let (Some(heard_at), Ok(mut clock)) = (heard_at, self.clock.try_lock()) { *clock = Some((before, heard_at)); }
    }

    /// Adds the voice to a block of the output, interleaved stereo, whose first frame is heard at `plays_at`. The
    /// device's callback calls it.
    pub fn add(&self, stereo: &mut [f32], plays_at: Option<Instant>) {
        if !self.aside.load(Acquire) { self.sing(stereo, plays_at); }
    }

    /// The same for the output that is the voice's own (`aside`). It stays as loud as it is, whatever the room plays; a howl is
    /// still cut.
    pub fn add_aside(&self, stereo: &mut [f32], plays_at: Option<Instant>) {
        if self.aside.load(Acquire) { self.sing(stereo, plays_at); }
    }

    fn sing(&self, stereo: &mut [f32], plays_at: Option<Instant>) {
        if !self.on() { return; }
        if self.probe_active.load(Acquire) {
            if let Ok(mut guard) = self.probe.try_lock()
                && let Some(io) = guard.as_mut()
            {
                io.fill_output(stereo, Instant::now());
            } else {
                stereo.fill(0.0);
            }
            return;
        }
        let Ok(mut chains) = self.chain.try_lock() else { return };
        let Some(chains) = chains.as_mut() else { return };
        if let Ok(sound) = self.sound.try_lock() {
            chains.first.sound = *sound;
            if let Some(sec) = chains.second.as_mut() { sec.sound = *sound; }
        }
        // `Room` weighs what the microphone hears against all that is sent. On an output of its own the song is not in that:
        // it took the music in the room for the voice coming back, and took the voice away. There the desk says how loud it is.
        let aside = self.aside.load(Relaxed);
        let split = aside && chains.first.sound.split;
        chains.first.sound.open &= !aside;
        chains.first.apart = aside;
        if let Some(sec) = chains.second.as_mut() { sec.sound.open &= !aside; sec.apart = aside; }
        let from = self.rate.load(Relaxed);
        if from == 0 { return; }
        let mut holes = 0u64;
        for part in stereo.chunks_mut(2 * MOST) {
            let frames = part.len() / 2;
            let h1 = chains.first.analyze_block(frames, &self.ring, from);
            // Where the voice may not get louder the song gets quieter, and the desk or the loudspeaker makes up for both.
            let (song, slow) = (if aside { 1.0 } else { chains.first.song() }, 1.0 / (0.4 * chains.first.rate));
            if song < 1.0 || chains.song < 0.999 {
                for two in part.chunks_exact_mut(2) {
                    chains.song += (song - chains.song) * slow;
                    for x in two { *x *= chains.song; }
                }
            }
            if let Some(sec) = chains.second.as_mut() {
                let h2 = sec.analyze_block(frames, &self.ring2, from);
                let duck = bleed_targets(&chains.first, sec);
                let shared_room = chains.first.sound.open.then(|| chains.first.room.share + sec.room.share);
                let own1 = chains.first.finish_block(frames, duck[0], shared_room);
                let own2 = sec.finish_block(frames, duck[1], shared_room);
                if split {
                    for ((out, v1), v2) in part.chunks_exact_mut(2)
                        .zip(chains.first.pair[..2 * frames].chunks_exact(2))
                        .zip(sec.pair[..2 * frames].chunks_exact(2))
                    {
                        out[0] = soft(out[0] + 0.5 * (v1[0] + v1[1]));
                        out[1] = soft(out[1] + 0.5 * (v2[0] + v2[1]));
                    }
                } else {
                    for ((out, v1), v2) in part.chunks_exact_mut(2)
                        .zip(chains.first.pair[..2 * frames].chunks_exact(2))
                        .zip(sec.pair[..2 * frames].chunks_exact(2))
                    {
                        for k in 0..2 { out[k] = soft(out[k] + v1[k] + v2[k]); }
                    }
                }
                if chains.first.sound.open {
                    let own_all = own1 + own2;
                    chains.first.room.send(part, own_all);
                    sec.room.send(part, own_all);
                }
                holes += h1 + h2;
            } else {
                let own1 = chains.first.finish_block(frames, 1.0, None);
                for (out, v1) in part.chunks_exact_mut(2).zip(chains.first.pair[..2 * frames].chunks_exact(2)) {
                    for k in 0..2 { out[k] = soft(out[k] + v1[k]); }
                }
                if chains.first.sound.open { chains.first.room.send(part, own1); }
                holes += h1;
            }
        }
        if holes > 0 { self.shown.holes.fetch_add(holes, Relaxed); }
        let max_margin = chains.first.read.margin.max(chains.second.as_ref().map_or(0, |s| s.read.margin));
        self.shown.margin.store(max_margin as u32, Relaxed);
        self.software_frames.store(chains.first.tune.latency() + chains.first.read.margin as u32, Relaxed);
        let show = |shown: &AtomicU32, v: f32| shown.store(v.to_bits(), Relaxed);
        show(&self.shown.sung, chains.first.pitch[0]);
        show(&self.shown.tuned, chains.first.pitch[1]);
        show(&self.shown.level, chains.first.peak);
        if let Some(sec) = chains.second.as_ref() {
            show(&self.shown2.sung, sec.pitch[0]);
            show(&self.shown2.tuned, sec.pitch[1]);
            show(&self.shown2.level, sec.peak);
            self.shown.howls.store(chains.first.howl.count + sec.howl.count, Relaxed);
        } else {
            show(&self.shown2.sung, 0.0);
            show(&self.shown2.tuned, 0.0);
            show(&self.shown2.level, 0.0);
            self.shown.howls.store(chains.first.howl.count, Relaxed);
        }
        if let (Some(plays_at), Ok(clock)) = (plays_at, self.clock.try_lock()) && let Some((index, heard_at)) = *clock {
            // The frame that this block began with, by its place in all that has come.
            let left = self.ring.waiting_frames() as f64 + (stereo.len() / 2) as f64 * f64::from(from) / f64::from(chains.first.rate);
            let place = self.come.load(Relaxed) as f64 - left - index as f64;
            let heard = place / f64::from(from);
            let gap = plays_at.saturating_duration_since(heard_at).as_secs_f64() - heard + f64::from(chains.first.tune.latency()) / f64::from(chains.first.rate);
            if (0.0..1.0).contains(&gap) {
                let old = f64::from(f32::from_bits(self.shown.delay.load(Relaxed)));
                show(&self.shown.delay, if old == 0.0 { gap } else { old + (gap - old) * 0.05 } as f32);
            }
        }
    }
}

/// The longest block that is worked at once.
const MOST: usize = 2048;

struct Chain {
    rate: f32,
    sound: Sound,
    read: Reader,
    low: Svf,
    low_cut: Tuning,
    clean: Denoise,
    howl: Howl,
    tune: SnapTune,
    squeeze: Squeeze,
    space: Space,
    room: Room,
    /// The gains as they glide: the voice, and what follows it.
    gain: [f32; 2],
    mono: Vec<f32>,
    other: Vec<f32>,
    pair: Vec<f32>,
    pitch: [f32; 2],
    unvoiced: u32,
    peak: f32,
    env: f32,
    block_rms: f32,
    duck: f32,
    /// The most it is raised by now, which `Room` says.
    most: f32,
    /// After a howl it takes a step back, and comes forward again slowly.
    back: f32,
    howls: u32,
    /// How loud the microphone is and was, and for how long it has been loud without a breath.
    loud: [f32; 2],
    breathless: f32,
    /// It has an output of its own.
    apart: bool,
}

impl Chain {
    fn new(rate: u32, sound: Sound) -> Chain {
        let hz = rate as f32;
        let mut clean = Denoise::new(hz);
        // Two fifths of the way: enough for a room, and nothing of the voice.
        clean.set(&[40, 0], true);
        Chain {
            rate: hz, sound, read: Reader::default(), low: Svf::default(), low_cut: Tuning::flat(85.0, f64::from(rate)), clean, howl: Howl::new(hz),
            tune: SnapTune::new(rate, [u16::MAX, sound.key.into(), sound.scale.into(), 2], 1), squeeze: Squeeze::default(), space: Space::new(hz), room: Room::new(hz),
            gain: [0.0; 2], mono: vec![0.0; MOST], other: vec![0.0; MOST], pair: vec![0.0; 2 * MOST], pitch: [0.0; 2], unvoiced: 0, peak: 0.0,
            env: 0.0, block_rms: 0.0, duck: 1.0, most: if sound.open { 0.1 } else { 4.0 }, back: 1.0, howls: 0, loud: [0.0; 2], breathless: 0.0, apart: false,
        }
    }

    fn analyze_block(&mut self, frames: usize, ring: &Ring, from: u32) -> u64 {
        let mono = &mut self.mono[..frames];
        let hole = u64::from(self.read.take(mono, ring, f64::from(from) / f64::from(self.rate)));
        if self.sound.open { self.room.hear(mono); }
        self.peak = mono.iter().fold(self.peak * (-(frames as f32) / (0.15 * self.rate)).exp(), |peak, x| peak.max(x.abs()));
        let mut sq = 0.0f32;
        for x in mono.iter_mut() {
            let hp = self.low.high(&self.low_cut, f64::from(*x)) as f32;
            *x = hp;
            sq += hp * hp;
        }
        self.block_rms = (sq / frames.max(1) as f32).sqrt();
        let dt = frames as f32 / self.rate;
        let coeff = if self.block_rms > self.env { (dt / 0.005).min(1.0) } else { (dt / 0.04).min(1.0) };
        self.env += (self.block_rms - self.env) * coeff;
        let other = &mut self.other[..frames];
        other.fill(0.0);
        self.clean.process(mono, other, None, None);
        if self.sound.heard { for x in mono.iter_mut() { *x = self.howl.cut(*x); } }
        let pair = &mut self.pair[..2 * frames];
        for (two, x) in pair.chunks_exact_mut(2).zip(mono.iter()) { two.fill(*x); }
        // It listens even while it corrects nothing: the screen shows the pitch.
        self.tune.configure(self.sound.tune.max(0.0), self.sound.key, self.sound.scale, 2, 1, true);
        match self.tune.process_with_pitch(pair) {
            Some(pitch) if pitch.voiced() => (self.pitch, self.unvoiced) = ([pitch.input, pitch.output], 0),
            Some(_) => { self.unvoiced += frames as u32; }
            None => {}
        }
        if self.unvoiced as f32 > 0.05 * self.rate { self.pitch = [0.0; 2]; }
        hole
    }

    /// How loud the voice is to be: 1 is as it comes.
    fn wanted(&self) -> f32 { self.sound.level * self.sound.level * 1.6 }

    /// What the song is to be turned down to for the voice to stand over it as it was asked to.
    fn song(&self) -> f32 {
        let wanted = self.wanted();
        if !self.sound.heard || wanted <= 0.0 { return 1.0; }
        let over = (FULL / wanted).min(1.0);
        // A voice as it comes from a microphone that is set right is raised by 2 dB, and not before the room is known.
        let held = if self.sound.open && self.room.told > 0 { (self.room.most / (1.3 * wanted.min(FULL))).min(1.0) } else { 1.0 };
        (over * held).max(0.3)
    }

    /// With the pitch corrected what goes round and round has no frequency of its own, and nothing to cut out. But it fills the
    /// microphone and takes no breath, which nobody who sings can do.
    fn brake(&mut self, long: f32) {
        let power = self.block_rms * self.block_rms;
        self.loud[0] += (power - self.loud[0]) * (long / 0.05).min(1.0);
        self.loud[1] = self.loud[0].max(self.loud[1] * (-long / 0.7).exp());
        // -13 dB: louder than a voice should come, and 8 dB is what a breath takes.
        if self.loud[0] < 0.05 || self.loud[0] < 0.16 * self.loud[1] { self.breathless = 0.0; return; }
        self.breathless += long;
        if self.breathless > 0.7 { self.back = (self.back * 0.71).max(0.125); self.breathless = 0.45; }
    }

    fn finish_block(&mut self, frames: usize, duck_target: f32, shared_room: Option<f32>) -> f32 {
        let level = self.wanted().min(if self.apart { f32::MAX } else { FULL });
        // What may come round again is the gain of this very moment. Held against the most that a whisper is raised by, a loud
        // voice lost 9 dB and more that nothing asked for.
        let long = frames as f32 / self.rate;
        let most = match shared_room {
            _ if !self.sound.open => 4.0,
            Some(share) => self.room.most_shared(long, share),
            None => self.room.most(long),
        }.min(4.0);
        // 3 dB for every howl, 18 at most; a quarter of a dB comes back every second.
        self.back = (self.back * (0.0288 * long).exp()).min(1.0);
        self.brake(long);
        while self.howls != self.howl.count {
            self.howls = self.howls.wrapping_add(1);
            let certain = self.howl.guesses == 0;
            self.howl.guesses = self.howl.guesses.saturating_sub(1);
            self.back = (self.back * if certain { 0.71 } else { 0.84 }).max(0.125);
            // The loudspeaker is nearer than it was taken for.
            self.room.share = (self.room.share * 1.2).min(2.0);
        }
        let wanted = if self.sound.heard { [level * self.back, self.sound.echo * self.sound.echo] } else { [0.0; 2] };
        let glide = 1.0 / (0.02 * self.rate);
        let duck_down = 1.0 / (0.015 * self.rate);
        let duck_up = 1.0 / (0.002 * self.rate);
        self.space.beat(self.sound.beat);
        let mut own = 0.0;
        for two in self.pair[..2 * frames].chunks_exact_mut(2) {
            for (gain, wanted) in self.gain.iter_mut().zip(wanted) { *gain += (wanted - *gain).clamp(-glide, glide); }
            if duck_target < self.duck {
                self.duck = (self.duck - duck_down).max(duck_target);
            } else if duck_target > self.duck {
                self.duck = (self.duck + duck_up).min(duck_target);
            }
            let input = if self.duck == 1.0 { two[0] } else { two[0] * self.duck };
            self.most += (most - self.most).clamp(-4.0 * glide, 4.0 * glide);
            let dry = input * (self.squeeze.gain(input, self.rate) * self.gain[0]).min(self.most);
            let wet = self.space.around(dry);
            let voice = wet.map(|wet| dry + wet * self.gain[1]);
            own += (voice[0] * voice[0] + voice[1] * voice[1]) * 0.5;
            two[0] = voice[0];
            two[1] = voice[1];
        }
        own
    }
}

/// Ducks a microphone that sits at least 10 dB below the other while following the same note (bleed).
/// Releases immediately once its singer attacks (consonant or different pitch).
fn bleed_targets(a: &Chain, b: &Chain) -> [f32; 2] {
    const TEN_DB: f32 = 0.316_227_77;
    const MIN_SINGING: f32 = 0.005;
    let same_pitch = a.pitch[0] > 0.0 && b.pitch[0] > 0.0 && (a.pitch[0] - b.pitch[0]).abs() < 0.85;
    if !same_pitch { return [1.0, 1.0]; }
    if a.env > MIN_SINGING && b.block_rms <= a.env * TEN_DB && b.env <= a.env * TEN_DB {
        [1.0, 0.1]
    } else if b.env > MIN_SINGING && a.block_rms <= b.env * TEN_DB && a.env <= b.env * TEN_DB {
        [0.1, 1.0]
    } else {
        [1.0, 1.0]
    }
}

/// The song and the voice together may pass full scale: what lies over 0.8 is rounded off.
fn soft(x: f32) -> f32 {
    let over = x.abs() - 0.8;
    if over <= 0.0 { x } else { (0.8 + 0.2 * (over / 0.2).tanh()).copysign(x) }
}

/// Takes the microphone's samples at the output's pace. The two may run on clocks of their own, and their blocks come
/// at moments of their own: it keeps as little waiting as they let it.
struct Reader {
    past: [f32; 4],
    at: f64,
    /// Frames that have to be left over after a block. Grows when they once were not enough.
    margin: usize,
    lowest: usize,
    blocks: u32,
    lean: f64,
    runs: bool,
    fade: f32,
}

impl Default for Reader {
    fn default() -> Self { Reader { past: [0.0; 4], at: 0.0, margin: 24, lowest: usize::MAX, blocks: 0, lean: 0.0, runs: false, fade: 0.0 } }
}

impl Reader {
    fn take(&mut self, out: &mut [f32], ring: &Ring, ratio: f64) -> bool {
        let need = (out.len() as f64 * ratio * 1.005 + self.at).ceil() as usize + 1;
        let waiting = ring.waiting_frames();
        let mut hole = false;
        if !self.runs && waiting >= need + self.margin {
            // What is older is of no use to anybody.
            ring.keep_latest_frames(need + self.margin);
            (self.runs, self.lowest, self.blocks, self.lean) = (true, usize::MAX, 0, 0.0);
        } else if self.runs && waiting < need {
            self.runs = false;
            hole = true;
            self.margin = (self.margin + out.len() / 4 + 8).min(2 * out.len() + 64);
        }
        let step = ratio * (1.0 + self.lean);
        for x in out.iter_mut() {
            if self.runs {
                self.at += step;
                while self.at >= 1.0 {
                    self.at -= 1.0;
                    if let Some(frame) = ring.pop_frame() { self.past.rotate_left(1); self.past[3] = frame[0]; }
                }
            }
            self.fade = if self.runs { (self.fade + 1.0 / 96.0).min(1.0) } else { (self.fade - 1.0 / 96.0).max(0.0) };
            let ([a, b, c, d], t) = (self.past, self.at as f32);
            let bend = [0.5 * (d - a) + 1.5 * (b - c), a - 2.5 * b + 2.0 * c - 0.5 * d, 0.5 * (c - a)];
            *x = (((bend[0] * t + bend[1]) * t + bend[2]) * t + b) * self.fade;
        }
        if !self.runs { return hole; }
        self.lowest = self.lowest.min(ring.waiting_frames());
        self.blocks += 1;
        if self.blocks == 64 {
            let spare = self.lowest as f64 - self.margin as f64;
            if spare > (2 * out.len()) as f64 { ring.keep_latest_frames(need + self.margin); }
            // A little faster or slower, by less than anybody hears, until as much waits as has to.
            self.lean = (spare / (64.0 * out.len() as f64 * ratio)).clamp(-0.003, 0.003);
            (self.lowest, self.blocks) = (usize::MAX, 0);
        }
        hole
    }
}

/// With the song beside it the voice is raised by 3 dB at most: the rest is taken from the song, and nothing clips.
const FULL: f32 = 1.41;
/// One in so many of the moments that tell how near the loudspeaker is has nobody singing in it.
const QUIETEST: usize = 12;
/// What lies between those and all of them.
const BIAS: f32 = 1.5;

/// Holds the loud moments and lifts the quiet ones.
#[derive(Default)]
struct Squeeze { heard: f32 }

impl Squeeze {
    /// What `x` is raised by.
    fn gain(&mut self, x: f32, rate: f32) -> f32 {
        let power = x * x;
        self.heard += (power - self.heard) * if power > self.heard { 1.0 / (0.004 * rate) } else { 1.0 / (0.12 * rate) };
        // 3:1 over -28 dB, and 9 dB more of everything.
        let over = (10.0 * self.heard.max(1e-9).log10() + 28.0).max(0.0);
        10f32.powf((9.0 - over * 0.667) / 20.0)
    }
}

/// An echo from side to side, and a hall.
struct Space {
    rate: f32,
    echo: [Vec<f32>; 2],
    at: usize,
    long: usize,
    dull: [f32; 2],
    hall: Hall,
}

impl Space {
    fn new(rate: f32) -> Space {
        let mut space = Space { rate, echo: [vec![0.0; rate as usize], vec![0.0; rate as usize]], at: 0, long: 1, dull: [0.0; 2], hall: Hall::new(rate, 1.0) };
        space.beat(0.5);
        space
    }

    /// The echo comes on the beat, between 0.16 and 0.42 s after the voice.
    fn beat(&mut self, quarter: f32) {
        let mut time = if quarter.is_finite() { quarter.clamp(0.1, 3.0) * 0.75 } else { 0.35 };
        while time > 0.42 { time *= 0.5; }
        self.long = ((time.max(0.12) * self.rate) as usize).clamp(1, self.echo[0].len() - 1);
    }

    fn around(&mut self, x: f32) -> [f32; 2] {
        let size = self.echo[0].len();
        let from = (self.at + size - self.long) % size;
        let back = [self.echo[0][from], self.echo[1][from]];
        for k in 0..2 { self.dull[k] += (back[k] - self.dull[k]) * (22_000.0 / self.rate).min(0.9); }
        self.echo[0][self.at] = x + 0.42 * self.dull[1];
        self.echo[1][self.at] = 0.42 * self.dull[0];
        self.at = (self.at + 1) % size;
        let hall = self.hall.run(x);
        [self.dull[0] * 0.9 + hall[0] * 0.8, self.dull[1] * 0.9 + hall[1] * 0.8]
    }
}

/// How much of the loudspeaker the microphone hears, told by what both have in the moments when nobody sings. As long as
/// the voice goes back with less than the inverse of that, it cannot come round again and grow.
struct Room {
    /// 10 ms of each, and the last of them: the powers of what was sent out.
    slot: usize,
    heard: (f32, usize),
    sent: (f32, usize),
    past: [f32; 12],
    /// How much of what is sent is the voice.
    own: f32,
    /// Heard over sent, in the moments that can tell: five seconds of them.
    ratios: [f32; 512],
    next: usize,
    known: usize,
    told: u32,
    /// The part of what is heard that comes from the loudspeaker, as an amplitude.
    share: f32,
    most: f32,
}

impl Room {
    fn new(rate: f32) -> Room {
        Room {
            slot: (rate / 100.0) as usize, heard: (0.0, 0), sent: (0.0, 0), past: [0.0; 12], own: 0.0, ratios: [0.0; 512], next: 0, known: 0, told: 0,
            // Near, until it is known.
            share: 0.5, most: 0.1,
        }
    }

    fn send(&mut self, stereo: &[f32], own: f32) {
        let all = stereo.iter().map(|x| x * x).sum::<f32>() * 0.5;
        self.own += (own / all.max(1e-9) - self.own) * (stereo.len() as f32 / (8 * self.slot) as f32).min(1.0);
        for two in stereo.chunks_exact(2) {
            self.sent.0 += (two[0] * two[0] + two[1] * two[1]) * 0.5;
            self.sent.1 += 1;
            if self.sent.1 == self.slot {
                self.past.rotate_left(1);
                self.past[11] = self.sent.0 / self.slot as f32;
                self.sent = (0.0, 0);
            }
        }
    }

    fn hear(&mut self, mono: &[f32]) {
        for x in mono {
            self.heard.0 += x * x;
            self.heard.1 += 1;
            if self.heard.1 == self.slot {
                let power = self.heard.0 / self.slot as f32;
                self.heard = (0.0, 0);
                self.judge(power);
            }
        }
    }

    fn judge(&mut self, heard: f32) {
        // Only where the loudspeaker was even for a while: nobody knows how late it is heard.
        let (low, high) = self.past.iter().fold((f32::MAX, 0.0f32), |(low, high), p| (low.min(*p), high.max(*p)));
        let sent = self.past.iter().sum::<f32>() / self.past.len() as f32;
        // The microphone hears the singer and the noise of the room as well, so what comes from the loudspeaker is at most this
        // much. Where the loudspeaker plays the voice and no song, a high figure is the singer himself, singing softly: taken for
        // the loudspeaker it took the voice back, which made the figure higher still, and in ten seconds nobody was heard.
        if low > 0.3 * high && high > 1e-6 && (self.own < 0.1 || heard < self.share * self.share * sent) {
            self.ratios[self.next] = heard / sent;
            self.next = (self.next + 1) % self.ratios.len();
            self.known = (self.known + 1).min(self.ratios.len());
            if self.next % 8 == 0 && self.known >= 48 {
                let mut sorted = self.ratios;
                let sorted = &mut sorted[..self.known];
                // A singer breathes: in the quietest of these moments the loudspeaker was alone.
                let k = sorted.len() / QUIETEST;
                let share = BIAS * sorted.select_nth_unstable_by(k, f32::total_cmp).1.sqrt();
                // Less is believed at once, more a little at a time (1 dB a second, 6 at first): a long note is no nearer loudspeaker.
                let rise = if self.told < 40 { 1.057 } else { 1.0096 };
                self.told = self.told.saturating_add(1);
                self.share = if share < self.share { share } else { (self.share * rise).min(share) };
            }
        }
    }

    /// The most that the microphone may be raised by, all in all, `long` seconds after the last time it was asked.
    fn most(&mut self, long: f32) -> f32 {
        self.most_shared(long, self.share)
    }

    /// With two open mics feeding one loudspeaker, `share` is the sum of both room paths.
    fn most_shared(&mut self, long: f32, share: f32) -> f32 {
        // One frequency always comes back stronger than the whole: 12 dB are left for it.
        let wanted = 1.0 / (4.0 * share).max(0.05);
        // Down at once, up by 12 dB in a second.
        self.most = if wanted < self.most { wanted } else { (self.most * (1.38 * long).exp()).min(wanted) };
        self.most
    }
}

/// What whistles when a microphone hears its own loudspeaker: a tone on a frequency that does not move at all. No voice holds
/// one like that, not even for a fifth of a second. Alone it is cut out where it is. In the middle of a song it may be the
/// song's: then it is taken out of the voice for a moment, and only what dies away with that was a howl.
struct Howl {
    rate: f32,
    listens: usize,
    step: usize,
    heard: Vec<f32>,
    at: usize,
    until: usize,
    window: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    time: Vec<f32>,
    scratch: Vec<Complex<f32>>,
    /// The spectrum of this moment and of the one before: between them a tone turns by its exact frequency.
    spectra: [Vec<Complex<f32>>; 2],
    tones: VecDeque<f32>,
    /// Tones that stand out of all the rest, and those that were tried and are the song's.
    tracks: [Track; 6],
    songs: [(f32, u32); 8],
    song: usize,
    cuts: [Notch; 6],
    next: usize,
    count: u32,
    /// How many of them were told from the song's tones: likely, not certain.
    guesses: u32,
}

#[derive(Clone, Copy, Default)]
struct Notch {
    hz: f32,
    left: u32,
    depth: f32,
    tuning: Option<Tuning>,
    filters: [Svf; 2],
    /// It is only tried: how strong the tone was before, and how many looks are left until it is told.
    trial: Option<(f32, u32)>,
}

/// A tone that is followed: where it began, how many looks ago, and how strong it was and is.
#[derive(Clone, Copy, Default)]
struct Track { hz: f32, looks: u32, first: f32, now: f32, seen: bool }

/// How much stronger than what is beside it a tone is to be followed (12 dB).
const STANDS_OUT: f32 = 16.0;
/// A cut is an eighth of its own frequency wide.
const NARROW: f64 = 8.0;

impl Howl {
    fn new(rate: f32) -> Howl {
        // 20 ms, whatever the rate.
        let listens = (1024.0 * rate / 48_000.0).max(1024.0) as usize;
        let listens = listens.next_power_of_two();
        let forward = RealFftPlanner::<f32>::new().plan_fft_forward(listens);
        let turn = std::f32::consts::TAU / listens as f32;
        Howl {
            rate, listens, step: listens / 4, heard: vec![0.0; 2 * listens], at: 0, until: listens / 4,
            window: (0..listens).map(|k| 0.5 - 0.5 * (turn * k as f32).cos()).collect(),
            time: vec![0.0; listens], scratch: vec![Complex::default(); forward.get_scratch_len()], forward,
            spectra: [vec![Complex::default(); listens / 2 + 1], vec![Complex::default(); listens / 2 + 1]],
            tones: VecDeque::with_capacity(64), tracks: [Track::default(); 6], songs: [(0.0, 0); 8], song: 0,
            cuts: [Notch::default(); 6], next: 0, count: 0, guesses: 0,
        }
    }

    fn cut(&mut self, x: f32) -> f32 {
        (self.heard[self.at], self.heard[self.at + self.listens]) = (x, x);
        self.at = (self.at + 1) % self.listens;
        self.until -= 1;
        if self.until == 0 { self.until = self.step; self.listen(); self.follow(); }
        let mut y = f64::from(x);
        for cut in &mut self.cuts {
            let Some(tuning) = cut.tuning else { continue };
            cut.left = cut.left.saturating_sub(1);
            cut.depth = (cut.depth + if cut.left > 0 { 1.0 / (0.004 * self.rate) } else { -1.0 / (0.5 * self.rate) }).clamp(0.0, 1.0);
            // What lies right at it is taken away twice.
            for filter in &mut cut.filters { y -= f64::from(cut.depth) * filter.run(&tuning, y)[1] / NARROW; }
            if cut.depth == 0.0 { *cut = Notch::default(); }
        }
        y as f32
    }

    /// The frequency of the last moment, if it was one clean tone.
    fn tone(&mut self) -> Option<f32> {
        self.spectra.swap(0, 1);
        for (v, (x, w)) in self.time.iter_mut().zip(self.heard[self.at..self.at + self.listens].iter().zip(&self.window)) { *v = x * w; }
        let _ = self.forward.process_with_scratch(&mut self.time, &mut self.spectra[1], &mut self.scratch);
        let (from, to) = self.reach();
        let (mut top, mut all) = (from, 0.0);
        for k in 2..self.listens / 2 {
            let p = self.power(k);
            all += p;
            if (from..to).contains(&k) && p > self.power(top) { top = k; }
        }
        let own = self.around(top);
        // Under -60 dB nobody hears it yet.
        if own < 0.9 * all || own < self.quiet() { return None; }
        Some(self.exactly(top))
    }

    fn power(&self, k: usize) -> f32 { self.spectra[1][k].norm_sqr() }
    fn around(&self, k: usize) -> f32 { (k - 2..=k + 2).map(|k| self.power(k)).sum() }
    fn quiet(&self) -> f32 { 1.5e-7 * (self.listens * self.listens) as f32 }

    /// The bins from 90 Hz to 12 kHz.
    fn reach(&self) -> (usize, usize) {
        let bin = self.rate / self.listens as f32;
        (((90.0 / bin) as usize + 1).max(2), ((12_000.0 / bin) as usize).min(self.listens / 2 - 9))
    }

    /// The frequency of the tone in bin `k`: between two looks it turns by that much.
    fn exactly(&self, k: usize) -> f32 {
        let (n, step) = (self.listens as f32, self.step);
        let turn = (self.spectra[1][k] * self.spectra[0][k].conj()).arg() - std::f32::consts::TAU * (k * step % self.listens) as f32 / n;
        let turn = turn - std::f32::consts::TAU * (turn / std::f32::consts::TAU).round();
        (k as f32 + turn * n / (std::f32::consts::TAU * step as f32)) * self.rate / n
    }

    fn looks(&self, seconds: f32) -> u32 { ((seconds * self.rate / self.step as f32) as u32).max(3) }

    fn listen(&mut self) {
        let Some(hz) = self.tone() else { self.tones.clear(); return };
        if self.tones.len() == 64 { self.tones.pop_front(); }
        self.tones.push_back(hz);
        let count = self.looks(0.17).min(64) as usize;
        if self.tones.len() < count { return; }
        let (low, high) = self.tones.iter().rev().take(count).fold((f32::MAX, 0.0f32), |(low, high), hz| (low.min(*hz), high.max(*hz)));
        if high / low.max(1.0) > 1.0012 { return; }
        if self.place(hz, None) { self.count += 1; }
        self.tones.clear();
    }

    /// Cuts `hz` out for six seconds, or for as long as it takes to tell what it is. Whether that is new.
    fn place(&mut self, hz: f32, trial: Option<f32>) -> bool {
        let (long, looks) = (6.0, self.looks(0.18));
        let near = |cut: &Notch| cut.tuning.is_some() && (cut.hz / hz - 1.0).abs() < 0.02;
        let place = self.cuts.iter().position(near);
        // One that is tried takes no place from one that is needed.
        let k = match place {
            Some(k) => k,
            None if trial.is_some() => match self.cuts.iter().position(|cut| cut.tuning.is_none()) { Some(k) => k, None => return false },
            None => { let k = self.next; self.next = (self.next + 1) % self.cuts.len(); k }
        };
        if place.is_none() { self.cuts[k] = Notch::default(); }
        let cut = &mut self.cuts[k];
        if trial.is_some() && place.is_some() { cut.left = cut.left.max((2.0 * self.rate) as u32); return false; }
        let new = place.is_none() || cut.trial.is_some();
        cut.trial = trial.map(|power| (power, looks));
        (cut.hz, cut.left, cut.tuning) = (hz, (long * self.rate) as u32, Some(Tuning::new(f64::from(hz), NARROW, f64::from(self.rate))));
        new
    }

    /// Follows the tones that stand out of everything else, and tries those that do not move.
    fn follow(&mut self) {
        for (_, left) in &mut self.songs { *left = left.saturating_sub(1); }
        // What was tried: has it died away?
        let bin = self.rate / self.listens as f32;
        for k in 0..self.cuts.len() {
            let Some((before, left)) = self.cuts[k].trial else { continue };
            if left > 1 { self.cuts[k].trial = Some((before, left - 1)); continue; }
            let hz = self.cuts[k].hz;
            let at = ((hz / bin).round() as usize).clamp(2, self.listens / 2 - 3);
            self.cuts[k].trial = None;
            if self.around(at) < 0.2 * before { self.count += 1; self.guesses += 1; continue; }
            // It is the song's, or somebody's: it is let alone for a while.
            self.cuts[k].left = 0;
            self.songs[self.song] = (hz, self.looks(4.0));
            self.song = (self.song + 1) % self.songs.len();
        }
        for track in &mut self.tracks { track.seen = false; }
        let ((from, to), quiet) = (self.reach(), self.quiet());
        let from = from.max(9);
        let mut tops = [(0.0f32, 0usize); 4];
        for k in from..to {
            let p = self.power(k);
            if p < 0.4 * quiet || p < self.power(k - 1) || p <= self.power(k + 1) { continue; }
            let own = self.around(k);
            let beside: f32 = (3..=8).map(|d| self.power(k - d) + self.power(k + d)).sum();
            if own < quiet || own < STANDS_OUT * beside * 5.0 / 12.0 { continue; }
            if let Some(least) = tops.iter_mut().min_by(|a, b| a.0.total_cmp(&b.0)) && own > least.0 { *least = (own, k); }
        }
        for (own, k) in tops {
            if k == 0 { continue; }
            let hz = self.exactly(k);
            let track = match self.tracks.iter().position(|track| track.looks > 0 && !track.seen && (track.hz / hz - 1.0).abs() < 0.004) {
                Some(at) => at,
                None => match self.tracks.iter().position(|track| track.looks == 0) { Some(at) => at, None => continue },
            };
            let track = &mut self.tracks[track];
            if track.looks == 0 || (track.hz / hz - 1.0).abs() > 0.0012 { *track = Track { hz, looks: 0, first: own, now: own, seen: true }; }
            (track.looks, track.now, track.seen) = (track.looks + 1, own, true);
        }
        let enough = self.looks(0.2);
        for k in 0..self.tracks.len() {
            let track = self.tracks[k];
            if !track.seen { self.tracks[k] = Track::default(); continue; }
            if track.looks < enough { continue; }
            self.tracks[k] = Track::default();
            let song = self.songs.iter().any(|(hz, left)| *left > 0 && (hz / track.hz - 1.0).abs() < 0.01);
            // One that dies away by itself needs nobody.
            if !song && track.now > 0.5 * track.first { self.place(track.hz, Some(track.now)); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn input() -> Input { Input { device: "Microphone".into(), asio: false, first: 0, stereo: false } }

    fn noise(seed: &mut u32) -> f32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    /// A voice: harmonics that fall off, a little vibrato, a pause every second.
    fn sung(n: usize, hz: f64) -> f32 {
        let t = n as f64 / f64::from(RATE);
        if t % 1.0 > 0.8 { return 0.0; }
        let turn = hz * t + 0.12 * (5.5 * std::f64::consts::TAU * t).sin();
        ((1..8).map(|k| (std::f64::consts::TAU * turn * f64::from(k)).sin() / f64::from(k * k).powf(0.7)).sum::<f64>() * 0.12) as f32
    }

    fn rms(v: &[f32]) -> f32 { (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt() }

    /// Runs `voice` against a device whose input and output have blocks of `block` frames, `late` frames apart; `heard`
    /// is what the microphone hears of the last output.
    fn device(voice: &LiveVoice, block: usize, frames: usize, mut heard: impl FnMut(usize, &[f32]) -> f32) -> Vec<f32> {
        let mut out: Vec<f32> = Vec::with_capacity(frames);
        let start = Instant::now();
        let at = |n: usize| start + std::time::Duration::from_secs_f64(n as f64 / f64::from(RATE));
        for from in (0..frames).step_by(block) {
            let come: Vec<f32> = (from..from + block).map(|n| heard(n, &out)).collect();
            // It is handed over once its last frame was heard, and the output is asked a little later.
            voice.push(false, RATE, block, Some(at(from)), |_, k| come[k]);
            let mut stereo = vec![0.0; 2 * block];
            voice.add(&mut stereo, Some(at(from + 2 * block)));
            out.extend(stereo.chunks_exact(2).map(|two| two[0]));
        }
        out
    }

    #[test]
    fn a_voice_comes_out_a_block_and_a_moment_later() {
        for block in [64, 128, 256] {
            let voice = LiveVoice::new();
            voice.start(&input(), RATE, Sound { tune: 0.0, echo: 0.0, level: 0.8, ..Sound::default() });
            let mut seed = 7;
            // A click in a quiet room.
            let out = device(&voice, block, 48_000, |n, _| 0.0004 * noise(&mut seed) + if (24_000..24_020).contains(&n) { 0.5 } else { 0.0 });
            let came = out.iter().skip(24_000).position(|x| x.abs() > 0.05).unwrap();
            // Its own share: what the tuner needs and what has to wait between two blocks. The rest are the two blocks.
            assert!(came < block / 2 + 260, "{block}: {came} frames");
            let told = voice.told().delay * RATE as f32;
            assert!(told > (2 * block) as f32 && told < (3 * block + 400) as f32, "{block}: {told} frames in all");
        }
    }

    #[test]
    fn delay_at_32_frames_with_autotune_is_under_4_8_ms() {
        let voice = LiveVoice::new();
        voice.start(&input(), RATE, Sound { tune: 1.0, echo: 0.0, level: 0.8, ..Sound::default() });
        let mut seed = 7;
        let _out = device(&voice, 32, 48_000, |n, _| 0.0004 * noise(&mut seed) + if (24_000..24_020).contains(&n) { 0.5 } else { 0.0 });
        let ms = voice.told().delay * 1000.0;
        assert!(ms > 0.0 && ms < 4.8, "at 32 frames with autotune on: {ms:.2} ms");
    }

    /// It is in one of the two, never in both: twice it would be a comb.
    #[test]
    fn a_voice_with_an_output_of_its_own_is_not_in_the_songs() {
        let voice = LiveVoice::new();
        let input = Input { device: String::new(), asio: false, first: 0, stereo: false };
        voice.start(&input, 48_000, Sound { tune: 0.0, echo: 0.0, ..Sound::default() });
        let mut loudest = |aside: bool| {
            voice.aside(aside);
            let mut peaks = [0.0f32; 2];
            for block in 0..200 {
                voice.push(false, 48_000, 128, None, |_, k| ((block * 128 + k) as f32 * 0.03).sin() * 0.5);
                let (mut song, mut own) = ([0.0f32; 256], [0.0f32; 256]);
                voice.add(&mut song, None);
                voice.add_aside(&mut own, None);
                for (peak, out) in peaks.iter_mut().zip([song, own]) { *peak = out.iter().fold(*peak, |peak, x| peak.max(x.abs())); }
            }
            peaks
        };
        let (with, apart) = (loudest(false), loudest(true));
        assert!(with[0] > 0.01 && with[1] == 0.0, "{with:?}");
        assert!(apart[0] == 0.0 && apart[1] > 0.01, "{apart:?}");
    }

    #[test]
    fn the_pitch_is_told_and_drawn_to_the_note() {
        let voice = LiveVoice::new();
        voice.start(&input(), RATE, Sound { tune: 1.0, ..Sound::default() });
        // A third of a semitone under A.
        let flat = 220.0 * 2f64.powf(-0.33 / 12.0);
        let mut seed = 3;
        let out = device(&voice, 128, 48_000 * 3 / 4, |n, _| sung(n, flat) + 0.0003 * noise(&mut seed));
        let told = voice.told();
        assert!((told.sung - 56.67).abs() < 0.4 && (told.tuned - 57.0).abs() < 0.1, "{told:?}");
        assert!(rms(&out[24_000..]) > 0.02 && voice.howls() == 0);
        // Not sent back to the loudspeaker it is still heard and told.
        voice.set(Sound { heard: false, ..Sound::default() });
        let out = device(&voice, 128, 48_000 * 3 / 4, |n, _| sung(n, flat));
        assert!(rms(&out[12_000..]) < 1e-5 && voice.told().sung > 0.0);
    }

    #[test]
    fn a_loudspeaker_in_the_room_does_not_howl() {
        // What the microphone hears of it 9 ms later: from a laptop's own to one held right before it.
        for (block, near) in [(64, 1.3f32), (128, 1.3), (128, 0.5), (256, 0.15)] {
            let voice = LiveVoice::new();
            voice.start(&input(), RATE, Sound { tune: 1.0, echo: 0.2, level: 0.8, open: true, ..Sound::default() });
            let (mut seed, mut dull) = (11, 0.0f32);
            let out = device(&voice, block, 48_000 * 5, |n, out| {
                let back = if n >= 432 { out.get(n - 432).copied().unwrap_or(0.0) } else { 0.0 };
                dull += (back * near - dull) * 0.35;
                (sung(n, 233.0) * 0.5 + dull + 0.0005 * noise(&mut seed)).clamp(-1.0, 1.0)
            });
            // In the pause of the fourth second there is an echo and nothing that stays; the singer is heard again.
            let (pause, sings) = (rms(&out[48_000 * 4 - 3_000..48_000 * 4 - 200]), rms(&out[48_000 * 3 + 8_000..48_000 * 3 + 30_000]));
            assert!(pause < 0.35 * sings && pause < 0.02, "{block}, {near}: {pause} in the pause, {sings} while it sings");
            // Without a song nothing tells yet that it is far.
            assert!(sings > if near < 0.2 { 0.02 } else { 0.005 }, "{block}, {near}: only {sings} of the voice");
        }
    }

    /// Somebody who sings phrases: syllables that are 14 dB apart, a breath between the phrases, a pitch that wanders.
    fn phrases(n: usize) -> f32 {
        let t = n as f64 / f64::from(RATE);
        let place = t % 3.0;
        if place > 2.6 { return 0.0; }
        let edge = (place / 0.02).min((2.6 - place) / 0.06).clamp(0.0, 1.0);
        let syllable = 0.2 + 0.8 * (0.5 - 0.5 * (std::f64::consts::TAU * 3.7 * place).cos()).powf(1.5);
        let turn = 220.0 * t + 6.0 * (0.9 * t).sin() + 0.35 * (5.3 * std::f64::consts::TAU * t).sin();
        ((1..9).map(|k| (std::f64::consts::TAU * turn * f64::from(k)).sin() / f64::from(k)).sum::<f64>() * 0.22 * syllable * edge) as f32
    }

    /// A band: a drum, chords that change, and a moment of silence now and then.
    fn band(n: usize) -> f32 {
        let t = n as f64 / f64::from(RATE);
        let (beat, bar) = (t % 0.5, (t / 2.0) as usize % 4);
        let drum = (std::f64::consts::TAU * (55.0 + 60.0 * (-beat * 30.0).exp()) * beat).sin() * (-beat * 12.0).exp() * 0.5;
        let hiss = f64::from((n as u32).wrapping_mul(2_654_435_761) as i32) / f64::from(i32::MAX) * (-((t + 0.25) % 0.5) * 25.0).exp() * 0.25;
        let root = [220.0, 174.6, 196.0, 164.8][bar];
        let chord = [1.0, 1.26, 1.5].iter().map(|k| (std::f64::consts::TAU * root * k * t).sin() + 0.4 * (std::f64::consts::TAU * 2.0 * root * k * t).sin()).sum::<f64>() * 0.07;
        (drum + hiss + chord) as f32
    }

    /// What a loudspeaker's sound arrives as: at once after 9 ms, and by many ways for 0.36 s. All of it has the power of 1.
    fn room(mut seed: u32) -> Vec<(usize, f32)> {
        let mut ways: Vec<(usize, f32)> = (0..500).map(|_| {
            let late = 0.010 + 0.35 * f64::from(noise(&mut seed).abs());
            ((late * f64::from(RATE)) as usize, noise(&mut seed).signum() * (-6.9 * late / 0.4).exp() as f32)
        }).collect();
        let all = ways.iter().map(|(_, a)| a * a).sum::<f32>().sqrt();
        for (_, a) in &mut ways { *a *= 0.9 / all; }
        ways.push((432, 0.44));
        ways
    }

    struct Heard { voice: Vec<f32>, song: Vec<f32>, howls: u32 }

    /// Singing in a room for `secs`. `near`: how much of its loudspeaker the microphone hears, at a second; `other`: how much of
    /// the song from a loudspeaker of its own (else both come from the one).
    fn in_a_room(sound: Sound, secs: usize, sings: impl Fn(usize) -> f32, song: impl Fn(usize) -> f32, near: impl Fn(f32) -> f32, other: Option<f32>) -> Heard {
        let (ways, elsewhere) = (room(5), room(9));
        let voice = LiveVoice::new();
        voice.start(&input(), RATE, sound);
        voice.aside(other.is_some());
        let (n, mut seed) = (secs * RATE as usize, 11);
        let song: Vec<f32> = (0..n).map(song).collect();
        let (mut sent, mut told) = (Vec::with_capacity(n), Heard { voice: Vec::with_capacity(n), song: Vec::with_capacity(n), howls: 0 });
        for from in (0..n).step_by(128) {
            let near = near(from as f32 / RATE as f32);
            let come: Vec<f32> = (from..from + 128).map(|n: usize| {
                let heard = |of: &[f32], ways: &[(usize, f32)]| ways.iter().filter(|(late, _)| n >= *late).map(|(late, a)| of[n - late] * a).sum::<f32>();
                let mut back = heard(&sent, &ways) * near;
                if let Some(much) = other { back += heard(&song, &elsewhere) * much; }
                (sings(n) + back + 0.0004 * noise(&mut seed)).clamp(-1.0, 1.0)
            }).collect();
            voice.push(false, RATE, 128, None, |_, k| come[k]);
            let down = || voice.chain.lock().unwrap().as_ref().unwrap().song;
            let mut stereo: Vec<f32> = (from..from + 128).flat_map(|n| [if other.is_some() { 0.0 } else { song[n] }; 2]).collect();
            let before = down();
            if other.is_some() { voice.add_aside(&mut stereo, None); } else { voice.add(&mut stereo, None); }
            let after = down();
            for (k, two) in stereo.chunks_exact(2).enumerate() {
                let left = if other.is_some() { 0.0 } else { song[from + k] * (before + (after - before) * (k + 1) as f32 / 128.0) };
                sent.push(two[0]);
                told.voice.push(two[0] - left);
                told.song.push(left);
            }
        }
        told.howls = voice.howls();
        told
    }

    /// What is left of the voice when a loudspeaker in the room holds it, in dB, from the tenth second on.
    fn left_of(sound: Sound, song: impl Fn(usize) -> f32 + Copy, near: f32) -> f32 {
        let late = |of: &Heard| rms(&of.voice[10 * RATE as usize..]);
        let free = in_a_room(Sound { open: false, ..sound }, 16, phrases, song, |_| 0.0, None);
        20.0 * (late(&in_a_room(Sound { open: true, ..sound }, 16, phrases, song, |_| near, None)) / late(&free)).log10()
    }

    /// The soft syllables were taken for the loudspeaker: the voice went 30 dB down and stayed there.
    #[test]
    fn a_loudspeaker_does_not_take_the_voice_away() {
        let sound = Sound { tune: 1.0, echo: 0.0, ..Sound::default() };
        for (name, near, least) in [("a yard away", 0.15, -3.5f32), ("close", 0.4, -7.5)] {
            let left = left_of(sound, band, near);
            assert!(left > least, "{name}, with a song: {left:.1} dB");
        }
        let left = left_of(sound, |_| 0.0, 0.15);
        assert!(left > -7.5, "with no song: {left:.1} dB");
    }

    /// Just sing on speakers (no backing track inside AQUILA, music from another device in the room):
    /// external music must not be mistaken for the voice loudspeaker and pull the voice away.
    #[test]
    fn just_sing_with_external_music_on_speakers_keeps_the_voice() {
        let external = |sound: Sound, near: f32| {
            let (ways, elsewhere) = (room(5), room(9));
            let voice = LiveVoice::new();
            voice.start(&input(), RATE, sound);
            voice.aside(false);
            let (n, mut seed) = (16 * RATE as usize, 11);
            let music: Vec<f32> = (0..n).map(band).collect();
            let (mut sent, mut out) = (Vec::with_capacity(n), Vec::with_capacity(n));
            for from in (0..n).step_by(128) {
                let come: Vec<f32> = (from..from + 128).map(|n: usize| {
                    let heard = |of: &[f32], ways: &[(usize, f32)]| ways.iter().filter(|(late, _)| n >= *late).map(|(late, a)| of[n - late] * a).sum::<f32>();
                    let back = heard(&sent, &ways) * near;
                    let room_music = heard(&music, &elsewhere) * 0.25;
                    (phrases(n) + back + room_music + 0.0004 * noise(&mut seed)).clamp(-1.0, 1.0)
                }).collect();
                voice.push(false, RATE, 128, None, |_, k| come[k]);
                let mut stereo = vec![0.0f32; 256];
                voice.add(&mut stereo, None);
                for two in stereo.chunks_exact(2) {
                    sent.push(two[0]);
                    out.push(two[0]);
                }
            }
            rms(&out[10 * RATE as usize..])
        };
        let base = Sound { tune: 1.0, echo: 0.0, ..Sound::default() };
        let free = external(Sound { open: false, ..base }, 0.0);
        for (name, near) in [("a yard away", 0.15f32), ("close", 0.4)] {
            let left = 20.0 * (external(Sound { open: true, ..base }, near) / free).log10();
            assert!(left > -7.5, "Just sing, {name}, external music: {left:.1} dB");
        }
    }

    /// Held by the loudspeaker the voice stands over the song all the same: the song goes down.
    #[test]
    fn the_song_makes_room_for_a_voice_that_is_held() {
        let late = |v: &[f32]| rms(&v[10 * RATE as usize..]);
        let over = |open: bool, near: f32, level: f32| {
            let told = in_a_room(Sound { tune: 0.0, echo: 0.0, open, level, ..Sound::default() }, 16, phrases, band, |_| near, None);
            (20.0 * (late(&told.voice) / late(&told.song)).log10(), late(&told.song))
        };
        let (free, full) = over(false, 0.0, 0.8);
        let (held, down) = over(true, 0.5, 0.8);
        assert!((held - free).abs() < 3.0 && down < 0.75 * full, "{held:.1} dB over the song instead of {free:.1}, which has {down} of {full}");
        assert!((over(true, 0.05, 0.8).1 / full - 1.0).abs() < 0.05, "a loudspeaker that is far leaves the song alone");
        let (raised, down) = over(false, 0.0, 1.2);
        assert!((raised - free - 7.0).abs() < 1.5 && down < 0.8 * full, "asked for 7 dB more: {:.1}", raised - free);
    }

    /// The voice's own loudspeaker is turned up and up while the song plays from another: it does not run away.
    #[test]
    fn what_goes_round_is_stopped_while_a_song_plays() {
        for tune in [0.0f32, 1.0] {
            let sound = Sound { tune, echo: 0.0, open: false, ..Sound::default() };
            let told = in_a_room(sound, 24, phrases, band, |t| 0.1 * 10f32.powf(t / 20.0), Some(0.25));
            let second = |s: usize| rms(&told.voice[s * RATE as usize..(s + 3) * RATE as usize]);
            let (first, last) = (second(3), (12..21).map(second).fold(0.0f32, f32::max));
            assert!(last < 1.6 * first, "tune {tune}: {first} at first, {last} later, {} howls", told.howls);
            let calm = in_a_room(sound, 12, phrases, band, |_| 0.1, Some(0.25));
            assert_eq!(calm.howls, 0, "tune {tune}: nothing goes round here");
        }
    }

    /// On an output of its own, with the song from the loudspeakers in the microphone.
    #[test]
    fn music_in_the_room_does_not_take_the_voice_away() {
        let music = |n: usize| {
            let t = n as f64 / f64::from(RATE);
            let beat = 0.55 + 0.45 * (-(t % 0.5) * 9.0).exp();
            [110.0, 164.8, 220.0, 277.2, 329.6].iter().map(|hz| (std::f64::consts::TAU * hz * t).sin()).sum::<f64>() as f32 * beat as f32 * 0.08
        };
        let sings = |open: bool, echo: f32| {
            let voice = LiveVoice::new();
            voice.start(&input(), RATE, Sound { tune: 1.0, echo, open, ..Sound::default() });
            voice.aside(true);
            let (mut seed, mut out) = (11, Vec::<f32>::new());
            for from in (0..48_000 * 6).step_by(128) {
                // The voice comes back too, 9 ms later and far weaker than the song.
                let come: Vec<f32> = (from..from + 128).map(|n: usize| {
                    let back = n.checked_sub(432).and_then(|n| out.get(n)).copied().unwrap_or(0.0) * 0.05;
                    sung(n, 233.0) * 0.5 + back + 0.15 * music(n) + 0.0005 * noise(&mut seed)
                }).collect();
                voice.push(false, RATE, 128, None, |_, k| come[k]);
                let mut stereo = vec![0.0; 256];
                voice.add_aside(&mut stereo, None);
                out.extend(stereo.chunks_exact(2).map(|two| two[0]));
            }
            assert_eq!(voice.howls(), 0);
            rms(&out[48_000 * 5 + 8_000..48_000 * 5 + 30_000])
        };
        for echo in [0.0, 0.42] {
            let (speakers, headphones) = (sings(true, echo), sings(false, echo));
            assert!(headphones > 0.04 && (speakers / headphones - 1.0).abs() < 0.1, "echo {echo}: {speakers} with loudspeakers, {headphones} without");
        }
    }

    #[test]
    fn while_measuring_the_voice_does_not_come_back() {
        let voice = LiveVoice::new();
        voice.start(&input(), RATE, Sound { tune: 0.0, echo: 0.0, ..Sound::default() });
        let mut io = crate::delay_probe::ProbeIo::new(RATE, 154, None);
        io.begin_ambient(RATE);
        *voice.probe.lock().unwrap() = Some(io);
        voice.probe_active.store(true, Release);
        let mut peak = 0.0f32;
        for _ in 0..40 {
            voice.push(false, RATE, 128, None, |_, _| 0.8);
            let mut stereo = [0.0f32; 256];
            voice.add(&mut stereo, None);
            peak = stereo.iter().fold(peak, |p, &x| p.max(x.abs()));
        }
        assert_eq!(peak, 0.0, "during ambient check nothing plays back");
        if let Some(io) = voice.probe.lock().unwrap().as_mut() {
            io.begin_sweep(-30.0, RATE);
        }
        let mut sweep_peak = 0.0f32;
        for _ in 0..20 {
            let mut stereo = [0.0f32; 256];
            voice.add(&mut stereo, None);
            sweep_peak = stereo.iter().fold(sweep_peak, |p, &x| p.max(x.abs()));
        }
        assert!(sweep_peak > 0.02 && sweep_peak < 0.04, "sweep played at -30 dBFS, got {sweep_peak}");
        voice.stop();
    }

    #[test]
    fn holes_and_xruns_are_counted_when_the_reader_starves() {
        let voice = LiveVoice::new();
        voice.record_xrun();
        assert_eq!(voice.holes(), 0, "ignored while off");
        voice.start(&input(), RATE, Sound { tune: 0.0, echo: 0.0, ..Sound::default() });
        let initial_margin = voice.margin();
        let mut stereo = [0.0f32; 64]; // 32 frames
        for _ in 0..3 {
            // Fill enough frames so Reader starts running, then drain without refilling to trigger a hole.
            voice.push(false, RATE, 256, None, |_, _| 0.1);
            voice.add(&mut stereo, None);
            for _ in 0..16 { voice.add(&mut stereo, None); }
        }
        assert!(voice.holes() >= 3, "expected >= 3 holes, got {}", voice.holes());
        assert!(voice.margin() > initial_margin, "margin grew from {initial_margin} to {}", voice.margin());
        let before = voice.holes();
        voice.record_xrun();
        assert_eq!(voice.holes(), before + 1);
    }

    #[test]
    fn a_clean_tone_is_cut_and_a_voice_is_not() {
        let voice = LiveVoice::new();
        voice.start(&input(), RATE, Sound { tune: 0.0, echo: 0.0, ..Sound::default() });
        let out = device(&voice, 128, 48_000 * 2, |n, _| (std::f64::consts::TAU * 1234.5 * n as f64 / f64::from(RATE)).sin() as f32 * 0.2);
        assert!(voice.howls() == 1 && rms(&out[60_000..]) < 0.01 * rms(&out[4_000..8_000]).max(0.05), "{} howls, {}", voice.howls(), rms(&out[60_000..]));
        for hz in [98.0, 233.0, 440.0, 880.0] {
            let voice = LiveVoice::new();
            voice.start(&input(), RATE, Sound::default());
            device(&voice, 128, 48_000 * 3, |n, _| sung(n, hz));
            assert_eq!(voice.howls(), 0, "{hz} Hz");
        }
    }

    #[test]
    fn two_clocks_that_drift_apart_leave_no_hole() {
        let voice = LiveVoice::new();
        voice.start(&input(), RATE, Sound { tune: 0.0, echo: 0.0, ..Sound::default() });
        // A microphone that runs 0.03 % faster than the loudspeaker, for forty seconds.
        let (mut come, mut holes, mut n) = (0.0f64, 0, 0usize);
        for k in 0..15_000 {
            come += 128.0 * 1.0003;
            let frames = if come >= 128.0 { 128 } else { 0 };
            come -= frames as f64;
            let extra = if come >= 128.0 { come -= 128.0; 128 } else { 0 };
            for _ in 0..usize::from(frames > 0) + usize::from(extra > 0) {
                voice.push(false, RATE, 128, None, |_, i| [200.0, 311.0, 470.0].iter().map(|hz| (std::f64::consts::TAU * hz * (n + i) as f64 / f64::from(RATE)).sin() as f32 * 0.06).sum());
                n += 128;
            }
            let mut stereo = vec![0.0; 256];
            voice.add(&mut stereo, None);
            if k > 400 && rms(&stereo) < 0.01 { holes += 1; }
        }
        assert_eq!(holes, 0);
        assert!(voice.ring.waiting_frames() < 400, "{} wait", voice.ring.waiting_frames());
    }

    #[test]
    fn howl_tone_at_96_khz_does_not_underflow() {
        let mut howl = Howl::new(96_000.0);
        // Silent/low input leaves `top` at `from`, which was 1 at >=92 kHz (`top - 2` underflowed).
        assert_eq!(howl.tone(), None);
        for n in 0..4_000 {
            let x = (std::f64::consts::TAU * 1_000.0 * n as f64 / 96_000.0).sin() as f32 * 0.2;
            let _ = howl.cut(x);
        }
        let heard = howl.tone();
        assert!(heard.is_some_and(|hz| (hz - 1_000.0).abs() < 2.0), "{heard:?}");
    }

    #[test]
    fn low_and_high_voices_snap_to_the_right_note() {
        // Proportional ~8-cent vibrato so low notes are not swung across semitone boundaries.
        let sung_at = |n: usize, hz: f64| {
            let t = n as f64 / f64::from(RATE);
            let depth = 0.005 * hz / (5.5 * std::f64::consts::TAU);
            let turn = hz * t + depth * (5.5 * std::f64::consts::TAU * t).sin();
            ((1..8).map(|k| (std::f64::consts::TAU * turn * f64::from(k)).sin() / f64::from(k * k).powf(0.7)).sum::<f64>() * 0.12) as f32
        };
        // E2 (82.4 Hz) through A5 (880 Hz), including G2 (98 Hz), each a third of a semitone flat.
        let mut errs = Vec::new();
        for midi in [40.0f64, 43.0, 45.0, 57.0, 69.0, 81.0] {
            let voice = LiveVoice::new();
            voice.start(&input(), RATE, Sound { tune: 1.0, echo: 0.0, ..Sound::default() });
            let flat = 440.0 * 2f64.powf((midi - 0.33 - 69.0) / 12.0);
            let mut seed = 3;
            let _out = device(&voice, 128, 48_000 * 3 / 4, |n, _| sung_at(n, flat) + 0.0003 * noise(&mut seed));
            let told = voice.told();
            if (told.sung - (midi as f32 - 0.33)).abs() >= 0.35 || (told.tuned - midi as f32).abs() >= 0.1 {
                errs.push(format!("midi {midi} ({flat:.1} Hz): {told:?}"));
            }
        }
        assert!(errs.is_empty(), "{}", errs.join("\n"));
    }

    fn goertzel_power(buf: &[f32], rate: f64, hz: f64) -> f64 {
        let w = std::f64::consts::TAU * hz / rate;
        let coeff = 2.0 * w.cos();
        let (mut q1, mut q2) = (0.0f64, 0.0f64);
        for &x in buf {
            let q0 = coeff * q1 - q2 + f64::from(x);
            q2 = q1;
            q1 = q0;
        }
        q1 * q1 + q2 * q2 - q1 * q2 * coeff
    }

    #[test]
    fn two_voices_tune_independently_without_extra_latency() {
        let sung_at = |n: usize, hz: f64| {
            let t = n as f64 / f64::from(RATE);
            let depth = 0.004 * hz / (5.5 * std::f64::consts::TAU);
            let turn = hz * t + depth * (5.5 * std::f64::consts::TAU * t).sin();
            ((1..6).map(|k| (std::f64::consts::TAU * turn * f64::from(k)).sin() / f64::from(k * k).powf(0.7)).sum::<f64>() * 0.12) as f32
        };
        let flat_a = 220.0 * 2f64.powf(-0.33 / 12.0); // A3 flat -> 220 Hz (MIDI 57)
        let flat_e = 329.6276 * 2f64.powf(0.33 / 12.0); // E4 sharp -> 329.63 Hz (MIDI 64)
        let voice = LiveVoice::new();
        voice.start_duet(&input(), Some(1), RATE, Sound { tune: 1.0, echo: 0.0, level: 0.8, ..Sound::default() });
        let mut out = Vec::with_capacity(RATE as usize);
        let start = Instant::now();
        let at = |n: usize| start + std::time::Duration::from_secs_f64(n as f64 / f64::from(RATE));
        for from in (0..RATE as usize).step_by(128) {
            voice.push(false, RATE, 128, Some(at(from)), |ch, k| {
                let n = from + k;
                if ch == 0 { sung_at(n, flat_a) } else { sung_at(n, flat_e) }
            });
            let mut stereo = [0.0f32; 256];
            voice.add(&mut stereo, Some(at(from + 256)));
            out.extend(stereo.chunks_exact(2).map(|two| two[0]));
        }
        let tail = &out[RATE as usize / 2..];
        let p_a = goertzel_power(tail, f64::from(RATE), 220.0);
        let p_a_flat = goertzel_power(tail, f64::from(RATE), flat_a);
        let p_e = goertzel_power(tail, f64::from(RATE), 329.6276);
        let p_e_sharp = goertzel_power(tail, f64::from(RATE), flat_e);
        assert!(p_a > p_a_flat * 4.0, "mic 1 not tuned to A3: {p_a} vs {p_a_flat}");
        assert!(p_e > p_e_sharp * 4.0, "mic 2 not tuned to E4: {p_e} vs {p_e_sharp}");
        let t1 = voice.told();
        let t2 = voice.told_second();
        assert!((t1.tuned - 57.0).abs() < 0.1, "t1={t1:?}");
        assert!((t2.tuned - 64.0).abs() < 0.1, "t2={t2:?}");
        assert_eq!(voice.holes(), 0);

        // Latency with 1 and 2 voices on the exact same click must match.
        let click_at = |second: Option<u16>| {
            let v = LiveVoice::new();
            v.start_duet(&input(), second, RATE, Sound { tune: 0.0, echo: 0.0, level: 0.8, ..Sound::default() });
            let mut out = Vec::new();
            for from in (0..RATE as usize).step_by(64) {
                v.push(false, RATE, 64, Some(at(from)), |ch, k| {
                    if ch == 0 && (24_000..24_020).contains(&(from + k)) { 0.5 } else { 0.0 }
                });
                let mut stereo = [0.0f32; 128];
                v.add(&mut stereo, Some(at(from + 128)));
                out.extend(stereo.chunks_exact(2).map(|two| two[0]));
            }
            (out.iter().skip(24_000).position(|x| x.abs() > 0.05).unwrap(), v.told().delay)
        };
        let (c1, d1) = click_at(None);
        let (c2, d2) = click_at(Some(1));
        assert_eq!(c1, c2, "click arrival grew with 2 voices: {c1} vs {c2}");
        assert!((d1 - d2).abs() < 1e-5, "delay grew with 2 voices: {d1} vs {d2}");

        // Holes on the second mic are counted and raise margin too.
        let v = LiveVoice::new();
        v.start_duet(&input(), Some(1), RATE, Sound { tune: 0.0, echo: 0.0, ..Sound::default() });
        let initial_margin = v.margin();
        let mut stereo = [0.0f32; 64];
        v.push(false, RATE, 256, None, |_, _| 0.1);
        v.add(&mut stereo, None);
        for _ in 0..16 {
            v.push(false, RATE, 32, None, |ch, _| if ch == 0 { 0.1 } else { 0.0 });
            v.add(&mut stereo, None);
        }
        assert_eq!(v.holes(), 0, "both rings fed continuously");
        v.ring2.clear();
        v.add(&mut stereo, None);
        assert!(v.holes() >= 1, "starving ring2 must count a hole");
        assert!(v.margin() > initial_margin, "starving ring2 must grow margin");

        // Delay probe reads only mic 1 even when a second channel is enabled.
        let mut io = crate::delay_probe::ProbeIo::new(RATE, 154, None);
        io.begin_ambient(RATE);
        *v.probe.lock().unwrap() = Some(io);
        v.probe_active.store(true, Release);
        for _ in 0..20 {
            v.push(false, RATE, 128, None, |ch, _| if ch == 0 { 0.0 } else { 0.9 });
            let mut out = [0.0f32; 256];
            v.add(&mut out, None);
        }
        let rms = v.probe.lock().unwrap().as_ref().unwrap().ambient_rms();
        assert!(rms < 1e-5, "delay probe must ignore mic 2, got ambient rms {rms}");
        v.stop();
    }

    #[test]
    fn single_mic_output_matches_start_duet_none_bit_for_bit() {
        let run = |duet: bool| {
            let v = LiveVoice::new();
            if duet {
                v.start_duet(&input(), None, RATE, Sound { tune: 1.0, echo: 0.3, ..Sound::default() });
            } else {
                v.start(&input(), RATE, Sound { tune: 1.0, echo: 0.3, ..Sound::default() });
            }
            let mut seed = 42;
            let mut out = Vec::new();
            for from in (0..24_000).step_by(128) {
                let block: Vec<f32> = (from..from + 128).map(|n| sung(n, 233.0) + 0.0003 * noise(&mut seed)).collect();
                v.push(false, RATE, 128, None, |_, k| block[k]);
                let mut stereo = [0.0f32; 256];
                v.add(&mut stereo, None);
                out.extend_from_slice(&stereo);
            }
            out
        };
        let a = run(false);
        let b = run(true);
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
    }

    #[test]
    fn two_voices_at_96_khz_64_frames_stay_under_40_percent_cpu() {
        let rate = 96_000u32;
        let block = 64usize;
        let voice = LiveVoice::new();
        voice.start_duet(&input(), Some(1), rate, Sound { tune: 1.0, echo: 0.3, level: 0.8, ..Sound::default() });
        // Warm up buffers and filters.
        for from in (0..rate as usize / 2).step_by(block) {
            voice.push(false, rate, block, None, |ch, k| {
                let hz = if ch == 0 { 220.0 } else { 330.0 };
                (std::f64::consts::TAU * hz * (from + k) as f64 / f64::from(rate)).sin() as f32 * 0.2
            });
            let mut stereo = [0.0f32; 128];
            voice.add(&mut stereo, None);
        }
        let windows = 5usize;
        let blocks = 300usize; // 5 windows of 200 ms each (1 s total at 96 kHz / 64 frames)
        let budget = (blocks * block) as f64 / f64::from(rate);
        let mut best_pct = f64::INFINITY;
        let mut best_us = 0.0f64;
        for w in 0..windows {
            let start = Instant::now();
            for i in 0..blocks {
                let from = (w * blocks + i) * block;
                voice.push(false, rate, block, None, |ch, k| {
                    let hz = if ch == 0 { 220.0 } else { 330.0 };
                    (std::f64::consts::TAU * hz * (from + k) as f64 / f64::from(rate)).sin() as f32 * 0.2
                });
                let mut stereo = [0.0f32; 128];
                voice.add(&mut stereo, None);
            }
            let elapsed = start.elapsed().as_secs_f64();
            let pct = elapsed / budget * 100.0;
            if pct < best_pct {
                best_pct = pct;
                best_us = elapsed * 1e6 / blocks as f64;
            }
        }
        eprintln!("DUET 96 kHz / 64 frames CPU: {best_pct:.2}% of block ({best_us:.1} us / {:.1} us)", budget * 1e6 / blocks as f64);
        assert!(best_pct < 40.0, "two voices at 96 kHz / 64 frames took {best_pct:.2}% of block budget");
    }

    #[test]
    fn one_voice_per_side_does_not_bleed_and_keeps_each_echo() {
        let run = |aside: bool, split: bool, active_ch: usize| {
            let v = LiveVoice::new();
            v.start_duet(&input(), Some(1), RATE, Sound { tune: 0.0, echo: 0.6, level: 0.8, split, beat: 0.4, ..Sound::default() });
            v.aside(aside);
            let mut left = Vec::new();
            let mut right = Vec::new();
            for from in (0..RATE as usize).step_by(128) {
                v.push(false, RATE, 128, None, |ch, k| {
                    let n = from + k;
                    if ch == active_ch && n < RATE as usize / 3 { sung(n, 260.0) } else { 0.0 }
                });
                let mut stereo = [0.0f32; 256];
                if aside { v.add_aside(&mut stereo, None); } else { v.add(&mut stereo, None); }
                for two in stereo.chunks_exact(2) { left.push(two[0]); right.push(two[1]); }
            }
            (left, right)
        };
        let tail = RATE as usize / 2..RATE as usize * 3 / 4;
        // Split on own output: mic 1 stays strictly on L (including echo tail), mic 2 strictly on R.
        let (l1, r1) = run(true, true, 0);
        assert!(rms(&l1[..RATE as usize / 3]) > 0.05 && rms(&l1[tail.clone()]) > 0.003, "voice 1 + echo on L");
        assert_eq!(rms(&r1), 0.0, "voice 1 must not bleed into R");
        let (l2, r2) = run(true, true, 1);
        assert!(rms(&r2[..RATE as usize / 3]) > 0.05 && rms(&r2[tail.clone()]) > 0.003, "voice 2 + echo on R");
        assert_eq!(rms(&l2), 0.0, "voice 2 must not bleed into L");
        // Split off: both centered.
        let (l_off, r_off) = run(true, false, 0);
        assert!(rms(&l_off[..RATE as usize / 3]) > 0.05 && rms(&r_off[..RATE as usize / 3]) > 0.05);
        // With the song (`aside == false`): split ignored, both centered.
        let (l_song, r_song) = run(false, true, 0);
        assert!(rms(&l_song[..RATE as usize / 3]) > 0.05 && rms(&r_song[..RATE as usize / 3]) > 0.05);
    }

    #[test]
    fn bleeding_mic_ducks_and_restores_quickly_when_singer_enters() {
        let v = LiveVoice::new();
        // Split on own output lets us measure mic 2 (R) directly without mic 1 (L) masking it.
        v.start_duet(&input(), Some(1), RATE, Sound { tune: 1.0, echo: 0.0, level: 0.8, split: true, ..Sound::default() });
        v.aside(true);
        let mut right = Vec::new();
        for from in (0..RATE as usize).step_by(64) {
            let t_mid = RATE as usize / 2;
            v.push(false, RATE, 64, None, |ch, k| {
                let n = from + k;
                if ch == 0 {
                    // Singer 1 sings continuously at 240 Hz.
                    sung(n, 240.0)
                } else if n < t_mid {
                    // Before 0.5 s: mic 2 hears only Singer 1 bleeding at -14 dB (0.2x).
                    sung(n, 240.0) * 0.2
                } else {
                    // At 0.5 s: Singer 2 attacks with their own full voice.
                    sung(n, 240.0)
                }
            });
            let mut stereo = [0.0f32; 128];
            v.add_aside(&mut stereo, None);
            for two in stereo.chunks_exact(2) { right.push(two[1]); }
        }
        let bleeding = rms(&right[RATE as usize / 4..RATE as usize / 2 - 400]);
        let recovered = rms(&right[RATE as usize / 2 + 480..RATE as usize / 2 + 4_800]); // 10..100 ms after attack
        let early = rms(&right[RATE as usize / 2 + 120..RATE as usize / 2 + 960]); // 2.5..20 ms after attack
        assert!(recovered > bleeding * 8.0, "mic 2 must duck while bleeding and restore: bleed={bleeding}, recovered={recovered}");
        assert!(early > recovered * 0.45, "mic 2 must recover within a few ms: early={early}, recovered={recovered}");

        // Singing a different pitch at -14 dB must NOT be ducked.
        let v_harm = LiveVoice::new();
        v_harm.start_duet(&input(), Some(1), RATE, Sound { tune: 1.0, echo: 0.0, level: 0.8, split: true, ..Sound::default() });
        v_harm.aside(true);
        let mut r_harm = Vec::new();
        for from in (0..RATE as usize / 2).step_by(64) {
            v_harm.push(false, RATE, 64, None, |ch, k| {
                let n = from + k;
                if ch == 0 { sung(n, 240.0) } else { sung(n, 360.0) * 0.2 }
            });
            let mut stereo = [0.0f32; 128];
            v_harm.add_aside(&mut stereo, None);
            for two in stereo.chunks_exact(2) { r_harm.push(two[1]); }
        }
        let harm = rms(&r_harm[RATE as usize / 4..RATE as usize / 2 - 400]);
        assert!(harm > bleeding * 4.0, "different pitch must not duck: harm={harm}, bleed={bleeding}");
    }

    #[test]
    fn two_mics_and_one_loudspeaker_in_the_room_do_not_howl() {
        // Summed room limit must be strictly lower than a single mic seeing the same room gain.
        let (mut r1, mut r2) = (Room::new(RATE as f32), Room::new(RATE as f32));
        (r1.share, r2.share, r1.most, r2.most) = (0.5, 0.5, 1.0, 1.0);
        let single_cap = r1.most(0.01);
        let shared_cap = r2.most_shared(0.01, r1.share + r2.share);
        assert!((shared_cap - single_cap * 0.5).abs() < 1e-4, "shared={shared_cap} vs single={single_cap}");

        for (block, near) in [(64, 0.75f32), (128, 0.75), (128, 0.45)] {
            let voice = LiveVoice::new();
            voice.start_duet(&input(), Some(1), RATE, Sound { tune: 1.0, echo: 0.2, level: 0.8, open: true, ..Sound::default() });
            let (mut seed, mut dull1, mut dull2) = (17, 0.0f32, 0.0f32);
            let mut out = Vec::with_capacity(RATE as usize * 5);
            for from in (0..RATE as usize * 5).step_by(block) {
                let mut ch0 = vec![0.0f32; block];
                let mut ch1 = vec![0.0f32; block];
                for i in 0..block {
                    let n = from + i;
                    let back = if n >= 432 { out.get(n - 432).copied().unwrap_or(0.0) } else { 0.0 };
                    dull1 += (back * near - dull1) * 0.35;
                    dull2 += (back * near * 0.9 - dull2) * 0.35;
                    ch0[i] = (sung(n, 233.0) * 0.5 + dull1 + 0.0005 * noise(&mut seed)).clamp(-1.0, 1.0);
                    ch1[i] = (sung(n, 311.0) * 0.45 + dull2 + 0.0005 * noise(&mut seed)).clamp(-1.0, 1.0);
                }
                voice.push(false, RATE, block, None, |ch, k| if ch == 0 { ch0[k] } else { ch1[k] });
                let mut stereo = vec![0.0; 2 * block];
                voice.add(&mut stereo, None);
                out.extend(stereo.chunks_exact(2).map(|two| two[0]));
            }
            let (pause, sings) = (rms(&out[RATE as usize * 4 - 3_000..RATE as usize * 4 - 200]), rms(&out[RATE as usize * 3 + 8_000..RATE as usize * 3 + 30_000]));
            assert!(pause < 0.35 * sings && pause < 0.02, "{block}, {near}: {pause} in pause, {sings} singing");
            assert!(sings > 0.005, "{block}, {near}: only {sings} of the voices");
        }
    }
}
