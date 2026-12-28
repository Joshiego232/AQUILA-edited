// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA Vocal Studio state and actions. Analysis is non-destructive; the app never modifies recorded audio here.

pub use crate::vocal_render::tick;

use crate::app::App;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VocalTab { Workspace, SmartComp, Breath, Declick, AutoGain, Harmony, Sibilance, Diagnostics, Presets }
pub const VOCAL_TABS: &[(&str, VocalTab)] = &[
    ("Workspace", VocalTab::Workspace), ("Smart Comp", VocalTab::SmartComp), ("Breath", VocalTab::Breath), ("De-click", VocalTab::Declick),
    ("Auto Gain", VocalTab::AutoGain), ("Harmony", VocalTab::Harmony), ("Sibilance", VocalTab::Sibilance),
    ("Diagnostics", VocalTab::Diagnostics), ("Presets", VocalTab::Presets),
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct VocalUi {
    pub open: bool,
    pub comp: crate::vocal_comp::CompUi,
    pub tab: usize,
    pub source: String,
    pub sr: u32,
    pub duration: f64,
    pub metrics: Option<os_vocal::TakeMetrics>,
    pub score: f64,
    pub score_why: Vec<String>,
    pub weights: os_vocal::Weights,
    pub breaths: Vec<os_vocal::Region>,
    pub breath_reduction_db: f32,
    pub clicks: Vec<os_vocal::Region>,
    pub click_strength: f32,
    pub sibilance: Vec<os_vocal::Region>,
    pub gain_curve: Vec<f32>,
    pub preset: usize,
    pub harmony_kind: usize,
    pub doubler: usize,
    pub smart_auto_accept: bool,
    pub locked: bool,
    pub phrase: usize,
    pub diagnostics: Vec<os_vocal::Diagnostic>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAct {
    Open, Close, Tab(usize), Analyze, Preset(usize), Harmony(usize), DetectBreaths, DetectClicks, DetectSibilance, AutoGain,
    AcceptSuggest, RejectSuggest, NextPhrase, PrevPhrase,
}

pub const HARMONY_KINDS: &[&str] = &["thirds", "fifths", "octaves", "thirds_octave", "fifths_octave", "high", "low"];

pub fn open(app: &mut App) {
    let r = &mut app.state.vocal_studio;
    r.open = true;
    r.message = "Select one audio clip in the Playlist.".into();
}

pub fn act(app: &mut App, a: VAct) {
    use VAct::*;
    match a {
        Open => open(app),
        Close => app.state.vocal_studio.open = false,
        Tab(i) => app.state.vocal_studio.tab = i.min(VOCAL_TABS.len()-1),
        Preset(i) => match crate::vocal_voices::preset(app,i) {
            Ok(()) => {
                app.state.vocal_studio.preset=i;
                app.state.vocal_studio.message=format!("Added {}",os_vocal::RECORDING_PRESETS[i].name);
            }
            Err(e)=>app.state.vocal_studio.message=e,
        },
        Analyze | AcceptSuggest | RejectSuggest | NextPhrase | PrevPhrase if app.state.vocal_studio.tab==1 => crate::vocal_comp::act(app,a),
        NextPhrase => app.state.vocal_studio.phrase=app.state.vocal_studio.phrase.saturating_add(1),
        PrevPhrase => app.state.vocal_studio.phrase=app.state.vocal_studio.phrase.saturating_sub(1),
        Analyze | DetectBreaths | DetectClicks | DetectSibilance | AutoGain | Harmony(_) => crate::vocal_render::start(app,a),
        AcceptSuggest | RejectSuggest => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vocal_actions_and_presets() {
        let mut app = App::new(None);
        open(&mut app);
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let file = dir.path().join("take.wav");
        let mut samples = vec![0.03; 16000];
        samples[4000..4002].fill(0.9);
        os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&file).unwrap(),8000,&samples).unwrap();
        let s=&mut app.state;
        let i=crate::playlist::add_audio_clip(s,file.to_str().unwrap(),0,0).unwrap();
        s.playlist.sel=vec![i];
        let before=crate::playlist::clips(s)[i].clone();
        let hiss:Vec<f32>=(0..8000).map(|i| {
            let level=if i<2400 {0.4} else {0.01};
            if i%2==0 {level} else {-level}
        }).collect();
        for (action,frame) in [(VAct::DetectBreaths,4000),(VAct::DetectSibilance,1000)]{
            let regions=crate::vocal_render::gains(action,&hiss,8000,0);
            let at=frame as f64/8.;
            assert!(regions.iter().any(|g|g.start<=at && at<g.end && g.db < -5.));
        }
        for action in [VAct::AutoGain,VAct::DetectClicks,VAct::Harmony(1)] {
            act(&mut app,action);
            while app.vocal_render_job.is_some() {
                tick(&mut app);
                std::thread::yield_now();
            }
            let s=&mut app.state;
            let clip=&crate::playlist::clips(s)[i];
            match action {
                VAct::AutoGain => assert!(clip.gain_regions.iter().any(|g|g.db>5.0)),
                VAct::DetectClicks => {
                    let os_model::ClipSource::Channel(ch)=clip.source else {panic!()};
                    let path=s.project.channel(ch).unwrap().sample_path.as_ref().unwrap();
                    let wav=os_release::analysis::read_wav(&std::fs::read(path).unwrap()).unwrap();
                    assert!(wav.frames[2000][0]<0.1);
                    assert_eq!(os_release::analysis::read_wav(&std::fs::read(&file).unwrap()).unwrap().frames[2000][0],0.9);
                }
                _ => assert_eq!(crate::playlist::clips(s).len(),2),
            }
            assert!(crate::history::undo(s).is_some());
            assert_eq!(crate::playlist::clips(s), &[before.clone()]);
            s.playlist.sel=vec![i];
        }
    }
}
