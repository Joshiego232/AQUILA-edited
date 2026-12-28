// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The AQUILA Live performance panel: high contrast, large touch targets, no unnecessary animation. Setlist, current and
//! next song, microphone channels, low-latency status, feedback guard, soundboard, lyrics, recording and emergency controls.

use os_theme::Palette;
use os_ui::{Color, Rect};

use super::FrameInfo;
use crate::app::{Action, State, Ui};
use crate::live::{LAct};

pub(super) fn button(ui: &mut Ui, r: Rect, label: &str, action: Action, on: bool, hint: &str) {
    let t = ui.t;
    let hot = ui.hit(r, action, hint.to_string());
    ui.c.fill_rrect(r, 6.0, if on { t.accent } else if hot { t.button_hi } else { t.button });
    ui.c.text_center(super::fnt(14.0).bold(), r, if on { t.glyph } else { t.text }, label);
}

fn line(ui: &mut Ui, x: f32, y: &mut f32, w: f32, _t: &Palette, color: Color, text: &str) {
    ui.c.text_clip(super::fnt(13.0), x, *y, w, color, text);
    *y += 19.0;
}

pub fn paint(ui: &mut Ui, s: &State, _f: &FrameInfo) {
    let r = &s.live;
    if !r.open { return; }
    let l = r;
    let t = ui.t;
    let (w, h) = ui.c.size();
    let panel = if l.fullscreen { Rect::new(0.0, 0.0, w, h) } else {
        let shade = Rect::new(0.0, 0.0, w, h);
        ui.hit(shade, Action::Live(LAct::Close), "");
        ui.c.fill_rect(shade, Color::rgb(0).with_alpha(140));
        let pw = 960.0f32; let ph = 660.0f32;
        Rect::new(((w - pw) / 2.0).max(8.0).round(), ((h - ph) / 2.0).max(8.0).round(), pw.min(w - 16.0), ph.min(h - 16.0))
    };
    super::sheet(ui, panel);
    ui.hit(panel, Action::Swallow, "");
    let x = panel.x + 18.0; let iw = panel.w - 36.0; let mut y = panel.y + 14.0;
    ui.c.text(super::fnt(20.0).bold(), x, y, t.text, "Live");
    button(ui, Rect::new(panel.right() - 162.0, y - 4.0, 112.0, 28.0), if l.fullscreen { "Windowed" } else { "Full screen" }, Action::Live(LAct::Fullscreen), l.fullscreen, "Toggle full-screen performance interface");
    button(ui, Rect::new(panel.right() - 34.0, y - 2.0, 22.0, 24.0), "×", Action::Live(LAct::Close), false, "Close");
    y += 34.0;

    let safety=crate::live_safety::switch();
    let controls=[
        ("Mute microphones",LAct::MuteMics,safety.mics_muted()),
        ("Mute backing",LAct::MuteBacking,safety.backing_muted()),
        ("Mute master",LAct::MuteMaster,safety.master_muted()),
        ("Restore",LAct::Restore,false),
    ];
    let cw=(iw-24.)/4.;
    for (i,(name,a,on)) in controls.into_iter().enumerate(){
        button(ui,Rect::new(x+i as f32*(cw+8.),y,cw,44.),name,Action::Live(a),on,name);
    }
    y+=58.;
    let tabs=["Setlist & pads","Microphones","Feedback","Lyrics","Remote"];
    let tw=(iw-24.)/tabs.len() as f32;
    for (i,name) in tabs.into_iter().enumerate(){
        button(ui,Rect::new(x+i as f32*(tw+6.),y,tw,32.),name,Action::Live(LAct::Page(i)),l.page==i,name);
    }
    y+=50.;
    match l.page {
        0=>{
            super::live_pads::paint(ui,s,x,y,iw);
            button(ui,Rect::new(x,y+308.,150.,32.),"Save setlist",Action::Live(LAct::SaveSetlist),false,"Save setlist");
            button(ui,Rect::new(x+158.,y+308.,150.,32.),"Load setlist",Action::Live(LAct::LoadSetlist),false,"Load setlist");
        }
        1=>super::live_mics::paint(ui,s,x,y,iw),
        2=>super::live_feedback::paint(ui,s,x,y,iw),
        3=>{
            if let Some(song)=l.setlist.songs.get(l.current){
                line(ui,x,&mut y,iw,t,t.text_dim,&song.title);
                for (i,line) in song.lyrics.iter().enumerate().skip(l.lyric_line).take(3){
                    let current=i==l.lyric_line;
                    ui.c.text_clip(super::fnt(if current{24.}else{18.}),x,y+14.,iw,if current{t.text}else{t.text_dim},line);
                    y+=48.;
                }
                if !song.lyrics.is_empty(){
                    button(ui,Rect::new(x,y+24.,130.,36.),"Previous line",Action::Live(LAct::LyricPrev),false,"Previous line");
                    button(ui,Rect::new(x+140.,y+24.,130.,36.),"Next line",Action::Live(LAct::LyricNext),false,"Next line");
                }else{line(ui,x,&mut y,iw,t,t.text_dim,"No lyrics in this entry");}
            }else{line(ui,x,&mut y,iw,t,t.text_dim,"No song selected");}
        }
        _=>super::live_remote::paint(ui,s,x,y,iw),
    }
    ui.c.text_clip(super::fnt(13.),x,panel.bottom()-50.,iw,t.text,&l.message);
    if let Some(message)=&s.message{
        ui.c.text_clip(super::fnt(13.),x,panel.bottom()-28.,iw,t.text_dim,message);
    }
}
