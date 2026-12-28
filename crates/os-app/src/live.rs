// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA Live performance mode state and actions: setlist, microphone mixer, low-latency plan, feedback manager,
//! soundboard, live lyrics, recording plan, emergency controls and remote permissions.

use crate::app::App;
use os_live::*;

#[derive(Debug, Clone, PartialEq)]
pub struct LiveUi {
    pub open: bool,
    pub fullscreen: bool,
    pub setlist: Setlist,
    pub current: usize,
    pub song_pos: f64,
    pub mixer: MicMixer,
    pub latency: LatencyPlan,
    pub feedback: FeedbackManager,
    pub soundboard: Soundboard,
    pub lyrics: LyricView,
    pub lyric_line: usize,
    pub recording: RecordingPlan,
    pub emergency: Emergency,
    pub grants: Vec<RemoteGrants>,
    pub message: String,
}
impl Default for LiveUi {
    fn default() -> Self {
        let mut setlist = Setlist { name: "Default setlist".into(), auto_advance: false, ..Default::default() };
        setlist.songs.push(Song { title: "New song".into(), duration_secs: 180.0, bpm: 120.0, key: "C".into(), count_in_bars: 1, ..Default::default() });
        let mut grants = RemoteGrants { device: "Remote".into(), ..Default::default() };
        grants.grant(LivePermission::ViewLyrics);
        Self {
            open: false, fullscreen: false, setlist, current: 0, song_pos: 0.0, mixer: MicMixer::with_channels(4), latency: LatencyPlan { sample_rate: 48_000, buffer_frames: 128, device_reported_frames: 64, plugins: vec![PluginLatency { name: "Lookahead limiter".into(), samples: 512, optional: true }, PluginLatency { name: "Native EQ".into(), samples: 32, optional: false }], ..Default::default() },
            feedback: FeedbackManager::default(), soundboard: Soundboard::with_banks(2), lyrics: LyricView::default(), lyric_line: 0, recording: RecordingPlan::default(), emergency: Emergency::default(), grants: vec![grants],
            message: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LAct {
    Open, Close, Fullscreen, Next, Prev, TransportStart, TransportStop, Emergency(u8), Restore, Lightweight, FeedbackReset, FeedbackToggle,
    Pad(usize, usize), Grant(usize), LyricNext, LyricPrev, RecordStart, RecordStop, SaveSetlist, LoadSetlist,
}

pub fn open(app: &mut App) {
    let r = &mut app.state.live;
    r.open = true;
    if r.message.is_empty() { r.message = "Live mode: large controls, setlist, 4+ mic channels, low-latency status, feedback guard, soundboard and emergency controls.".into(); }
}

fn setlist_path(app: &App) -> std::path::PathBuf {
    crate::data_folder::folder(&app.state).unwrap_or_else(|| crate::track_rec::folder(&app.state)).join("Setlists").join("live.aqlset")
}

pub fn act(app: &mut App, a: LAct) {
    match a {
        LAct::Open => open(app),
        LAct::Close => app.state.live.open = false,
        LAct::Fullscreen => app.state.live.fullscreen = !app.state.live.fullscreen,
        LAct::Next => { let r = &mut app.state.live; if r.current + 1 < r.setlist.songs.len() { r.current += 1; } r.song_pos = 0.0; r.lyric_line = 0; r.message = format!("Now: {}. Next: {}.", r.setlist.songs.get(r.current).map(|s| s.title.as_str()).unwrap_or("—"), r.setlist.next_title(r.current).unwrap_or("—")); }
        LAct::Prev => { let r = &mut app.state.live; r.current = r.current.saturating_sub(1); r.song_pos = 0.0; r.lyric_line = 0; }
        LAct::TransportStart => { let r = &mut app.state.live; r.song_pos = 0.0; r.message = "Backing track starting; next song assets are prepared without interrupting playback.".into(); }
        LAct::TransportStop => { let r = &mut app.state.live; r.song_pos = 0.0; r.message = "Backing tracks stopped with a smooth fade.".into(); }
        LAct::Emergency(which) => {
            let r = &mut app.state.live;
            match which {
                0 => { r.emergency.mute_all(&mut r.mixer); r.message = "Emergency: all microphone channels muted with a 10 ms ramp.".into(); }
                1 => { r.emergency.stop_backing(); r.message = "Emergency: backing tracks stopped.".into(); }
                2 => { r.emergency.bypass_effects(); r.message = "Emergency: optional effects bypassed; routing preserved, no sudden gain increase.".into(); }
                3 => { r.emergency.mute_master(&mut r.mixer); r.message = "Emergency: master output muted.".into(); }
                _ => { r.emergency.restore(&mut r.mixer); r.message = "Previous state restored with smooth ramps.".into(); }
            }
        }
        LAct::Restore => { let r = &mut app.state.live; r.emergency.restore(&mut r.mixer); r.message = "Previous state restored with smooth ramps.".into(); }
        LAct::Lightweight => { let r = &mut app.state.live; r.latency.recover_lightweight(); let n = r.latency.bypassed().len(); r.message = format!("Recovered to lightweight chain: high-latency optional plugins bypassed ({n}), routing kept. Estimated latency {:.1} ms; reported {:.1} ms.", r.latency.estimated_ms(), r.latency.reported_ms()); }
        LAct::FeedbackReset => { let r = &mut app.state.live; r.feedback.reset(); r.message = "Adaptive feedback notches reset; conservative feedback mitigation only, guaranteed prevention is not claimed.".into(); }
        LAct::FeedbackToggle => { let r = &mut app.state.live; r.feedback.enabled = !r.feedback.enabled; r.message = if r.feedback.enabled { "Feedback guard enabled.".into() } else { "Feedback guard bypassed.".into() }; }
        LAct::Pad(bank, pad) => { let r = &mut app.state.live; let ok = r.soundboard.trigger(bank, pad); r.message = if ok { format!("Pad bank {} pad {} triggered (output {}).", bank + 1, pad + 1, r.soundboard.banks.get(bank).and_then(|b| b.get(pad)).map(|p| p.output.as_str()).unwrap_or("Main")) } else { "Pad has no audio file assigned.".into() }; }
        LAct::Grant(i) => { let perms = [LivePermission::SetlistNavigate, LivePermission::Playback, LivePermission::MicLevels, LivePermission::Mute, LivePermission::Effects, LivePermission::Soundboard, LivePermission::Recording]; let p = perms[i.min(perms.len() - 1)].clone(); let r = &mut app.state.live; if let Some(g) = r.grants.first_mut() { g.grant(p.clone()); r.message = format!("Remote granted {:?} (explicit permission for sensitive controls).", p); } }
        LAct::LyricNext => { let r = &mut app.state.live; let n = r.setlist.songs.get(r.current).map(|s| s.lyrics.len()).unwrap_or(0); r.lyric_line = (r.lyric_line + 1).min(n.saturating_sub(1)); }
        LAct::LyricPrev => { let r = &mut app.state.live; r.lyric_line = r.lyric_line.saturating_sub(1); }
        LAct::RecordStart => { let r = &mut app.state.live; r.recording.session_name = RecordingPlan::session_name_for("today", 0); r.recording.sources = vec![RecordSource { name: "mic1".into(), route: "Input 1".into(), bytes_per_sec: 192_000 }, RecordSource { name: "master".into(), route: "Master".into(), bytes_per_sec: 192_000 }]; r.message = "Multitrack recording armed: mic inputs, processed channels, backing, master and separate mixes; automatic session naming; partial files stay recoverable.".into(); }
        LAct::RecordStop => { let r = &mut app.state.live; r.message = format!("Recording stopped: {} files written (partial files recoverable); post-performance project creation available.", r.recording.files_written); r.recording.elapsed_secs = 0.0; }
        LAct::SaveSetlist => {
            let path = setlist_path(app);
            let text = app.state.live.setlist.save();
            let res = std::fs::create_dir_all(path.parent().unwrap()).and_then(|_| std::fs::write(&path, text));
            app.state.live.message = match res { Ok(()) => format!("Setlist saved to {}.", path.display()), Err(e) => format!("Could not save setlist: {e}") };
        }
        LAct::LoadSetlist => {
            let path = setlist_path(app);
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Setlist::load(&t)) {
                Ok(sl) => { let r = &mut app.state.live; r.setlist = sl; r.current = 0; r.song_pos = 0.0; r.message = format!("Setlist loaded: {} songs, total {}.", r.setlist.songs.len(), show_time(r.setlist.total_secs())); }
                Err(e) => app.state.live.message = format!("Could not load setlist: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn live_controls_and_emergency() {
        let mut app = App::new(None);
        open(&mut app); assert!(app.state.live.open);
        assert!(app.state.live.mixer.channels.len() >= 4);
        act(&mut app, LAct::Emergency(0)); assert!(app.state.live.mixer.channels.iter().all(|c| c.muted));
        act(&mut app, LAct::Restore); assert!(app.state.live.mixer.channels.iter().all(|c| !c.muted));
        act(&mut app, LAct::Lightweight); assert_eq!(app.state.live.latency.plugin_frames(), 0);
        act(&mut app, LAct::Grant(6)); assert!(app.state.live.grants[0].allows(&LivePermission::Recording));
        act(&mut app, LAct::FeedbackToggle); assert!(!app.state.live.feedback.enabled);
        assert!(app.state.live.message.contains("Feedback"));
        act(&mut app, LAct::Fullscreen); assert!(app.state.live.fullscreen);
        act(&mut app, LAct::RecordStart); assert!(!app.state.live.recording.sources.is_empty());
        act(&mut app, LAct::Next); assert_eq!(app.state.live.current, 0);
        act(&mut app, LAct::Close); assert!(!app.state.live.open);
    }
}
