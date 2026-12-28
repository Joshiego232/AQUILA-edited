// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `hear <model folder> <16 kHz mono f32 file>...`: the words of each, with their times.

use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().expect("the model's folder"));
    let begin = Instant::now();
    let file = |name: &str| dir.join(name);
    let ear = os_words::Whisper::open(&file("encoder_model_q4.onnx"), &file("decoder_model_merged_q4.onnx"), &file("vocab.json"), 8).unwrap();
    eprintln!("open {:.1} s", begin.elapsed().as_secs_f64());
    use os_words::Ear;
    for path in args {
        let sound: Vec<f32> = std::fs::read(&path).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let begin = Instant::now();
        let read = |path: String| std::fs::read(path).map(|all| all.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect::<Vec<f32>>());
        let singer = read(path.replace("16k", "voce")).unwrap_or_default();
        let voice = phrases(&singer);
        let words = ear.words(&os_words::Song { sound: &sound, singer: &singer, voice: &voice, language: None, likely: None }, &AtomicBool::new(false), &mut |_, _| ()).unwrap();
        let sure = words.iter().map(|w| w.sure).sum::<f32>() / words.len().max(1) as f32;
        println!("# {path}: {:.0} s in {:.1} s, {} words, sure {sure:.3}", sound.len() as f64 / 16000.0, begin.elapsed().as_secs_f64(), words.len());
        let mut last = 0.0;
        for w in &words {
            if w.start - last > 0.7 { println!(); print!("[{:6.2}] ", w.start); }
            print!("{} ", w.text);
            last = w.end;
        }
        println!();
    }
}

/// Where the singer sings, roughly: within 32 dB of the loud moments, over gaps of less than a fifth of a second.
fn phrases(singer: &[f32]) -> Vec<os_words::Voice> {
    let levels: Vec<f32> = singer.chunks(160).map(|b| b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).collect();
    let mut sorted = levels.clone();
    sorted.sort_by(f32::total_cmp);
    let floor = (sorted.get(sorted.len() * 19 / 20).copied().unwrap_or(0.0) * 6e-4).max(1e-6);
    let mut all: Vec<os_words::Voice> = Vec::new();
    for (k, _) in levels.iter().enumerate().filter(|(_, l)| **l > floor) {
        let (start, end) = (k as f64 * 0.01, (k + 1) as f64 * 0.01);
        match all.last_mut() { Some(last) if start - last.1 < 0.22 => last.1 = end, _ => all.push((start, end)) }
    }
    all.retain(|v| v.1 - v.0 > 0.15);
    all
}
