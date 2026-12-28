// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use crate::{app::{App,State},playlist as pl,vocal_studio::VAct};
use os_model::{Clip,ClipSource,ClipGainRegion};
use std::path::Path;
use std::io::Write;

#[derive(PartialEq)]
struct Target {
    arrangement:Option<u16>,
    index:usize,
    clip:Clip,
    path:String,
    window:(f64,f64),
}

fn selected(s:&State)->Option<Target>{
    let [index]=s.playlist.sel.as_slice() else{return None};
    let clip=pl::clips(s).get(*index)?.clone();
    if pl::source_kind(s,clip.source)!=pl::PickKind::Audio || clip.reversed()
        || pl::track_info(s,clip.track).is_some_and(|t|t.locked||t.frozen.is_some()){return None}
    let ClipSource::Channel(ch)=clip.source else{return None};
    let path=s.project.channel(ch)?.sample_path.clone()?;
    let window=pl::window(s,&clip);
    Some(Target{arrangement:s.project.current_arrangement,index:*index,clip,path,window})
}

pub struct Job(Target,std::thread::JoinHandle<Result<Edit,String>>);

pub fn start(app:&mut App,a:VAct){
    let s=&mut app.state;
    if app.vocal_render_job.is_some(){return}
    let Some(target)=selected(s) else{
        s.vocal_studio.message="Select one unlocked, forward audio clip.".into();
        return;
    };
    let path=target.path.clone();
    let window=target.window;

    match std::thread::Builder::new().spawn(move|| process(a,&path,window)){
        Ok(handle)=>{
            app.vocal_render_job=Some(Job(target,handle));
            s.vocal_studio.message="Processing clip…".into();
        }
        Err(e)=>s.vocal_studio.message=e.to_string(),
    }
}

pub fn tick(app:&mut App){
    if !app.vocal_render_job.as_ref().is_some_and(|j|j.1.is_finished()){return}
    let Some(Job(target,handle))=app.vocal_render_job.take() else{return};
    let s=&mut app.state;
    let result=handle.join().unwrap_or_else(|_|Err("Vocal processing failed".into())).and_then(|edit|{
        if selected(s).as_ref()!=Some(&target){return Err("Clip changed. Result discarded.".into())}
        apply(s,target,edit)
    });
    s.vocal_studio.message=result.unwrap_or_else(|e|e);
    app.invalidate();
}

enum Edit{
    Analysis(os_vocal::TakeMetrics,Vec<os_vocal::Diagnostic>,u32,f64),
    Gain(Vec<ClipGainRegion>),
    Repair(String),
    Voices(Vec<String>),
}

fn save(folder:&Path,rate:u32,data:&[f32])->Result<String,String>{
    std::fs::create_dir_all(folder).map_err(|e|e.to_string())?;
    let path=folder.join(format!("Vocal-{}.wav",chrono::Local::now().format("%Y%m%d-%H%M%S-%f")));
    let name=path.to_str().ok_or("Invalid output path")?.to_owned();
    let mut f=std::fs::File::create_new(&path).map_err(|e|e.to_string())?;
    os_engine::wav::write_f32_stereo(&mut f,rate,data).map_err(|e|e.to_string())?;
    f.flush().map_err(|e|e.to_string())?;
    Ok(name)
}

fn process(a:VAct,path:&str,window:(f64,f64))->Result<Edit,String>{
    let path=crate::plugins::resolve_sample(path);
    let bytes=std::fs::metadata(&path).map_err(|e|e.to_string())?.len();
    if bytes>96*1024*1024{return Err("Source WAV exceeds 96 MiB.".into())}
    let mut wav=os_release::analysis::read_wav(&std::fs::read(&path).map_err(|e|e.to_string())?)?;
    let folder=Path::new(&path).parent().ok_or("Missing source folder")?;
    let sr=wav.rate;
    let frame=|ms:f64| ((ms*sr as f64/1000.).round() as usize).min(wav.frames.len());
    let (lo,hi)=(frame(window.0),frame(window.1));
    if lo>=hi || sr<1000 || hi-lo>sr as usize*120{return Err("Select up to two minutes of WAV audio.".into())}
    let mono:Vec<_>=wav.frames[lo..hi].iter().map(|f|(f[0]+f[1])*0.5).collect();
    if mono.iter().any(|v|!v.is_finite()){return Err("Invalid samples".into())}
    match a {
        VAct::Analyze=>{
            let pitch=os_vocal::pitch_contour(&mono,sr);
            let metrics=os_vocal::analyze_take(&mono,sr,&pitch,pitch.len());
            Ok(Edit::Analysis(metrics,os_vocal::diagnostics(&mono,sr),sr,mono.len() as f64/sr as f64))
        }
        VAct::DetectClicks=>{
            let clicks=os_vocal::detect_clicks(&mono,sr,0.55,2.);
            for ch in 0..2 {
                let x:Vec<_>=wav.frames[lo..hi].iter().map(|f|f[ch]).collect();
                for (frame,v) in wav.frames[lo..hi].iter_mut().zip(os_vocal::repair_clicks(&x,&clicks,1.)){frame[ch]=v}
            }
            if !clicks.iter().any(|c|c.start>0 && c.end<mono.len()){return Err("No repairable clicks found".into())}
            Ok(Edit::Repair(save(folder,sr,&wav.frames.concat())?))
        }
        VAct::Harmony(i)=>{
            let voices=crate::vocal_voices::harmony(&mono,sr,i)?;
            let mut paths=Vec::new();
            for voice in voices {
                let mut stereo=vec![0.;wav.frames.len()*2];
                for (f,v) in stereo[2*lo..2*hi].chunks_exact_mut(2).zip(voice){f.fill(v)}
                match save(folder,sr,&stereo) {
                    Ok(saved) => paths.push(saved),
                    Err(e) => {
                        for p in &paths { let _ = std::fs::remove_file(p); }
                        return Err(e);
                    }
                }
            }
            Ok(Edit::Voices(paths))
        }
        _=>Ok(Edit::Gain(gains(a,&mono,sr,lo))),
    }
}

pub(super) fn gains(a:VAct,x:&[f32],sr:u32,offset:usize)->Vec<ClipGainRegion>{
    let (hop,curve)=if a==VAct::AutoGain {
        ((sr as f32*0.05) as usize,os_vocal::auto_gain_curve(x,sr,-18.,9.,9.,-55.,120.))
    }else{
        let regions=if a==VAct::DetectBreaths {os_vocal::detect_breaths(x,sr,0.6,40.)}else{os_vocal::detect_sibilance(x,sr,0.5)};
        let env=os_vocal::breath_gain_envelope(x.len(),sr,&regions,6.,12.,40.);
        let hop=((sr/200) as usize).max(1);
        (hop,env.chunks(hop).map(|c|20.*(c.iter().sum::<f32>()/c.len() as f32).log10()).collect())
    };
    let ms=|i:usize|(offset+i.min(x.len())) as f64*1000./sr as f64;
    let mut out:Vec<ClipGainRegion>=Vec::new();
    for (i,db) in curve.into_iter().enumerate(){
        let region=ClipGainRegion{start:ms(i*hop),end:ms((i+1)*hop),db};
        if !region.valid(){continue}
        if let Some(last)=out.last_mut().filter(|g|g.db==db && g.end==region.start){
            last.end=region.end;
        }else{out.push(region)}
    }
    out
}

fn apply(s:&mut State,target:Target,edit:Edit)->Result<String,String>{
    match edit{
        Edit::Analysis(m,diagnostics,sr,duration)=>{
            let ui=&mut s.vocal_studio;
            (ui.score,ui.score_why)=os_vocal::score_take(&m,&ui.weights);
            ui.metrics=Some(m);
            ui.diagnostics=diagnostics;
            ui.sr=sr;
            ui.duration=duration;
            ui.source=target.path;
            Ok(format!("Clip score {:.0}/100",ui.score))
        }
        Edit::Gain(regions)=>{
            if regions.is_empty(){return Err("No gain changes detected".into())}
            if !target.clip.gain_regions.is_empty(){return Err("Clear existing clip gain regions first.".into())}
            pl::snapshot_as(s,"Vocal gain");
            let clip=&mut pl::arr_mut(s).clips[target.index];
            clip.window=Some(target.window);
            clip.gain_regions=regions;
            s.piano.dirty=true;
            Ok("Edited clip gain".into())
        }
        Edit::Repair(path)=>{
            let ClipSource::Channel(ch)=target.clip.source else{return Err("Missing source".into())};
            let mut copy=s.project.channel(ch).ok_or("Missing source")?.clone();
            copy.sample_path=Some(path);
            pl::snapshot_new_channel(s,"Repair clicks");
            let id=pl::push_channel(s,copy);
            pl::arr_mut(s).clips[target.index].source=ClipSource::Channel(id);
            s.piano.dirty=true;
            Ok("Repaired clip on a new WAV".into())
        }
        Edit::Voices(paths)=>insert(s,target.clip,paths),
    }
}

fn insert(s:&mut State,clip:Clip,paths:Vec<String>)->Result<String,String>{
    let row=pl::clips(s).iter().map(|c|c.track+1).max().unwrap_or(0)
        .max(s.project.arrangement().and_then(|a|a.visible_tracks).unwrap_or(0));
    let n=paths.len() as u16;
    let last=s.project.channels.iter().map(|ch|ch.index).max().unwrap_or(0);
    if n==0 || row.saturating_add(n)>pl::TRACKS || last.checked_add(n).is_none(){return Err("No space for harmony".into())}
    let before=s.history.begin_sequence();
    for (j,path) in paths.into_iter().enumerate(){
        let track=row+j as u16;
        pl::snapshot_new_channel(s,"Harmony");
        let index=last+j as u16+1;
        pl::push_audio_source(s,&path,index,format!("Harmony {}",j+1),0);
        pl::reveal_track(s,track);
        let mut voice=Clip::new(clip.position,clip.length,track,ClipSource::Channel(index));
        voice.window=clip.window;
        pl::arr_mut(s).clips.push(voice);
    }
    crate::history::end_sequence(s,before,"Harmony");
    s.piano.dirty=true;
    Ok(format!("Added {n} harmony tracks"))
}
