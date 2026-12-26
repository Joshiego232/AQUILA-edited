// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use aquila_synths::proof::*;

use super::presets::PRESETS;
use super::*;

/// One string by itself, without anything that moves.
const BARE: &[(&str, &str)] = &[
    ("body", "None"), ("sway", "0"), ("stretch", "0"), ("sympathy", "0"), ("noise", "0"), ("stiff", "0"), ("velocity", "0"), ("touch", "0"), ("width", "0"), ("decay", "8 s"), ("finger", "0"),
];

fn bare(and: &[(&str, &str)]) -> Bench<Pluck> { Bench::new(RATE, &[BARE, and].concat()) }
fn key_hertz(key: f64) -> f64 { 440.0 * 2f64.powf((key - 69.0) / 12.0) }
/// How far the partial of `v` near `hz` is from it, in cents: by how much it runs ahead or falls behind from a place to
/// one shortly after it, and then, that known, to one much later.
fn off(v: &[f32], hz: f64, rate: f32) -> f64 {
    let (long, last) = (v.len() * 2 / 5, v.len() - v.len() * 2 / 5);
    let turn = |from: usize| {
        let (mut re, mut im) = (0.0, 0.0);
        for (k, x) in v[from..from + long].iter().enumerate() {
            let at = k as f64 / long as f64;
            let window = 0.35875 - 0.48829 * (std::f64::consts::TAU * at).cos() + 0.14128 * (2.0 * std::f64::consts::TAU * at).cos() - 0.01168 * (3.0 * std::f64::consts::TAU * at).cos();
            let (s, c) = (std::f64::consts::TAU * hz * (from + k) as f64 / f64::from(rate)).sin_cos();
            (re, im) = (re + f64::from(*x) * window * c, im - f64::from(*x) * window * s);
        }
        im.atan2(re) / std::f64::consts::TAU
    };
    let soon = last / 12;
    let (a, b, c) = (turn(0), turn(soon), turn(last));
    let near = (b - a - (b - a).round()) * last as f64 / soon as f64;
    let whole = c - a + (near - (c - a)).round();
    1200.0 * (1.0 + whole / last as f64 * f64::from(rate) / hz).log2()
}

/// How loud a note is at its loudest, as the ear takes short sounds: weighted after ITU-R BS.1770, over 125 ms, in dB.
fn loudest((l, r): &Stereo) -> f64 {
    let share = 1.0 - (-1.0 / (0.125 * f64::from(RATE))).exp();
    let stages = [([1.53512485958697, -2.69169618940638, 1.19839281085285], [-1.69065929318241, 0.73248077421585]), ([1.0, -2.0, 1.0], [-1.99004745483398, 0.99007225036621])];
    let (mut held, mut mean, mut most) = ([[[0.0f64; 2]; 2]; 2], 0.0, 0.0f64);
    for (l, r) in l.iter().zip(r) {
        let mut sum = 0.0;
        for (x, held) in [l, r].into_iter().zip(&mut held) {
            let mut x = f64::from(*x);
            for ((b, a), z) in stages.iter().zip(held) {
                let y = b[0] * x + z[0];
                *z = [b[1] * x - a[0] * y + z[1], b[2] * x - a[1] * y];
                x = y;
            }
            sum += x * x;
        }
        mean += (sum - mean) * share;
        most = most.max(mean);
    }
    10.0 * most.max(1e-12).log10() - 0.691
}

#[test]
fn it_holds() { holds::<Pluck>(&[], &[("body", "None"), ("pickup", "100"), ("course", "Twelve"), ("place", "35"), ("mode", "Mono")]); }

#[test]
fn the_factory_presets() { presets::<Pluck>(PRESETS); }

#[test]
fn it_is_in_tune_at_every_rate() {
    for rate in [8000.0, 44_100.0, 96_000.0] {
        // Up to C7, and up to C8 where the rate has room for it.
        for key in [28u8, 34, 40, 46, 52, 58, 64, 70, 76, 82, 88, 92, 96, 100, 104, 108].into_iter().filter(|k| *k <= 96 || rate > 40_000.0) {
            let hz = key_hertz(key.into());
            for set in [&[][..], &[("stiff", "60")], &[("stiff", "100")], &[("decay", "4 s"), ("damp", "70")]] {
                let mut bench = Bench::<Pluck>::new(rate, &[BARE, set].concat());
                bench.on(key, 0.8);
                bench.run(0.05);
                let off = off(&bench.run(if key < 60 { 0.7 } else { 0.4 }).0, hz, rate);
                assert!(off.abs() < 1.0, "{key} at {rate} with {set:?}: {off:+.2} cents");
            }
        }
        // As it opens, with all that moves in it.
        for key in [40u8, 64, 84] {
            let mut bench = Bench::<Pluck>::new(rate, &[]);
            bench.on(key, 0.8);
            bench.run(0.3);
            let off = off(&bench.run(0.7).0, key_hertz(key.into()), rate);
            assert!(off.abs() < 1.5, "{key} at {rate}: {off:+.2} cents");
        }
    }
}

#[test]
fn bends_and_glides_stay_in_tune() {
    let mut bench = bare(&[("stiff", "35")]);
    bench.on(52, 0.8);
    bench.run(0.1);
    for (value, key) in [(1.0, 54.0), (0.25, 51.0), (0.5, 52.0)] {
        bench.event(NoteEvent::MidiPitchBend { timing: 0, channel: 0, value });
        bench.run(0.05);
        let off = off(&bench.run(0.5).0, key_hertz(key), RATE);
        assert!(off.abs() < 1.0, "bent to {key}: {off:+.2} cents");
    }
    // Two octaves in three seconds, heard for a moment on the way.
    let mut bench = bare(&[("mode", "Legato"), ("glide", "3 s"), ("decay", "30 s")]);
    bench.on(45, 0.8);
    bench.run(0.2);
    bench.on(69, 0.8);
    let mut at = 0.0;
    for key in [49.0, 57.0, 65.0] {
        let here = (key - 45.0) / 8.0 - 0.03;
        bench.run(here - at);
        at = here + 0.06;
        let off = off(&bench.run(0.06).0, key_hertz(key.into()), RATE);
        assert!(off.abs() < 4.0, "on the way, at {key}: {off:+.2} cents");
    }
    bench.run(1.0);
    let off = off(&bench.run(0.5).0, 440.0, RATE);
    assert!(off.abs() < 1.0, "there: {off:+.2} cents");
}

#[test]
fn a_string_rings_as_long_as_the_knob_says() {
    // On middle C; an octave down a string rings half as long again.
    for (text, key, wanted) in [("1 s", 60u8, 1.0), ("4 s", 60, 4.0), ("12 s", 60, 12.0), ("4 s", 48, 5.856), ("4 s", 84, 1.866)] {
        let mut bench = bare(&[("decay", text)]);
        bench.on(key, 0.8);
        bench.run(0.1);
        let (hz, part) = (key_hertz(key.into()), (wanted * 0.2) as f32);
        let from = level(&bench.run(0.1).0, hz, RATE);
        bench.run(part - 0.1);
        let long = f64::from(part) * 60.0 / (db(from) - db(level(&bench.run(0.1).0, hz, RATE)));
        assert!((long / wanted - 1.0).abs() < 0.03, "{text} on {key}: {long:.2} s");
    }
    // With both directions it is quick, then slow, and still down by 60 dB then.
    for sway in ["40", "100"] {
        let mut bench = bare(&[("decay", "2 s"), ("sway", sway)]);
        bench.on(60, 0.8);
        bench.run(0.02);
        let hz = key_hertz(60.0);
        let first = db(level(&bench.run(0.1).0, hz, RATE));
        bench.run(0.88);
        let half = first - db(level(&bench.run(0.1).0, hz, RATE));
        bench.run(0.8);
        let whole = first - db(level(&bench.run(0.2).0, hz, RATE));
        assert!((53.0..68.0).contains(&whole) && half > 0.5 * whole + 2.0, "sway {sway}: {half:.1} dB, then {whole:.1} dB");
    }
}

#[test]
fn highs_die_first_and_damping_says_how_much() {
    // A partial near 3 kHz against the lowest one: a third of a second, or most of one.
    let long = |damp: &str, n: f64| {
        let mut bench = bare(&[("damp", damp), ("place", "23"), ("hard", "80")]);
        bench.on(57, 0.8);
        bench.run(0.05);
        let from = db(level(&bench.run(0.08).0, 220.0 * n, RATE));
        bench.run(0.12);
        0.2 * 60.0 / (from - db(level(&bench.run(0.08).0, 220.0 * n, RATE)))
    };
    let mut before = 99.0;
    for damp in ["10", "30", "50", "70"] {
        let (low, high) = (long(damp, 1.0), long(damp, 14.0));
        assert!(high < 0.8 * low && high < 0.62 * before, "damping {damp}: {low:.2} s below, {high:.2} s above");
        before = high;
    }
}

#[test]
fn a_stiff_string_lets_its_highs_run_ahead() {
    let mut bench = bare(&[("stiff", "40"), ("hard", "80"), ("damp", "10")]);
    bench.on(45, 0.8);
    bench.run(0.1);
    let v = bench.run(0.25).0;
    let b = f64::from(bench.synth.patch.stiff);
    for (n, most) in [(4.0, 2.0), (9.0, 5.0), (16.0, 14.0)] {
        let wanted = 110.0 * n * ((1.0 + b * n * n) / (1.0 + b)).sqrt();
        // Within half a semitone, so that no other partial is near.
        let heard = (-100..=100).max_by(|x, y| { let of = |k: i32| level(&v, wanted * 2f64.powf(f64::from(k) / 2400.0), RATE); of(*x).total_cmp(&of(*y)) }).unwrap();
        let off = f64::from(heard) / 2.0;
        assert!(off.abs() < most, "partial {n}: {off:+.1} cents of {:+.1}", 1200.0 * (wanted / 110.0 / n).log2());
    }
}

#[test]
fn the_highs_of_a_steel_string_ring_on() {
    // On recorded ones a partial at 6 kHz takes seconds to fall by 60 dB, not a third of one.
    let mut bench = bare(&[("damp", "32"), ("hard", "90"), ("decay", "4.5 s")]);
    bench.on(64, 0.8);
    bench.run(0.05);
    let (hz, v) = (key_hertz(64.0) * 18.0, bench.run(0.5).0);
    let long = 0.4 * 60.0 / (db(level(&v[..4800], hz, RATE)) - db(level(&v[19_200..], hz, RATE)));
    assert!((1.0..3.5).contains(&long), "{long:.2} s");
}

/// How loud the loudest part from 40 Hz to 20 kHz is that belongs to no partial of a key, against the loudest partial, in
/// dB: a third of a second, soon after the pluck.
fn odd(key: u8, rate: f32, set: &[(&str, &str)]) -> f64 {
    let mut bench = Bench::<Pluck>::new(rate, &[BARE, &[("hard", "100"), ("damp", "10")], set].concat());
    bench.on(key, 1.0);
    bench.run(0.15);
    let v = bench.run(0.35).0;
    let (hz, bins) = (pitch(&v, key_hertz(key.into()), rate), spectrum(&v));
    let each = f64::from(rate) / (2.0 * bins.len() as f64);
    let (mut own, mut other) = (1e-12f64, 1e-12f64);
    for (k, a) in bins.iter().enumerate() {
        let f = k as f64 * each;
        if !(40.0..20_000.0).contains(&f) { continue; }
        if (f - (f / hz).round().max(1.0) * hz).abs() <= 6.0 * each { own = own.max(*a); } else { other = other.max(*a); }
    }
    db(other / own)
}

#[test]
fn high_notes_do_not_fold_back() {
    for (set, most) in [(&[][..], -84.0), (&[("pickup", "100")][..], -78.0), (&[("buzz", "30")], -72.0)] {
        for key in [79u8, 88, 96] {
            let rest = odd(key, RATE, set);
            assert!(rest < most, "{key} with {set:?}: {rest:.1} dB");
        }
    }
    // A string that slaps its bridge harder moves so fast that its partials have wide feet. That is its own sound: at
    // twice the rate, where nothing could fold back, there is as much of it.
    for (key, buzz) in [(79u8, "60"), (91, "100")] {
        let (here, above) = (odd(key, RATE, &[("buzz", buzz)]), odd(key, 192_000.0, &[("buzz", buzz)]));
        assert!(here < above + 3.0, "{key} with {buzz}: {here:.1} dB, {above:.1} dB at twice the rate");
    }
}

#[test]
fn a_buzzing_string_never_grows() {
    for rate in [22_050.0, 48_000.0, 192_000.0] {
        for buzz in ["30", "70", "100"] {
            for key in [24, 45, 79, 100] {
                let mut bench = Bench::<Pluck>::new(rate, &[BARE, &[("buzz", buzz), ("decay", "30 s"), ("damp", "0"), ("hard", "100"), ("release", "Ring")]].concat());
                bench.on(key, 1.0);
                let first = rms(&bench.run(0.5).0);
                let mut before = first;
                for _ in 0..4 {
                    let now = rms(&bench.run(0.5).0);
                    assert!(now.is_finite() && now < before * 1.01, "{key}, {buzz} at {rate}: {before} to {now}");
                    before = now;
                }
            }
        }
    }
}

#[test]
fn a_buzz_keeps_the_highs_alive_and_the_pitch() {
    let heard = |buzz: &str| {
        let mut bench = bare(&[("buzz", buzz), ("damp", "20"), ("place", "30")]);
        bench.on(48, 0.9);
        bench.run(1.0);
        let v = bench.run(0.7).0;
        let hz = key_hertz(48.0);
        let highs: f64 = (15..30).map(|n| level(&v, hz * f64::from(n), RATE).powi(2)).sum();
        (10.0 * highs.log10() - db(level(&v, hz, RATE)), off(&v, hz, RATE))
    };
    let ((plain, _), (buzzing, off)) = (heard("0"), heard("70"));
    assert!(buzzing > plain + 12.0, "{plain:.1} and {buzzing:.1} dB");
    assert!(off.abs() < 2.0, "{off:+.2} cents");
}

#[test]
fn keys_that_come_up_stop_the_string_in_time() {
    for (text, wanted) in [("50 ms", 0.05), ("400 ms", 0.4)] {
        let mut bench = bare(&[("release", text)]);
        bench.on(60, 0.8);
        let before = rms(&bench.run(0.3).0[9600..]);
        bench.off(60);
        bench.run(wanted as f32);
        let after = db(rms(&bench.run(0.05).0)) - db(before);
        assert!((-90.0..-52.0).contains(&after), "{text}: {after:.1} dB");
        bench.run(2.0);
        assert!(!bench.synth.player().0.playing());
    }
    let mut bench = bare(&[("release", "Ring")]);
    let v = bench.note(60, 0.8, 0.3, 0.7).0;
    assert!(db(rms(&v[38_400..])) > db(rms(&v[9600..14_400])) - 8.0);
}

#[test]
fn twelve_strings_are_an_octave_apart_below_and_alike_above() {
    // The two are half a semitone apart, to be told from each other, and as loud: each lies as far from the note. How loud
    // the second one is on its own pitch and an octave over it.
    let second = |course: &str, key: u8| {
        let mut bench = bare(&[("course", course), ("detune", "50"), ("second", "100"), ("place", "20")]);
        bench.on(key, 0.8);
        bench.run(0.1);
        let v = bench.run(1.4).0;
        let of = |octave: f64, cents: f64| level(&v, octave * key_hertz(f64::from(key) + cents / 100.0), RATE);
        [db(of(1.0, 25.0) / of(1.0, -25.0)), db(of(2.0, 25.0) / of(1.0, -25.0))]
    };
    for (course, key, octave) in [("Unison", 45, false), ("Octave", 45, true), ("Twelve", 45, true), ("Twelve", 64, false), ("Octave", 64, true)] {
        let [alike, above] = second(course, key);
        assert!((alike > -12.0) != octave && above > -20.0, "{course} on {key}: {alike:.1} and {above:.1} dB");
    }
}

#[test]
fn a_course_is_in_tune_as_a_whole() {
    for second in ["100", "60"] {
        let mut bench = bare(&[("course", "Unison"), ("detune", "50"), ("second", second), ("decay", "12 s")]);
        bench.on(57, 0.8);
        bench.run(0.1);
        let v = bench.run(1.4).0;
        // Where the middle of its lowest partials lies, by their strength.
        let (mut sum, mut all) = (0.0, 0.0);
        for cent in -60..=60 { let a = level(&v, key_hertz(57.0 + f64::from(cent) / 100.0), RATE).powi(2); (sum, all) = (sum + a * f64::from(cent), all + a); }
        assert!((sum / all).abs() < 4.0, "{second}: {:+.1} cents", sum / all);
    }
}

#[test]
fn no_two_plucks_are_alike() {
    let mut bench = Bench::<Pluck>::new(RATE, &[]);
    let one = bench.note(57, 0.8, 0.4, 3.0).0;
    let two = bench.note(57, 0.8, 0.4, 3.0).0;
    // The second one goes the other way.
    let apart: Vec<f32> = one.iter().zip(&two).map(|(a, b)| a + b).collect();
    let apart = db(rms(&apart[..19_200])) - db(rms(&one[..19_200]));
    assert!((-32.0..-4.0).contains(&apart), "{apart:.1} dB");
    assert!((db(rms(&one[..19_200])) - db(rms(&two[..19_200]))).abs() < 1.5);
}

#[test]
fn no_key_stands_out() {
    // Partials that meet a resonance of the body made some keys 10 dB louder than others a tone away.
    for (body, from) in [("Large guitar", 40), ("Small guitar", 48), ("Double bass", 28), ("Harp", 36), ("Box", 48), ("Skin", 50)] {
        let loud: Vec<f64> = (from..from + 30u8).map(|key| { let mut bench = Bench::<Pluck>::new(RATE, &[("body", body)]); bench.on(key, 0.8); loudest(&bench.run(0.4)) }).collect();
        for k in 5..25 {
            let around = loud[k - 5..=k + 5].iter().sum::<f64>() / 11.0;
            assert!((loud[k] - around).abs() < 3.2, "{body}, key {}: {:+.1} dB against its neighbours", from + k as u8, loud[k] - around);
        }
        let (low, high) = (loud[..10].iter().sum::<f64>() / 10.0, loud[20..].iter().sum::<f64>() / 10.0);
        assert!((low - high).abs() < 5.0, "{body}: {low:.1} dB below, {high:.1} dB above");
    }
}

#[test]
fn one_voice_plucks_as_loud_as_many() {
    // A leap while the last key still dies away, and two keys at once.
    let after = |mode: &str, before: Option<(u8, f32)>, key: u8| {
        let mut bench = bare(&[("mode", mode), ("release", "250 ms")]);
        if let Some((old, gap)) = before {
            bench.on(old, 0.8);
            if gap > 0.0 { bench.run(0.4); bench.off(old); bench.run(gap); }
        }
        bench.on(key, 0.8);
        loudest(&bench.run(0.4))
    };
    for key in [52, 64, 76, 88] {
        let alone = after("Poly", None, key);
        for (mode, before) in [("Mono", (45, 0.02)), ("Mono", (60, 0.1)), ("Legato", (57, 0.05)), ("Legato", (48, 0.0)), ("Mono", (48, 0.0))] {
            let here = after(mode, Some(before), key);
            assert!((here - alone).abs() < 2.5, "{mode}, {key} after {before:?}: {here:.1} dB, alone {alone:.1}");
        }
    }
}

#[test]
fn the_presets_are_as_loud_as_each_other() {
    let mut loud: Vec<(f64, &str)> = PRESETS.iter().map(|(name, set)| {
        let mut bench = Bench::<Pluck>::new(RATE, set);
        let middle = if name.starts_with("Bass") { 36 } else { 60 };
        let notes = [-8i32, -5, 0, 4, 7, 12].map(|off| loudest(&bench.note((middle + off) as u8, 0.8, 0.35, 0.05)));
        (notes.iter().sum::<f64>() / 6.0, *name)
    }).collect();
    loud.sort_by(|a, b| a.0.total_cmp(&b.0));
    let middle = loud[loud.len() / 2].0;
    for (v, name) in &loud { assert!((v - middle).abs() < 2.0, "{name}: {v:.1} dB, the middle one {middle:.1}"); }
}

#[test]
fn strings_that_ring_on_can_still_be_stopped() {
    let mut bench = bare(&[("release", "Ring"), ("decay", "10 s")]);
    bench.note(60, 0.8, 0.1, 0.3);
    bench.change(&[("release", "50 ms")]);
    bench.run(1.0);
    assert!(!bench.synth.player().0.playing());
}

#[test]
fn eight_keys_stay_under_the_top() {
    for (name, set) in PRESETS {
        for from in 36..60u8 {
            let mut bench = Bench::<Pluck>::new(RATE, set);
            for up in [0, 7, 12, 16, 19, 24, 28, 31] { bench.on(from + up, 1.0); }
            let (l, r) = bench.run(0.5);
            assert!(peak(&l).max(peak(&r)) < 1.0, "{name}, from {from}: {} {}", peak(&l), peak(&r));
        }
    }
    let mut bench = Bench::<Pluck>::new(RATE, &[]);
    bench.on(60, 0.8);
    let (l, r) = bench.run(0.5);
    let top = db(peak(&l).max(peak(&r)).into());
    assert!((-14.5..-10.5).contains(&top), "one key: {top:.1} dB");
}

#[test]
fn stolen_voices_and_moved_knobs_do_not_click() {
    // Round tones, so that a jump would stand out.
    let soft = &[("place", "50"), ("hard", "0"), ("release", "2 s")][..];
    let steepest = |v: &[f32]| v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    let mut bench = bare(soft);
    let mut all = Vec::new();
    for k in 0..70u32 {
        let key = 40 + (k * 7 % 31) as u8;
        bench.on(key, 0.8);
        all.extend(bench.run(0.02).0);
        bench.off(key);
    }
    assert!(steepest(&all) < 0.09 * peak(&all), "{} of {}", steepest(&all), peak(&all));
    // One string that is stopped and plucked again and again, with a hammered key now and then.
    for mode in ["Mono", "Legato"] {
        let mut bench = bare(&[soft, &[("mode", mode), ("release", "150 ms")]].concat());
        let mut all = Vec::new();
        for k in 0..40u32 {
            let key = 40 + (k * 5 % 23) as u8;
            bench.on(key, 0.8);
            all.extend(bench.run(0.03 + 0.007 * (k % 5) as f32).0);
            if k % 3 > 0 { bench.off(key); all.extend(bench.run(0.02 + 0.03 * (k % 4) as f32).0); }
        }
        assert!(steepest(&all) < 0.09 * peak(&all), "{mode}: {} of {}", steepest(&all), peak(&all));
    }
    for (id, to) in [("mute", "100"), ("decay", "100 ms"), ("damp", "100"), ("stiff", "100"), ("buzz", "100"), ("sway", "100"), ("body", "Harp"), ("body", "Skin"), ("size", "200"), ("tone", "-100"), ("sympathy", "100"), ("pickup", "100"), ("output", "-24"), ("pickup_at", "2"), ("pickup_at", "50")] {
        let mut bench = bare(&[soft, if id == "pickup_at" { &[("pickup", "100")] } else { &[] }].concat());
        bench.on(57, 0.8);
        let before = steepest(&bench.run(0.5).0[12_000..]);
        bench.change(&[(id, to)]);
        let after = steepest(&bench.run(0.1).0);
        // No steeper than the sound was before, or than it is from then on.
        let most = 1.7 * before.max(steepest(&bench.run(0.3).0));
        assert!(after < most, "{id}: {after} after {before}, {most} at most");
    }
}

#[test]
fn one_voice_goes_back_to_the_key_that_is_still_down() {
    for stiff in ["0", "50"] {
        let mut bench = bare(&[("mode", "Legato"), ("stiff", stiff), ("decay", "12 s")]);
        for (key, down, hz) in [(45, true, 110.0), (57, true, 220.0), (57, false, 110.0), (69, true, 440.0), (69, false, 110.0)] {
            if down { bench.on(key, 0.8); } else { bench.off(key); }
            bench.run(0.1);
            let off = off(&bench.run(0.4).0, hz, RATE);
            assert!(off.abs() < 1.0, "{key}: {off:+.2} cents");
        }
        bench.off(45);
        bench.run(3.0);
        assert!(!bench.synth.player().0.playing());
    }
}

#[test]
fn what_is_no_number_is_no_harm() {
    let mut bench = Bench::<Pluck>::new(RATE, &[("course", "Unison"), ("buzz", "50")]);
    bench.on(60, f32::NAN);
    bench.on(64, 0.8);
    for tuning in [f32::NAN, f32::INFINITY, -1e9, 1e9, 0.0] {
        bench.event(NoteEvent::PolyTuning { timing: 0, voice_id: None, channel: 0, note: 64, tuning });
        assert!(bench.run(0.05).0.iter().all(|v| v.is_finite() && v.abs() < 4.0), "{tuning}");
    }
    let off = { bench.run(0.1); off(&bench.run(0.5).0, key_hertz(64.0), RATE) };
    assert!(off.abs() < 6.0, "in tune again: {off:+.2} cents");
}

#[test]
fn a_new_note_knows_nothing_of_the_last_one() {
    let heard = |before: bool| {
        let mut bench = bare(&[("pickup", "100"), ("release", "20 ms"), ("mode", "Mono")]);
        if before { bench.note(76, 1.0, 0.3, 1.0); bench.synth.player().0.reset(); }
        bench.on(45, 0.8);
        bench.run(0.3).0
    };
    assert!(heard(false) == heard(true));
}

#[test]
fn a_body_has_its_resonances_where_they_belong() {
    // The first one of a guitar's top, and the same body twice as large.
    for (size, hz) in [("100", 188.0), ("200", 94.0)] {
        let mut body = Body::new(RATE);
        body.set(2, if size == "100" { 1.0 } else { 2.0 }, 1.0);
        body.reset();
        let mut v = vec![0.0; 16_384];
        v[0] = 1.0;
        let mut w = v.clone();
        for (a, b) in v.chunks_mut(STRETCH).zip(w.chunks_mut(STRETCH)) { body.run(a, b); }
        let curve = Curve::new(2, if size == "100" { 1.0 } else { 2.0 }, 1.0);
        let heard = |hz: f64| { let (s, c) = v.iter().enumerate().fold((0.0, 0.0), |(s, c), (k, x)| { let (a, b) = (std::f64::consts::TAU * hz * k as f64 / f64::from(RATE)).sin_cos(); (s + f64::from(*x) * a, c + f64::from(*x) * b) }); s.hypot(c) };
        assert!(heard(hz) > 2.0 * heard(hz * 0.75) && heard(hz) > 1.5 * heard(hz * 1.35));
        // The window's curve is the average of both sides.
        assert!((db(curve.at(hz as f32).into()) - db(heard(hz))).abs() < 1.5, "{size}: {} and {}", curve.at(hz as f32), heard(hz));
    }
}

fn preset(name: &str) -> &'static [(&'static str, &'static str)] { PRESETS.iter().find(|p| p.0 == name).expect("a preset").1 }

/// Three short pieces, each on an instrument of its own.
#[test]
fn demo() {
    // Fingers on nylon: a bass with the thumb, broken chords above it and a melody on top.
    let mut piece: Vec<Key> = Vec::new();
    let bars: [(u8, [u8; 3], [u8; 4]); 5] = [(45, [57, 60, 64], [69, 71, 72, 71]), (41, [57, 60, 65], [69, 67, 65, 69]), (48, [55, 60, 64], [67, 69, 71, 72]), (40, [56, 59, 64], [71, 68, 71, 74]), (45, [57, 60, 64], [72, 71, 69, 69])];
    for (bar, (bass, chord, tune)) in bars.into_iter().enumerate() {
        let at = 4.0 * bar as f32;
        piece.push((at, 3.8, bass, 0.72));
        piece.push((at + 2.0, 1.8, bass + if bass == 40 { 7 } else { 12 }, 0.5));
        for k in 0..8 {
            let when = at + 0.5 * k as f32;
            if k % 2 == 0 { piece.push((when + 0.01, 0.95, tune[k / 2], [0.86, 0.7, 0.8, 0.66][k / 2])); }
            if k > 0 { piece.push((when, 1.2, chord[[0, 1, 2, 1, 0, 1, 2, 1][k]], 0.44 + 0.05 * ((k * 5 % 4) as f32))); }
        }
    }
    aquila_synths::proof::demo::<Pluck>("nylon", preset("Guitar/Nylon"), 104.0, &piece, 2.8);
    // Twelve strings, strummed: down from the lowest string, up from the highest.
    let mut piece: Vec<Key> = Vec::new();
    let chords: [&[u8]; 4] = [&[43, 47, 50, 55, 59, 67], &[50, 57, 62, 66], &[40, 47, 52, 55, 59, 64], &[48, 52, 55, 60, 64]];
    for (bar, chord) in chords.into_iter().chain([chords[0]]).enumerate() {
        for (when, long, up, hard) in [(0.0, 1.45, false, 0.85), (1.0, 0.48, false, 0.6), (1.5, 0.98, true, 0.52), (2.5, 0.48, true, 0.6), (3.0, 0.48, false, 0.74), (3.5, 0.48, true, 0.5)] {
            if bar == 4 && when > 0.0 { break; }
            let strings = if up { chord.len().min(4) } else { chord.len() };
            for n in 0..strings {
                let key = if up { chord[chord.len() - 1 - n] } else { chord[n] };
                piece.push((4.0 * bar as f32 + when + 0.022 * n as f32, long - 0.022 * n as f32, key, hard - 0.02 * n as f32));
            }
        }
    }
    aquila_synths::proof::demo::<Pluck>("twelve strings", preset("Guitar/Twelve strings"), 104.0, &piece, 3.5);
    // A walking bass.
    let line = [41u8, 45, 48, 50, 51, 50, 48, 45, 46, 50, 53, 55, 56, 55, 53, 50, 41, 40, 38, 36, 43, 47, 50, 53, 48, 46, 45, 43, 41];
    let piece: Vec<Key> = line.iter().enumerate().map(|(k, key)| (k as f32 * 0.5 + if k % 2 == 1 { 0.07 } else { 0.0 }, 0.46, key - 5, if k % 2 == 0 { 0.82 } else { 0.68 })).collect();
    aquila_synths::proof::demo::<Pluck>("double bass", preset("Bass/Double bass"), 68.0, &piece, 1.6);
}

#[test]
#[ignore = "measures"]
fn load() {
    for (name, set) in [("as it opens", &[][..]), ("courses that buzz", &[("course", "Unison"), ("buzz", "60"), ("sympathy", "60")]), ("electric", &[("body", "None"), ("pickup", "100")])] {
        // The best of some, as others share the processor.
        let best = (0..6).map(|_| aquila_synths::proof::load::<Pluck>(set)).fold(f64::MAX, f64::min);
        println!("ML Pluck, eight keys, {name}: {best:.1} %");
    }
}

/// A fingertip's softness and a place near the bridge are heard as played, not made up for a second time.
#[test]
fn softness_and_place_are_not_made_up_for() {
    let hear = |set: &[(&str, &str)], key: u8| {
        let mut bench = Bench::<Pluck>::new(RATE, set);
        bench.on(key, 0.8);
        let v = bench.run(0.4);
        (loudest(&v), db(peak(&v.0).max(peak(&v.1)).into()))
    };
    let (soft, soft_peak) = hear(&[("hard", "0")], 84);
    let (hard, hard_peak) = hear(&[("hard", "100")], 84);
    assert!(soft < hard - 8.0, "soft fingertip: {soft:.1} dB, hard: {hard:.1} dB");
    assert!(soft_peak < hard_peak - 5.0, "soft fingertip peak: {soft_peak:.1} dB, hard: {hard_peak:.1} dB");
    let (bridge, _) = hear(&[("place", "2")], 60);
    let (middle, _) = hear(&[("place", "50")], 60);
    assert!(bridge < middle - 2.5, "near the bridge: {bridge:.1} dB, in the middle: {middle:.1} dB");
}

/// On a slow glide, the new key plucks the string that is there, not the one it is going to.
#[test]
fn a_glide_plucks_the_string_that_is_there() {
    let hear = |from: u8, to: u8| {
        let start = |key: u8| {
            let mut bench = Bench::<Pluck>::new(RATE, &[("mode", "Mono"), ("glide", "3 s"), ("decay", "30 s")]);
            bench.on(key, 0.8);
            bench.run(0.3);
            bench
        };
        let mut glide = start(from);
        glide.on(to, 0.8);
        let glide = loudest(&glide.run(0.15));
        let mut same = start(from);
        same.on(from, 0.8);
        let same = loudest(&same.run(0.15));
        (glide, same)
    };
    for (from, to) in [(36u8, 84u8), (84, 36)] {
        let (glide, same) = hear(from, to);
        assert!((glide - same).abs() < 3.0, "{from}->{to}: glide {glide:.1} dB, plucked again {same:.1} dB");
    }
}
