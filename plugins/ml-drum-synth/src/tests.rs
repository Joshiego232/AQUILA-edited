// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use aquila_synths::proof::*;

use super::*;
use hit::*;

/// Five keys of five sounds.
const FIVE: [u8; 5] = [HOME[KICK], HOME[SNARE], HOME[OPEN], HOME[LOW], HOME[BELL]];

/// What the settings of a sound are called by.
fn id(which: usize, setting: &str) -> &'static str {
    PARAMS[EACH * which..EACH * (which + 1)].iter().map(|p| p.id).find(|id| id.ends_with(setting)).unwrap()
}

/// The machine with the amplifier undriven, and some settings of one sound.
fn bench(rate: f32, which: usize, set: &[(&str, &str)]) -> Bench<DrumSynth> {
    let mut all = vec![("drive", "0")];
    all.extend(set.iter().map(|(setting, value)| (id(which, setting), *value)));
    Bench::new(rate, &all)
}

fn strike(rate: f32, which: usize, set: &[(&str, &str)], velocity: f32, seconds: f32) -> Vec<f32> {
    let mut bench = bench(rate, which, set);
    bench.on(HOME[which], velocity);
    bench.run(seconds).0
}

/// The energy over `hz` against all of it, in dB.
fn bright(v: &[f32], hz: f64, rate: f32) -> f64 {
    let bins = spectrum(v);
    let from = (hz * 2.0 * bins.len() as f64 / f64::from(rate)) as usize;
    let sum = |bins: &[f64]| bins.iter().map(|a| a * a).sum::<f64>();
    db((sum(&bins[from.min(bins.len())..]) / sum(&bins)).sqrt())
}

#[test]
fn it_holds() {
    holds_with::<DrumSynth>(&[], &[("kick_character", "Hard"), ("snare_character", "Hard"), ("cymbal_character", "Hard"), ("kick_tune", "-3"), ("low_tom_pan", "-40"), ("high_tom_pan", "40"), ("drive", "60")], FIVE);
}

#[test]
fn every_key_strikes_something() {
    for (which, keys) in [
        (KICK, &[35, 36, 60, 72, 24][..]), (SNARE, &[38, 40, 61]), (CLAP, &[39, 62]), (RIM, &[37, 63]), (HAT, &[42, 44, 64]), (OPEN, &[46, 65]), (LOW, &[41, 43, 66]), (MID, &[45, 47, 67]), (HIGH, &[48, 50, 68]),
        (CYMBAL, &[49, 51, 52, 53, 55, 57, 59, 81]), (BELL, &[56, 58, 94]), (SHAKER, &[54, 69, 70, 71, 82, 83]),
    ] {
        for key in keys { assert_eq!(sound(*key), which, "{key}"); }
        assert_eq!(sound(HOME[which]), which);
    }
    for key in 0..128 {
        let mut bench = Bench::<DrumSynth>::new(RATE, &[]);
        bench.on(key, 0.8);
        assert!(peak(&bench.run(0.1).0) > 0.05, "{key}");
    }
}

#[test]
fn the_drums_are_in_tune_at_every_rate() {
    for rate in [44_100.0, 96_000.0] {
        for (which, hz) in [(KICK, 48.9994), (LOW, 87.3071), (MID, 130.8128), (HIGH, 195.9977), (BELL, 540.0), (BELL, 800.0)] {
            for character in ["Round", "Hard"] {
                for tune in [-7, 12] {
                    let v = strike(rate, which, &[("character", character), ("tune", &tune.to_string()), ("decay", "2 s")], 0.8, 0.8);
                    let hz = hz * 2f64.powf(f64::from(tune) / 12.0);
                    let off = 1200.0 * (pitch(&v[(0.4 * rate) as usize..], hz, rate) / hz).log2();
                    assert!(off.abs() < 1.5, "{} {character} {tune} at {rate}: {off:.2} cents", NAMES[which]);
                }
            }
        }
    }
}

#[test]
fn it_sounds_the_same_at_every_rate_and_in_pieces_of_every_size() {
    for which in 0..SOUNDS {
        for character in ["Round", "Hard"] {
            // Up to where even 44.1 kHz reaches; a hiss differs from one to the next, so over some strokes.
            let level = |rate: f32| {
                let mut bench = bench(rate, which, &[("character", character)]);
                let all: Vec<f32> = (0..12).flat_map(|_| { bench.on(HOME[which], 0.8); bench.run(0.25).0 }).collect();
                let all = &all[..all.len().next_power_of_two() / 2];
                let bins = spectrum(all);
                let to = (17_000.0 * 2.0 * bins.len() as f64 / f64::from(rate)) as usize;
                db((bins[..to].iter().map(|a| a * a).sum::<f64>()).sqrt())
            };
            let at = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0].map(level);
            assert!(at.iter().all(|v| (v - at[1]).abs() < 1.3), "{} {character}: {at:.2?}", NAMES[which]);
            let whole = strike(RATE, which, &[("character", character)], 0.8, 0.3);
            let mut bench = bench(RATE, which, &[("character", character)]);
            bench.on(HOME[which], 0.8);
            let pieces = bench.run_in(0.3, 7).0;
            assert!(whole.iter().zip(&pieces).all(|(a, b)| (a - b).abs() < 2e-3), "{} {character}", NAMES[which]);
        }
    }
}

#[test]
fn a_decay_takes_the_time_its_knob_says() {
    // Down by 40 dB from its loudest: the mean of some strokes, as a hiss is never even.
    for (which, decays, each) in [
        (KICK, [150, 600, 2500], 20.0), (SNARE, [90, 220, 900], 6.0), (CLAP, [180, 320, 1200], 8.0), (RIM, [30, 45, 250], 3.0), (HAT, [35, 65, 350], 3.0), (OPEN, [120, 450, 2000], 6.0),
        (LOW, [150, 600, 2500], 12.0), (MID, [150, 500, 2500], 8.0), (HIGH, [150, 420, 2500], 6.0), (CYMBAL, [400, 1800, 5000], 10.0), (BELL, [150, 420, 1500], 20.0), (SHAKER, [80, 110, 500], 6.0),
    ] {
        for character in ["Round", "Hard"] {
            for ms in decays {
                let each = f32::max(each, ms as f32 / 40.0);
                let mut bench = bench(RATE, which, &[("character", character), ("decay", &format!("{ms} ms"))]);
                let mut power = vec![0.0; (1.5 * ms as f32 / each) as usize + 8];
                for _ in 0..6 {
                    bench.synth.player().0.reset();
                    bench.run(0.01);
                    bench.on(HOME[which], 0.8);
                    let v = bench.run(0.001 * each * power.len() as f32).0;
                    for (sum, part) in power.iter_mut().zip(v.chunks((0.001 * each * RATE) as usize)) { *sum += rms(part).powi(2); }
                }
                let most = power.iter().copied().fold(0.0, f64::max);
                let took = (power.iter().rposition(|v| *v > 1e-4 * most).unwrap() + 1) as f32 * each;
                assert!((took - ms as f32).abs() < 0.15 * ms as f32 + each, "{} {character}: {took:.0} ms for {ms}", NAMES[which]);
            }
        }
    }
}

#[test]
fn high_squares_do_not_fold_back() {
    // The cowbell an octave up: nothing but the parts of its two squares, and what the bend makes of both.
    for rate in [44_100.0, 48_000.0] {
        let v = strike(rate, BELL, &[("tune", "12"), ("decay", "2 s"), ("snap", "0"), ("tone", "100")], 0.8, 0.9);
        let bins = spectrum(&v[(0.1 * rate) as usize..]);
        let each = f64::from(rate) / 2.0 / bins.len() as f64;
        // Both are multiples of 40 Hz.
        let (a, b) = (1080.0, 1600.0);
        let (mut own, mut other) = (0.0f64, (0.0f64, 0.0));
        for (k, level) in bins.iter().enumerate().skip(8) {
            let hz = k as f64 * each;
            if hz > 20_000.0 { break; }
            let near = |hz: f64| (0..20).any(|n| (0..14).any(|m| { let (x, y) = (f64::from(n) * a, f64::from(m) * b); [x + y, (x - y).abs()].iter().any(|v| (v - hz).abs() < 8.0 * each) }));
            if near(hz) { own = own.max(*level); } else if *level > other.0 { other = (*level, hz); }
        }
        assert!(db(other.0 / own) < -72.0, "{:.1} dB at {:.0} Hz of {rate}", db(other.0 / own), other.1);
    }
}

#[test]
fn what_is_driven_does_not_fold_back() {
    for (character, tone) in [("Round", "0"), ("Hard", "100")] {
        let mut bench = bench(44_100.0, HIGH, &[("character", character), ("tone", tone), ("snap", "0"), ("tune", "12"), ("decay", "3 s")]);
        bench.change(&[("drive", "100")]);
        bench.on(HOME[HIGH], 0.8);
        bench.run(0.7);
        let v = bench.run(0.8).0;
        let hz = pitch(&v, 391.995, 44_100.0);
        let rest = foreign(&v, hz, 44_100.0);
        assert!(rest < -56.0, "{character}: {rest:.1} dB");
    }
}

#[test]
fn a_sound_struck_again_takes_its_own_place() {
    let step = |v: &[f32]| v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    // A round kick without a click, struck again in the middle of its swing: no jump.
    let set = [("decay", "3 s"), ("snap", "0"), ("tone", "0")];
    let once = step(&strike(RATE, KICK, &set, 0.8, 0.4));
    for wait in [0.05, 0.104, 0.1093, 0.1147] {
        let mut bench = bench(RATE, KICK, &set);
        bench.on(36, 0.8);
        bench.run(wait);
        // Another key of the same sound counts as well.
        bench.on(35, 0.8);
        let v = bench.run(0.4).0;
        assert!(step(&v) < 2.6 * once, "{wait}: {} against {once}", step(&v));
        // Four milliseconds on, only the new one is left.
        let alone = strike(RATE, KICK, &set, 0.8, 0.4);
        assert!((db(rms(&v[2400..])) - db(rms(&alone[2400..]))).abs() < 0.6);
    }
    // A closed hat ends an open one, and nothing else does.
    let left = |then: u8| {
        let mut bench = bench(RATE, OPEN, &[("decay", "3 s")]);
        bench.on(HOME[OPEN], 0.8);
        bench.run(0.1);
        bench.on(then, 0.8);
        bench.run(0.2);
        rms(&bench.run(0.1).0)
    };
    assert!(left(42) < 1e-4 && left(44) < 1e-4 && left(36) > 1e-2 && left(49) > 1e-2);
}

#[test]
fn a_soft_stroke_begins_without_a_click() {
    for (which, most) in [(KICK, -55.0), (LOW, -48.0), (MID, -42.0)] {
        // The stroke in the middle of what is looked at, after silence.
        let at = |snap: &str, tone: &str| {
            let mut v = vec![0.0; 1024];
            v.extend(&strike(RATE, which, &[("snap", snap), ("tone", tone)], 0.8, 0.1)[..1024]);
            bright(&v, 1500.0, RATE)
        };
        let (soft, sharp) = (at("0", "0"), at("100", "100"));
        assert!(soft < most && sharp > -38.0, "{}: {soft:.1} and {sharp:.1} dB", NAMES[which]);
    }
}

/// The power of a sound, half an octave and 2048 samples at a time.
fn powers(v: &[f32]) -> Vec<f64> {
    const EDGES: [usize; 18] = [1, 2, 4, 8, 11, 16, 23, 32, 45, 64, 91, 128, 181, 256, 362, 512, 724, 1024];
    v.chunks_exact(2048).flat_map(|part| { let bins = spectrum(part); EDGES.windows(2).map(|e| bins[e[0]..e[1]].iter().map(|a| a * a).sum()).collect::<Vec<f64>>() }).collect()
}

#[test]
fn every_knob_is_heard_all_the_way() {
    // How loud a stroke is in each band, and its first 60 ms from one moment to the next.
    let face = |v: &[f32]| -> Vec<f64> { powers(v).into_iter().map(|p| db(p.sqrt())).chain(v[1024..3904].chunks_exact(192).map(|part| db(rms(part)))).collect() };
    for which in 0..SOUNDS {
        for character in ["Round", "Hard"] {
            for (n, knob) in ["level", "tune", "decay", "tone", "snap"].into_iter().enumerate() {
                let k = EACH * which + 1 + n;
                let places: Vec<Vec<f64>> = (0..5).map(|place| {
                    let mut bench = bench(RATE, which, &[("character", character)]);
                    bench.steps[k] = SPEC.settings[k].range.1 * place / 4;
                    bench.synth.set(&bench.steps, &Song::default());
                    bench.on(HOME[which], 0.8);
                    // The first moment in the middle of what is looked at first.
                    face(&[vec![0.0; 1024], bench.run(0.35).0].concat())
                }).collect();
                for (place, pair) in places.windows(2).enumerate() {
                    let top = pair.iter().flatten().copied().fold(f64::MIN, f64::max);
                    let most = pair[0].iter().zip(&pair[1]).filter(|(a, b)| a.max(**b) > top - 40.0).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
                    assert!(most > 1.5, "{} {character} {knob}, quarter {place}: {most:.1} dB", NAMES[which]);
                }
            }
        }
    }
}

#[test]
fn the_amplifier_is_heard_all_the_way() {
    // The share of a beat's loudness, about as the ear adds it up, that a quarter of the knob's way changes.
    let places = ["0", "25", "50", "75", "100"].map(|drive| powers(&play(&[("drive", drive)], &four(), 0.125).0).into_iter().map(|p| p.powf(0.3)).collect::<Vec<_>>());
    for (place, pair) in places.windows(2).enumerate() {
        let sum = |of: fn(f64, f64) -> f64| pair[0].iter().zip(&pair[1]).map(|(a, b)| of(*a, *b)).sum::<f64>();
        let share = sum(|a, b| (a - b).abs()) / sum(f64::max);
        assert!(share > 0.05, "quarter {place}: {:.1} per cent", 100.0 * share);
    }
}

#[test]
fn a_harder_stroke_is_louder_and_brighter_as_far_as_the_accent_goes() {
    for which in 0..SOUNDS {
        for character in ["Round", "Hard"] {
            // The hiss differs from stroke to stroke, but not with the velocity.
            let at = |velocity: f32, accent: &str| {
                let mut bench = bench(RATE, which, &[("character", character)]);
                bench.change(&[("accent", accent)]);
                bench.on(HOME[which], velocity);
                let v = bench.run(0.2).0;
                let from = match which { KICK => 100.0, LOW | MID | HIGH | SNARE | RIM => 1000.0, CLAP | BELL => 2000.0, _ => 9000.0 };
                (db(rms(&v)), bright(&v, from, RATE))
            };
            let (soft, hard, name) = (at(0.3, "60"), at(1.0, "60"), format!("{} {character}", NAMES[which]));
            assert!((9.0..16.0).contains(&(hard.0 - soft.0)) && hard.1 > soft.1 + 0.6, "{name}: {soft:.1?} {hard:.1?}");
            let (soft, hard) = (at(0.3, "0"), at(1.0, "0"));
            assert!((hard.0 - soft.0).abs() < 1e-6, "{name}: {soft:.1?} {hard:.1?}");
        }
    }
}

#[test]
fn no_two_strokes_are_the_same_but_nearly() {
    for which in 0..SOUNDS {
        for character in ["Round", "Hard"] {
            let mut bench = bench(RATE, which, &[("character", character), ("decay", "80 ms")]);
            let strokes: Vec<Vec<f32>> = (0..12).map(|_| { bench.on(HOME[which], 0.8); bench.run(0.4).0 }).collect();
            let levels: Vec<f64> = strokes.iter().map(|v| db(rms(v))).collect();
            let (least, most) = levels.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
            // A shaker is never shaken evenly.
            assert!((0.05..if which == SHAKER { 4.0 } else { 2.0 }).contains(&(most - least)), "{} {character}: {:.2} dB", NAMES[which], most - least);
        }
    }
}

#[test]
fn a_knob_that_moves_does_not_click() {
    // A long low note, so that a jump would show.
    let moves: [(&str, [&str; 2]); 7] = [
        ("level", ["80", "10"]), ("pan", ["0", "100"]), ("tone", ["0", "60"]), ("tune", ["0", "7"]), ("decay", ["3 s", "300 ms"]), ("drive", ["0", "26"]), ("output", ["0", "-12"]),
    ];
    for (which, limit) in [(KICK, 0.012), (LOW, 0.018)] {
        for (setting, [from, to]) in moves {
            let mut bench = bench(RATE, which, &[("decay", "3 s"), ("tone", "0"), ("snap", "0")]);
            bench.on(HOME[which], 0.8);
            bench.run(0.1);
            let mut all = Vec::new();
            for k in 0..20 {
                let setting = if matches!(setting, "drive" | "output") { setting } else { id(which, setting) };
                bench.change(&[(setting, if k % 2 == 0 { to } else { from })]);
                all.extend(bench.run(0.02).0);
            }
            // The bend of the wave from sample to sample stays that of a slow one.
            let jump = all.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0f32, f32::max);
            assert!(jump < limit * peak(&all), "{} {setting}: {jump} of {}", NAMES[which], peak(&all));
        }
    }
}

#[test]
fn it_stands_whatever_is_done_to_it() {
    let mut dice = aquila_synths::osc::Noise::new(7);
    let mut chance = |most: usize| ((0.5 + 0.5 * dice.next()) * most as f32) as usize;
    for round in 0..50 {
        let mut bench = Bench::<DrumSynth>::new([8000.0, 22_050.0, 44_100.0, 48_000.0, 192_000.0][round % 5], &[]);
        for _ in 0..60 {
            for _ in 0..3 {
                let k = chance(PARAMS.len());
                let (least, most) = SPEC.settings[k].range;
                bench.steps[k] = least + chance((most - least + 1) as usize) as i32;
            }
            for _ in 0..chance(4) { bench.on(chance(128) as u8, chance(100) as f32 / 99.0); }
            bench.event(NoteEvent::MidiPitchBend { timing: 0, channel: 0, value: chance(100) as f32 / 99.0 });
            bench.event(NoteEvent::PolyTuning { timing: 0, voice_id: None, channel: 0, note: chance(128) as u8, tuning: chance(240) as f32 - 120.0 });
            let block = 1 + chance(STRETCH);
            let (l, r) = bench.run_in(0.01, block);
            assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 1.0), "{round}: {}", peak(&l).max(peak(&r)));
        }
    }
}

#[test]
fn all_twelve_at_once_stay_under_the_top() {
    for (name, kit) in kits::KITS {
        let mut bench = Bench::<DrumSynth>::new(RATE, kit);
        for key in HOME { bench.on(key, 1.0); }
        let (l, r) = bench.run(0.5);
        assert!(peak(&l).max(peak(&r)) < 1.0, "{name}: {}", peak(&l).max(peak(&r)));
    }
}

#[test]
fn a_middle_key_is_as_loud_as_it_should_be() {
    let mut bench = Bench::<DrumSynth>::new(RATE, &[]);
    bench.on(60, 0.8);
    let level = db(f64::from(peak(&bench.run(0.5).0)));
    assert!((-13.5..-10.5).contains(&level), "{level:.1} dB");
}

#[test]
fn the_pads_strike_their_sounds() {
    for (k, home) in HOME.into_iter().enumerate() {
        let pad = pad(k);
        let (key, soft) = DrumSynth::key_at(pad.cx(), pad.y + 1.0).unwrap();
        let (_, hard) = DrumSynth::key_at(pad.cx(), pad.bottom() - 1.0).unwrap();
        assert!(key == home && soft < 0.4 && hard > 0.95);
        assert!(DrumSynth::key_at(pad.cx(), pad.y - 5.0).is_none());
    }
}

#[test]
fn the_kits() { presets::<DrumSynth>(kits::KITS); }

/// How loud a piece is to the ear, in LUFS (ITU-R BS.1770, at 48 kHz).
fn loudness((l, r): &Stereo) -> f64 {
    const WEIGHT: [[f64; 5]; 2] = [
        [1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85, -1.690_659_293_182_41, 0.732_480_774_215_85], [1.0, -2.0, 1.0, -1.990_047_454_833_98, 0.990_072_250_366_21],
    ];
    let power = |v: &[f32]| {
        let mut held = [[0.0; 2]; 2];
        let weigh = |x: &f32| WEIGHT.iter().zip(&mut held).fold(f64::from(*x), |x, ([a, b, c, d, e], held)| {
            let y = a * x + held[0];
            *held = [b * x - d * y + held[1], c * x - e * y];
            y
        });
        v.iter().map(weigh).map(|x| x * x).sum::<f64>() / v.len() as f64
    };
    10.0 * (power(l) + power(r)).log10() - 0.691
}

/// The keys struck together at each step, and how hard.
type Strokes = Vec<Vec<(u8, f32)>>;

fn play(kit: &[(&str, &str)], steps: &Strokes, seconds: f32) -> Stereo {
    let (mut bench, mut all) = (Bench::<DrumSynth>::new(RATE, kit), (Vec::new(), Vec::new()));
    for strokes in steps {
        for (key, hard) in strokes { bench.on(*key, *hard); }
        let (l, r) = bench.run(seconds);
        all.0.extend(l);
        all.1.extend(r);
    }
    all
}

/// Two bars with four on the floor, in steps of a quarter of a beat.
fn four() -> Strokes {
    let piece = beat(0.0, FOUR);
    (0..32).map(|k| piece.iter().filter(|key| key.0 == k as f32 * 0.25).map(|key| (key.2, key.3)).collect()).collect()
}

#[test]
fn the_kits_are_as_loud_as_each_other() {
    let alone: Strokes = DrumSynth::KEYS.map(|key| vec![(key, 0.8)]).to_vec();
    for (what, steps, seconds) in [("a beat", four(), 0.125), ("single strokes", alone, 0.4)] {
        let loud: Vec<f64> = kits::KITS.iter().map(|(_, kit)| loudness(&play(kit, &steps, seconds))).collect();
        let mean = loud.iter().sum::<f64>() / loud.len() as f64;
        for ((name, _), v) in kits::KITS.iter().zip(&loud) {
            if std::env::var_os("AQUILA_LOUDNESS").is_some() { println!("{:+5.1} dB  {what}, {name}", v - mean); }
            assert!((v - mean).abs() < 3.0, "{name}: {what} is {:+.1} dB off the others", v - mean);
        }
    }
}

/// One sound's part of a piece: how many beats a step is, and how hard each one is struck, from 1 to 9.
type Line = (usize, f32, &'static str);

/// A piece from its lines. `swing`: how late every other step of a quarter of a beat comes, as a share of one.
fn beat(swing: f32, lines: &[Line]) -> Vec<Key> {
    let mut piece = Vec::new();
    for (which, each, steps) in lines {
        for (k, c) in steps.chars().filter(|c| !matches!(c, ' ' | '|')).enumerate() {
            let Some(hard) = c.to_digit(10) else { continue };
            let late = if k % 2 == 1 && *each == 0.25 { swing } else { 0.0 };
            piece.push(((k as f32 + late) * each, 0.5 * each, HOME[*which], hard as f32 / 9.0));
        }
    }
    piece
}

/// Four on the floor: the open hat between the kicks, the closed one after it, and toms on the way out.
const HOUSE: &[Line] = &[
    (KICK, 0.25, "9...9...9...9...|9...9...9...9...|9...9...9...9...|9...9...9...9.6."),
    (CLAP, 0.25, "....8.......8...|....8.......8..3|....8.......8...|....8.......8.5."),
    (HAT, 0.25, "64.563.564.563.5|64.563.564.563.5|64.563.564.563.5|64.563.564.563.."),
    (OPEN, 0.25, "..7...7...7...7.|..7...7...7...8.|..7...7...7...7.|..7...7...7....."),
    (SHAKER, 0.25, "................|................|7365736573657365|7365736573657365"),
    (RIM, 0.25, "...6..5....6..4.|...6..5..6.4..5.|...6..5....6..4.|...6..5........."),
    (BELL, 0.25, "................|................|6..5..6...5..5..|6..5..6........."),
    (HIGH, 0.25, "................|................|................|..........8.6..."),
    (MID, 0.25, "................|................|................|............8.6."),
    (LOW, 0.25, "................|................|................|.............6.8"),
    (CYMBAL, 0.25, "7...............|................|................|................"),
];

/// Half as fast as it counts: a long kick that sings the bass, and hats that roll.
const HIP_HOP: &[Line] = &[
    (KICK, 0.25, "9.........6..7..|9.....7...8.....|9.........6..7..|9.....7..8.6...."),
    (SNARE, 0.25, "....9.......9...|....9.......9..4|....9.......9...|....9.......9.67"),
    (CLAP, 0.25, "....7.......7...|....7.......7...|....7.......7...|....7.......7..."),
    (HAT, 0.125, "7...5...7...5...7...5...7.5.6.5.|7...5...7...5.5.7...5..........."),
    (HAT, 1.0 / 6.0, "........................|..................345678"),
    (HAT, 0.125, "................................|................................|7...5...7.6.5.4.7...5...7...5...|7...5...7...5...34567899........"),
    (OPEN, 0.25, "................|................|..............7.|................"),
    (RIM, 0.25, "..........4.....|.......5........|..........4.....|.......5........"),
    (BELL, 0.25, "................|................|......5..5......|......5..5.5...."),
    (HIGH, 0.25, "................|................|................|............6..."),
    (LOW, 0.25, "................|................|................|..............7."),
];

/// Straight ahead: toms that roll against the kick, and a ride for the second half.
const TECHNO: &[Line] = &[
    (KICK, 0.25, "9...9...9...9...|9...9...9...9...|9...9...9...9...|9...9...9...9..."),
    (HAT, 0.25, "5243524352435243|5243524352435243|5243524352435243|5243524352435243"),
    (OPEN, 0.25, "..8...8...8...8.|..8...8...8...8.|..8...8...8...8.|..8...8...8...8."),
    (CLAP, 0.25, "................|............7...|....7.......7...|....7.......7..5"),
    (LOW, 0.25, "...6..5....6..5.|...6..5....6..5.|...6..5....6..5.|...6..5....6..5."),
    (MID, 0.25, "......... 5.....|.........5...5..|.........5......|.........5...5.5"),
    (HIGH, 0.25, "................|..............4.|................|..............6."),
    (RIM, 0.25, "................|......6..6......|................|......6..6..5..."),
    (CYMBAL, 0.25, "................|................|7.4.6.4.7.4.6.4.|7.4.6.4.7.4.6.4."),
];

#[test]
fn demo() {
    let kit = |name: &str| kits::KITS.iter().find(|kit| kit.0 == name).unwrap().1;
    for (file, name, tempo, swing, lines) in [
        ("ML Drum Synth - hip-hop", "Hip-hop/Long sub", 70.0, 0.0, HIP_HOP),
        ("ML Drum Synth - house", "House/Four to the floor", 124.0, 0.14, HOUSE),
        ("ML Drum Synth - techno", "Techno/Warehouse", 134.0, 0.0, TECHNO),
    ] {
        aquila_synths::proof::demo::<DrumSynth>(file, kit(name), tempo, &beat(swing, lines), 1.2);
    }
}

const FOUR: &[Line] = &[
    (KICK, 0.25, "9...9...9...9... 9...9...9...9..."),
    (CLAP, 0.25, "....8.......8... ....8.......8..."),
    (HAT, 0.25, "5373537353735373 5373537353735353"),
    (OPEN, 0.25, "..7...7...7...7. ..7...7...7...7."),
];

/// The share of a core for eight keys held, for a beat, and for all twelve sounds struck eight times a second.
#[test]
#[ignore = "measures"]
fn load() {
    println!("ML Drum Synth, eight keys: {:.1} %", aquila_synths::proof::load::<DrumSynth>(&[]));
    let started = std::time::Instant::now();
    play(&[], &four(), 0.125);
    println!("ML Drum Synth, a beat: {:.1} %", started.elapsed().as_secs_f64() / 4.0 * 100.0);
    for character in ["Round", "Hard"] {
        let set: Vec<(&str, &str)> = (0..SOUNDS).flat_map(|k| [(id(k, "character"), character), (id(k, "decay"), "2 s")]).collect();
        let mut bench = Bench::<DrumSynth>::new(RATE, &set);
        let started = std::time::Instant::now();
        for _ in 0..32 { for key in HOME { bench.on(key, 0.8); } bench.run(0.125); }
        println!("ML Drum Synth, all twelve again and again, {character}: {:.1} %", started.elapsed().as_secs_f64() / 4.0 * 100.0);
    }
}

#[test]
#[ignore = "measures"]
fn costs() {
    for which in 0..SOUNDS {
        for character in ["Round", "Hard"] {
            let longest = PARAMS[EACH * which + 3].text(600);
            let mut bench = bench(RATE, which, &[("character", character), ("decay", &longest)]);
            let started = std::time::Instant::now();
            for _ in 0..40 { bench.on(HOME[which], 0.8); bench.run(0.1); }
            println!("{:9} {character:5} {:.2} per cent", NAMES[which], started.elapsed().as_secs_f64() / 4.0 * 100.0);
        }
    }
    let mut bench = Bench::<DrumSynth>::new(RATE, &[]);
    let started = std::time::Instant::now();
    bench.run(4.0);
    println!("nothing {:.2} per cent", started.elapsed().as_secs_f64() / 4.0 * 100.0);
}

#[test]
#[ignore = "for the ear and the ruler"]
fn kits_side_by_side() {
    for (name, kit) in kits::KITS {
        let name = name.replace('/', " - ");
        aquila_synths::proof::demo::<DrumSynth>(&format!("beat {name}"), kit, 120.0, &beat(0.0, FOUR), 0.5);
        let keys: Vec<Key> = DrumSynth::KEYS.iter().enumerate().map(|(k, key)| (k as f32 * 0.8, 0.5, *key, 0.8)).collect();
        aquila_synths::proof::demo::<DrumSynth>(&format!("keys {name}"), kit, 120.0, &keys, 0.3);
        let each: Vec<Key> = HOME.iter().enumerate().map(|(k, key)| (k as f32 * 2.0, 0.5, *key, 0.8)).collect();
        aquila_synths::proof::demo::<DrumSynth>(&format!("each {name}"), kit, 120.0, &each, 1.0);
    }
}

#[test]
#[ignore = "for the ear and the ruler"]
fn drives() {
    for character in ["Round", "Hard"] {
        for drive in ["0", "10", "25", "50", "75", "100"] {
            let mut set: Vec<(&str, &str)> = (0..SOUNDS).map(|k| (id(k, "character"), character)).collect();
            set.push(("drive", drive));
            aquila_synths::proof::demo::<DrumSynth>(&format!("drive {character} {drive}"), &set, 124.0, &beat(0.0, FOUR), 0.5);
        }
    }
}

/// Every knob of every sound in five places.
#[test]
#[ignore = "for the ear and the ruler"]
fn knobs() {
    for (k, name) in NAMES.iter().enumerate() {
        for character in ["Round", "Hard"] {
            for (n, knob) in ["tune", "decay", "tone", "snap"].into_iter().enumerate() {
                let p = &PARAMS[EACH * k + 2 + n];
                let top = SPEC.settings[EACH * k + 2 + n].range.1;
                for place in 0..5 {
                    let value = p.text(top * place / 4);
                    aquila_synths::proof::demo::<DrumSynth>(&format!("{name} {character} {knob} {place}"), &[(id(k, "character"), character), (id(k, knob), &value), ("drive", "0")], 60.0, &[(0.0, 0.5, HOME[k], 0.8)], 1.5);
                }
            }
        }
    }
}

#[test]
#[ignore = "for the ear and the ruler"]
fn sounds() {
    let only = std::env::var("ONLY").unwrap_or_default();
    for (k, name) in NAMES.iter().enumerate().filter(|(_, name)| only.is_empty() || only.split(',').any(|o| o == **name)) {
        for character in ["Round", "Hard"] {
            for (label, tone, snap) in [("", "50", "50"), ("-tone0", "0", "50"), ("-tone100", "100", "50"), ("-snap0", "50", "0"), ("-snap100", "50", "100")] {
                let set = [(id(k, "character"), character), (id(k, "tone"), tone), (id(k, "snap"), snap), ("drive", "0")];
                aquila_synths::proof::demo::<DrumSynth>(&format!("{name} {character}{label}"), &set, 60.0, &[(0.0, 0.5, HOME[k], 0.8)], 2.5);
            }
            for hard in 1..=10 {
                aquila_synths::proof::demo::<DrumSynth>(&format!("{name} {character}-v{}", hard * 10), &[(id(k, "character"), character), ("drive", "0")], 60.0, &[(0.0, 0.5, HOME[k], hard as f32 / 10.0)], 2.5);
            }
            let row: Vec<Key> = (0..16).map(|n| (n as f32, 0.5, HOME[k], 0.8)).collect();
            aquila_synths::proof::demo::<DrumSynth>(&format!("{name} {character}-row"), &[(id(k, "character"), character), ("drive", "0")], 480.0, &row, 0.5);
            for tune in ["-12", "12"] {
                aquila_synths::proof::demo::<DrumSynth>(&format!("{name} {character}-tune{tune}"), &[(id(k, "character"), character), (id(k, "tune"), tune), ("drive", "0")], 60.0, &[(0.0, 0.5, HOME[k], 0.8)], 2.5);
            }
        }
    }
}
