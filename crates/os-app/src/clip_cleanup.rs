// Copyright (C) 2026 Michael Lane
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Playlist -> Tesla -> same clip. Return links are session-local and one-use.
use crate::{
    app::{App, State},
    playlist as pl,
};
use os_model::{Channel, Clip, ClipSource};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering, mpsc, Arc},
};
use tesla::{cleanup_link::Tool, editor::ToolCmd};
struct Target {
    index: usize,
    clip: Clip,
    unique: bool,
    clips: Vec<Clip>,
    channel: Channel,
    arrangement: usize,
    path: String,
    stamp: (u64, Option<std::time::SystemTime>),
}
fn without_id(mut clip: Clip) -> Clip {
    clip.id = os_model::Id::NONE;
    clip.set_id(0);
    clip
}
fn window_peak(sample: &tesla::sample::Sample, window: (f64, f64)) -> f32 {
    let frames = sample.frames();
    let frame = |ms: f64| (ms * f64::from(sample.rate) / 1000.0).clamp(0.0, frames as f64) as usize;
    let (start, end) = (frame(window.0), frame(window.1));
    if end <= start {
        return 0.0;
    }
    sample.ch.iter().flat_map(|ch| &ch[start..end]).fold(0.0f32, |m, v| m.max(v.abs()))
}
impl Target {
    fn new(s: &State, index: usize, channel: Channel, path: String, stamp: (u64, Option<std::time::SystemTime>)) -> Self {
        let clips = pl::clips(s).to_vec();
        let clip = clips[index].clone();
        let key = without_id(clip.clone());
        let unique = clips.iter().enumerate().all(|(i, c)| i == index || without_id(c.clone()) != key);
        Self { index, clip, unique, clips, channel, arrangement: s.project.arrangement_index(), path, stamp }
    }
    fn locate(&self, s: &State) -> Option<usize> {
        if s.project.arrangement_index() != self.arrangement
            || s.project.channels.iter().find(|c| c.index == self.channel.index) != Some(&self.channel)
            || std::fs::metadata(&self.path).ok().map(|m| (m.len(), m.modified().ok())) != Some(self.stamp)
        {
            return None;
        }
        let clips = pl::clips(s);
        if !self.unique {
            let same = clips.len() == self.clips.len()
                && clips.iter().zip(&self.clips).all(|(a, b)| without_id(a.clone()) == without_id(b.clone()));
            return same.then_some(self.index);
        }
        let key = without_id(self.clip.clone());
        if clips.get(self.index).is_some_and(|c| without_id(c.clone()) == key) {
            return Some(self.index);
        }
        let mut matches = clips.iter().enumerate().filter(|(_, c)| without_id((*c).clone()) == key).map(|(i, _)| i);
        let found = matches.next()?;
        matches.next().is_none().then_some(found)
    }
    fn current(&self, s: &State) -> bool {
        self.locate(s).is_some()
    }
}
pub struct Session {
    target: Target,
    link: Arc<tesla::cleanup_link::Session>,
    id: u64,
    loading: Option<mpsc::Receiver<Result<tesla::sample::Sample, String>>>,
    writing: Option<mpsc::Receiver<Result<PathBuf, String>>>,
    shape: Option<(u32, usize)>,
    /// The loaded clip window's peak, and that of what came back.
    peaks: (f32, f32),
    /// The Tesla slot opened for this repair, if any.
    slot: Option<os_model::Id>,
    /// Whether Tesla has taken its clone of `link` yet (drops below 2 mean the slot was removed).
    seen_linked: bool,
    /// Whether Tesla's editor window was seen open after linking.
    seen_window: bool,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.link.active.store(false, Ordering::Release);
        if self.link.pending.load(Ordering::Acquire) {
            self.link
                .finish("The project or return session closed. Original clip preserved.");
        }
    }
}
pub fn request(app: &mut App, index: usize) {
    open(app, index, None);
}

/// What a clip can be sent to Tesla for besides Repair: only the function search lists them (`command_search`).
pub const TOOLS: [(&str, Tool); 7] = [
    ("Declip in Tesla...", Tool::Declip),
    ("Declick in Tesla...", Tool::Declick),
    ("Isolate vocals in Tesla...", Tool::Menu(ToolCmd::VocalIsolate)),
    ("Equalize in Tesla...", Tool::Menu(ToolCmd::Equalize)),
    ("Blur in Tesla...", Tool::Menu(ToolCmd::Blur)),
    ("Convolution reverb in Tesla...", Tool::Menu(ToolCmd::Reverb)),
    ("Time stretch / pitch shift in Tesla...", Tool::Menu(ToolCmd::Stretch)),
];

/// Opens clip `index` in Tesla at `tool`.
pub fn request_tool(app: &mut App, index: usize, tool: Tool) {
    open(app, index, Some(tool));
}

fn open(app: &mut App, index: usize, tool: Option<Tool>) {
    let result = (|| -> Result<Session, String> {
        if !crate::workspace_visibility::shown(tesla::repair::VISIBILITY) {
            return Err("Turn on Repair in Settings > Visibility.".into());
        }
        let clip = pl::clips(&app.state)
            .get(index)
            .ok_or("Choose an audio clip first")?.clone();
        let ClipSource::Channel(id) = clip.source else {
            return Err("Choose an audio clip first".into());
        };
        let channel = app
            .state
            .project
            .channels
            .iter()
            .find(|c| c.index == id && c.kind == os_model::ChannelKind::AudioClip)
            .ok_or("Choose an audio clip first")?
            .clone();
        if crate::ara::is(&channel) {
            return Err("Render the ARA edits to an audio clip before repairing it.".into());
        }
        if crate::mixer::locked(&app.state, channel.mixer_track) {
            return Err("Unlock this clip's Mixer channel before repairing it.".into());
        }
        if app.clip_cleanups.iter().filter(|s| !s.link.applied.load(Ordering::Acquire)).count() >= 8 {
            return Err(
                "Apply a repair or remove an unused Tesla instance before opening another.".into(),
            );
        }
        let path = crate::plugins::resolve_sample(
            channel
                .sample_path
                .as_deref()
                .ok_or("This clip has no audio file")?,
        );
        let metadata = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if metadata.len() > 1_000_000_000 {
            return Err("This audio file is too large to repair.".into());
        }
        let target = Target::new(
            &app.state,
            index,
            channel,
            path.clone(),
            (metadata.len(), metadata.modified().ok()),
        );
        let (id, link) = tesla::cleanup_link::create();
        *link.tool.lock().unwrap() = tool;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| tesla::editor::load_file(&path))
                .unwrap_or_else(|_| Err("Could not load this clip's audio.".into()));
            let _ = tx.send(result);
        });
        Ok(Session {
            target,
            link,
            id,
            loading: Some(rx),
            writing: None,
            shape: None,
            peaks: (0.0, 0.0),
            slot: None,
            seen_linked: false,
            seen_window: false,
        })
    })();
    match result {
        Ok(session) => {
            app.clip_cleanups.push(session);
            app.state.message = Some("Opening the clip in Tesla…".into());
        }
        Err(e) => app.state.message = Some(e),
    }
    app.invalidate();
}
/// Has the clip play the file `path`, and tells what it was turned down by. `peaks`: its window's before, and after.
fn apply(s: &mut State, target: &Target, path: &std::path::Path, peaks: (f32, f32)) -> Result<f32, String> {
    apply_with_state(s, target, path, peaks, None)
}
fn apply_with_state(
    s: &mut State,
    target: &Target,
    path: &std::path::Path,
    peaks: (f32, f32),
    live_sampler: Option<&[u8]>,
) -> Result<f32, String> {
    let Some(index) = target.locate(s) else {
        return Err(
            "The Playlist or source changed. Open Repair from the clip again; nothing was replaced."
                .into(),
        );
    };
    if crate::mixer::locked(s, target.channel.mixer_track) {
        return Err("The Mixer channel is locked. Nothing was replaced.".into());
    }
    let old_id = target.channel.index;
    let id = s
        .project
        .channels
        .iter()
        .map(|c| c.index)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("No channel IDs available")?;
    let row = s.project.channels.len();
    let extra = crate::history::Snap::Several(vec![
        crate::history::Snap::Tail(Box::new(crate::history::Tail::now(s, row))),
        crate::history::Snap::ClipFxOwners(s.project.clip_fx_channels.clone()),
        crate::history::Snap::ClipFxTargets(
            s.project.automations.clone(),
            s.project.init_controls.clone(),
            s.project.peak_links.clone(),
        ),
        crate::history::Snap::Patterns {
            patterns: s.project.patterns.clone(),
            current: s.pattern,
        },
    ]);
    pl::snapshot_with(s, "Repair audio clip", extra);
    let mut channel = target.channel.clone();
    if let Some(st) = live_sampler {
        crate::plugins::store_sampler(&mut channel, st);
    }
    channel.index = id;
    channel.sample_path = Some(path.to_string_lossy().into_owned());
    let name = channel.name.as_deref().unwrap_or("Audio");
    channel.name = Some(format!("{} (repaired)", name.trim_end_matches(" (repaired)")));
    // Only the selected occurrence changes. Same frame count/rate preserves every trim, fade and stretch setting.
    // Current source may already contain rendered tuning/warp: retain that sound, without reattaching stale editors.
    s.project.channels.push(channel);
    let clip = &mut pl::arr_mut(s).clips[index];
    clip.source = ClipSource::Channel(id);
    // Restored tops pass the ceiling they were cut at: turn down unless Normalize already scales the file peak.
    let gain = clip.gain();
    let turned = if target.channel.sound.fx.normalize {
        1.0
    } else {
        tesla::repair::gain(peaks.0 * gain, peaks.1 * gain)
    };
    clip.set_gain(gain * turned);
    pl::transfer_clip_fx_owner(s, old_id, id);
    crate::playlist_links::clone_controls(s, old_id, id);
    s.selected_channel = row;
    s.playlist.sel = vec![index];
    s.piano.dirty = true;
    crate::rack::autosize(s);
    Ok(turned)
}
pub fn tick(app: &mut App) {
    let mut keep = Vec::new();
    for mut session in std::mem::take(&mut app.clip_cleanups) {
        if Arc::strong_count(&session.link) > 1 {
            session.seen_linked = true;
        }
        if session.link.applied.load(Ordering::Acquire) {
            if session.link.window_open.load(Ordering::Acquire) {
                session.seen_window = true;
                keep.push(session);
                continue;
            }
            if session.seen_window || session.link.unchanged_on_close.load(Ordering::Acquire) {
                if session.link.unchanged_on_close.load(Ordering::Acquire)
                    && let Some(slot_id) = session.slot.filter(|id| !id.is_none())
                    && let Some((t, k)) = app.state.project.mixer.iter().find_map(|m| {
                        // Compare Id by number because Id::eq always returns true.
                        m.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.id.0 == slot_id.0)).map(|k| (m.index, k))
                    })
                {
                    crate::mixer::clear_slot(&mut app.state, t, k as u8);
                    crate::mixer::changed(&mut app.state);
                    app.invalidate();
                }
                continue;
            }
            if Arc::strong_count(&session.link) > 1 {
                keep.push(session);
            }
            continue;
        }
        if session.seen_linked && Arc::strong_count(&session.link) == 1 {
            continue;
        }
        if !session.link.active.load(Ordering::Acquire) {
            continue;
        }
        if let Some(rx) = session.loading.as_ref() {
            let result = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err("Audio loading stopped.".into())),
            };
            if let Some(result) = result {
                session.loading = None;
                match result {
                    Ok(sample) if session.target.current(&app.state) => {
                        session.shape = Some((sample.rate, sample.frames()));
                        let window = pl::window(&app.state, &session.target.clip);
                        session.peaks.0 = window_peak(&sample, window);
                        if sample.is_empty()
                            || sample.frames() > sample.rate as usize * 60 * 20
                            || sample.frames() * sample.channels() > 120_000_000
                        {
                            session.link.active.store(false, Ordering::Release);
                            app.state.message=Some("Repair takes audio of up to 20 minutes / 120 million samples.".into());
                            app.invalidate();
                            continue;
                        }
                        *session.link.source.lock().unwrap() =
                            Some((sample, session.target.path.clone()));
                        let saved = tesla::state::Saved::default();
                        let master_fx_off = crate::mixer::track(&app.state, 0).is_some_and(|m| {
                            !m.slots_enabled && m.slots.iter().enumerate().any(|(k, s)| k != 10 && s.is_some())
                        });
                        let (track, turn_on, note) = if master_fx_off {
                            match crate::clip_effects::free_buses(&app.state).into_iter().next() {
                                Some(bus) => (bus, true, ""),
                                None => (0, false, " Turn on Master FX to hear the comparison."),
                            }
                        } else {
                            (0, true, "")
                        };
                        let state = tesla::cleanup_link::plugin_state(&saved, session.id);
                        let placed = crate::control::edit_app(app, "Open audio editor", crate::control::command::Region::Project, |app| {
                            app.add_tesla_slot(track, Some(state), turn_on)
                        });
                        if let Some((_, slot_id)) = placed {
                            session.slot = Some(slot_id);
                            app.state.message = Some(format!(
                                "Repair it in Tesla, then Apply to track. Rendered tuning and timing are part of the audio.{note}"
                            ));
                        } else {
                            session.link.active.store(false, Ordering::Release);
                        }
                    }
                    Ok(_) => {
                        session.link.active.store(false, Ordering::Release);
                        app.state.message =
                            Some("The clip changed while loading. Open Repair again.".into());
                    }
                    Err(e) => {
                        session.link.active.store(false, Ordering::Release);
                        app.state.message = Some(e);
                    }
                }
                app.invalidate();
            }
        }
        let request = session.link.request.lock().unwrap().take();
        if let Some(sample) = request {
            if !session.target.current(&app.state) {
                session
                    .link
                    .finish("The Playlist changed. Open Repair from the clip again.");
            } else if session.shape != Some((sample.rate, sample.frames())) {
                session.link.finish(
                    "Sample length or rate changed. Undo those edits before Apply to track.",
                );
            } else {
                let window = pl::window(&app.state, &session.target.clip);
                session.peaks.1 = window_peak(&sample, window);
                let dir = crate::pattern_render::folder(&app.state).join("Repaired");
                let (tx, rx) = mpsc::channel();
                session.writing = Some(rx);
                let id = session.id;
                std::thread::spawn(move || {
                    let result = (|| {
                        use std::io::Write;
                        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                        let stamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos();
                        let path =
                            dir.join(format!("Repaired-{}-{id}-{stamp}.wav", std::process::id()));
                        let mut f = std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&path)
                            .map_err(|e| e.to_string())?;
                        f.write_all(&tesla::wav::write(&sample, tesla::wav::Depth::Own))
                            .map_err(|e| e.to_string())?;
                        f.flush().map_err(|e| e.to_string())?;
                        Ok(path)
                    })();
                    let _ = tx.send(result);
                });
            }
        }
        if let Some(rx) = session.writing.as_ref() {
            let result = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err("Writing stopped. Original clip preserved.".into())),
            };
            if let Some(result) = result {
                session.writing = None;
                let live_sampler = app.state.project.channels.iter().position(|c| c.index == session.target.channel.index)
                    .filter(|&row| app.plugins.descriptor(row).is_some_and(|d| d.name == crate::plugins::LEMON_SAMPLER))
                    .and_then(|row| app.plugins.state(row));
                match result.and_then(|path| apply_with_state(&mut app.state, &session.target, &path, session.peaks, live_sampler.as_deref())) {
                    Ok(turned) => {
                        session.link.applied.store(true, Ordering::Release);
                        let mut done = "Applied to the original clip".to_string();
                        if turned < 1.0 {
                            let db = -20.0 * turned.log10();
                            done += &format!(", {db:.1} dB lower to make room for the peaks");
                        }
                        session.link.finish(&(done + ". Playlist Undo restores it."));
                    }
                    Err(e) => session.link.finish(&e),
                }
                app.state.message = Some(session.link.message());
                app.invalidate();
            }
        }
        if session.link.active.load(Ordering::Acquire) {
            keep.push(session);
        }
    }
    app.clip_cleanups = keep;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tesla::sample::{Format, Sample};
    fn wait(a: &mut App, done: impl Fn(&App) -> bool) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !done(a) {
            assert!(std::time::Instant::now() < end);
            tick(a);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    /// A clip of a clipped 16-bit file, the whole way through Tesla's repair and back.
    #[test]
    fn repaired_tops_come_back_whole_and_the_clip_is_turned_down() {
        let path = std::env::temp_dir().join(format!("aquila-repair-{}.wav", std::process::id()));
        let clean = |i: i32| 0.9 * (i as f32 * 0.029).sin() + 0.6 * (i as f32 * 0.0433).sin();
        let clipped = (0..24000).map(|i| clean(i).clamp(-1., 1.)).collect();
        let sample = Sample::from_channels(48000, vec![clipped], Format::Int16);
        std::fs::write(&path, tesla::wav::write(&sample, tesla::wav::Depth::Own)).unwrap();
        let mut a = App::new(None);
        a.state.session.project = crate::locked::Locked::new(crate::app::default_project());
        a.plugins.effects = crate::plugins::builtin_effects();
        let i = pl::add_audio_clip(&mut a.state, path.to_str().unwrap(), 0, 0).unwrap();
        let original = pl::clips(&a.state)[i].clone();
        request(&mut a, i);
        wait(&mut a, |a| a.clip_cleanups.iter().all(|s| s.loading.is_none()));
        let link = a.clip_cleanups[0].link.clone();
        let (sample, _) = link.source.lock().unwrap().take().unwrap();
        let (sample, range) = (Arc::new(sample), (0, 23999));
        let made = tesla::repair::render(&sample, range, &Default::default(), None, None, &Default::default()).unwrap();
        assert!(tesla::repair::peak(&made.sample) > 1.3);
        assert!(link.submit(made.sample.clone()));
        wait(&mut a, |_| link.applied.load(Ordering::Acquire));
        // The new file holds the tops over full scale; the clip's gain makes room for them.
        let clip = pl::clips(&a.state)[i].clone();
        let channel = a.state.project.channels.last().unwrap().clone();
        assert_eq!(clip.source, ClipSource::Channel(channel.index));
        assert!(channel.name.unwrap().ends_with(" (repaired)"));
        let file = PathBuf::from(channel.sample_path.unwrap());
        let loaded = os_engine::sample::load(&file).unwrap();
        assert!(loaded.left == made.sample.ch[0]);
        assert_eq!(clip.gain(), made.gain);
        assert!(link.message().contains(&format!(", {:.1} dB lower", -20. * made.gain.log10())), "{}", link.message());
        crate::history::undo(&mut a.state);
        assert_eq!(pl::clips(&a.state)[i], original);
        for path in [path, file] {
            std::fs::remove_file(path).unwrap();
        }
    }
    /// Cut at the level first and turned down after, they would look clipped still.
    #[test]
    fn the_playlist_draws_tops_over_full_scale_whole() {
        let draw = |peak: f32, gain: f32| {
            let name = format!("aquila-tops-{}-{peak}.wav", std::process::id());
            let path = std::env::temp_dir().join(name);
            let tone = (0..96000).map(|i| peak * (i as f32 * 0.0005).sin()).collect();
            let sample = Sample::from_channels(48000, vec![tone], Format::Float32);
            std::fs::write(&path, tesla::wav::write(&sample, tesla::wav::Depth::Own)).unwrap();
            let mut a = App::new(None);
            a.state.session.project = crate::locked::Locked::new(crate::app::default_project());
            a.state.z = vec![crate::app::Win::Playlist];
            let i = pl::add_audio_clip(&mut a.state, path.to_str().unwrap(), 0, 0).unwrap();
            pl::arr_mut(&mut a.state).clips[i].set_gain(gain);
            assert!(a.state.playlist.request_wave(path.to_str().unwrap()).is_some());
            let mut c = os_ui::Canvas::new(1280, 800, 1.).unwrap();
            a.paint(&mut c, None);
            std::fs::remove_file(path).unwrap();
            let body = pl::PGeom::new(&a.state, a.pl_grid().unwrap()).body(&pl::clips(&a.state)[i]);
            let (xs, ys) = (body.x as u32..body.right() as u32, body.y as u32..body.bottom() as u32);
            let dots: Vec<_> = ys.flat_map(|y| xs.clone().map(move |x| (x, y))).map(|(x, y)| c.pixmap.pixel(x, y)).collect();
            dots
        };
        let full = draw(0.9, 1.);
        assert!(full == draw(1.8, 0.5));
        assert!(full != draw(1., 0.5));
    }
    #[test]
    fn cleanup_clip_return_isolated_undo_stale_and_saved() {
        let dir = std::env::temp_dir().join(format!("lemon-cleanup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let original = dir.join("Original.wav");
        let cleaned = dir.join("Cleaned.wav");
        let input = tesla::sample::Sample::from_channels(
            48000,
            vec![vec![0.2; 48000]],
            tesla::sample::Format::Float32,
        );
        let raw = tesla::wav::write(&input, tesla::wav::Depth::Own);
        std::fs::write(&original, &raw).unwrap();
        let mut output = input.clone();
        output.ch[0].fill(0.05);
        std::fs::write(&cleaned, tesla::wav::write(&output, tesla::wav::Depth::Own)).unwrap();
        let mut a = App::new(None);
        a.state.session.project = crate::locked::Locked::new(crate::app::default_project());
        let i = pl::add_audio_clip(&mut a.state, original.to_str().unwrap(), 2, 384).unwrap();
        let mut clip = pl::clips(&a.state)[i].clone();
        clip.window = Some((125., 750.));
        clip.length = 100;
        clip.set_gain(0.7);
        pl::arr_mut(&mut a.state).clips = vec![clip.clone(), clip.clone()];
        let ClipSource::Channel(id) = clip.source else {
            panic!()
        };
        let ch = a
            .state
            .project
            .channels
            .iter_mut()
            .find(|c| c.index == id)
            .unwrap();
        ch.mixer_track = 4;
        let ch = ch.clone();
        let meta = std::fs::metadata(&original).unwrap();
        let target = Target::new(&a.state, 1, ch.clone(), original.to_str().unwrap().into(), (meta.len(), meta.modified().ok()));
        let before = a.state.project.clone();
        // No louder than before: the clip's gain stays.
        assert_eq!(apply(&mut a.state, &target, &cleaned, (0.2, 0.05)), Ok(1.0));
        let after = a.state.project.clone();
        assert_eq!(pl::clips(&a.state)[0], clip);
        let mut expected = clip;
        expected.source = pl::clips(&a.state)[1].source;
        assert_eq!(pl::clips(&a.state)[1], expected);
        assert_eq!(a.state.project.channels.last().unwrap().mixer_track, 4);
        assert_eq!(
            a.state.project.channels.iter().find(|c| c.index == id),
            Some(&ch)
        );
        assert_eq!(std::fs::read(&original).unwrap(), raw);
        crate::history::undo(&mut a.state);
        assert_eq!(a.state.project.channels, before.channels);
        assert_eq!(a.state.project.arrangements, before.arrangements);
        crate::history::redo(&mut a.state);
        assert_eq!(a.state.project.channels, after.channels);
        assert_eq!(a.state.project.arrangements, after.arrangements);
        assert!(apply(&mut a.state, &target, &cleaned, (0.2, 0.05)).is_err());
        let bytes = os_flp::project::create(&a.state.project)
            .unwrap()
            .to_bytes()
            .unwrap();
        let reopened = os_flp::project::load(&os_flp::FlpFile::parse(&bytes).unwrap()).unwrap();
        assert_eq!(
            reopened.channels.last().unwrap().sample_path,
            a.state.project.channels.last().unwrap().sample_path
        );
        crate::history::undo(&mut a.state);
        // Louder than full scale with the clip's gain of 0.7: turned down to it. Over full scale before: down to that.
        for (peaks, gain) in [((1., 1.6), 1. / 1.6), ((2., 4.), 0.35), ((1., 1.4), 0.7)] {
            let turned = apply(&mut a.state, &target, &cleaned, peaks).unwrap();
            let clip = &pl::clips(&a.state)[1];
            assert!((clip.gain() - gain).abs() < 1e-6 && (turned - gain / 0.7).abs() < 1e-6, "{peaks:?}");
            crate::history::undo(&mut a.state);
            assert_eq!(pl::clips(&a.state)[1].gain(), 0.7);
        }
        pl::arr_mut(&mut a.state).clips.remove(0);
        assert!(
            apply(&mut a.state, &target, &cleaned, (0.2, 0.05)).is_err(),
            "identical remaining clip must not be mistaken for the target"
        );
        for path in [original, cleaned] {
            std::fs::remove_file(path).unwrap();
        }
        let _ = std::fs::remove_dir(dir);
    }
    #[test]
    fn cleanup_loading_return_link_and_visibility() {
        let path =
            std::env::temp_dir().join(format!("lemon-cleanup-link-{}.wav", std::process::id()));
        let sample = tesla::sample::Sample::from_channels(
            48000,
            vec![vec![0.; 4800]],
            tesla::sample::Format::Float32,
        );
        std::fs::write(&path, tesla::wav::write(&sample, tesla::wav::Depth::Own)).unwrap();
        let mut a = App::new(None);
        a.state.session.project = crate::locked::Locked::new(crate::app::default_project());
        a.plugins.effects = crate::plugins::builtin_effects();
        let i = pl::add_audio_clip(&mut a.state, path.to_str().unwrap(), 0, 0).unwrap();
        // One entry, right in the clip's menu.
        for shown in [false, true] {
            crate::settings_file::set_flag(tesla::repair::VISIBILITY, shown);
            let menu = pl::clip_menu(&a.state, i, 0., 0.);
            let own = menu.items.iter().filter(|x| x.cmd == pl::Cmd::CleanupAudio(i)).count();
            assert_eq!(own, usize::from(shown));
        }
        request(&mut a, i);
        wait(&mut a, |a| a.clip_cleanups.iter().all(|s| s.loading.is_none()));
        assert_eq!(a.clip_cleanups.len(), 1);
        assert_eq!(a.clip_cleanups[0].shape, Some((48000, 4800)));
        assert!(a.clip_cleanups[0].link.source.lock().unwrap().is_some());
        let link = a.clip_cleanups[0].link.clone();
        a.reset_hosted();
        assert!(!link.active.load(Ordering::Acquire));
        assert!(!link.submit(Arc::new(sample)));
        assert!(a.clip_cleanups.is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn repaired_clip_keeps_effects_and_automation_and_make_unique_keeps_owner() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("S.wav");
        let fixed = dir.path().join("F.wav");
        let sample = Sample::from_channels(48000, vec![vec![0.2; 24000]], Format::Float32);
        std::fs::write(&wav, tesla::wav::write(&sample, tesla::wav::Depth::Own)).unwrap();
        std::fs::write(&fixed, tesla::wav::write(&sample, tesla::wav::Depth::Own)).unwrap();
        let mut a = App::new(None);
        a.state.session.project = crate::locked::Locked::new(crate::app::default_project());
        a.plugins.effects = crate::plugins::builtin_effects();
        let i = pl::add_audio_clip(&mut a.state, wav.to_str().unwrap(), 0, 0).unwrap();
        crate::clip_styles::apply(&mut a, i, crate::clip_styles::Style::Slowed).unwrap();
        let ClipSource::Channel(old_id) = pl::clips(&a.state)[i].source else { panic!() };
        let bus = crate::clip_effects::bus(&a.state, old_id).unwrap();
        let auto = os_flp::project::new_automation(old_id + 1, os_model::target::channel(old_id, os_model::target::CHANNEL_VOLUME), 0.5, 4.0);
        a.state.project.automations.push(auto);
        let old_ch = a.state.project.channel(old_id).unwrap().clone();
        let meta = std::fs::metadata(&wav).unwrap();
        let target = Target::new(&a.state, i, old_ch, wav.to_string_lossy().into_owned(), (meta.len(), meta.modified().ok()));
        let old_owners = a.state.project.clip_fx_channels.clone();
        apply(&mut a.state, &target, &fixed, (0.2, 0.2)).unwrap();
        let ClipSource::Channel(new_id) = pl::clips(&a.state)[i].source else { panic!() };
        assert_eq!(crate::clip_effects::bus(&a.state, new_id), Some(bus));
        let bytes = os_flp::project::create(&a.state.project).unwrap().to_bytes().unwrap();
        let back = os_flp::project::load(&os_flp::FlpFile::parse(&bytes).unwrap()).unwrap();
        assert!(back.clip_fx_channels.contains(&new_id));
        assert!(a.state.project.automations[0].targets.contains(&os_model::target::channel(new_id, os_model::target::CHANNEL_VOLUME)));
        crate::history::undo(&mut a.state);
        assert_eq!(a.state.project.clip_fx_channels, old_owners);
        assert_eq!(a.state.project.automations[0].targets, [os_model::target::channel(old_id, os_model::target::CHANNEL_VOLUME)]);
        // Make unique preserves clip-effect ownership too.
        pl::make_unique_audio(&mut a.state, i).unwrap();
        let ClipSource::Channel(unique_id) = pl::clips(&a.state)[i].source else { panic!() };
        assert_eq!(crate::clip_effects::bus(&a.state, unique_id), Some(bus));
        crate::history::undo(&mut a.state);
        assert_eq!(a.state.project.clip_fx_channels, old_owners);
    }

    #[test]
    fn repair_uses_window_peak_and_skips_turn_down_when_normalized() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("Part.wav");
        let fixed = dir.path().join("PartFixed.wav");
        let mut ch = vec![0.4f32; 48000];
        for v in &mut ch[24000..] { *v = 1.0; }
        let mut after = ch.clone();
        for v in &mut after[..24000] { *v = 0.55; }
        for v in &mut after[24000..] { *v = 2.0; }
        let s_in = Sample::from_channels(48000, vec![ch], Format::Float32);
        let s_out = Sample::from_channels(48000, vec![after], Format::Float32);
        std::fs::write(&wav, tesla::wav::write(&s_in, tesla::wav::Depth::Own)).unwrap();
        std::fs::write(&fixed, tesla::wav::write(&s_out, tesla::wav::Depth::Own)).unwrap();
        assert!((window_peak(&s_out, (0.0, 500.0)) - 0.55).abs() < 1e-5);
        assert!((window_peak(&s_out, (500.0, 1000.0)) - 2.0).abs() < 1e-5);
        let mut a = App::new(None);
        a.state.session.project = crate::locked::Locked::new(crate::app::default_project());
        let i = pl::add_audio_clip(&mut a.state, wav.to_str().unwrap(), 0, 0).unwrap();
        pl::arr_mut(&mut a.state).clips[i].window = Some((0.0, 500.0));
        let ClipSource::Channel(id) = pl::clips(&a.state)[i].source else { panic!() };
        let ch = a.state.project.channel(id).unwrap().clone();
        let meta = std::fs::metadata(&wav).unwrap();
        let target = Target::new(&a.state, i, ch, wav.to_string_lossy().into_owned(), (meta.len(), meta.modified().ok()));
        let turned = apply(&mut a.state, &target, &fixed, (window_peak(&s_in, (0.0, 500.0)), window_peak(&s_out, (0.0, 500.0)))).unwrap();
        assert_eq!(turned, 1.0);
        // Normalize already scales file peak: do not turn down the clip again.
        let mut a = App::new(None);
        a.state.session.project = crate::locked::Locked::new(crate::app::default_project());
        let i = pl::add_audio_clip(&mut a.state, wav.to_str().unwrap(), 0, 0).unwrap();
        let ClipSource::Channel(id) = pl::clips(&a.state)[i].source else { panic!() };
        a.state.project.channels.iter_mut().find(|c| c.index == id).unwrap().sound.fx.normalize = true;
        let ch = a.state.project.channel(id).unwrap().clone();
        let target = Target::new(&a.state, i, ch, wav.to_string_lossy().into_owned(), (meta.len(), meta.modified().ok()));
        assert_eq!(apply(&mut a.state, &target, &fixed, (1.0, 2.0)).unwrap(), 1.0);
    }

    #[test]
    fn repair_leaves_master_fx_off_and_drops_removed_and_closed_slots() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("One.wav");
        let two = dir.path().join("Two.wav");
        let sample = Sample::from_channels(48000, vec![vec![0.1; 4800]], Format::Float32);
        for p in [&wav, &two] { std::fs::write(p, tesla::wav::write(&sample, tesla::wav::Depth::Own)).unwrap(); }
        let mut a = App::new(None);
        a.state.session.project = crate::locked::Locked::new(crate::app::default_project());
        a.plugins.effects = crate::plugins::builtin_effects();
        let i = pl::add_audio_clip(&mut a.state, wav.to_str().unwrap(), 0, 0).unwrap();
        let j = pl::add_audio_clip(&mut a.state, two.to_str().unwrap(), 1, 0).unwrap();
        let master = crate::mixer::track_mut(&mut a.state, 0).unwrap();
        master.slots[0] = Some(crate::plugins::new_slot("ML Gain"));
        master.slots_enabled = false;
        request(&mut a, i);
        wait(&mut a, |a| a.clip_cleanups.iter().all(|s| s.loading.is_none()));
        assert!(!crate::mixer::track(&a.state, 0).unwrap().slots_enabled, "Master FX stayed off");
        let slot_id = a.clip_cleanups[0].slot.unwrap();
        let holder = a.clip_cleanups[0].link.clone();
        tick(&mut a);
        assert_eq!(a.clip_cleanups.len(), 1);
        // Deleting the Tesla slot drops the session once the link was held by the slot.
        drop(holder);
        tick(&mut a);
        assert!(a.clip_cleanups.is_empty());

        // Applying one repair and numbering ids as Save does leaves another open repair usable.
        request(&mut a, i);
        request(&mut a, j);
        wait(&mut a, |a| a.clip_cleanups.iter().all(|s| s.loading.is_none()));
        let (l1, l2) = (a.clip_cleanups[0].link.clone(), a.clip_cleanups[1].link.clone());
        let (s1, _) = l1.source.lock().unwrap().take().unwrap();
        let (s2, _) = l2.source.lock().unwrap().take().unwrap();
        assert!(l1.submit(Arc::new(s1)));
        wait(&mut a, |_| l1.applied.load(Ordering::Acquire));
        crate::audio_edits::ids(&mut a.state);
        assert!(l2.submit(Arc::new(s2)));
        wait(&mut a, |_| l2.applied.load(Ordering::Acquire));

        // Once the applied editor closes unchanged, its slot is removed; if edited, it stays.
        let sid2 = a.clip_cleanups.iter().find(|s| Arc::ptr_eq(&s.link, &l2)).unwrap().slot.unwrap();
        assert!(!sid2.is_none());
        l2.window_open.store(true, Ordering::Release);
        tick(&mut a);
        l2.unchanged_on_close.store(true, Ordering::Release);
        l2.window_open.store(false, Ordering::Release);
        tick(&mut a);
        assert!(a.state.project.mixer.iter().all(|m| m.slots.iter().all(|s| s.as_ref().is_none_or(|s| s.id.0 != sid2.0))));
        assert!(a.state.project.mixer.iter().any(|m| m.slots.iter().any(|s| s.as_ref().is_some_and(|s| s.id.0 == slot_id.0))));
        assert_eq!(crate::mixer::track(&a.state, 0).unwrap().slots[0].as_ref().map(|s| s.name.as_str()), Some("ML Gain"));
        // Edited after apply: closing leaves the slot.
        let sid1 = a.clip_cleanups[0].slot.unwrap();
        l1.window_open.store(true, Ordering::Release);
        tick(&mut a);
        l1.unchanged_on_close.store(false, Ordering::Release);
        l1.window_open.store(false, Ordering::Release);
        tick(&mut a);
        assert!(a.state.project.mixer.iter().any(|m| m.slots.iter().any(|s| s.as_ref().is_some_and(|s| s.id.0 == sid1.0))));
    }
}
