// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Selected tracks, clips and channels to the mixer in one go (Ctrl+L, Shift+Ctrl+L): each gets an insert of its own,
//! with its name and colour. A song of fifty stems is one key and one undo step.

use std::collections::BTreeSet;

use os_model::{ChannelKind, ClipSource, Rgb};

use crate::app::{State, Win};
use crate::playlist::{clips, track_info, Cmd, PItem, RenameFocus, Rows};
use crate::{attached_mixer, mixer, rack, sample_route};

pub const NAME: &str = "Assign to mixer tracks";
pub const FREE: &str = "Assign to free mixer track(s)";
pub const FROM: &str = "Assign from the selected mixer track on";
pub const NOTHING: &str = "Select audio clips, tracks or channels first";

/// Mixer tracks the program can number (`sample_route::available_insert`).
pub const MOST: u16 = 4093;

/// What the command is given to: a selection, or what a menu was opened on, with the others selected when it is one of
/// them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Of {
    Playlist,
    Track(u16),
    Clip(usize),
    /// A rack row.
    Channel(usize),
    /// That row alone.
    Row(usize),
    Channels,
    /// The playlist's selection or the rack's, whichever was made last: the mixer's own keys.
    Latest,
}

/// What goes to one insert.
#[derive(Debug, PartialEq)]
struct Stem {
    /// The playlist track it is on.
    row: Option<u16>,
    /// All of that track: its name and colour go along, and it keeps the insert for what is dropped on it later.
    whole: bool,
    channels: Vec<u16>,
}

/// Whether channel `id` has an output of its own to choose. A clip with effects or an ARA editor of its own has not.
fn movable(s: &State, id: u16) -> bool {
    s.project.channel(id).is_some_and(|ch| {
        ch.kind != ChannelKind::Automation && !s.project.clip_fx_channels.contains(&id) && !crate::ara::is(ch)
    })
}

/// The one channel a clip plays: audio, or a pattern of one instrument.
fn source(s: &State, source: &ClipSource) -> Option<u16> {
    let id = match *source {
        ClipSource::Channel(id) => id,
        ClipSource::Pattern(n) => {
            let mut ids = s.project.pattern(n)?.notes.iter().map(|n| n.channel);
            let id = ids.next()?;
            ids.all(|other| other == id).then_some(id)?
        }
    };
    movable(s, id).then_some(id)
}

fn is_folder(s: &State, row: u16) -> bool {
    track_info(s, row).is_some_and(|t| t.folder && t.comp.is_none())
}

/// The track `row` belongs to: itself, or the one whose takes it holds. The tracks of a folder stay their own.
fn head(s: &State, row: u16) -> u16 {
    crate::playlist::group_track(s, row).filter(|&r| !is_folder(s, r)).unwrap_or(row)
}

/// The tracks `row` stands for: those in it, if it is a folder.
fn tracks(s: &State, row: u16) -> Vec<u16> {
    if !is_folder(s, row) {
        return vec![head(s, row)];
    }
    (row + 1..crate::playlist::TRACKS).take_while(|&r| track_info(s, r).is_some_and(|t| t.grouped)).collect()
}

/// The channels heard on track `row`, or through its clips `only`, each once.
fn sources(s: &State, row: u16, only: Option<&[usize]>) -> Vec<u16> {
    let mut ids = Vec::new();
    for (i, clip) in clips(s).iter().enumerate().filter(|(_, c)| head(s, c.track) == row) {
        if only.is_none_or(|only| only.contains(&i)) && let Some(id) = source(s, &clip.source) && !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// A sampler with nothing in it that no pattern plays: ML Sampler as a new song has it.
fn blank(s: &State, row: usize) -> bool {
    s.project.channels.get(row).is_some_and(|c| {
        c.kind == ChannelKind::Sampler && c.sample_path.is_none() && c.plugin_state.is_none()
            && !s.project.patterns.iter().any(|p| p.notes.iter().any(|n| n.channel == c.index))
    })
}

/// What the playlist gives to a key pressed in the mixer; `None`: the rack's selection is meant. The rack always has a
/// channel selected, ML Sampler in a new song: the last selection counts, and as long as that sampler is empty and
/// nobody has picked it since, it never goes in place of the song's audio, whichever window was opened.
fn from_playlist(s: &State) -> Option<Vec<Stem>> {
    let front = |win| s.z.iter().position(|w| *w == win);
    let selected = !(s.playlist.sel.is_empty() && s.playlist.header_selection.is_empty());
    let picked = s.rack.picked && front(Win::ChannelRack) > front(Win::Playlist);
    let idle = !picked && mixer::selected_channels(s).into_iter().all(|row| blank(s, row));
    let audio = |id: &u16| s.project.channel(*id).is_some_and(|c| c.kind == ChannelKind::AudioClip);
    let mut stems = of_playlist(s, Of::Playlist);
    if selected && !stems.is_empty() && (idle || front(Win::Playlist) >= front(Win::ChannelRack)) {
        return Some(stems);
    }
    // Nothing is selected: the track clicked last, if there is audio on it.
    stems.retain(|stem| !selected && stem.channels.iter().any(audio));
    (idle && s.project.channels.iter().any(|c| audio(&c.index))).then_some(stems)
}

fn stems(s: &State, of: Of) -> Vec<Stem> {
    if of == Of::Latest && let Some(stems) = from_playlist(s) {
        return stems;
    }
    let rows = match of {
        Of::Channel(r) => rack::selection_for(s, r).into_iter().collect(),
        Of::Row(r) => vec![r],
        Of::Channels | Of::Latest => mixer::selected_channels(s),
        _ => return of_playlist(s, of),
    };
    rows.into_iter().filter_map(|r| s.project.channels.get(r)).map(|c| c.index).filter(|&id| movable(s, id))
        .map(|id| Stem { row: None, whole: false, channels: vec![id] }).collect()
}

fn of_playlist(s: &State, of: Of) -> Vec<Stem> {
    let p = &s.playlist;
    let picked = |i: usize| if p.sel.contains(&i) { p.sel.clone() } else { vec![i] };
    let headers = !p.header_selection.is_empty() && (p.sel.is_empty() || p.rename_focus == RenameFocus::Track);
    let (mut rows, only) = match of {
        Of::Track(t) if p.header_selection.contains(&t) => (p.header_selection.clone(), None),
        Of::Track(t) => (vec![t], None),
        Of::Clip(i) => (Vec::new(), Some(picked(i))),
        _ if headers => (p.header_selection.clone(), None),
        _ if !p.sel.is_empty() => (Vec::new(), Some(p.sel.clone())),
        _ => (vec![p.track], None),
    };
    if let Some(only) = &only {
        rows = only.iter().filter_map(|&i| clips(s).get(i)).map(|c| c.track).collect();
    }
    let order = Rows::new(s);
    let mut rows: Vec<u16> = rows.into_iter().flat_map(|row| tracks(s, row)).collect();
    rows.sort_by_key(|&row| order.rank(row));
    rows.dedup();
    let mut taken = BTreeSet::new();
    rows.into_iter().filter_map(|row| {
        let mut channels = sources(s, row, only.as_deref());
        let whole = channels.len() == sources(s, row, None).len();
        // A source on two tracks has one output: the upper track's.
        channels.retain(|&id| taken.insert(id));
        (!channels.is_empty()).then_some(Stem { row: Some(row), whole, channels })
    }).collect()
}

fn locked(s: &State, stem: &Stem) -> bool {
    stem.row.and_then(|row| track_info(s, row)).is_some_and(|t| t.locked || t.frozen.is_some())
        || stem.channels.iter().any(|&id| s.project.channel(id).is_some_and(|c| mixer::locked(s, c.mixer_track)))
}

/// Why nothing can be sent, if so.
pub fn refused(s: &State, of: Of) -> Option<&'static str> {
    let stems = stems(s, of);
    if stems.is_empty() {
        return Some(NOTHING);
    }
    stems.iter().all(|stem| locked(s, stem)).then_some("Unlock or unfreeze these tracks first")
}

/// The rack rows of what `of` stands for.
pub fn rows(s: &State, of: Of) -> Vec<usize> {
    let ids: Vec<u16> = stems(s, of).into_iter().flat_map(|stem| stem.channels).collect();
    ids.iter().filter_map(|id| s.project.channels.iter().position(|c| c.index == *id)).collect()
}

/// The command's two menu entries.
pub fn items(of: Of) -> Vec<PItem> {
    vec![
        PItem::new(FREE, Cmd::SendToMixer(of, false)).key("Ctrl+L"),
        PItem::new(FROM, Cmd::SendToMixer(of, true)).key("Shift+Ctrl+L"),
    ]
}

/// Whether insert `t` has no sound but what is `moving`, and no other track keeps it. Effects ready on it are no obstacle.
fn open(s: &State, t: u16, moving: &BTreeSet<u16>) -> bool {
    !mixer::locked(s, t)
        && mixer::track(s, t).is_some_and(|m| !m.clip_fx)
        && !s.project.channels.iter().any(|c| c.mixer_track == t && !moving.contains(&c.index))
        && !s.project.mixer.iter().any(|m| m.routes.contains(&t))
        && !s.project.arrangements.iter().any(|a| a.tracks.iter().enumerate().any(|(row, track)| {
            [track.attached_mixer, track.comp].contains(&Some(t))
                && !a.clips.iter().filter(|c| usize::from(c.track) == row)
                    .any(|c| source(s, &c.source).is_some_and(|id| moving.contains(&id)))
        }))
}

/// Each goes to an insert of its own from the selected one on, or from the first free one with the Master selected; those
/// in use are passed over and missing ones added. What is alone on its insert stays there, and only untouched inserts are taken;
/// with `line_up` they all go in a row instead, onto inserts that may have effects ready.
pub fn send(s: &mut State, of: Of, line_up: bool) -> Option<String> {
    if let Some(why) = refused(s, of) {
        return Some(why.into());
    }
    let mut stems = stems(s, of);
    stems.retain(|stem| !locked(s, stem));
    let moving: BTreeSet<u16> = stems.iter().flat_map(|stem| stem.channels.iter().copied()).collect();
    let theirs = |t: u16| moving.iter().any(|&id| s.project.channel(id).is_some_and(|c| c.mixer_track == t));
    let all = 1..=mixer::inserts(s);
    let mut next = Some(s.selected_mixer).filter(|t| all.contains(t))
        .or_else(|| all.clone().find(|&t| sample_route::unused(s, t) || theirs(t) && open(s, t, &moving)))
        .unwrap_or(all.end() + 1);
    let mut inserts = Vec::new();
    let mut added = 0;
    let mut last = String::new();
    for stem in &stems {
        let insert = own(s, stem).filter(|_| !line_up).or_else(|| {
            let free = (next..=mixer::inserts(s))
                .find(|&t| if line_up { open(s, t, &moving) } else { sample_route::unused(s, t) });
            let t = match free {
                Some(t) => t,
                None if mixer::inserts(s) < MOST => {
                    added += 1;
                    mixer::add_track(s, None)
                }
                None => return None,
            };
            next = t + 1;
            Some(t)
        });
        let Some(insert) = insert else { break };
        let (name, color) = look(s, stem);
        for ch in s.project.channels.iter_mut().filter(|c| stem.channels.contains(&c.index)) {
            ch.mixer_track = insert;
        }
        if let Some(m) = mixer::track_mut(s, insert) {
            m.name = Some(name.clone());
            m.color = color.or(m.color);
        }
        if let Some(row) = stem.row.filter(|_| stem.whole) {
            hold(s, row, insert);
        }
        last = name;
        inserts.push(insert);
    }
    let first = *inserts.first()?;
    attached_mixer::clear(s);
    s.selected_mixer = first;
    s.mixer.sel = if inserts.len() > 1 { inserts.iter().copied().collect() } else { Default::default() };
    mixer::changed(s);
    let mut message = match inserts.len() {
        1 => format!("Routed {last} to mixer track {first}"),
        n => format!("Routed {n} to the mixer"),
    };
    if added > 0 {
        message += &format!(", {added} added");
    }
    if inserts.len() < stems.len() {
        message += &format!(". No room for {} more", stems.len() - inserts.len());
    }
    Some(message)
}

/// The insert `stem` has to itself.
fn own(s: &State, stem: &Stem) -> Option<u16> {
    let t = s.project.channel(stem.channels[0])?.mixer_track;
    (t != 0 && t <= mixer::inserts(s)
        && s.project.channels.iter().all(|c| (c.mixer_track == t) == stem.channels.contains(&c.index)))
        .then_some(t)
}

/// The name and colour an insert takes: the playlist track's, or the channel's where it has none.
fn look(s: &State, stem: &Stem) -> (String, Option<Rgb>) {
    let row = s.project.channels.iter().position(|c| c.index == stem.channels[0]).unwrap_or_default();
    let track = stem.row.filter(|_| stem.whole).and_then(|row| track_info(s, row));
    let name = track.and_then(|t| t.name.clone()).filter(|n| !n.is_empty());
    (name.unwrap_or_else(|| rack::channel_name(s, row)), track.and_then(|t| t.color).or(s.project.channels[row].color))
}

/// Track `row` keeps `insert`: new takes go there, and in the Studio look what is dropped on it later does too, and the
/// two share their name and colour.
fn hold(s: &mut State, row: u16, insert: u16) {
    let studio = s.studio || attached_mixer::active(s);
    if studio && crate::playlist_links::instrument(s, row).is_none() {
        attached_mixer::bind(s, row, insert);
    }
    if let Some(track) = crate::playlist::arr_mut(s).tracks.get_mut(usize::from(row)) {
        if studio {
            track.attached_mixer = Some(insert);
        }
        track.comp = track.comp.map(|_| insert);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::rack::RCmd;
    use os_model::Note;
    use winit::keyboard::Key;

    fn wavs(dir: &tempfile::TempDir, count: u16) -> Vec<std::path::PathBuf> {
        (0..count).map(|k| {
            let path = dir.path().join(format!("Stem {k:02}.wav"));
            os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&path).unwrap(), 48_000, &[0.2; 960]).unwrap();
            path
        }).collect()
    }

    /// A new song with `count` audio files on a playlist track each, all on the Master, named and coloured, and
    /// selected; the playlist is in front.
    fn song(count: u16) -> (App, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None);
        let s = &mut app.state;
        *s.session.project = crate::app::default_project();
        for (k, path) in wavs(&dir, count).iter().enumerate() {
            crate::playlist::add_audio_clip_in(s, &path.to_string_lossy(), k as u16, 0, Some(0)).unwrap();
            s.project.channels.last_mut().unwrap().color = Some(Rgb::new(k as u8, 90, 200));
        }
        s.playlist.sel = (0..clips(s).len()).collect();
        s.selected_mixer = 0;
        s.raise(Win::Playlist);
        (app, dir)
    }

    fn press(app: &mut App, shift: bool) {
        app.shift = shift;
        app.key(&Key::Character("l".into()), true, false);
        app.shift = false;
    }

    /// The insert of every audio clip's channel, in track order.
    fn outputs(s: &State) -> Vec<u16> {
        s.project.channels.iter().filter(|c| c.kind == ChannelKind::AudioClip).map(|c| c.mixer_track).collect()
    }

    #[test]
    fn sixty_stems_go_to_the_mixer_with_one_key_and_come_back_with_one() {
        let (mut app, _files) = song(60);
        let s = &mut app.state;
        // In use: ML Sampler's insert, one with an effect, a bus another one sends to and those with a name.
        assert_eq!((s.project.channels[0].mixer_track, mixer::inserts(s)), (1, 16));
        mixer::track_mut(s, 2).unwrap().slots[0] = Some(crate::plugins::new_slot("ML Reverb"));
        mixer::track_mut(s, 3).unwrap().routes = vec![0, 4];
        for t in 14..=16 {
            mixer::track_mut(s, t).unwrap().name = Some("Reserved".into());
        }
        let before = s.project.clone();
        press(&mut app, false);
        let s = &app.state;
        let used = outputs(s);
        let expected: Vec<u16> = (5..14).chain(17..).take(60).collect();
        assert_eq!(used, expected, "free inserts first, then new ones");
        for (k, &t) in used.iter().enumerate() {
            let m = mixer::track(s, t).unwrap();
            assert_eq!((m.name.clone(), m.color), (Some(format!("Stem {k:02}")), Some(Rgb::new(k as u8, 90, 200))));
        }
        assert_eq!(s.project.mixer[..5], before.mixer[..5], "inserts in use stay as they are");
        assert_eq!(s.project.mixer[14..17], before.mixer[14..17]);
        assert_eq!(s.project.channels[0], before.channels[0], "ML Sampler was not selected");
        assert_eq!(s.message.as_deref(), Some("Routed 60 to the mixer, 51 added"));
        let after = s.project.clone();
        assert_eq!(crate::history::undo(&mut app.state).as_deref(), Some(NAME));
        assert_eq!(app.state.project, before);
        crate::history::redo(&mut app.state).unwrap();
        assert_eq!(app.state.project, after);
    }

    #[test]
    fn one_clip_goes_to_the_selected_insert_and_then_keeps_it() {
        let (mut app, _files) = song(3);
        let last = clips(&app.state).len() - 1;
        app.state.selected_mixer = 12;
        app.state.playlist.sel = vec![last];
        press(&mut app, false);
        assert_eq!(outputs(&app.state), [0, 0, 12]);
        // The insert of the clip before is in use now.
        app.state.playlist.sel = vec![0];
        press(&mut app, false);
        assert_eq!(outputs(&app.state), [13, 0, 12]);
        crate::playlist::arr_mut(&mut app.state).tracks[2].name = Some("Lead".into());
        app.state.playlist.sel = vec![last];
        app.state.selected_mixer = 0;
        press(&mut app, false);
        assert_eq!(outputs(&app.state), [13, 0, 12], "alone on its insert, it stays");
        assert_eq!(mixer::name(&app.state, 12), "Lead");
    }

    #[test]
    fn a_track_takes_all_its_clips_to_one_insert() {
        let (mut app, files) = song(3);
        let s = &mut app.state;
        let more = files.path().join("Stem 01.wav");
        crate::playlist::add_audio_clip_in(s, &more.to_string_lossy(), 0, 96 * 64, Some(0)).unwrap();
        let tracks = &mut crate::playlist::arr_mut(s).tracks;
        (tracks[0].name, tracks[0].color) = (Some("Drums".into()), Some(Rgb::new(1, 2, 3)));
        s.playlist.sel.clear();
        s.playlist.header_selection = vec![2, 0];
        press(&mut app, false);
        let s = &app.state;
        let used = outputs(s);
        assert_eq!((used[0], used[1]), (used[3], 0), "{used:?}");
        assert!(used[0] != 0 && used[0] < used[2], "top to bottom: {used:?}");
        let m = mixer::track(s, used[0]).unwrap();
        assert_eq!((m.name.as_deref(), m.color), (Some("Drums"), Some(Rgb::new(1, 2, 3))));
    }

    #[test]
    fn shift_lines_them_up_from_the_selected_insert() {
        let (mut app, _files) = song(4);
        press(&mut app, false);
        let s = &mut app.state;
        s.selected_mixer = 7;
        s.project.channels[0].mixer_track = 9;
        // A chain made ready for a stem.
        mixer::track_mut(s, 8).unwrap().slots[0] = Some(crate::plugins::new_slot("ML Reverb"));
        press(&mut app, true);
        assert_eq!(outputs(&app.state), [7, 8, 10, 11], "9 is another channel's");
        assert!(mixer::track(&app.state, 8).unwrap().slots[0].is_some());
        // With the Master selected nobody pointed at a chain: the row starts at the first free insert.
        let s = &mut app.state;
        s.selected_mixer = 0;
        mixer::track_mut(s, 1).unwrap().slots[0] = Some(crate::plugins::new_slot("ML Reverb"));
        press(&mut app, true);
        assert_eq!(outputs(&app.state), [6, 7, 8, 10]);
    }

    /// The mixer's own Ctrl+L took the rack's channel, ML Sampler in a new song, with clips selected.
    #[test]
    fn the_mixer_routes_the_clips_selected_in_the_playlist() {
        let (mut app, _files) = song(3);
        app.state.selected_channel = 0;
        app.state.raise(Win::Mixer);
        app.state.selected_mixer = 6;
        let sampler = app.state.project.channels[0].clone();
        press(&mut app, true);
        assert_eq!(outputs(&app.state), [6, 7, 8]);
        app.state.selected_mixer = 12;
        press(&mut app, false);
        assert_eq!(outputs(&app.state), [12; 3], "all to this one");
        assert_eq!(app.state.project.channels[0], sampler);
        // The rack's selection is the later one.
        app.state.raise(Win::ChannelRack);
        app.state.rack.select_only(0);
        app.state.raise(Win::Mixer);
        app.state.selected_mixer = 14;
        press(&mut app, false);
        assert_eq!((app.state.project.channels[0].mixer_track, outputs(&app.state)), (14, vec![12; 3]));
    }

    /// The empty ML Sampler of a new song went to the mixer whenever the clips were not selected any more or the rack
    /// had been opened.
    #[test]
    fn an_empty_sampler_never_goes_in_place_of_the_audio() {
        for window in [Win::Playlist, Win::ChannelRack, Win::PianoRoll, Win::Mixer] {
            for selected in [true, false] {
                let (mut app, _files) = song(3);
                if !selected {
                    app.state.playlist.sel.clear();
                    app.state.playlist.track = 1;
                }
                app.state.raise(window);
                app.state.raise(Win::Mixer);
                app.state.selected_mixer = 6;
                let sampler = app.state.project.channels[0].clone();
                press(&mut app, false);
                assert_eq!(outputs(&app.state), if selected { [6; 3] } else { [0, 6, 0] }, "{window:?}, selected {selected}");
                assert_eq!((&app.state.project.channels[0], app.state.session.pending_open), (&sampler, None));
            }
        }
        // Nothing selected, and nothing on the track clicked last.
        let (mut app, _files) = song(2);
        app.state.playlist.sel.clear();
        app.state.playlist.track = 40;
        app.state.raise(Win::Mixer);
        app.state.selected_mixer = 9;
        let before = app.state.project.clone();
        for spread in [false, true] {
            press(&mut app, spread);
            assert_eq!(app.state.message.take().as_deref(), Some(NOTHING));
            assert_eq!(app.state.project, before);
        }
        // A sampler that plays something, or is clicked in the rack, is a channel like any other.
        let ch = app.state.project.channels[0].index;
        crate::piano::pattern_mut(&mut app.state).notes = vec![Note { length: 24, ..Note::step(ch, 0) }];
        press(&mut app, false);
        assert_eq!(app.state.project.channels[0].mixer_track, 9);
        crate::piano::pattern_mut(&mut app.state).notes.clear();
        app.state.raise(Win::ChannelRack);
        app.state.rack.select_only(0);
        app.state.raise(Win::Mixer);
        app.state.selected_mixer = 11;
        press(&mut app, false);
        assert_eq!((app.state.project.channels[0].mixer_track, outputs(&app.state)), (11, vec![0, 0]));
    }

    #[test]
    fn the_rack_has_the_same_keys() {
        let (mut app, _files) = song(5);
        let s = &mut app.state;
        s.raise(Win::ChannelRack);
        s.rack.sel = [1, 3, 5].into();
        s.selected_mixer = 4;
        press(&mut app, true);
        assert_eq!(outputs(&app.state), [4, 0, 5, 0, 6]);
        assert_eq!(mixer::name(&app.state, 5), "Stem 02");
        app.state.rack.sel = (1..=5).collect();
        app.state.selected_mixer = 0;
        press(&mut app, false);
        assert_eq!(outputs(&app.state), [4, 2, 5, 3, 6], "the others keep theirs");
        crate::history::undo(&mut app.state).unwrap();
        assert_eq!(outputs(&app.state), [4, 0, 5, 0, 6]);
    }

    #[test]
    fn menus_send_the_others_selected_too() {
        let (mut app, _files) = song(4);
        let s = &app.state;
        let has = |items: &[PItem], of| {
            let all: Vec<_> = items.iter().chain(items.iter().flat_map(|i| &i.children)).map(|i| i.cmd.clone()).collect();
            [false, true].iter().all(|&line_up| all.contains(&Cmd::SendToMixer(of, line_up)))
        };
        assert!(has(&crate::playlist::clip_menu(s, 1, 0., 0.).items, Of::Clip(1)));
        assert!(has(&crate::playlist::track_menu(s, 1, 0., 0.).items, Of::Track(1)));
        assert!(has(&rack::mixer_menu(s, 1, None, 0., 0.).items, Of::Channel(1)));
        crate::playlist::run(&mut app, Cmd::SendToMixer(Of::Clip(1), false));
        assert_eq!(outputs(&app.state).iter().collect::<BTreeSet<_>>().len(), 4);
        app.state.playlist.sel = vec![0, 2];
        app.state.selected_mixer = 15;
        crate::playlist::run(&mut app, Cmd::SendToMixer(Of::Clip(1), true));
        assert_eq!(outputs(&app.state)[1], 15, "a clip outside the selection goes alone");
        let others = outputs(&app.state);
        crate::rack::run(&mut app, RCmd::AssignFree(1));
        assert_eq!(outputs(&app.state), others);
    }

    #[test]
    fn the_piano_roll_keeps_its_legato() {
        let (mut app, _files) = song(2);
        let s = &mut app.state;
        s.selected_channel = 0;
        let ch = s.project.channels[0].index;
        crate::piano::pattern_mut(s).notes = [0, 96].map(|at| Note { length: 24, ..Note::step(ch, at) }).into();
        s.piano.clear_selection();
        s.raise(Win::PianoRoll);
        press(&mut app, false);
        assert_eq!(crate::piano::pattern_mut(&mut app.state).notes[0].length, 96);
        assert_eq!(outputs(&app.state), [0, 0]);
    }

    #[test]
    fn a_clip_with_its_own_routing_or_a_locked_insert_stays() {
        let (mut app, _files) = song(2);
        let id = app.state.project.channels.last().unwrap().index;
        app.state.project.clip_fx_channels.push(id);
        press(&mut app, false);
        let used = outputs(&app.state);
        assert!(used[0] != 0 && used[1] == 0, "{used:?}");
        let steps = app.state.history.done();
        app.state.playlist.sel = vec![clips(&app.state).len() - 1];
        press(&mut app, false);
        assert_eq!(app.state.message.as_deref(), Some("Select audio clips, tracks or channels first"));
        mixer::track_mut(&mut app.state, used[0]).unwrap().edit_locked = true;
        app.state.playlist.sel = vec![0];
        press(&mut app, true);
        assert_eq!(app.state.message.as_deref(), Some("Unlock or unfreeze these tracks first"));
        assert_eq!((outputs(&app.state), app.state.history.done()), (used, steps));
    }

    /// The Studio look ties a playlist track to its insert.
    #[test]
    fn a_studio_track_keeps_the_insert_it_was_sent_to() {
        let (mut app, files) = song(3);
        app.state.studio = true;
        attached_mixer::toggle(&mut app);
        app.state.raise(Win::Playlist);
        press(&mut app, false);
        let used = outputs(&app.state);
        assert!(!used.contains(&0) && used.iter().collect::<BTreeSet<_>>().len() == 3, "{used:?}");
        app.state.selected_mixer = 9;
        press(&mut app, true);
        assert_eq!(outputs(&app.state), [9, 10, 11]);
        assert_eq!([0, 1, 2].map(|row| attached_mixer::owner(&app.state, row)), [Some(9), Some(10), Some(11)]);
        let more = files.path().join("Later.wav");
        std::fs::copy(files.path().join("Stem 00.wav"), &more).unwrap();
        crate::playlist::drop_audio_clip(&mut app.state, &more.to_string_lossy(), 1, 96 * 64).unwrap();
        assert_eq!(outputs(&app.state), [9, 10, 11, 10], "the next clip on it goes there too");
    }

    #[test]
    fn a_folder_sends_the_tracks_in_it() {
        let (mut app, _files) = song(4);
        let s = &mut app.state;
        let tracks = &mut crate::playlist::arr_mut(s).tracks;
        for clip in 0..4 {
            tracks[clip].grouped = (1..3).contains(&clip);
        }
        tracks[0].folder = true;
        s.playlist.sel.clear();
        s.playlist.header_selection = vec![0];
        press(&mut app, false);
        let used = outputs(&app.state);
        assert!(used[1] != 0 && used[2] > used[1], "{used:?}");
        assert_eq!((used[0], used[3]), (0, 0), "{used:?}");
    }

    #[test]
    fn take_lanes_stay_with_their_track() {
        let (mut app, _files) = song(3);
        let s = &mut app.state;
        crate::playlist::arr_mut(s).clips[1].track = 0;
        crate::comping::enable(s, 0);
        assert!(clips(s).iter().any(|c| c.track == 1), "a lane for each take");
        s.playlist.sel = (0..clips(s).len()).collect();
        press(&mut app, true);
        let used = outputs(&app.state);
        assert!(used[0] != 0 && used[0] == used[1] && used[2] > used[1], "{used:?}");
        assert_eq!(track_info(&app.state, 0).unwrap().comp, Some(used[0]));
    }

    #[test]
    fn stems_dropped_together_open_nothing_and_are_one_undo_step() {
        let (mut app, files) = song(0);
        app.state.raise(Win::ChannelRack);
        let before = app.state.project.clone();
        app.import_stems(wavs(&files, 12), 0, 0);
        assert_eq!(app.state.z.last(), Some(&Win::Playlist), "the keys are for what was dropped");
        assert_eq!(app.state.session.pending_open, None);
        assert_eq!(app.state.playlist.sel.len(), 12);
        let used = outputs(&app.state);
        assert!(!used.contains(&0) && used.iter().collect::<BTreeSet<_>>().len() == 12, "a mixer track each: {used:?}");
        assert_eq!((mixer::name(&app.state, used[4]).as_str(), app.state.message.as_deref()), ("Stem 04", Some("Imported 12 of 12 stems")));
        assert_eq!(app.state.project.channels[0], before.channels[0]);
        press(&mut app, false);
        assert_eq!(outputs(&app.state), used, "they are where the key would send them");
        assert_eq!(crate::history::undo(&mut app.state).as_deref(), Some("Import stems"));
        let s = &app.state;
        assert_eq!((s.project.channels.len(), &s.project.mixer, clips(s).len()), (before.channels.len(), &before.mixer, 0));
        // One sound by itself goes to the Master, as ever.
        app.import_stems(wavs(&files, 1), 0, 0);
        assert_eq!(outputs(&app.state), [0]);
    }

    /// They all went into ML Sampler, each in place of the one before.
    #[test]
    fn files_dropped_on_ml_sampler_get_a_channel_each() {
        let (mut app, files) = song(0);
        let paths: Vec<String> = wavs(&files, 12).iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let before = app.state.project.clone();
        app.samples_to_rack(paths.clone(), Some(0));
        let s = &app.state;
        let samples: Vec<_> = s.project.channels.iter().map(|c| c.sample_path.clone().unwrap()).collect();
        assert_eq!(samples, paths, "the empty sampler takes the first");
        assert_eq!((s.rack.sel.len(), s.z.last(), s.session.pending_open), (12, Some(&Win::ChannelRack), None));
        crate::history::undo(&mut app.state).unwrap();
        assert_eq!(app.state.project.channels.len(), before.channels.len());
        assert_eq!(app.state.project.channels[0].sample_path, None);
        // Onto a sampler in use: its sample stays.
        app.samples_to_rack(paths[..1].to_vec(), Some(0));
        app.samples_to_rack(paths[1..4].to_vec(), Some(0));
        let samples: Vec<_> = app.state.project.channels.iter().map(|c| c.sample_path.clone().unwrap()).collect();
        assert_eq!(samples, paths[..4]);
    }
}
