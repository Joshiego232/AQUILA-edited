// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Merging pattern clips and working on whole playlist tracks: Edit ▸ Merge pattern clips (Ctrl+G) and Merge similar
//! pattern clips (Shift+Ctrl+G), Merge automation clips (Ctrl+Alt+G), the track menu's Merge pattern clips and Clone..., Tools ▸ Clone selected playlist
//! track(s) (Shift+Ctrl+B), and the ▸ menu's Collapse / Expand all grouped tracks. Each is one undo step.
// spec: ui/playlist-merge-tracks.md

use os_model::{AutoMode, AutoPoint, ChannelKind, Clip, ClipSource};

use crate::app::State;
use crate::control::command::{ClipIn, Command, ControlIn, LockIn, NoteIn};
use crate::playlist::{ARRANGER_EDIT, merge::refusal};
use crate::edit::playlist::{arr_mut, clips, track_info};

/// What a merge works out before it applies: the clips it replaces, each group's start, end and track.
struct Plan {
    /// The merged clips' indexes, by group.
    groups: Vec<Vec<usize>>,
    /// The new pattern's notes (from the first group; every group plays the same).
    notes: Vec<NoteIn>,
    /// Its channel control points, placed as the notes are.
    controls: Vec<ControlIn>,
    /// The clips' span and track, by group.
    spans: Vec<(u32, u32, u16)>,
}

/// The pattern clips of `idx` that play (a muted clip is left as it is), sorted by position then track.
fn pattern_clips(s: &State, idx: &[usize]) -> Vec<usize> {
    let all = clips(&s.session);
    let mut v: Vec<usize> = idx
        .iter()
        .copied()
        .filter(|&i| all.get(i).is_some_and(|c| matches!(c.source, ClipSource::Pattern(_)) && !c.muted))
        .collect();
    v.sort_by_key(|&i| (all[i].position, all[i].track, i));
    v.dedup();
    v
}

/// How clip `c` sits in its group: pattern, position and track from the group's first clip, length, window, speed and
/// whether it is muted.
fn shape(c: &Clip, first: &Clip) -> (ClipSource, i64, i32, u32, Option<(f64, f64)>, f64, bool) {
    (
        c.source,
        i64::from(c.position) - i64::from(first.position),
        i32::from(c.track) - i32::from(first.track),
        c.length,
        c.window,
        c.pattern_rate(),
        c.muted,
    )
}

/// The groups elsewhere in the playlist laid out as `group` is (the same patterns, lengths and windows at the same
/// distances in time and tracks), none sharing a clip with another (§2).
fn similar(s: &State, group: &[usize]) -> Vec<Vec<usize>> {
    let all = clips(&s.session);
    let first = all[group[0]].clone();
    let want: Vec<_> = group.iter().map(|&i| shape(&all[i], &first)).collect();
    let mut used: Vec<usize> = group.to_vec();
    let mut found = Vec::new();
    let mut anchors: Vec<usize> =
        (0..all.len()).filter(|&j| !used.contains(&j) && shape(&all[j], &all[j]) == want[0]).collect();
    anchors.sort_by_key(|&j| (all[j].position, all[j].track));
    for a in anchors {
        if used.contains(&a) {
            continue;
        }
        let anchor = all[a].clone();
        let mut g = vec![a];
        for w in &want[1..] {
            let hit = (0..all.len()).find(|&j| !used.contains(&j) && !g.contains(&j) && shape(&all[j], &anchor) == *w);
            match hit {
                Some(j) => g.push(j),
                None => break,
            }
        }
        if g.len() == want.len() {
            used.extend(&g);
            found.push(g);
        }
    }
    found
}

/// The clips that play `source` become the selection: a merge leaves its result selected.
fn select_source(s: &mut State, source: ClipSource) {
    let on = clips(&s.session).iter().enumerate().filter(|(_, c)| c.source == source).map(|(i, _)| i).collect();
    s.playlist.sel = on;
}

/// What merging `group` makes, or why it cannot be merged.
fn plan(s: &State, group: Vec<usize>, everywhere: bool) -> Result<Plan, String> {
    if group.len() < 2 {
        return Err("Merge pattern clips: select two or more pattern clips".into());
    }
    let all = clips(&s.session);
    let mut groups = vec![group];
    if everywhere {
        groups.extend(similar(s, &groups[0]));
    }
    if let Some(why) = groups.iter().find_map(|g| refusal(s, g)) {
        return Err(why.into());
    }
    let played = crate::playlist::merge::pattern(s, &groups[0])?;
    let p = &s.session.project;
    let notes = played.notes.iter().filter_map(|note| {
        let channel = p.channels.iter().find(|x| x.index == note.channel)?;
        Some(NoteIn { id: None, ..NoteIn::of(note, channel.id.0) })
    }).collect();
    let controls = played.controls.iter()
        .map(|x| ControlIn { position: x.position, value: x.value, channel: None, param: None, kind: Some(x.kind), id: None })
        .collect();
    let spans = groups
        .iter()
        .map(|g| {
            let a = g.iter().map(|&i| all[i].position).min().unwrap_or(0);
            let b = g.iter().map(|&i| all[i].end()).max().unwrap_or(a);
            // The track of the earliest clip (the topmost of those starting first).
            (a, b, all[g[0]].track)
        })
        .collect();
    Ok(Plan { groups, notes, controls, spans })
}

/// Applies a merge: a new pattern numbered after the last holds the notes, and each group's clips give way to one
/// clip of it. One undo step. The new pattern's number, or what went wrong.
fn apply(s: &mut State, plan: Plan) -> Result<u16, String> {
    let p = &s.session.project;
    let top = p
        .patterns
        .iter()
        .map(|x| x.number)
        .chain(
            clips(&s.session).iter().filter_map(|c| if let ClipSource::Pattern(n) = c.source { Some(n) } else { None }),
        )
        .max()
        .unwrap_or(0);
    let number = top + 1;
    crate::playlist::clip_ids(s);
    let gone: Vec<usize> = plan.groups.iter().flatten().copied().collect();
    let Plan { notes, controls, spans, .. } = plan;
    let then = move |s: &State, r: &[serde_json::Value]| -> Vec<Command> {
        let Some(id) = r.first().and_then(|v| v["pattern"].as_u64()) else { return Vec::new() };
        let p = &s.session.project;
        let mut list: Vec<ClipIn> = clips(&s.session)
            .iter()
            .enumerate()
            .filter(|(i, _)| !gone.contains(i))
            .map(|(_, c)| ClipIn::of(c, p))
            .collect();
        for (a, b, track) in spans {
            let mut c = ClipIn::of(&Clip::new(a, (b - a).max(1), track, ClipSource::Pattern(number)), p);
            c.id = None;
            list.push(c);
        }
        let mut out = vec![Command::AddNotes { pattern: id as u32, notes }];
        if !controls.is_empty() {
            out.push(Command::SetControls { pattern: id as u32, controls });
        }
        out.push(Command::SetClips { clips: list });
        out
    };
    let first = vec![Command::AddPattern { name: None, color: None, number: Some(number) }];
    crate::control_ui::command_then(s, "Merge pattern clips", first, then)?;
    select_source(s, ClipSource::Pattern(number));
    Ok(number)
}

/// Edit ▸ Merge pattern clips (Ctrl+G, §1): the selected pattern clips become one clip of a new pattern that plays
/// what they played. With `everywhere` (Merge similar pattern clips, Shift+Ctrl+G, §2) every other group laid out
/// the same way becomes a clip of that pattern too. The message to show.
pub fn merge_selected(s: &mut State, everywhere: bool) -> Option<String> {
    let group = pattern_clips(s, &s.playlist.sel.clone());
    let plan = match plan(s, group, everywhere) {
        Ok(plan) => plan,
        Err(why) => return Some(why),
    };
    let n = plan.groups.len();
    let number = match apply(s, plan) {
        Ok(n) => n,
        Err(e) => return Some(e),
    };
    Some(if n > 1 {
        format!("Merged {n} places into pattern {number}")
    } else {
        format!("Merged into pattern {number}")
    })
}

/// The automation clips of `idx` that play (a muted clip is left as it is), sorted by position then track: the first
/// is the left-most (§2's starting point).
fn automation_clips(s: &State, idx: &[usize]) -> Vec<usize> {
    let all = clips(&s.session);
    let p = &s.session.project;
    let is_auto = |c: &Clip| match c.source {
        ClipSource::Channel(i) => {
            p.channels.iter().any(|x| x.index == i && x.kind == ChannelKind::Automation) && p.automation(i).is_some()
        }
        ClipSource::Pattern(_) => false,
    };
    let mut v: Vec<usize> = idx.iter().copied().filter(|&i| all.get(i).is_some_and(|c| is_auto(c) && !c.muted)).collect();
    v.sort_by_key(|&i| (all[i].position, all[i].track, i));
    v.dedup();
    v
}

/// The targets of the automation clip `c` plays.
fn clip_targets<'a>(s: &'a State, c: &Clip) -> &'a [u32] {
    match c.source {
        ClipSource::Channel(i) => s.session.project.automation(i).map_or(&[][..], |a| a.targets.as_slice()),
        ClipSource::Pattern(_) => &[],
    }
}

/// What the merged clip does with the clips' links (§2's question).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Links {
    /// The first (left-most) clip's.
    First,
    /// Every clip's, in the clips' order, each once.
    All,
    /// None: the merged clip is not linked.
    None,
}

/// The curve clips `group` (sorted, `automation_clips`) play, as one curve from the first clip's position, in beats.
/// Each clip plays from where the clips before it stop (an overlapped part goes to the earlier clip) to its end; its
/// part of its own curve is cut at both ends by a point holding the curve's value there. Between two clips that do not
/// touch, the value of the earlier one's end holds, then the curve jumps to the next one's start.
fn merged_points(s: &State, group: &[usize]) -> Vec<AutoPoint> {
    let p = &s.session.project;
    let all = clips(&s.session);
    let ppq = f64::from(p.ppq.max(1));
    let p0 = all[group[0]].position;
    let beat = |t: u32| f64::from(t - p0) / ppq;
    let mut out: Vec<AutoPoint> = Vec::new();
    let mut covered = p0;
    for &i in group {
        let c = &all[i];
        let ClipSource::Channel(ch) = c.source else { continue };
        let Some(pts) = p.automation(ch).map(|a| a.points.as_slice()).filter(|v| !v.is_empty()) else { continue };
        let (a, b) = (c.position.max(covered), c.end());
        if a >= b {
            continue;
        }
        covered = b;
        let w0 = c.window.filter(|w| w.0 >= 0.0).map_or(0.0, |w| w.0);
        let (from, to) = (w0 + f64::from(a - c.position) / ppq, w0 + f64::from(b - c.position) / ppq);
        let at = |x: f64| os_model::curve::value_at(pts, x).unwrap_or(0.0);
        // The hold over a gap: the last value up to this clip's start.
        if let Some(last) = out.last().copied() {
            if beat(a) > last.beat {
                out.push(AutoPoint::new(beat(a), last.value));
            }
        }
        if out.is_empty() {
            // The merged curve starts as the first clip's does.
            out.push(AutoPoint { beat: 0.0, value: at(from), tension: 0.0, mode: AutoMode::Single, id: os_model::Id::NONE, ..pts[0] });
        } else {
            out.push(AutoPoint::new(beat(a), at(from)));
        }
        for x in pts.iter().filter(|x| x.beat > from && x.beat < to) {
            out.push(AutoPoint { beat: beat(a) + x.beat - from, id: os_model::Id::NONE, ..*x });
        }
        // The cut end takes the shape of the segment it cuts (that of the next point; a flat one past the last).
        let mut end = AutoPoint::new(beat(b), at(to));
        if let Some(x) = pts.iter().find(|x| x.beat >= to) {
            (end.mode, end.tension) = (x.mode, x.tension);
        }
        out.push(end);
    }
    out
}

/// Applies a merge of automation clips `group` (sorted): a clone of the first clip's channel (its LFO, range and
/// name with " #2") holds the merged curve and the links `links` asks for, and one clip of it on the first clip's
/// track replaces the clips. One undo step. The message to show.
fn apply_automation(s: &mut State, group: &[usize], links: Links) -> Option<String> {
    crate::control_ui::settle_ids(s);
    let all = clips(&s.session);
    let first = all[group[0]].clone();
    let ClipSource::Channel(ch) = first.source else { return None };
    let channel = s.session.project.channels.iter().find(|c| c.index == ch)?.id.0;
    let points: Vec<_> = merged_points(s, group).iter().map(crate::control::command::PointIn::of).collect();
    let targets: Vec<u32> = match links {
        Links::First => clip_targets(s, &first).to_vec(),
        Links::All => {
            let mut v: Vec<u32> = Vec::new();
            for &i in group {
                for &t in clip_targets(s, &all[i]) {
                    if !v.contains(&t) {
                        v.push(t);
                    }
                }
            }
            v
        }
        Links::None => Vec::new(),
    };
    let start = first.position;
    let end = group.iter().map(|&i| all[i].end()).max().unwrap_or(start + 1);
    let gone = group.to_vec();
    let then = move |s: &State, r: &[serde_json::Value]| -> Vec<Command> {
        let Some(id) = r.first().and_then(|v| v["channel"].as_u64()).map(|v| v as u32) else { return Vec::new() };
        let p = &s.session.project;
        let Some(index) = p.channels.iter().find(|c| c.id.0 == id).map(|c| c.index) else { return Vec::new() };
        let mut list: Vec<ClipIn> = clips(&s.session)
            .iter()
            .enumerate()
            .filter(|(i, _)| !gone.contains(i))
            .map(|(_, c)| ClipIn::of(c, p))
            .collect();
        let mut c = ClipIn::of(&Clip::new(start, (end - start).max(1), first.track, ClipSource::Channel(index)), p);
        c.id = None;
        list.push(c);
        vec![
            Command::SetPoints { channel: id, points },
            Command::SetTargets { channel: id, targets },
            Command::SetClips { clips: list },
        ]
    };
    let before: Vec<u16> = s.session.project.channels.iter().map(|c| c.index).collect();
    let made = crate::control_ui::command_then(s, "Merge automation clips", vec![Command::CloneChannel { channel, at_end: true }], then);
    if let Err(e) = made {
        return Some(e);
    }
    if let Some(new) = s.session.project.channels.iter().map(|c| c.index).find(|i| !before.contains(i)) {
        select_source(s, ClipSource::Channel(new));
    }
    Some(format!("Merged {} automation clips", group.len()))
}

/// Edit ▸ Merge automation clips (Ctrl+Alt+G, §2): the selected automation clips become one clip, from the left-most
/// one. When they are on different tracks, or do not all drive the same targets, a question asks what to do with
/// their links first (`links_chosen`).
pub fn merge_automation(app: &mut crate::app::App) -> Option<String> {
    use crate::dialog::{spans, Answer, Kind, Msg, Then};
    let s = &app.state;
    let group = automation_clips(s, &s.playlist.sel);
    if group.len() < 2 {
        return Some("Merge automation clips: select two or more automation clips".into());
    }
    if let Some(why) = refusal(s, &group) {
        return Some(why.into());
    }
    let all = clips(&s.session);
    let one_track = group.iter().all(|&i| all[i].track == all[group[0]].track);
    let same_links = group.iter().all(|&i| clip_targets(s, &all[i]) == clip_targets(s, &all[group[0]]));
    if one_track && same_links {
        return apply_automation(&mut app.state, &group, Links::First);
    }
    let text = "The automation clips have different links. What should the merged clip do with them?";
    let m = Msg::new(Kind::Question, "Merge automation clips", spans(&[text]), &[Answer::Yes, Answer::No, Answer::Ok, Answer::Cancel], Then::MergeAutomation(group))
        .labelled(&["Keep first clip's links", "Merge all links", "Delete all links", "Cancel"]);
    app.show_msg(m);
    None
}

/// The links question's answer (`merge_automation`): Keep the first clip's links (Yes), Merge all links (No) or
/// Delete all links (Ok) merges clips `group`; Cancel (and the caption's ×) leaves them.
pub fn links_chosen(s: &mut State, group: &[usize], reply: &crate::dialog::Reply) -> Option<String> {
    use crate::dialog::{Answer, Reply};
    let links = match reply {
        Reply::Button(Answer::Yes) => Links::First,
        Reply::Button(Answer::No) => Links::All,
        Reply::Button(Answer::Ok) => Links::None,
        _ => return None,
    };
    // The clips still as they were asked about (the question is modal, so they are).
    if automation_clips(s, group).len() != group.len() {
        return None;
    }
    apply_automation(s, group, links)
}

/// The track menu's Merge pattern clips (§1): the pattern clips on track `t` (0-based).
pub fn merge_track(s: &mut State, t: u16) -> Option<String> {
    let on: Vec<usize> = clips(&s.session).iter().enumerate().filter(|(_, c)| c.track == t).map(|(i, _)| i).collect();
    let group = pattern_clips(s, &on);
    if group.len() < 2 {
        return None;
    }
    let plan = match plan(s, group, false) {
        Ok(plan) => plan,
        Err(why) => return Some(why),
    };
    Some(match apply(s, plan) {
        Ok(number) => format!("Merged into pattern {number}"),
        Err(e) => e,
    })
}

/// Clone... (track menu) and Tools ▸ Clone selected playlist track(s) (Shift+Ctrl+B, §3): each track of `tracks`
/// (0-based) gets a copy right below it, with its name, colour and clips (the clips play the same sources). One undo
/// step.
pub fn clone_tracks(s: &mut State, tracks: &[u16]) -> Option<String> {
    let mut ts: Vec<u16> = tracks.iter().copied().filter(|&t| t + 1 < crate::playlist::TRACKS).collect();
    ts.sort_unstable();
    ts.dedup();
    if ts.is_empty() {
        return Some("Clone tracks: select a clip on each track to clone".into());
    }
    crate::playlist::clip_ids(s);
    let infos: Vec<(os_model::PlaylistTrack, bool)> = ts
        .iter()
        .map(|&t| {
            let info = track_info(&s.session, t).cloned().unwrap_or_else(|| os_model::PlaylistTrack::new(u32::from(t) + 1));
            // The clone sits right below: in the original's group when the original is a member of one or leads one
            // (an ungrouped track there would take the leader's members over).
            let grouped = info.grouped || track_info(&s.session, t + 1).is_some_and(|n| n.grouped);
            (info, grouped)
        })
        .collect();
    crate::playlist::snapshot(s);
    let first = clips(&s.session).len();
    let mut copies = Vec::new();
    for (k, (&t, (info, grouped))) in ts.iter().zip(infos.iter()).enumerate() {
        let clone_row = t + k as u16 + 1;
        let source_row = clone_row - 1;
        crate::playlist::insert_track(s, clone_row);
        {
            let tr = &mut arr_mut(&mut s.session).tracks[usize::from(clone_row)];
            tr.name = info.name.clone();
            tr.color = info.color;
            tr.enabled = info.enabled;
            tr.grouped = *grouped;
            tr.perf = info.perf;
            tr.clip_lock = info.clip_lock;
        }
        for mut c in clips(&s.session).iter().filter(|c| c.track == source_row).cloned().collect::<Vec<_>>() {
            c.track = clone_row;
            c.set_id(0);
            c.compound = None;
            copies.push(c);
        }
    }
    let n = ts.len();
    arr_mut(&mut s.session).clips.extend(copies);
    crate::playlist::regroup_copies(s, first);
    s.piano.dirty = true;
    s.session.dirty = true;
    Some(if n == 1 { "Cloned 1 track".into() } else { format!("Cloned {n} tracks") })
}

/// The tracks Shift+Ctrl+B clones: those of the selected clips.
pub fn selected_tracks(s: &State) -> Vec<u16> {
    let all = clips(&s.session);
    s.playlist.sel.iter().filter_map(|&i| all.get(i)).map(|c| c.track).collect()
}

/// The ▸ menu's Collapse all grouped tracks / Expand all grouped tracks (§4): every group's collapsed state. One undo
/// step when one changes.
pub fn collapse_all(s: &mut State, collapse: bool) -> bool {
    let leads: Vec<u16> = (0..crate::playlist::TRACKS)
        .filter(|&t| {
            crate::edit::playlist::is_group_track(&s.session, t)
                && track_info(&s.session, t).is_some_and(|x| x.collapsed != collapse)
        })
        .collect();
    if leads.is_empty() {
        return false;
    }
    crate::edit::playlist::snapshot(&mut s.session);
    let arr = crate::edit::playlist::arr_mut(&mut s.session);
    for t in leads {
        arr.tracks[usize::from(t)].collapsed = collapse;
    }
    s.session.dirty = true;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::playlist::{options_menu, run, track_menu, PItem};
use crate::edit::playlist::{arr_mut};
    use os_model::{Note, Pattern};

    /// Patterns 1 (a note at 0 and 96) and 2 (a note at 48), clips: 1 at 0 and 2 at 384 on track 0, the same pair
    /// again at 1536 on track 3, and a lone pattern 1 clip at 3072.
    fn app() -> App {
        let mut app = App::new(None);
        let mut p = crate::projects::test_project();
        let ch = p.channels[0].index;
        p.patterns = vec![
            Pattern { number: 1, notes: vec![Note::step(ch, 0), Note::step(ch, 96)], ..Pattern::default() },
            Pattern { number: 2, notes: vec![Note::step(ch, 48)], ..Pattern::default() },
        ];
        app.state.session.project = crate::locked::Locked::new(p);
        app.state.session.control.settle(app.state.session.project.get_mut());
        arr_mut(&mut app.state.session).clips = vec![
            Clip::new(0, 384, 0, ClipSource::Pattern(1)),
            Clip::new(384, 384, 0, ClipSource::Pattern(2)),
            Clip::new(1536, 384, 3, ClipSource::Pattern(1)),
            Clip::new(1920, 384, 3, ClipSource::Pattern(2)),
            Clip::new(3072, 384, 5, ClipSource::Pattern(1)),
        ];
        app.state.playlist.sel = vec![0, 1];
        app
    }

    fn layout(app: &App) -> Vec<(u32, u32, u16, ClipSource)> {
        let mut v: Vec<_> =
            clips(&app.state.session).iter().map(|c| (c.position, c.length, c.track, c.source)).collect();
        v.sort_by_key(|x| (x.0, x.2));
        v
    }

    /// Ctrl+G: the two selected clips become one clip of new pattern 3, holding both patterns' notes where they
    /// played; one undo step.
    #[test]
    fn merge_pattern_clips() {
        let mut app = app();
        let key = winit::keyboard::Key::Character("g".into());
        assert!(crate::playlist::key(&mut app, &key, true, false));
        let l = layout(&app);
        assert_eq!(app.state.message, Some("Merged into pattern 3".into()));
        assert!(l.contains(&(0, 768, 0, ClipSource::Pattern(3))), "{l:?}");
        assert_eq!(l.len(), 4);
        let pat = app.state.session.project.pattern(3).expect("pattern 3");
        assert_eq!(pat.notes.iter().map(|n| n.position).collect::<Vec<_>>(), [0, 96, 384 + 48]);
        crate::history_ui::undo(&mut app.state);
        assert_eq!(layout(&app).len(), 5);
        assert!(app.state.session.project.pattern(3).is_none());
    }

    /// A merge carries the patterns' control points as it carries their notes; a muted clip is not merged, and a
    /// group with a muted clip is not like one without.
    #[test]
    fn merge_carries_control_points_and_leaves_muted_clips() {
        use os_model::ControlPoint;
        let mut app = app();
        {
            let p = app.state.session.project.get_mut();
            let ch = p.channels[0].index;
            p.patterns[0].controls = vec![ControlPoint::new(0, ch, ControlPoint::PAN, 100), ControlPoint::new(500, ch, ControlPoint::PAN, 200)];
            p.patterns[1].controls = vec![ControlPoint::new(48, ch, ControlPoint::VOLUME, 6400)];
            arr_mut(&mut app.state.session).clips[3].muted = true;
        }
        app.state.session.control.settle(app.state.session.project.get_mut());
        assert_eq!(merge_selected(&mut app.state, true), Some("Merged into pattern 3".into()), "the muted pair is not alike");
        let pat = app.state.session.project.pattern(3).expect("pattern 3");
        // Pattern 1's point at 500 is past its clip's end.
        assert_eq!(pat.controls.iter().map(|c| (c.position, c.param(), c.value)).collect::<Vec<_>>(), [(0, ControlPoint::PAN, 100), (384 + 48, ControlPoint::VOLUME, 6400)]);
        // The muted clip on its own is not merged.
        app.state.playlist.sel = (0..clips(&app.state.session).len()).filter(|&i| clips(&app.state.session)[i].track == 3).collect();
        assert_eq!(app.state.playlist.sel.len(), 2);
        assert_eq!(merge_selected(&mut app.state, false), Some("Merge pattern clips: select two or more pattern clips".into()));
    }

    /// Shift+Ctrl+G: the same pair laid out alike on another track becomes a clip of the merged pattern too; the lone
    /// clip stays.
    #[test]
    fn merge_similar_pattern_clips() {
        let mut app = app();
        app.shift = true;
        assert!(crate::playlist::key(&mut app, &winit::keyboard::Key::Character("G".into()), true, false));
        let l = layout(&app);
        assert_eq!(
            l,
            [
                (0, 768, 0, ClipSource::Pattern(3)),
                (1536, 768, 3, ClipSource::Pattern(3)),
                (3072, 384, 5, ClipSource::Pattern(1))
            ]
        );
    }

    fn find_item<'a>(items: &'a [PItem], label: &str) -> Option<&'a PItem> {
        items.iter().find_map(|i| if i.label == label { Some(i) } else { find_item(&i.children, label) })
    }

    /// The Edit menu lists both merges with FL's keys; the track menu merges the track's pattern clips.
    #[test]
    fn menus() {
        let mut app = app();
        let pop = options_menu(&app.state, 0.0, 0.0);
        let edit = &pop.items.iter().find(|i| i.label == "Edit").unwrap().children;
        let keys: Vec<(&str, &str)> =
            edit.iter().filter(|i| i.label.starts_with("Merge")).map(|i| (i.label.as_ref(), i.key)).collect();
        assert_eq!(
            keys,
            [
                ("Merge pattern clips", "Ctrl+G"),
                ("Merge similar pattern clips", "Shift+Ctrl+G"),
                ("Merge automation clips", "Ctrl+Alt+G")
            ]
        );
        let m = track_menu(&app.state, 3, 0.0, 0.0);
        let merge = find_item(&m.items, "Merge pattern clips").expect("track entry").cmd.clone();
        run(&mut app, merge);
        assert!(layout(&app).contains(&(1536, 768, 3, ClipSource::Pattern(3))));
    }

    /// Automation clip channels Tempo (0 to 1 over 4 beats) and Swing (1 to 0 over 4 beats); their channel indexes and
    /// the PPQ. No clips.
    fn auto_app() -> (App, u16, u16, u32) {
        let mut app = App::new(None);
        app.state.session.project = crate::locked::Locked::new(crate::projects::test_project());
        app.state.session.control.settle(app.state.session.project.get_mut());
        let tempo = crate::playlist::automation_channel(&mut app.state, os_model::target::TEMPO, "Tempo", vec![AutoPoint::new(0.0, 0.0), AutoPoint::new(4.0, 1.0)]);
        let swing = crate::playlist::automation_channel(&mut app.state, os_model::target::MAIN_SWING, "Swing", vec![AutoPoint::new(0.0, 1.0), AutoPoint::new(4.0, 0.0)]);
        app.state.session.control.settle(app.state.session.project.get_mut());
        let p = &app.state.session.project;
        let (a, b) = (p.channels[tempo].index, p.channels[swing].index);
        let ppq = u32::from(p.ppq);
        arr_mut(&mut app.state.session).clips.clear();
        (app, a, b, ppq)
    }

    /// The merged clip (the only one left) and its curve as (beat, value) and targets.
    fn merged(app: &App) -> (Clip, Vec<(f64, f64)>, Vec<u32>) {
        let all = clips(&app.state.session);
        assert_eq!(all.len(), 1, "{all:?}");
        let ClipSource::Channel(ch) = all[0].source else { panic!("not an automation clip") };
        let a = app.state.session.project.automation(ch).expect("automation");
        let pts = a.points.iter().map(|p| (p.beat, (p.value * 1000.0).round() / 1000.0)).collect();
        (all[0].clone(), pts, a.targets.clone())
    }

    /// Ctrl+Alt+G: two clips of the Tempo curve on one track (beats 0-2, and beats 2-4 of it) become one clip of a new
    /// channel playing the whole curve, with Tempo's link; no question. One undo step.
    #[test]
    fn merge_automation_clips_on_one_track() {
        let (mut app, tempo, _, ppq) = auto_app();
        let channels = app.state.session.project.channels.len();
        {
            let mut second = Clip::new(2 * ppq, 2 * ppq, 0, ClipSource::Channel(tempo));
            second.window = Some((2.0, 4.0));
            arr_mut(&mut app.state.session).clips = vec![Clip::new(0, 2 * ppq, 0, ClipSource::Channel(tempo)), second];
        }
        app.state.playlist.sel = vec![0, 1];
        assert!(crate::playlist::key(&mut app, &winit::keyboard::Key::Character("g".into()), true, true));
        assert!(app.state.dialogs.is_empty());
        assert_eq!(app.state.message, Some("Merged 2 automation clips".into()));
        let (c, pts, targets) = merged(&app);
        assert_eq!((c.position, c.length, c.track), (0, 4 * ppq, 0));
        assert_ne!(c.source, ClipSource::Channel(tempo));
        assert_eq!(pts, [(0.0, 0.0), (2.0, 0.5), (2.0, 0.5), (4.0, 1.0)]);
        assert_eq!(targets, [os_model::target::TEMPO]);
        assert_eq!(app.state.session.project.channels.len(), channels + 1);
        crate::history_ui::undo(&mut app.state);
        assert_eq!(clips(&app.state.session).len(), 2);
        assert_eq!(app.state.session.project.channels.len(), channels);
    }

    /// Clips on different tracks: the question asks about the links. Merge all links drives both targets; the gap
    /// between the clips holds the first one's last value; the merged clip sits on the left-most clip's track. Delete
    /// all links leaves the clip unlinked; Cancel merges nothing.
    #[test]
    fn merge_automation_clips_asks_about_links() {
        use crate::dialog::{Answer, Body, Reply};
        let (mut app, tempo, swing, ppq) = auto_app();
        let place = |app: &mut App| {
            arr_mut(&mut app.state.session).clips = vec![
                Clip::new(4 * ppq, 2 * ppq, 2, ClipSource::Channel(swing)),
                Clip::new(0, 2 * ppq, 1, ClipSource::Channel(tempo)),
            ];
            app.state.playlist.sel = vec![0, 1];
        };
        let ask = |app: &mut App, answer: Answer| {
            let pop = options_menu(&app.state, 0.0, 0.0);
            let edit = &pop.items.iter().find(|i| i.label == "Edit").unwrap().children;
            let item = edit.iter().find(|i| i.label == "Merge automation clips").expect("entry");
            assert!(item.enabled, "the entry works");
            run(app, item.cmd.clone());
            let m = app.state.dialogs.pop().expect("the links question");
            let Body::Msg(m) = m.body else { panic!("a message box") };
            assert_eq!(m.labels, ["Keep first clip's links", "Merge all links", "Delete all links", "Cancel"]);
            app.dialog_done(m.then, Reply::Button(answer));
        };
        place(&mut app);
        ask(&mut app, Answer::Cancel);
        assert_eq!(clips(&app.state.session).len(), 2);
        ask(&mut app, Answer::No);
        let (c, pts, targets) = merged(&app);
        assert_eq!((c.position, c.length, c.track), (0, 6 * ppq, 1));
        assert_eq!(pts, [(0.0, 0.0), (2.0, 0.5), (4.0, 0.5), (4.0, 1.0), (6.0, 0.5)]);
        assert_eq!(targets, [os_model::target::TEMPO, os_model::target::MAIN_SWING]);
        crate::history_ui::undo(&mut app.state);
        place(&mut app);
        ask(&mut app, Answer::Ok);
        assert!(merged(&app).2.is_empty());
        crate::history_ui::undo(&mut app.state);
        place(&mut app);
        ask(&mut app, Answer::Yes);
        assert_eq!(merged(&app).2, [os_model::target::TEMPO]);
    }

    /// Shift+Ctrl+B clones the selected clips' track right below it, with its name and clips; the tracks below move
    /// down. One undo step. The track menu has Clone....
    #[test]
    fn clone_track() {
        let mut app = app();
        arr_mut(&mut app.state.session).tracks[0].name = Some("Drums".into());
        app.state.playlist.sel = vec![0];
        app.shift = true;
        assert!(crate::playlist::key(&mut app, &winit::keyboard::Key::Character("B".into()), true, false));
        let l = layout(&app);
        assert!(
            l.contains(&(0, 384, 1, ClipSource::Pattern(1))) && l.contains(&(384, 384, 1, ClipSource::Pattern(2))),
            "{l:?}"
        );
        assert!(l.contains(&(1536, 384, 4, ClipSource::Pattern(1))), "track 3 moved down");
        assert_eq!(track_info(&app.state.session, 1).and_then(|t| t.name.clone()).as_deref(), Some("Drums"));
        crate::history_ui::undo(&mut app.state);
        assert_eq!(layout(&app).len(), 5);
        assert!(find_item(&track_menu(&app.state, 0, 0.0, 0.0).items, "Clone...").is_some());
    }

    /// A clone keeps the track's state (on or off, performance settings, clip lock) and its group: a clone of a member
    /// or of a group's leader is a member of that group. Grouped clips' copies form a new group of their own.
    #[test]
    fn clone_keeps_track_state_and_groups() {
        let mut app = app();
        {
            let arr = arr_mut(&mut app.state.session);
            arr.tracks[0].enabled = false;
            arr.tracks[0].perf.motion = 2;
            arr.tracks[0].clip_lock = Some(ClipSource::Pattern(2));
            arr.tracks[4].grouped = true; // track 5 is a member of track 4's group
            arr.clips[2].set_group(7);
            arr.clips[3].set_group(7);
        }
        // Track 1 (muted) and track 4 (leads a group).
        app.state.playlist.sel = vec![0, 2];
        assert_eq!(clone_tracks(&mut app.state, &[0, 3]), Some("Cloned 2 tracks".into()));
        let t = |k: u16| track_info(&app.state.session, k).unwrap().clone();
        assert!(!t(1).enabled && t(1).perf.motion == 2 && t(1).clip_lock == Some(ClipSource::Pattern(2)), "{:?}", t(1));
        assert!(!t(1).grouped, "track 1 is not in a group");
        // Track 4 is now track 5; its clone track 6 and the old member track 7 are both in its group.
        assert!(!t(4).grouped && t(5).grouped && t(6).grouped);
        let all = clips(&app.state.session);
        let copies: Vec<u16> = all.iter().filter(|c| c.track == 5).map(Clip::group).collect();
        assert_eq!(copies.len(), 2);
        assert!(copies[0] == copies[1] && copies[0] != 7 && copies[0] != 0, "{copies:?}");
        assert!(all.iter().filter(|c| c.track == 4).all(|c| c.group() == 7));
    }

    /// Cloning a track keeps the instrument lanes on the tracks that own them, and copies every clip setting:
    /// stretch, range gain, name, colour and its own automation.
    #[test]
    fn clone_keeps_lane_bindings_and_clip_settings() {
        let mut app = app();
        let arr = app.state.session.project.arrangement().unwrap().number;
        app.state.session.project.instrument_lanes = vec![(0, arr, 0, 1), (1, arr, 1, 1), (2, arr, 2, 1)];
        {
            let all = arr_mut(&mut app.state.session);
            all.clips[0].pattern_speed = 0.5;
            all.clips[0].gain_regions = vec![os_model::ClipGainRegion { start: 0.0, end: 96.0, db: -6.0 }];
            all.clips[0].name = Some("Looped".into());
            all.clips[0].color = Some(os_model::Rgb { r: 0x12, g: 0x34, b: 0x56 });
            all.clips[0].independent_automation = true;
        }
        let orig = clips(&app.state.session)[0].clone();
        assert_eq!(clone_tracks(&mut app.state, &[0]), Some("Cloned 1 track".into()));
        let lanes: Vec<(u16, u16)> = app.state.session.project.instrument_lanes.iter().map(|v| (v.2, v.0)).collect();
        assert_eq!(lanes, vec![(0, 0), (2, 1), (3, 2)], "lanes stay with their instruments");
        let copy = clips(&app.state.session).into_iter().find(|c| c.track == 1 && c.position == orig.position).expect("copy on the clone");
        assert_eq!(copy.pattern_speed, 0.5, "stretch copied");
        assert_eq!(copy.gain_regions, orig.gain_regions, "range gain copied");
        assert_eq!(copy.name, orig.name, "name copied");
        assert_eq!(copy.color, orig.color, "colour copied");
        assert!(copy.independent_automation, "independent automation copied");
    }

    /// Moving a track past a folder or a group keeps the whole family intact; a member at the edge of its
    /// group stays put. The track menu and Shift+wheel over the headers both move the same way.
    #[test]
    fn moving_tracks_keeps_folders_and_groups_together() {
        let mut app = app();
        arr_mut(&mut app.state.session).clips.clear();
        {
            let arr = arr_mut(&mut app.state.session);
            for (i, name) in ["Vox", "Guitars", "Gtr 1", "Gtr 2", "Bass"].into_iter().enumerate() {
                arr.tracks[i].name = Some(name.into());
                arr.tracks[i].grouped = false;
                arr.tracks[i].folder = false;
            }
            arr.tracks[1].folder = true;
            arr.tracks[2].grouped = true;
            arr.tracks[3].grouped = true;
        }
        let names = |app: &App| -> Vec<(String, bool, bool)> {
            (0..6).map(|i| {
                let t = track_info(&app.state.session, i).unwrap();
                (t.name.clone().unwrap_or_default(), t.grouped, t.folder)
            }).collect()
        };
        // A loose track passes the whole folder below it.
        run(&mut app, crate::playlist::Cmd::TrackDown(0));
        assert_eq!(names(&app)[..5], [
            ("Guitars".into(), false, true),
            ("Gtr 1".into(), true, false),
            ("Gtr 2".into(), true, false),
            ("Vox".into(), false, false),
            ("Bass".into(), false, false),
        ]);
        crate::history_ui::undo(&mut app.state);
        // The folder header moves as one block past the family below it.
        run(&mut app, crate::playlist::Cmd::TrackDown(1));
        assert_eq!(names(&app)[..5], [
            ("Vox".into(), false, false),
            ("Bass".into(), false, false),
            ("Guitars".into(), false, true),
            ("Gtr 1".into(), true, false),
            ("Gtr 2".into(), true, false),
        ]);
        crate::history_ui::undo(&mut app.state);
        // A member at the top edge of its group stays where it is.
        let before = names(&app);
        run(&mut app, crate::playlist::Cmd::TrackUp(2));
        assert_eq!(names(&app), before);
        // Shift+wheel over the folder's header moves its whole family too.
        app.state.playlist.sel.clear();
        app.state.playlist.track = 1;
        crate::playlist::shift_tracks(&mut app.state, 1);
        assert_eq!(names(&app)[..5], [
            ("Vox".into(), false, false),
            ("Bass".into(), false, false),
            ("Guitars".into(), false, true),
            ("Gtr 1".into(), true, false),
            ("Gtr 2".into(), true, false),
        ]);
    }

    /// Inserting above a grouped row keeps the new row in the same group; inserting above a take lane
    /// puts the new track above the group's leader.
    #[test]
    fn insert_track_does_not_take_a_groups_members() {
        let mut app = app();
        arr_mut(&mut app.state.session).clips.clear();
        {
            let arr = arr_mut(&mut app.state.session);
            arr.tracks[0].name = Some("Drums".into());
            arr.tracks[0].folder = true;
            arr.tracks[1].name = Some("Kick".into());
            arr.tracks[1].grouped = true;
            arr.tracks[2].name = Some("Snare".into());
            arr.tracks[2].grouped = true;
            arr.tracks[3].name = Some("Hat".into());
            arr.tracks[3].grouped = true;
        }
        run(&mut app, crate::playlist::Cmd::TrackInsert(2));
        assert_eq!(track_info(&app.state.session, 3).unwrap().name.as_deref(), Some("Snare"));
        assert_eq!(track_info(&app.state.session, 4).unwrap().name.as_deref(), Some("Hat"));
        assert!(track_info(&app.state.session, 2).unwrap().grouped);
        assert_eq!(crate::playlist::group_track(&app.state, 3), Some(0));
        assert_eq!(crate::playlist::group_track(&app.state, 4), Some(0));

        crate::history_ui::undo(&mut app.state);
        {
            let arr = arr_mut(&mut app.state.session);
            arr.tracks[0].name = Some("Vox".into());
            arr.tracks[0].comp = Some(0);
            arr.tracks[0].folder = false;
            arr.tracks[1].name = Some("Take 1".into());
            arr.tracks[1].grouped = true;
            arr.tracks[2].name = Some("Take 2".into());
            arr.tracks[2].grouped = true;
            arr.tracks[3].grouped = false;
        }
        run(&mut app, crate::playlist::Cmd::TrackInsert(2));
        assert_eq!(track_info(&app.state.session, 1).unwrap().name.as_deref(), Some("Vox"));
        assert_eq!(track_info(&app.state.session, 2).unwrap().name.as_deref(), Some("Take 1"));
        assert_eq!(track_info(&app.state.session, 3).unwrap().name.as_deref(), Some("Take 2"));
        assert_eq!(crate::comping::parent(&app.state, 3), Some(1));
        assert_eq!(crate::comping::parent(&app.state, 2), Some(1));
    }

    /// A pasted clip keeps its own pattern or channel through renumbering, and is skipped when that source is gone.
    #[test]
    fn pasted_clips_follow_their_source_id_and_skip_deleted_ones() {
        let mut first = app();
        first.state.session.project.patterns = (1..=4).map(|n| Pattern { number: n, ..Pattern::default() }).collect();
        arr_mut(&mut first.state.session).clips = vec![Clip::new(0, 384, 0, ClipSource::Pattern(3))];
        first.state.playlist.sel = vec![0];
        run(&mut first, crate::playlist::Cmd::Copy);
        crate::patterns::renumber(&mut first.state, |n| if n == 1 { None } else { Some(n - 1) });
        first.state.playlist.pos = 1000;
        run(&mut first, crate::playlist::Cmd::Paste);
        let pasted = clips(&first.state.session).last().unwrap().clone();
        assert_eq!(pasted.source, ClipSource::Pattern(2));

        let mut app2 = app();
        arr_mut(&mut app2.state.session).clips = vec![Clip::new(0, 384, 0, ClipSource::Pattern(1))];
        app2.state.playlist.sel = vec![0];
        run(&mut app2, crate::playlist::Cmd::Copy);
        crate::patterns::renumber(&mut app2.state, |n| if n == 1 { None } else { Some(n) });
        app2.state.playlist.pos = 1000;
        run(&mut app2, crate::playlist::Cmd::Paste);
        assert_eq!(clips(&app2.state.session).len(), 0);
    }

    /// Reset empty tracks clears loose empty rows but keeps folders, group members, comps, frozen, locked,
    /// audio-mode, attached and instrument-bound rows.
    #[test]
    fn reset_empty_tracks_keeps_folders_and_protected_rows() {
        let mut app = app();
        arr_mut(&mut app.state.session).clips.clear();
        let number = app.state.session.project.arrangement().unwrap().number;
        app.state.session.project.instrument_lanes = vec![(0, number, 6, 1)];
        {
            let arr = arr_mut(&mut app.state.session);
            for i in 0..8 {
                arr.tracks[i].folder = false;
                arr.tracks[i].grouped = false;
                arr.tracks[i].comp = None;
                arr.tracks[i].frozen = None;
                arr.tracks[i].locked = false;
                arr.tracks[i].attached_mixer = None;
                arr.tracks[i].mode = os_model::PlaylistTrackMode::Legacy;
                arr.tracks[i].name = None;
                arr.tracks[i].color = None;
            }
            arr.tracks[0].name = Some("Drums".into());
            arr.tracks[0].folder = true;
            arr.tracks[0].color = Some(os_model::Rgb::new(1, 2, 3));
            arr.tracks[1].name = Some("Kick".into());
            arr.tracks[1].grouped = true;
            arr.tracks[2].name = Some("Snare".into());
            arr.tracks[2].grouped = true;
            arr.tracks[3].name = Some("Hat".into());
            arr.tracks[3].grouped = true;
            arr.tracks[4].name = Some("Rec".into());
            arr.tracks[4].mode = os_model::PlaylistTrackMode::Audio;
            arr.tracks[4].attached_mixer = Some(1);
            arr.tracks[5].name = Some("Empty".into());
            arr.tracks[6].name = Some("Bound".into());
        }
        {
            let arr = arr_mut(&mut app.state.session);
            arr.clips = vec![
                Clip::new(0, 384, 1, ClipSource::Pattern(1)),
                Clip::new(0, 384, 3, ClipSource::Pattern(1)),
            ];
        }
        run(&mut app, crate::playlist::Cmd::ResetEmptyTracks);
        let info = |i: u16| track_info(&app.state.session, i).unwrap();
        assert_eq!(info(0).name.as_deref(), Some("Drums"));
        assert!(info(0).folder);
        assert_eq!(info(0).color, Some(os_model::Rgb::new(1, 2, 3)));
        assert_eq!(info(2).name.as_deref(), Some("Snare"));
        assert!(info(2).grouped);
        assert_eq!(crate::playlist::group_track(&app.state, 1), Some(0));
        assert_eq!(crate::playlist::group_track(&app.state, 2), Some(0));
        assert_eq!(crate::playlist::group_track(&app.state, 3), Some(0));
        assert_eq!(info(4).name.as_deref(), Some("Rec"));
        assert_eq!(info(4).mode, os_model::PlaylistTrackMode::Audio);
        assert_eq!(info(4).attached_mixer, Some(1));
        assert_eq!(info(6).name.as_deref(), Some("Bound"));
        assert_eq!(info(5).name, None);
    }

    /// Quick quantize and duplicate count bars from the time signature in force at the clip.
    #[test]
    fn quantize_and_duplicate_follow_time_signature_markers() {
        let mut app = app();
        let ppq = u32::from(app.state.session.project.ppq);
        crate::playlist::add_marker(
            &mut app.state,
            os_model::TimeMarker {
                kind: os_model::TimeMarker::SIGNATURE,
                numerator: 3,
                denominator: 4,
                ..os_model::TimeMarker::new(3072, "3/4")
            },
        );
        app.state.playlist.snap = crate::snap::EditorSnap::Grid(crate::playlist::Snap::Bar);
        {
            let arr = arr_mut(&mut app.state.session);
            arr.clips = vec![
                Clip::new(3072, 3 * ppq, 0, ClipSource::Pattern(1)),
                Clip::new(3360, 3 * ppq, 0, ClipSource::Pattern(1)),
            ];
        }
        app.state.playlist.sel.clear();
        let message = run(&mut app, crate::playlist::Cmd::QuantizeStarts).unwrap();
        assert!(message.contains("already starts on the grid"), "{message}");

        {
            let arr = arr_mut(&mut app.state.session);
            arr.clips = vec![Clip::new(3072, 3 * ppq, 0, ClipSource::Pattern(1))];
        }
        app.state.playlist.sel = vec![0];
        app.state.project.playlist_loop = None;
        run(&mut app, crate::playlist::Cmd::Duplicate);
        assert_eq!(clips(&app.state.session).len(), 2);
        assert_eq!(clips(&app.state.session)[1].position, 3360);
    }

    /// Merging another arrangement gives its grouped clips new group numbers and clears the selection.
    #[test]
    fn merging_arrangements_keeps_groups_apart() {
        let mut app = app();
        let first = app.state.session.project.arrangement().unwrap().number;
        {
            let arr = arr_mut(&mut app.state.session);
            arr.clips = vec![
                Clip::new(0, 384, 0, ClipSource::Pattern(1)),
                Clip::new(384, 384, 0, ClipSource::Pattern(2)),
            ];
            arr.clips[0].set_group(1);
            arr.clips[1].set_group(1);
        }
        let mut other = app.state.session.project.arrangement().unwrap().clone();
        other.number = first + 1;
        other.id = os_model::Id::NONE;
        other.name = Some("Other".into());
        other.clips = vec![
            Clip::new(0, 384, 0, ClipSource::Pattern(1)),
            Clip::new(384, 384, 0, ClipSource::Pattern(2)),
        ];
        other.clips[0].set_group(1);
        other.clips[1].set_group(1);
        app.state.session.project.arrangements.push(other);
        app.state.playlist.sel = vec![0];
        run(&mut app, crate::playlist::Cmd::ArrMerge(first + 1));
        let cs = clips(&app.state.session);
        assert_eq!(cs.len(), 4);
        let groups: std::collections::HashSet<u16> = cs.iter().map(Clip::group).collect();
        assert_eq!(groups.len(), 2);
        assert!(!groups.contains(&0));
        assert!(app.state.playlist.sel.is_empty());
        assert_eq!(crate::playlist::with_groups(&app.state, vec![0]).len(), 2);
    }

    /// The ▸ menu's Collapse all / Expand all grouped tracks set every group; undo puts them back.
    #[test]
    fn collapse_and_expand_all() {
        let mut app = app();
        {
            let arr = arr_mut(&mut app.state.session);
            arr.tracks[1].grouped = true;
            arr.tracks[4].grouped = true;
        }
        let pop = options_menu(&app.state, 0.0, 0.0);
        let item = |l: &str| pop.items.iter().find(|i| i.label == l).expect(l).cmd.clone();
        run(&mut app, item("Collapse all grouped tracks"));
        assert!(
            track_info(&app.state.session, 0).unwrap().collapsed
                && track_info(&app.state.session, 3).unwrap().collapsed
        );
        run(&mut app, item("Expand all grouped tracks"));
        assert!(!track_info(&app.state.session, 0).unwrap().collapsed);
        crate::history_ui::undo(&mut app.state);
        assert!(track_info(&app.state.session, 3).unwrap().collapsed);
    }
}
