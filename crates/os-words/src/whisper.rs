// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Whisper large-v3-turbo by OpenAI (MIT) from its ONNX files, run by `rten`. One network hears 30 seconds of sound, the
//! other writes what it heard, a piece of a word at a time, and marks where phrases begin and end. When a word is sung is
//! read from where in the sound the second network looks as it writes it.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rten::{Model, ModelOptions, NodeId, RunOptions, ThreadPool, ValueOrView};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, NdTensorView, Tensor};

use crate::mel::{BANDS, Mel};
use crate::{Ear, Error, RATE, Song, Voice, Word};

const SECONDS: usize = 30;
const SOUND: usize = SECONDS * RATE as usize;
/// Frames that the first network hears, and places that the second one looks at.
const FRAMES: usize = 3000;
const PLACES: usize = 1500;
const PLACE: f64 = SECONDS as f64 / PLACES as f64;
const LAYERS: usize = 4;
const HEADS: usize = 20;
const HEAD: usize = 64;
/// The heads that look at the sound of the very word that is written: layer and head.
const EYES: [(usize, usize); 6] = [(2, 4), (2, 11), (3, 3), (3, 6), (3, 11), (3, 14)];

// Pieces that are no text.
const END: usize = 50257;
const BEGIN: usize = 50258;
const LANGUAGES: std::ops::Range<usize> = 50259..50359;
const WRITE: usize = 50360;
/// The first of the marks of time, 20 ms apart.
const TIME: usize = 50365;
const MARK: f64 = 0.02;
/// Languages written without spaces, by the place of their mark: Chinese, Japanese, Thai, Lao, Burmese, Cantonese.
const NO_SPACES: [usize; 6] = [50260, 50266, 50289, 50336, 50346, 50358];
/// The languages, in the order of their marks.
const NAMES: [&str; 100] = [
    "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it", "id", "hi", "fi", "vi",
    "he", "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur", "hr", "bg", "lt", "la", "mi", "ml", "cy", "sk",
    "te", "fa", "lv", "bn", "sr", "az", "sl", "kn", "et", "mk", "br", "eu", "is", "hy", "ne", "mn", "bs", "kk", "sq", "sw",
    "gl", "mr", "pa", "si", "km", "sn", "yo", "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am", "yi", "lo", "uz", "fo",
    "ht", "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln", "ha", "ba", "jw", "su", "yue",
];
/// Pieces that are never sung: signs of notes, brackets and the like, as OpenAI leaves them out.
const NEVER: [usize; 82] = [
    1, 2, 7, 8, 9, 10, 14, 25, 26, 27, 28, 29, 31, 58, 59, 60, 61, 62, 63, 90, 91, 92, 93, 359, 503, 522, 542, 873, 893, 902,
    918, 922, 931, 1350, 1853, 1982, 2460, 2627, 3246, 3253, 3268, 3536, 3846, 3961, 4183, 4667, 6585, 6647, 7273, 9061, 9383,
    10428, 10929, 11938, 12033, 12331, 12562, 13793, 14157, 14635, 15265, 15618, 16553, 16604, 18362, 18956, 20075, 21675,
    22520, 26130, 26161, 26435, 28279, 29464, 31650, 32302, 32470, 36865, 42863, 47425, 49870, 50254,
];
/// Pieces written for one stretch of 30 seconds.
const MOST: usize = 224;

pub struct Whisper {
    mel: Mel,
    pieces: Vec<Vec<u8>>,
    hear: Model,
    write: Model,
    input: Inputs,
    output: Vec<NodeId>,
    options: RunOptions,
}

struct Inputs { sound: NodeId, heard: NodeId, tokens: NodeId, heard_by: NodeId, again: NodeId, past: Vec<NodeId> }

fn failed(e: impl std::fmt::Display) -> Error {
    Error::Model(e.to_string())
}

/// A piece as it was written, how sure the network was of it, and where it looked: a row of `PLACES` for each of `EYES`.
#[derive(Clone)]
struct Piece { id: usize, sure: f32, looked: Arc<Vec<f32>> }

/// The second network at work on what the first one heard in one stretch.
struct Pen<'a> { net: &'a Whisper, heard: Arc<Tensor<f32>> }

/// What the second network keeps in mind: of the sound, worked out once, and of what it wrote.
#[derive(Clone, Default)]
struct Mind { sound: Arc<Vec<Tensor<f32>>>, text: Vec<Tensor<f32>> }

/// One way to write a stretch.
#[derive(Clone)]
struct Try { written: Vec<Piece>, mind: Mind, sum: f32 }

/// Ways to write that are followed side by side: what looks best at first is not always what makes sense in the end.
const WAYS: usize = 3;

impl Whisper {
    /// Opens the networks and the list of the pieces, all in one folder. They run on `threads` threads, or on as many as the
    /// computer has if those are fewer.
    pub fn open(encoder: &Path, decoder: &Path, pieces: &Path, threads: usize) -> Result<Self, Error> {
        // From the files themselves: their bytes and the weights made of them would be in memory twice.
        let open = |file: &Path| ModelOptions::with_all_ops().load_file(file).map_err(failed);
        let (hear, write) = (open(encoder)?, open(decoder)?);
        let of = |model: &Model, name: &str| model.node_id(name).map_err(failed);
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(threads).max(1);
        let states = |what: &str| -> Vec<String> {
            (0..LAYERS).flat_map(|l| ["decoder.key", "decoder.value", "encoder.key", "encoder.value"].map(|part| format!("{what}.{l}.{part}"))).collect()
        };
        let mut output = vec![of(&write, "logits")?];
        for name in states("present") { output.push(of(&write, &name)?); }
        for l in 0..LAYERS { output.push(of(&write, &format!("cross_attentions.{l}"))?); }
        Ok(Whisper {
            mel: Mel::new(),
            pieces: read_pieces(&std::fs::read_to_string(pieces).map_err(failed)?)?,
            input: Inputs {
                sound: of(&hear, "input_features")?,
                heard: of(&hear, "last_hidden_state")?,
                tokens: of(&write, "input_ids")?,
                heard_by: of(&write, "encoder_hidden_states")?,
                again: of(&write, "use_cache_branch")?,
                past: states("past_key_values").iter().map(|name| of(&write, name)).collect::<Result<_, _>>()?,
            },
            output,
            hear,
            write,
            options: RunOptions::default().with_thread_pool(Some(Arc::new(ThreadPool::with_num_threads(threads)))),
        })
    }

    fn hear(&self, sound: &[f32]) -> Result<Arc<Tensor<f32>>, Error> {
        let mut all = sound.to_vec();
        all.resize(SOUND, 0.0);
        let bands = self.mel.of(&all);
        let inputs = vec![(self.input.sound, NdTensorView::from_data([1, BANDS, FRAMES], &bands[..]).into())];
        let [heard] = self.hear.run_n(inputs, [self.input.heard], Some(self.options.clone())).map_err(failed)?;
        Ok(Arc::new(heard.try_into().map_err(failed)?))
    }

    /// The language of the song: what speaks for each at its beginning, in the song and in its singer alone. A voice over
    /// music is easily taken for another language, and then the network translates. `first` keeps what was heard in the
    /// song's first stretch.
    fn language(&self, song: &Song, stop: &AtomicBool, first: &mut Option<Arc<Tensor<f32>>>) -> Result<usize, Error> {
        let place = |name: &str| NAMES.iter().position(|n| *n == name).map(|k| LANGUAGES.start + k);
        if let Some(language) = song.language.and_then(place) { return Ok(language); }
        let mut sums = vec![0.0; LANGUAGES.len()];
        // Somebody who uses the program in a language sings in it more often than in the others.
        if let Some(language) = song.likely.and_then(place) { sums[language - LANGUAGES.start] = 0.7; }
        let mut at = 0.0;
        for _ in 0..3 {
            let Some((from, to)) = song.next(at) else { break };
            for (k, sound) in [song.sound, song.singer].into_iter().enumerate() {
                if stop.load(Ordering::Relaxed) || sound.is_empty() { continue; }
                let heard = self.hear(part(sound, from, to))?;
                if k == 0 && first.is_none() { *first = Some(heard.clone()); }
                let (values, _) = Pen { net: self, heard }.next(&mut Mind::default(), &[BEGIN])?;
                for (sum, share) in sums.iter_mut().zip(softmax(&values[LANGUAGES])) { *sum += f64::from(share.max(1e-6)).ln(); }
                // Clear enough: every stretch that is heard only for this takes as long as one that is written.
                if softmax(&sums.iter().map(|&v| v as f32).collect::<Vec<_>>()).iter().any(|&share| share > 0.88) {
                    return Ok(LANGUAGES.start + highest(sums.into_iter()));
                }
            }
            at = to;
        }
        Ok(LANGUAGES.start + highest(sums.into_iter()))
    }
}

/// `sound` from one second to another.
fn part(sound: &[f32], from: f64, to: f64) -> &[f32] {
    let at = |seconds: f64| ((seconds * f64::from(RATE)) as usize).min(sound.len());
    &sound[at(from)..at(to).min(at(from) + SOUND)]
}

impl Song<'_> {
    /// The next stretch after `at`: from where somebody sings on, and to the last breath within 30 seconds.
    fn next(&self, at: f64) -> Option<(f64, f64)> {
        let (long, most) = (self.sound.len() as f64 / f64::from(RATE), SECONDS as f64);
        if self.voice.is_empty() { return (at < long - 0.1).then_some((at, (at + most).min(long))); }
        let rest = &self.voice[self.voice.partition_point(|v| v.1 <= at + 0.1)..];
        let from = (rest.first()?.0 - 0.3).max(at);
        let to = rest.iter().map(|v| v.1 + 0.3).take_while(|end| *end <= from + most).last().unwrap_or(from + most);
        Some((from, to.min(long)))
    }

    /// How long somebody sings between two moments; without knowing, all the time.
    fn sung(&self, from: f64, to: f64) -> f64 {
        if self.voice.is_empty() { return to - from; }
        self.voice.iter().map(|v| (v.1.min(to) - v.0.max(from)).max(0.0)).sum()
    }
}

/// What was written for one stretch of sound.
struct Stretch { written: Vec<Piece>, spaces: bool, places: usize }

impl Pen<'_> {
    /// Writes all that it hears, in `language`: the best of a few ways.
    fn write(&self, language: usize, places: usize, stop: &AtomicBool) -> Result<Vec<Piece>, Error> {
        let mut ways = vec![Try { written: Vec::new(), mind: Mind::default(), sum: 0.0 }];
        let mut done: Vec<(f32, Vec<Piece>)> = Vec::new();
        for _ in 0..MOST {
            if stop.load(Ordering::Relaxed) { break; }
            // Every way goes on with its likeliest pieces; the best of all go on.
            let mut next: Vec<(f32, usize, Piece)> = Vec::new();
            for (k, way) in ways.iter_mut().enumerate() {
                let prompt = way.written.last().map_or_else(|| vec![BEGIN, language, WRITE], |last| vec![last.id]);
                let (mut values, looked) = self.next(&mut way.mind, &prompt)?;
                let looked = Arc::new(looked);
                allow(&mut values, &way.written, places);
                let share = softmax(&values);
                let mut order: Vec<usize> = (0..share.len()).filter(|&id| share[id] > 1e-4).collect();
                order.sort_by(|a, b| share[*b].total_cmp(&share[*a]));
                for &id in order.iter().take(WAYS) {
                    let sure = share[id].ln();
                    next.push((way.sum + sure, k, Piece { id, sure, looked: looked.clone() }));
                }
            }
            next.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut on: Vec<Try> = Vec::new();
            for (sum, k, piece) in next {
                if on.len() == WAYS || done.len() == WAYS { break; }
                let ends = piece.id == END;
                let mut written = ways[k].written.clone();
                written.push(piece);
                if ends || looping(&written) { done.push((sum / written.len() as f32, written)); } else { on.push(Try { written, mind: ways[k].mind.clone(), sum }); }
            }
            ways = on;
            if ways.is_empty() || done.len() >= WAYS { break; }
        }
        done.extend(ways.into_iter().map(|way| (way.sum / way.written.len().max(1) as f32, way.written)));
        Ok(done.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).map_or_else(Vec::new, |best| best.1))
    }

    /// Goes on with `tokens`: how likely each piece is to come next, and where the network looks for it.
    fn next(&self, mind: &mut Mind, tokens: &[usize]) -> Result<(Vec<f32>, Vec<f32>), Error> {
        let net = self.net;
        let again = !mind.text.is_empty();
        let ids = NdTensor::from_data([1, tokens.len()], tokens.iter().map(|&t| t as i32).collect::<Vec<_>>());
        let flag = NdTensor::from_data([1], vec![i32::from(again)]);
        let mut inputs: Vec<(NodeId, ValueOrView)> =
            vec![(net.input.tokens, ids.view().into()), (net.input.heard_by, self.heard.view().into()), (net.input.again, flag.view().into())];
        let nothing: Tensor<f32> = Tensor::zeros(&[1, HEADS, 0, HEAD]);
        // Key and value of the text, then of the sound, layer after layer.
        for (k, id) in net.input.past.iter().enumerate() {
            let (from, at) = (if k % 4 < 2 { &mind.text } else { &*mind.sound }, k / 4 * 2 + k % 2);
            inputs.push((*id, if again { from[at].view().into() } else { nothing.view().into() }));
        }
        let mut answer = net.write.run(inputs, &net.output, Some(net.options.clone())).map_err(failed)?.into_iter();
        let mut tensor = || -> Result<Tensor<f32>, Error> { answer.next().ok_or_else(|| failed("no answer"))?.try_into().map_err(failed) };
        let values = tensor()?;
        let all = values.shape()[2];
        let values = values.to_vec();
        let last = values[values.len() - all..].to_vec();
        let (mut text, mut sound) = (Vec::new(), Vec::new());
        for k in 0..4 * LAYERS { if k % 4 < 2 { text.push(tensor()?) } else { sound.push(tensor()?) } }
        mind.text = text;
        // What was heard is only worked out the first time.
        if !again { mind.sound = Arc::new(sound); }
        let mut looked = Vec::with_capacity(EYES.len() * PLACES);
        for layer in 0..LAYERS {
            let look = tensor()?;
            let &[1, _, rows, places] = look.shape() else { return Err(failed(format!("it looked at {:?}", look.shape()))) };
            let look = look.to_vec();
            for &(_, head) in EYES.iter().filter(|eye| eye.0 == layer) {
                looked.extend_from_slice(&look[(head * rows + rows - 1) * places..][..places]);
            }
        }
        Ok((last, looked))
    }
}

/// Takes away what may not come next. Marks of time come in pairs around a phrase and never go back.
fn allow(values: &mut [f32], written: &[Piece], places: usize) {
    const NO: f32 = f32::NEG_INFINITY;
    for id in NEVER.into_iter().chain(BEGIN..TIME) { values[id] = NO; }
    let mark = |piece: Option<&Piece>| piece.is_some_and(|p| p.id >= TIME);
    let (last, before) = (written.last(), written.len().checked_sub(2).map(|k| &written[k]));
    if written.is_empty() {
        for value in &mut values[..TIME] { *value = NO; }
    } else if mark(last) {
        if mark(before) || before.is_none() { for value in &mut values[TIME..] { *value = NO; } } else { for value in &mut values[..END] { *value = NO; } }
    }
    if let Some(at) = written.iter().rev().find(|p| p.id >= TIME).map(|p| p.id) {
        // A phrase lasts some time, the next one may begin where it ends.
        let from = if mark(last) { at } else { at + 1 };
        for value in &mut values[TIME..from.min(TIME + PLACES + 1)] { *value = NO; }
    }
    for value in &mut values[(TIME + places + 1).min(TIME + PLACES + 1)..] { *value = NO; }
    // When a mark is likelier than all text together, a mark it is.
    let sum = |values: &[f32]| { let top = values.iter().copied().fold(NO, f32::max); if top == NO { NO } else { top + values.iter().map(|v| (v - top).exp()).sum::<f32>().ln() } };
    if sum(&values[TIME..]) > values[..TIME].iter().copied().fold(NO, f32::max) { for value in &mut values[..TIME] { *value = NO; } }
}

/// The same few pieces over and over: it no longer listens.
fn looping(written: &[Piece]) -> bool {
    let n = written.len();
    (1..=12).any(|long| {
        let times = if long < 4 { 24 / long } else { 5 };
        n >= long * times && (n - long * (times - 1)..n).all(|k| written[k].id == written[k - long].id)
    })
}

fn softmax(values: &[f32]) -> Vec<f32> {
    let top = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let sum: f32 = values.iter().map(|v| (v - top).exp()).sum();
    values.iter().map(|v| (v - top).exp() / sum).collect()
}

fn highest(values: impl Iterator<Item = f64>) -> usize {
    values.enumerate().fold((0, f64::NEG_INFINITY), |best, (i, v)| if v > best.1 { (i, v) } else { best }).0
}

/// The pieces from `vocab.json`, by number, as bytes: they are written there in letters that stand for one byte each.
fn read_pieces(json: &str) -> Result<Vec<Vec<u8>>, Error> {
    let all: HashMap<String, usize> = serde_json::from_str(json).map_err(failed)?;
    let mut letters = HashMap::new();
    let plain = |b: u32| (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b);
    let mut extra = 256;
    for byte in 0..256u32 {
        let code = if plain(byte) { byte } else { extra += 1; extra - 1 };
        letters.insert(char::from_u32(code).unwrap_or(' '), byte as u8);
    }
    let mut pieces = vec![Vec::new(); END];
    for (text, id) in all { if id < END { pieces[id] = text.chars().filter_map(|c| letters.get(&c).copied()).collect(); } }
    Ok(pieces)
}

/// When each piece of text of `written` is sung, in seconds from the beginning of the stretch, and when the last one ends:
/// the cheapest way through where the network looked, that never goes back.
fn times(written: &[Piece], places: usize) -> Vec<f64> {
    let rows: Vec<&Piece> = written.iter().filter(|p| p.id < END || p.id == END).collect();
    let (n, m) = (rows.len(), places.max(1));
    if n == 0 { return Vec::new(); }
    // Each eye against its own average over the pieces, smoothed along the sound, then all together.
    let mut cost = vec![0.0f32; n * m];
    for eye in 0..EYES.len() {
        let mut look = vec![0.0f32; n * m];
        for place in 0..m {
            let column = rows.iter().map(|row| row.looked[eye * PLACES + place]);
            let mean = column.clone().sum::<f32>() / n as f32;
            let spread = (column.map(|v| (v - mean).powi(2)).sum::<f32>() / n as f32).sqrt().max(1e-6);
            for (k, row) in rows.iter().enumerate() { look[k * m + place] = (row.looked[eye * PLACES + place] - mean) / spread; }
        }
        for k in 0..n {
            let row = &look[k * m..][..m];
            for place in 0..m {
                let mut near: [f32; 7] = std::array::from_fn(|j| row[(place + j).saturating_sub(3).min(m - 1)]);
                near.sort_by(f32::total_cmp);
                cost[k * m + place] -= near[3];
            }
        }
    }
    let mut sum = vec![f32::INFINITY; n * m];
    let mut came = vec![0u8; n * m];
    for k in 0..n {
        for place in 0..m {
            let at = k * m + place;
            let (mut best, mut from) = (if at == 0 { 0.0 } else { f32::INFINITY }, 0);
            if k > 0 && place > 0 && sum[at - m - 1] <= best { (best, from) = (sum[at - m - 1], 1); }
            if k > 0 && sum[at - m] < best { (best, from) = (sum[at - m], 2); }
            if place > 0 && sum[at - 1] < best { (best, from) = (sum[at - 1], 3); }
            (sum[at], came[at]) = (best + cost[at], from);
        }
    }
    let mut begins = vec![0.0f64; n];
    let (mut k, mut place) = (n - 1, m - 1);
    loop {
        begins[k] = place as f64 * PLACE;
        match came[k * m + place] {
            1 => (k, place) = (k - 1, place - 1),
            2 => k -= 1,
            3 => place -= 1,
            _ => break,
        }
    }
    begins
}

impl Stretch {
    /// How sure the network was of the text, on average.
    fn sure(&self) -> f32 {
        let text = self.written.iter().filter(|p| p.id < END);
        text.clone().map(|p| p.sure).sum::<f32>() / text.count().max(1) as f32
    }

    /// The words, in seconds from the beginning of the stretch, and up to where the network dealt with the sound.
    fn words(&self, pieces: &[Vec<u8>]) -> (Vec<Word>, f64) {
        let end = self.places as f64 * PLACE;
        let text: Vec<usize> = (0..self.written.len()).filter(|&k| self.written[k].id < END).collect();
        let begins = times(&self.written, self.places);
        // The phrases: from a mark to the next one after text.
        let mut phrases: Vec<(f64, f64, bool, std::ops::Range<usize>)> = Vec::new();
        let (mut from, mut start) = (0, 0.0);
        for piece in &self.written {
            let count = phrases.last().map_or(0, |p| p.3.end);
            if piece.id >= TIME {
                let at = (piece.id - TIME) as f64 * MARK;
                if from > count { phrases.push((start, at, true, count..from)); }
                start = at;
            } else if piece.id < END { from += 1; }
        }
        let count = phrases.last().map_or(0, |p| p.3.end);
        if from > count { phrases.push((start, end, false, count..from)); }
        // It stops at the last mark, or in the middle of a phrase that is then heard anew.
        let until = match phrases.last() {
            Some(phrase) if !phrase.2 && phrases.len() > 1 && phrase.0 > 5.0 => { let start = phrase.0; phrases.pop(); start }
            Some(phrase) => phrase.1,
            None => end,
        };
        let mut words: Vec<Word> = Vec::new();
        for (start, stop, _, range) in &phrases {
            let mut bytes: Vec<u8> = Vec::new();
            let first = words.len();
            let mut count = 0;
            for k in range.clone() {
                let piece = &pieces[self.written[text[k]].id];
                let sure = self.written[text[k]].sure;
                bytes.extend_from_slice(piece);
                // A letter may be made of several pieces.
                let Ok(letters) = std::str::from_utf8(&bytes) else { continue };
                let (begin, next) = (begins[k].clamp(*start, *stop), begins.get(k + 1).copied().unwrap_or(*stop).clamp(*start, *stop));
                let sign = letters.trim().chars().all(|c| !c.is_alphanumeric());
                let new = !sign && (letters.starts_with(' ') || !self.spaces) || words.len() == first;
                if new && !letters.trim().is_empty() {
                    words.push(Word { text: letters.trim_start().to_owned(), start: begin, end: next.max(begin), sure, joined: !self.spaces && words.len() > first, first: words.len() == first });
                    count = 1;
                } else if let Some(word) = words.last_mut() {
                    word.text.push_str(letters);
                    if !sign { word.end = next.max(word.end); }
                    count += 1;
                    word.sure += (sure - word.sure) / count as f32;
                }
                bytes.clear();
            }
        }
        for word in &mut words { word.text = word.text.trim().to_owned(); }
        words.retain(|w| !w.text.is_empty());
        (words, until)
    }
}

impl Ear for Whisper {
    fn words(&self, song: &Song, stop: &AtomicBool, heard: &mut dyn FnMut(&[Word], f32)) -> Result<Vec<Word>, Error> {
        let mut first = None;
        let language = self.language(song, stop, &mut first)?;
        let long = song.sound.len() as f64 / f64::from(RATE);
        let mut words: Vec<Word> = Vec::new();
        let mut at = 0.0;
        while let Some((from, to)) = song.next(at) {
            if stop.load(Ordering::Relaxed) { break; }
            let sound = part(song.sound, from, to);
            let places = ((to - from) / PLACE).ceil().min(PLACES as f64) as usize;
            let known = match first.take() { Some(known) => known, None => self.hear(sound)? };
            // The longer half of the work on this stretch is done.
            heard(&words, ((from + 0.6 * (to - from)) / long).min(1.0) as f32);
            let written = Pen { net: self, heard: known }.write(language, places, stop)?;
            let stretch = Stretch { written, spaces: !NO_SPACES.contains(&language), places };
            let (mut new, until) = stretch.words(&self.pieces);
            if stretch.sure() < -1.0 || made_up(&new) { new.clear(); }
            for word in &mut new { word.start += from; word.end += from; }
            settle(&mut new, song.voice);
            words.extend(new);
            // It stopped too early: there is more to hear in this stretch.
            let until = from + until;
            at = if until > from + 1.0 && song.sung(until + 0.3, to) > 1.5 { until } else { to };
            heard(&words, (at / long).min(1.0) as f32);
        }
        Ok(words)
    }
}

/// What stood under the films that the network learnt from, and what it writes now and then where nobody sings: all that
/// was written for a stretch, or a part of it.
const FILMS: [&str; 27] = [
    "you", "bye", "music", "musica", "música", "musik", "musique", "thank you", "thanks for watching", "thank you for watching",
    "grazie", "grazie a tutti", "grazie per la visione", "gracias", "gracias por ver el video", "merci", "vielen dank", "obrigado",
    "obrigada", "dziękuję", "teşekkürler", "спасибо", "продолжение следует", "감사합니다", "ご視聴ありがとうございました", "谢谢观看", "♪",
];
const CREDITS: [&str; 9] = ["amara.org", "qtss", "dimatorzok", "subtitles by", "sous-titr", "sottotitol", "untertitel", "subtítulos", "legendas"];

fn made_up(words: &[Word]) -> bool {
    let mut text = String::new();
    for word in words {
        if !text.is_empty() && !word.joined { text.push(' '); }
        text.push_str(&word.text.to_lowercase());
    }
    FILMS.contains(&text.trim_end_matches(['.', '!', '…', '。', '！'])) || CREDITS.iter().any(|sign| text.contains(sign))
}

/// Words lie where somebody sings: what was written over music alone goes, and none begins in the silence before it.
fn settle(words: &mut Vec<Word>, voice: &[Voice]) {
    if voice.is_empty() { return; }
    words.retain(|w| voice.iter().any(|v| v.0 < w.end + 0.5 && v.1 > w.start - 0.5));
    for word in words {
        let Some(last) = voice.iter().rev().find(|v| v.0 < word.end - 0.05) else { continue };
        if word.start < last.0 { word.start = last.0; }
        if word.end > last.1 && last.1 > word.start + 0.1 { word.end = last.1; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A piece that is sung at `at` seconds: every eye looks there.
    fn piece(id: usize, at: f64) -> Piece {
        let place = (at / PLACE) as usize;
        let looked = (0..EYES.len() * PLACES).map(|k| if (place..place + 16).contains(&(k % PLACES)) { 1.0 } else { 0.0 }).collect();
        Piece { id, sure: -0.1, looked: Arc::new(looked) }
    }
    fn mark(seconds: f64) -> Piece { piece(TIME + (seconds / MARK).round() as usize, 0.0) }
    fn word(text: &str, start: f64, end: f64) -> Word { Word { text: text.into(), start, end, sure: 0.0, joined: false, first: false } }
    fn pieces(texts: &[&str]) -> Vec<Vec<u8>> { texts.iter().map(|t| t.as_bytes().to_vec()).collect() }
    fn told(words: &[Word]) -> Vec<(&str, f64)> { words.iter().map(|w| (w.text.as_str(), (w.start * 10.0).round() / 10.0)).collect() }

    #[test]
    fn the_list_of_the_pieces_is_read_as_bytes() {
        let list = read_pieces(r#"{"Ġcan": 5, "to": 6, "Ã": 7, "¨": 8, "<|endoftext|>": 50257}"#).unwrap();
        assert_eq!((list[5].as_slice(), list[6].as_slice()), (&b" can"[..], &b"to"[..]));
        // An "è" in two halves.
        assert_eq!([list[7].clone(), list[8].clone()].concat(), "è".as_bytes());
        assert!(read_pieces("[]").is_err());
    }

    #[test]
    fn marks_come_in_pairs_and_never_go_back() {
        let free = |written: &[Piece], places| {
            let mut values = vec![0.0f32; TIME + PLACES + 1];
            values[END] = 20.0;
            allow(&mut values, written, places);
            let is = |ids: std::ops::Range<usize>| ids.into_iter().filter(|&id| values[id] > f32::NEG_INFINITY).collect::<Vec<_>>();
            (is(0..END).len(), is(END..TIME), is(TIME..TIME + PLACES + 1))
        };
        // First where it begins.
        let (text, _, marks) = free(&[], 1000);
        assert_eq!((text, marks.first(), marks.last()), (0, Some(&TIME), Some(&(TIME + 1000))), "no later than the sound");
        // Then what is sung.
        let (text, rest, marks) = free(&[mark(2.0)], 1500);
        assert_eq!((text, rest, marks.len()), (END - NEVER.len(), vec![END], 0));
        // After a phrase and its end only the next beginning, no earlier, or nothing more.
        let (text, rest, marks) = free(&[mark(2.0), piece(5, 2.5), mark(4.0)], 1500);
        assert_eq!((text, rest, marks.first()), (0, vec![END], Some(&(TIME + 200))));
    }

    #[test]
    fn a_choir_may_repeat_itself_and_a_lost_network_is_stopped() {
        let song: Vec<Piece> = [5, 6, 7, 8, 5, 6, 7, 8, 5, 6, 7, 8].map(|id| piece(id, 0.0)).to_vec();
        assert!(!looping(&song));
        assert!(looping(&vec![piece(9, 0.0); 24]) && !looping(&vec![piece(9, 0.0); 12]));
        assert!(looping(&(0..24).map(|k| piece(k % 4, 0.0)).collect::<Vec<_>>()));
    }

    #[test]
    fn words_come_with_the_time_at_which_they_are_sung() {
        let list = pieces(&[" Ciao", " mon", "do", ",", " come", " va"]);
        let written = vec![mark(1.0), piece(0, 1.2), piece(1, 2.0), piece(2, 2.6), piece(3, 2.9), mark(3.4), mark(6.0), piece(4, 6.1), piece(5, 7.0), mark(8.0), piece(END, 8.0)];
        let (words, until) = Stretch { written: written.clone(), spaces: true, places: 1500 }.words(&list);
        // The first of all begins at its mark.
        assert_eq!(told(&words), [("Ciao", 1.0), ("mondo,", 2.0), ("come", 6.1), ("va", 7.0)]);
        assert_eq!(until, 8.0);
        assert!(words.windows(2).all(|two| two[0].end <= two[1].start + 0.05), "{words:?}");
        // Cut off in the middle of a phrase, that one is heard anew.
        let (words, until) = Stretch { written: written[..8].to_vec(), spaces: true, places: 1500 }.words(&list);
        assert_eq!((told(&words), until), (vec![("Ciao", 1.0), ("mondo,", 2.0)], 6.0));
        // Without spaces every sign is a word that stands against the one before it.
        let list = pieces(&["きみ", "の", "声"]);
        let written = vec![mark(0.0), piece(0, 0.5), piece(1, 1.0), piece(2, 1.5), mark(3.0), piece(END, 3.0)];
        let (words, _) = Stretch { written, spaces: false, places: 1500 }.words(&list);
        assert_eq!(words.iter().map(|w| (w.text.as_str(), w.joined)).collect::<Vec<_>>(), [("きみ", false), ("の", true), ("声", true)]);
    }

    #[test]
    fn a_song_is_heard_from_breath_to_breath() {
        let sound = vec![0.0f32; 100 * RATE as usize];
        let song = |voice| Song { sound: &sound, singer: &[], voice, language: None, likely: None };
        // Nobody knows where somebody sings: half a minute at a time.
        assert_eq!([0.0, 30.0, 90.0, 100.0].map(|at| song(&[]).next(at)), [Some((0.0, 30.0)), Some((30.0, 60.0)), Some((90.0, 100.0)), None]);
        let voice = [(20.0, 24.0), (25.0, 31.0), (33.0, 48.0), (52.0, 60.0), (70.0, 99.95)];
        let song = song(&voice);
        assert_eq!(song.next(0.0), Some((19.7, 48.3)));
        assert_eq!(song.next(48.3), Some((51.7, 60.3)), "the next one would not end in time");
        // Longer than one goes: it is cut.
        assert_eq!(song.next(60.3), Some((69.7, 99.7)));
        assert_eq!(song.next(99.7), Some((99.7, 100.0)));
        assert_eq!(song.next(99.95), None);
        assert!((song.sung(24.0, 34.0) - 7.0).abs() < 1e-9);
    }

    #[test]
    fn nothing_is_written_over_music_alone() {
        let mut words = vec![word("Oh", 1.0, 5.4), word("sole", 5.6, 6.5), word("Musica", 20.0, 21.0)];
        settle(&mut words, &[(5.0, 6.0)]);
        assert_eq!(words, [word("Oh", 5.0, 5.4), word("sole", 5.6, 6.0)]);
        assert!(made_up(&[word("Thank", 0.0, 0.1), word("you.", 0.1, 0.2)]) && made_up(&[word("Musica", 0.0, 1.0)]));
        assert!(made_up(&[word("Grazie", 0.0, 0.1), word("a", 0.1, 0.2), word("tutti!", 0.2, 0.3)]) && made_up(&[word("Sottotitoli", 0.0, 0.1), word("di", 0.1, 0.2)]));
        assert!(!made_up(&[word("Thank", 0.0, 0.1), word("you", 0.1, 0.2), word("baby", 0.2, 0.4)]));
    }

    #[test]
    fn every_language_has_its_mark() {
        assert_eq!((NAMES.len(), NAMES[15], NAMES[0]), (LANGUAGES.len(), "it", "en"));
        assert_eq!(NO_SPACES.map(|id| NAMES[id - LANGUAGES.start]), ["zh", "ja", "th", "lo", "my", "yue"]);
    }
}
