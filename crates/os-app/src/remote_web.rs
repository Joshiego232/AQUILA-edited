// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA Remote: the desktop panel and application side of the embedded local-network web server (`os-remote`).
//! Off by default. The server runs on its own thread; this module drains its validated commands on the application
//! thread, publishes a throttled state snapshot, and applies safe, allowlisted changes to the running session.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use crate::app::{Action, App, State};
use crate::record::Opt;

pub const ON_KEY: &str = "remote_enabled";
pub const PORT_KEY: &str = "remote_port";
pub const HOST_KEY: &str = "remote_host";
pub const DEFAULT_PORT: u16 = 8740;

/// Remote panel actions.
#[derive(Debug, Clone, PartialEq)]
pub enum WebAct {
    Open,
    Close,
    Toggle,
    Interface(usize),
    Regenerate,
    RevokeAll,
    Disconnect(usize),
    Permission(usize, usize),
    ConfirmPending(usize),
    DenyPending(usize),
}

pub struct WebUi {
    pub open: bool,
    pub server: Option<os_remote::RemoteServer>,
    pub interfaces: Vec<String>,
    pub selected: usize,
    pub port: u16,
    pub error: Option<String>,
    pub live_index: usize,
    pub devices: Vec<os_remote::Device>,
    /// Devices that entered the code and wait for the owner to confirm them.
    pub pending: Vec<os_remote::PendingDevice>,
    pub lyrics_size: u8,
    pub lyric_line: i64,
    last_publish: Option<Instant>,
    last_devices: Option<Instant>,
    commands_run: u64,
}

impl Default for WebUi {
    fn default() -> Self {
        WebUi {
            open: false,
            server: None,
            interfaces: Vec::new(),
            selected: 0,
            port: DEFAULT_PORT,
            error: None,
            live_index: 0,
            devices: Vec::new(),
            pending: Vec::new(),
            lyrics_size: 0,
            lyric_line: -1,
            last_publish: None,
            last_devices: None,
            commands_run: 0,
        }
    }
}

/// Local IPv4/IPv6 addresses the server can bind to: loopback plus the machine's primary LAN address.
pub fn interfaces() -> Vec<String> {
    let mut out = vec!["127.0.0.1".to_string()];
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("10.255.255.255:9").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                let ip = addr.ip().to_string();
                if !ip.is_empty() && !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
    }
    out
}

/// The address a phone or tablet opens, `http://<interface>:<port>`.
pub fn address(s: &State) -> String {
    let host = s.remote.interfaces.get(s.remote.selected).cloned().unwrap_or_else(|| "127.0.0.1".into());
    format!("http://{host}:{}", s.remote.port)
}

pub fn enabled() -> bool {
    crate::settings_file::flag(ON_KEY, false)
}

pub fn open(app: &mut App) {
    let r = &mut app.state.remote;
    r.open = !r.open;
    if r.open && r.interfaces.is_empty() {
        r.interfaces = interfaces();
        let saved = crate::settings_file::get(HOST_KEY).unwrap_or_default();
        if let Some(i) = r.interfaces.iter().position(|x| x == &saved) {
            r.selected = i;
        } else if r.interfaces.len() > 1 {
            r.selected = 1;
        }
    }
    app.invalidate();
}

fn stop(app: &mut App) {
    app.state.remote.server = None;
    app.state.remote.devices.clear();
    app.state.remote.pending.clear();
}

fn start_server(app: &mut App) -> bool {
    let r = &mut app.state.remote;
    if r.interfaces.is_empty() {
        r.interfaces = interfaces();
        if r.interfaces.len() > 1 {
            r.selected = 1;
        }
    }
    let host = r.interfaces.get(r.selected).cloned().unwrap_or_else(|| "127.0.0.1".into());
    let port = r.port;
    match os_remote::start(&host, port) {
        Ok(server) => {
            r.error = None;
            r.server = Some(server);
            r.devices.clear();
            r.pending.clear();
            r.last_publish = None;
            app.state.message = Some(format!("Remote listening on http://{host}:{port} (local network only)"));
            true
        }
        Err(e) => {
            r.error = Some(format!("Remote could not start: {e}"));
            r.server = None;
            false
        }
    }
}

pub fn act(app: &mut App, a: WebAct) {
    match a {
        WebAct::Open => open(app),
        WebAct::Close => {
            app.state.remote.open = false;
            app.invalidate();
        }
        WebAct::Toggle => {
            if app.state.remote.server.is_some() {
                stop(app);
                crate::settings_file::set_flag(ON_KEY, false);
                app.state.message = Some("Remote off: no device can connect".into());
            } else {
                if app.state.remote.interfaces.is_empty() {
                    app.state.remote.interfaces = interfaces();
                }
                crate::settings_file::write(PORT_KEY, &app.state.remote.port.to_string());
                if let Some(host) = app.state.remote.interfaces.get(app.state.remote.selected) {
                    crate::settings_file::write(HOST_KEY, host);
                }
                if start_server(app) {
                    crate::settings_file::set_flag(ON_KEY, true);
                }
            }
            app.invalidate();
        }
        WebAct::Interface(i) => {
            if i < app.state.remote.interfaces.len() {
                let host = app.state.remote.interfaces[i].clone();
                crate::settings_file::write(HOST_KEY, &host);
                app.state.remote.selected = i;
                if app.state.remote.server.is_some() {
                    if !start_server(app) {
                        crate::settings_file::set_flag(ON_KEY, false);
                    }
                }
            }
            app.invalidate();
        }
        WebAct::Regenerate => {
            if let Some(s) = &app.state.remote.server {
                s.regenerate_pairing();
                app.state.message = Some("New pairing code: the old one no longer works".into());
            }
            app.invalidate();
        }
        WebAct::RevokeAll => {
            if let Some(s) = &app.state.remote.server {
                s.revoke_all();
            }
            app.state.remote.devices.clear();
            app.state.message = Some("All remote devices disconnected".into());
            app.invalidate();
        }
        WebAct::Disconnect(i) => {
            if let (Some(s), Some(d)) = (&app.state.remote.server, app.state.remote.devices.get(i)) {
                s.disconnect(&d.token);
            }
            if i < app.state.remote.devices.len() {
                app.state.remote.devices.remove(i);
            }
            app.invalidate();
        }
        WebAct::Permission(device, perm) => {
            let names = ["transport", "record", "mixer", "vocals", "lyrics"];
            if let (Some(s), Some(d), Some(name)) = (&app.state.remote.server, app.state.remote.devices.get(device), names.get(perm)) {
                let on = !d.permissions.iter().any(|p| p == name);
                s.set_permission(&d.token, name, on);
                if let Some(x) = app.state.remote.devices.get_mut(device) {
                    if on {
                        if !x.permissions.iter().any(|p| p == name) {
                            x.permissions.push((*name).into());
                        }
                    } else {
                        x.permissions.retain(|p| p != name);
                    }
                }
            }
            app.invalidate();
        }
        WebAct::ConfirmPending(i) => {
            if let (Some(s), Some(p)) = (&app.state.remote.server, app.state.remote.pending.get(i).cloned()) {
                match s.confirm_device(&p.id) {
                    Ok(_) => {
                        app.state.remote.pending.remove(i);
                        app.state.remote.last_devices = None;
                        app.state.message = Some(format!("Device {} confirmed: transport and lyrics. Allow more permissions below.", p.name));
                    }
                    Err(e) => app.state.remote.error = Some(format!("Could not confirm device: {e}")),
                }
            }
            app.invalidate();
        }
        WebAct::DenyPending(i) => {
            if let (Some(s), Some(p)) = (&app.state.remote.server, app.state.remote.pending.get(i).cloned()) {
                s.deny_device(&p.id);
                app.state.remote.pending.remove(i);
                app.state.remote.last_devices = None;
                app.state.message = Some(format!("Device {} was not allowed.", p.name));
            }
            app.invalidate();
        }
    }
}

fn say(app: &mut App, message: impl Into<String>) {
    app.state.message = Some(message.into());
    app.invalidate();
}

fn snapshot(app: &App) -> String {
    use serde_json::json;
    let s = &app.state;
    let tps = crate::score_log_ui::ticks_per_second(s).max(1.0);
    let tick = app.transport.tick();
    let time = tick / tps;
    let ppq = f64::from(s.project.ppq.max(4));
    let beats = f64::from(s.project.bar().0.max(1));
    let bar = (tick / (ppq * beats) + 1.0).floor().max(1.0) as u32;
    let beat = ((tick / ppq).floor().rem_euclid(beats) + 1.0) as u32;
    let project = s.project.info.title.clone().unwrap_or_else(|| "Untitled".into());
    let mut tracks = Vec::new();
    for (i, t) in s.project.mixer.iter().enumerate().skip(1).take(16) {
        let fallback = s.project.arrangement().and_then(|a| a.tracks.get(i.saturating_sub(1)).and_then(|tr| tr.name.clone()));
        let name = t.name.clone().or(fallback).unwrap_or_else(|| format!("Track {}", i + 1));
        tracks.push(json!({
            "row": i,
            "name": name,
            "volume": t.volume.unwrap_or(0.8),
            "pan": t.pan.unwrap_or(0.0),
            "enabled": t.enabled,
            "solo": crate::mixer::soloed(s, i as u16),
            "armed": t.armed,
        }));
    }
    let master = s.project.mixer.first().and_then(|t| t.volume).unwrap_or(0.8);
    let selected = s.project.mixer.iter().enumerate().skip(1).find(|(i, _)| *i == usize::from(s.selected_mixer)).map(|(i, _)| i).unwrap_or(1);
    let voice = crate::mixer::track(s, s.selected_mixer).or_else(|| s.project.mixer.get(1));
    let pct = |v: u16| (f64::from(v) / 655.35).round();
    let vocals = if let Some(t) = voice {
        json!({"tune": pct(t.tune[0]), "key": t.tune[1], "scale": t.tune[2], "retune": pct(t.strip[0]), "humanize": pct(t.strip[2]), "compress": pct(t.strip[1]), "denoise": pct(t.strip[3]), "reverb": pct(t.strip[4]), "delay": pct(t.strip[5])})
    } else {
        json!({})
    };
    let lyrics: Vec<_> = s.project.arrangement().map(|arr| {
        arr.timeline.lyrics.iter().filter(|l| !l.text.trim().is_empty()).map(|l| {
            let start = l.start.map(|t| f64::from(t) / tps);
            let end = l.end.map(|t| f64::from(t) / tps);
            json!({"text": l.text, "start": start, "end": end})
        }).collect()
    }).unwrap_or_default();
    let lyric_line = s.project.arrangement().map(|arr| {
        let mut cur = -1i64;
        for (i, l) in arr.timeline.lyrics.iter().filter(|l| !l.text.trim().is_empty()).enumerate() {
            if let Some(st) = l.start {
                if f64::from(st) / tps <= time + 0.05 {
                    cur = i as i64;
                }
            }
        }
        cur
    }).unwrap_or(-1);
    let (lyrics, lyric_line) = if s.live.open {
        let lines = s.live.setlist.songs.get(s.live.current)
            .map(|song| song.lyrics.iter().map(|line| json!({"text":line})).collect::<Vec<_>>())
            .unwrap_or_default();
        (lines, s.live.lyric_line as i64)
    } else {
        (lyrics, lyric_line)
    };
    let armed_track = s.playlist.track;
    let playing = app.transport.playing();
    json!({
        "project": project,
        "bpm": s.tempo,
        "time": time,
        "bars": format!("{bar}.{beat}"),
        "playing": playing && !app.transport.paused(),
        "loop": s.project.playlist_loop.is_some(),
        "count_in": Opt::Precount.on(),
        "metronome": crate::metronome::on(),
        "recording": playing && s.rec.armed,
        "monitor": false,
        "precount": Opt::Precount.on(),
        "punch_in": s.rec.armed,
        "punch_out": false,
        "take": "--",
        "level": 0.0,
        "peak_db": -60.0,
        "clipping": false,
        "tracks": tracks,
        "master": master,
        "master_db": if master > 0.0 { 20.0 * (master / 0.8).log10() } else { -60.0 },
        "selected_track": selected,
        "armed_track": armed_track,
        "vocals": vocals,
        "lyrics": lyrics,
        "lyric_line": lyric_line,
        "lyrics_size": s.remote.lyrics_size,
        "transport_state": if app.transport.paused() { "Paused" } else if playing { "Playing" } else { "Stopped" },
    }).to_string()
}

fn track_index(s: &State, cmd: &os_remote::Command) -> Option<usize> {
    let row = cmd.track.map(usize::from).unwrap_or(usize::from(s.selected_mixer));
    (row < s.project.mixer.len() && row > 0).then_some(row)
}

fn handle(app: &mut App, cmd: os_remote::Command) {
    let name = cmd.cmd.as_str();
    let value = cmd.value.unwrap_or(0.0);
    match name {
        "play" => {
            if !app.transport.playing() {
                app.act(Action::Play);
            }
        }
        "pause" => {
            if app.transport.playing() && !app.transport.paused() {
                app.act(Action::Play);
            }
        }
        "stop" => app.act(Action::Stop),
        "record" => app.act(Action::Record),
        "to_start" => app.act(Action::ToStart),
        "prev_marker" | "next_marker" => {
            let dir = if name == "next_marker" { 1i64 } else { -1i64 };
            let s = &mut app.state;
            let ticks: Vec<u32> = s.project.arrangement().map(|a| a.markers.iter().map(|m| m.position).collect()).unwrap_or_default();
            let pos = f64::from(s.playlist.pos);
            let target = if dir > 0 { ticks.into_iter().filter(|t| f64::from(*t) > pos).min() } else { ticks.into_iter().filter(|t| f64::from(*t) < pos).max() };
            let to = target.unwrap_or(0);
            s.playlist.pos = to;
        }
        "loop" => app.act(Action::Cycle),
        "count_in" => app.act(Action::RecOpt(Opt::Precount)),
        "metronome" => app.act(Action::Metronome),
        "set_bpm" => {
            let bpm = value.clamp(20.0, 999.0);
            app.state.tempo = bpm;
        }
        "record.arm" => {
            if let Some(i) = cmd.track.map(usize::from).filter(|i| *i > 0 && *i < app.state.project.mixer.len()) {
                if crate::mixer::locked(&app.state, i as u16) {
                    say(app, crate::mixer::LOCK_MESSAGE);
                    return;
                }
                let s = &mut app.state;
                s.playlist.track = i.saturating_sub(1) as u16;
                s.selected_mixer = i as u16;
                if let Some(t) = crate::mixer::track_mut(s, i as u16) {
                    t.armed = true;
                }
                if !s.mixer.recording.armed.contains(&(i as u16)) {
                    s.mixer.recording.armed.insert(i as u16);
                }
                s.rec.armed = true;
                crate::mixer::changed(s);
                say(app, format!("Armed track {}", i));
            }
        }
        "record.monitor" => say(app, "Input monitoring is set in AQUILA's Mixer"),
        "record.precount" => app.act(Action::RecOpt(Opt::Precount)),
        "record.punch_in" | "record.punch_out" => say(app, "Punch in/out is set in AQUILA's recording options"),
        "record.keep" => say(app, "Take kept"),
        "record.again" => {
            say(app, "Previous take kept; recording again");
            app.act(Action::Record);
        }
        "record.undo_take" => {
            if let Some(step) = crate::history::undo(&mut app.state) {
                say(app, format!("Undid: {step}"));
            } else {
                say(app, "Nothing to undo");
            }
        }
        "mixer.volume" => {
            if let Some(i) = track_index(&app.state, &cmd) {
                if crate::mixer::locked(&app.state, i as u16) { return; }
                if let Some(t) = crate::mixer::track_mut(&mut app.state, i as u16) {
                    t.volume = Some(value.clamp(0.0, 1.5));
                    crate::mixer::changed(&mut app.state);
                }
            }
        }
        "mixer.pan" => {
            if let Some(i) = track_index(&app.state, &cmd) {
                if crate::mixer::locked(&app.state, i as u16) { return; }
                if let Some(t) = crate::mixer::track_mut(&mut app.state, i as u16) {
                    t.pan = Some(value.clamp(-1.0, 1.0));
                    crate::mixer::changed(&mut app.state);
                }
            }
        }
        "mixer.mute" => {
            if let Some(i) = track_index(&app.state, &cmd) {
                if crate::mixer::locked(&app.state, i as u16) { return; }
                if let Some(t) = crate::mixer::track_mut(&mut app.state, i as u16) {
                    t.enabled = !t.enabled;
                    crate::mixer::changed(&mut app.state);
                }
            }
        }
        "mixer.solo" => {
            if let Some(i) = track_index(&app.state, &cmd) {
                if crate::mixer::locked(&app.state, i as u16) { return; }
                crate::mixer::solo(&mut app.state, i as u16);
            }
        }
        "mixer.arm" => {
            if let Some(i) = track_index(&app.state, &cmd) {
                if crate::mixer::locked(&app.state, i as u16) { return; }
                if let Some(t) = crate::mixer::track_mut(&mut app.state, i as u16) {
                    t.armed = !t.armed;
                    crate::mixer::changed(&mut app.state);
                }
            }
        }
        "mixer.master" => {
            if crate::mixer::locked(&app.state, 0) { return; }
            if let Some(t) = app.state.project.mixer.first_mut() {
                t.volume = Some(value.clamp(0.0, 1.5));
                crate::mixer::changed(&mut app.state);
            }
        }
        "select_track" => {
            let s = &mut app.state;
            let n = s.project.mixer.len().saturating_sub(1).max(1);
            let want = cmd.track.map(usize::from).or_else(|| (value >= 1.0).then_some((usize::from(s.selected_mixer) % n) + 1));
            if let Some(i) = want.filter(|i| *i > 0 && *i < s.project.mixer.len()) {
                s.selected_mixer = i as u16;
                s.playlist.track = i.saturating_sub(1) as u16;
            }
        }
        "vocal.tune" | "vocal.retune" | "vocal.humanize" | "vocal.compress" | "vocal.denoise" | "vocal.reverb" | "vocal.delay" => {
            let raw = ((value.clamp(0.0, 100.0) / 100.0) * 65535.0).round() as u16;
            let row = app.state.selected_mixer;
            if crate::mixer::locked(&app.state, row) { return; }
            if let Some(t) = crate::mixer::track_mut(&mut app.state, row) {
                match name {
                    "vocal.tune" => { t.tune[0] = raw; t.tune_enabled = raw > 0; }
                    "vocal.retune" => t.strip[0] = raw,
                    "vocal.compress" => t.strip[1] = raw,
                    "vocal.humanize" => t.strip[2] = raw,
                    "vocal.denoise" => t.strip[3] = raw,
                    "vocal.reverb" => t.strip[4] = raw,
                    "vocal.delay" => t.strip[5] = raw,
                    _ => {}
                }
                crate::mixer::changed(&mut app.state);
            }
        }
        "vocal.key" => {
            let row = app.state.selected_mixer;
            if crate::mixer::locked(&app.state, row) { return; }
            if let Some(t) = crate::mixer::track_mut(&mut app.state, row) {
                t.tune[1] = value.clamp(0.0, 11.0) as u16;
                crate::mixer::changed(&mut app.state);
            }
        }
        "vocal.scale" => {
            let row = app.state.selected_mixer;
            if crate::mixer::locked(&app.state, row) { return; }
            if let Some(t) = crate::mixer::track_mut(&mut app.state, row) {
                t.tune[2] = value.clamp(0.0, 255.0) as u16;
                crate::mixer::changed(&mut app.state);
            }
        }
        "lyrics.size" => app.state.remote.lyrics_size = value.clamp(0.0, 2.0) as u8,
        _ => return,
    }
    app.state.remote.commands_run = app.state.remote.commands_run.wrapping_add(1);
    app.invalidate();
}

/// Called from `App::tick` on the application thread: drains remote commands and publishes state at a throttled rate.
pub fn tick(app: &mut App) {
    let Some(server) = app.state.remote.server.as_ref() else { return };
    server.live_mode(app.state.live.open);
    let commands = server.poll();
    for cmd in commands {
        if app.state.live.open {
            crate::live_remote::dispatch(app, &cmd);
        } else if !cmd.cmd.starts_with("live.") {
            handle(app, cmd);
        }
    }
    let now = Instant::now();
    let due = app.state.remote.last_publish.map_or(true, |t| now.duration_since(t) >= Duration::from_millis(100));
    if due {
        app.state.remote.last_publish = Some(now);
        let json = snapshot(app);
        if let Some(s) = &app.state.remote.server {
            s.set_state(json);
        }
    }
    let devices_due = app.state.remote.last_devices.map_or(true, |t| now.duration_since(t) >= Duration::from_millis(400));
    if devices_due {
        app.state.remote.last_devices = Some(now);
        let devices = app.state.remote.server.as_ref().map(|s| s.devices()).unwrap_or_default();
        if devices.len() != app.state.remote.devices.len() || devices.iter().zip(&app.state.remote.devices).any(|(a, b)| a.token != b.token || a.permissions != b.permissions) {
            app.state.remote.devices = devices;
            app.invalidate();
        }
        let pending = app.state.remote.server.as_ref().map(|s| s.pending_devices()).unwrap_or_default();
        if pending.len() != app.state.remote.pending.len() || pending.iter().zip(&app.state.remote.pending).any(|(a, b)| a.id != b.id) {
            app.state.remote.pending = pending;
            app.invalidate();
        }
    }
}

/// Restores the saved opt-in state at start and stops the server on exit.
pub fn shutdown(app: &mut App) {
    app.state.remote.server = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_is_off_by_default_and_interfaces_are_local() {
        crate::settings_file::set_flag(ON_KEY, false);
        assert!(!enabled());
        let ifaces = interfaces();
        assert_eq!(ifaces[0], "127.0.0.1");
    }

    #[test]
    fn panel_toggles_and_publishes_state() {
        let mut app = App::new(None);
        app.plugins.effects = crate::plugins::builtin_effects();
        let _ = crate::settings_file::set_flag(ON_KEY, false);
        open(&mut app);
        assert!(app.state.remote.open);
        if app.state.remote.interfaces.is_empty() {
            app.state.remote.interfaces = vec!["127.0.0.1".into()];
            app.state.remote.selected = 0;
        }
        app.state.remote.port = 0;
        act(&mut app, WebAct::Toggle);
        assert!(app.state.remote.server.is_some(), "server started: {:?}", app.state.remote.error);
        tick(&mut app);
        let code = app.state.remote.server.as_ref().unwrap().pairing_code();
        assert_eq!(code.len(), 6);
        let addr = address(&app.state);
        assert!(addr.starts_with("http://"));
        act(&mut app, WebAct::Regenerate);
        assert_ne!(app.state.remote.server.as_ref().unwrap().pairing_code(), code);
        act(&mut app, WebAct::RevokeAll);
        act(&mut app, WebAct::Toggle);
        assert!(app.state.remote.server.is_none());
        assert!(!enabled());
    }

    #[test]
    fn commands_change_the_session_only_through_the_allowlist() {
        let mut app = App::new(None);
        app.plugins.effects = crate::plugins::builtin_effects();
        app.act(Action::Stop);
        handle(&mut app, os_remote::Command { id: "1".into(), cmd: "set_bpm".into(), track: None, value: Some(133.0), text: None });
        assert!((app.state.tempo - 133.0).abs() < 1e-9);
        let before = app.state.project.mixer.get(2).and_then(|t| t.volume).unwrap_or(0.8);
        handle(&mut app, os_remote::Command { id: "2".into(), cmd: "mixer.volume".into(), track: Some(2), value: Some(0.31), text: None });
        assert_eq!(app.state.project.mixer[2].volume, Some(0.31));
        assert_ne!(before, 0.31);
        let enabled_before = app.state.project.mixer[1].enabled;
        handle(&mut app, os_remote::Command { id: "3".into(), cmd: "mixer.mute".into(), track: Some(1), value: None, text: None });
        assert_ne!(app.state.project.mixer[1].enabled, enabled_before);
        let tempo = app.state.tempo;
        handle(&mut app, os_remote::Command { id: "4".into(), cmd: "shell".into(), track: None, value: Some(1.0), text: None });
        assert_eq!(app.state.tempo, tempo);
        // Locked mixer tracks reject remote edits.
        app.state.project.mixer[1].edit_locked = true;
        let vol_locked = app.state.project.mixer[1].volume;
        let en_locked = app.state.project.mixer[1].enabled;
        app.state.selected_mixer = 1;
        handle(&mut app, os_remote::Command { id: "5".into(), cmd: "mixer.volume".into(), track: Some(1), value: Some(0.1), text: None });
        handle(&mut app, os_remote::Command { id: "6".into(), cmd: "mixer.mute".into(), track: Some(1), value: None, text: None });
        handle(&mut app, os_remote::Command { id: "7".into(), cmd: "record.arm".into(), track: Some(1), value: None, text: None });
        handle(&mut app, os_remote::Command { id: "8".into(), cmd: "vocal.tune".into(), track: None, value: Some(50.0), text: None });
        assert_eq!(app.state.project.mixer[1].volume, vol_locked);
        assert_eq!(app.state.project.mixer[1].enabled, en_locked);
        assert!(!app.state.project.mixer[1].armed);
        assert_eq!(app.state.project.mixer[1].tune[0], 0);
    }
    #[test]
    fn pending_device_waits_for_owner_and_starts_with_transport_and_lyrics() {
        use std::io::{Read, Write};
        let mut app = App::new(None);
        app.plugins.effects = crate::plugins::builtin_effects();
        let _ = crate::settings_file::set_flag(ON_KEY, false);
        open(&mut app);
        app.state.remote.interfaces = vec!["127.0.0.1".into()];
        app.state.remote.selected = 0;
        app.state.remote.port = 0;
        act(&mut app, WebAct::Toggle);
        let port = app.state.remote.server.as_ref().unwrap().port();
        let code = app.state.remote.server.as_ref().unwrap().pairing_code();
        let body = format!("{{\"code\":\"{code}\",\"device\":\"Phone\"}}");
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).unwrap();
        assert!(raw.starts_with("HTTP/1.1 202"), "{raw}");
        let payload = raw.split_once("\r\n\r\n").unwrap().1;
        let v: serde_json::Value = serde_json::from_str(payload).unwrap();
        let id = v["request"].as_str().unwrap().to_owned();
        assert!(app.state.remote.devices.is_empty(), "no session before confirmation");
        tick(&mut app);
        assert_eq!(app.state.remote.pending.len(), 1, "the panel lists the waiting device");
        assert_eq!(app.state.remote.pending[0].id, id);
        act(&mut app, WebAct::ConfirmPending(0));
        assert!(app.state.remote.pending.is_empty());
        tick(&mut app);
        assert_eq!(app.state.remote.devices.len(), 1, "confirmed device is connected");
        let mut perms = app.state.remote.devices[0].permissions.clone();
        perms.sort();
        assert_eq!(perms, vec!["lyrics".to_string(), "transport".to_string()], "new device gets transport and lyrics only");
        // The owner allows recording and the mixer in the panel.
        act(&mut app, WebAct::Permission(0, 1));
        act(&mut app, WebAct::Permission(0, 2));
        let perms = &app.state.remote.devices[0].permissions;
        assert!(perms.iter().any(|p| p == "record") && perms.iter().any(|p| p == "mixer"));
        act(&mut app, WebAct::Toggle);
        assert!(app.state.remote.server.is_none());
        assert!(app.state.remote.pending.is_empty());
        assert!(!enabled());
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err(), "server port must close when Remote turns off");
    }

}
