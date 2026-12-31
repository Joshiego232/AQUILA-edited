// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 Joshiego232
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Native, mouse-playable musical keyboard for AQUILA's typing mode.
//! Notes are routed through App::hold_key, the same note-on/note-off path
//! used by the piano-roll audition and computer typing keyboard.

use os_ui::{Font, Rect};

use crate::{
    app::{Action, State, Ui},
    typing_layout::Layout,
};

const KEY_COUNT: u8 = 36;
const KEY_HINT: &str = "Play this note; drag across keys to glissando";
const KEY_NAMES: [&str; 12] = [
    "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
];
const COMPUTER_KEYS: [&str; 24] = [
    "Z", "S", "X", "D", "C", "V", "G", "B", "H", "N", "J", "M",
    "Q", "2", "W", "3", "E", "R", "5", "T", "6", "Y", "7", "U",
];

fn black(note: u8) -> bool {
    matches!(note % 12, 1 | 3 | 6 | 8 | 10)
}

fn note_label(note: u8) -> String {
    // Match AQUILA's typing-octave convention: MIDI note 48 is labelled C4.
    format!("{}{}", KEY_NAMES[usize::from(note % 12)], note / 12)
}

fn button(ui: &mut Ui, r: Rect, label: &str, action: Action, hint: &'static str) {
    let hovered = ui.hit(r, action, hint);
    ui.c.fill_rrect(r, 3.0, if hovered { ui.t.button_hi } else { ui.t.sunken });
    ui.c.stroke_rrect(r, 3.0, 1.0, ui.t.button_border);
    ui.c.text_center(Font::new(12), r, ui.t.text, label);
}

/// Paint a three-octave keybed while the existing Ctrl+T typing mode is enabled.
pub fn paint(ui: &mut Ui, s: &State, panel: Rect) {
    if panel.w < 320.0 || panel.h < 112.0 {
        return;
    }

    ui.hit(panel, Action::Swallow, "Musical typing keyboard");
    ui.c.fill_rrect(panel, 7.0, ui.t.window_title);
    ui.c.stroke_rrect(panel.inset(0.5), 7.0, 1.0, ui.t.button_border);

    let header = Rect::new(panel.x + 10.0, panel.y + 4.0, panel.w - 20.0, 24.0);
    ui.c.text(Font::new(11), header.x, header.y + 7.0, ui.t.text, "MUSICAL TYPING");

    let octave = crate::typing_layout::octave();
    let config_w = 94.0;
    let plus_w = 25.0;
    let minus_w = 25.0;
    let gap = 5.0;
    let right = header.right();
    let plus = Rect::new(right - plus_w, header.y + 1.0, plus_w, 21.0);
    let minus = Rect::new(plus.x - gap - minus_w, header.y + 1.0, minus_w, 21.0);
    let config = Rect::new(minus.x - gap - config_w, header.y + 1.0, config_w, 21.0);
    let octave_rect = Rect::new(
        header.x + 122.0,
        header.y + 1.0,
        (config.x - header.x - 132.0).max(0.0),
        21.0,
    );

    if octave_rect.w > 44.0 {
        ui.c.text_center(Font::new(10), octave_rect, ui.t.text_dim, &format!("OCTAVE {}", octave + 4));
    }
    button(ui, minus, "−", Action::TypingOctave(-1), "Lower the musical-typing octave");
    button(ui, plus, "+", Action::TypingOctave(1), "Raise the musical-typing octave");

    let scaled = Layout::load().is_scaled(&s.piano.harmony);
    button(
        ui,
        config,
        if scaled { "SCALE ON ▾" } else { "SCALE OFF ▾" },
        Action::VirtualKeyboardConfig,
        "Choose key, scale and octave",
    );

    let bed = Rect::new(panel.x + 10.0, panel.y + 32.0, panel.w - 20.0, panel.h - 42.0);
    let base = (48 + octave * 12).clamp(0, 127) as u8;
    let note_count = KEY_COUNT.min((128u16 - u16::from(base)) as u8);
    let white_count = (0..note_count)
        .filter(|offset| !black((u16::from(base) + u16::from(*offset)) as u8))
        .count()
        .max(1);
    let white_width = bed.w / white_count as f32;
    let black_width = (white_width * 0.58).clamp(7.0, 30.0);
    let black_height = bed.h * 0.61;
    let layout = Layout::load();
    let held = s.piano.held;
    let typed = &s.piano.typed;

    let mut white_index = 0usize;
    for offset in 0..note_count {
        let pitch = (u16::from(base) + u16::from(offset)) as u8;
        if black(pitch) {
            continue;
        }
        let x = bed.x + white_index as f32 * white_width;
        let key = Rect::new(x, bed.y, (white_width - 1.0).max(1.0), bed.h);
        white_index += 1;

        let allowed = layout.allows_pitch(pitch, &s.piano.harmony);
        let is_held = held == Some(i32::from(pitch))
            || typed.iter().any(|(_, note)| *note == i32::from(pitch));
        let hovered = if allowed {
            ui.hit(key, Action::VirtualKey(pitch), KEY_HINT)
        } else {
            ui.hit(key, Action::Swallow, "Outside the selected typing scale")
        };

        let face = if is_held {
            ui.t.key_lit
        } else if !allowed {
            ui.t.button_disabled
        } else if hovered {
            ui.t.key_white
        } else {
            ui.t.key_white_left
        };
        ui.c.fill_rrect(key, 2.0, face);
        ui.c.stroke_rrect(key.inset(0.5), 2.0, 0.8, ui.t.button_border);

        ui.c.text_center(
            Font::new(9),
            Rect::new(key.x, key.bottom() - 19.0, key.w, 13.0),
            ui.t.text_dim,
            &note_label(pitch),
        );
        if offset < 24 {
            ui.c.text_center(
                Font::new(8),
                Rect::new(key.x, key.y + 4.0, key.w, 11.0),
                ui.t.text_dim,
                COMPUTER_KEYS[usize::from(offset)],
            );
        }
    }

    // Black keys are painted last so they stay visually and interactively on top.
    white_index = 0;
    for offset in 0..note_count {
        let pitch = (u16::from(base) + u16::from(offset)) as u8;
        if black(pitch) {
            let x = bed.x + white_index as f32 * white_width - black_width / 2.0;
            let key = Rect::new(x, bed.y, black_width, black_height);
            let allowed = layout.allows_pitch(pitch, &s.piano.harmony);
            let is_held = held == Some(i32::from(pitch))
                || typed.iter().any(|(_, note)| *note == i32::from(pitch));
            let hovered = if allowed {
                ui.hit(key, Action::VirtualKey(pitch), KEY_HINT)
            } else {
                ui.hit(key, Action::Swallow, "Outside the selected typing scale")
            };
            let face = if is_held {
                ui.t.key_black_lit
            } else if !allowed {
                ui.t.button_disabled
            } else if hovered {
                ui.t.key_black_left
            } else {
                ui.t.key_black
            };
            ui.c.fill_rrect(key, 2.5, face);
            ui.c.stroke_rrect(key.inset(0.5), 2.0, 0.7, ui.t.button_border);
            ui.c.text_center(
                Font::new(7),
                Rect::new(key.x, key.y + 5.0, key.w, 10.0),
                ui.t.key_label,
                KEY_NAMES[usize::from(pitch % 12)],
            );
        } else {
            white_index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keybed_uses_three_octaves_and_chromatic_accidentals() {
        assert_eq!(KEY_COUNT, 36);
        assert!(!black(48));
        assert!(black(49));
        assert!(!black(50));
        assert!(black(51));
        assert!(!black(52));
    }

    #[test]
    fn labels_follow_aquila_typing_octave_convention() {
        assert_eq!(note_label(48), "C4");
        assert_eq!(note_label(49), "C♯4");
        assert_eq!(note_label(60), "C5");
    }
}
