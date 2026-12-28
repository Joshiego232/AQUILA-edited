// Copyright (C) 2026 Michael Lane
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

#![allow(semicolon_in_expressions_from_non_local_macros)]

pub mod matching;
mod panel;

use ebur128::{EbuR128, Mode};
use lemon_small_fx::editor::FxEditor;
use lemon_small_fx::params::FxParams;
use lemon_small_fx::Shared;
use nih_plug::prelude::*;
use std::{
    collections::BTreeMap,
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicU8, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use matching::{MatchProcessor, MatchResult, MatchSettings, Measurement, Phase};

#[cfg(not(test))]
static EXPORTING: AtomicBool = AtomicBool::new(false);

#[cfg(not(test))]
pub fn set_exporting(exporting: bool) {
    EXPORTING.store(exporting, Ordering::Relaxed);
}

#[cfg(not(test))]
fn exporting() -> bool {
    EXPORTING.load(Ordering::Relaxed)
}

// Tests side by side don't hear of each other's renders.
#[cfg(test)]
thread_local! {static EXPORTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };}

#[cfg(test)]
pub fn set_exporting(exporting: bool) {
    EXPORTING.set(exporting);
}

#[cfg(test)]
fn exporting() -> bool {
    EXPORTING.get()
}

/// What is kept of the song on its way to being measured: more than a second at any rate.
const CAPTURE_FRAMES: usize = 1 << 18;
/// The most of a song that is measured, and what is enough of it once the song stops.
const MOST_SECONDS: usize = 60;
const ENOUGH_SECONDS: usize = 3;
const CHUNK: usize = 256;

struct Track {
    sample: Option<Arc<os_engine::sample::Sample>>,
    peak: f32,
    revision: u64,
}

/// The match as it is played, and the song without it, as late as with it.
struct Voice {
    after: MatchProcessor,
    before: MatchProcessor,
}

/// None: the song passes as it is.
struct ProcessorBox(Option<Voice>);

impl ProcessorBox {
    fn latency(&self) -> u32 {
        self.0.as_ref().map_or(0, |voice| voice.after.latency_samples())
    }

    /// `sides` through the match. `before`: how much of the song without it is heard instead, at the block's start and
    /// by how much more with each frame; `spare` holds that one meanwhile.
    fn play(&mut self, sides: [&mut [f32]; 2], spare: [&mut [f32]; 2], before: Option<(f32, f32)>) {
        let Some(voice) = &mut self.0 else { return };
        let ([left, right], [spare_left, spare_right]) = (sides, spare);
        let Some((from, step)) = before else { return voice.after.process(left, right) };
        spare_left.copy_from_slice(left);
        spare_right.copy_from_slice(right);
        voice.after.process(left, right);
        voice.before.process(spare_left, spare_right);
        for (side, spare) in [(left, spare_left), (right, spare_right)] {
            for (i, (x, b)) in side.iter_mut().zip(spare).enumerate() {
                *x += (*b - *x) * (from + step * i as f32).clamp(0.0, 1.0);
            }
        }
    }
}

pub(crate) struct SharedRef {
    pub(crate) path: Mutex<String>,
    revision: AtomicU64,
    pending_track: AtomicPtr<Track>,
    retired_track: AtomicPtr<Track>,
    stop: AtomicBool,
    pub(crate) listen: AtomicBool,
    pub(crate) bypass: AtomicBool,
    pub(crate) monitor: AtomicU8,
    pub(crate) page: AtomicU8,
    pub(crate) message: Mutex<String>,
    pub(crate) edits: Mutex<Vec<String>>,
    pub(crate) levels: [AtomicU32; 3],
    pub(crate) ready: AtomicBool,
    pub(crate) invalid_range: AtomicBool,
    pub(crate) rate: AtomicU32,
    capture_left: Box<[AtomicU32]>,
    capture_right: Box<[AtomicU32]>,
    capture_written: AtomicU64,
    /// The reference as measured, the mix as measured, and the match between them: there is one only after the mix has
    /// been measured at the user's word, and it stays as it is until the next time.
    pub(crate) reference: Mutex<Option<Measurement>>,
    mix: Mutex<Option<Measurement>>,
    pub(crate) held: Mutex<Option<MatchResult>>,
    held_revision: AtomicU64,
    /// Another reference was chosen: what is known of the mix is matched to it.
    rematch: AtomicBool,
    pub(crate) measuring: AtomicBool,
    /// How often it was asked for, and where in what is captured the last time began.
    asked: AtomicU64,
    measure_from: AtomicU64,
    pub(crate) seconds: AtomicU32,
    /// Why the mix could not be measured.
    pub(crate) notice: Mutex<String>,
    pub(crate) latency: AtomicU32,
    built: Mutex<Option<(MatchSettings, bool, u64, u32)>>,
    pending_proc: AtomicPtr<ProcessorBox>,
    retired_proc: AtomicPtr<ProcessorBox>,
}

impl SharedRef {
    fn new() -> Self {
        let zero = || AtomicU32::new(0);
        let capture_left = (0..CAPTURE_FRAMES).map(|_| zero()).collect::<Vec<_>>().into_boxed_slice();
        let capture_right = (0..CAPTURE_FRAMES).map(|_| zero()).collect::<Vec<_>>().into_boxed_slice();
        Self {
            path: Mutex::new(String::new()),
            revision: AtomicU64::new(1),
            pending_track: AtomicPtr::new(std::ptr::null_mut()),
            retired_track: AtomicPtr::new(std::ptr::null_mut()),
            stop: AtomicBool::new(false),
            listen: AtomicBool::new(false),
            bypass: AtomicBool::new(false),
            monitor: AtomicU8::new(1),
            page: AtomicU8::new(0),
            message: Mutex::new("Load a song, play your mix, then compare.".into()),
            edits: Mutex::new(Vec::new()),
            levels: std::array::from_fn(|_| AtomicU32::new(f32::NEG_INFINITY.to_bits())),
            ready: AtomicBool::new(false),
            invalid_range: AtomicBool::new(false),
            rate: AtomicU32::new(48_000),
            capture_left,
            capture_right,
            capture_written: AtomicU64::new(0),
            reference: Mutex::new(None),
            mix: Mutex::new(None),
            held: Mutex::new(None),
            held_revision: AtomicU64::new(0),
            rematch: AtomicBool::new(false),
            measuring: AtomicBool::new(false),
            asked: AtomicU64::new(0),
            measure_from: AtomicU64::new(0),
            seconds: AtomicU32::new(0),
            notice: Mutex::new(String::new()),
            latency: AtomicU32::new(0),
            built: Mutex::new(None),
            pending_proc: AtomicPtr::new(std::ptr::null_mut()),
            retired_proc: AtomicPtr::new(std::ptr::null_mut()),
        }
    }

    pub(crate) fn request(&self, path: String, undo: bool) {
        if undo {
            self.remember();
            self.rematch.store(true, Ordering::Release);
            if path.is_empty() {
                *self.mix.lock().unwrap() = None;
            }
        }
        *self.path.lock().unwrap() = path;
        self.listen.store(false, Ordering::Release);
        self.bypass.store(false, Ordering::Release);
        self.ready.store(false, Ordering::Release);
        self.revision.fetch_add(1, Ordering::AcqRel);
        *self.message.lock().unwrap() = "Loading reference…".into();
    }

    /// The reference and the match as they are now, for one step of undo.
    fn remember(&self) {
        let patch = serde_json::json!({ "fields": self.fields() }).to_string();
        let mut edits = self.edits.lock().unwrap();
        if edits.len() >= 128 {
            edits.remove(0);
        }
        edits.push(patch);
    }

    fn fields(&self) -> BTreeMap<String, String> {
        let held = self.held.lock().unwrap().as_ref().map(MatchResult::to_json);
        BTreeMap::from([
            ("reference_path".into(), serde_json::to_string(&*self.path.lock().unwrap()).unwrap()),
            ("match_state".into(), serde_json::to_string(&held).unwrap()),
        ])
    }

    fn hold(&self, result: Option<MatchResult>) {
        let mut held = self.held.lock().unwrap();
        if *held != result {
            *held = result;
            self.held_revision.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Listens to the mix from now on; it ends by itself once the song stops, or at a second call.
    pub(crate) fn measure(&self) {
        if self.measuring.load(Ordering::Acquire) {
            return self.measuring.store(false, Ordering::Release);
        }
        self.notice.lock().unwrap().clear();
        self.listen.store(false, Ordering::Release);
        self.seconds.store(0, Ordering::Release);
        self.measure_from.store(self.capture_written.load(Ordering::Acquire), Ordering::Release);
        self.measuring.store(true, Ordering::Release);
        self.asked.fetch_add(1, Ordering::AcqRel);
    }

    fn measured(&self, left: &[f32], right: &[f32], rate: u32) {
        match matching::measure(left, right, rate) {
            Ok(mix) => {
                let result = self.reference.lock().unwrap().as_ref().map(|reference| MatchResult::between(&mix, reference));
                *self.mix.lock().unwrap() = Some(mix);
                if result.is_some() {
                    self.remember();
                    self.hold(result);
                }
            }
            Err(e) => *self.notice.lock().unwrap() = e.to_string(),
        }
    }

    /// Builds the match for the settings as they are now, unless it is there already. It allocates: never on the audio
    /// thread of a song that plays.
    fn refresh(&self, fx: &FxParams) {
        let rate = self.rate.load(Ordering::Acquire);
        let on = |k: usize| fx.v(k) != 0;
        let settings = MatchSettings {
            amount_percent: fx.v(4),
            balance: on(5),
            width: on(6),
            loudness: on(7),
            phase: if on(8) { Phase::Linear } else { Phase::Minimum },
        };
        let mut built = self.built.lock().unwrap();
        let held = self.held.lock().unwrap();
        let key = (settings, on(3), self.held_revision.load(Ordering::Acquire), rate);
        if *built == Some(key) || !(8_000..=192_000).contains(&rate) {
            return;
        }
        let next = ProcessorBox(held.as_ref().map(|held| Voice {
            after: MatchProcessor::new(held, &settings, rate),
            // With Level match it is as loud as the match, so that louder is not taken for better.
            before: MatchProcessor::new(held, &MatchSettings { balance: false, width: false, loudness: settings.loudness && on(3), ..settings }, rate),
        }));
        self.latency.store(next.latency(), Ordering::Release);
        *built = Some(key);
        let old = self.pending_proc.swap(Box::into_raw(Box::new(next)), Ordering::AcqRel);
        if !old.is_null() {
            drop(unsafe { Box::from_raw(old) });
        }
    }

    #[cfg(test)]
    pub(crate) fn loaded(&self) -> bool {
        self.message.lock().unwrap().starts_with("Ready")
    }

    fn reclaim<T>(slot: &AtomicPtr<T>) {
        let p = slot.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if !p.is_null() {
            unsafe {
                drop(Box::from_raw(p));
            }
        }
    }

}

impl Drop for SharedRef {
    fn drop(&mut self) {
        Self::reclaim(&self.pending_track);
        Self::reclaim(&self.retired_track);
        Self::reclaim(&self.pending_proc);
        Self::reclaim(&self.retired_proc);
    }
}

struct RefParams {
    fx: Arc<FxParams>,
    shared: Arc<SharedRef>,
}

unsafe impl Params for RefParams {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
        self.fx.param_map()
    }
    fn serialize_fields(&self) -> BTreeMap<String, String> {
        let mut f = self.fx.serialize_fields();
        f.extend(self.shared.fields());
        f
    }
    fn deserialize_fields(&self, f: &BTreeMap<String, String>) {
        self.fx.deserialize_fields(f);
        // The match of a project is played as it was saved, whatever has become of the reference's file.
        let held = f
            .get("match_state")
            .and_then(|s| serde_json::from_str::<Option<String>>(s).ok().flatten())
            .and_then(|json| MatchResult::from_json(&json));
        *self.shared.mix.lock().unwrap() = held.as_ref().map(|held| held.mix.clone());
        self.shared.rematch.store(false, Ordering::Release);
        self.shared.hold(held);
        self.shared.refresh(&self.fx);
        let path = f
            .get("reference_path")
            .and_then(|s| serde_json::from_str::<String>(s).ok())
            .filter(|s| s.len() < 32768)
            .unwrap_or_default();
        if path != *self.shared.path.lock().unwrap() {
            self.shared.request(path, false);
        }
    }
}

pub struct Reference {
    pub(crate) params: Arc<RefParams>,
    worker: Option<JoinHandle<()>>,
    track: Option<Box<Track>>,
    now: Box<ProcessorBox>,
    /// The match that takes over, and how many frames it has heard.
    next: Option<Box<ProcessorBox>>,
    heard: usize,
    /// How much of the song without the match is heard.
    before: f32,
    scratch: Box<[[f32; CHUNK]; 4]>,
    meters: Option<[EbuR128; 2]>,
    rate: u32,
    pub(crate) offline: bool,
    blend: f32,
    gain: f32,
    target: f32,
    frames: u64,
    tick: usize,
    last_end: Option<i64>,
    fallback: i64,
    last_region: [i32; 2],
    capture_pos: usize,
    capture_count: u64,
    last_reported_latency: u32,
}

impl Default for Reference {
    fn default() -> Self {
        let shared = Arc::new(SharedRef::new());
        let params = Arc::new(RefParams {
            fx: Arc::new(FxParams::new(&panel::SPEC)),
            shared: shared.clone(),
        });
        let worker_shared = shared.clone();
        let worker_fx = params.fx.clone();
        let worker = thread::spawn(move || {
            let mut seen_rev = 0u64;
            let (mut left, mut right) = (Vec::<f32>::new(), Vec::<f32>::new());
            let (mut asked, mut listening, mut read, mut moved) = (0u64, false, 0u64, Instant::now());
            while !worker_shared.stop.load(Ordering::Acquire) {
                SharedRef::reclaim(&worker_shared.retired_track);
                SharedRef::reclaim(&worker_shared.retired_proc);
                let revision = worker_shared.revision.load(Ordering::Acquire);
                if revision != seen_rev {
                    let path = worker_shared.path.lock().unwrap().clone();
                    let result = (|| -> Result<(Option<Arc<os_engine::sample::Sample>>, f32, Option<Measurement>, String), String> {
                        if path.is_empty() {
                            return Ok((None, 0.0, None, "Load a song, play your mix, then compare.".into()));
                        }
                        let meta = std::fs::metadata(&path).map_err(|_| {
                            "Missing file. Use Load / relink to locate the song.".to_string()
                        })?;
                        if meta.len() > 256 * 1024 * 1024 {
                            return Err("Reference file exceeds 256 MiB.".into());
                        }
                        let sample = os_engine::sample::load_shared(Path::new(&path))
                            .map_err(|e| format!("Could not load reference: {e}"))?;
                        if !(8_000..=192_000).contains(&sample.rate)
                            || sample.frames() == 0
                            || sample.frames() > sample.rate as usize * 1200
                        {
                            return Err("Use audio between 8–192 kHz, up to 20 minutes.".into());
                        }
                        let mut peak = 0f32;
                        for x in sample.left.iter().chain(&sample.right) {
                            if !x.is_finite() {
                                return Err("Reference contains invalid samples.".into());
                            }
                            peak = peak.max(x.abs());
                        }
                        let measured = matching::measure(&sample.left, &sample.right, sample.rate)
                            .map_err(|e| e.to_string())?;
                        Ok((
                            Some(sample),
                            peak,
                            Some(measured),
                            "Ready. Reference gain is capped using source peaks (-1 dBFS target).".into(),
                        ))
                    })();
                    if worker_shared.revision.load(Ordering::Acquire) == revision {
                        let (data, peak, measured, msg) = match result {
                            Ok((sample, peak, measured, msg)) => (sample, peak, measured, msg),
                            Err(e) => (None, 0.0, None, e),
                        };
                        let old = worker_shared.pending_track.swap(
                            Box::into_raw(Box::new(Track {
                                sample: data,
                                peak,
                                revision,
                            })),
                            Ordering::AcqRel,
                        );
                        if !old.is_null() {
                            unsafe {
                                drop(Box::from_raw(old));
                            }
                        }
                        if worker_shared.rematch.swap(false, Ordering::AcqRel) {
                            let mix = worker_shared.mix.lock().unwrap();
                            worker_shared.hold(mix.as_ref().zip(measured.as_ref()).map(|(mix, reference)| MatchResult::between(mix, reference)));
                        }
                        *worker_shared.reference.lock().unwrap() = measured;
                        *worker_shared.message.lock().unwrap() = msg;
                    }
                    seen_rev = revision;
                }
                let rate = worker_shared.rate.load(Ordering::Acquire).clamp(8_000, 192_000) as usize;
                let now_asked = worker_shared.asked.load(Ordering::Acquire);
                if std::mem::replace(&mut asked, now_asked) != now_asked {
                    listening = true;
                    left.clear();
                    right.clear();
                    read = worker_shared.measure_from.load(Ordering::Acquire);
                    moved = Instant::now();
                }
                if listening {
                    // Read first: what was written until it ended is taken along.
                    let ended = !worker_shared.measuring.load(Ordering::Acquire);
                    let written = worker_shared.capture_written.load(Ordering::Acquire);
                    // The song's rate has changed and the count begun again; or this thread was held up for longer than
                    // the store lasts, and what was written over is left out.
                    read = read.min(written).max(written.saturating_sub(CAPTURE_FRAMES as u64 / 2));
                    if written > read {
                        moved = Instant::now();
                    }
                    let heard = |side: &[AtomicU32], k: u64| f32::from_bits(side[k as usize % CAPTURE_FRAMES].load(Ordering::Relaxed));
                    left.extend((read..written).map(|k| heard(&worker_shared.capture_left, k)));
                    right.extend((read..written).map(|k| heard(&worker_shared.capture_right, k)));
                    read = written;
                    worker_shared.seconds.store((left.len() / rate) as u32, Ordering::Release);
                    if left.len() >= MOST_SECONDS * rate
                        || left.len() >= ENOUGH_SECONDS * rate && moved.elapsed() > Duration::from_millis(400)
                    {
                        worker_shared.measuring.store(false, Ordering::Release);
                    }
                    if ended {
                        listening = false;
                        worker_shared.measured(&left, &right, rate as u32);
                        (left, right) = (Vec::new(), Vec::new());
                    }
                }
                worker_shared.refresh(&worker_fx);
                thread::sleep(Duration::from_millis(10));
            }
        });
        Self {
            params,
            worker: Some(worker),
            track: None,
            now: Box::new(ProcessorBox(None)),
            next: None,
            heard: 0,
            before: 0.,
            scratch: Box::new([[0.; CHUNK]; 4]),
            meters: None,
            rate: 48_000,
            offline: false,
            blend: 0.,
            gain: 1.,
            target: 1.,
            frames: 0,
            tick: 0,
            last_end: None,
            fallback: 0,
            last_region: [0, 0],
            capture_pos: 0,
            capture_count: 0,
            last_reported_latency: 0,
        }
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        self.params.shared.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        SharedRef::reclaim(&self.params.shared.pending_proc);
        SharedRef::reclaim(&self.params.shared.retired_proc);
    }
}

impl Reference {
    #[cfg(test)]
    pub(crate) fn loaded(&self) -> bool {
        self.track.as_ref().is_some_and(|t| {
            t.sample.is_some() && t.revision == self.params.shared.revision.load(Ordering::Acquire)
        })
    }
    #[cfg(test)]
    pub(crate) fn status(&self) -> String {
        self.params.shared.message.lock().unwrap().clone()
    }
    pub(crate) fn prepare(&mut self, rate: u32) {
        self.rate = rate;
        self.params.shared.rate.store(rate, Ordering::Release);
        self.params.shared.capture_written.store(0, Ordering::Release);
        self.capture_pos = 0;
        self.capture_count = 0;
        self.meters = Some(std::array::from_fn(|_| {
            EbuR128::new(2, rate, Mode::M | Mode::S).unwrap()
        }));
        os_dsp::resample::weights(
            0.3,
            1.1,
            16,
            os_dsp::resample::Quality::Table,
            &mut [0.; 32],
        );
        // The first block has the match already, in a render as in a song that plays.
        self.params.shared.refresh(&self.params.fx);
        self.next = None;
        let built = self.params.shared.pending_proc.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if !built.is_null() {
            self.now = unsafe { Box::from_raw(built) };
        }
        self.reset();
    }
    fn reset_measure(&mut self) {
        if let Some(meters) = &mut self.meters {
            for meter in meters {
                meter.reset();
            }
        }
        self.frames = 0;
        self.tick = 0;
        self.params.shared.ready.store(false, Ordering::Release);
    }
    fn capture(&mut self, l: &[f32], r: &[f32]) {
        let frames = l.len().min(r.len());
        let mut pos = self.capture_pos;
        let mut count = self.capture_count;
        for i in 0..frames {
            let shared = &self.params.shared;
            shared.capture_left[pos].store(l[i].to_bits(), Ordering::Relaxed);
            shared.capture_right[pos].store(r[i].to_bits(), Ordering::Relaxed);
            pos += 1;
            if pos == CAPTURE_FRAMES {
                pos = 0;
            }
            count += 1;
        }
        self.capture_pos = pos;
        self.capture_count = count;
        self.params
            .shared
            .capture_written
            .store(count, Ordering::Release);
    }
    /// The song through the match. A new one hears it for as long as its filter is and then comes in over 20 ms, so
    /// that no knob clicks.
    fn matched(&mut self, l: &mut [f32], r: &mut [f32], live: bool) {
        let shared = &self.params.shared;
        if self.next.is_none() && shared.retired_proc.load(Ordering::Acquire).is_null() {
            let built = shared.pending_proc.swap(std::ptr::null_mut(), Ordering::AcqRel);
            if !built.is_null() {
                self.next = Some(unsafe { Box::from_raw(built) });
                self.heard = 0;
            }
        }
        if self.now.0.is_none() && self.next.as_ref().is_none_or(|next| next.0.is_none()) {
            if let Some(next) = self.next.take() {
                shared.retired_proc.store(Box::into_raw(next), Ordering::Release);
            }
            return;
        }
        let want = live && shared.bypass.load(Ordering::Relaxed);
        let step = if want { 1. } else { -1. } / (0.01 * self.rate as f32);
        // Both are kept going while they can be compared.
        let compared = live && (shared.page.load(Ordering::Relaxed) == 1 || want || self.before > 0.);
        let fade = self.rate as usize / 50;
        for (l, r) in l.chunks_mut(CHUNK).zip(r.chunks_mut(CHUNK)) {
            let n = l.len();
            let [next_left, next_right, a, b] = &mut *self.scratch;
            let (next_left, next_right) = (&mut next_left[..n], &mut next_right[..n]);
            let before = compared.then_some((self.before, step));
            if self.next.is_some() {
                next_left.copy_from_slice(l);
                next_right.copy_from_slice(r);
            }
            self.now.play([&mut *l, &mut *r], [&mut a[..n], &mut b[..n]], before);
            if let Some(next) = &mut self.next {
                next.play([&mut *next_left, &mut *next_right], [&mut a[..n], &mut b[..n]], before);
                let warm = next.0.as_ref().map_or(0, |voice| voice.after.warm_up());
                for (side, next) in [(l, next_left), (r, next_right)] {
                    for (i, (x, new)) in side.iter_mut().zip(next).enumerate() {
                        let come = (self.heard + i).saturating_sub(warm) as f32 / fade as f32;
                        *x += (*new - *x) * come.min(1.);
                    }
                }
                self.heard += n;
                if self.heard >= warm + fade && let Some(next) = self.next.take() {
                    let old = std::mem::replace(&mut self.now, next);
                    shared.retired_proc.store(Box::into_raw(old), Ordering::Release);
                }
            }
            self.before = (self.before + step * n as f32).clamp(0., 1.);
        }
    }

    pub(crate) fn audio(&mut self, l: &mut [f32], r: &mut [f32], playing: bool, pos: Option<i64>) {
        let live = !self.offline && !exporting();
        if !live {
            // A render goes faster than the thread that builds, and may wait for it.
            self.params.shared.refresh(&self.params.fx);
        } else if playing && self.params.shared.measuring.load(Ordering::Acquire) {
            self.capture(l, r);
        }
        self.matched(l, r, live);
        if !live {
            return;
        }
        let shared = &self.params.shared;
        if self.blend < 1e-6 && shared.retired_track.load(Ordering::Acquire).is_null() {
            let ptr = shared.pending_track.swap(std::ptr::null_mut(), Ordering::AcqRel);
            if !ptr.is_null() {
                let next = unsafe { Box::from_raw(ptr) };
                if let Some(old) = self.track.replace(next) {
                    shared
                        .retired_track
                        .store(Box::into_raw(old), Ordering::Release);
                }
                self.reset_measure();
            }
        }
        let region = [self.params.fx.v(0), self.params.fx.v(1)];
        let pos = pos.unwrap_or(self.fallback);
        if self.last_end.is_some_and(|p| p != pos) || region != self.last_region {
            self.reset_measure();
            self.blend = 0.;
        }
        self.last_region = region;
        self.last_end = Some(if playing { pos + l.len() as i64 } else { pos });
        self.fallback = self.last_end.unwrap();
        let valid = self.track.as_ref().and_then(|t| t.sample.as_ref());
        let current = self.track.as_ref().is_some_and(|t| {
            t.revision == self.params.shared.revision.load(Ordering::Acquire)
        });
        let mut range = None;
        if let Some(s) = valid {
            let start = region[0] as f64 / 10. * s.rate as f64;
            let length = (region[1] as f64 / 10. * s.rate as f64).min(s.frames() as f64 - start);
            if length > 1. {
                range = Some((start, length));
            }
        }
        self.params
            .shared
            .invalid_range
            .store(valid.is_some() && range.is_none(), Ordering::Relaxed);
        let match_on = self.params.fx.v(3) != 0;
        let listen = self.params.shared.listen.load(Ordering::Acquire);
        let trim = 10f32.powf(self.params.fx.v(2) as f32 / 200.);
        let limit = self
            .track
            .as_ref()
            .map_or(1., |t| if t.peak > 0. { 0.8912509 / t.peak } else { 1. });
        let smooth = 1. - (-1. / (0.2 * self.rate as f32)).exp();
        let step = 1. / (0.02 * self.rate as f32);
        let mut input = [0.; 512];
        let mut reference = [0.; 512];
        for start_index in (0..l.len()).step_by(256) {
            let n = (l.len() - start_index).min(256);
            for i in 0..n {
                let index = start_index + i;
                input[2 * i] = l[index];
                input[2 * i + 1] = r[index];
                let (mut a, mut b) = (0., 0.);
                if playing {
                    if let (Some(s), Some((start, length))) = (valid, range) {
                        let ratio = s.rate as f64 / self.rate as f64;
                        let within =
                            ((pos.max(0) as f64 + index as f64) * ratio).rem_euclid(length);
                        let sample = os_dsp::resample::read(
                            &s.left,
                            &s.right,
                            start + within,
                            ratio,
                            os_dsp::resample::Quality::Table,
                        );
                        let fade = (within / (s.rate as f64 * 0.003))
                            .min((length - within) / (s.rate as f64 * 0.003))
                            .clamp(0., 1.) as f32;
                        a = sample.0 * fade;
                        b = sample.1 * fade;
                    }
                }
                reference[2 * i] = a;
                reference[2 * i + 1] = b;
                let want = playing
                    && current
                    && range.is_some()
                    && listen
                    && (!match_on || self.params.shared.ready.load(Ordering::Relaxed));
                self.blend += (if want { 1. - self.blend } else { -self.blend }).clamp(-step, step);
                let target = (if match_on { self.target } else { 1. }) * trim;
                self.gain += smooth * (target.min(limit) - self.gain);
                let gain = self.gain.min(limit);
                if self.blend > 0. {
                    l[index] = input[2 * i] + (a * gain - input[2 * i]) * self.blend;
                    r[index] = input[2 * i + 1] + (b * gain - input[2 * i + 1]) * self.blend;
                }
            }
            if playing && range.is_some() {
                if let Some(meters) = &mut self.meters {
                    let _ = meters[0].add_frames_f32(&input[..n * 2]);
                    let _ = meters[1].add_frames_f32(&reference[..n * 2]);
                    self.frames += n as u64;
                    self.tick += n;
                    if self.tick >= self.rate as usize / 10 {
                        self.tick = 0;
                        let get = |meter: &EbuR128| {
                            if self.frames >= self.rate as u64 * 3 {
                                meter.loudness_shortterm()
                            } else {
                                meter.loudness_momentary()
                            }
                        };
                        let a = get(&meters[0]).unwrap_or(f64::NEG_INFINITY);
                        let b = get(&meters[1]).unwrap_or(f64::NEG_INFINITY);
                        self.params.shared.levels[0].store((a as f32).to_bits(), Ordering::Relaxed);
                        self.params.shared.levels[1].store((b as f32).to_bits(), Ordering::Relaxed);
                        if self.frames >= self.rate as u64 * 4 / 10
                            && a.is_finite()
                            && b.is_finite()
                            && a > -60.
                            && b > -60.
                            && (!listen || !self.params.shared.ready.load(Ordering::Acquire))
                        {
                            self.target = 10f32.powf(((a - b) as f32).clamp(-18., 18.) / 20.);
                            if !self.params.shared.ready.swap(true, Ordering::AcqRel) {
                                self.gain = (self.target * trim).min(limit);
                            }
                        }
                        self.params.shared.levels[2].store(
                            (20. * self.gain.max(1e-9).log10()).to_bits(),
                            Ordering::Relaxed,
                        );
                    }
                }
            }
        }
    }
}

impl Plugin for Reference {
    const NAME: &'static str = "ML Reference";
    const VENDOR: &'static str = "ML Studio";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];
    type SysExMessage = ();
    type BackgroundTask = ();
    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }
    fn editor(&mut self, _: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        let mut shared = Shared::default();
        shared.extension = Some(Arc::new(panel::Panel {
            shared: self.params.shared.clone(),
        }));
        Some(Box::new(FxEditor::new(
            &panel::SPEC,
            self.params.fx.clone(),
            Arc::new(shared),
        )))
    }
    fn initialize(
        &mut self,
        _: &AudioIOLayout,
        c: &BufferConfig,
        ctx: &mut impl InitContext<Self>,
    ) -> bool {
        if !(8000.0..=192000.0).contains(&c.sample_rate) {
            return false;
        }
        self.offline = c.process_mode == ProcessMode::Offline;
        self.prepare(c.sample_rate.round() as u32);
        self.last_reported_latency = self.now.latency();
        ctx.set_latency_samples(self.last_reported_latency);
        true
    }
    fn reset(&mut self) {
        self.reset_measure();
        self.blend = 0.;
        self.gain = 1.;
        self.target = 1.;
        self.last_end = None;
        self.fallback = 0;
        for voice in [Some(&mut self.now), self.next.as_mut()].into_iter().flatten().filter_map(|one| one.0.as_mut()) {
            voice.after.reset();
            voice.before.reset();
        }
    }
    fn process(
        &mut self,
        b: &mut Buffer,
        _: &mut AuxiliaryBuffers,
        ctx: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let t = ctx.transport();
        let playing = t.playing;
        let pos = t.pos_samples();
        let ch = b.as_slice();
        if ch.len() >= 2 {
            let (l, r) = ch.split_at_mut(1);
            self.audio(l[0], r[0], playing, pos);
        }
        let latency = self.now.latency();
        if latency != self.last_reported_latency {
            self.last_reported_latency = latency;
            ctx.set_latency_samples(latency);
        }
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Reference {
    const CLAP_ID: &'static str = "com.aquila.studio.reference";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Reference comparison and match balance, width and loudness");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Utility,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for Reference {
    const VST3_CLASS_ID: [u8; 16] = *b"MLReference00001";
    const VST3_SUBCATEGORIES: &[Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::Tools];
}

pub type Effect = Reference;

#[cfg(not(feature = "linked"))]
nih_export_clap!(Effect);
#[cfg(not(feature = "linked"))]
nih_export_vst3!(Effect);
os_plugkit::linked_clap_entry!(Effect);

#[cfg(test)]
pub(crate) mod test_support {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    struct CountingAlloc;
    thread_local! {
        static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
    }
    #[global_allocator]
    static ALLOC: CountingAlloc = CountingAlloc;
    unsafe impl GlobalAlloc for CountingAlloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            COUNT.with(|c| if let Some(n) = c.get() { c.set(Some(n + 1)); });
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            COUNT.with(|c| if let Some(n) = c.get() { c.set(Some(n + 1)); });
            unsafe { System.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            COUNT.with(|c| if let Some(n) = c.get() { c.set(Some(n + 1)); });
            unsafe { System.realloc(ptr, layout, size) }
        }
    }
    pub(crate) fn no_alloc(f: impl FnOnce()) {
        COUNT.with(|c| c.set(Some(0)));
        f();
        let n = COUNT.with(|c| c.replace(None).unwrap());
        assert_eq!(n, 0, "audio processing allocated or freed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lemon_small_fx::editor::Extension as _;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU64;

    const RATE: u32 = 48_000;

    fn temp_wav(name: &str, left: &[f32], right: &[f32], rate: u32) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "ml-reference-{name}-{}-{n}.wav",
            std::process::id()
        ));
        let data: Vec<f32> = left.iter().zip(right).flat_map(|(&a, &b)| [a, b]).collect();
        os_engine::wav::write_f32_stereo(
            &mut std::fs::File::create(&path).unwrap(),
            rate,
            &data,
        )
        .unwrap();
        path
    }

    fn wait_until(mut check: impl FnMut() -> bool) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !check() {
            assert!(std::time::Instant::now() < until, "timed out");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_status(p: &Reference, contains: &str) -> String {
        let mut status = String::new();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            status = p.status();
            if status.contains(contains) && !status.starts_with("Loading") {
                return status;
            }
            assert!(
                std::time::Instant::now() < until,
                "status stayed {status:?}, wanted {contains:?}"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn set(p: &Reference, k: usize, plain: i32) {
        let setting = &panel::SPEC.settings[k];
        let norm = (plain - setting.range.0) as f32
            / (setting.range.1 - setting.range.0).max(1) as f32;
        p.params.fx.live.set(p.params.fx.p[k].as_ptr(), norm);
    }

    fn noise(seconds: f64, seed: u64) -> (Vec<f32>, Vec<f32>) {
        let frames = (seconds * RATE as f64).round() as usize;
        let mut state = seed;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let unit = ((state >> 33) as u32) as f64 / (1u64 << 31) as f64;
            ((unit * 2.0 - 1.0) * 0.12) as f32
        };
        let left: Vec<f32> = (0..frames).map(|_| next()).collect();
        let right: Vec<f32> = (0..frames).map(|_| next()).collect();
        (left, right)
    }

    fn peaking(samples: &mut [f32], f0: f64, q: f64, gain_db: f64) {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = std::f64::consts::TAU * f0 / RATE as f64;
        let alpha = w0.sin() / (2.0 * q);
        let b0 = (1.0 + alpha * a) / (1.0 + alpha / a);
        let b1 = (-2.0 * w0.cos()) / (1.0 + alpha / a);
        let b2 = (1.0 - alpha * a) / (1.0 + alpha / a);
        let a1 = (-2.0 * w0.cos()) / (1.0 + alpha / a);
        let a2 = (1.0 - alpha / a) / (1.0 + alpha / a);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0, 0.0, 0.0);
        for sample in samples.iter_mut() {
            let x = f64::from(*sample);
            let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = x;
            y2 = y1;
            y1 = y;
            *sample = y as f32;
        }
    }

    #[test]
    fn silent_and_too_short_references_are_refused_with_plain_messages() {
        let mut p = Reference::default();
        p.prepare(RATE);
        let silence = temp_wav("silence", &vec![0.0; RATE as usize], &vec![0.0; RATE as usize], RATE);
        p.params.shared.request(silence.to_string_lossy().into_owned(), false);
        let status = wait_status(&p, "silent");
        assert_eq!(status, "The song is silent.");
        assert!(!p.loaded());
        let short_l: Vec<f32> = (0..RATE as usize / 5)
            .map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / RATE as f64).sin() as f32 * 0.2)
            .collect();
        let short = temp_wav("short", &short_l, &short_l, RATE);
        p.params.shared.request(short.to_string_lossy().into_owned(), false);
        let status = wait_status(&p, "short");
        assert_eq!(status, "The song is too short to measure.");
        assert!(!p.loaded());
    }

    /// Plays `l` and `r` through it from the song's start, in blocks as a host has them.
    fn play(p: &mut Reference, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (l.to_vec(), r.to_vec());
        for (k, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
            p.audio(l, r, true, Some(480 * k as i64));
        }
        (l, r)
    }

    fn load(p: &Reference, name: &str, l: &[f32], r: &[f32]) -> PathBuf {
        let file = temp_wav(name, l, r, RATE);
        p.params.shared.request(file.to_string_lossy().into_owned(), false);
        wait_status(p, "Ready");
        wait_until(|| p.params.shared.reference.lock().unwrap().is_some());
        file
    }

    fn measure(p: &mut Reference, l: &[f32], r: &[f32]) -> MatchResult {
        let before = p.params.shared.held_revision.load(Ordering::Acquire);
        p.params.shared.measure();
        play(p, l, r);
        p.params.shared.measure();
        wait_until(|| p.params.shared.held_revision.load(Ordering::Acquire) != before);
        p.params.shared.held.lock().unwrap().clone().unwrap()
    }

    /// A reference, and the same song darker, narrower and quieter.
    fn songs() -> [(Vec<f32>, Vec<f32>); 2] {
        let (l, r) = noise(2.0, 17);
        let (mut mix_l, mut mix_r): (Vec<f32>, Vec<f32>) =
            l.iter().zip(&r).map(|(l, r)| ((l + r) * 0.25 + (l - r) * 0.18, (l + r) * 0.25 - (l - r) * 0.18)).unzip();
        for (f0, q, gain_db) in [(120.0, 0.7, 4.0), (4_000.0, 0.9, -3.0), (10_000.0, 1.2, 2.5)] {
            peaking(&mut mix_l, f0, q, gain_db);
            peaking(&mut mix_r, f0, q, gain_db);
        }
        [(l, r), (mix_l, mix_r)]
    }

    #[test]
    fn a_measured_mix_comes_near_the_reference_in_balance_width_and_loudness() {
        let [(ref_l, ref_r), (mix_l, mix_r)] = songs();
        let mut p = Reference::default();
        p.prepare(RATE);
        set(&p, 4, 100);
        load(&p, "near", &ref_l, &ref_r);
        measure(&mut p, &mix_l, &mix_r);
        p.prepare(RATE);
        let (out_l, out_r) = play(&mut p, &mix_l, &mix_r);
        let [reference, mix, matched] = [(&ref_l, &ref_r), (&mix_l, &mix_r), (&out_l, &out_r)].map(|(l, r)| matching::measure(l, r, RATE).unwrap());
        let apart: Vec<f64> = (0..matching::BAND_COUNT)
            .filter(|&b| (60.0..=14_000.0).contains(&matching::BAND_CENTERS_HZ[b]))
            .map(|b| matched.bands[b].level_db - reference.bands[b].level_db)
            .collect();
        let mean = apart.iter().sum::<f64>() / apart.len() as f64;
        assert!(apart.iter().all(|x| (x - mean).abs() < 1.0), "{apart:.2?}");
        assert!((matched.loudness_lufs - reference.loudness_lufs).abs() < 0.5, "{} for {}", matched.loudness_lufs, reference.loudness_lufs);
        assert!((mix.loudness_lufs - reference.loudness_lufs).abs() > 3.0);
        let width = |m: &Measurement| m.bands[10..20].iter().map(|b| b.width).sum::<f64>() / 10.0;
        assert!((width(&matched) - width(&reference)).abs() < 0.04 && width(&mix) < width(&reference) - 0.1, "{} {} {}", width(&mix), width(&matched), width(&reference));
    }

    /// Songs from before the Match page have a reference to compare with, and stay as they are.
    #[test]
    fn a_reference_alone_changes_nothing() {
        let [(ref_l, ref_r), (mix_l, mix_r)] = songs();
        let mut p = Reference::default();
        p.prepare(RATE);
        load(&p, "alone", &ref_l, &ref_r);
        for page in [0, 1] {
            p.params.shared.page.store(page, Ordering::Relaxed);
            assert_eq!(play(&mut p, &mix_l, &mix_r), (mix_l.clone(), mix_r.clone()), "page {page}");
        }
        assert_eq!((p.now.latency(), p.params.shared.latency.load(Ordering::Relaxed)), (0, 0));
        assert_eq!(p.params.serialize_fields()["match_state"], "null");
    }

    #[test]
    fn a_match_stays_while_the_song_goes_on_until_the_mix_is_measured_again() {
        let [(ref_l, ref_r), (mix_l, mix_r)] = songs();
        let mut p = Reference::default();
        p.prepare(RATE);
        load(&p, "stays", &ref_l, &ref_r);
        let held = measure(&mut p, &mix_l, &mix_r);
        play(&mut p, &ref_r, &mix_l);
        thread::sleep(Duration::from_millis(60));
        assert_eq!(p.params.shared.held.lock().unwrap().as_ref(), Some(&held));
        assert_ne!(measure(&mut p, &ref_r, &mix_l), held);
        // The step before is one undo away, and clearing the reference takes the match along.
        assert_eq!(p.params.shared.edits.lock().unwrap().len(), 2);
        p.params.shared.request(String::new(), true);
        wait_until(|| p.params.shared.held.lock().unwrap().is_none());
        assert!(p.params.shared.edits.lock().unwrap().last().unwrap().contains("curve_db"));
    }

    /// A project opened anew has the match from its first sample, in a render too and with the reference's file gone.
    #[test]
    fn a_saved_match_plays_the_same_from_the_first_sample_without_the_file() {
        let [(ref_l, ref_r), (mix_l, mix_r)] = songs();
        let mut p = Reference::default();
        p.prepare(RATE);
        set(&p, 4, 80);
        let file = load(&p, "saved", &ref_l, &ref_r);
        measure(&mut p, &mix_l, &mix_r);
        let fields = p.params.serialize_fields();
        assert!(fields.values().map(String::len).sum::<usize>() < 4_096);
        std::fs::remove_file(&file).unwrap();
        p.prepare(RATE);
        let heard = play(&mut p, &mix_l, &mix_r);
        assert_ne!(heard.0, mix_l);
        for offline in [false, true] {
            let mut q = Reference::default();
            q.params.deserialize_fields(&fields);
            set(&q, 4, 80);
            q.offline = offline;
            q.prepare(RATE);
            assert!(play(&mut q, &mix_l, &mix_r) == heard, "offline {offline}");
            wait_status(&q, "Missing");
            assert!(q.params.shared.held.lock().unwrap().is_some());
        }
    }

    /// Turning Amount, switching and going back to the song without the match: a pure tone stays without a click.
    #[test]
    fn no_control_clicks() {
        let [(ref_l, ref_r), (mix_l, mix_r)] = songs();
        let mut p = Reference::default();
        p.prepare(RATE);
        load(&p, "clicks", &ref_l, &ref_r);
        measure(&mut p, &mix_l, &mix_r);
        p.params.shared.page.store(1, Ordering::Relaxed);
        p.prepare(RATE);
        let tone: Vec<f32> = (0..96_000).map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / RATE as f64).sin() as f32 * 0.2).collect();
        let (mut l, mut r) = (tone.clone(), tone);
        for (k, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
            match k {
                20 => set(&p, 4, 100),
                40 => set(&p, 4, 0),
                60 => set(&p, 5, 0),
                80 => set(&p, 7, 0),
                100 | 140 => p.params.shared.bypass.store(k == 100, Ordering::Relaxed),
                120 => set(&p, 4, 100),
                160 => p.params.shared.hold(None),
                _ => {}
            }
            p.params.shared.refresh(&p.params.fx);
            SharedRef::reclaim(&p.params.shared.retired_proc);
            p.audio(l, r, true, Some(480 * k as i64));
        }
        assert!(p.next.is_none() && p.now.0.is_none(), "the last one has come and gone");
        // A tone bends by at most this from one sample to the next; a step of a hundredth would be far over.
        let most = 0.2 * 2.0 * (std::f32::consts::TAU * 440.0 / RATE as f32).powi(2);
        let worst = l[2_000..].windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
        assert!(worst < 3.0 * most, "{worst} for {most}");
    }

    #[test]
    fn playing_does_not_allocate() {
        let [(ref_l, ref_r), (mix_l, mix_r)] = songs();
        let mut p = Reference::default();
        p.prepare(RATE);
        load(&p, "alloc", &ref_l, &ref_r);
        measure(&mut p, &mix_l, &mix_r);
        p.params.shared.page.store(1, Ordering::Relaxed);
        p.params.shared.measure();
        let (mut l, mut r) = (mix_l[..24_000].to_vec(), mix_r[..24_000].to_vec());
        crate::test_support::no_alloc(|| {
            for (k, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
                p.audio(l, r, true, Some(480 * k as i64));
            }
        });
    }

    #[test]
    fn the_delay_it_tells_is_the_delay_it_has() {
        let [(ref_l, ref_r), (mix_l, mix_r)] = songs();
        for phase in [0, 1] {
            let mut p = Reference::default();
            p.prepare(RATE);
            load(&p, "latency", &ref_l, &ref_r);
            set(&p, 8, phase);
            set(&p, 6, 0);
            measure(&mut p, &mix_l, &mix_r);
            p.prepare(RATE);
            let mut impulse = vec![0.0f32; 4_096];
            impulse[0] = 0.2;
            let (l, _) = play(&mut p, &impulse, &impulse);
            let peak = (0..l.len()).max_by(|a, b| l[*a].abs().total_cmp(&l[*b].abs())).unwrap();
            assert_eq!(peak as u32, p.now.latency(), "phase {phase}");
            assert!(peak > if phase == 1 { 600 } else { 100 });
        }
    }

    #[test]
    fn reference_match_reload_missing_and_callback_safety() {
        let mut c = Reference::default();
        c.prepare(48000);
        let steady = |frames: usize, amplitude: f32| -> Vec<f32> {
            (0..frames).map(|i| (std::f64::consts::TAU * 1_000.0 * i as f64 / 48_000.0).sin() as f32 * amplitude).collect()
        };
        let song = steady(48_000 * 4, 0.4);
        let path = temp_wav("direct", &song, &song, 48_000);
        let panel = panel::Panel {
            shared: c.params.shared.clone(),
        };
        let before = c.params.serialize_fields();
        panel.file_dropped(&path);
        assert_eq!(panel.take_state_edits().len(), 1);
        wait_load(&mut c);
        let saved = c.params.serialize_fields();
        assert_ne!(saved, before);
        let input = steady(48_000, 0.1);
        let mut l = input.clone();
        let mut r = l.clone();
        crate::test_support::no_alloc(|| c.audio(&mut l, &mut r, true, Some(0)));
        assert_eq!(l, input);
        c.params.shared.listen.store(true, Ordering::Release);
        l.copy_from_slice(&input);
        r.copy_from_slice(&input);
        crate::test_support::no_alloc(|| c.audio(&mut l, &mut r, true, Some(48000)));
        let rms = (l[4800..].iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / 43_200.0).sqrt();
        assert!((rms - 0.1 / 2f64.sqrt()).abs() < 0.002);
        c.offline = true;
        l.copy_from_slice(&input);
        r.copy_from_slice(&input);
        crate::test_support::no_alloc(|| c.audio(&mut l, &mut r, true, Some(96000)));
        assert_eq!(l, input);
        c.offline = false;
        // A render in real time has the song too, and never the reference.
        set_exporting(true);
        l.copy_from_slice(&input);
        r.copy_from_slice(&input);
        c.audio(&mut l, &mut r, true, Some(96000));
        assert_eq!(l, input);
        set_exporting(false);
        c.params.deserialize_fields(&before);
        c.params.deserialize_fields(&saved);
        assert_eq!(c.params.serialize_fields(), saved);
        assert!(!c.params.shared.listen.load(Ordering::Acquire));
        assert!(panel.take_state_edits().is_empty());
        wait_load(&mut c);
        c.params.shared.request(
            path.with_extension("missing")
                .to_string_lossy()
                .into_owned(),
            true,
        );
        // The worker finds the file missing off the audio thread: wait for it (a busy CI runner takes longer than 80 ms).
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !c.status().contains("Missing file") {
            assert!(std::time::Instant::now() < until, "the missing file was not reported");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        l.copy_from_slice(&input);
        r.copy_from_slice(&input);
        crate::test_support::no_alloc(|| c.audio(&mut l, &mut r, true, Some(0)));
        assert_eq!(l, input);
        assert!(c.status().contains("Missing file"));
        c.params
            .shared
            .request(path.to_string_lossy().into_owned(), true);
        wait_load(&mut c);
        set(&c, 0, 12000);
        c.params.shared.listen.store(true, Ordering::Release);
        l.copy_from_slice(&input);
        r.copy_from_slice(&input);
        crate::test_support::no_alloc(|| c.audio(&mut l, &mut r, true, Some(0)));
        assert_eq!(l, input);
    }

    fn wait_load(c: &mut Reference) {
        wait_until(|| {
            let (mut l, mut r) = ([0.; 64], [0.; 64]);
            crate::test_support::no_alloc(|| c.audio(&mut l, &mut r, false, Some(0)));
            c.loaded()
        });
    }

    #[test]
    fn reference_file_change_fades_old_audio_before_replacement() {
        let mut c = Reference::default();
        c.prepare(48000);
        set(&c, 3, 0);
        let song: Vec<f32> = (0..48_000 * 4).map(|i| (std::f64::consts::TAU * 1_000.0 * i as f64 / 48_000.0).sin() as f32 * 0.4).collect();
        c.params.shared.request(
            temp_wav("transition", &song, &song, 48_000)
                .to_string_lossy()
                .into_owned(),
            false,
        );
        wait_load(&mut c);
        c.params.shared.listen.store(true, Ordering::Release);
        let mut l = [0.1; 4096];
        let mut r = l;
        crate::test_support::no_alloc(|| c.audio(&mut l, &mut r, true, Some(1000)));
        c.params.shared.request(String::new(), true);
        l.fill(0.1);
        r.fill(0.1);
        crate::test_support::no_alloc(|| c.audio(&mut l, &mut r, true, Some(5096)));
        assert!(
            l[0] > 0.3,
            "old reference should continue through the fade: {}",
            l[0]
        );
        assert_eq!(l[2048], 0.1, "finished fade must restore the exact mix");
    }
}
