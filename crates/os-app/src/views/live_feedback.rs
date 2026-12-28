// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{
    app::{Action, State, Ui},
    live::LAct,
    live_feedback::{self, FeedbackAct},
};
use os_ui::Rect;

fn button(ui: &mut Ui, r: Rect, label: &str, a: FeedbackAct, on: bool) {
    let t = ui.t;
    let hot = ui.hit(r, Action::Live(LAct::Feedback(a)), label.to_owned());
    ui.c.fill_rrect(r, 5., if on { t.accent } else if hot { t.button_hi } else { t.button });
    ui.c.text_center(super::fnt(14.).bold(), r, if on { t.glyph } else { t.text }, label);
}

pub fn paint(ui: &mut Ui, s: &State, x: f32, y: f32, w: f32) {
    let t = ui.t;
    let track = s.selected_mixer;
    let hz = live_feedback::frequency(s);
    let cuts = live_feedback::filters(s, track);
    ui.c.text_clip(super::fnt(16.).bold(), x, y, w, t.text, "Manual feedback cuts");
    if !crate::live_mics::tracks(s).contains(&track) || track == 0 {
        ui.c.text_clip(super::fnt(14.), x, y + 32., w, t.text_dim, "Select a microphone insert");
        return;
    }
    let status = format!("Insert {track}  ·  {}/3", cuts.len());
    ui.c.text_clip(super::fnt(14.), x, y + 28., w, t.text, &status);
    let mut px = x;
    for step in [-1000i16, -100, -10, 10, 100, 1000] {
        if step == 10 {
            ui.c.text_center(super::fnt(18.).bold(), Rect::new(px, y + 58., 118., 42.), t.text, &format!("{hz} Hz"));
            px += 118.;
        }
        let bw = ((w - 118.) / 6.).min(94.);
        button(ui, Rect::new(px, y + 58., bw - 5., 42.), &format!("{step:+}"), FeedbackAct::Step(step), false);
        px += bw;
    }
    let bw = (w / 3.).min(188.);
    let bypassed = !cuts.is_empty() && cuts.iter().all(|c| !c.2);
    for (i, (name, action)) in [
        ("Cut −6 dB", FeedbackAct::Cut(hz)),
        (if bypassed { "Enable cuts" } else { "Bypass cuts" }, FeedbackAct::Bypass),
        ("Remove cuts", FeedbackAct::Reset),
    ].into_iter().enumerate() {
        button(ui, Rect::new(x + i as f32 * bw, y + 112., bw - 5., 42.), name, action, i == 1 && bypassed);
    }
    for (i, (slot, f, on)) in cuts.into_iter().enumerate() {
        let label = format!("Slot {}   ·   {} Hz   ·   {}", slot + 1, f, if on { "Enabled" } else { "Bypassed" });
        ui.c.text_clip(super::fnt(14.), x, y + 170. + i as f32 * 25., w, t.text, &label);
    }
}
