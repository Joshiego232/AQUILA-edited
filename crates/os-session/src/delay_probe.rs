// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Measures the true round-trip delay of a live audio path (interface, buffers, loudspeaker and room) using a quiet
//! 50 ms logarithmic sweep repeated three times. Pure DSP with no window code, so Live can use it too.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::{Acquire, Relaxed, Release}};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use realfft::{RealFftPlanner, num_complex::Complex};

/// Length of each test sweep, in milliseconds.
pub const SWEEP_MS: u32 = 50;
/// How long to listen after the sweep starts, in milliseconds (fits > 200 ms round-trip plus room tail).
pub const LISTEN_MS: u32 = 260;
/// Quiet wait between sweeps so room echo decays, in milliseconds.
pub const GAP_MS: u32 = 60;
/// Ambient noise check window before emitting anything, in milliseconds.
pub const AMBIENT_MS: u32 = 150;
/// Sweep peak levels in dBFS: starts quiet and never exceeds -12 dBFS.
pub const LEVELS_DB: [f32; 4] = [-30.0, -24.0, -18.0, -12.0];
/// Maximum ambient RMS (-30 dBFS) allowed before refusing to emit the sweep.
pub const MAX_AMBIENT_RMS: f32 = 0.031_623;
/// Number of matching sweeps required for a valid measurement.
pub const REQUIRED_READINGS: usize = 3;
/// Maximum allowed spread across the three readings, in milliseconds.
pub const MAX_SPREAD_MS: f64 = 1.0;
/// Maximum plausible round-trip delay we accept from a correlation peak, in milliseconds.
pub const MAX_DELAY_MS: f64 = 250.0;

/// Converts dBFS to linear peak amplitude.
pub fn db_to_amp(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Generates a 50 ms logarithmic sine sweep (350 Hz -> 6 kHz) with a 3 ms cosine taper at both ends.
pub fn sweep(rate: u32, amp: f32) -> Vec<f32> {
    let rate = rate.max(8_000);
    let len = ((u64::from(rate) * u64::from(SWEEP_MS)) / 1000).max(64) as usize;
    let fade = ((u64::from(rate) * 3) / 1000).clamp(1, (len / 4) as u64) as usize;
    let dur = len as f64 / f64::from(rate);
    let (f0, f1) = (350.0f64, (6_000.0f64).min(f64::from(rate) * 0.42));
    let k = (f1 / f0).ln() / dur;
    let tau = std::f64::consts::TAU;
    (0..len).map(|i| {
        let t = i as f64 / f64::from(rate);
        let env = if i < fade {
            0.5 - 0.5 * (std::f64::consts::PI * i as f64 / fade as f64).cos()
        } else if i + fade >= len {
            let tail = len - 1 - i;
            0.5 - 0.5 * (std::f64::consts::PI * tail as f64 / fade as f64).cos()
        } else {
            1.0
        };
        let phase = tau * f0 * ((k * t).exp() - 1.0) / k;
        (phase.sin() * env * f64::from(amp)) as f32
    }).collect()
}

/// Root-mean-square amplitude of `samples`.
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() { return 0.0; }
    (samples.iter().map(|&x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Finds the arrival lag of `reference` inside `recorded` in frames using FFT cross-correlation.
/// Handles polarity inversion, ignores late room echoes when a strong direct arrival precedes them,
/// and rejects broadband noise or short clicks.
pub fn find_delay_frames(recorded: &[f32], reference: &[f32], rate: u32) -> Option<f64> {
    if reference.len() < 16 || recorded.len() < reference.len() + 2 { return None; }
    let max_lag = recorded.len() - reference.len();
    let ref_energy: f64 = reference.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
    if ref_energy <= 1e-12 { return None; }

    let n = (recorded.len() + reference.len()).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);

    let mut rec_time = vec![0.0f32; n];
    rec_time[..recorded.len()].copy_from_slice(recorded);
    let mut ref_time = vec![0.0f32; n];
    ref_time[..reference.len()].copy_from_slice(reference);

    let mut rec_spec = vec![Complex::default(); n / 2 + 1];
    let mut ref_spec = vec![Complex::default(); n / 2 + 1];
    let mut scratch = vec![Complex::default(); fwd.get_scratch_len().max(inv.get_scratch_len())];
    fwd.process_with_scratch(&mut rec_time, &mut rec_spec, &mut scratch).ok()?;
    fwd.process_with_scratch(&mut ref_time, &mut ref_spec, &mut scratch).ok()?;

    // Linear cross-correlation c[lag] = sum_m recorded[lag + m] * reference[m].
    for (r, s) in rec_spec.iter_mut().zip(ref_spec.iter()) {
        *r *= s.conj();
    }
    let mut out_time = vec![0.0f32; n];
    inv.process_with_scratch(&mut rec_spec, &mut out_time, &mut scratch).ok()?;

    let scale = 1.0 / n as f64;
    let abs_corr: Vec<f64> = out_time[..=max_lag].iter().map(|&v| f64::from(v).abs() * scale).collect();

    // Prefix sum of squared input samples for O(1) window energy.
    let mut rec_sq = Vec::with_capacity(recorded.len() + 1);
    rec_sq.push(0.0f64);
    for &x in recorded {
        rec_sq.push(rec_sq[rec_sq.len() - 1] + f64::from(x) * f64::from(x));
    }

    let mut sorted = abs_corr.clone();
    let mid = sorted.len() / 2;
    let median = *sorted.select_nth_unstable_by(mid, f64::total_cmp).1;
    let sigma = (median / 0.6745).max(1e-9);

    let (best_lag, &peak) = abs_corr.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let norm_at = |lag: usize| {
        let win_energy = (rec_sq[lag + reference.len()] - rec_sq[lag]).max(0.0);
        abs_corr[lag] / (ref_energy * win_energy).sqrt().max(1e-12)
    };
    let best_norm = norm_at(best_lag);
    if peak <= 10.0 * sigma || best_norm <= 0.18 { return None; }

    // If a strong earlier peak precedes `best_lag` (e.g. a room echo added constructively to a later peak),
    // pick the earliest direct arrival.
    let guard = (rate.max(8_000) / 1000) as usize; // 1 ms
    let mut chosen = best_lag;
    let direct_floor = (0.55 * peak).max(10.0 * sigma);
    if best_lag > guard {
        let mut i = 0;
        let stop = best_lag - guard;
        while i < stop {
            if abs_corr[i] >= direct_floor && norm_at(i) > 0.18 {
                let mut local_best = i;
                let end = (i + guard).min(stop);
                for j in i + 1..=end {
                    if abs_corr[j] > abs_corr[local_best] { local_best = j; }
                }
                chosen = local_best;
                break;
            }
            i += 1;
        }
    }

    // Parabolic interpolation for sub-sample precision.
    let mut offset = 0.0f64;
    if chosen > 0 && chosen + 1 < abs_corr.len() {
        let (y0, y1, y2) = (abs_corr[chosen - 1], abs_corr[chosen], abs_corr[chosen + 1]);
        let denom = y0 - 2.0 * y1 + y2;
        if denom.abs() > 1e-12 {
            offset = (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5);
        }
    }
    Some(chosen as f64 + offset)
}

/// Finds the arrival lag of `reference` inside `recorded`, in milliseconds.
pub fn find_delay_ms(recorded: &[f32], reference: &[f32], rate: u32) -> Option<f64> {
    find_delay_frames(recorded, reference, rate).map(|frames| frames * 1000.0 / f64::from(rate.max(1)))
}

/// Result of a delay measurement.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Measured {
        /// Total round-trip including software wait and autotune, in milliseconds.
        total_ms: f64,
        /// Measured hardware + OS buffer + room/loudspeaker round-trip, in milliseconds.
        io_ms: f64,
        /// Added software latency (autotune + reader wait), in milliseconds.
        software_ms: f64,
        /// Peak sweep level that succeeded, in dBFS.
        level_db: f32,
        /// The three individual total readings, in milliseconds.
        readings_ms: [f64; 3],
    },
    TooNoisy,
    NotHeard,
    Unstable,
    NoInput,
}

impl Outcome {
    /// Human-readable one-line status message. `calculated_ms` is the device-reported estimate prior to measuring.
    pub fn message(&self, calculated_ms: Option<f64>) -> String {
        match self {
            Outcome::Measured { total_ms, .. } => {
                let total = total_ms.round() as i32;
                let extra = calculated_ms.map(|calc| (total_ms - calc).round() as i32).unwrap_or(0);
                if extra >= 2 {
                    format!("{total} ms, {extra} of them from the loudspeaker")
                } else {
                    format!("{total} ms")
                }
            }
            Outcome::TooNoisy => "Too much noise to measure the delay".to_owned(),
            Outcome::NotHeard => "Could not hear the test sound — keeping calculated delay".to_owned(),
            Outcome::Unstable => "Delay readings did not agree within 1 ms — keeping calculated delay".to_owned(),
            Outcome::NoInput => "No microphone signal — keeping calculated delay".to_owned(),
        }
    }
}

/// Takes three total delay readings in ms; returns their median if all three agree within `MAX_SPREAD_MS`.
pub fn judge_readings(readings_ms: &[f64]) -> Result<f64, Outcome> {
    if readings_ms.len() < REQUIRED_READINGS { return Err(Outcome::NotHeard); }
    let mut sorted = [readings_ms[0], readings_ms[1], readings_ms[2]];
    sorted.sort_by(f64::total_cmp);
    if sorted[2] - sorted[0] > MAX_SPREAD_MS {
        Err(Outcome::Unstable)
    } else {
        Ok(sorted[1])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Ambient,
    Playing,
    Done,
}

/// Pre-allocated, lock-free-friendly IO state shared between audio callbacks (via `try_lock`) and the measurement loop.
pub struct ProbeIo {
    out_rate: u32,
    in_rate: u32,
    sweep: Vec<f32>,
    rec: Vec<f32>,
    target_in: usize,
    phase: Phase,
    out_pos: usize,
    in_pos: usize,
    out_start_at: Option<Instant>,
    in_first_callback_at: Option<Instant>,
    software_s: f64,
    calculated_s: Option<f64>,
}

impl ProbeIo {
    pub fn new(out_rate: u32, software_frames: u32, calculated_s: Option<f64>) -> ProbeIo {
        let out_rate = out_rate.max(8_000);
        let max_rate = out_rate.max(192_000);
        let sweep_cap = ((u64::from(out_rate) * u64::from(SWEEP_MS)) / 1000) as usize + 64;
        // Sized to hold a full sweep + listen window at up to 192 kHz with no audio-thread allocations.
        let rec_cap = ((u64::from(max_rate) * u64::from(SWEEP_MS + LISTEN_MS + 40)) / 1000) as usize;
        ProbeIo {
            out_rate,
            in_rate: out_rate,
            sweep: Vec::with_capacity(sweep_cap),
            rec: vec![0.0; rec_cap],
            target_in: 0,
            phase: Phase::Idle,
            out_pos: 0,
            in_pos: 0,
            out_start_at: None,
            in_first_callback_at: None,
            software_s: f64::from(software_frames) / f64::from(out_rate),
            calculated_s,
        }
    }

    pub fn calculated_s(&self) -> Option<f64> { self.calculated_s }

    pub fn begin_ambient(&mut self, in_rate: u32) {
        self.in_rate = in_rate.max(8_000);
        let want = ((u64::from(self.in_rate) * u64::from(AMBIENT_MS)) / 1000) as usize;
        self.target_in = want.min(self.rec.len());
        self.in_pos = 0;
        self.out_pos = 0;
        self.out_start_at = None;
        self.in_first_callback_at = None;
        self.phase = Phase::Ambient;
    }

    pub fn begin_sweep(&mut self, level_db: f32, in_rate: u32) {
        self.in_rate = in_rate.max(8_000);
        self.sweep = sweep(self.out_rate, db_to_amp(level_db));
        let want = ((u64::from(self.in_rate) * u64::from(SWEEP_MS + LISTEN_MS)) / 1000) as usize;
        self.target_in = want.min(self.rec.len());
        self.out_pos = 0;
        self.in_pos = 0;
        self.out_start_at = None;
        self.in_first_callback_at = None;
        self.phase = Phase::Playing;
    }

    pub fn idle(&mut self) { self.phase = Phase::Idle; }

    pub fn is_done(&self) -> bool { self.phase == Phase::Done }

    pub fn saw_output(&self) -> bool { self.out_start_at.is_some() }

    /// Called from the output audio callback while the probe is active. Never allocates.
    pub fn fill_output(&mut self, stereo: &mut [f32], now: Instant) {
        if self.phase != Phase::Playing {
            stereo.fill(0.0);
            return;
        }
        if self.out_start_at.is_none() {
            self.out_start_at = Some(now);
        }
        for pair in stereo.chunks_exact_mut(2) {
            let s = self.sweep.get(self.out_pos).copied().unwrap_or(0.0);
            if self.out_pos < self.sweep.len() { self.out_pos += 1; }
            pair[0] = s;
            pair[1] = s;
        }
    }

    /// Called from the input audio callback while the probe is active. Never allocates.
    pub fn push_input(&mut self, rate: u32, frames: usize, now: Instant, at: impl Fn(usize) -> f32) {
        if !matches!(self.phase, Phase::Ambient | Phase::Playing) { return; }
        if rate > 0 { self.in_rate = rate; }
        if self.phase == Phase::Playing && self.out_start_at.is_none() {
            // Keep only the latest block as pre-roll until output emits sample 0.
            let take = frames.min(self.rec.len());
            for i in 0..take { self.rec[i] = at(i); }
            self.in_pos = take;
            self.in_first_callback_at = Some(now);
            return;
        }
        if self.in_first_callback_at.is_none() {
            self.in_first_callback_at = Some(now);
        }
        let room = self.target_in.saturating_sub(self.in_pos);
        let take = frames.min(room);
        for i in 0..take {
            self.rec[self.in_pos + i] = at(i);
        }
        self.in_pos += take;
        if self.in_pos >= self.target_in {
            self.phase = Phase::Done;
        }
    }

    /// Analyzes the completed ambient window.
    pub fn ambient_rms(&self) -> f32 {
        rms(&self.rec[..self.in_pos])
    }

    /// Analyzes the completed sweep capture and returns `(io_ms, total_ms)` if detected.
    pub fn analyze_sweep(&self) -> Option<(f64, f64)> {
        let out_at = self.out_start_at?;
        let in_at = self.in_first_callback_at?;
        let reference = sweep(self.in_rate, 1.0);
        let lag_frames = find_delay_frames(&self.rec[..self.in_pos], &reference, self.in_rate)?;
        let offset_s = match in_at.checked_duration_since(out_at) {
            Some(d) => d.as_secs_f64(),
            None => -out_at.saturating_duration_since(in_at).as_secs_f64(),
        };
        let io_ms = (offset_s + lag_frames / f64::from(self.in_rate)) * 1000.0;
        if !(0.0..=MAX_DELAY_MS).contains(&io_ms) { return None; }
        let total_ms = io_ms + self.software_s * 1000.0;
        Some((io_ms, total_ms))
    }
}

/// Handle to a running background delay measurement; dropping it cancels the measurement.
pub struct Job {
    rx: mpsc::Receiver<Outcome>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn new(rx: mpsc::Receiver<Outcome>, cancel: Arc<AtomicBool>) -> Job { Job { rx, cancel } }
    pub fn try_recv(&self) -> Option<Outcome> { self.rx.try_recv().ok() }
}

impl Drop for Job {
    fn drop(&mut self) { self.cancel.store(true, Release); }
}

/// Runs the full measurement protocol (ambient check, quiet escalation from -30 to -12 dBFS, 3 agreeing readings)
/// against a callback-driven `ProbeIo` hosted in `state`.
pub fn run_protocol(
    mut with_io: impl FnMut(&mut dyn FnMut(&mut ProbeIo)),
    in_rate: impl Fn() -> u32,
    cancel: &AtomicBool,
    mut finish: impl FnMut(),
) -> Outcome {
    let outcome = (|| {
        // 1. Ambient noise check before emitting any sound.
        let mut r = in_rate().max(8_000);
        with_io(&mut |io| io.begin_ambient(r));
        if !wait_done(&mut with_io, cancel, Duration::from_millis(1_000), false) {
            return Outcome::NoInput;
        }
        let mut noise = 0.0f32;
        with_io(&mut |io| { noise = io.ambient_rms(); io.idle(); });
        if noise > MAX_AMBIENT_RMS {
            return Outcome::TooNoisy;
        }

        // 2. Step up level from -30 dBFS (never past -12 dBFS) until 3 sweeps are heard.
        for &level_db in &LEVELS_DB {
            let mut totals = Vec::with_capacity(REQUIRED_READINGS);
            let mut ios = Vec::with_capacity(REQUIRED_READINGS);
            let mut heard_level = true;
            for attempt in 0..REQUIRED_READINGS {
                if cancel.load(Acquire) { return Outcome::NotHeard; }
                r = in_rate().max(8_000);
                with_io(&mut |io| io.begin_sweep(level_db, r));
                if !wait_done(&mut with_io, cancel, Duration::from_millis(1_200), true) {
                    return Outcome::NoInput;
                }
                let mut found = None;
                with_io(&mut |io| { found = io.analyze_sweep(); io.idle(); });
                let Some((io_ms, total_ms)) = found else {
                    heard_level = false;
                    break;
                };
                ios.push(io_ms);
                totals.push(total_ms);
                if attempt + 1 < REQUIRED_READINGS {
                    std::thread::sleep(Duration::from_millis(u64::from(GAP_MS)));
                }
            }
            if !heard_level {
                std::thread::sleep(Duration::from_millis(u64::from(GAP_MS)));
                continue;
            }
            let total_ms = match judge_readings(&totals) {
                Ok(m) => m,
                Err(err) => return err,
            };
            let mut sorted_io = [ios[0], ios[1], ios[2]];
            sorted_io.sort_by(f64::total_cmp);
            let mut software_ms = 0.0;
            with_io(&mut |io| software_ms = io.software_s * 1000.0);
            return Outcome::Measured {
                total_ms,
                io_ms: sorted_io[1],
                software_ms,
                level_db,
                readings_ms: [totals[0], totals[1], totals[2]],
            };
        }
        Outcome::NotHeard
    })();
    finish();
    outcome
}

fn wait_done(
    with_io: &mut impl FnMut(&mut dyn FnMut(&mut ProbeIo)),
    cancel: &AtomicBool,
    limit: Duration,
    require_output: bool,
) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if cancel.load(Relaxed) { return false; }
        let mut done = false;
        let mut out_ok = !require_output;
        with_io(&mut |io| { done = io.is_done(); out_ok |= io.saw_output(); });
        if done && out_ok { return true; }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn noise(seed: &mut u32) -> f32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    /// Simulates a room with direct delay `delay_ms`, two echoes, noise and optional polarity flip.
    fn room(src: &[f32], delay_ms: f64, noise_amp: f32, echo_gain: f32, invert: bool, total_ms: u32, seed: &mut u32) -> Vec<f32> {
        let len = (u64::from(RATE) * u64::from(total_ms) / 1000) as usize;
        let delay = (delay_ms * f64::from(RATE) / 1000.0).round() as usize;
        let echo1 = delay + (19.0 * f64::from(RATE) / 1000.0).round() as usize;
        let echo2 = delay + (47.0 * f64::from(RATE) / 1000.0).round() as usize;
        let sign = if invert { -1.0 } else { 1.0 };
        let mut out: Vec<f32> = (0..len).map(|_| noise(seed) * noise_amp).collect();
        for (i, &s) in src.iter().enumerate() {
            if delay + i < len { out[delay + i] += sign * s; }
            if echo1 + i < len { out[echo1 + i] += sign * s * echo_gain; }
            if echo2 + i < len { out[echo2 + i] += sign * s * echo_gain * 0.5; }
        }
        out
    }

    #[test]
    fn finds_5_30_and_120_ms_with_noise_and_echo() {
        let reference = sweep(RATE, 1.0);
        let emitted = sweep(RATE, db_to_amp(-24.0));
        let mut seed = 42;
        for delay_ms in [5.0, 30.0, 120.0] {
            for invert in [false, true] {
                let rec = room(&emitted, delay_ms, 0.008, 0.65, invert, SWEEP_MS + LISTEN_MS, &mut seed);
                let found = find_delay_ms(&rec, &reference, RATE).unwrap_or_else(|| panic!("missed {delay_ms} ms (invert={invert})"));
                assert!((found - delay_ms).abs() < 1.0, "delay {delay_ms} ms (invert={invert}): found {found:.3} ms");
            }
        }
    }

    #[test]
    fn silence_noise_and_clicks_report_not_heard() {
        let reference = sweep(RATE, 1.0);
        let len = (u64::from(RATE) * u64::from(SWEEP_MS + LISTEN_MS) / 1000) as usize;
        assert_eq!(find_delay_ms(&vec![0.0; len], &reference, RATE), None);
        let mut seed = 99;
        let only_noise: Vec<f32> = (0..len).map(|_| noise(&mut seed) * 0.02).collect();
        assert_eq!(find_delay_ms(&only_noise, &reference, RATE), None);
        let mut click = vec![0.0; len];
        click[1500] = 1.0;
        assert_eq!(find_delay_ms(&click, &reference, RATE), None);
    }

    #[test]
    fn judge_requires_three_readings_within_one_ms_and_formats_loudspeaker_share() {
        assert_eq!(judge_readings(&[30.8, 31.2, 31.0]), Ok(31.0));
        assert_eq!(judge_readings(&[30.0, 30.5, 31.2]), Err(Outcome::Unstable));
        let out = Outcome::Measured { total_ms: 31.0, io_ms: 27.8, software_ms: 3.2, level_db: -24.0, readings_ms: [30.9, 31.0, 31.1] };
        assert_eq!(out.message(Some(13.0)), "31 ms, 18 of them from the loudspeaker");
        assert_eq!(out.message(Some(30.5)), "31 ms");
    }

    #[test]
    fn probe_io_measures_callback_aligned_delay_and_refuses_noisy_room() {
        let simulate = |delay_ms: f64, room_gain: f32, ambient: f32, block: usize| -> Outcome {
            let mut io = ProbeIo::new(RATE, 154, Some(0.013));
            let delay_frames = (delay_ms * f64::from(RATE) / 1000.0).round() as usize;
            let mut wire = vec![0.0f32; delay_frames + block];
            let mut seed = 123u32;
            let t0 = Instant::now();
            let mut step = 0usize;
            let mut with_io = |f: &mut dyn FnMut(&mut ProbeIo)| f(&mut io);
            // Drive callbacks in lock-step on a virtual clock via ambient/sweep directly.
            let mut tick = |io: &mut ProbeIo, n_blocks: usize| {
                for _ in 0..n_blocks {
                    let now = t0 + Duration::from_secs_f64((step * block) as f64 / f64::from(RATE));
                    let mut stereo = vec![0.0f32; 2 * block];
                    io.fill_output(&mut stereo, now);
                    for i in 0..block { wire.push(stereo[2 * i] * room_gain); }
                    let read_at = t0 + Duration::from_secs_f64(((step + 1) * block) as f64 / f64::from(RATE));
                    let start = wire.len() - block - delay_frames;
                    let captured: Vec<f32> = (0..block).map(|i| wire[start + i] + noise(&mut seed) * ambient).collect();
                    io.push_input(RATE, block, read_at, |i| captured[i]);
                    step += 1;
                }
            };
            with_io(&mut |io| io.begin_ambient(RATE));
            while !io.is_done() { tick(&mut io, 1); }
            if io.ambient_rms() > MAX_AMBIENT_RMS { return Outcome::TooNoisy; }
            for &level_db in &LEVELS_DB {
                let mut totals = Vec::new();
                let mut ok = true;
                for _ in 0..REQUIRED_READINGS {
                    io.begin_sweep(level_db, RATE);
                    while !io.is_done() { tick(&mut io, 1); }
                    if let Some((_, total)) = io.analyze_sweep() {
                        totals.push(total);
                    } else {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    return match judge_readings(&totals) {
                        Ok(total_ms) => Outcome::Measured { total_ms, io_ms: total_ms - io.software_s * 1000.0, software_ms: io.software_s * 1000.0, level_db, readings_ms: [totals[0], totals[1], totals[2]] },
                        Err(e) => e,
                    };
                }
            }
            Outcome::NotHeard
        };

        // Too noisy: refuses before playing.
        assert_eq!(simulate(30.0, 1.0, 0.08, 64), Outcome::TooNoisy);
        // No return: reports NotHeard and never exceeds -12 dBFS.
        assert_eq!(simulate(30.0, 0.0, 0.001, 64), Outcome::NotHeard);
        // Weak path requires escalating above -30 dBFS (never past -12 dBFS) and still returns within 1 ms.
        let expected_io = 30.0 + 64.0 * 1000.0 / f64::from(RATE);
        match simulate(30.0, 0.25, 0.006, 64) {
            Outcome::Measured { io_ms, level_db, .. } => {
                assert!(level_db <= -12.0, "exceeded -12 dBFS: {level_db}");
                assert!((io_ms - expected_io).abs() < 1.0, "expected {expected_io:.2}, got {io_ms:.2}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
