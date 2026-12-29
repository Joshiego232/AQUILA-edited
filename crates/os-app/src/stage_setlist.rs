// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Karaoke setlist drawer: saved `.lmn` songs, own backing tracks/stems or folders, drag-to-reorder,
//! readiness badges, safe save/load (`os_live::Setlist`), and background preload for Next.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use os_live::karaoke::{SongStatus, song_from_paths, song_status, vocal_stem_indices};
use os_live::{Setlist, Song};
use os_ui::{Color, Font, Rect};

use crate::app::{Action, App, State, Ui};
use crate::filedlg::{FileDlg, Mode};
use crate::playlist::{Cmd, PItem, Popup};
use crate::prefs::language::Language;
use crate::stage::Act;
use crate::views::glyphs;

const DEEP_CARD: Color = Color::rgb(0x161224);
const LIGHT: Color = Color::rgb(0xffffff);
const WARM: Color = Color::rgb(0xffc15e);
const MINT: Color = Color::rgb(0x6fe3b4);
const PINK: Color = Color::rgb(0xff6fae);
const ROW_H: f32 = 44.0;
const HEAD_H: f32 = 48.0;
const FOOT_H: f32 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SAct {
    Toggle,
    AddMenu,
    AddProject,
    AddFiles,
    AddFolder,
    Open,
    Save,
    Row(usize),
    Remove(usize),
    Move(usize, usize),
    Next,
    Prepare,
}

/// Background-preloaded data for the single next playable song (keeps memory to current + next song only).
pub(crate) struct PreparedSong {
    pub index: usize,
    pub samples: Vec<(PathBuf, Arc<os_engine::Sample>)>,
    pub project: Option<(PathBuf, os_flp::FlpFile, os_model::Project)>,
    pub lyrics: Option<Vec<os_model::lyrics::Read>>,
    pub bpm: Option<f64>,
    pub key: Option<(u8, u8)>,
    pub vocal_idx: Option<usize>,
    pub vocal_sig: Option<(u64, u64)>,
    pub heard: Option<crate::stage::Heard>,
}

pub(crate) struct PreloadJob {
    pub index: usize,
    rx: mpsc::Receiver<PreparedSong>,
}

#[derive(Default)]
pub(crate) struct SetlistUi {
    pub open: bool,
    pub list: Setlist,
    pub path: Option<PathBuf>,
    pub current: Option<usize>,
    pub drag: Option<(usize, usize)>,
    pub preparing: Option<usize>,
    pub prepare_dir: Option<PathBuf>,
    pub prepare_queue: VecDeque<usize>,
    pub prepare_paused: bool,
    pub message: Option<String>,
    /// Preloaded next song (at most one song held in memory beyond the current one).
    pub prepared: Option<PreparedSong>,
    pub preloading: Option<PreloadJob>,
    /// The decoded audio of the song on the stage: its clips find it here instead of on the disk.
    pub samples: Vec<(PathBuf, Arc<os_engine::Sample>)>,
    /// The open project came from the setlist: nobody is asked about it when the next song takes its place.
    pub holds: bool,
    /// Last painted panel rect for drag hit-testing.
    panel: std::cell::Cell<Rect>,
    /// How far the rows are scrolled.
    scroll: std::cell::Cell<f32>,
}

impl SetlistUi {
    pub fn exists(path: &str) -> bool {
        Path::new(path).exists()
    }

    pub fn status(&self, index: usize) -> SongStatus {
        let Some(song) = self.list.songs.get(index) else { return SongStatus::Missing };
        song_status(song, index, self.preparing, Self::exists)
    }

    pub fn next_playable(&self) -> Option<usize> {
        self.list.next_playable(self.current, Self::exists)
    }

    pub fn move_song(&mut self, from: usize, to: usize) {
        if from >= self.list.songs.len() || to >= self.list.songs.len() || from == to { return; }
        self.prepared = None;
        self.preloading = None;
        self.list.move_song(from, to);
        let moved = |at: usize| {
            if at == from {
                to
            } else if from < at && at <= to {
                at - 1
            } else if to <= at && at < from {
                at + 1
            } else {
                at
            }
        };
        self.current = self.current.map(moved);
        self.preparing = self.preparing.map(moved);
        for at in &mut self.prepare_queue { *at = moved(*at); }
    }

    pub fn remove_song(&mut self, index: usize) {
        if index >= self.list.songs.len() { return; }
        self.prepared = None;
        self.preloading = None;
        self.list.songs.remove(index);
        self.prepare_queue.retain(|&at| at != index);
        for at in &mut self.prepare_queue { if *at > index { *at -= 1; } }
        self.current = match self.current {
            Some(cur) if cur == index => None,
            Some(cur) if cur > index => Some(cur - 1),
            other => other,
        };
        if self.preparing == Some(index) {
            self.preparing = None;
        } else if let Some(p) = self.preparing && p > index {
            self.preparing = Some(p - 1);
        }
    }

    pub fn add_paths(&mut self, paths: &[PathBuf]) -> Option<String> {
        if paths.iter().any(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))) && paths.len() == 1 {
            return Some("Save the project as .lmn first (zip archives unpack a new folder each time)".into());
        }
        let Some(song) = song_from_paths(paths) else {
            return Some("No audio or .lmn project found".into());
        };
        self.list.songs.push(song);
        self.list.check_assets(Self::exists);
        self.scroll.set(f32::MAX);
        None
    }

    /// The row of `index` is in the drawer the next time it is open.
    pub fn reveal(&self, index: usize) { self.scroll.set((index as f32 - 2.0).max(0.0) * ROW_H); }

    pub fn row_at(&self, _x: f32, y: f32) -> Option<usize> {
        let panel = self.panel.get();
        if self.list.songs.is_empty() || panel.h <= 0.0 { return None; }
        let top = panel.y + HEAD_H;
        let idx = ((y - top + self.scroll.get()) / ROW_H).floor() as isize;
        if idx < 0 { return Some(0); }
        let idx = (idx as usize).min(self.list.songs.len().saturating_sub(1));
        Some(idx)
    }

    /// Polls any background preload and starts preloading the next playable song if needed.
    pub fn tick_preload(&mut self) {
        if let Some(job) = &self.preloading {
            if let Ok(done) = job.rx.try_recv() {
                let wanted = self.next_playable();
                self.preloading = None;
                if wanted == Some(done.index) {
                    self.prepared = Some(done);
                }
            }
        }
        let Some(next_idx) = self.next_playable() else {
            self.prepared = None;
            self.preloading = None;
            return;
        };
        if self.prepared.as_ref().is_some_and(|p| p.index == next_idx)
            || self.preloading.as_ref().is_some_and(|j| j.index == next_idx)
        {
            return;
        }
        self.prepared = None;
        let Some(song) = self.list.songs.get(next_idx).cloned() else { return };
        let (tx, rx) = mpsc::channel();
        self.preloading = Some(PreloadJob { index: next_idx, rx });
        let _ = std::thread::Builder::new().name("karaoke preload".into()).spawn(move || {
            let _ = tx.send(preload_song(next_idx, song));
        });
    }

    pub fn take_prepared(&mut self, index: usize) -> Option<PreparedSong> {
        if self.prepared.as_ref().is_some_and(|p| p.index == index) {
            self.prepared.take()
        } else {
            None
        }
    }

    /// Queues all songs that still need separation/preparation into `dir` (chosen once).
    pub fn start_prepare(&mut self, dir: PathBuf) -> usize {
        self.prepare_dir = Some(dir);
        self.prepare_queue.clear();
        self.prepare_paused = false;
        for i in 0..self.list.songs.len() {
            if self.status(i) == SongStatus::NeedsPrepare {
                self.prepare_queue.push_back(i);
            }
        }
        self.prepare_queue.len()
    }

    /// Returns the next song index to prepare when idle; pauses automatically while singing.
    pub fn next_to_prepare(&mut self, singing: bool) -> Option<usize> {
        if singing {
            self.prepare_paused = !self.prepare_queue.is_empty() || self.preparing.is_some();
            return None;
        }
        self.prepare_paused = false;
        if self.preparing.is_some() { return None; }
        while let Some(idx) = self.prepare_queue.pop_front() {
            if self.status(idx) == SongStatus::NeedsPrepare {
                self.preparing = Some(idx);
                return Some(idx);
            }
        }
        None
    }

    /// Re-queues an interrupted song at the front so preparation resumes after singing stops.
    pub fn requeue_prepare(&mut self, index: usize) {
        self.preparing = None;
        if !self.prepare_queue.contains(&index) {
            self.prepare_queue.push_front(index);
        }
        self.prepare_paused = true;
    }

    /// Marks `index` as prepared and links the saved `.lmn` project path.
    pub fn finish_prepared(&mut self, index: usize, project_path: PathBuf) {
        if let Some(song) = self.list.songs.get_mut(index) {
            song.project = Some(project_path.to_string_lossy().into_owned());
            song.missing_assets.clear();
        }
        if self.preparing == Some(index) { self.preparing = None; }
        if self.prepared.as_ref().is_some_and(|p| p.index == index) { self.prepared = None; }
        if self.preloading.as_ref().is_some_and(|j| j.index == index) { self.preloading = None; }
    }
}

/// Unique `.lmn` path inside `dir` for `title` (preserves accents, strips illegal filename chars, never overwrites).
pub(crate) fn safe_project_path(dir: &Path, title: &str) -> PathBuf {
    let cleaned: String = title.chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '-' } else { c })
        .collect();
    let stem = cleaned.trim().trim_end_matches(['.', ' ']);
    let stem = if stem.is_empty() { "Song" } else { stem };
    let first = dir.join(format!("{stem}.lmn"));
    if !first.exists() { return first; }
    let mut n = 2u32;
    loop {
        let candidate = dir.join(format!("{stem} ({n}).lmn"));
        if !candidate.exists() { return candidate; }
        n += 1;
    }
}

fn preload_song(index: usize, song: Song) -> PreparedSong {
    let mut out = PreparedSong {
        index,
        samples: Vec::new(),
        project: None,
        lyrics: None,
        bpm: None,
        key: None,
        vocal_idx: None,
        vocal_sig: None,
        heard: None,
    };
    if let Some(proj_path) = song.project.as_deref() {
        let p = PathBuf::from(proj_path);
        if let Ok((file, project, _)) = os_session::project_io::read(&p) {
            for ch in &project.channels {
                if let Some(sp) = &ch.sample_path {
                    let sp_path = PathBuf::from(sp);
                    if let Ok(sample) = os_engine::sample::load_shared(&sp_path) {
                        out.samples.push((sp_path, sample));
                    }
                }
            }
            out.project = Some((p, file, project));
        }
        return out;
    }
    let audio_paths: Vec<PathBuf> = if let Some(b) = &song.backing_track {
        vec![PathBuf::from(b)]
    } else {
        song.stems.iter().map(PathBuf::from).collect()
    };
    let mut mix_rate = 0u32;
    let mut mix_l = Vec::<f32>::new();
    let mut mix_r = Vec::<f32>::new();
    for path in &audio_paths {
        if let Ok(sample) = os_engine::sample::load_shared(path) {
            let rate = sample.rate.max(1);
            if mix_rate == 0 { mix_rate = rate; }
            let cap = (u64::from(mix_rate) * 90) as usize;
            let mapped = ((sample.frames() as f64 * f64::from(mix_rate) / f64::from(rate)) as usize).min(cap);
            if mix_l.len() < mapped {
                mix_l.resize(mapped, 0.0);
                mix_r.resize(mapped, 0.0);
            }
            let ratio = f64::from(rate) / f64::from(mix_rate);
            for i in 0..mapped {
                let si = ((i as f64 * ratio) as usize).min(sample.frames().saturating_sub(1));
                mix_l[i] += sample.left[si];
                mix_r[i] += sample.right[si];
            }
            out.samples.push((path.clone(), sample));
        }
    }
    if mix_rate > 0 && !mix_l.is_empty() {
        let facts = crate::new_tracks::detect_song_facts_lr(&mix_l, &mix_r, mix_rate);
        out.bpm = facts.bpm.filter(|b| b.is_finite() && (30.0..=300.0).contains(b));
        out.key = facts.key.map(|(root, mode, _)| (root, if mode == 2 { 73u8 } else { 67u8 }));
    }
    if let Some(lp) = &song.lyrics_file {
        if let Ok(bytes) = std::fs::read(lp) {
            out.lyrics = Some(os_model::lyrics::read(&String::from_utf8_lossy(&bytes)));
        }
    }
    if audio_paths.len() > 1 {
        let hits = vocal_stem_indices(&audio_paths);
        if hits.len() == 1 {
            let idx = hits[0];
            out.vocal_idx = Some(idx);
            let vp = &audio_paths[idx];
            out.vocal_sig = crate::stage::vocal_sig(vp);
            if let Some((_, sample)) = out.samples.iter().find(|(p, _)| p == vp) {
                out.heard = Some(crate::stage::hear(&sample.left, &sample.right, sample.rate));
            }
        }
    }
    out
}

pub(crate) fn act(app: &mut App, a: SAct) {
    match a {
        SAct::Toggle => {
            if let Some(stage) = app.state.stage.as_deref_mut() {
                stage.setlist.open = !stage.setlist.open;
                if stage.setlist.open { stage.setlist.list.check_assets(SetlistUi::exists); }
            }
        }
        SAct::AddMenu => {
            let at = app.hits.iter().rev()
                .find(|h| h.action == Action::Stage(Act::Setlist(SAct::AddMenu)))
                .map_or((36.0, 200.0), |h| (h.rect.x, h.rect.bottom() + 4.0));
            let items = vec![
                PItem::new("Saved song (.lmn)...", Cmd::Press(Box::new(Action::Stage(Act::Setlist(SAct::AddProject))))),
                PItem::new("My own files...", Cmd::Press(Box::new(Action::Stage(Act::Setlist(SAct::AddFiles))))),
                PItem::new("Folder...", Cmd::Press(Box::new(Action::Stage(Act::Setlist(SAct::AddFolder))))),
            ];
            app.state.playlist.popup = Some(Popup { x: at.0, y: at.1, items, sub: None, scroll: [0; 2], cascade: Vec::new() });
        }
        SAct::AddProject => {
            app.file_dialog(
                FileDlg::new(Mode::Open, "Add saved song", "karaoke-setlist-project", crate::dialog::Then::StageSetlistAddProject)
                    .filter("AQUILA project", &["lmn"]),
            );
        }
        SAct::AddFiles => {
            app.file_dialog(
                FileDlg::new(Mode::Open, "My own files", "karaoke-setlist-files", crate::dialog::Then::StageSetlistAddFiles)
                    .filter("Audio and words", &["wav", "aif", "aiff", "flac", "mp3", "ogg", "m4a", "lrc", "txt"])
                    .multi(),
            );
        }
        SAct::AddFolder => {
            app.file_dialog(
                FileDlg::new(Mode::Folder, "Add folder", "karaoke-setlist-folder", crate::dialog::Then::StageSetlistAddFolder),
            );
        }
        SAct::Open => {
            app.file_dialog(
                FileDlg::new(Mode::Open, "Open setlist", "karaoke-setlist", crate::dialog::Then::StageSetlistOpen)
                    .filter("Setlist", &["aqlset"]),
            );
        }
        SAct::Save => {
            let name = {
                let raw = app.state.stage.as_ref().map(|s| s.setlist.list.name.as_str()).unwrap_or("");
                if raw.trim().is_empty() { "karaoke.aqlset".to_owned() }
                else if raw.to_ascii_lowercase().ends_with(".aqlset") { raw.to_owned() }
                else { format!("{}.aqlset", raw.trim()) }
            };
            // FileDlg in Save mode confirms replacement with "No" focused when the file already exists.
            app.file_dialog(
                FileDlg::new(Mode::Save, "Save setlist", "karaoke-setlist", crate::dialog::Then::StageSetlistSave)
                    .filter("Setlist", &["aqlset"])
                    .name(&name),
            );
        }
        SAct::Row(i) => {
            if let Some(stage) = app.state.stage.as_deref_mut() {
                if stage.setlist.drag.is_none() && i < stage.setlist.list.songs.len() {
                    crate::stage::select_setlist_song(app, i);
                }
            }
        }
        SAct::Remove(i) => {
            if let Some(stage) = app.state.stage.as_deref_mut() {
                stage.setlist.remove_song(i);
            }
        }
        SAct::Move(from, to) => {
            if let Some(stage) = app.state.stage.as_deref_mut() {
                stage.setlist.move_song(from, to);
            }
        }
        SAct::Next => crate::stage::next_setlist_song(app),
        SAct::Prepare => crate::stage::prepare_setlist(app),
    }
    app.invalidate();
}

pub(crate) fn add_paths(app: &mut App, paths: &[PathBuf]) {
    let err = app.state.stage.as_deref_mut().and_then(|stage| stage.setlist.add_paths(paths));
    if let Some(msg) = err {
        app.state.message = Some(msg);
    }
    app.invalidate();
}

pub(crate) fn save_to(app: &mut App, mut path: PathBuf) {
    if path.extension().is_none() { path.set_extension("aqlset"); }
    let Some(stage) = app.state.stage.as_deref_mut() else { return };
    if stage.setlist.list.name.trim().is_empty() {
        stage.setlist.list.name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Setlist".into());
    }
    let text = stage.setlist.list.save();
    let res = path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| crate::replace_file::replace(&path, text.as_bytes()));
    match res {
        Ok(()) => {
            stage.setlist.path = Some(path.clone());
            app.state.message = Some(format!("Setlist saved to {}", path.display()));
        }
        Err(e) => app.state.message = Some(format!("Could not save setlist: {e}")),
    }
    app.invalidate();
}

pub(crate) fn load_from(app: &mut App, path: PathBuf) {
    match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Setlist::load(&t)) {
        Ok(mut sl) => {
            sl.check_assets(SetlistUi::exists);
            if let Some(stage) = app.state.stage.as_deref_mut() {
                stage.setlist.list = sl;
                stage.setlist.path = Some(path);
                stage.setlist.current = None;
                stage.setlist.prepared = None;
                stage.setlist.preloading = None;
                stage.setlist.open = true;
            }
            app.state.message = Some("Setlist loaded".into());
        }
        Err(e) => app.state.message = Some(format!("Could not load setlist: {e}")),
    }
    app.invalidate();
}

/// The wheel over the open drawer scrolls its rows.
pub(crate) fn wheel(app: &mut App, dy: f32) -> bool {
    let (x, y) = app.mouse;
    let Some(stage) = app.state.stage.as_deref().filter(|stage| stage.setlist.open && stage.setlist.panel.get().contains(x, y)) else { return false };
    if app.modal_open() || app.state.playlist.popup.is_some() { return false; }
    stage.setlist.scroll.set(stage.setlist.scroll.get() - dy * ROW_H);
    app.invalidate();
    true
}

pub(crate) fn drag_start(app: &mut App, i: usize) {
    if let Some(stage) = app.state.stage.as_deref_mut() {
        if i < stage.setlist.list.songs.len() {
            stage.setlist.drag = Some((i, i));
        }
    }
}

pub(crate) fn drag_move(app: &mut App, x: f32, y: f32) -> bool {
    let Some(stage) = app.state.stage.as_deref_mut() else { return false };
    let Some((from, cur)) = stage.setlist.drag else { return false };
    if let Some(target) = stage.setlist.row_at(x, y) && target != cur {
        stage.setlist.drag = Some((from, target));
        return true;
    }
    false
}

pub(crate) fn drag_end(app: &mut App) -> bool {
    let Some(stage) = app.state.stage.as_deref_mut() else { return false };
    let Some((from, to)) = stage.setlist.drag.take() else { return false };
    if from != to {
        stage.setlist.move_song(from, to);
    } else if from < stage.setlist.list.songs.len() {
        crate::stage::select_setlist_song(app, from);
    }
    app.invalidate();
    true
}

pub(crate) fn paint(ui: &mut Ui, _s: &State, setlist: &SetlistUi, top_y: f32, w: f32, h: f32) {
    let language = Language::current();
    let pw = 360.0f32.min(w - 40.0);
    let ph = (h - crate::stage::FOOT - top_y - 58.0).clamp(180.0, 560.0);
    let panel = Rect::new(20.0, top_y + 44.0, pw, ph);
    setlist.panel.set(panel);
    ui.hit(panel, Action::Swallow, "");
    ui.c.fill_rrect(panel, 16.0, DEEP_CARD.with_alpha(242));
    ui.c.stroke_rrect(panel, 16.0, 1.0, LIGHT.with_alpha(38));

    // Header.
    ui.c.text_mid(Font::new(16).bold(), panel.x + 16.0, panel.y + 24.0, LIGHT, language.text("Setlist"));
    let close = Rect::new(panel.right() - 36.0, panel.y + 10.0, 28.0, 28.0);
    let hot = ui.hit(close, Action::Stage(Act::Setlist(SAct::Toggle)), language.text("Close"));
    if hot { ui.c.fill_circle(close.cx(), close.cy(), 13.0, LIGHT.with_alpha(32)); }
    glyphs::draw(ui, &glyphs::CLOSE, close, 12.0, LIGHT);

    // Rows.
    let list_top = panel.y + HEAD_H;
    let list_h = (panel.h - HEAD_H - FOOT_H).max(ROW_H);
    let seen = Rect::new(panel.x, list_top, panel.w, list_h);
    let most = (setlist.list.songs.len() as f32 * ROW_H - list_h).max(0.0);
    setlist.scroll.set(setlist.scroll.get().clamp(0.0, most));
    ui.c.push_clip(seen);
    if setlist.list.songs.is_empty() {
        ui.c.text_center(Font::new(13), Rect::new(panel.x + 16.0, list_top + 12.0, panel.w - 32.0, 28.0), LIGHT.with_alpha(140), language.text("Add saved songs, own files or folders"));
    }
    for (i, song) in setlist.list.songs.iter().enumerate() {
        let ry = list_top + i as f32 * ROW_H - setlist.scroll.get();
        if ry + ROW_H <= list_top || ry >= list_top + list_h { continue; }
        let row = Rect::new(panel.x + 8.0, ry + 2.0, panel.w - 16.0, ROW_H - 4.0);
        let active = setlist.current == Some(i);
        let hovered_drag = setlist.drag.is_some_and(|(_, to)| to == i);
        let hot = ui.hit(row.intersect(&seen), Action::Stage(Act::Setlist(SAct::Row(i))), song.title.clone());
        let alpha = if active { 48 } else if hovered_drag { 38 } else if hot { 24 } else { 0 };
        if alpha > 0 { ui.c.fill_rrect(row, 10.0, LIGHT.with_alpha(alpha)); }
        let status = setlist.status(i);
        let dot_color = match status {
            SongStatus::Ready => MINT,
            SongStatus::Preparing => WARM,
            SongStatus::Missing => PINK,
            SongStatus::NeedsPrepare => LIGHT.with_alpha(120),
        };
        ui.c.fill_circle(row.x + 14.0, row.cy(), 5.0, dot_color);
        let label = ui.c.shorten(Font::new(14), &song.title, row.w - 92.0).into_owned();
        ui.c.text_mid(Font::new(14), row.x + 28.0, row.cy(), if status == SongStatus::Missing { PINK } else { LIGHT }, &label);
        if song.transpose != 0 {
            let tr = if song.transpose > 0 { format!("+{}", song.transpose) } else { song.transpose.to_string() };
            ui.c.text_mid(Font::new(12).bold(), row.right() - 62.0, row.cy(), WARM, &tr);
        }
        let rm = Rect::new(row.right() - 30.0, row.cy() - 12.0, 24.0, 24.0);
        let rm_hot = ui.hit(rm.intersect(&seen), Action::Stage(Act::Setlist(SAct::Remove(i))), language.text("Remove"));
        if rm_hot { ui.c.fill_circle(rm.cx(), rm.cy(), 11.0, LIGHT.with_alpha(30)); }
        glyphs::draw(ui, &glyphs::CLOSE, rm, 10.0, LIGHT.with_alpha(170));
    }
    ui.c.pop_clip();
    if most > 0.0 {
        let long = (list_h * list_h / (list_h + most)).max(24.0);
        ui.c.fill_rrect(Rect::new(panel.right() - 6.0, list_top + (list_h - long) * setlist.scroll.get() / most, 3.0, long), 1.5, LIGHT.with_alpha(70));
    }

    // Footer buttons.
    let fy = panel.bottom() - FOOT_H + 8.0;
    let bw = (panel.w - 40.0) / 4.0;
    for (k, (act, label)) in [
        (SAct::AddMenu, "Add"),
        (SAct::Open, "Open..."),
        (SAct::Save, "Save..."),
        (SAct::Prepare, "Prepare"),
    ].into_iter().enumerate() {
        let br = Rect::new(panel.x + 8.0 + k as f32 * (bw + 8.0), fy, bw, 30.0);
        let hot = ui.hit(br, Action::Stage(Act::Setlist(act)), language.text(label));
        ui.c.fill_rrect(br, 15.0, LIGHT.with_alpha(if hot { 44 } else { 22 }));
        ui.c.text_center(Font::new(12).bold(), br, LIGHT, language.text(label));
    }
}

/// Helper used by tests to inspect song statuses.
#[cfg(test)]
pub(crate) fn dummy_song(title: &str, path: &Path) -> Song {
    Song { title: title.into(), project: Some(path.to_string_lossy().into_owned()), ..Default::default() }
}
