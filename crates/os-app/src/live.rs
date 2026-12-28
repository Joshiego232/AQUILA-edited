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
        LAct::MuteMaster => crate::live_safety::switch().mute_master(),
        LAct::MuteMics => crate::live_safety::switch().mute_mics(),
        LAct::MuteBacking => crate::live_safety::switch().mute_backing(),
        LAct::Restore => crate::live_safety::switch().restore(),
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
}
