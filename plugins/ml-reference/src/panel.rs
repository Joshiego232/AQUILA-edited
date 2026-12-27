// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! ML Reference's editor: the Compare page and the Match page.

use std::path::Path;
use std::sync::Arc;

use lemon_small_fx::editor::Extension;
use lemon_small_fx::view::Model;
use lemon_small_fx::{Card, Control, Mark, Setting, Spec};
use nih_plug::prelude::*;
use os_ui::{Canvas, Color, Font, Rect};

use crate::SharedRef;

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
        3 | 5 | 6 | 7 => {
            if v == 0 {
                "Off".into()
            } else {
                "On".into()
            }
        }
        4 => format!("{v}%"),
        8 => {
            if v == 0 {
                "Minimum".into()
            } else {
                "Linear".into()
            }
        }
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
    fn paint(&self, c: &mut Canvas, _: &dyn Model) {
        if !os_plugkit::visibility::stock_dsp_controls() {
            return;
        }
        button(c, Rect::new(16., 168., 140., 29.), "Load / relink…", false);
        button(c, Rect::new(166., 168., 90., 29.), "Clear", false);
        let path = self.shared.path.lock().unwrap();
        let name = Path::new(&*path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        text(c, 270., 175., &name.chars().take(48).collect::<String>());
        drop(path);
        let listen = self.shared.listen.load(std::sync::atomic::Ordering::Acquire);
        button(c, Rect::new(16., 212., 150., 34.), "Your mix", !listen);
        button(c, Rect::new(176., 212., 150., 34.), "Reference", listen);
        text(c, 346., 222., "A/B follows the DAW transport");
        for (i, label) in ["YOUR MIX", "REFERENCE RAW", "MATCH GAIN"]
            .iter()
            .enumerate()
        {
            let x = 16. + i as f32 * 210.;
            text(c, x, 266., label);
            let value = f32::from_bits(
                self.shared.levels[i].load(std::sync::atomic::Ordering::Relaxed),
            );
            text(
                c,
                x,
                286.,
                &if value.is_finite() {
                    format!("{value:.1} {}", if i < 2 { "LUFS" } else { "dB" })
                } else {
                    "Measuring…".into()
                },
            );
        }
        let listen = self.shared.listen.load(std::sync::atomic::Ordering::Acquire);
        let status = if self
            .shared
            .invalid_range
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            "Start is past the end of this reference. Reduce Start.".into()
        } else if listen
            && !self.shared.ready.load(std::sync::atomic::Ordering::Relaxed)
            && self.shared.message.lock().unwrap().starts_with("Ready.")
        {
            "Play your mix for at least 0.4 s to establish the level match.".into()
        } else {
            self.shared.message.lock().unwrap().clone()
        };
        text(c, 16., 322., &status.chars().take(90).collect::<String>());
        text(
            c,
            16.,
            346.,
            "Use last on Master • loudness match freezes while listening to Reference",
        );
        text(
            c,
            16.,
            369.,
            "Monitoring only: offline exports always keep your mix. Files stay linked.",
        );
    }
    fn click(&self, x: f32, y: f32, _: Option<&Arc<dyn GuiContext>>) -> bool {
        if !os_plugkit::visibility::stock_dsp_controls() {
            return false;
        }
        if Rect::new(16., 168., 140., 29.).contains(x, y) {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Load or relink reference song")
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
            self.shared
                .listen
                .store(false, std::sync::atomic::Ordering::Release);
            self.shared
                .bypass
                .store(false, std::sync::atomic::Ordering::Release);
            return true;
        }
        if Rect::new(176., 212., 150., 34.).contains(x, y) {
            self.shared
                .listen
                .store(true, std::sync::atomic::Ordering::Release);
            return true;
        }
        false
    }
}
