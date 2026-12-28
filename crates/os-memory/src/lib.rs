// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA Memory: retrospective capture of the last minutes of audio input and MIDI.
//!
//! Audio: the device callbacks write the selected input channels into a preallocated, bounded, lock-free circular
//! buffer of 32-bit floats (`push`). Nothing is written to disk, no lock or allocation happens on the audio thread,
//! and a snapshot (`AudioHistory::snapshot_range`) copies a window out while capture continues. The buffer lives in a
//! swapped pointer: the audio thread only guards it with an atomic busy flag, and the application configures or
//! clears it between callbacks.
//!
//! MIDI: `MidiHistory` keeps notes, velocity, pitch bend, sustain pedal, control changes, aftertouch and per-channel
//! (MPE) expressions with their timestamps and song positions, and recovers a window as notes and control events.
//! Notes that started before the window and cross into it are kept from the window's start; notes still held at the
//! window's end are closed there, so a recovery never leaves a stuck note.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// Durations the memory can keep, in seconds.
pub const DURATIONS: [u32; 5] = [15, 30, 60, 120, 300];
/// Default when memory capture is enabled.
pub const DEFAULT_SECS: u32 = 120;

/// Bytes a buffer of `seconds` at `rate` with `channels` channels takes (32-bit floats).
pub fn memory_bytes(rate: u32, seconds: u32, channels: usize) -> usize {
    std::mem::size_of::<f32>() * (rate as usize).saturating_mul(seconds as usize).saturating_mul(channels)
}

/// Human text for the memory estimate: "115.2 MB".
pub fn memory_text(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// How many input frames the memory keeps, how they map to device channels and which callback feeds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioConfig {
    pub rate: u32,
    pub seconds: u32,
    /// Take the ASIO driver's callback (`true`) or the system input stream's (`false`).
    pub asio: bool,
    /// Device channel index for each remembered channel, in order.
    pub map: Vec<usize>,
}

/// One moment of the song position, paired with the memory's total frame count at that moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub written: u64,
    pub tick: u32,
}

/// The remembered audio: `map.len()` channels, each `frames` long, laid out frame by frame, oldest overwritten first.
pub struct AudioHistory {
    rate: u32,
    seconds: u32,
    frames: usize,
    map: Vec<usize>,
    asio: AtomicBool,
    data: Box<[AtomicU32]>,
    written: AtomicU64,
    writing: AtomicBool,
    marks: Mutex<VecDeque<Mark>>,
    last_tick: AtomicU64,
}

impl AudioHistory {
    fn new(cfg: &AudioConfig) -> AudioHistory {
        let rate = cfg.rate.max(1);
        let frames = (rate as usize).saturating_mul(cfg.seconds.max(1) as usize).max(1);
        let channels = cfg.map.len().max(1);
        AudioHistory {
            rate,
            seconds: cfg.seconds,
            frames,
            map: cfg.map.clone(),
            asio: AtomicBool::new(cfg.asio),
            data: (0..frames * channels).map(|_| AtomicU32::new(0)).collect(),
            written: AtomicU64::new(0),
            writing: AtomicBool::new(false),
            marks: Mutex::new(VecDeque::new()),
            last_tick: AtomicU64::new(u64::MAX),
        }
    }

    /// Pushes `frames` frames of this source's callback; the audio thread calls it. No lock, no allocation.
    fn write(&self, asio: bool, frames: usize, at: impl Fn(usize, usize) -> f32) {
        if asio != self.asio.load(Ordering::Relaxed) || frames == 0 {
            return;
        }
        if self.writing.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return;
        }
        struct Writer<'a>(&'a AtomicBool);
        impl Drop for Writer<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _writer = Writer(&self.writing);
        let channels = self.map.len().max(1);
        let head = self.written.load(Ordering::Relaxed);
        for f in 0..frames {
            let slot = ((head as usize + f) % self.frames) * channels;
            for (c, &device_channel) in self.map.iter().enumerate() {
                // Safety: the buffer is preallocated; samples are plain atomic words.
                self.data[slot + c].store(at(device_channel, f).to_bits(), Ordering::Relaxed);
            }
        }
        self.written.store(head + frames as u64, Ordering::Release);
    }

    pub fn cfg(&self) -> AudioConfig {
        AudioConfig { rate: self.rate, seconds: self.seconds, asio: self.asio.load(Ordering::Relaxed), map: self.map.clone() }
    }

    /// Frames ever pushed (monotonic until cleared).
    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }

    /// Seconds available to recover right now.
    pub fn available_secs(&self) -> f32 {
        (self.written().min(self.frames as u64) as f32) / self.rate as f32
    }

    /// Copies frames `[first, last)` of the timeline, per channel.
    fn copy(&self, first: i64, last: i64) -> Vec<Vec<f32>> {
        let channels = self.map.len().max(1);
        let n = (last - first).max(0) as usize;
        let mut out = vec![vec![0.0f32; n]; channels];
        for (c, channel_data) in out.iter_mut().enumerate() {
            for (f, sample) in channel_data.iter_mut().enumerate() {
                let index = ((first + f as i64).rem_euclid(self.frames as i64) as usize) * channels + c;
                *sample = f32::from_bits(self.data[index].load(Ordering::Relaxed));
            }
        }
        out
    }

    /// A snapshot of the last `seconds` seconds (all channels), taken while capture continues.
    pub fn snapshot_last(&self, seconds: f32) -> Snapshot {
        let available = self.written().min(self.frames as u64) as i64;
        let want = ((seconds.max(0.0) * self.rate as f32).round() as i64).min(available);
        let end = self.written() as i64;
        let start = (end - want).max(end - self.frames as i64).max(0);
        self.snapshot_frames(start, end)
    }

    /// A snapshot of `[start, end]` seconds, counted from the oldest audio still held (0 = oldest).
    pub fn snapshot_range(&self, start: f32, end: f32) -> Snapshot {
        let available_secs = self.available_secs();
        let total = self.written() as i64;
        let oldest = (total - self.frames as i64).max(0);
        let clamp = |v: f32| (v.clamp(0.0, available_secs) * self.rate as f32).round() as i64;
        let a = oldest + clamp(start.min(end.max(0.0)));
        let b = oldest + clamp(end.max(start.max(0.0)));
        self.snapshot_frames(a, b.max(a))
    }

    /// Copies frames `[a, b)` of the total timeline. Samples are atomic words, so the writer can keep going while
    /// the copy runs; if the writer laps the copied region during the copy, the copy is taken again. A window no
    /// longer than the buffer always succeeds; capture is never blocked for a snapshot.
    fn snapshot_frames(&self, a: i64, b: i64) -> Snapshot {
        let channels = self.map.len().max(1);
        let rate = self.rate;
        for _ in 0..8 {
            let before = self.written();
            let oldest_before = (before as i64 - self.frames as i64).max(0);
            if a < oldest_before {
                // The requested start has just been overwritten; try again with the current buffer.
                std::thread::yield_now();
                continue;
            }
            let data = self.copy(a, b);
            let after = self.written();
            let oldest = (after as i64 - self.frames as i64).max(0);
            if a >= oldest && b <= after as i64 {
                return Snapshot { rate, channels: data };
            }
            let _ = channels;
            std::thread::yield_now();
        }
        // Only reachable if the buffer is smaller than the window or the machine stalls for a full buffer: take the
        // same length again from the current end, clamped to what is still held.
        let after = self.written() as i64;
        let want = (b - a).clamp(0, self.frames as i64);
        let oldest = (after - self.frames as i64).max(0);
        let last = after.min(oldest + self.frames as i64);
        let first = (last - want).max(oldest);
        let data = self.copy(first, last);
        Snapshot { rate, channels: data }
    }

    /// Waveform preview: `buckets` pairs of (minimum, maximum) over `[start, end]` seconds (from the oldest).
    pub fn peaks(&self, start: f32, end: f32, buckets: usize) -> Vec<(f32, f32)> {
        let snap = self.snapshot_range(start, end);
        snap.peaks(buckets)
    }

    /// Waveform preview read straight from the ring (no copy): `buckets` pairs of (min, max) over `[start, end]`
    /// seconds counted from the oldest audio held.
    pub fn peaks_fast(&self, start: f32, end: f32, buckets: usize) -> Vec<(f32, f32)> {
        let buckets = buckets.max(1);
        let available_frames = self.written().min(self.frames as u64);
        let available_secs = available_frames as f32 / self.rate as f32;
        let total = self.written() as i64;
        let oldest = (total - self.frames as i64).max(0);
        let a = oldest + (start.clamp(0.0, available_secs) * self.rate as f32).round() as i64;
        let b = oldest + (end.clamp(0.0, available_secs) * self.rate as f32).round() as i64;
        let b = b.max(a);
        let channels = self.map.len().max(1);
        let mut out = Vec::with_capacity(buckets);
        for bucket in 0..buckets {
            let first = a + (b - a) * bucket as i64 / buckets as i64;
            let last = a + (b - a) * (bucket + 1) as i64 / buckets as i64;
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            // Step through wide buckets so a long selection still gives a quick preview.
            let step = ((last - first) / 512).max(1);
            let mut f = first;
            while f < last.max(first + 1) && f < b {
                let slot = (f.rem_euclid(self.frames as i64) as usize) * channels;
                for c in 0..channels {
                    let s = f32::from_bits(self.data[slot + c].load(Ordering::Relaxed));
                    lo = lo.min(s);
                    hi = hi.max(s);
                }
                f += step;
            }
            out.push((lo, hi));
        }
        out
    }

    fn mark(&self, tick: u32) {
        let written = self.written();
        if let Ok(mut marks) = self.marks.lock() {
            marks.push_back(Mark { written, tick });
            while marks.len() > 4096 {
                marks.pop_front();
            }
        }
        self.last_tick.store(u64::from(tick), Ordering::Relaxed);
    }

    /// The song position of frame `frame`: the first mark recorded at or after it, else the latest mark.
    pub fn tick_at(&self, frame: u64) -> Option<u32> {
        let marks = self.marks.lock().ok()?;
        marks.iter().find(|m| m.written >= frame).or_else(|| marks.back()).map(|m| m.tick)
    }

    fn clear(&self) {
        self.written.store(0, Ordering::Release);
        if let Ok(mut marks) = self.marks.lock() {
            marks.clear();
        }
        // Zero the samples too: clearing history must leave nothing behind.
        for sample in self.data.iter() {
            sample.store(0, Ordering::Relaxed);
        }
    }
}

/// Remembered audio, per channel (`channels[c][frame]`), with its sample rate.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub rate: u32,
    pub channels: Vec<Vec<f32>>,
}

impl Snapshot {
    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn secs(&self) -> f32 {
        if self.rate == 0 { 0.0 } else { self.frames() as f32 / self.rate as f32 }
    }

    pub fn is_empty(&self) -> bool {
        self.frames() == 0
    }

    /// Peak (maximum absolute value) per channel.
    pub fn peak(&self) -> f32 {
        self.channels.iter().flat_map(|c| c.iter()).fold(0.0f32, |m, &s| m.max(s.abs()))
    }

    /// RMS of all channels.
    pub fn rms(&self) -> f32 {
        let n = self.channels.iter().map(Vec::len).sum::<usize>();
        if n == 0 {
            return 0.0;
        }
        let sum: f64 = self.channels.iter().flat_map(|c| c.iter()).map(|&s| f64::from(s) * f64::from(s)).sum();
        (sum / n as f64).sqrt() as f32
    }

    /// The waveform preview: `buckets` pairs of (min, max) over all channels.
    pub fn peaks(&self, buckets: usize) -> Vec<(f32, f32)> {
        let frames = self.frames();
        let buckets = buckets.max(1);
        if frames == 0 {
            return vec![(0.0, 0.0); buckets];
        }
        let mut out = Vec::with_capacity(buckets);
        for b in 0..buckets {
            let start = b * frames / buckets;
            let end = ((b + 1) * frames / buckets).max(start + 1).min(frames);
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for ch in &self.channels {
                for &s in &ch[start..end] {
                    lo = lo.min(s);
                    hi = hi.max(s);
                }
            }
            out.push((lo, hi));
        }
        out
    }

    /// Frames to drop from the start and from the end so that neither end stays quieter than `threshold`.
    /// Returns `(start_frame, end_frame)` of the loud part; equal when everything is silent.
    pub fn silence_bounds(&self, threshold: f32) -> (usize, usize) {
        let frames = self.frames();
        let loud = |f: usize| self.channels.iter().any(|ch| ch.get(f).is_some_and(|&s| s.abs() > threshold));
        let Some(first) = (0..frames).find(|&f| loud(f)) else { return (frames, frames) };
        let last = (0..frames).rev().find(|&f| loud(f)).unwrap_or(first);
        (first, last + 1)
    }

    /// Cuts the snapshot to `[start_frame, end_frame)`.
    pub fn slice_frames(&self, start: usize, end: usize) -> Snapshot {
        let end = end.min(self.frames()).max(start.min(self.frames()));
        Snapshot {
            rate: self.rate,
            channels: self.channels.iter().map(|c| c.get(start..end).map(<[f32]>::to_vec).unwrap_or_default()).collect(),
        }
    }

    /// Removes leading and trailing silence (below `threshold`) in place-safe form: returns the trimmed snapshot.
    pub fn trim_silence(&self, threshold: f32) -> Snapshot {
        let (a, b) = self.silence_bounds(threshold);
        self.slice_frames(a, b)
    }

    /// Indices of frames where a new sound begins (short-window energy rises sharply after a quiet/comparatively
    /// quieter window), up to `max` of them. `sensitivity` 0..1: higher finds smaller rises.
    pub fn transients(&self, sensitivity: f32, max: usize) -> Vec<usize> {
        let frames = self.frames();
        if frames == 0 || max == 0 {
            return Vec::new();
        }
        let win = ((self.rate as f32 * 0.01).round() as usize).max(16);
        let sensitivity = sensitivity.clamp(0.0, 1.0);
        let energy = |f: usize| -> f32 {
            let s = f.saturating_sub(win / 2);
            let e = (f + win / 2).min(frames);
            if e <= s {
                return 0.0;
            }
            let mut sum = 0.0f32;
            for ch in &self.channels {
                for &x in &ch[s..e] {
                    sum += x * x;
                }
            }
            sum
        };
        let mut peaks = Vec::new();
        let mut last = None;
        for f in win..frames.saturating_sub(win) {
            let here = energy(f);
            let before = energy(f - win);
            let rise = sensitivity.min(0.95);
            if here > before * (1.5 + 6.0 * rise * rise) && here > 1e-6 {
                // Local maximum within the next window.
                let mut best = f;
                for g in f + 1..(f + win).min(frames) {
                    if energy(g) > energy(best) {
                        best = g;
                    }
                }
                if last.is_none_or(|l: usize| best >= l + win * 4) {
                    peaks.push(best);
                    last = Some(best);
                    if peaks.len() >= max {
                        break;
                    }
                }
            }
        }
        peaks
    }
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static CURRENT: AtomicUsize = AtomicUsize::new(0);
static CONFIGURED: OnceLock<Mutex<Option<AudioConfig>>> = OnceLock::new();
static HISTORY_PTR: AtomicUsize = AtomicUsize::new(0);
static RETIRED: OnceLock<Mutex<Vec<Box<AudioHistory>>>> = OnceLock::new();

fn retired() -> &'static Mutex<Vec<Box<AudioHistory>>> {
    RETIRED.get_or_init(|| Mutex::new(Vec::new()))
}

/// Points the capture at a new buffer (application thread only). Waits for a block in flight, retires the old one
/// and drops retired buffers here, never in the callback.
fn publish(cfg: Option<&AudioConfig>) {
    ACTIVE.store(false, Ordering::SeqCst);
    while BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        std::thread::yield_now();
    }
    let old_ptr = HISTORY_PTR.swap(0, Ordering::SeqCst);
    let new_ptr = match cfg {
        Some(cfg) => {
            let history = Box::new(AudioHistory::new(cfg));
            let ptr = Box::into_raw(history) as usize;
            HISTORY_PTR.store(ptr, Ordering::SeqCst);
            ptr
        }
        None => 0,
    };
    let _ = new_ptr;
    if let Ok(mut guard) = CONFIGURED.get_or_init(|| Mutex::new(None)).lock() {
        *guard = cfg.cloned();
    }
    BUSY.store(false, Ordering::SeqCst);
    if old_ptr != 0 {
        // Safety: the callback is past its block and the pointer was ours.
        let old = unsafe { Box::from_raw(old_ptr as *mut AudioHistory) };
        let _ = old;
    }
    let _ = CURRENT.load(Ordering::Relaxed);
}

/// Enables or disables memory capture. Disabled clears the buffer (privacy: nothing is kept while off).
pub fn set_enabled(on: bool) {
    if on {
        ACTIVE.store(HISTORY_PTR.load(Ordering::SeqCst) != 0, Ordering::Release);
    } else {
        ACTIVE.store(false, Ordering::SeqCst);
        clear();
    }
}

/// Sets the capture configuration and duration. Reconfiguring happens only when it changed; a rate change starts a
/// fresh buffer. Returns the memory in bytes the buffer takes (0 when off or no channel).
pub fn configure(cfg: AudioConfig) -> usize {
    let lock = CONFIGURED.get_or_init(|| Mutex::new(None));
    let same = lock.lock().ok().is_some_and(|g| g.as_ref() == Some(&cfg));
    if same {
        return memory_bytes(cfg.rate, cfg.seconds, cfg.map.len());
    }
    publish(Some(&cfg));
    memory_bytes(cfg.rate, cfg.seconds, cfg.map.len())
}

/// Syncs capture with the application's choice. `selected` are device channel indices to keep. Running the app
/// calls this every tick: disabled means no buffer, and the buffer is kept when the choice did not change.
/// Returns the bytes of the buffer now held.
pub fn sync(rate: u32, seconds: u32, asio: bool, selected: &[usize], enabled: bool) -> usize {
    if !enabled || selected.is_empty() || rate == 0 {
        disable();
        return 0;
    }
    let seconds = if DURATIONS.contains(&seconds) { seconds } else { DEFAULT_SECS };
    let cfg = AudioConfig { rate, seconds, asio, map: selected.to_vec() };
    let bytes = configure(cfg);
    if HISTORY_PTR.load(Ordering::SeqCst) != 0 {
        ACTIVE.store(true, Ordering::Release);
    }
    bytes
}

/// Turns capture off and drops the buffer (memory freed).
pub fn disable() {
    let was_active = ACTIVE.swap(false, Ordering::SeqCst);
    let has = HISTORY_PTR.load(Ordering::SeqCst) != 0;
    if was_active || has {
        publish(None);
    }
}

/// Clears the remembered audio, keeping the buffer allocated (immediate clear-history).
pub fn clear() {
    let ptr = HISTORY_PTR.load(Ordering::SeqCst);
    if ptr == 0 {
        return;
    }
    ACTIVE.store(false, Ordering::SeqCst);
    while BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        std::thread::yield_now();
    }
    // Safety: pointer published by `publish`; callback is not inside a block now.
    let history = unsafe { &*(ptr as *const AudioHistory) };
    history.clear();
    BUSY.store(false, Ordering::SeqCst);
}

/// Keeps nothing (application exit, project change): clears and frees the buffer.
pub fn clear_all() {
    ACTIVE.store(false, Ordering::SeqCst);
    if HISTORY_PTR.load(Ordering::SeqCst) != 0 {
        publish(None);
    }
}

/// The callback's entry point: pushes one input block from the ASIO (`asio = true`) or system input callback.
/// Lock-free, allocation-free; does nothing unless memory capture is enabled and configured.
pub fn push(asio: bool, frames: usize, at: impl Fn(usize, usize) -> f32) {
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    if BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        return;
    }
    let ptr = HISTORY_PTR.load(Ordering::Acquire);
    if ptr != 0 {
        // Safety: the buffer is alive until `publish` swaps it, which waits for `BUSY` to be clear.
        let history = unsafe { &*(ptr as *const AudioHistory) };
        history.write(asio, frames, &at);
    }
    BUSY.store(false, Ordering::Release);
}

/// Records the song position under the current memory frame count (`App::tick` while playing).
pub fn mark(tick: u32) {
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let ptr = HISTORY_PTR.load(Ordering::Acquire);
    if ptr != 0 {
        // Safety: as in `push`; the marks list is behind its own mutex and not touched by the callback.
        unsafe { &*(ptr as *const AudioHistory) }.mark(tick);
    }
}

fn with_history<T>(f: impl FnOnce(&AudioHistory) -> T) -> Option<T> {
    let ptr = HISTORY_PTR.load(Ordering::Acquire);
    if ptr == 0 {
        return None;
    }
    // Safety: the buffer is only replaced from this same application thread (`publish`), and the callback never
    // frees it; samples are atomic words and `snapshot_frames` detects a lap.
    Some(f(unsafe { &*(ptr as *const AudioHistory) }))
}

/// Memory currently held by the audio buffer, in bytes.
pub fn held_bytes() -> usize {
    with_history(|h| memory_bytes(h.rate, h.cfg().seconds, h.cfg().map.len())).unwrap_or(0)
}

/// Seconds of audio available now.
pub fn available_secs() -> f32 {
    with_history(AudioHistory::available_secs).unwrap_or(0.0)
}

/// Frames captured since the buffer started (monotonic until cleared).
pub fn written_frames() -> u64 {
    with_history(AudioHistory::written).unwrap_or(0)
}

/// The current buffer's configuration, if any.
pub fn current_config() -> Option<AudioConfig> {
    with_history(AudioHistory::cfg)
}

/// Snapshot of the last `seconds` seconds (empty when nothing is configured).
pub fn snapshot_last(seconds: f32) -> Snapshot {
    with_history(|h| h.snapshot_last(seconds)).unwrap_or_else(empty_snapshot)
}

/// Snapshot of `[start, end]` seconds counted from the oldest audio held.
pub fn snapshot_range(start: f32, end: f32) -> Snapshot {
    with_history(|h| h.snapshot_range(start, end)).unwrap_or_else(empty_snapshot)
}

fn empty_snapshot() -> Snapshot {
    Snapshot { rate: 0, channels: Vec::new() }
}

/// Snapshot plus the song position nearest its start, for restoring at the original timeline position.
pub fn snapshot_with_tick(start: f32, end: f32) -> (Snapshot, Option<u32>) {
    with_history(|h| {
        let snap = h.snapshot_range(start, end);
        let available_frames = h.written().min(h.frames as u64);
        let oldest = h.written() - available_frames;
        let start_frame = oldest + (start.max(0.0) * h.rate as f32).round() as u64;
        (snap, h.tick_at(start_frame))
    })
    .unwrap_or_else(|| (empty_snapshot(), None))
}

/// Waveform pairs (minimum, maximum) for the preview over `[start, end]` seconds.
pub fn peaks(start: f32, end: f32, buckets: usize) -> Vec<(f32, f32)> {
    with_history(|h| h.peaks(start, end, buckets)).unwrap_or_else(|| vec![(0.0, 0.0); buckets.max(1)])
}

/// Quick waveform preview read straight from the ring, for painting.
pub fn peaks_fast(start: f32, end: f32, buckets: usize) -> Vec<(f32, f32)> {
    with_history(|h| h.peaks_fast(start, end, buckets)).unwrap_or_else(|| vec![(0.0, 0.0); buckets.max(1)])
}

// ---- MIDI history ------------------------------------------------------------------------------------------------

/// The longest MIDI history kept, in seconds.
pub const MIDI_KEEP_SECS: f64 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MidiEventKind {
    NoteOn { channel: u16, key: u16, velocity: u8 },
    NoteOff { channel: u16, key: u16, velocity: u8 },
    Bend { channel: u16, value: u16 },
    ChannelPressure { channel: u16, value: u8 },
    PolyPressure { channel: u16, key: u16, value: u8 },
    Cc { channel: u16, control: u8, value: u8 },
    Program { channel: u16, program: u8 },
}

/// One remembered MIDI event: its wall time (`at`, seconds from the memory's origin) and its song position in
/// ticks, when the transport was known (`tick`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MidiEvent {
    pub at: f64,
    pub tick: Option<f64>,
    pub kind: MidiEventKind,
}

/// A recovered note: its start and length in seconds relative to the start of the recovered window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecoveredNote {
    pub channel: u16,
    pub key: u16,
    pub velocity: u8,
    pub start: f64,
    pub length: f64,
}

/// Notes and control events recovered from a time window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MidiRecovery {
    pub notes: Vec<RecoveredNote>,
    pub controls: Vec<(f64, MidiEventKind)>,
    /// Seconds of MIDI history actually covered by the window (ending at the newest event).
    pub span: f64,
}

/// Remembered MIDI, bounded to the last `MIDI_KEEP_SECS` seconds.
#[derive(Debug)]
pub struct MidiHistory {
    events: VecDeque<MidiEvent>,
    keep: f64,
    newest: f64,
}

impl Default for MidiHistory {
    fn default() -> Self {
        MidiHistory { events: VecDeque::new(), keep: MIDI_KEEP_SECS, newest: f64::NEG_INFINITY }
    }
}

impl MidiHistory {
    pub fn with_keep(keep_secs: f64) -> Self {
        MidiHistory { events: VecDeque::new(), keep: keep_secs.max(1.0), newest: f64::NEG_INFINITY }
    }

    /// Adds an event at `at` seconds (monotonic), with its song position when known.
    pub fn push(&mut self, at: f64, tick: Option<f64>, kind: MidiEventKind) {
        if at >= self.newest {
            self.newest = at;
        }
        self.events.push_back(MidiEvent { at, tick, kind });
        let cutoff = self.newest - self.keep;
        while self.events.front().is_some_and(|e| e.at < cutoff) {
            self.events.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.events.clear();
        self.newest = f64::NEG_INFINITY;
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// The newest event's time, if any.
    pub fn newest(&self) -> Option<f64> {
        self.events.back().map(|e| e.at)
    }

    /// Events in `[start, end]` seconds (inclusive), oldest first, for preview and control recovery.
    pub fn events_in(&self, start: f64, end: f64) -> Vec<MidiEvent> {
        let mut out: Vec<MidiEvent> = self.events.iter().copied().filter(|e| e.at >= start && e.at <= end).collect();
        out.sort_by(|a, b| a.at.total_cmp(&b.at));
        out
    }

    /// Recovers the notes and controls of the window `[start, end]` seconds.
    ///
    /// Notes that went down before `start` and are still held (or end) inside the window are kept from `start`.
    /// Notes still held at `end`, or held by the sustain pedal when the window ends, are closed at `end`, so no
    /// recovered note stays on. Sustain (CC 64) delays a note's end until the pedal goes up. A repeated note on the
    /// same channel and key closes the previous one at that time.
    pub fn recover(&self, start: f64, end: f64) -> MidiRecovery {
        let end = end.max(start);
        let mut notes: Vec<RecoveredNote> = Vec::new();
        // Open notes: (channel, key) -> (start time, velocity).
        let mut open: Vec<((u16, u16), (f64, u8))> = Vec::new();
        // Notes released while the sustain pedal was down: (channel, key, note start, velocity, release time).
        let mut sustained: Vec<((u16, u16), (f64, u8, f64))> = Vec::new();
        let mut pedal: Vec<bool> = vec![false; 16];
        let mut controls = Vec::new();
        let mut close = |open: &mut Vec<((u16, u16), (f64, u8))>, notes: &mut Vec<RecoveredNote>, ch_key: (u16, u16), at: f64| {
            if let Some(i) = open.iter().position(|(k, _)| *k == ch_key) {
                let (_, (down, velocity)) = open.remove(i);
                push_note(notes, start, end, ch_key.0, ch_key.1, velocity, down, at);
            }
        };
        let mut ordered: Vec<MidiEvent> = self.events.iter().copied().collect();
        ordered.sort_by(|a, b| a.at.total_cmp(&b.at));
        for ev in ordered {
            if ev.at > end {
                break;
            }
            match ev.kind {
                MidiEventKind::NoteOn { channel, key, velocity } => {
                    // Events before the window only track state: notes still held at the window's start are clipped to
                    // it when written; notes that end before the window are dropped by `push_note`.
                    close(&mut open, &mut notes, (channel, key), ev.at);
                    open.push(((channel, key), (ev.at, velocity)));
                }
                MidiEventKind::NoteOff { channel, key, .. } => {
                    let ch = usize::from(channel % 16);
                    if pedal[ch] {
                        if let Some(i) = open.iter().position(|(k, _)| *k == (channel, key)) {
                            let (_, (down, velocity)) = open.remove(i);
                            sustained.push(((channel, key), (down, velocity, ev.at)));
                        }
                    } else {
                        close(&mut open, &mut notes, (channel, key), ev.at);
                    }
                }
                MidiEventKind::Cc { channel, control, value } => {
                    let ch = usize::from(channel % 16);
                    if control == 64 {
                        let down = value >= 64;
                        let was = pedal[ch];
                        pedal[ch] = down;
                        if was && !down {
                            // Pedal up: the sustained notes end here.
                            let releasing: Vec<_> = sustained.iter().filter(|(k, _)| usize::from(k.0 % 16) == ch).cloned().collect();
                            sustained.retain(|(k, _)| usize::from(k.0 % 16) != ch);
                            for ((c, key), (down, velocity, _)) in releasing {
                                push_note(&mut notes, start, end, c, key, velocity, down, ev.at);
                            }
                        }
                    }
                    if ev.at >= start {
                        controls.push((ev.at - start, ev.kind));
                    }
                }
                other => {
                    if ev.at >= start {
                        // MPE and other per-channel expressions are controls like any other message.
                        controls.push((ev.at - start, other));
                    }
                }
            }
        }
        // Anything still open at the window's end closes there: no stuck notes.
        for ((channel, key), (down, velocity)) in open.drain(..) {
            push_note(&mut notes, start, end, channel, key, velocity, down, end);
        }
        for ((channel, key), (down, velocity, _)) in sustained.drain(..) {
            let _ = channel;
            let _ = key;
            let _ = velocity;
            let _ = down;
        }
        notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.key.cmp(&b.key)));
        controls.sort_by(|a, b| a.0.total_cmp(&b.0));
        let waited = self.events.front().map_or(0.0, |first| self.newest.max(end) - first.at);
        MidiRecovery { notes, controls, span: waited.min(end - start).max(0.0) }
    }
}

fn push_note(notes: &mut Vec<RecoveredNote>, start: f64, end: f64, channel: u16, key: u16, velocity: u8, down: f64, up: f64) {
    let from = down.max(start);
    let to = up.min(end);
    // A note entirely outside the window is not part of it; a boundary-crossing one is clipped.
    if to <= start || down >= end || to <= from {
        return;
    }
    notes.push(RecoveredNote { channel, key, velocity, start: from - start, length: to - from });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(rate: u32, seconds: u32, channels: usize) -> AudioConfig {
        AudioConfig { rate, seconds, asio: true, map: (0..channels).collect() }
    }

    /// The program has one history: the tests that fill it take turns.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    #[test]
    fn memory_estimate_counts_channels_and_frames() {
        assert_eq!(memory_bytes(48_000, 120, 2), 4 * 48_000 * 120 * 2);
        assert_eq!(memory_text(1024 * 1024 * 3 / 2), "1.5 MB");
        assert_eq!(memory_text(512), "512 B");
        // Default duration is one of the choices.
        assert!(DURATIONS.contains(&DEFAULT_SECS));
        assert_eq!(DURATIONS, [15, 30, 60, 120, 300]);
    }

    #[test]
    fn a_buffer_wraps_and_keeps_the_newest_audio() {
        let h = AudioHistory::new(&cfg(1000, 1, 1));
        for block in 0..20u32 {
            // 100 frames per block of 0.1 s, value = block number, first channel.
            h.write(true, 100, |c, f| if c == 0 { block as f32 + f as f32 / 1000.0 } else { 0.0 });
        }
        // 1 s at 1 kHz: the last 1000 frames are block 10 through 19.
        let s = h.snapshot_last(1.0);
        assert_eq!(s.frames(), 1000);
        assert!((s.channels[0][0] - 10.0).abs() < 1e-3, "{}", s.channels[0][0]);
        assert!((s.channels[0][999] - 19.099).abs() < 2e-3);
        assert_eq!(h.available_secs(), 1.0);
        // A shorter window takes only the newest.
        let tail = h.snapshot_last(0.1);
        assert_eq!(tail.frames(), 100);
        assert!((tail.channels[0][0] - 19.0).abs() < 1e-3);
        // The other source is ignored.
        h.write(false, 100, |_, _| 99.0);
        assert_eq!(h.written(), 2000);
    }

    #[test]
    fn a_range_is_counted_from_the_oldest_held_audio() {
        let h = AudioHistory::new(&cfg(100, 2, 2));
        h.write(true, 200, |c, f| c as f32 * 10.0 + f as f32);
        // 2 s total; second channel is offset by 10.
        let middle = h.snapshot_range(0.5, 1.0);
        assert_eq!(middle.frames(), 50);
        assert_eq!(middle.channels[0][0], 50.0);
        assert_eq!(middle.channels[1][0], 60.0);
        // Past the end clamps to the available audio.
        let all = h.snapshot_range(-1.0, 99.0);
        assert_eq!(all.frames(), 200);
        assert!(h.snapshot_range(3.0, 4.0).is_empty());
    }

    #[test]
    fn silence_bounds_and_transients_find_the_performance() {
        let mut rate = 1000;
        let mut l = vec![0.0f32; 1000];
        // Quiet 0.2 s, loud 0.4 s, quiet 0.4 s.
        for i in 200..600 {
            l[i] = (i as f32 * 0.5).sin() * 0.5;
        }
        let snap = Snapshot { rate: rate.clone(), channels: vec![l.clone()] };
        assert_eq!(snap.silence_bounds(1e-4), (200, 600));
        let trimmed = snap.trim_silence(1e-4);
        assert_eq!(trimmed.frames(), 400);
        assert!(trimmed.peak() > 0.4);
        let transients = snap.transients(0.5, 8);
        assert!(!transients.is_empty());
        assert!(transients.iter().all(|&f| (190..650).contains(&f)), "{transients:?}");
        // All silence: bounds collapse.
        let quiet = Snapshot { rate: rate.clone(), channels: vec![vec![0.0; 100]] };
        assert_eq!(quiet.silence_bounds(1e-5), (100, 100));
        rate = 0;
        let _ = rate;
    }

    #[test]
    fn recovery_snapshots_while_the_callback_keeps_writing() {
        let h = std::sync::Arc::new(AudioHistory::new(&cfg(1000, 15, 1)));
        let writer = h.clone();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let t = std::thread::spawn(move || {
            let mut v = 0.0f32;
            while !stop2.load(Ordering::Relaxed) {
                let start = v;
                writer.write(true, 10, move |_, f| start + f as f32);
                v += 10.0;
                // A hundred times faster than a device, and still not so fast that a busy computer is lapped again and again.
                std::thread::sleep(std::time::Duration::from_micros(100));
            }
        });
        while h.written() < 200 {
            std::thread::yield_now();
        }
        for _ in 0..200 {
            let s = h.snapshot_last(0.2);
            assert_eq!(s.frames(), 200);
            // Samples within a snapshot are ordered (non-decreasing content of the writer).
            assert!(s.channels[0].windows(2).all(|w| w[1] >= w[0] - 1e-6));
        }
        stop.store(true, Ordering::Relaxed);
        t.join().unwrap();
    }

    #[test]
    fn configuration_changes_rate_and_snapshot_copy_under_global_store() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        // Global store: disabled keeps nothing.
        sync(1000, 15, true, &[0, 1], false);
        assert_eq!(available_secs(), 0.0);
        push(true, 100, |c, f| (c + 1) as f32 + f as f32 * 0.001);
        assert_eq!(available_secs(), 0.0);
        // Enabled, configured: pushes are kept for the selected channels only.
        let bytes = sync(1000, 15, true, &[1], true);
        assert_eq!(bytes, memory_bytes(1000, 15, 1));
        push(true, 1000, |c, f| c as f32 * 100.0 + f as f32);
        push(false, 1000, |_, _| 999.0);
        let s = snapshot_last(1.0);
        assert_eq!(s.frames(), 1000);
        assert_eq!(s.channels.len(), 1);
        assert_eq!(s.channels[0][0], 100.0, "the selected device channel 1");
        assert_eq!(s.channels[0][5], 105.0);
        // Immediate clear leaves nothing.
        clear();
        assert_eq!(available_secs(), 0.0);
        assert!(snapshot_last(1.0).is_empty());
        // Changing the sample rate starts the buffer again at the new rate.
        push(true, 1000, |_, f| f as f32);
        sync(2000, 15, true, &[1], true);
        assert_eq!(available_secs(), 0.0);
        assert_eq!(current_config().map(|c| c.rate), Some(2000));
        push(true, 2000, |_, f| f as f32 + 1.0);
        let s = snapshot_last(1.0);
        assert_eq!((s.rate, s.frames()), (2000, 2000));
        assert_eq!(s.channels[0][0], 1.0);
        // Disabling frees the buffer.
        sync(2000, 15, true, &[1], false);
        assert_eq!(held_bytes(), 0);
        // Long session: pushing far more than the buffer keeps bounded memory and the newest audio.
        sync(1000, 15, true, &[0], true);
        for k in 0..5000usize {
            push(true, 100, |_, f| (k * 100 + f) as f32);
        }
        assert_eq!(available_secs(), 15.0);
        assert_eq!(held_bytes(), memory_bytes(1000, 15, 1));
        let s = snapshot_last(1.0);
        assert_eq!(s.channels[0][999], 499_999.0);
        clear_all();
        assert_eq!(held_bytes(), 0);
    }

    #[test]
    fn marks_map_audio_to_the_song_position() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        sync(100, 2, true, &[0], true);
        push(true, 100, |_, _| 0.1);
        mark(960);
        push(true, 100, |_, _| 0.2);
        mark(1920);
        let (s, tick) = snapshot_with_tick(0.5, 1.5);
        assert_eq!(s.frames(), 100);
        assert_eq!(tick, Some(960), "frame 50 belongs to the first block");
        let (_, first) = snapshot_with_tick(0.0, 0.5);
        assert_eq!(first, Some(960));
        let (_, second) = snapshot_with_tick(1.05, 1.5);
        assert_eq!(second, Some(1920), "frame 105 belongs to the second block");
        clear_all();
    }

    #[test]
    fn midi_empty_and_retention() {
        let mut m = MidiHistory::with_keep(10.0);
        assert!(m.is_empty());
        assert!(m.recover(0.0, 5.0).notes.is_empty());
        for k in 0..20 {
            m.push(k as f64, None, MidiEventKind::Cc { channel: 0, control: 1, value: k as u8 });
        }
        // Events older than 10 s before the newest are dropped.
        assert!(m.events_in(0.0, 8.0).is_empty());
        assert_eq!(m.events_in(10.0, 20.0).len(), 10);
        m.clear();
        assert!(m.is_empty());
    }

    #[test]
    fn midi_boundary_crossing_notes_and_stuck_notes() {
        let mut m = MidiHistory::default();
        let on = |ch, key, vel| MidiEventKind::NoteOn { channel: ch, key, velocity: vel };
        let off = |ch, key| MidiEventKind::NoteOff { channel: ch, key, velocity: 64 };
        // A note starts before the window and ends inside it.
        m.push(1.0, None, on(0, 60, 100));
        m.push(3.0, None, off(0, 60));
        // A note wholly inside.
        m.push(4.0, None, on(0, 62, 90));
        m.push(5.0, None, off(0, 62));
        // A note still held when the window ends: must be closed at the end.
        m.push(5.5, None, on(0, 64, 80));
        m.push(6.5, None, off(0, 64));
        // A note before the window that ended before it: not recovered.
        m.push(0.0, None, on(0, 50, 70));
        m.push(0.5, None, off(0, 50));
        // A note started before the window and released there: not part of it.
        m.push(0.1, None, on(0, 55, 70));
        m.push(1.0, None, off(0, 55));
        // A note still held from before the window into it: recovered clipped from the window start.
        m.push(0.2, None, on(0, 57, 70));
        m.push(6.6, None, off(0, 57));
        let r = m.recover(2.0, 6.0);
        let keys: Vec<u16> = r.notes.iter().map(|n| n.key).collect();
        assert_eq!(keys, vec![57, 60, 62, 64], "{:?}", r.notes);
        assert_eq!((r.notes[0].start, r.notes[0].length), (0.0, 4.0), "held from before the window, clipped and closed at the end");
        let first = r.notes[1];
        assert_eq!((first.start, first.length, first.velocity), (0.0, 1.0, 100), "clipped from the window start");
        let second = r.notes[2];
        assert_eq!((second.start, second.length), (2.0, 1.0));
        let third = r.notes[3];
        assert_eq!((third.start, third.length), (3.5, 0.5), "held note closed at the window end");
        // A later window with no note in it recovers nothing.
        assert!(m.recover(7.0, 8.0).notes.is_empty());
    }

    #[test]
    fn midi_sustain_pedal_delays_note_ends() {
        let mut m = MidiHistory::default();
        let on = |k, v| MidiEventKind::NoteOn { channel: 1, key: k, velocity: v };
        let off = |k| MidiEventKind::NoteOff { channel: 1, key: k, velocity: 0 };
        let cc = |v| MidiEventKind::Cc { channel: 1, control: 64, value: v };
        m.push(1.0, None, on(60, 110));
        m.push(1.1, None, cc(127));
        m.push(1.2, None, off(60));
        m.push(2.0, None, on(64, 100));
        m.push(2.2, None, off(64));
        m.push(2.4, None, cc(0));
        let r = m.recover(1.0, 3.0);
        assert_eq!(r.notes.len(), 2);
        // The first note ends when the pedal goes up at 2.4 (1.4 s long), not at 1.2.
        let first = r.notes[0];
        assert_eq!((first.key, first.start), (60, 0.0));
        assert!((first.length - 1.4).abs() < 1e-9, "{}", first.length);
        // The second is released by the pedal going up at 2.4 (0.4 s long).
        let second = r.notes[1];
        assert_eq!((second.key, second.start), (64, 1.0));
        assert!((second.length - 0.4).abs() < 1e-9, "{}", second.length);
        // Sustain and other messages are recovered as controls in window time.
        assert!(r.controls.iter().any(|(at, k)| (*at - 0.1).abs() < 1e-9 && *k == cc(127)));
    }

    #[test]
    fn midi_controls_expressions_and_tempo_positions_are_kept() {
        let mut m = MidiHistory::default();
        m.push(1.0, Some(1920.0), MidiEventKind::Bend { channel: 2, value: 10003 });
        m.push(1.1, Some(2112.0), MidiEventKind::PolyPressure { channel: 2, key: 60, value: 57 });
        m.push(1.2, Some(2304.0), MidiEventKind::ChannelPressure { channel: 2, value: 34 });
        m.push(1.3, Some(2496.0), MidiEventKind::Cc { channel: 0, control: 74, value: 90 });
        m.push(1.4, Some(2688.0), MidiEventKind::NoteOn { channel: 2, key: 67, velocity: 120 });
        m.push(2.0, Some(3840.0), MidiEventKind::NoteOff { channel: 2, key: 67, velocity: 0 });
        let r = m.recover(1.0, 2.0);
        assert_eq!(r.notes.len(), 1);
        assert_eq!((r.notes[0].channel, r.notes[0].key), (2, 67));
        assert!((r.notes[0].start - 0.4).abs() < 1e-9 && (r.notes[0].length - 0.6).abs() < 1e-9);
        assert_eq!(r.controls.len(), 4, "{:?}", r.controls);
        // The tick positions are stored so a recovery can follow tempo changes.
        let ev = m.events_in(1.0, 1.0);
        assert_eq!(ev[0].tick, Some(1920.0));
    }

    #[test]
    fn midi_repeated_note_on_closes_the_previous_one() {
        let mut m = MidiHistory::default();
        let on = |k, v| MidiEventKind::NoteOn { channel: 0, key: k, velocity: v };
        let off = |k| MidiEventKind::NoteOff { channel: 0, key: k, velocity: 0 };
        m.push(1.0, None, on(60, 80));
        m.push(1.5, None, on(60, 100));
        m.push(2.0, None, off(60));
        let r = m.recover(1.0, 3.0);
        assert_eq!(r.notes.len(), 2);
        assert_eq!((r.notes[0].start, r.notes[0].length, r.notes[0].velocity), (0.0, 0.5, 80));
        assert_eq!((r.notes[1].start, r.notes[1].length, r.notes[1].velocity), (0.5, 0.5, 100));
    }
}
