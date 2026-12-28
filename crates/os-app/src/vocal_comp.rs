// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Compare aligned take lanes at shared pauses. Only explicit choices edit the leader.
use crate::{
    app::{State, App},
    playlist as pl, comping,
    vocal_studio::VAct,
};
use os_model::{Clip, ClipSource};
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, PartialEq)]
struct Lane {
    clip: Clip,
    path: String,
    from_ms: f64,
    to_ms: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct Group {
    arrangement: Option<u16>,
    leader: u16,
    lanes: Vec<Lane>,
}

#[derive(Debug, Clone, PartialEq)]
struct Phrase {
    range: (u32, u32),
    ranking: Vec<(usize, f64, os_vocal::TakeMetrics)>,
}

type Scores = Result<Vec<Phrase>, String>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CompUi {
    group: Option<Group>,
    pending: Option<Arc<OnceLock<Scores>>>,
    phrases: Vec<Phrase>,
    phrase: usize,
    choice: usize,
}

fn group(s: &State) -> Result<Group, String> {
    let [i] = s.playlist.sel.as_slice() else { return Err("Select one clip in a take group".into()) };
    let guide = pl::clips(s).get(*i).ok_or("Select an audio take")?;
    let leader = comping::parent(s, guide.track)
        .or_else(|| pl::track_info(s, guide.track)?.comp.map(|_| guide.track))
        .ok_or("Create take lanes first")?;
    let mut lanes = Vec::new();
    for c in pl::clips(s).iter().filter(|c| {
        comping::parent(s, c.track) == Some(leader)
            && c.position <= guide.position
            && c.end() >= guide.end()
            && pl::source_kind(s, c.source) == pl::PickKind::Audio
    }) {
        let ClipSource::Channel(ch) = c.source else { continue };
        let path = s.project.channel(ch).and_then(|ch| ch.sample_path.clone()).ok_or("Missing take file")?;
        lanes.push(Lane {
            clip: c.clone(),
            path,
            from_ms: pl::clip_source_at(s, c, guide.position.into()),
            to_ms: pl::clip_source_at(s, c, guide.end().into()),
        });
    }
    if lanes.len() < 2 || pl::source_kind(s, guide.source) != pl::PickKind::Audio {
        return Err("Select an audio clip covered by at least two take lanes".into());
    }
    if lanes.len() > 32 || pl::song_ms(s, guide.position, guide.length.into()) > 120_000. {
        return Err("Select up to 32 takes and 120 seconds".into());
    }
    Ok(Group { arrangement: s.project.current_arrangement, leader, lanes })
}

// Convert trimmed source windows to a common clock for scoring only.
const RATE: u32 = 8000;
fn read(lane: &Lane) -> Result<Vec<f32>, String> {
    let path = crate::plugins::resolve_sample(&lane.path);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024 * 1024) {
        return Err("Split long recordings before scoring".into());
    }
    let sample = os_engine::sample::load_shared(std::path::Path::new(&path)).map_err(|e| e.to_string())?;
    let frame = |ms: f64| (ms * f64::from(sample.rate) / 1000.).round() as usize;
    let start = frame(lane.from_ms.min(lane.to_ms)).min(sample.frames());
    let end = frame(lane.from_ms.max(lane.to_ms)).min(sample.frames());
    if end <= start || sample.rate == 0 {
        return Err("Take window outside recording".into());
    }
    let step = (sample.rate / RATE).max(1) as usize;
    let mono = (start..end).step_by(step).map(|i| {
        let j = end.min(i + step);
        (i..j).map(|k| (sample.left[k] + sample.right[k]) * 0.5).sum::<f32>() / (j - i) as f32
    });
    Ok(if lane.clip.reversed() { mono.rev().collect() } else { mono.collect() })
}

fn boundaries(takes: &[Vec<f32>], length: u32) -> Vec<u32> {
    let mut cuts = vec![0];
    let mut quiet = 0;
    let mut started = false;
    let n = takes.iter().map(Vec::len).max().unwrap_or(0).div_ceil(160);
    for i in 0..n {
        let active = takes.iter().any(|x| {
            let pos = i * x.len() / n;
            let block = &x[pos..((i + 1) * x.len() / n)];
            block.iter().map(|v| v * v).sum::<f32>() > block.len() as f32 * 0.00001
        });
        if active {
            if started && quiet >= 8 {
                let tick = ((i - quiet / 2) as f64 / n as f64 * length as f64).round() as u32;
                if tick > *cuts.last().unwrap() && tick < length {
                    cuts.push(tick)
                }
            }
            started = true;
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    cuts.push(length);
    cuts
}

fn score(group: &Group, start: u32, length: u32, weights: &os_vocal::Weights) -> Scores {
    let takes = group.lanes.iter().map(read).collect::<Result<Vec<_>, _>>()?;
    let mut phrases = Vec::new();
    for pair in boundaries(&takes, length).windows(2) {
        let mut ranking = Vec::new();
        for (i, take) in takes.iter().enumerate() {
            let at = |tick: u32| tick as usize * take.len() / length as usize;
            let x = &take[at(pair[0])..at(pair[1])];
            let contour = os_vocal::pitch_contour(x, RATE);
            let metrics = os_vocal::analyze_take(x, RATE, &contour, contour.len());
            let (value, _) = os_vocal::score_take(&metrics, weights);
            ranking.push((i, value, metrics));
        }
        ranking.sort_by(|a, b| b.1.total_cmp(&a.1));
        phrases.push(Phrase { range: (start + pair[0], start + pair[1]), ranking });
    }
    Ok(phrases)
}

pub fn summary(s: &State) -> String {
    let ui = &s.vocal_studio.comp;
    let Some(p) = ui.phrases.get(ui.phrase) else { return String::new() };
    let (i, value, m) = &p.ranking[ui.choice];
    let lane = &ui.group.as_ref().unwrap().lanes[*i];
    format!("Phrase {}/{} · ticks {}–{} · Track {} · {:.0}/100 · pitch {:.0}% · activity {:.0}% · clipped {} · SNR {:.1} dB",
        ui.phrase+1,ui.phrases.len(),p.range.0,p.range.1,lane.clip.track+1,value,m.pitch_stability*100.,m.vocal_activity*100.,m.clipping_samples,m.snr_db)
}

pub fn tick(app: &mut App) {
    let ui = &mut app.state.vocal_studio.comp;
    let Some(result) = ui.pending.as_ref().and_then(|job| job.get()).cloned() else { return };
    ui.pending = None;
    match result {
        Ok(phrases) => {
            ui.phrases = phrases;
            app.state.vocal_studio.message.clear();
        }
        Err(e) => app.state.vocal_studio.message = e,
    }
    app.invalidate();
}

fn start(s: &mut State) -> Result<(), String> {
    let group = group(s)?;
    let guide = &pl::clips(s)[s.playlist.sel[0]];
    let (start, length) = (guide.position, guide.length);
    let weights = s.vocal_studio.weights.clone();
    let pending = Arc::new(OnceLock::new());
    s.vocal_studio.comp = CompUi { group: Some(group.clone()), pending: Some(pending.clone()), ..Default::default() };
    std::thread::Builder::new()
        .spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                score(&group, start, length, &weights)
            }))
            .unwrap_or_else(|_| Err("Take scoring failed".into()));
            let _ = pending.set(outcome);
        })
        .map_err(|e| e.to_string())?;
    s.vocal_studio.message = "Scoring takes…".into();
    Ok(())
}

pub fn act(app: &mut App, a: VAct) {
    let s = &mut app.state;
    if a == VAct::Analyze {
        if s.vocal_studio.comp.pending.is_none() {
            s.vocal_studio.comp = CompUi::default();
            if let Err(e) = start(s) {
                s.vocal_studio.comp = CompUi::default();
                s.vocal_studio.message = e;
            }
        }
        app.invalidate();
        return;
    }
    let ui = &mut s.vocal_studio.comp;
    let Some(p) = ui.phrases.get(ui.phrase) else { return };
    if p.ranking.is_empty() { return; }
    match a {
        VAct::NextPhrase => {
            ui.phrase = (ui.phrase + 1) % ui.phrases.len();
            ui.choice = 0;
        }
        VAct::PrevPhrase => {
            ui.phrase = (ui.phrase + ui.phrases.len() - 1) % ui.phrases.len();
            ui.choice = 0;
        }
        VAct::RejectSuggest => ui.choice = (ui.choice + 1) % p.ranking.len(),
        VAct::AcceptSuggest => {
            let Some(saved_group) = ui.group.as_ref() else { return };
            let Some(lane) = saved_group.lanes.get(p.ranking[ui.choice].0).cloned() else { return };
            let range = p.range;
            if group(s).ok().as_ref() != s.vocal_studio.comp.group.as_ref() {
                s.vocal_studio.comp = CompUi::default();
                s.vocal_studio.message = "Selection or takes changed. Analyse again.".into();
                app.invalidate();
                return;
            }
            let Some(index) = pl::clips(s).iter().position(|c| *c == lane.clip) else {
                s.vocal_studio.comp = CompUi::default();
                s.vocal_studio.message = "Selection or takes changed. Analyse again.".into();
                app.invalidate();
                return;
            };
            s.vocal_studio.message = comping::choose_range(s, index, range);
            if let Some(i) = pl::clips(s).iter().position(|c| *c == lane.clip) {
                s.playlist.sel = vec![i];
            }
        }
        _ => {}
    }
    app.invalidate();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comp_picks_the_clean_phrase_with_fades_and_undo() {
        let kept = tempfile::tempdir().unwrap();
        let dir = kept.path().to_path_buf();
        let mut app = App::new(None);
        let s = &mut app.state;
        s.session.project = crate::locked::Locked::new(crate::app::default_project());
        s.tempo = 120.;
        for n in 0..2 {
            let path = dir.join(format!("take{n}.wav"));
            let samples: Vec<_> = (0..16000)
                .flat_map(|i| {
                    let mut v = (i as f32 * 0.17).sin() * 0.4;
                    if (6500..9500).contains(&i) {
                        v = 0.;
                    } else if (i < 6500) == (n == 0) {
                        v = v.signum();
                    }
                    [v, v]
                })
                .collect();
            os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&path).unwrap(), 8000, &samples).unwrap();
            let i = pl::add_audio_clip(s, path.to_str().unwrap(), n, 0).unwrap();
            pl::arr_mut(s).clips[i].track = 0;
        }
        comping::enable(s, 0);
        s.playlist.sel = vec![pl::clips(s).iter().position(|c| c.track == 1).unwrap()];
        let original = pl::clips(s).to_vec();
        let input = group(s).unwrap();
        let guide = &original[s.playlist.sel[0]];
        let phrases = score(&input, guide.position, guide.length, &Default::default()).unwrap();
        assert_eq!(phrases.len(), 2);
        assert_ne!(phrases[0].ranking[0].0, phrases[1].ranking[0].0);
        let source = input.lanes[phrases[1].ranking[0].0].clip.source;
        s.vocal_studio.comp = CompUi { group: Some(input), phrases, phrase: 1, ..Default::default() };
        act(&mut app, VAct::AcceptSuggest);
        let leader = comping::sections(&app.state, 0);
        assert_eq!(leader.len(), 2);
        assert_eq!(leader[1].source, source);
        assert!(leader[1].fade_in().is_some() && leader[0].fade_out().is_some());
        crate::history::undo(&mut app.state).unwrap();
        assert_eq!(pl::clips(&app.state), original);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn comp_tick_clears_pending_and_reports_error() {
        let mut app = App::new(None);
        let done = Arc::new(OnceLock::new());
        let _ = done.set(Err("Scoring boom".into()));
        app.state.vocal_studio.comp.pending = Some(done);
        tick(&mut app);
        assert!(app.state.vocal_studio.comp.pending.is_none());
        assert_eq!(app.state.vocal_studio.message, "Scoring boom");
    }
}
