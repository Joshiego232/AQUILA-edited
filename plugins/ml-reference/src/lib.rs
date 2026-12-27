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
    time::Duration,
};

use matching::{
    Band, BAND_CENTERS_HZ, MatchCurve, MatchProcessor, MatchSettings, MatchState, Measurement,
    Phase,
};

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

/// Tests side by side don't hear of each other's renders.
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

/// About four seconds at 48 kHz, one second at 192 kHz.
const CAPTURE_FRAMES: usize = 192_000;
const MIN_CAPTURE_SECONDS: f64 = 0.5;

struct Track {
    sample: Option<Arc<os_engine::sample::Sample>>,
    peak: f32,
    revision: u64,
}

struct ProcessorBox {
    processor: Option<MatchProcessor>,
}

#[derive(Clone, Debug)]
pub(crate) struct MatchInfo {
    pub(crate) reference: Option<Measurement>,
    pub(crate) mix: Option<Measurement>,
    pub(crate) curve: Option<MatchCurve>,
    pub(crate) width_gain: f64,
    pub(crate) loudness_gain_db: f64,
    pub(crate) after_loudness: Option<f64>,
    pub(crate) latency: u32,
}

impl Default for MatchInfo {
    fn default() -> Self {
        Self {
            reference: None,
            mix: None,
            curve: None,
            width_gain: 1.0,
            loudness_gain_db: 0.0,
            after_loudness: None,
            latency: 0,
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
    pub(crate) info: Mutex<MatchInfo>,
    saved_state: Mutex<Option<MatchState>>,
    monitor_before_gain: AtomicU32,
    monitor_after_gain: AtomicU32,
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
            info: Mutex::new(MatchInfo::default()),
            saved_state: Mutex::new(None),
            monitor_before_gain: AtomicU32::new(1.0f32.to_bits()),
            monitor_after_gain: AtomicU32::new(1.0f32.to_bits()),
            pending_proc: AtomicPtr::new(std::ptr::null_mut()),
            retired_proc: AtomicPtr::new(std::ptr::null_mut()),
        }
    }

    pub(crate) fn request(&self, path: String, undo: bool) {
        let mut old = self.path.lock().unwrap();
        if undo {
            let patch = serde_json::json!({"fields":{"reference_path":serde_json::to_string(&*old).unwrap()}}).to_string();
            let mut q = self.edits.lock().unwrap();
            if q.len() >= 128 {
                q.remove(0);
            }
            q.push(patch);
        }
        if let Ok(mut saved) = self.saved_state.lock() {
            if saved
                .as_ref()
                .is_some_and(|state| state.reference_path != path)
            {
                *saved = None;
            }
        }
        *old = path;
        self.listen.store(false, Ordering::Release);
        self.bypass.store(false, Ordering::Release);
        self.ready.store(false, Ordering::Release);
        self.revision.fetch_add(1, Ordering::AcqRel);
        *self.message.lock().unwrap() = "Loading reference…".into();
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

    fn publish_proc(&self, processor: Option<MatchProcessor>) {
        let next = Box::into_raw(Box::new(ProcessorBox { processor }));
        let old = self.pending_proc.swap(next, Ordering::AcqRel);
        if !old.is_null() {
            unsafe {
                drop(Box::from_raw(old));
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
        let path = self.shared.path.lock().unwrap().clone();
        f.insert(
            "reference_path".into(),
            serde_json::to_string(&path).unwrap(),
        );
        let curve = {
            let info = self.shared.info.lock().unwrap();
            info.curve
        }
        .or_else(|| {
            self.shared
                .saved_state
                .lock()
                .unwrap()
                .as_ref()
                .map(|state| state.curve)
        })
        .unwrap_or_else(MatchCurve::flat);
        let phase = if self.fx.v(8) == 0 {
            Phase::Minimum
        } else {
            Phase::Linear
        };
        let state = MatchState {
            reference_path: path,
            curve,
            phase,
        };
        f.insert(
            "match_state".into(),
            serde_json::to_string(&state.to_json()).unwrap(),
        );
        f
    }
    fn deserialize_fields(&self, f: &BTreeMap<String, String>) {
        self.fx.deserialize_fields(f);
        let saved = f
            .get("match_state")
            .and_then(|s| serde_json::from_str::<String>(s).ok())
            .and_then(|json| MatchState::from_json(&json));
        let path_from_state = saved.as_ref().map(|state| state.reference_path.clone());
        if let Some(state) = saved {
            let phase = match state.phase {
                Phase::Minimum => 0,
                Phase::Linear => 1,
            };
            if self.fx.v(8) != phase {
                self.fx
                    .live
                    .set(self.fx.p[8].as_ptr(), if phase == 0 { 0.0 } else { 1.0 });
            }
            *self.shared.saved_state.lock().unwrap() = Some(state);
        }
        let path = f
            .get("reference_path")
            .and_then(|s| serde_json::from_str::<String>(s).ok())
            .or(path_from_state)
            .filter(|s| s.len() < 32768)
            .unwrap_or_default();
        if !path.is_empty() {
            self.shared.request(path, false);
        }
    }
}

fn dummy_measurement() -> Measurement {
    Measurement {
        bands: BAND_CENTERS_HZ.map(|center_hz| Band {
            center_hz,
            level_db: -200.0,
            width: 0.0,
        }),
        loudness_lufs: -20.0,
        crest_db: 0.0,
    }
}

pub struct Reference {
    pub(crate) params: Arc<RefParams>,
    worker: Option<JoinHandle<()>>,
    track: Option<Box<Track>>,
    active_proc: Option<Box<ProcessorBox>>,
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
    active_latency: u32,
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
            let mut ref_meas: Option<Measurement> = None;
            let mut mix_meas: Option<Measurement> = None;
            let mut mix_rev = 0u64;
            let mut ref_rev = 0u64;
            let mut last_written = 0u64;
            let mut last_rate = 0u32;
            let mut last_key: Option<(MatchSettings, Option<MatchCurve>, u64, u64, u32)> = None;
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
                        if let Some(measurement) = &measured {
                            ref_meas = Some(measurement.clone());
                        } else {
                            ref_meas = None;
                        }
                        ref_rev += 1;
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
                        {
                            let mut info = worker_shared.info.lock().unwrap();
                            info.reference = ref_meas.clone();
                        }
                        *worker_shared.message.lock().unwrap() = msg;
                    }
                    seen_rev = revision;
                }
                let rate = worker_shared.rate.load(Ordering::Acquire).clamp(8_000, 192_000);
                if rate != last_rate {
                    last_rate = rate;
                    last_written = 0;
                    last_key = None;
                }
                let written = worker_shared.capture_written.load(Ordering::Acquire);
                if written < last_written {
                    last_written = 0;
                }
                let min_advance = (rate as f64 * MIN_CAPTURE_SECONDS) as u64;
                if written >= last_written.saturating_add(min_advance)
                    && written >= min_advance
                {
                    last_written = written;
                    let len = written.min(CAPTURE_FRAMES as u64) as usize;
                    let start = if written >= CAPTURE_FRAMES as u64 {
                        (written % CAPTURE_FRAMES as u64) as usize
                    } else {
                        0
                    };
                    let mut left = Vec::with_capacity(len);
                    let mut right = Vec::with_capacity(len);
                    for i in 0..len {
                        let slot = (start + i) % CAPTURE_FRAMES;
                        left.push(f32::from_bits(
                            worker_shared.capture_left[slot].load(Ordering::Relaxed),
                        ));
                        right.push(f32::from_bits(
                            worker_shared.capture_right[slot].load(Ordering::Relaxed),
                        ));
                    }
                    if let Ok(measured) = matching::measure(&left, &right, rate) {
                        mix_meas = Some(measured);
                        mix_rev += 1;
                    }
                }
                let settings = MatchSettings {
                    amount_percent: worker_fx.v(4),
                    balance: worker_fx.v(5) != 0,
                    width: worker_fx.v(6) != 0,
                    loudness: worker_fx.v(7) != 0,
                    phase: if worker_fx.v(8) == 0 {
                        Phase::Minimum
                    } else {
                        Phase::Linear
                    },
                };
                let fresh_curve = match (&mix_meas, &ref_meas) {
                    (Some(mix), Some(reference)) => Some(MatchCurve::between(mix, reference)),
                    _ => None,
                };
                let saved_curve = worker_shared
                    .saved_state
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|state| state.curve);
                let effective_curve = fresh_curve.or(saved_curve);
                let key = (settings, effective_curve, mix_rev, ref_rev, rate);
                if last_key != Some(key) {
                    let dummy = dummy_measurement();
                    let (proc_mix, proc_ref) = match (&mix_meas, &ref_meas) {
                        (Some(mix), Some(reference)) => (mix, reference),
                        _ => (&dummy, &dummy),
                    };
                    let processor = effective_curve.map(|curve| {
                        MatchProcessor::from_curve(&curve, proc_mix, proc_ref, &settings, rate)
                    });
                    let latency = processor.as_ref().map_or(0, MatchProcessor::latency_samples);
                    let amount = f64::from(settings.amount_percent.clamp(0, 100)) / 100.0;
                    let width_gain = if settings.width {
                        let full = matching::width_side_gain(proc_mix, proc_ref);
                        1.0 + (full - 1.0) * amount
                    } else {
                        1.0
                    };
                    let loudness_gain_db = if settings.loudness
                        && proc_mix.loudness_lufs.is_finite()
                        && proc_ref.loudness_lufs.is_finite()
                    {
                        (proc_ref.loudness_lufs - proc_mix.loudness_lufs).clamp(-18.0, 18.0) * amount
                    } else {
                        0.0
                    };
                    let after_loudness = mix_meas.as_ref().map(|mix| {
                        if settings.loudness && ref_meas.is_some() {
                            mix.loudness_lufs
                                + (proc_ref.loudness_lufs - proc_mix.loudness_lufs).clamp(-18.0, 18.0)
                                    * amount
                        } else {
                            mix.loudness_lufs
                        }
                    });
                    let (before_gain, after_gain) = match (&mix_meas, &ref_meas) {
                        (Some(mix), Some(reference))
                            if mix.loudness_lufs.is_finite() && reference.loudness_lufs.is_finite() =>
                        {
                            let before_db =
                                (reference.loudness_lufs - mix.loudness_lufs).clamp(-18.0, 18.0);
                            let after_lufs = after_loudness.unwrap_or(mix.loudness_lufs);
                            let after_db =
                                (reference.loudness_lufs - after_lufs).clamp(-18.0, 18.0);
                            (
                                10f64.powf(before_db / 20.0) as f32,
                                10f64.powf(after_db / 20.0) as f32,
                            )
                        }
                        _ => (1.0, 1.0),
                    };
                    worker_shared
                        .monitor_before_gain
                        .store(before_gain.to_bits(), Ordering::Release);
                    worker_shared
                        .monitor_after_gain
                        .store(after_gain.to_bits(), Ordering::Release);
                    {
                        let mut info = worker_shared.info.lock().unwrap();
                        info.reference = ref_meas.clone();
                        info.mix = mix_meas.clone();
                        info.curve = effective_curve;
                        info.width_gain = width_gain;
                        info.loudness_gain_db = loudness_gain_db;
                        info.after_loudness = after_loudness;
                        info.latency = latency;
                    }
                    worker_shared.publish_proc(processor);
                    last_key = Some(key);
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        Self {
            params,
            worker: Some(worker),
            track: None,
            active_proc: None,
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
            active_latency: 0,
        }
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        self.params.shared.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.active_proc = None;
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
    pub(crate) fn audio(&mut self, l: &mut [f32], r: &mut [f32], playing: bool, pos: Option<i64>) {
        self.capture(l, r);
        let shared = &self.params.shared;
        if shared.retired_proc.load(Ordering::Acquire).is_null() {
            let ptr = shared.pending_proc.swap(std::ptr::null_mut(), Ordering::AcqRel);
            if !ptr.is_null() {
                let next = unsafe { Box::from_raw(ptr) };
                if let Some(old) = self.active_proc.replace(next) {
                    shared
                        .retired_proc
                        .store(Box::into_raw(old), Ordering::Release);
                }
            }
        }
        self.active_latency = self
            .active_proc
            .as_ref()
            .and_then(|boxed| boxed.processor.as_ref())
            .map_or(0, MatchProcessor::latency_samples);
        let live = !self.offline && !exporting();
        let page = shared.page.load(Ordering::Relaxed);
        let listening = shared.listen.load(Ordering::Relaxed);
        let bypass_live = live && shared.bypass.load(Ordering::Relaxed);
        if !bypass_live {
            if let Some(processor) = self
                .active_proc
                .as_mut()
                .and_then(|boxed| boxed.processor.as_mut())
            {
                processor.process(l, r);
            }
        }
        if !live {
            return;
        }
        if page == 1 && !listening {
            let gain = f32::from_bits(if bypass_live {
                shared.monitor_before_gain.load(Ordering::Relaxed)
            } else {
                shared.monitor_after_gain.load(Ordering::Relaxed)
            });
            if gain.is_finite() && (gain - 1.0).abs() > 1e-6 {
                for i in 0..l.len().min(r.len()) {
                    l[i] *= gain;
                    r[i] *= gain;
                }
            }
        }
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
        let match_on = self.params.fx.v(3) != 0 && page != 1;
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
        self.last_reported_latency = 0;
        ctx.set_latency_samples(0);
        true
    }
    fn reset(&mut self) {
        self.reset_measure();
        self.blend = 0.;
        self.gain = 1.;
        self.target = 1.;
        self.last_end = None;
        self.fallback = 0;
        if let Some(boxed) = &mut self.active_proc {
            if let Some(processor) = &mut boxed.processor {
                processor.reset();
            }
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
        if self.active_latency != self.last_reported_latency {
            self.last_reported_latency = self.active_latency;
            ctx.set_latency_samples(self.active_latency);
        }
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Reference {
    const CLAP_ID: &'static str = "com.mlstudio.reference";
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

    #[test]
    fn matched_known_eq_comes_back_within_one_db_and_can_be_saved_without_audio() {
        let (ref_l, ref_r) = noise(2.0, 17);
        let (mut mix_l, mut mix_r) = (ref_l.clone(), ref_r.clone());
        for (f0, q, gain_db) in [(120.0, 0.7, 4.0), (4_000.0, 0.9, -3.0), (10_000.0, 1.2, 2.5)] {
            peaking(&mut mix_l, f0, q, gain_db);
            peaking(&mut mix_r, f0, q, gain_db);
        }
        let reference_file = temp_wav("reference", &ref_l, &ref_r, RATE);
        let mut p = Reference::default();
        p.prepare(RATE);
        set(&p, 4, 100);
        p.params.shared.request(reference_file.to_string_lossy().into_owned(), false);
        wait_status(&p, "Ready");
        wait_until(|| p.params.shared.info.lock().unwrap().reference.is_some());
        let mut pos = 0i64;
        for chunk in 0..mix_l.len() / 512 {
            let range = chunk * 512..(chunk + 1) * 512;
            let (mut l, mut r) = (mix_l[range.clone()].to_vec(), mix_r[range.clone()].to_vec());
            p.audio(&mut l, &mut r, true, Some(pos));
            pos += 512;
        }
        wait_until(|| {
            let info = p.params.shared.info.lock().unwrap();
            info.mix.is_some() && info.curve.is_some() && info.latency > 0
        });
        let mut out_l = Vec::new();
        let mut out_r = Vec::new();
        let mut pos = 0i64;
        for chunk in 0..mix_l.len() / 512 {
            let range = chunk * 512..(chunk + 1) * 512;
            let (mut l, mut r) = (mix_l[range.clone()].to_vec(), mix_r[range.clone()].to_vec());
            p.audio(&mut l, &mut r, true, Some(pos));
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
            pos += 512;
        }
        let reference = matching::measure(&ref_l, &ref_r, RATE).unwrap();
        let matched = matching::measure(&out_l, &out_r, RATE).unwrap();
        for band in 0..matching::BAND_COUNT {
            let hz = matching::BAND_CENTERS_HZ[band];
            if (60.0..=14_000.0).contains(&hz) {
                let diff = matched.bands[band].level_db - reference.bands[band].level_db;
                assert!(diff.abs() < 1.0, "{hz} Hz: {diff:+.2} dB");
            }
        }
        let fields = p.params.serialize_fields();
        let saved = fields.get("match_state").expect("curve saved");
        assert!(saved.contains("reference"));
        assert!(saved.len() < 4_096);
        let mut q = Reference::default();
        q.params.deserialize_fields(&fields);
        let restored = q.params.shared.saved_state.lock().unwrap().clone().unwrap();
        assert_eq!(restored.reference_path, reference_file.to_string_lossy());
        assert!(restored.curve.gain_db.iter().any(|g| g.abs() > 0.01));
        assert!(q.params.shared.path.lock().unwrap().ends_with(".wav"));
    }

    #[test]
    fn playing_does_not_allocate() {
        let (ref_l, ref_r) = noise(1.0, 31);
        let reference_file = temp_wav("alloc", &ref_l, &ref_r, RATE);
        let mut p = Reference::default();
        p.prepare(RATE);
        p.params.shared.request(reference_file.to_string_lossy().into_owned(), false);
        wait_status(&p, "Ready");
        let mut pos = 0i64;
        for chunk in 0..ref_l.len() / 512 {
            let range = chunk * 512..(chunk + 1) * 512;
            let (mut l, mut r) = (ref_l[range.clone()].to_vec(), ref_r[range.clone()].to_vec());
            p.audio(&mut l, &mut r, true, Some(pos));
            pos += 512;
        }
        wait_until(|| p.params.shared.info.lock().unwrap().curve.is_some());
        let mut l = ref_l[..512].to_vec();
        let mut r = ref_r[..512].to_vec();
        crate::test_support::no_alloc(|| {
            p.audio(&mut l, &mut r, true, Some(pos));
        });
    }

    #[test]
    fn linear_phase_latency_matches_the_impulse() {
        let (ref_l, ref_r) = noise(1.0, 23);
        let reference_file = temp_wav("latency", &ref_l, &ref_r, RATE);
        let mut p = Reference::default();
        p.prepare(RATE);
        set(&p, 4, 100);
        set(&p, 6, 0); // Width off.
        set(&p, 7, 1); // Loudness on, limiter active.
        set(&p, 8, 1); // Linear phase.
        p.params.shared.request(reference_file.to_string_lossy().into_owned(), false);
        wait_status(&p, "Ready");
        let mut pos = 0i64;
        for chunk in 0..ref_l.len() / 512 {
            let range = chunk * 512..(chunk + 1) * 512;
            let (mut l, mut r) = (ref_l[range.clone()].to_vec(), ref_r[range.clone()].to_vec());
            p.audio(&mut l, &mut r, true, Some(pos));
            pos += 512;
        }
        wait_until(|| {
            let info = p.params.shared.info.lock().unwrap();
            info.mix.is_some() && info.curve.is_some() && info.reference.is_some()
        });
        // Give the worker time to rebuild with the linear phase selected above.
        let expected = {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                let latency = p.params.shared.info.lock().unwrap().latency;
                if latency > 100 {
                    break latency;
                }
                assert!(std::time::Instant::now() < until, "no linear processor");
                thread::sleep(Duration::from_millis(10));
            }
        };
        let mut impulse_l = vec![0.0f32; 4_096];
        impulse_l[0] = 0.2;
        let mut impulse_r = impulse_l.clone();
        p.audio(&mut impulse_l, &mut impulse_r, true, Some(0));
        let peak = impulse_l
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .map(|(i, _)| i as u32)
            .unwrap();
        assert_eq!(peak, expected, "reported latency {expected}");
    }
}
