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
    pub page: usize,
    pub notch_hz: u16,
    pub pad: usize,
    pub backing: Option<String>,
    pub current: usize,
    pub song_pos: f64,
    pub soundboard: Soundboard,
    pub lyric_line: usize,
    pub files: Option<usize>,
    pub message: String,
}
impl Default for LiveUi {
    fn default() -> Self {
        let setlist = Setlist::default();
        Self {
            open: false, fullscreen: false, page:0, notch_hz:1000, pad:0, backing:None, setlist, current: 0, song_pos: 0.0,
            soundboard: Soundboard::with_banks(2), lyric_line: 0,
            files: None,
            message: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LAct {
    Page(usize), MuteMaster, MuteMics, MuteBacking, Restore,
    Mic(crate::live_mics::MicAct),
    Feedback(crate::live_feedback::FeedbackAct),
    Pad(crate::live_pads::PadAct),
    Remote(crate::live_remote::RemoteAct),
    Open, Close, Fullscreen, Next, Prev, LyricNext, LyricPrev, SaveSetlist, LoadSetlist,
}

pub fn open(app: &mut App) {
    let r = &mut app.state.live;
    r.open = true;
    r.message.clear();

}

fn setlist_path(app: &App) -> std::path::PathBuf {
    crate::data_folder::folder(&app.state).unwrap_or_else(|| crate::track_rec::folder(&app.state)).join("Setlists").join("live.aqlset")
}

pub fn act(app: &mut App, a: LAct) {
    match a {
        LAct::Open => open(app),
        LAct::Close => {
            crate::live_pads::release(app);
            app.state.live.open = false;
        }
        LAct::Fullscreen => app.state.live.fullscreen = !app.state.live.fullscreen,
        LAct::Page(page) => app.state.live.page = page.min(4),
        LAct::Mic(a) => crate::live_mics::act(app,a),
        LAct::Feedback(a) => crate::live_feedback::act(app,a),
        LAct::Pad(a) => crate::live_pads::act(app,a),
        LAct::Remote(a) => crate::live_remote::act(app,a),
        LAct::MuteMaster => { crate::live_safety::switch().mute_master(); app.invalidate(); }
        LAct::MuteMics => { crate::live_safety::switch().mute_mics(); app.invalidate(); }
        LAct::MuteBacking => { crate::live_safety::switch().mute_backing(); app.invalidate(); }
        LAct::Restore => { crate::live_safety::switch().restore(); app.invalidate(); }
        LAct::Next | LAct::Prev => {
            let current=app.state.live.current;
            let index=if a==LAct::Next {current.checked_add(1)} else {current.checked_sub(1)};
            if let Some(index)=index.filter(|i|*i<app.state.live.setlist.songs.len()){
                crate::live_pads::song(app,index);
            }
        }
        LAct::LyricNext => { let r = &mut app.state.live; let n = r.setlist.songs.get(r.current).map(|s| s.lyrics.len()).unwrap_or(0); r.lyric_line = (r.lyric_line + 1).min(n.saturating_sub(1)); }
        LAct::LyricPrev => { let r = &mut app.state.live; r.lyric_line = r.lyric_line.saturating_sub(1); }
        LAct::SaveSetlist => {
            let path = setlist_path(app);
            let text = app.state.live.setlist.save();
            let res = std::fs::create_dir_all(path.parent().unwrap()).and_then(|_| std::fs::write(&path, text));
            app.state.live.message = match res { Ok(()) => format!("Setlist saved to {}.", path.display()), Err(e) => format!("Could not save setlist: {e}") };
        }
        LAct::LoadSetlist => {
            let path = setlist_path(app);
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Setlist::load(&t)) {
                Ok(sl) => { crate::live_pads::invalidate_setlist(app); let r = &mut app.state.live; r.setlist = sl; r.current = 0; r.song_pos = 0.0; r.message = format!("Setlist loaded: {} songs, total {}.", r.setlist.songs.len(), show_time(r.setlist.total_secs())); }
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
        assert!(crate::live_mics::tracks(&app.state).len() >= 4);
        act(&mut app, LAct::Fullscreen); assert!(app.state.live.fullscreen);
        act(&mut app, LAct::Next); assert_eq!(app.state.live.current, 0);
        act(&mut app, LAct::LyricNext); assert_eq!(app.state.live.lyric_line, 0);
        act(&mut app, LAct::Close); assert!(!app.state.live.open);
    }

    #[test] fn expansion_panel_shots() {
        let Ok(dir) = std::env::var("AQUILA_SHOTS") else { return };
        std::fs::create_dir_all(&dir).unwrap();
        let save = |c: &os_ui::Canvas, name: &str| {
            c.pixmap.save_png(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
        };
        for (w, h) in [(1440u32, 900u32), (1024, 640)] {
            let mut app = App::new(None);
            *app.state.project = crate::app::test_project();
            app.set_design(os_theme::design::Design::Lemon, false);
            app.state.selected_mixer = 1;
            app.state.mixer.recording.inputs.insert(1, crate::capture::Input {
                device: "Studio Interface".into(), asio: false, first: 0, stereo: false,
            });
            app.state.live.setlist.songs.push(Song {
                title: "Opening song".into(),
                duration_secs: 215.0,
                lyrics: vec!["First line on stage".into(), "Second line waiting".into(), "Third line after".into()],
                ..Default::default()
            });
            let mut c = os_ui::Canvas::new(w, h, 1.0).unwrap();
            let tag = format!("{w}x{h}");

            // Memory
            app.state.memory.open = true;
            app.paint(&mut c, None); save(&c, &format!("memory-{tag}"));
            app.state.memory.open = false;

            // Remote (panel off and on with real pairing server on loopback)
            app.state.remote.open = true;
            if let Ok(srv) = os_remote::start("127.0.0.1", 0) {
                app.state.remote.port = srv.port();
                app.state.remote.interfaces = vec!["127.0.0.1".into()];
                app.state.remote.selected = 0;
                app.state.remote.server = Some(srv);
            }
            app.paint(&mut c, None); save(&c, &format!("remote-{tag}"));
            app.state.remote.server = None;
            app.state.remote.open = false;

            // Release (Overview, Deliverables, Metadata)
            app.state.release.open = true;
            for (tab, label) in [(0, "overview"), (3, "deliverables"), (4, "metadata"), (7, "package")] {
                app.state.release.tab = tab;
                app.paint(&mut c, None); save(&c, &format!("release-{label}-{tag}"));
            }
            app.state.release.open = false;

            // Vocal Studio (Workspace, Smart Comp, Presets)
            app.state.vocal_studio.open = true;
            for (tab, label) in [(0, "workspace"), (1, "smartcomp"), (8, "presets")] {
                app.state.vocal_studio.tab = tab;
                app.paint(&mut c, None); save(&c, &format!("vocal-{label}-{tag}"));
            }
            app.state.vocal_studio.open = false;

            // Live (all 5 tabs)
            app.state.live.open = true;
            for (page, label) in [(0, "pads"), (1, "mics"), (2, "feedback"), (3, "lyrics"), (4, "remote")] {
                app.state.live.page = page;
                app.paint(&mut c, None); save(&c, &format!("live-{label}-{tag}"));
            }
            app.state.live.open = false;
        }
    }
}
