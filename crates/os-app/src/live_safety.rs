// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Live playback engines share emergency switches, including across song changes.
use os_engine::live_safety::Switch;
use std::sync::{Arc, OnceLock};

pub fn switch() -> Arc<Switch> {
    static SWITCH: OnceLock<Arc<Switch>> = OnceLock::new();
    SWITCH.get_or_init(|| Arc::new(Switch::default())).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    struct Mic;
    impl os_engine::engine::MixerInput for Mic {
        fn render(&mut self, _: u32, tracks: &mut [Vec<f32>]) {
            for frame in tracks[1].chunks_exact_mut(2) {
                frame[0] = 0.125;
            }
        }
    }

    #[test]
    fn emergency_fades_real_monitor_and_backing_independently_and_restores_the_mix() {
        let mut project = crate::app::test_project();
        project.tempo = Some(125.0); // 240 frames per tick at 96 PPQ, matching the ramp.
        project.channels.clear();
        let mut samples = os_engine::SampleLibrary::default();
        let mut e = os_engine::Engine::new(&project, &mut samples, 48_000, os_engine::PlayMode::Song);
        e.clear_schedule();
        e.set_awake(true);
        e.set_mixer_input(Box::new(Mic));
        let controls = Arc::new(Switch::default());
        e.set_live_safety(controls.clone());
        let backing = os_engine::Sample { rate: 48_000, left: vec![0.; 48000], right: vec![0.125; 48000] };
        e.start_browser_preview(Arc::new(backing), 1, 0., None, Arc::new(AtomicU32::new(1f32.to_bits())), false);
        let mut render = || {
            let mut out = vec![0.; 4096];
            e.process(&mut out);
            out
        };
        let plain = render();
        let level = &plain[4094..];
        assert!(level.iter().all(|v| v.abs() > 0.01));
        let check = |audio: &[f32], muted: [bool; 2]| {
            for ch in 0..2 {
                let target = if muted[ch] { 0. } else { level[ch] };
                assert!((audio[4094 + ch] - target).abs() < 1e-5);
                assert!(audio[2 * 480 + ch..].iter().step_by(2).all(|x| (*x - target).abs() < 1e-5));
                assert!(audio[ch..]
                    .iter()
                    .step_by(2)
                    .zip(audio[ch + 2..].iter().step_by(2))
                    .all(|(a, b)| (a - b).abs() < 0.01 * level[ch].abs()));
            }
        };
        controls.mute_mics();
        check(&render(), [true, false]);
        controls.restore();
        check(&render(), [false, false]);
        controls.mute_backing();
        check(&render(), [false, true]);
        controls.restore();
        check(&render(), [false, false]);
        controls.mute_master();
        check(&render(), [true, true]);
        controls.restore();
        check(&render(), [false, false]);
    }
}
