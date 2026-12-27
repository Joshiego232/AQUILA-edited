// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! ML Reference's editor: the Compare page and the Match page.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use lemon_small_fx::editor::Extension;
use lemon_small_fx::view::{Hit, Model, Target, ViewState};
use lemon_small_fx::{Card, Control, Mark, Setting, Spec};
use nih_plug::prelude::*;
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::{self, plug};
use os_ui::kit::State;
use os_ui::{Canvas, Color, Font, Rect};

use crate::matching::{MatchResult, Measurement};
use crate::SharedRef;

pub(crate) fn tr(source: &str) -> String {
    if let Some(rest) = source.strip_prefix("Could not load reference: ") {
        return format!("{} {rest}", os_plugkit::text("Could not load reference:"));
    }
    os_plugkit::text(source)
}

pub static SPEC: Spec = Spec {
    name: "ML Reference",
    word: "REFERENCE",
    about: "ML Studio Reference. See included source and third-party notices.",
    settings: &[
        Setting {
            id: "start",
            name: "Start",
            range: (0, 12000),
            start: 0,
            magnet: None,
        },
        Setting {
            id: "length",
            name: "Loop",
            range: (10, 12000),
            start: 300,
            magnet: None,
        },
        Setting {
            id: "trim",
            name: "Ref trim",
            range: (-180, 180),
            start: 0,
            magnet: None,
        },
        Setting {
            id: "match",
            name: "Level match",
            range: (0, 1),
            start: 1,
            magnet: None,
        },
        Setting {
            id: "amount",
            name: "Amount",
            range: (0, 100),
            start: 50,
            magnet: None,
        },
        Setting {
            id: "balance",
            name: "Balance",
            range: (0, 1),
            start: 1,
            magnet: None,
        },
        Setting {
            id: "width",
            name: "Width",
            range: (0, 1),
            start: 1,
            magnet: None,
        },
        Setting {
            id: "loudness",
            name: "Loudness",
            range: (0, 1),
            start: 1,
            magnet: None,
        },
        Setting {
            id: "phase",
            name: "Phase",
            range: (0, 1),
            start: 0,
            magnet: None,
        },
    ],
    studio_settings: 9,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    size: (660, 420),
    cards: &[
        Card {
            x0: 8.,
            x1: 160.,
            y0: 28.,
            y1: 153.,
            heading: "START",
        },
        Card {
            x0: 168.,
            x1: 320.,
            y0: 28.,
            y1: 153.,
            heading: "LOOP",
        },
        Card {
            x0: 328.,
            x1: 480.,
            y0: 28.,
            y1: 153.,
            heading: "REF TRIM",
        },
        Card {
            x0: 488.,
            x1: 640.,
            y0: 28.,
            y1: 153.,
            heading: "LEVEL MATCH",
        },
    ],
    controls: &[
        Control::Knob {
            id: "start",
            cx: 84.0,
            cy: 85.,
            r: 24.,
            caption: "",
            bipolar: false,
        },
        Control::Knob {
            id: "length",
            cx: 244.0,
            cy: 85.,
            r: 24.,
            caption: "",
            bipolar: false,
        },
        Control::Knob {
            id: "trim",
            cx: 404.0,
            cy: 85.,
            r: 24.,
            caption: "",
            bipolar: true,
        },
        Control::Choice {
            id: "match",
            x: 500.,
            top: 66.,
            names: &["Off", "On"],
        },
    ],
    display: None,
    mark: Mark {
        x: 644.,
        y: 402.,
        anchor: 1.,
        stacked: false,
    },
    hint: None,
    labels: &[],
    text: value_text,
    parse: value_parse,
    sound: |_, _| unreachable!(),
    rings: true,
    blank: None,
    locate: None,
};

fn value_text(k: usize, v: i32) -> String {
    match k {
        0 | 1 => format!("{:.1} s", v as f64 / 10.),
        2 => format!("{:+.1} dB", v as f64 / 10.),
        3 | 5 | 6 | 7 => tr(if v == 0 { "Off" } else { "On" }),
        4 => format!("{v}%"),
        8 => tr(if v == 0 { "Minimum" } else { "Linear" }),
        _ => String::new(),
    }
}

fn value_parse(k: usize, s: &str) -> Option<i32> {
    let s = s.trim();
    match k {
        8 => {
            return match s.to_lowercase().as_str() {
                "minimum" | "min" | "0" => Some(0),
                "linear" | "lin" | "1" => Some(1),
                _ => None,
            };
        }
        3 | 5 | 6 | 7 => {
            return match s.to_lowercase().as_str() {
                "off" | "0" => Some(0),
                "on" | "1" => Some(1),
                _ => None,
            };
        }
        _ => {}
    }
    let v = s
        .split_whitespace()
        .next()?
        .trim_end_matches('%')
        .parse::<f64>()
        .ok()?;
    if !v.is_finite() {
        return None;
    }
    let scale = if k == 4 { 1.0 } else { 10.0 };
    let p = SPEC.settings.get(k)?;
    Some(((v * scale).round() as i32).clamp(p.range.0, p.range.1))
}

fn text(c: &mut Canvas, x: f32, y: f32, s: &str) {
    c.text(Font::new(12), x, y, Color::rgb(0xdddddd), s);
}

fn button(c: &mut Canvas, r: Rect, s: &str, on: bool) {
    if on && let Some(ink) = os_ui::kit::lemon::stock_selected_face(c, r, 3., Color::rgb(0x168ed0)) {
        c.text(Font::new(12), r.x + 9., r.y + 7., ink, s);
        return;
    }
    c.fill_rrect(
        r,
        3.,
        if on {
            Color::rgb(0x168ed0)
        } else {
            Color::rgb(0x343434)
        },
    );
    text(c, r.x + 9., r.y + 7., s);
}

fn tab_compare() -> Rect {
    Rect::new(16.0, 388.0, 84.0, 24.0)
}

fn tab_match() -> Rect {
    Rect::new(104.0, 388.0, 84.0, 24.0)
}

fn compare_buttons() -> [Rect; 3] {
    [
        Rect::new(16.0, 224.0, 120.0, 30.0),
        Rect::new(144.0, 224.0, 120.0, 30.0),
        Rect::new(272.0, 224.0, 120.0, 30.0),
    ]
}

fn match_load() -> Rect {
    Rect::new(16.0, 264.0, 132.0, 28.0)
}

fn match_clear() -> Rect {
    Rect::new(156.0, 264.0, 72.0, 28.0)
}

fn match_measure() -> Rect {
    Rect::new(236.0, 264.0, 156.0, 28.0)
}

fn draw_tabs(c: &mut Canvas, page: u8, mouse: Option<(f32, f32)>) {
    for (name, index, r) in [
        ("Compare", 0u8, tab_compare()),
        ("Match", 1u8, tab_match()),
    ] {
        let hover = mouse.is_some_and(|(x, y)| r.contains(x, y));
        let active = page == index;
        let st = State::new(hover, false, active);
        let ink = lemon::plug_button(c, r, 5.0, st);
        c.text_center(Font::new(11).bold(), r, ink, &tr(name));
    }
}

fn text_button(
    c: &mut Canvas,
    r: Rect,
    label: &str,
    active: bool,
    hover: bool,
) {
    let st = State::new(hover, false, active);
    let ink = lemon::plug_button(c, r, 5.0, st);
    c.text_center(Font::new(12), r, ink, label);
}

fn plot_x(hz: f64, plot: Rect) -> f32 {
    let lo = 30f64.log10();
    let hi = 20_000f64.log10();
    let t = ((hz.max(30.0).log10() - lo) / (hi - lo)).clamp(0.0, 1.0);
    plot.x + plot.w * t as f32
}

fn level_y(db: f64, plot: Rect) -> f32 {
    let t = ((db + 90.0) / 90.0).clamp(0.0, 1.0) as f32;
    plot.bottom() - plot.h * t
}

fn curve_y(db: f64, plot: Rect) -> f32 {
    let scale = plot.h * 0.28 / 6.0;
    plot.cy() - db.clamp(-6.0, 6.0) as f32 * scale
}

fn draw_graph(c: &mut Canvas, reference: Option<&Measurement>, held: Option<&MatchResult>) {
    let well = Rect::new(16.0, 16.0, 392.0, 196.0);
    lemon::plug_well(c, well, 6.0);
    let plot = Rect::new(well.x + 12.0, well.y + 26.0, well.w - 24.0, well.h - 36.0);
    for hz in [100.0, 1_000.0, 10_000.0] {
        let x = plot_x(hz, plot);
        c.line(x, plot.y, x, plot.bottom(), 1.0, Color::rgb(0x2b2b30));
    }
    for db in [-60.0, -30.0] {
        let y = level_y(db, plot);
        c.line(plot.x, y, plot.right(), y, 1.0, Color::rgb(0x2b2b30));
    }
    c.line(
        plot.x,
        curve_y(0.0, plot),
        plot.right(),
        curve_y(0.0, plot),
        1.0,
        Color::rgb(0x3a3a40),
    );
    let mut spectrum = |song: Option<&Measurement>, color| {
        let line: Vec<(f32, f32)> = song.iter().flat_map(|song| song.bands).map(|b| (plot_x(b.center_hz, plot), level_y(b.level_db, plot))).collect();
        c.polyline(&line, 1.6, color);
    };
    spectrum(held.map(|held| &held.mix), Color::rgb(0x67d9c0));
    spectrum(reference, Color::rgb(0x8cbeff));
    if let Some(curve) = held.map(|held| &held.curve) {
        let line: Vec<(f32, f32)> = (0..=80)
            .map(|i| {
                let hz = 30.0 * (20_000.0f64 / 30.0).powf(i as f64 / 80.0);
                (plot_x(hz, plot), curve_y(curve.gain_at(hz), plot))
            })
            .collect();
        c.polyline(&line, 2.0, brand::MAIN);
    }
    let f = Font::new(10);
    let mut x = well.x + 12.0;
    let y = well.y + 7.0;
    for (name, color) in [
        ("Mix", Color::rgb(0x67d9c0)),
        ("Reference", Color::rgb(0x8cbeff)),
        ("Curve", brand::MAIN),
    ] {
        c.line(x, y + 5.0, x + 11.0, y + 5.0, 2.0, color);
        x += 15.0;
        let label = tr(name);
        c.text(f, x, y, brand::TEXT, &label);
        x += c.text_width(f, &label) + 12.0;
    }
}

fn draw_match_page(
    c: &mut Canvas,
    model: &dyn Model,
    view: &ViewState,
    shared: &Arc<SharedRef>,
) -> Vec<Hit> {
    c.begin_frame(None);
    c.clear(plug::BG);
    let mut hits = Vec::new();
    let (reference, held) = (shared.reference.lock().unwrap().clone(), shared.held.lock().unwrap().clone());
    draw_graph(c, reference.as_ref(), held.as_ref());

    let mouse = view.mouse;
    let hover = |r: Rect| view.pressed.is_none() && mouse.is_some_and(|(x, y)| r.contains(x, y));

    let cx = 534.0;
    let cy = 80.0;
    let radius = 42.0;
    let amount_target = Target::Knob("amount".into());
    let amount_area = Rect::new(cx - radius - 4.0, cy - radius - 4.0, 2.0 * radius + 8.0, 2.0 * radius + 8.0);
    let amount_state = State {
        hover: view.pressed.is_none() && mouse.is_some_and(|(x, y)| amount_area.contains(x, y)),
        pressed: view.pressed.as_ref() == Some(&amount_target),
        ..State::NORMAL
    };
    lemon::dial(
        c,
        cx,
        cy,
        radius,
        4.0,
        model.norm("amount"),
        false,
        brand::MAIN,
        amount_state,
    );
    c.text_center(
        Font::new(12),
        Rect::new(cx - 70.0, cy + radius + 6.0, 140.0, 16.0),
        plug::DIM,
        &tr("Amount"),
    );
    let value = model.text("amount");
    c.text_center(
        Font::new(13).bold(),
        Rect::new(cx - 70.0, cy + radius + 24.0, 140.0, 16.0),
        brand::TEXT,
        &value,
    );
    hits.push(Hit {
        r: amount_area,
        t: amount_target,
    });

    for (id, label, y) in [
        ("balance", "Balance", 174.0),
        ("width", "Width", 202.0),
        ("loudness", "Loudness", 230.0),
        ("match", "Level match", 330.0),
    ] {
        let r = Rect::new(444.0, y, 180.0, 24.0);
        let on = model.plain(id) > 0.5;
        let target = Target::Choice(id.into(), i32::from(!on));
        let hov = view.pressed.is_none() && mouse.is_some_and(|(x, y)| r.contains(x, y));
        let st = State::new(hov, view.pressed.as_ref() == Some(&target), on);
        lemon::field(c, r, st);
        let f = Font::new(12);
        let ty = r.cy() - c.line_height(f) / 2.0;
        c.text(
            f,
            r.x + 12.0,
            ty,
            if on { brand::TEXT } else { plug::DIM },
            &tr(label),
        );
        lemon::toggle(c, r.right() - 18.0, r.cy(), on, st);
        hits.push(Hit { r, t: target });
    }

    let phase_hover_label = tr("Phase");
    c.text(
        Font::new(10),
        Rect::new(444.0, 258.0, 180.0, 14.0).x,
        258.0,
        plug::DIM,
        &phase_hover_label,
    );
    let phase = model.plain("phase").round() as i32;
    for (i, (name, x)) in [("Minimum", 444.0), ("Linear", 534.0)].into_iter().enumerate() {
        let r = Rect::new(x, 272.0, 88.0, 24.0);
        let target = Target::Choice("phase".into(), i as i32);
        let hov = view.pressed.is_none() && mouse.is_some_and(|(a, b)| r.contains(a, b));
        let label = tr(name);
        text_button(c, r, &label, phase == i as i32, hov);
        hits.push(Hit { r, t: target });
    }

    let listen = shared.listen.load(Ordering::Relaxed);
    let bypass = shared.bypass.load(Ordering::Relaxed);
    let selected = if listen {
        2
    } else if bypass {
        0
    } else {
        1
    };
    for (i, (name, r)) in ["Before", "After", "Reference"]
        .into_iter()
        .zip(compare_buttons())
        .enumerate()
    {
        let label = tr(name);
        text_button(c, r, &label, selected == i, hover(r));
    }

    let load = match_load();
    let clear = match_clear();
    text_button(c, load, &tr("Load / relink…"), false, hover(load));
    text_button(c, clear, &tr("Clear"), false, hover(clear));
    let measuring = shared.measuring.load(Ordering::Relaxed);
    let label = if measuring {
        format!("{}  {} s", tr("Stop"), shared.seconds.load(Ordering::Relaxed))
    } else {
        tr(if held.is_some() { "Measure again" } else { "Measure my mix" })
    };
    let measure = match_measure();
    text_button(c, measure, &label, measuring || reference.is_some() && held.is_none(), hover(measure));

    let path = shared.path.lock().unwrap().clone();
    let name = Path::new(&path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .take(64)
        .collect::<String>();
    c.text_clip(
        Font::new(11),
        16.0,
        300.0,
        376.0,
        brand::TEXT,
        &name,
    );

    let notice = shared.notice.lock().unwrap().clone();
    let status = if measuring {
        tr("Play the loudest part of your song.")
    } else if !notice.is_empty() {
        tr(&notice)
    } else if reference.is_none() {
        tr(&shared.message.lock().unwrap().clone())
    } else if held.is_none() {
        tr("Measure your mix while its loudest part plays.")
    } else {
        String::new()
    };
    c.text_clip(Font::new(11), 16.0, 344.0, 412.0, plug::DIM, &status);
    if held.is_some() {
        let text = format!("{} {} {}", tr("Latency"), shared.latency.load(Ordering::Relaxed), tr("samples"));
        c.text_clip(Font::new(10), 444.0, 304.0, 180.0, plug::FAINT, &text);
    }
    draw_tabs(c, 1, mouse);
    hits
}

pub struct Panel {
    pub shared: Arc<SharedRef>,
}

impl Extension for Panel {
    fn take_state_edits(&self) -> Vec<String> {
        std::mem::take(&mut *self.shared.edits.lock().unwrap())
    }
    fn accepts_files(&self) -> bool {
        true
    }
    fn file_dropped(&self, path: &Path) {
        self.shared
            .request(path.to_string_lossy().into_owned(), true);
    }
    fn render(
        &self,
        canvas: &mut Canvas,
        model: &dyn Model,
        view: &ViewState,
        _: &str,
    ) -> Option<Vec<Hit>> {
        if !os_plugkit::visibility::stock_dsp_controls() {
            return None;
        }
        if self.shared.page.load(Ordering::Relaxed) != 1 {
            return None;
        }
        Some(draw_match_page(canvas, model, view, &self.shared))
    }
    fn paint(&self, c: &mut Canvas, _: &dyn Model) {
        if !os_plugkit::visibility::stock_dsp_controls() {
            return;
        }
        if self.shared.page.load(Ordering::Relaxed) == 1 {
            return;
        }
        button(c, Rect::new(16., 168., 140., 29.), &tr("Load / relink…"), false);
        button(c, Rect::new(166., 168., 90., 29.), &tr("Clear"), false);
        let path = self.shared.path.lock().unwrap();
        let name = Path::new(&*path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        text(c, 270., 175., &name.chars().take(48).collect::<String>());
        drop(path);
        let listen = self.shared.listen.load(Ordering::Relaxed);
        button(c, Rect::new(16., 212., 150., 34.), &tr("Your mix"), !listen);
        button(c, Rect::new(176., 212., 150., 34.), &tr("Reference"), listen);
        text(c, 346., 222., &tr("A/B follows the DAW transport"));
        for (i, label) in ["YOUR MIX", "REFERENCE RAW", "MATCH GAIN"]
            .iter()
            .enumerate()
        {
            let x = 16. + i as f32 * 210.;
            text(c, x, 266., &tr(label));
            let value = f32::from_bits(self.shared.levels[i].load(Ordering::Relaxed));
            text(
                c,
                x,
                286.,
                &if value.is_finite() {
                    format!("{value:.1} {}", if i < 2 { "LUFS" } else { "dB" })
                } else {
                    tr("Measuring…")
                },
            );
        }
        let listen = self.shared.listen.load(Ordering::Relaxed);
        let status = if self.shared.invalid_range.load(Ordering::Relaxed) {
            tr("Start is past the end of this reference. Reduce Start.")
        } else if listen
            && !self.shared.ready.load(Ordering::Relaxed)
            && self.shared.message.lock().unwrap().starts_with("Ready.")
        {
            tr("Play your mix for at least 0.4 s to establish the level match.")
        } else {
            tr(&self.shared.message.lock().unwrap().clone())
        };
        text(c, 16., 322., &status.chars().take(90).collect::<String>());
        text(
            c,
            16.,
            346.,
            &tr("Use last on Master • loudness match freezes while listening to Reference"),
        );
        text(
            c,
            16.,
            369.,
            &tr(if self.shared.held.lock().unwrap().is_some() {
                "Exports include the match, never the reference."
            } else {
                "Monitoring only: offline exports always keep your mix. Files stay linked."
            }),
        );
        draw_tabs(c, 0, None);
    }
    fn click(&self, x: f32, y: f32, _: Option<&Arc<dyn GuiContext>>) -> bool {
        if !os_plugkit::visibility::stock_dsp_controls() {
            return false;
        }
        if tab_compare().contains(x, y) {
            self.shared.page.store(0, Ordering::Release);
            return true;
        }
        if tab_match().contains(x, y) {
            self.shared.page.store(1, Ordering::Release);
            return true;
        }
        let page = self.shared.page.load(Ordering::Relaxed);
        if page == 1 {
            for (i, r) in compare_buttons().into_iter().enumerate() {
                if r.contains(x, y) {
                    match i {
                        0 => {
                            self.shared.listen.store(false, Ordering::Release);
                            self.shared.bypass.store(true, Ordering::Release);
                            self.shared.monitor.store(0, Ordering::Release);
                        }
                        1 => {
                            self.shared.listen.store(false, Ordering::Release);
                            self.shared.bypass.store(false, Ordering::Release);
                            self.shared.monitor.store(1, Ordering::Release);
                        }
                        _ => {
                            self.shared.listen.store(true, Ordering::Release);
                            self.shared.bypass.store(false, Ordering::Release);
                            self.shared.monitor.store(2, Ordering::Release);
                        }
                    }
                    return true;
                }
            }
            if match_load().contains(x, y) {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title(&tr("Load or relink reference song"))
                    .add_filter("Audio", &["wav", "flac", "mp3", "ogg", "aif", "aiff"])
                    .pick_file()
                {
                    self.file_dropped(&path);
                }
                return true;
            }
            if match_clear().contains(x, y) {
                self.shared.request(String::new(), true);
                return true;
            }
            if match_measure().contains(x, y) {
                self.shared.measure();
                return true;
            }
            return false;
        }
        if Rect::new(16., 168., 140., 29.).contains(x, y) {
            if let Some(path) = rfd::FileDialog::new()
                .set_title(&tr("Load or relink reference song"))
                .add_filter("Audio", &["wav", "flac", "mp3", "ogg", "aif", "aiff"])
                .pick_file()
            {
                self.file_dropped(&path);
            }
            return true;
        }
        if Rect::new(166., 168., 90., 29.).contains(x, y) {
            self.shared.request(String::new(), true);
            return true;
        }
        if Rect::new(16., 212., 150., 34.).contains(x, y) {
            self.shared.listen.store(false, Ordering::Release);
            self.shared.bypass.store(false, Ordering::Release);
            self.shared.monitor.store(1, Ordering::Release);
            return true;
        }
        if Rect::new(176., 212., 150., 34.).contains(x, y) {
            self.shared.listen.store(true, Ordering::Release);
            self.shared.monitor.store(2, Ordering::Release);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lemon_small_fx::view::Target;
    use os_ui::Canvas;

    struct Defaults;
    impl Model for Defaults {
        fn norm(&self, id: &str) -> f32 {
            let k = SPEC.index(id).unwrap();
            let s = &SPEC.settings[k];
            (s.start - s.range.0) as f32 / (s.range.1 - s.range.0) as f32
        }
        fn plain(&self, id: &str) -> f32 {
            let k = SPEC.index(id).unwrap();
            SPEC.settings[k].start as f32
        }
        fn text(&self, id: &str) -> String {
            let k = SPEC.index(id).unwrap();
            value_text(k, SPEC.settings[k].start)
        }
    }

    #[test]
    fn spec_defaults_have_the_large_amount_knob_and_tree_switches() {
        assert_eq!(SPEC.settings[SPEC.index("amount").unwrap()].start, 50);
        assert_eq!(SPEC.settings[SPEC.index("amount").unwrap()].range, (0, 100));
        for id in ["balance", "width", "loudness"] {
            assert_eq!(SPEC.settings[SPEC.index(id).unwrap()].start, 1);
        }
        assert_eq!(SPEC.settings[SPEC.index("phase").unwrap()].start, 0);
        for (k, setting) in SPEC.settings.iter().enumerate() {
            for v in [setting.range.0, setting.start, setting.range.1] {
                let shown = value_text(k, v);
                assert_eq!(value_parse(k, &shown), Some(v), "{} {v} {shown}", setting.id);
            }
        }
    }

    #[test]
    fn match_page_renders_knob_switches_and_monitor_buttons() {
        let reference = crate::Reference::default();
        let panel = Panel {
            shared: reference.params.shared.clone(),
        };
        let mut canvas = Canvas::new(660, 420, 1.0).unwrap();
        let state = ViewState::default();
        assert!(panel.render(&mut canvas, &Defaults, &state, "").is_none());
        assert!(panel.click(140.0, 400.0, None));
        assert_eq!(panel.shared.page.load(Ordering::Relaxed), 1);
        let hits = panel.render(&mut canvas, &Defaults, &state, "").unwrap();
        assert!(hits.iter().any(|h| h.t == Target::Knob("amount".into())));
        for id in ["balance", "width", "loudness"] {
            assert!(
                hits.iter()
                    .any(|h| matches!(h.t, Target::Choice(ref s, _) if s == id)),
                "{id}"
            );
        }
        for v in [0, 1] {
            assert!(
                hits.iter()
                    .any(|h| h.t == Target::Choice("phase".into(), v))
            );
        }
        // Matching a page's monitor row switches among Before, After and Reference.
        assert!(panel.click(60.0, 238.0, None)); // Before
        assert!(panel.shared.bypass.load(Ordering::Relaxed));
        assert!(!panel.shared.listen.load(Ordering::Relaxed));
        assert!(panel.click(180.0, 238.0, None)); // After
        assert!(!panel.shared.bypass.load(Ordering::Relaxed));
        assert!(!panel.shared.listen.load(Ordering::Relaxed));
        assert!(panel.click(310.0, 238.0, None)); // Reference
        assert!(panel.shared.listen.load(Ordering::Relaxed));
        // Measuring listens to the mix, and a second press ends it.
        assert!(panel.click(300.0, 278.0, None));
        assert!(panel.shared.measuring.load(Ordering::Relaxed) && !panel.shared.listen.load(Ordering::Relaxed));
        assert!(panel.click(300.0, 278.0, None));
        assert!(!panel.shared.measuring.load(Ordering::Relaxed));
        // The Compare tab comes back to the old page.
        assert!(panel.click(50.0, 400.0, None));
        assert_eq!(panel.shared.page.load(Ordering::Relaxed), 0);
        assert!(panel.render(&mut canvas, &Defaults, &state, "").is_none());
    }
}
