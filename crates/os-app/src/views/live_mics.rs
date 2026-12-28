// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use crate::{app::{Action, State, Ui}, live::LAct, live_mics::{self, MicAct::*}, mixer};
use os_ui::Rect;

pub fn paint(ui: &mut Ui, s: &State, x: f32, y: f32, w: f32) {
    let tracks = live_mics::tracks(s);
    let Some(&t) = tracks.iter().find(|&&id| id == s.selected_mixer).or_else(|| tracks.first()) else { return };
    let Some(m) = mixer::track(s,t) else { return };
    let armed = s.mixer.recording.armed.contains(&t);
    let mut button = |col:usize,row:usize,n:usize,span:usize,label:&str,on:bool,action| {
        let pitch = (w + 5.) / n as f32;
        let r = Rect::new(x+col as f32*pitch,y+row as f32*41.,span as f32*pitch - 5.,35.);
        let hot = ui.hit(r, Action::Live(LAct::Mic(action)), label.to_owned());
        let p = ui.t;
        ui.c.fill_rrect(r, 5., if on { p.accent } else if hot { p.button_hi } else { p.button });
        ui.c.text_center(super::fnt(13.).bold(), r, if on {p.glyph} else {p.text}, label);
    };
    let pos = tracks.iter().position(|&id| id == t).unwrap_or(0);
    let base = pos / 4 * 4;
    button(0,0,12,1,"‹",false,Select(tracks[base.saturating_sub(4)]));
    for (i,&id) in tracks.iter().enumerate().skip(base).take(4) {
        let input = s.mixer.recording.inputs.get(&id).map_or_else(||"—".into(),|i|i.label());
        button(1+(i-base)*2,0,12,2,&format!("Bus {id} · {input}"),id == t,Select(id));
    }
    button(9,0,12,1,"›",false,Select(tracks[(base+4).min(tracks.len()-1)]));
    button(10,0,12,1,"Record",s.rec.audio,Record);
    button(11,0,12,1,"Stop",false,Stop);
    button(0,1,9,1,"Input…",false,Input(t));
    button(1,1,9,1,"Output…",m.hardware_output.is_some(),Output(t));
    button(2,1,9,1,"Sends…",m.routes.iter().any(|&r| r != 0),Sends(t));
    button(3,1,9,1,"Arm",armed,Arm(t));
    button(4,1,9,1,m.recording.point.short(),false,Point(t));
    button(5,1,9,1,m.recording.monitor.label(),m.recording.monitor.audible(armed),Monitor(t));
    button(6,1,9,1,"Mute",!m.enabled,Mute(t));
    button(7,1,9,1,"Solo",mixer::soloed(s,t),Solo(t));
    button(8,1,9,1,"Effects",m.slots_enabled && !s.mixer.all_fx_bypassed,Fx(t));
    let trim = if m.console_capture.is_some() { crate::knobs::KnobId::ConsolePreamp(t) } else { crate::knobs::KnobId::StandardPreamp(t) };
    for (col,label,down,up) in [
        (0,format!("Trim {:+.1} dB",(s.knob(trim)-0.5)*48.),Trim(t,-1),Trim(t,1)),
        (4,format!("Pan {:+.0}%",m.pan.unwrap_or_default()*100.),Pan(t,-1),Pan(t,1)),
        (8,format!("Level {:.0}%",mixer::volume(s,t)*100.),Level(t,-1),Level(t,1))
    ] {
        button(col,2,12,2,&format!("−  {label}"),false,down);
        button(col+2,2,12,2,"+",false,up);
    }
    for (i,label) in ["HP + EQ","Gate","Denoise","Compressor","De-esser","Tune","Reverb","Delay"].into_iter().enumerate() {
        let slot=live_mics::slot(s,t,live_mics::EFFECTS[i]);
        let on=slot.is_some_and(|k|m.slot_on[k as usize]);
        button(i,3,8,1,label,on,Effect(t,i as u8));
        if let Some(k)=slot {
            button(2*i,4,16,1,"−",false,Wet(t,k,-1));
            button(2*i+1,4,16,1,"+",false,Wet(t,k,1));
        }
    }
    for (i,label) in live_mics::EFFECTS.iter().enumerate() {
        if let Some(k)=live_mics::slot(s,t,label) {
            let wet=m.slot_mix[usize::from(k)]*100.;
            ui.c.text_center(super::fnt(12.),Rect::new(x+w*i as f32/8.,y+205.,w/8.,20.),ui.t.text_dim,&format!("{wet:.0}%"));
        }
    }
    let input=s.mixer.recording.inputs.get(&t).map_or_else(||"—".into(),|i|format!("{} · {}",i.device,i.label()));
    let output=m.hardware_output.as_ref().map_or_else(||"—".into(),|o|format!("{} · {}/{}",o.device,o.first+1,o.first+2));
    ui.c.text_clip(super::fnt(13.),x,y+232.,w,ui.t.text,&format!("{}   ·   {}   →   {}   ·   {} armed",mixer::name(s,t),input,output,s.mixer.recording.armed.len()));
}
