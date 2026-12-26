// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Finds the place of a knob from what the plugin writes beside it: "-38 dB", "1.2 kHz", "4:1", "Slow".

use os_host::{ParamInfo, Plugin};

/// What a text amounts to, for telling which of two is nearer: "1.2 kHz" is 1200, "20 µs" 0.02, "-6.0 dB" -6. Times are
/// counted in milliseconds.
pub fn amount(text: &str) -> Option<f64> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let rest = &text[start..];
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
    let number: f64 = rest[..end].trim_end_matches('.').parse().ok()?;
    let unit = rest[end..].trim_start().to_lowercase();
    let by = if unit.starts_with('k') { 1000. }
        else if unit.starts_with("µs") || unit.starts_with("μs") || unit.starts_with("us") { 0.001 }
        else if unit == "s" || unit.starts_with("s ") || unit.starts_with("sec") { 1000. }
        else { 1. };
    Some(if text[..start].trim_end().ends_with(['-', '−', '–']) { -number * by } else { number * by })
}

/// Whether two texts say the same, whatever their spaces and capitals.
pub fn same(a: &str, b: &str) -> bool {
    let bare = |t: &str| t.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect::<String>();
    bare(a) == bare(b)
}

/// The normalized value at which knob `info` reads `text`, or comes nearest to its number. None when it never does.
pub fn place(plugin: &dyn Plugin, info: &ParamInfo, text: &str) -> Option<f64> {
    let read = |at: f64| plugin.param_text(info.id, at).unwrap_or_default();
    // A list, a switch, or a knob with few steps: each one is read.
    let cells = if (1..=2048).contains(&info.steps) { info.steps } else { 256 };
    let at = |i: usize| i as f64 / f64::from(cells);
    let all: Vec<String> = (0..=cells as usize).map(|i| read(at(i))).collect();
    if let Some(i) = all.iter().position(|t| same(t, text)) { return Some(at(i)); }
    let want = amount(text)?;
    let read_as: Vec<Option<f64>> = all.iter().map(|t| amount(t)).collect();
    if cells == info.steps {
        let near = |i: &usize| read_as[*i].map_or(f64::INFINITY, |v| (v - want).abs());
        let best = (0..all.len()).min_by(|a, b| near(a).total_cmp(&near(b)))?;
        // Half a step more than between it and its neighbours is no longer this knob's.
        let step = [best.checked_sub(1), Some(best + 1)].into_iter().flatten()
            .filter_map(|i| Some((read_as.get(i).copied()?? - read_as[best]?).abs())).fold(0., f64::max);
        return (near(&best) <= step).then(|| at(best));
    }
    let cell = (0..all.len() - 1).find(|&i| matches!((read_as[i], read_as[i + 1]), (Some(a), Some(b)) if (a - want) * (b - want) <= 0.))?;
    let rising = read_as[cell + 1] > read_as[cell];
    let (mut low, mut high) = (at(cell), at(cell + 1));
    for _ in 0..40 {
        let middle = (low + high) / 2.;
        match amount(&read(middle)) {
            Some(v) if v == want => return Some(middle),
            Some(v) if (v < want) == rising => low = middle,
            Some(_) => high = middle,
            None => return None,
        }
    }
    let off = |at: f64| amount(&read(at)).map_or(f64::INFINITY, |v| (v - want).abs());
    Some(if off(low) <= off(high) { low } else { high })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Knob { desc: os_host::Descriptor, steps: u32, says: fn(f64) -> String }
    impl os_host::Instrument for Knob {
        fn note_on(&mut self, _: u32, _: u8, _: f32) {}
        fn note_off(&mut self, _: u32, _: u8) {}
        fn process(&mut self, _: u32, _: &mut [f32], _: &mut [f32]) {}
    }
    impl os_host::HostedEffect for Knob {
        fn process_fx(&mut self, _: u32, _: &mut [f32], _: &mut [f32]) {}
        fn reported_delay_fx(&self) -> u32 { 0 }
        fn reset_fx(&mut self) {}
        fn param_fx(&mut self, _: u32, _: u32, _: f64) {}
    }
    impl Plugin for Knob {
        fn desc(&self) -> &os_host::Descriptor { &self.desc }
        fn activate(&mut self, _: u32) -> bool { true }
        fn idle(&mut self) {}
        fn has_editor(&self) -> bool { false }
        fn editor_open(&self) -> bool { false }
        fn open_editor(&mut self, _: *mut std::ffi::c_void, _: f32) -> Result<(u32, u32), String> { Err("No editor".into()) }
        fn editor_size(&self) -> Option<(u32, u32)> { None }
        fn close_editor(&mut self) {}
        fn save_state(&self) -> Option<Vec<u8>> { None }
        fn load_state(&mut self, _: &[u8]) -> bool { false }
        fn param_text(&self, _: u32, value: f64) -> Option<String> { Some((self.says)(value)) }
    }
    fn found(steps: u32, says: fn(f64) -> String, text: &str) -> Option<String> {
        let info = ParamInfo { id: 0, name: "Knob".into(), unit: String::new(), group: String::new(), min: 0., max: 1., default: 0., steps,
            automatable: true, read_only: false, hidden: false, bypass: false, enumerated: false };
        let desc = os_host::Descriptor {
            format: os_host::Format::Native, id: "test.knob".into(), name: "Knob".into(), vendor: String::new(),
            version: "1".into(), features: Vec::new(), kind: os_host::Kind::Effect, path: std::path::PathBuf::new(),
        };
        let knob = Knob { desc, steps, says };
        assert_eq!(knob.steps, info.steps);
        place(&knob, &info, text).map(says)
    }

    #[test]
    fn a_text_amounts_to_a_number() {
        for (text, number) in [("1.2 kHz", 1200.), ("85Hz", 85.), ("-19.0dB  0.11", -19.), ("20 µs", 0.02), ("3.20 s", 3200.), ("50 ms", 50.), ("4.0:1", 4.), ("+3 st", 3.), ("− 6 dB", -6.)] {
            assert!((amount(text).unwrap() - number).abs() < 1e-9, "{text}");
        }
        assert_eq!(amount("Off"), None);
        assert!(same("Look-ahead", "look-AHEAD ") && !same("1 band", "3 bands"));
    }

    #[test]
    fn a_knob_is_found_by_what_it_reads() {
        let list = |v: f64| ["Slow", "Fast", "Stop"][(v * 2.).round() as usize].to_owned();
        assert_eq!(found(2, list, "fast").as_deref(), Some("Fast"));
        assert_eq!(found(2, list, "Quick"), None);
        let frequency = |v: f64| { let hz = 20. * 1000f64.powf(v); if hz < 1000. { format!("{hz:.0} Hz") } else { format!("{:.2} kHz", hz / 1000.) } };
        assert_eq!(found(0, frequency, "85 Hz").as_deref(), Some("85 Hz"));
        assert_eq!(found(0, frequency, "7.5 kHz").as_deref(), Some("7.50 kHz"));
        assert_eq!(found(0, frequency, "7500").as_deref(), Some("7.50 kHz"));
        assert_eq!(found(0, frequency, "30 kHz"), None, "past the knob's end");
        // A knob that falls as it is turned up.
        assert_eq!(found(0, |v| format!("{:.1} dB", -60. * v), "-12 dB").as_deref(), Some("-12.0 dB"));
        // In whole steps: the nearest one, but nothing past the ends.
        let decibels = |v: f64| format!("{} dB", (v * 40.).round() - 40.);
        assert_eq!(found(40, decibels, "-18.4 dB").as_deref(), Some("-18 dB"));
        assert_eq!(found(40, decibels, "12 dB"), None);
        assert_eq!(found(0, |v| if v == 0. { "Off".into() } else { format!("{:.0} Hz", 30. + 270. * v) }, "off").as_deref(), Some("Off"));
    }
}
