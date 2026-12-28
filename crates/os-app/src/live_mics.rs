// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

#[cfg(test)]
mod tests {
    use super::*;
    use MicAct::*;

    fn setup() -> App {
        let mut app = App::new(None);
        *app.state.project = crate::app::test_project();
        for t in 1..=4 {
            app.state.mixer.recording.inputs.insert(t, crate::capture::Input {
                device: "Test ASIO".into(), asio: true, first: t - 1, stereo: false,
            });
        }
        app
    }

    #[test]
    fn strip_controls_edit_mixer_and_preserve_other_tracks() {
        let mut app = setup();
        let other = mixer::volume(&app.state, 2);
        let before = mixer::volume(&app.state, 1);
        let master = mixer::volume(&app.state, 0);
        act(&mut app, Level(1, -1));
        assert!(mixer::volume(&app.state, 1) < before);
        assert_eq!(mixer::volume(&app.state, 2), other);
        act(&mut app, Level(1, 1));
        assert!((mixer::volume(&app.state, 1) - before).abs() < 1e-6);
        act(&mut app, Pan(1, 1));
        act(&mut app, Trim(1, -1));
        act(&mut app, Mute(1));
        let m = mixer::track(&app.state, 1).unwrap();
        assert!(m.pan.unwrap() > 0. && m.standard_preamp_tenth_db < 0 && !m.enabled);
    act(&mut app, Point(1));
    assert_eq!(mixer::track(&app.state, 1).unwrap().recording.point, os_model::RecordingPoint::Track);
    act(&mut app, Sends(1));
    assert!(app.state.playlist.popup.is_some());
    app.state.playlist.popup = None;
    act(&mut app, Level(0, -1));
        act(&mut app, Level(u16::MAX, 1));
        assert_eq!(mixer::volume(&app.state, 0), master);
    }

    #[test]
    fn effects_toggle_the_insert_that_will_play() {
        let mut app = setup();
        app.plugins = crate::plugins::Plugins::builtins();
        app.state.plugdb.rebuild(&app.state.session.plugins);
        for (i, label) in EFFECTS.iter().enumerate() {
            act(&mut app, Effect(1,i as u8));
            let k = slot(&app.state, 1, label).unwrap_or_else(|| panic!("{label}: {}", app.state.live.message));
            let m = mixer::track(&app.state,1).unwrap();
            assert!(m.slots_enabled && m.slot_on[k as usize]);
            let old = m.slot_mix[k as usize];
            act(&mut app, Wet(1,k,-1));
            assert!(mixer::track(&app.state,1).unwrap().slot_mix[k as usize] < old);
            act(&mut app, Effect(1,i as u8));
            assert!(!mixer::track(&app.state,1).unwrap().slot_on[k as usize]);
        }
        assert_eq!(mixer::track(&app.state,1).unwrap().slots.iter().flatten().count(),8);
    }

    #[test]
    fn eq_button_ignores_live_feedback_cut_slots() {
        let mut app = setup();
        app.plugins = crate::plugins::Plugins::builtins();
        app.state.plugdb.rebuild(&app.state.session.plugins);
        app.state.selected_mixer = 1;
        crate::live_feedback::act(&mut app, crate::live_feedback::FeedbackAct::Cut(1000));
        assert_eq!(crate::live_feedback::filters(&app.state, 1).len(), 1);
        assert_eq!(slot(&app.state, 1, "ML EQ"), None);
        act(&mut app, Effect(1, 0));
        let k = slot(&app.state, 1, "ML EQ").unwrap();
        assert_ne!(k, crate::live_feedback::filters(&app.state, 1)[0].0);
        assert_eq!(crate::live_feedback::filters(&app.state, 1).len(), 1);
    }

    #[test]
    fn separate_inputs_write_four_independent_wavs() {
        let _lock = crate::capture::TEST_RECORDING.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = setup();
        let dir = tempfile::tempdir().unwrap();
        app.state.project.data_folder = Some(os_model::DataFolder {
            choice: os_model::DataFolder::SPECIFIED, folder: dir.path().to_string_lossy().into_owned(),
        });
        for i in 1..=4 { act(&mut app, Arm(i)); }
        assert_eq!(app.state.mixer.recording.armed.len(), 4);
        app.state.live.files = Some(app.state.project.channels.len());
        app.prepare_mixer_take().unwrap();
        app.transport.pretend_at(0., true);
        app.one_click_tick();
        crate::capture::push_inputs(true, 4800, |ch, _| (ch + 1) as f32 * 0.125);
        act(&mut app, Stop);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while app.audio_rec.is_some() {
            app.one_click_tick();
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        tick(&mut app);
        assert_eq!(app.state.live.message, "Recorded WAV files in project: 4");
        for i in 1..=4 {
            let channel = app.state.project.channels.iter().rev().find(|c| c.mixer_track == i && c.sample_path.is_some()).unwrap();
            let path = std::path::Path::new(channel.sample_path.as_ref().unwrap());
            assert!(path.starts_with(dir.path()));
            let audio = os_engine::sample::load_shared(path).unwrap();
            assert_eq!(audio.frames(), 4800);
            assert!(audio.left.iter().all(|&x| (x - f32::from(i) * 0.125).abs() < 1e-5));
        }
    }
}

use crate::{
    app::{Action, App, State},
    knobs::KnobId,
    mixer::{self, MHit},
    plugin_picker::chains::{self, vocals::{self, Band, Echoes, Room, Step, Time}},
};
use os_model::{InputMonitoring, RecordingPoint};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicAct {
    Select(u16), Input(u16), Output(u16), Sends(u16), Arm(u16), Monitor(u16), Point(u16),
    Level(u16, i8), Pan(u16, i8), Trim(u16, i8), Mute(u16), Solo(u16), Fx(u16),
    Effect(u16, u8), Wet(u16, u8, i8), Record, Stop,
}

/// Any insert may take an input, including a strip assigned in the regular mixer.
pub fn tracks(s: &State) -> Vec<u16> {
    s.project.mixer.iter().map(|m| m.index)
        .filter(|&t| t != 0 && t <= mixer::inserts(s)).collect()
}

fn record(app: &mut App) -> Option<String> {
    if app.audio_rec.is_some() || app.transport.playing() {
        return Some("Stop playback before starting a new take".into());
    }
    let armed = &app.state.mixer.recording.armed;
    if armed.is_empty() || armed.iter().any(|t| {
        !app.state.mixer.recording.inputs.contains_key(t)
            && crate::recording_pickup::settings(&app.state, *t).point == RecordingPoint::External
    }) {
        return Some("Arm a mixer track and choose an input or a mixer pickup".into());
    }
    if crate::record::AudioMode::current() == crate::record::AudioMode::ReplaceRecording {
        return Some("Choose Stack recordings or Comp takes before recording in Live".into());
    }
    crate::mixer_recording::audio_filter();
    app.state.rec.armed = true;
    app.state.song_mode = true;
    app.state.live.files = Some(app.state.project.channels.len());
    app.start_playback();
    if app.audio_rec.is_none() {
        app.state.live.files = None;
    }
    None
}

/// The standard recorder has joined its writers and placed successful takes by now.
/// Count distinct new sample paths only, including partial success of a group.
pub fn tick(app: &mut App) {
    if app.audio_rec.is_some() { return; }
    let Some(start) = app.state.live.files.take() else { return };
    let files: std::collections::BTreeSet<_> = app.state.project.channels.iter().skip(start)
        .filter_map(|ch| ch.sample_path.as_deref())
        .filter(|path| path.to_ascii_lowercase().ends_with(".wav") && std::path::Path::new(path).is_file()).collect();
    app.state.live.message = format!("Recorded WAV files in project: {}", files.len());
}

pub const EFFECTS:[&str;8]=["ML EQ", "ML Gate", "ML Denoise", "ML Limiter", "ML De-Esser", "ML Vocal Tune", "ML Reverb", "ML Delay"];

fn fx(app: &mut App, t: u16, index: u8) -> Option<String> {
    use Step::*;
    let &label = EFFECTS.get(usize::from(index))?;
    let step = match index {
        0 => Eq(&[Band::LowCut(85.), Band::Bell(1.5, 3500.)]),
        1 => Fx { effect: "ML Gate", knobs: &[("Threshold", "-46 dB"), ("Hold", "40 ms"), ("Release", "120 ms"), ("Range", "-40 dB")], mix: 100. },
        2 => Hush(35.),
        3 => Level { threshold: -18., ratio: 3., attack: 4., release: 120., gain: 0. },
        4 => DeEss(65.),
        5 => Tune(60.),
        6 => Space { kind: Room::Plate, seconds: 1.6, gap: 12., mix: 14. },
        7 => Echo { time: Time::Beats(0.5), feedback: 15., mix: 10., style: Echoes::Centre },
        _ => return None,
    };
    if let Some(slot) = slot(&app.state, t, label) {
        return mixer::toggle_slot(&mut app.state, t, slot);
    }
    if app.audio_rec.is_some() {
        return Some("Stop recording before inserting effects".into());
    }
    let mut set = vocals::set(&step);
    if index >= 6 { set.mix = 0.5; }
    chains::append_sets(app, t, label, vec![set]).err()
}

pub fn slot(s: &State, t: u16, effect: &str) -> Option<u8> {
    let row = mixer::track(s, t)?;
    mixer::user_slots(s, t).find(|&k| {
        let idx = usize::from(k);
        if row.slot_names.get(idx).and_then(|n| n.as_deref()).is_some_and(|n| n.starts_with(crate::live_feedback::PREFIX)) {
            return false;
        }
        row.slots[idx].as_ref()
            .is_some_and(|fx| crate::project_plugins::slot_title(fx) == effect)
    })
}

pub fn act(app: &mut App, action: MicAct) {
    use MicAct::*;
    app.state.live.message.clear();
    let t = match action {
        Record => { if let Some(msg) = record(app) { app.state.live.message = msg; } app.invalidate(); return; }
        Stop => { app.act(Action::Stop); app.invalidate(); return; }
        Select(t)|Input(t)|Output(t)|Sends(t)|Arm(t)|Monitor(t)|Point(t)|Level(t,_)|Pan(t,_)|Trim(t,_)|
        Mute(t)|Solo(t)|Fx(t)|Effect(t,_)|Wet(t,_,_) => t,
    };
    let s = &mut app.state;
    if t == 0 || t > mixer::inserts(s) || mixer::track(s,t).is_none() { return; }
    if mixer::locked(s,t) && !matches!(action, Select(_)) {
        s.live.message = mixer::LOCK_MESSAGE.into();
        return;
    }
    let settings = crate::recording_pickup::settings(s, t);
    let msg = match action {
        Select(_) => { mixer::select(s,t,false); None }
        Input(_) => mixer::hit(app, MHit::Input(t)),
        Output(_) => mixer::hit(app, MHit::HardwareOutput(t)),
        Sends(_) => mixer::hit(app, MHit::TrackSends(t)),
        Arm(_) => app.arm_mixer_disk(t),
        Monitor(_) => {
            let mode = match settings.monitor {
                InputMonitoring::Off => InputMonitoring::Armed,
                InputMonitoring::Armed => InputMonitoring::On,
                InputMonitoring::On => InputMonitoring::Off,
            };
            crate::recording_pickup::change(app,t,None,Some(mode))
        }
        Point(_) => {
            let point = if settings.point == RecordingPoint::External { RecordingPoint::Track } else { RecordingPoint::External };
            crate::recording_pickup::change(app,t,Some(point),None)
        }
        Level(_,d) => {
            let level = mixer::volume(s,t);
            crate::history::fader(s,t,false);
            mixer::move_faders(s,&[(t,level)],t,level,f64::from(d.signum()) * 0.05);
            None
        }
        Pan(_,d) => adjust(s,KnobId::MixPan(t),d,0.05),
        Trim(_,d) => {
            let id = if mixer::track(s,t).unwrap().console_capture.is_some() { KnobId::ConsolePreamp(t) } else { KnobId::StandardPreamp(t) };
            adjust(s,id,d,1./48.)
        }
        Mute(_) => {
            let m = mixer::track_mut(s,t).unwrap();
            m.enabled = !m.enabled;
            mixer::changed(s);
            None
        }
        Solo(_) => { mixer::solo(s,t); None }
        Fx(_) => {
            mixer::select(s,t,false);
            mixer::hit(app,MHit::Effects(t))
        }
        Effect(_,index) => fx(app,t,index),
        Wet(_,k,d) if k < 64 => adjust(s,KnobId::SlotMix(t,k),d,0.1),
        _ => None,
    };
    if let Some(msg) = msg { app.state.live.message = msg; }
    app.invalidate();
}

fn adjust(s:&mut State,id:KnobId,d:i8,step:f32)->Option<String> {
    if mixer::locked_knob(s,id) { return Some(mixer::LOCK_MESSAGE.into()); }
    let n=(s.knob(id)+f32::from(d.signum())*step).clamp(0.,1.);
    crate::history::knob(s,id,false);
    s.set_knob(id,n);
    None
}
